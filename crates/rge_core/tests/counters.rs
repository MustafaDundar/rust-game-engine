//! `SceneTree::counters`: how much work a frame takes, for benchmarks and CI.

use rge_core::prelude::*;
use rge_core::{Counters, RayQuery};

const DT: f32 = 1.0 / 60.0;
/// How often a frame visits every node: to draw.
const WALKS: u64 = 1;
/// The first is that of a new tree.
const WINDOWS: [Vec2; 2] = [vec2(1280.0, 720.0), vec2(333.0, 1000.0)];

fn count(tree: &mut SceneTree, f: impl FnOnce(&mut SceneTree)) -> Counters {
    let before = tree.counters();
    f(tree);
    tree.counters().since(before)
}

fn with_nodes(n: usize) -> SceneTree {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let nodes = (0..n).map(|i| Node::node2d(format!("N{i}")));
    tree.add_child(root, Node::node2d("Group").with_children(nodes));
    // The first frame walks the tree for each list of nodes it needs.
    frame(&mut tree);
    tree
}

#[test]
fn walks_count_every_node() {
    let mut tree = with_nodes(10);
    // The root, the group and its 10 children.
    let walk = count(&mut tree, |t| {
        t.tree_order();
    });
    assert_eq!(walk.nodes_visited, 12);
    assert_eq!((walk.transforms_updated, walk.transforms_walked), (0, 0));
    assert_eq!((walk.pairs_tested, walk.draw_items), (0, 0));

    // A frame walks the whole tree some number of times, whatever its size.
    let frame = |n: usize| {
        let c = frame(&mut with_nodes(n));
        assert_eq!(c.nodes_visited % (n as u64 + 2), 0, "whole walks only");
        c.nodes_visited / (n as u64 + 2)
    };
    assert_eq!(frame(10), frame(200));
}

/// One frame, with its draw list.
fn frame(tree: &mut SceneTree) -> Counters {
    count(tree, |t| {
        t.physics_step(DT);
        t.process_step(DT);
        t.draw_list();
        t.input.end_frame();
    })
}

#[test]
fn idle_nodes_are_only_visited_for_drawing() {
    let idle = 1000;
    let mut tree = with_nodes(idle);
    let whole = idle as u64 + 2;
    assert_eq!(frame(&mut tree).nodes_visited, WALKS * whole);

    // Something of everything, which takes the walks that look for it.
    struct Asks;
    impl Script for Asks {
        fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
            assert_eq!(ctx.tree.get_nodes_in_group("few").len(), 1);
            assert!(ctx.tree.current_camera().is_some());
        }
    }
    let circle = Shape2D::Circle { radius: 4.0 };
    let nodes = [
        Node::camera("Camera"),
        Node::timer("Timer", 1.0, false, true),
        Node::button("Button", "Text", vec2(50.0, 20.0)),
        Node::label("Label", "Text", 16.0, Color::WHITE),
        Node::static_body("Static", circle),
        Node::area("Area", circle),
        Node::rigid_body("Rigid", circle).with_position(vec2(100.0, 0.0)),
        Node::node2d("Script").with_script(Asks).with_group("few"),
    ];
    let few = nodes.len() as u64;
    let root = tree.root();
    for node in nodes {
        tree.add_child(root, node);
    }
    frame(&mut tree);
    let with_few = frame(&mut tree).nodes_visited;
    let walks = WALKS * (whole + few);
    assert!(with_few > walks, "{with_few}");
    assert!(with_few < walks + 40 * few, "{with_few}");
}

#[test]
fn adding_and_removing_count_siblings() {
    let mut tree = with_nodes(10);
    let group = tree.get_node("Group").unwrap();
    let add = count(&mut tree, |t| {
        t.add_child(group, Node::node2d("New"));
    });
    // Ten names compared, the last child found, then the new node's transform.
    assert_eq!(add.nodes_visited, 12);
    let taken = count(&mut tree, |t| {
        t.add_child(group, Node::node2d("N0"));
    });
    // "N0" is taken by the first child, "N02" by none of the eleven.
    assert_eq!(taken.nodes_visited, 1 + 11 + 1 + 1);
}

#[test]
fn many_siblings_cost_no_more_than_a_few() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let group = tree.add_child(root, Node::node2d("Group"));
    frame(&mut tree);
    let add = count(&mut tree, |t| {
        for i in 0..3000 {
            t.add_child(group, Node::node2d("Coin"));
            t.add_child(group, Node::node2d(format!("N{i}")));
        }
    });
    assert!(add.nodes_visited < 6000 * 5, "{add:?}");
    let find = count(&mut tree, |t| {
        assert!(t.get_node("Group/Coin3000").is_some());
    });
    assert!(find.nodes_visited < 10, "{find:?}");
    // A sibling that gets another name does not make the numbers uncertain.
    let first = tree.get_node("Group/N0").unwrap();
    let rename = count(&mut tree, |t| {
        for i in 0..100 {
            t.node_mut(first).unwrap().name = format!("First{i}");
            t.add_child(group, Node::node2d("Coin"));
        }
    });
    assert!(rename.nodes_visited < 100 * 10, "{rename:?}");
    let free = count(&mut tree, |t| {
        for id in t.node(group).unwrap().children().to_vec() {
            t.queue_free(id);
        }
        t.physics_step(DT);
    });
    assert_eq!(tree.node_count(), 2);
    // Queueing, freeing, and the walks of the step before that.
    assert!(free.nodes_visited < 6000 * 8, "{free:?}");
}

#[test]
fn asking_for_siblings_while_they_are_freed_is_cheap() {
    /// Asks whether it was the last one.
    struct Asks;
    impl Script for Asks {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            let parent = ctx.tree.node(ctx.id).unwrap().parent().unwrap();
            assert!(!ctx.tree.node(parent).unwrap().children().is_empty());
        }
    }
    for backwards in [false, true] {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let group = tree.add_child(root, Node::node2d("Group"));
        let nodes = (0..2000).map(|_| Node::node2d("Enemy").with_script(Asks));
        let mut ids: Vec<NodeId> = nodes.map(|n| tree.add_child(group, n)).collect();
        frame(&mut tree);
        if backwards {
            ids.reverse();
        }
        let free = count(&mut tree, |t| {
            for id in ids {
                t.queue_free(id);
            }
            t.physics_step(DT);
        });
        assert_eq!(tree.node_count(), 2);
        assert!(free.nodes_visited < 2000 * 12, "{free:?}");
    }
}

#[test]
fn collision_pairs_are_counted() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let circle = Shape2D::Circle { radius: 4.0 };
    for i in 0..5 {
        tree.add_child(
            root,
            Node::static_body(format!("S{i}"), circle).with_position(vec2(i as f32 * 100.0, 0.0)),
        );
    }
    tree.physics_step(DT);
    let ray = count(&mut tree, |t| {
        t.intersect_ray(&RayQuery::new(vec2(0.0, -50.0), vec2(0.0, 50.0)))
            .expect("hits the first circle");
    });
    // The other circles are not near.
    assert_eq!(ray.pairs_tested, 1, "{ray:?}");
    assert_eq!(ray.boxes_tested, 5, "{ray:?}");

    // Two falling bodies meet each other and the first static one.
    for i in 0..2 {
        tree.add_child(
            root,
            Node::rigid_body(format!("R{i}"), circle).with_position(vec2(i as f32 * 7.0, -7.0)),
        );
    }
    tree.physics_step(DT);
    let step = count(&mut tree, |t| t.physics_step(DT));
    assert_eq!(step.pairs_tested, 3, "{step:?}");
}

/// Two circles of 8 px in a step: apart or touching, asleep or not, and put there
/// at once or later.
#[test]
fn only_rigid_bodies_that_may_touch_are_compared() {
    for (distance, sleeps, expected) in [
        (7.0, false, 1),
        (7.0, true, 0),
        (9.0, false, 0),
        (9.0, true, 0),
    ] {
        for moves in [false, true] {
            let mut tree = SceneTree::new();
            let root = tree.root();
            let circle = Shape2D::Circle { radius: 4.0 };
            let body = || {
                Node::rigid_body("R", circle).with_rigid(|b| {
                    (b.gravity_scale, b.sleeping) = (0.0, sleeps);
                })
            };
            tree.add_child(root, body());
            let at = vec2(distance, 0.0);
            let start = if moves { at * 2.0 } else { at };
            let other = tree.add_child(root, body().with_position(start));
            tree.flush_ready();
            assert!(tree.intersect_point(start, 1).contains(&other));
            tree.node_mut(other).unwrap().transform.position = at;
            let step = count(&mut tree, |t| t.physics_step(DT));
            let case = format!("{distance} px apart, sleeps: {sleeps}, moves: {moves}");
            assert_eq!(step.pairs_tested, expected, "{case}");
        }
    }
}

#[test]
fn draw_items_are_counted() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    for i in 0..7 {
        tree.add_child(
            root,
            Node::rect(format!("R{i}"), vec2(4.0, 4.0), Color::RED),
        );
    }
    let mut items = 0;
    let c = count(&mut tree, |t| items = t.draw_list().items.len());
    assert_eq!((c.draw_items, items), (7, 7));
}

#[test]
fn transforms_are_counted() {
    let mut tree = with_nodes(10);
    let node = tree.get_node("Group/N3").unwrap();
    let sibling = tree.get_node("Group/N4").unwrap();
    let c = count(&mut tree, |t| {
        t.global_transform(node);
        t.node_mut(node).unwrap().transform.position.x = 5.0;
        t.global_transform(sibling);
        t.global_transform(node);
        t.global_transform(node);
    });
    // One walk for each that found a change, however far up.
    assert_eq!((c.transforms_updated, c.transforms_walked), (0, 2));
    let update = count(&mut tree, |t| t.update_transforms());
    // Looked at and placed.
    assert_eq!((update.nodes_visited, update.transforms_updated), (2, 1));
}

#[test]
fn only_what_moved_is_updated() {
    for window in WINDOWS {
        let mut tree = with_nodes(1000);
        tree.set_viewport_size(window);
        // Once, if the window is another.
        frame(&mut tree);
        let idle = frame(&mut tree);
        assert_eq!((idle.transforms_updated, idle.transforms_walked), (0, 0));
        assert_eq!(idle.nodes_visited, WALKS * 1002);
        let moves = |tree: &mut SceneTree, path: &str| {
            let id = tree.get_node(path).unwrap();
            tree.node_mut(id).unwrap().transform.position.x += 1.0;
            frame(tree).transforms_updated
        };
        assert_eq!(moves(&mut tree, "Group/N500"), 1);
        let root = tree.root();
        let nodes = (0..100).map(|i| Node::node2d(format!("N{i}")));
        tree.add_child(root, Node::node2d("Other").with_children(nodes));
        frame(&mut tree);
        assert_eq!(moves(&mut tree, "Other"), 101);
        // Changed, but not its place.
        let id = tree.get_node("Other").unwrap();
        tree.node_mut(id).unwrap().visible = false;
        assert_eq!(frame(&mut tree).transforms_updated, 0);
    }
}

#[test]
fn every_node_is_updated_once() {
    let mut tree = SceneTree::new();
    let mut chain = vec![tree.root()];
    for _ in 0..100 {
        let id = tree.add_child(chain[chain.len() - 1], Node::node2d("N"));
        chain.push(id);
    }
    frame(&mut tree);
    // The deepest first, and one more than once.
    for &id in chain[1..].iter().rev().chain([&chain[50]]) {
        tree.node_mut(id).unwrap().transform.position.x += 1.0;
    }
    let update = count(&mut tree, |t| t.update_transforms());
    assert_eq!(update.transforms_updated, 100);
    let at = tree.node(chain[100]).unwrap().global_position();
    assert_eq!(at, vec2(101.0, 0.0));
}

/// Nodes that had no children when they changed, but have some by the update.
#[test]
fn nodes_that_got_children_are_updated_once() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let nodes = (0..100).map(|i| Node::node2d(format!("N{i}")));
    let ids: Vec<NodeId> = nodes.map(|n| tree.add_child(root, n)).collect();
    frame(&mut tree);
    for &id in ids.iter().rev() {
        tree.node_mut(id).unwrap().transform.position.x += 1.0;
    }
    for pair in ids.windows(2) {
        tree.reparent(pair[1], pair[0]);
    }
    let level = (0..200).map(|i| Node::node2d(format!("L{i}")));
    let level = Node::node2d("Level").with_children(level);
    let level = tree.add_child(ids[99], level);
    let update = count(&mut tree, |t| t.update_transforms());
    assert_eq!(update.transforms_updated, 100 + 201);
    let last = tree.node(level).unwrap().children()[199];
    let at = tree.node(last).unwrap().global_position();
    assert_eq!(at, vec2(100.0, 0.0));
}

/// Things that look at where they are all the time, but stay there.
#[test]
fn what_stays_in_place_updates_nothing() {
    let circle = Shape2D::Circle { radius: 4.0 };
    let buttons = |n: usize| {
        let button = |i| Node::button(format!("B{i}"), "Ok", vec2(50.0, 20.0));
        (0..n).map(button)
    };
    let nod = Animation::new(1.0).value_track("..:position", [(0.0, Vec2::ZERO)]);
    let player = rge_core::AnimationPlayer::new().with_animation("nod", nod);
    let build = |tree: &mut SceneTree| {
        let root = tree.root();
        let list = Node::vbox("List").with_children(buttons(20));
        let rows = Node::scroll_container("Scroll", vec2(80.0, 90.0)).with_child(list);
        let hud = Node::canvas_layer("Hud", 1).with_follow_safe_area(true);
        let floor = Shape2D::Rect {
            size: vec2(900.0, 20.0),
        };
        let bodies = (0..20).map(|i| {
            let at = vec2(i as f32 * 20.0 - 200.0, -14.0);
            Node::rigid_body(format!("R{i}"), circle).with_position(at)
        });
        let still = [
            hud.with_child(rows).with_children(buttons(5)),
            Node::static_body("Floor", floor).with_children(bodies),
            Node::timer("Timer", 0.1, false, true),
            Node::node2d("Animated").with_child(Node::animation_player("P", player.clone())),
            Node::raycast("Ray", vec2(0.0, 50.0)),
            Node::path_follow("Follow"),
            Node::camera("Camera"),
        ];
        for node in still {
            tree.add_child(root, node);
        }
    };
    for window in WINDOWS {
        let mut tree = SceneTree::new();
        tree.set_viewport_size(window);
        let safe = Rect2::new(vec2(20.0, 0.0), window - vec2(40.0, 10.0));
        tree.set_window_safe_area(Some(safe));
        build(&mut tree);
        // Until the bodies sleep.
        for _ in 0..120 {
            frame(&mut tree);
        }
        let c = frame(&mut tree);
        assert_eq!((c.transforms_updated, c.transforms_walked), (0, 0));
        assert!(c.nodes_visited > tree.node_count() as u64);
    }
}

#[test]
fn slides_and_rays_do_not_walk_up_for_each_body() {
    struct Walks;
    impl Script for Walks {
        fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
            ctx.body().velocity = vec2(30.0, 60.0);
            ctx.move_and_slide(delta);
        }
    }
    let circle = Shape2D::Circle { radius: 4.0 };
    let at = |i: usize, y: f32| vec2(i as f32 * 20.0, y);
    let characters = 30;
    for window in WINDOWS {
        let mut tree = SceneTree::new();
        tree.set_viewport_size(window);
        let root = tree.root();
        let bodies =
            (0..50).map(|i| Node::static_body(format!("S{i}"), circle).with_position(at(i, 40.0)));
        tree.add_child(root, Node::node2d("Bodies").with_children(bodies));
        let rays = (0..50)
            .map(|i| Node::raycast(format!("R{i}"), vec2(0.0, 60.0)).with_position(at(i, 0.0)));
        tree.add_child(root, Node::node2d("Rays").with_children(rays));
        frame(&mut tree);
        let c = frame(&mut tree);
        assert_eq!((c.transforms_updated, c.transforms_walked), (0, 0));
        let walkers = (0..characters).map(|i| {
            let body = Node::character_body(format!("C{i}"), circle);
            body.with_position(at(i, 0.0)).with_script(Walks)
        });
        tree.add_child(root, Node::node2d("Characters").with_children(walkers));
        frame(&mut tree);
        let c = frame(&mut tree);
        assert_eq!(
            (c.transforms_updated, c.transforms_walked),
            (characters as u64, 0)
        );
    }
}

#[test]
fn asking_for_the_own_position_is_no_change() {
    struct Asks(bool);
    impl Script for Asks {
        fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
            if self.0 {
                assert_eq!(ctx.position(), Vec2::ZERO);
                assert_eq!(ctx.global_position(), Vec2::ZERO);
            }
        }
    }
    let [quiet, asking] = [false, true].map(|asks| {
        let mut tree = SceneTree::new();
        let root = tree.root();
        for i in 0..100 {
            tree.add_child(root, Node::node2d(format!("N{i}")).with_script(Asks(asks)));
        }
        frame(&mut tree);
        frame(&mut tree)
    });
    assert_eq!(quiet, asking);
    assert_eq!(asking.transforms_updated, 0);
}

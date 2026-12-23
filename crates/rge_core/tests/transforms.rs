//! Where nodes are: `NodeData::global_position` as of the last update, and
//! `SceneTree::global_transform` with every change since. Both must be right at
//! every moment, however little the engine computes.

#[path = "random_scenes/reference.rs"]
mod reference;

use std::cell::Cell;
use std::rc::Rc;

use reference::{check_current, check_stored, is_same};
use rge_core::prelude::*;
use rge_core::{Affine2, CanvasView, Spatial2D, TweenValue};

const DT: f32 = 1.0 / 60.0;
const WINDOW: Vec2 = vec2(400.0, 200.0);

fn rect(name: &str) -> Node {
    Node::rect(name, vec2(4.0, 4.0), Color::WHITE)
}

fn tree() -> SceneTree {
    let mut tree = SceneTree::new();
    tree.set_viewport_size(WINDOW);
    tree
}

fn safe_area(left: f32) -> Option<Rect2> {
    Some(Rect2::new(vec2(left, 8.0), vec2(300.0, 150.0)))
}

/// Where the last update left a node.
fn stored(tree: &SceneTree, id: NodeId) -> Vec2 {
    tree.node(id).unwrap().global_position()
}

fn current(tree: &SceneTree, id: NodeId) -> Vec2 {
    tree.global_transform(id).translation
}

fn check_all_current(tree: &SceneTree) {
    for id in tree.tree_order() {
        check_current(tree, id);
    }
}

fn update(tree: &mut SceneTree) {
    tree.update_transforms();
    check_stored(tree);
    check_all_current(tree);
}

/// Makes a change that only `global_transform` tells until the next update.
fn change(tree: &mut SceneTree, f: impl FnOnce(&mut SceneTree)) {
    let all = tree.tree_order();
    // As text, where NaN is NaN.
    let places = |t: &SceneTree| -> Vec<String> {
        let places = all.iter().map(|&id| stored(t, id).to_string());
        places.collect()
    };
    let before = places(tree);
    f(tree);
    check_all_current(tree);
    assert_eq!(before, places(tree), "nothing is stored before the update");
    update(tree);
}

fn set_follow(tree: &mut SceneTree, layer: NodeId, on: bool) {
    match &mut tree.node_mut(layer).unwrap().kind {
        NodeKind::CanvasLayer {
            follow_safe_area, ..
        } => *follow_safe_area = on,
        _ => panic!("no layer"),
    }
}

/// A layer with a direct child without an anchor, which has an anchored one,
/// and a direct child with an anchor.
fn hud(tree: &mut SceneTree, parent: NodeId, follow: bool) -> [NodeId; 4] {
    let layer = Node::canvas_layer("Hud", 1).with_follow_safe_area(follow);
    let layer = tree.add_child(parent, layer.with_position(vec2(2.0, 1.0)));
    let panel = tree.add_child(layer, rect("Panel").with_position(vec2(10.0, 10.0)));
    let corner = rect("Corner").with_anchor(vec2(1.0, 1.0));
    let deep = tree.add_child(panel, rect("Deep").with_anchor(vec2(1.0, 0.0)));
    let corner = tree.add_child(layer, corner.with_position(vec2(-5.0, -5.0)));
    [layer, panel, deep, corner]
}

#[test]
fn a_move_is_stored_at_the_next_update() {
    let mut tree = tree();
    let root = tree.root();
    let parent = tree.add_child(root, Node::node2d("Parent"));
    let child = tree.add_child(parent, rect("Child").with_position(vec2(5.0, 0.0)));
    let other = tree.add_child(root, rect("Other"));
    update(&mut tree);
    change(&mut tree, |t| {
        t.node_mut(parent).unwrap().transform.position = vec2(10.0, 20.0);
        assert_eq!(current(t, child), vec2(15.0, 20.0));
        assert_eq!(stored(t, child), vec2(5.0, 0.0));
    });
    assert_eq!(stored(&tree, child), vec2(15.0, 20.0));
    // Parent and child in one go, the child first.
    change(&mut tree, |t| {
        t.node_mut(child).unwrap().transform.position.y = 1.0;
        t.node_mut(parent).unwrap().transform.scale = vec2(2.0, 4.0);
        assert_eq!(current(t, child), vec2(20.0, 24.0));
    });
    assert_eq!(stored(&tree, child), vec2(20.0, 24.0));
    assert_eq!(stored(&tree, other), Vec2::ZERO);
    // There and back: nothing to do.
    change(&mut tree, |t| {
        t.node_mut(parent).unwrap().transform.position.x = 7.0;
        assert_eq!(current(t, child), vec2(17.0, 24.0));
        t.node_mut(parent).unwrap().transform.position.x = 10.0;
    });
    assert_eq!(stored(&tree, child), vec2(20.0, 24.0));
}

#[test]
fn a_sound_gets_and_loses_its_place() {
    let mut tree = tree();
    let root = tree.root();
    let parent = tree.add_child(root, Node::node2d("P").with_position(vec2(10.0, 0.0)));
    let sound = Node::audio_player_2d("Sound", SoundId(0)).with_position(vec2(3.0, 0.0));
    let sound = tree.add_child(parent, sound);
    let child = tree.add_child(sound, rect("Child").with_position(vec2(1.0, 0.0)));
    update(&mut tree);
    for (spatial, at) in [(None, 1.0), (Some(Box::<Spatial2D>::default()), 14.0)] {
        change(&mut tree, |t| {
            match &mut t.node_mut(sound).unwrap().kind {
                NodeKind::AudioStreamPlayer { spatial: s, .. } => *s = spatial,
                _ => unreachable!(),
            }
            assert_eq!(current(t, child).x, at);
        });
        assert_eq!(stored(&tree, child).x, at);
    }
}

#[test]
fn a_layer_starts_and_stops_following_the_safe_area() {
    let mut tree = tree();
    let root = tree.root();
    let [layer, panel, deep, corner] = hud(&mut tree, root, false);
    tree.set_window_safe_area(safe_area(20.0));
    update(&mut tree);
    let places = |t: &SceneTree| [panel, deep, corner].map(|id| current(t, id));
    let whole = [vec2(12.0, 11.0), vec2(412.0, 11.0), vec2(397.0, 196.0)];
    let safe = [vec2(32.0, 19.0), vec2(332.0, 19.0), vec2(317.0, 154.0)];
    assert_eq!(places(&tree), whole);
    for (follow, expected) in [(true, safe), (false, whole)] {
        change(&mut tree, |t| {
            set_follow(t, layer, follow);
            assert_eq!(places(t), expected);
        });
        assert_eq!([panel, deep, corner].map(|id| stored(&tree, id)), expected);
    }
}

#[test]
fn a_node_becomes_another_kind() {
    let mut tree = tree();
    let root = tree.root();
    let parent = tree.add_child(root, Node::node2d("P").with_position(vec2(10.0, 0.0)));
    let id = tree.add_child(parent, rect("N").with_position(vec2(5.0, 0.0)));
    let child = tree.add_child(id, rect("Child").with_anchor(vec2(1.0, 0.0)));
    tree.set_window_safe_area(safe_area(20.0));
    update(&mut tree);
    let layer = |follow_safe_area| NodeKind::CanvasLayer {
        layer: 0,
        follow_safe_area,
    };
    let kinds = [
        (NodeKind::Node, 400.0),
        (layer(true), 5.0 + 20.0 + 300.0),
        (NodeKind::Node2D, 10.0 + 5.0 + 400.0),
        (layer(false), 5.0 + 400.0),
        (NodeKind::Node, 400.0),
    ];
    for (kind, at) in kinds {
        change(&mut tree, |t| {
            t.node_mut(id).unwrap().kind = kind;
            assert_eq!(current(t, child).x, at);
        });
        assert_eq!(stored(&tree, child).x, at);
    }
}

#[test]
fn anchors_follow_the_window() {
    let mut tree = tree();
    let root = tree.root();
    let [_, panel, deep, corner] = hud(&mut tree, root, true);
    let plain = tree.add_child(root, rect("Plain").with_anchor(vec2(0.5, 1.0)));
    update(&mut tree);
    // This one updates by itself.
    tree.set_window_safe_area(safe_area(20.0));
    check_stored(&tree);
    check_all_current(&tree);
    assert_eq!(stored(&tree, panel), vec2(32.0, 19.0));
    assert_eq!(stored(&tree, deep), vec2(332.0, 19.0));
    // The window ends within the safe area.
    change(&mut tree, |t| {
        t.set_window_size(vec2(220.0, 100.0), 1.0);
        assert_eq!(current(t, plain), vec2(110.0, 100.0));
        assert_eq!(current(t, corner), vec2(217.0, 96.0));
        assert_eq!(current(t, panel), vec2(32.0, 19.0));
        assert_eq!(current(t, deep), vec2(232.0, 19.0));
    });
    // Two units per pixel move the safe area's corner too.
    change(&mut tree, |t| {
        t.set_content_scale(ContentScale::default().with_factor(0.5));
        assert_eq!(current(t, plain), vec2(220.0, 200.0));
        assert_eq!(current(t, panel), vec2(52.0, 27.0));
        assert_eq!(current(t, deep), vec2(452.0, 27.0));
    });
    change(&mut tree, |t| {
        t.set_content_scale(ContentScale::default());
        t.set_window_size(WINDOW, 1.0);
    });
    tree.set_window_safe_area(None);
    check_stored(&tree);
    check_all_current(&tree);
    assert_eq!(stored(&tree, deep), vec2(412.0, 11.0));
    change(&mut tree, |t| {
        t.node_mut(plain).unwrap().anchor = Some(vec2(0.25, 0.5));
        assert_eq!(current(t, plain), WINDOW * vec2(0.25, 0.5));
    });
}

/// The four things that a new node is placed by as they are at that moment.
#[derive(Clone, Copy, Debug)]
enum Live {
    Window,
    Scale,
    SafeArea,
    Follow,
}

impl Live {
    const ALL: [Live; 4] = [Live::Window, Live::Scale, Live::SafeArea, Live::Follow];

    fn set(self, tree: &mut SceneTree, layer: NodeId, changed: bool) {
        match self {
            Live::Window if changed => tree.set_window_size(vec2(200.0, 100.0), 1.0),
            Live::Window => tree.set_window_size(WINDOW, 1.0),
            Live::Scale => {
                let factor = if changed { 2.0 } else { 1.0 };
                tree.set_content_scale(ContentScale::default().with_factor(factor));
            }
            Live::SafeArea => {
                tree.set_window_safe_area(safe_area(if changed { 40.0 } else { 20.0 }))
            }
            Live::Follow => set_follow(tree, layer, !changed),
        }
    }
}

#[test]
fn nodes_placed_while_something_was_different_are_corrected() {
    let anchored = || rect("New").with_anchor(vec2(1.0, 1.0));
    let circle = Shape2D::Circle { radius: 4.0 };
    for live in Live::ALL {
        // Under the layer itself, and under a child of it.
        for depth in 0..2 {
            // Added, moved to another parent, or moved along.
            for how in 0..3 {
                let mut tree = tree();
                let root = tree.root();
                tree.set_window_safe_area(safe_area(20.0));
                let [layer, panel, ..] = hud(&mut tree, root, true);
                let parent = [layer, panel][depth];
                let moved = tree.add_child(root, anchored().with_child(anchored()));
                let body = Node::character_body("Body", circle).with_anchor(vec2(0.5, 0.5));
                let body = tree.add_child(parent, body.with_child(anchored()));
                update(&mut tree);
                live.set(&mut tree, layer, true);
                let placed = match how {
                    0 => tree.add_child(parent, anchored().with_child(anchored())),
                    1 => {
                        tree.reparent(moved, parent);
                        moved
                    }
                    _ => {
                        tree.body_mut(body).unwrap().velocity = vec2(60.0, 0.0);
                        tree.move_and_slide(body, 1.0);
                        body
                    }
                };
                let context = format!("{live:?}, depth {depth}, how {how}");
                check_all_current(&tree);
                let before = stored(&tree, placed);
                // One placed below one that was placed.
                let below = tree.add_child(placed, anchored());
                check_all_current(&tree);
                live.set(&mut tree, layer, false);
                check_all_current(&tree);
                if !matches!(live, Live::SafeArea) {
                    assert_eq!(stored(&tree, placed), before, "{context}");
                    assert_ne!(current(&tree, placed), before, "{context}");
                }
                update(&mut tree);
                assert_eq!(stored(&tree, below), current(&tree, below), "{context}");
            }
        }
    }
}

#[test]
fn a_child_added_to_a_moved_parent_is_stored_at_the_old_place() {
    struct Adds;
    impl Script for Adds {
        fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
            ctx.set_position(vec2(100.0, 0.0));
            let id = ctx.add_child(rect("New").with_position(vec2(1.0, 0.0)));
            assert_eq!(stored(ctx.tree, id), vec2(11.0, 0.0));
            assert_eq!(current(ctx.tree, id), vec2(101.0, 0.0));
            check_all_current(ctx.tree);
        }
    }
    let mut tree = tree();
    let root = tree.root();
    let parent = Node::node2d("Parent").with_position(vec2(10.0, 0.0));
    let parent = tree.add_child(root, parent.with_script(Adds));
    tree.physics_step(DT);
    tree.process_step(DT);
    check_stored(&tree);
    let new = tree.node(parent).unwrap().children()[0];
    assert_eq!(stored(&tree, new), vec2(101.0, 0.0));
}

#[test]
fn a_number_used_again_does_not_keep_the_old_place() {
    let mut tree = tree();
    let root = tree.root();
    let [a, b] = [10.0, 20.0].map(|x| {
        let node = Node::node2d("P").with_position(vec2(x, 0.0));
        tree.add_child(root, node)
    });
    let child = || rect("Child").with_position(vec2(1.0, 0.0));
    let old = tree.add_child(a, child());
    update(&mut tree);
    // Still noted as changed when it is freed.
    tree.node_mut(old).unwrap().transform.position.x = 2.0;
    tree.queue_free(old);
    tree.process_step(DT);
    tree.node_mut(b).unwrap().transform.position.x = 30.0;
    let new = tree.add_child(b, child());
    assert!(tree.node(old).is_none());
    assert_eq!(stored(&tree, new), vec2(21.0, 0.0));
    assert_eq!(current(&tree, new), vec2(31.0, 0.0));
    // A handle to the old one changes nothing.
    assert!(tree.node_mut(old).is_none());
    update(&mut tree);
    assert_eq!(stored(&tree, new), vec2(31.0, 0.0));
    assert_eq!(current(&tree, old), Vec2::ZERO);
}

/// The old handle notes the number, not the node that has it now.
#[test]
fn a_handle_to_a_freed_node_does_not_hide_a_change() {
    let mut tree = tree();
    let root = tree.root();
    let old = tree.add_child(root, rect("Old"));
    tree.queue_free(old);
    tree.process_step(DT);
    let child = rect("Child").with_position(vec2(1.0, 0.0));
    let new = tree.add_child(root, Node::node2d("New").with_child(child));
    let child = tree.node(new).unwrap().children()[0];
    update(&mut tree);
    change(&mut tree, |t| {
        assert!(t.node_mut(old).is_none());
        t.node_mut(new).unwrap().transform.position.x = 10.0;
        assert_eq!(current(t, child), vec2(11.0, 0.0));
    });
    assert_eq!(stored(&tree, child), vec2(11.0, 0.0));
}

#[test]
fn a_node_left_outside_the_tree_keeps_its_stored_place() {
    /// Leaves a node behind that is in no tree.
    struct Leaves(Rc<Cell<Option<NodeId>>>);
    impl Script for Leaves {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            let node = rect("Late").with_position(vec2(1.0, 0.0));
            self.0
                .set(Some(ctx.add_child(node.with_child(rect("Below")))));
        }
    }
    let mut tree = tree();
    let root = tree.root();
    let late = Rc::new(Cell::new(None));
    let parent = Node::node2d("Parent").with_position(vec2(10.0, 0.0));
    let parent = tree.add_child(root, parent.with_script(Leaves(late.clone())));
    update(&mut tree);
    tree.queue_free(parent);
    tree.process_step(DT);
    let late = late.get().unwrap();
    let below = tree.node(late).unwrap().children()[0];
    let check = |tree: &SceneTree, at: [f32; 2]| {
        for id in [late, below] {
            check_current(tree, id);
            assert_eq!([stored(tree, id).x, current(tree, id).x], at);
        }
    };
    // Its parent is gone, but no update gets to it.
    check(&tree, [11.0, 1.0]);
    tree.node_mut(late).unwrap().transform.position.x = 2.0;
    update(&mut tree);
    check(&tree, [11.0, 2.0]);
    let new = tree.add_child(late, rect("New"));
    assert_eq!([stored(&tree, new).x, current(&tree, new).x], [11.0, 2.0]);
    let home = Node::node2d("Home").with_position(vec2(50.0, 0.0));
    let home = tree.add_child(root, home);
    tree.reparent(late, home);
    check(&tree, [52.0, 52.0]);
    update(&mut tree);
    check(&tree, [52.0, 52.0]);
    assert_eq!(stored(&tree, new).x, 52.0);
}

/// Probably a bug, but it is how it is: a layer below one that follows the
/// safe area is stored within the window, and computed within the safe area.
#[test]
fn a_layer_in_a_safe_layer_has_two_places() {
    let mut tree = tree();
    let root = tree.root();
    let [outer, panel, ..] = hud(&mut tree, root, true);
    let mut inner = Vec::new();
    for parent in [outer, panel] {
        let layer = Node::canvas_layer("Inner", 2).with_anchor(vec2(1.0, 0.0));
        let layer = tree.add_child(parent, layer);
        let child = tree.add_child(layer, rect("Child").with_position(vec2(1.0, 0.0)));
        inner.push([layer, child]);
    }
    let check = |tree: &SceneTree, now: [f32; 2]| {
        for (ids, now) in inner.iter().zip(now) {
            assert_eq!(ids.map(|id| stored(tree, id).x), [400.0, 401.0]);
            assert_eq!(ids.map(|id| current(tree, id).x), [now, now + 1.0]);
        }
    };
    update(&mut tree);
    check(&tree, [400.0, 400.0]);
    tree.set_window_safe_area(safe_area(20.0));
    check_stored(&tree);
    // Directly below the outer layer, the area's corner counts too.
    check(&tree, [320.0, 300.0]);
    change(&mut tree, |t| set_follow(t, outer, false));
    check(&tree, [400.0, 400.0]);
    change(&mut tree, |t| set_follow(t, outer, true));
    check(&tree, [320.0, 300.0]);
    tree.set_window_safe_area(None);
    update(&mut tree);
    check(&tree, [400.0, 400.0]);
}

#[test]
fn the_root_can_have_a_place() {
    let mut tree = tree();
    let root = tree.root();
    let child = tree.add_child(root, rect("Child").with_position(vec2(1.0, 0.0)));
    update(&mut tree);
    change(&mut tree, |t| {
        let root = t.node_mut(root).unwrap();
        root.kind = NodeKind::Node2D;
        root.transform.position = vec2(10.0, 0.0);
        root.anchor = Some(vec2(1.0, 0.0));
        assert_eq!(current(t, child), vec2(411.0, 0.0));
    });
    assert_eq!(stored(&tree, child), vec2(411.0, 0.0));
    change(&mut tree, |t| t.set_viewport_size(vec2(100.0, 100.0)));
    assert_eq!(stored(&tree, child), vec2(111.0, 0.0));
    change(&mut tree, |t| {
        t.node_mut(root).unwrap().kind = NodeKind::Node
    });
    assert_eq!(stored(&tree, child), vec2(1.0, 0.0));
}

/// A root that slides is placed by the window of that moment, like any body.
#[test]
fn a_root_that_slid_while_something_was_different_is_corrected() {
    let circle = Shape2D::Circle { radius: 4.0 };
    let mut other = SceneTree::new();
    let body = other.add_child(other.root(), Node::character_body("Body", circle));
    let body = other.node(body).unwrap().kind.clone();
    for live in [Live::Window, Live::Scale] {
        let mut tree = tree();
        let root = tree.root();
        tree.node_mut(root).unwrap().kind = body.clone();
        let [layer, ..] = hud(&mut tree, root, true);
        let child = tree.add_child(root, rect("Child").with_anchor(vec2(1.0, 1.0)));
        update(&mut tree);
        live.set(&mut tree, layer, true);
        tree.move_and_slide(root, 1.0);
        check_all_current(&tree);
        assert_ne!(stored(&tree, child), WINDOW, "{live:?}");
        live.set(&mut tree, layer, false);
        check_all_current(&tree);
        update(&mut tree);
        assert_eq!(stored(&tree, child), WINDOW, "{live:?}");
    }
}

#[test]
fn tweens_move_what_is_below_too() {
    let mut tree = tree();
    let root = tree.root();
    let parent = tree.add_child(root, Node::node2d("Parent"));
    let child = tree.add_child(parent, rect("Child").with_position(vec2(4.0, 0.0)));
    update(&mut tree);
    let to: [(&str, TweenValue, Vec2); 4] = [
        ("position", vec2(8.0, 16.0).into(), vec2(12.0, 16.0)),
        ("position:x", 0.0.into(), vec2(4.0, 16.0)),
        ("scale", vec2(2.0, 1.0).into(), vec2(8.0, 16.0)),
        ("rotation", std::f32::consts::PI.into(), vec2(-8.0, 16.0)),
    ];
    for (property, value, at) in to {
        let tween = tree.create_tween(parent);
        tween.tween_property(parent, property, value, 0.5);
        for _ in 0..3 {
            tree.process_step(0.25);
            check_stored(&tree);
            check_all_current(&tree);
        }
        assert!(stored(&tree, child).distance(at) < 0.001, "{property}");
    }
}

#[test]
fn odd_numbers_are_told_apart() {
    let mut tree = tree();
    let root = tree.root();
    let parent = tree.add_child(root, Node::node2d("Parent"));
    let child = tree.add_child(parent, rect("Child").with_position(vec2(1.0, 1.0)));
    update(&mut tree);
    change(&mut tree, |t| {
        t.node_mut(parent).unwrap().transform.position.x = f32::NAN;
        assert!(current(t, child).x.is_nan());
    });
    change(&mut tree, |t| {
        t.node_mut(parent).unwrap().transform.position.x = 0.0;
        t.node_mut(parent).unwrap().transform.scale = Vec2::ZERO;
    });
    // 0 and -0 are equal, but turn numbers the other way.
    let x_axis = |t: &SceneTree| t.global_transform(parent).matrix2.x_axis.x;
    assert!(x_axis(&tree).is_sign_positive());
    change(&mut tree, |t| {
        t.node_mut(parent).unwrap().transform.scale = vec2(-0.0, 0.0);
        assert!(x_axis(t).is_sign_negative());
    });
    assert!(x_axis(&tree).is_sign_negative());
    change(&mut tree, |t| {
        t.node_mut(parent).unwrap().transform.rotation = -0.0;
        t.node_mut(child).unwrap().anchor = Some(vec2(-0.0, 0.0));
    });
}

#[test]
fn containers_and_new_orders_move_nothing_else() {
    let mut tree = tree();
    let root = tree.root();
    let buttons = ["A", "B", "C"].map(|n| {
        let button = Node::button(n, "Ok", vec2(50.0, 20.0));
        button.with_child(rect("Mark").with_position(vec2(1.0, 1.0)))
    });
    let list = Node::vbox("List").with_position(vec2(30.0, 30.0));
    let list = tree.add_child(root, list.with_children(buttons));
    for _ in 0..3 {
        // Writes the same positions again.
        tree.physics_step(DT);
        tree.process_step(DT);
        check_stored(&tree);
        check_all_current(&tree);
    }
    let [a, b, c] = tree.node(list).unwrap().children()[..] else {
        unreachable!();
    };
    let y = |t: &SceneTree| [a, b, c].map(|id| stored(t, id).y);
    let old = y(&tree);
    change(&mut tree, |t| t.move_child(c, 0));
    assert_eq!(y(&tree), old, "the container has not run yet");
    tree.process_step(DT);
    check_stored(&tree);
    assert_eq!(y(&tree), [old[1], old[2], old[0]]);
}

#[test]
fn trees_do_not_mix_up_their_windows() {
    let circle = Shape2D::Circle { radius: 4.0 };
    let build = |window: Vec2| {
        let mut tree = SceneTree::new();
        tree.set_viewport_size(window);
        let settings = tree.physics_settings_mut();
        settings.gravity = Vec2::ZERO;
        let root = tree.root();
        tree.add_child(
            root,
            Node::static_body("A", circle).with_position(vec2(100.0, 50.0)),
        );
        // 200 from the left, until the window changes.
        let side = Node::node2d("Side").with_anchor(vec2(1.0, 0.0));
        let b = Node::rigid_body("B", circle).with_position(vec2(200.0 - window.x, 50.0));
        tree.add_child(root, side.with_child(b));
        let joint = Node::pin_joint("Joint", "../A", "../Side/B");
        tree.add_child(root, joint.with_position(vec2(150.0, 50.0)));
        hud(&mut tree, root, true);
        tree.set_window_safe_area(safe_area(20.0));
        tree.physics_step(DT);
        tree.process_step(DT);
        tree.debug.show_collision = true;
        tree
    };
    let mut one = build(WINDOW);
    let mut two = build(vec2(600.0, 300.0));
    let picture = one.textures.create_rgba(1, 1, vec![0; 4], true);
    let node = |t: &SceneTree, name: &str| t.get_node(name).unwrap();
    for i in 0..4 {
        let y = 60.0 + i as f32 * 8.0;
        for tree in [&mut one, &mut two] {
            let (a, panel) = (node(tree, "A"), node(tree, "Hud/Panel"));
            tree.node_mut(a).unwrap().transform.position.y = y;
            tree.node_mut(panel).unwrap().transform.position.x = y;
        }
        let all = two.tree_order();
        let places = |t: &SceneTree| -> Vec<[Vec2; 2]> {
            let places = all.iter().map(|&id| [stored(t, id), current(t, id)]);
            places.collect()
        };
        let before = places(&two);
        let view = CanvasView {
            size: vec2(200.0, 100.0),
            scale: 1.0,
            center: Vec2::ZERO,
            zoom: 1.0,
        };
        let list = two.draw_list_in(view);
        one.draw_scene(picture, &mut two, view);
        assert_eq!(places(&two), before);
        check_all_current(&one);
        check_all_current(&two);
        // The joint is drawn from A, where it is now, to B in the picture's
        // window, 400 less wide.
        let b = vec2(150.0 - 400.0, 50.0);
        let length = b.distance(vec2(150.0, y));
        let is_joint = |t: Affine2| (t.matrix2.x_axis.length() - length).abs() < 0.01;
        let found = list.items.iter().any(|i| is_joint(i.transform));
        assert!(found, "no line of {length}");
        // Only one of them is updated now.
        update(&mut one);
        check_all_current(&two);
        assert_eq!(places(&two), before);
        update(&mut two);
    }
    let same = |t: &SceneTree| t.global_transform(node(t, "Hud/Panel/Deep"));
    assert!(!is_same(same(&one), Affine2::IDENTITY));
    assert_eq!(same(&one), same(&two), "one safe area");
}

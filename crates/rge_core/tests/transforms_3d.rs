//! Where 3D nodes are: `SceneTree::global_transform_3d` with every change so
//! far, however little the engine computes.

#[path = "random_scenes/mixed_3d.rs"]
mod mixed_3d;
#[path = "random_scenes/reference.rs"]
mod reference;

use std::cell::Cell;
use std::rc::Rc;

use mixed_3d::{check_current_3d, check_stored_3d};
use rge_core::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn at(x: f32, y: f32, z: f32) -> Transform3D {
    Transform3D::from_position(vec3(x, y, z))
}

fn node(name: &str, x: f32) -> Node {
    Node::node3d(name).with_transform_3d(at(x, 0.0, 0.0))
}

/// The global x of a node, whose place is checked too.
fn x(tree: &SceneTree, id: NodeId) -> f32 {
    check_current_3d(tree, id);
    tree.global_transform_3d(id).translation.x
}

fn update(tree: &mut SceneTree) {
    tree.update_transforms();
    check_stored_3d(tree);
}

/// How many global transforms are computed and stored by an update.
fn updated(tree: &mut SceneTree) -> u64 {
    let before = tree.counters();
    update(tree);
    tree.counters().since(before).transforms_updated
}

fn set_kind(tree: &mut SceneTree, id: NodeId, kind: NodeKind) {
    tree.node_mut(id).unwrap().kind = kind;
}

/// Does something to a tree, and checks a place before the update and after.
fn change(tree: &mut SceneTree, id: NodeId, expected: f32, f: impl FnOnce(&mut SceneTree)) {
    f(tree);
    assert_eq!(x(tree, id), expected, "before the update");
    update(tree);
    assert_eq!(x(tree, id), expected, "after the update");
}

#[test]
fn random_trees_are_right_at_every_moment() {
    for seed in 0..24 {
        mixed_3d::play(seed);
    }
}

#[test]
fn parents_move_turn_and_scale_what_is_below() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let parent = tree.add_child(root, node("Parent", 10.0));
    let child = tree.add_child(parent, node("Child", 1.0));
    let deep = tree.add_child(
        child,
        Node::node3d("Deep").with_transform_3d(at(0.0, 0.0, -2.0)),
    );
    assert_eq!(x(&tree, deep), 11.0);
    update(&mut tree);
    assert_eq!(x(&tree, deep), 11.0);
    let t = tree.transform_3d_mut(parent).unwrap();
    // A quarter to the left: X points to -Z, and -Z to -X.
    *t = Transform3D::from_euler(t.position, vec3(0.0, 90f32.to_radians(), 0.0));
    t.scale = vec3(3.0, 1.0, 1.0);
    for _ in 0..2 {
        let global = tree.global_transform_3d(deep).translation;
        assert!(global.abs_diff_eq(vec3(8.0, 0.0, -3.0), 1e-5), "{global}");
        update(&mut tree);
    }
}

#[test]
fn only_a_parent_in_3d_moves_a_node() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let top = tree.add_child(root, node("Top", 10.0));
    for between in [Node::node("Plain"), Node::node2d("Flat")] {
        let between = tree.add_child(top, between.with_position(vec2(5.0, 5.0)));
        let below = tree.add_child(between, node("Below", 1.0));
        assert_eq!(x(&tree, below), 1.0);
        update(&mut tree);
        change(&mut tree, below, 1.0, |t| {
            t.transform_3d_mut(top).unwrap().position.x += 1.0;
        });
        // And a 3D parent moves nothing in 2D.
        let flat = Node::node2d("In2D").with_position(vec2(3.0, 4.0));
        let flat = tree.add_child(top, flat);
        assert_eq!(tree.global_transform(flat).translation, vec2(3.0, 4.0));
        update(&mut tree);
        assert_eq!(tree.node(flat).unwrap().global_position(), vec2(3.0, 4.0));
        assert_eq!(tree.global_transform_3d(flat), Affine3::IDENTITY);
        assert_eq!(tree.transform_3d(flat), None);
        assert!(tree.transform_3d_mut(flat).is_none());
        tree.set_transform_3d(flat, at(1.0, 1.0, 1.0));
        assert_eq!(tree.transform_3d(flat), None);
    }
}

#[test]
fn a_node_becomes_3d_and_stops_being_it() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let top = tree.add_child(root, node("Top", 100.0));
    let id = tree.add_child(top, node("N", 10.0));
    let child = tree.add_child(id, node("Child", 1.0));
    let deep = tree.add_child(child, node("Deep", 0.5));
    update(&mut tree);
    for other in [NodeKind::Node2D, NodeKind::Node] {
        change(&mut tree, deep, 1.5, |t| set_kind(t, id, other.clone()));
        assert_eq!(x(&tree, id), 0.0);
        // It keeps its transform for when it is 3D again.
        change(&mut tree, deep, 111.5, |t| {
            set_kind(t, id, NodeKind::Node3D)
        });
        // Both at once: nothing happened.
        change(&mut tree, deep, 111.5, |t| {
            set_kind(t, id, other.clone());
            assert_eq!(x(t, deep), 1.5);
            set_kind(t, id, NodeKind::Node3D);
        });
    }
    // One that never was 3D has no transform yet.
    let plain = tree.add_child(top, Node::node("Plain"));
    let below = tree.add_child(plain, node("Below", 2.0));
    update(&mut tree);
    assert_eq!(x(&tree, below), 2.0);
    change(&mut tree, below, 102.0, |t| {
        set_kind(t, plain, NodeKind::Node3D)
    });
    assert_eq!(tree.transform_3d(plain), Some(Transform3D::IDENTITY));
    change(&mut tree, below, 107.0, |t| {
        t.transform_3d_mut(plain).unwrap().position.x = 5.0;
    });
    // The same before any update sees that it is 3D.
    let plain = tree.add_child(top, Node::node("Plain"));
    let below = tree.add_child(plain, node("Below", 2.0));
    update(&mut tree);
    change(&mut tree, below, 107.0, |t| {
        set_kind(t, plain, NodeKind::Node3D);
        t.set_transform_3d(plain, at(5.0, 0.0, 0.0));
    });
}

/// Another parent is asked for its place in 2D, while that is out of date: the
/// engine forgets then what the node was.
#[test]
fn a_kind_changes_after_the_window_did() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let home = tree.add_child(root, node("Home", 100.0));
    let id = tree.add_child(root, node("N", 10.0));
    let child = tree.add_child(id, node("Child", 1.0));
    update(&mut tree);
    for (kind, expected) in [(NodeKind::Node2D, 1.0), (NodeKind::Node3D, 111.0)] {
        let size = vec2(300.0, 200.0 + expected);
        change(&mut tree, child, expected, |t| {
            t.set_viewport_size(size);
            t.reparent(id, root);
            t.reparent(id, home);
            set_kind(t, id, kind);
        });
    }
}

#[test]
fn another_parent_keeps_the_local_transform() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let a = tree.add_child(root, node("A", 10.0));
    let b = tree.add_child(root, node("B", 20.0));
    let flat = tree.add_child(root, Node::node2d("Flat"));
    let id = tree.add_child(a, node("N", 1.0));
    let child = tree.add_child(id, node("Child", 0.5));
    update(&mut tree);
    for (parent, expected) in [(b, 21.5), (flat, 1.5), (a, 11.5), (root, 1.5)] {
        change(&mut tree, child, expected, |t| t.reparent(id, parent));
        assert_eq!(tree.transform_3d(id), Some(at(1.0, 0.0, 0.0)));
        assert_eq!(tree.transform_3d(child), Some(at(0.5, 0.0, 0.0)));
    }
}

#[test]
fn nodes_outside_the_tree_come_back_to_the_right_place() {
    /// Leaves a node behind that is in no tree.
    struct Leaves(Rc<Cell<Option<NodeId>>>);
    impl Script for Leaves {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            let late = node("Late", 1.0).with_child(node("Below", 0.5));
            self.0.set(Some(ctx.add_child(late)));
        }
    }
    let mut tree = SceneTree::new();
    let root = tree.root();
    let late = Rc::new(Cell::new(None));
    let parent = node("Parent", 10.0).with_script(Leaves(late.clone()));
    let parent = tree.add_child(root, parent);
    let home = tree.add_child(root, node("Home", 50.0));
    update(&mut tree);
    tree.queue_free(parent);
    tree.process_step(DT);
    let late = late.get().unwrap();
    let below = tree.node(late).unwrap().children()[0];
    assert_eq!([late, below].map(|id| x(&tree, id)), [1.0, 1.5]);
    // The update forgets these changes: it does not get to the nodes.
    tree.transform_3d_mut(late).unwrap().position.x = 2.0;
    tree.transform_3d_mut(below).unwrap().position.x = 0.25;
    assert_eq!(updated(&mut tree), 0);
    assert_eq!([late, below].map(|id| x(&tree, id)), [2.0, 2.25]);
    tree.reparent(late, home);
    assert_eq!([late, below].map(|id| x(&tree, id)), [52.0, 52.25]);
    update(&mut tree);
    assert_eq!([late, below].map(|id| x(&tree, id)), [52.0, 52.25]);
}

#[test]
fn a_number_used_again_starts_anew() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let parent = tree.add_child(root, node("Parent", 10.0));
    let mut old = tree.add_child(parent, node("Old", 1.0));
    update(&mut tree);
    for new in [Node::node2d("In2D"), Node::node3d("In3D"), node("New", 3.0)] {
        // Still noted as changed when it is freed.
        if let Some(t) = tree.transform_3d_mut(old) {
            t.position.x = 2.0;
        }
        tree.queue_free(old);
        tree.physics_step(DT);
        assert!(!tree.is_alive(old));
        let id = tree.add_child(parent, new);
        let number = |id: NodeId| format!("{id:?}").split(',').next().map(str::to_owned);
        assert_eq!(number(id), number(old), "the same number");
        let expected = match tree.node(id).unwrap().name.as_str() {
            "In2D" => 0.0,
            "In3D" => 10.0,
            _ => 13.0,
        };
        assert_eq!(x(&tree, id), expected);
        // The old handle neither reads nor changes anything.
        assert_eq!(tree.transform_3d(old), None);
        tree.set_transform_3d(old, at(7.0, 0.0, 0.0));
        assert!(tree.transform_3d_mut(old).is_none());
        assert_eq!(x(&tree, old), 0.0);
        update(&mut tree);
        assert_eq!(x(&tree, id), expected);
        old = id;
    }
}

#[test]
fn odd_numbers_harm_no_one_else() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let parent = tree.add_child(root, node("Parent", 10.0));
    let odd = tree.add_child(parent, node("Odd", 1.0));
    let below = tree.add_child(odd, node("Below", 1.0));
    let sibling = tree.add_child(parent, node("Sibling", 2.0));
    update(&mut tree);
    let nan = Quat::from_xyzw(f32::NAN, 0.0, 0.0, 0.0);
    let changes: [(&str, Transform3D); 6] = [
        ("NaN", at(f32::NAN, 0.0, 0.0)),
        ("infinite", at(f32::INFINITY, 0.0, 0.0)),
        (
            "flat",
            Transform3D {
                scale: Vec3::ZERO,
                ..at(1.0, 0.0, 0.0)
            },
        ),
        (
            "mirrored",
            Transform3D {
                scale: Vec3::NEG_ONE,
                ..at(1.0, 0.0, 0.0)
            },
        ),
        (
            "no rotation",
            Transform3D {
                rotation: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
                ..at(1.0, 0.0, 0.0)
            },
        ),
        (
            "NaN rotation",
            Transform3D {
                rotation: nan,
                ..at(1.0, 0.0, 0.0)
            },
        ),
    ];
    let expected = [f32::NAN, f32::INFINITY, 11.0, 10.0, 12.0, 12.0];
    for ((name, t), expected) in changes.into_iter().zip(expected) {
        tree.set_transform_3d(odd, t);
        for _ in 0..2 {
            let is = x(&tree, below);
            let is_expected = is == expected || is.is_nan() && expected.is_nan();
            assert!(is_expected, "{name}: {is}");
            assert_eq!(x(&tree, sibling), 12.0, "{name}");
            update(&mut tree);
        }
        // The same again, NaN too, is no change.
        tree.set_transform_3d(odd, t);
        assert_eq!(updated(&mut tree), 0, "{name}");
    }
    // 0 and -0 are equal, but turn numbers the other way.
    tree.set_transform_3d(
        odd,
        Transform3D {
            scale: Vec3::ZERO,
            ..at(1.0, 0.0, 0.0)
        },
    );
    update(&mut tree);
    tree.set_transform_3d(
        odd,
        Transform3D {
            scale: -Vec3::ZERO,
            ..at(1.0, 0.0, 0.0)
        },
    );
    assert_eq!(updated(&mut tree), 2);
}

#[test]
fn only_what_moved_is_computed() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let mut ids = Vec::new();
    for _ in 0..10 {
        let group = tree.add_child(root, Node::node3d("Group"));
        ids.push(group);
        ids.extend([0; 99].map(|_| tree.add_child(group, node("N", 1.0))));
    }
    // Once in 2D, by `add_child`, and once in 3D.
    assert_eq!(updated(&mut tree), 1000);
    assert_eq!(updated(&mut tree), 0);
    for _ in 0..3 {
        let before = tree.counters();
        tree.physics_step(DT);
        tree.process_step(DT);
        assert_eq!(tree.counters().since(before).transforms_updated, 0);
    }
    tree.transform_3d_mut(ids[1]).unwrap().position.x += 1.0;
    assert_eq!(updated(&mut tree), 1);
    // The child first, and the parent first.
    let small = tree.add_child(root, node("Small", 1.0));
    let child = tree.add_child(small, node("Child", 1.0));
    update(&mut tree);
    for pair in [[small, child], [child, small]] {
        for id in pair {
            tree.transform_3d_mut(id).unwrap().position.x += 1.0;
        }
        assert_eq!(updated(&mut tree), 2);
    }
    tree.transform_3d_mut(ids[0]).unwrap().position.x += 1.0;
    assert_eq!(updated(&mut tree), 100);
    let same = tree.transform_3d(ids[0]).unwrap();
    tree.set_transform_3d(ids[0], same);
    assert_eq!(updated(&mut tree), 0);
    // A place that is stored is not computed to be read.
    let read = |tree: &SceneTree| tree.global_transform_3d(ids[5]).translation.x;
    let before = tree.counters();
    assert_eq!(read(&tree), 2.0);
    assert_eq!(tree.counters(), before);
    tree.transform_3d_mut(ids[0]).unwrap().position.x += 1.0;
    assert_eq!(read(&tree), 3.0);
    assert_eq!(tree.counters().since(before).transforms_walked, 1);
}

/// Each node on the way up is looked at once, not once for every node that
/// changed below it.
#[test]
fn a_deep_chain_is_climbed_once() {
    let mut tree = SceneTree::new();
    let mut chain = vec![tree.root()];
    for _ in 0..200 {
        let last = chain[chain.len() - 1];
        chain.push(tree.add_child(last, node("Link", 1.0)));
    }
    let last = chain[chain.len() - 1];
    let leaves: Vec<_> = (0..100)
        .map(|_| tree.add_child(last, node("Leaf", 0.0)))
        .collect();
    update(&mut tree);
    let move_all = |tree: &mut SceneTree| {
        for &leaf in &leaves {
            tree.transform_3d_mut(leaf).unwrap().position.x += 1.0;
        }
    };
    move_all(&mut tree);
    let before = tree.counters();
    tree.update_transforms();
    let work = tree.counters().since(before);
    assert_eq!(work.transforms_updated, 100);
    // The leaves twice, when they were noted and when they were placed.
    assert_eq!(work.nodes_visited, 100 + 100 + 200);
    assert_eq!(x(&tree, leaves[99]), 201.0);
    // One in the middle changes after the first of the leaves.
    move_all(&mut tree);
    tree.transform_3d_mut(chain[100]).unwrap().position.x += 10.0;
    update(&mut tree);
    assert!(leaves.iter().all(|&leaf| x(&tree, leaf) == 212.0));
}

#[test]
fn a_2d_tree_pays_nothing() {
    let build = |other: NodeKind| {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let top = tree.add_child(root, Node::new("Top", other));
        for _ in 0..100 {
            tree.add_child(top, Node::node2d("N"));
        }
        tree.process_step(DT);
        for id in tree.tree_order() {
            tree.node_mut(id).unwrap().transform.position.x += 1.0;
        }
        tree.process_step(DT);
        tree.counters()
    };
    // A 3D node is placed in its own space once more.
    let (with, without) = (build(NodeKind::Node3D), build(NodeKind::Node));
    assert_eq!(with.transforms_updated, without.transforms_updated + 1);
    assert_eq!(with.nodes_visited, without.nodes_visited + 2);
}

/// Runs a function on a node's `Ctx`.
fn with_ctx(tree: &mut SceneTree, id: NodeId, f: impl FnOnce(&mut Ctx) + 'static) {
    struct Once<F>(Option<F>);
    impl<F: FnOnce(&mut Ctx) + 'static> Script for Once<F> {
        fn ready(&mut self, ctx: &mut Ctx) {
            self.0.take().unwrap()(ctx);
        }
    }
    let script = Rc::new(Cell::new(false));
    let ran = script.clone();
    let once = Once(Some(move |ctx: &mut Ctx| {
        ran.set(true);
        let mut ctx = Ctx { tree: ctx.tree, id };
        f(&mut ctx);
    }));
    tree.add_child(id, Node::node("Runs").with_script(once));
    tree.flush_ready();
    assert!(script.get());
}

fn assert_near(a: Vec3, b: Vec3) {
    assert!(a.abs_diff_eq(b, 1e-4), "{a} is not {b}");
}

#[test]
fn angles_stay_as_they_were_given() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let node = Node::node3d("N").with_rotation_degrees_3d(vec3(0.0, 270.0, 0.0));
    let id = tree.add_child(root, node);
    assert_eq!(tree.rotation_degrees_3d(id), vec3(0.0, 270.0, 0.0));
    // Steadily through straight up and over, where the angles of the rotation
    // alone would jump.
    tree.set_rotation_degrees_3d(id, Vec3::ZERO);
    let mut before = tree.global_rotation_3d(id);
    for i in 1..=100 {
        let mut degrees = tree.rotation_degrees_3d(id);
        degrees.x += 5.0;
        tree.set_rotation_degrees_3d(id, degrees);
        assert_eq!(degrees, vec3(5.0 * i as f32, 0.0, 0.0));
        let now = tree.global_rotation_3d(id);
        let step = before.angle_between(now).to_degrees();
        assert!((step - 5.0).abs() < 0.05, "{step} at {degrees}");
        before = now;
    }
    // Yaw and roll do the same here; what was given stays.
    let up = vec3(90.0, 30.0, 20.0);
    tree.set_rotation_degrees_3d(id, up);
    assert_eq!(tree.rotation_degrees_3d(id), up);
    // A move or another scale does not touch them.
    let t = tree.transform_3d_mut(id).unwrap();
    (t.position.x, t.scale.y) = (3.0, 2.0);
    assert_eq!(tree.rotation_degrees_3d(id), up);
    // Another rotation does.
    let quarter = Quat::from_rotation_y(90f32.to_radians());
    tree.transform_3d_mut(id).unwrap().rotation = quarter;
    assert_near(tree.rotation_degrees_3d(id), vec3(0.0, 90.0, 0.0));
    assert_eq!(tree.rotation_degrees_3d(root), Vec3::ZERO);
    tree.set_rotation_degrees_3d(root, up);
}

#[test]
fn other_angles_for_the_same_rotation_stay_too() {
    let mut tree = SceneTree::new();
    let id = tree.add_child(tree.root(), Node::node3d("N"));
    update(&mut tree);
    // Both are no rotation, bit for bit.
    for degrees in [vec3(0.0, 0.0, 0.0), vec3(-0.0, 0.0, 0.0)] {
        tree.set_rotation_degrees_3d(id, degrees);
        let bits = |v: Vec3| v.to_array().map(f32::to_bits);
        assert_eq!(bits(tree.rotation_degrees_3d(id)), bits(degrees));
    }
}

/// Parents that make it hard: scaled, mirrored, turned, skewed.
fn hard_parents() -> Vec<(&'static str, Vec<Transform3D>)> {
    let scaled = |x, y, z| Transform3D {
        scale: vec3(x, y, z),
        ..at(1.0, 2.0, 3.0)
    };
    let turned = Transform3D::from_euler(vec3(-1.0, 0.5, 2.0), vec3(0.4, 1.1, -0.7));
    vec![
        ("none", vec![]),
        ("scaled", vec![scaled(2.0, 1.0, 1.0)]),
        ("mirrored", vec![scaled(-1.0, 1.0, 1.0)]),
        ("turned", vec![turned]),
        ("skewed", vec![scaled(3.0, 1.0, 0.5), turned]),
        (
            "all",
            vec![
                scaled(-2.0, 1.0, 0.5),
                turned,
                scaled(1.0, -3.0, 1.0),
                turned,
            ],
        ),
    ]
}

/// A node below such parents.
fn below(tree: &mut SceneTree, parents: &[Transform3D], node: Node) -> NodeId {
    let mut parent = tree.root();
    for t in parents {
        parent = tree.add_child(parent, Node::node3d("Parent").with_transform_3d(*t));
    }
    tree.add_child(parent, node)
}

#[test]
fn look_at_points_at_the_target_below_any_parent() {
    for (name, parents) in hard_parents() {
        for scale in [
            Vec3::ONE,
            vec3(2.0, 0.5, 3.0),
            vec3(1.0, 1.0, -1.0),
            vec3(-1.0, -2.0, 1.0),
        ] {
            let mut tree = SceneTree::new();
            let start = Transform3D {
                scale,
                ..at(0.5, -1.0, 2.0)
            };
            let node = Node::node3d("Eye").with_transform_3d(start);
            let id = below(&mut tree, &parents, node);
            for target in [
                vec3(5.0, 1.0, -7.0),
                vec3(-3.0, 9.0, 4.0),
                vec3(0.0, -8.0, 0.5),
            ] {
                assert!(tree.look_at_3d(id, target, Vec3::Y));
                let to = (target - tree.global_position_3d(id)).normalize();
                let looks = tree.global_forward_3d(id);
                assert!(
                    looks.abs_diff_eq(to, 1e-3),
                    "{name} {scale}: {looks}, not {to}"
                );
                // Y points up, not down: seen in the space of the parent.
                let now = tree.transform_3d(id).unwrap();
                assert_eq!((now.position, now.scale), (start.position, scale));
                assert!((now.rotation.length() - 1.0).abs() < 1e-5);
                let parent = tree.node(id).unwrap().parent().unwrap();
                let up = tree
                    .global_transform_3d(parent)
                    .inverse()
                    .transform_vector3(Vec3::Y);
                let y = now.to_affine().transform_vector3(Vec3::Y);
                assert!(y.dot(up) > 0.0, "{name} {scale}: {y} for {up}");
                check_current_3d(&tree, id);
            }
        }
    }
}

#[test]
fn look_at_without_a_direction() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let id = tree.add_child(root, node("Eye", 1.0));
    let turned = Transform3D::from_euler(vec3(1.0, 0.0, 0.0), vec3(0.1, 0.2, 0.3));
    tree.set_transform_3d(id, turned);
    // No way to go, or nothing that is a number.
    let nan = vec3(f32::NAN, 0.0, 0.0);
    let infinite = vec3(0.0, f32::INFINITY, 0.0);
    for (target, up) in [
        (vec3(1.0, 0.0, 0.0), Vec3::Y),
        (nan, Vec3::Y),
        (infinite, Vec3::Y),
        (Vec3::ZERO, nan),
        (Vec3::ZERO, infinite),
    ] {
        assert!(!tree.look_at_3d(id, target, up), "{target} {up}");
        assert_eq!(tree.transform_3d(id), Some(turned));
    }
    // Another direction is up.
    for (target, up) in [
        (vec3(1.0, 5.0, 0.0), Vec3::Y),
        (vec3(1.0, -5.0, 0.0), Vec3::Y),
        (vec3(1.0, 0.0, 5.0), Vec3::ZERO),
        (vec3(9.0, 0.0, 0.0), vec3(-3.0, 0.0, 0.0)),
    ] {
        assert!(tree.look_at_3d(id, target, up), "{target} {up}");
        let to = (target - vec3(1.0, 0.0, 0.0)).normalize();
        assert_near(tree.global_forward_3d(id), to);
    }
    // A parent that is flat, and a node that is not 3D.
    let flat = Transform3D {
        scale: vec3(1.0, 0.0, 1.0),
        ..Transform3D::IDENTITY
    };
    let flat = tree.add_child(root, Node::node3d("Flat").with_transform_3d(flat));
    let on_it = tree.add_child(flat, Node::node3d("N").with_transform_3d(turned));
    assert!(!tree.look_at_3d(on_it, vec3(5.0, 5.0, 5.0), Vec3::Y));
    assert!(!tree.set_global_position_3d(on_it, Vec3::ONE));
    assert!(!tree.set_global_transform_3d(on_it, Affine3::IDENTITY));
    assert_eq!(tree.transform_3d(on_it), Some(turned));
    assert!(!tree.look_at_3d(root, vec3(5.0, 5.0, 5.0), Vec3::Y));
    assert!(!tree.set_global_position_3d(root, Vec3::ONE));
    assert!(!tree.set_global_transform_3d(root, Affine3::IDENTITY));
    // Flat itself, it can still be moved.
    assert!(tree.set_global_position_3d(flat, Vec3::ONE));
    assert_eq!(tree.global_position_3d(flat), Vec3::ONE);
}

/// Rounding makes a short way out of none, and it leads anywhere.
#[test]
fn look_at_the_own_place_below_turned_parents() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let turned = |i: f32| {
        let parent = Transform3D::from_euler(vec3(3.0 + i, 1.0, -2.0), vec3(0.2, i, 0.1));
        Node::node3d("Parent").with_transform_3d(parent)
    };
    for i in 0..100 {
        let i = i as f32;
        let parent = tree.add_child(root, turned(i));
        let own = Transform3D::from_euler(vec3(1.3, 0.7, 2.9), vec3(0.3, 0.2, 0.1));
        let id = tree.add_child(parent, Node::node3d("Eye").with_transform_3d(own));
        let place = tree.global_position_3d(id);
        assert!(!tree.look_at_3d(id, place, Vec3::Y), "{i}");
        // Another node at the same place, below another parent.
        let other = tree.add_child(root, turned(-0.7 * i));
        let other = tree.add_child(other, Node::node3d("Other"));
        assert!(tree.set_global_position_3d(other, place));
        let near = tree.global_position_3d(other);
        assert!(!tree.look_at_3d(id, near, Vec3::Y), "{i}: {place} {near}");
        assert_eq!(tree.transform_3d(id), Some(own));
        // A centimetre is a way.
        assert!(tree.look_at_3d(id, place + vec3(0.0, 0.0, 0.01), Vec3::Y));
        assert!(tree.global_forward_3d(id).z > 0.99, "{i}");
    }
}

/// Turned after it was scaled to nothing, a matrix has a way back that is finite,
/// but means nothing.
#[test]
fn nothing_is_set_below_a_flat_grandparent() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    for i in 0..100 {
        let turned = |x, y, z| Transform3D::from_euler(Vec3::ZERO, vec3(x, y, z));
        let flat = Transform3D {
            scale: vec3(1.0, 0.0, 1.0),
            ..turned(0.2, i as f32, 0.1)
        };
        let flat = tree.add_child(root, Node::node3d("Flat").with_transform_3d(flat));
        let parent = Node::node3d("Parent").with_transform_3d(turned(i as f32, 0.1, 0.9));
        let parent = tree.add_child(flat, parent);
        let id = tree.add_child(parent, node("N", 1.0));
        assert!(!tree.set_global_position_3d(id, vec3(1.0, 2.0, 3.0)), "{i}");
        assert!(!tree.set_global_transform_3d(id, Affine3::IDENTITY), "{i}");
        assert!(!tree.look_at_3d(id, vec3(1.0, 2.0, 3.0), Vec3::Y), "{i}");
        assert_eq!(tree.transform_3d(id), Some(at(1.0, 0.0, 0.0)));
        // Thin is not flat.
        let thin = vec3(1.0, 0.001, 1.0);
        tree.transform_3d_mut(flat).unwrap().scale = thin;
        assert!(tree.set_global_position_3d(id, vec3(1.0, 2.0, 3.0)), "{i}");
        let place = tree.global_position_3d(id);
        assert!(place.abs_diff_eq(vec3(1.0, 2.0, 3.0), 1e-2), "{i}: {place}");
    }
}

#[test]
fn global_places_are_set_below_any_parent() {
    for (name, parents) in hard_parents() {
        let mut tree = SceneTree::new();
        let id = below(&mut tree, &parents, Node::node3d("N"));
        let goal = vec3(4.0, -5.0, 6.0);
        assert!(tree.set_global_position_3d(id, goal), "{name}");
        assert_near(tree.global_position_3d(id), goal);
        let point = vec3(0.3, 0.6, -0.9);
        let global = tree.to_global_3d(id, point);
        assert_near(global, tree.global_transform_3d(id).transform_point3(point));
        assert_near(tree.to_local_3d(id, global), point);
        let mut goal = Transform3D::from_euler(goal, vec3(0.5, -1.0, 2.0));
        goal.scale = vec3(2.0, 2.0, 2.0);
        assert!(tree.set_global_transform_3d(id, goal.to_affine()));
        assert_near(tree.global_position_3d(id), goal.position);
        // Skew cannot be taken back by a node.
        if ["none", "turned", "mirrored"].contains(&name) {
            let is = tree.global_transform_3d(id);
            assert!(is.abs_diff_eq(goal.to_affine(), 1e-4), "{name}: {is}");
        }
        check_current_3d(&tree, id);
    }
}

#[test]
fn scripts_move_and_turn_their_node() {
    let quarter = 90f32.to_radians();
    let mut tree = SceneTree::new();
    let parent = tree.add_child(tree.root(), node("Parent", 10.0));
    let start = Node::node3d("N")
        .with_position_3d(vec3(1.0, 0.0, 0.0))
        .with_rotation_3d(Quat::from_rotation_y(quarter))
        .with_scale_3d(vec3(1.0, 1.0, 2.0));
    let id = tree.add_child(parent, start);
    with_ctx(&mut tree, id, move |ctx| {
        // It looks to -X.
        assert_near(ctx.global_forward_3d(), Vec3::NEG_X);
        ctx.move_3d(vec3(0.0, 0.0, -1.0));
        assert_near(ctx.transform_3d().position, vec3(1.0, 0.0, -1.0));
        ctx.translate_object_local(vec3(0.0, 0.0, -1.0));
        assert_near(ctx.transform_3d().position, vec3(-1.0, 0.0, -1.0));
        assert_near(ctx.global_position_3d(), vec3(9.0, 0.0, -1.0));
        // Around the X of the parent, along which it looks: only a roll.
        ctx.rotate_3d(vec3(5.0, 0.0, 0.0), quarter);
        assert_near(ctx.global_forward_3d(), Vec3::NEG_X);
        // Around its own X, which points up now: to the left.
        ctx.rotate_object_local(Vec3::X, quarter);
        assert_near(ctx.global_forward_3d(), Vec3::Z);
        let before = ctx.transform_3d();
        for axis in [
            Vec3::ZERO,
            vec3(f32::NAN, 0.0, 0.0),
            vec3(f32::INFINITY, 0.0, 0.0),
        ] {
            ctx.rotate_3d(axis, 1.0);
            ctx.rotate_object_local(axis, 1.0);
        }
        ctx.rotate_3d(Vec3::Y, f32::NAN);
        assert_eq!(ctx.transform_3d(), before);
        assert!(ctx.look_at_3d(vec3(9.0, 7.0, -1.0), Vec3::Y));
        assert_near(ctx.global_forward_3d(), Vec3::Y);
        assert!(ctx.set_global_position_3d(vec3(1.0, 2.0, 3.0)));
        ctx.transform_3d_mut().position.y += 1.0;
        assert_near(ctx.global_position_3d(), vec3(1.0, 3.0, 3.0));
        ctx.set_rotation_degrees_3d(vec3(0.0, 720.0, 0.0));
        assert_eq!(ctx.rotation_degrees_3d(), vec3(0.0, 720.0, 0.0));
    });
    check_current_3d(&tree, id);
}

/// Many small turns do not let the rotation grow or shrink.
#[test]
fn turning_forever_keeps_the_length() {
    let mut tree = SceneTree::new();
    let id = tree.add_child(tree.root(), Node::node3d("N"));
    with_ctx(&mut tree, id, |ctx| {
        for _ in 0..20_000 {
            ctx.rotate_3d(vec3(1.0, 2.0, 3.0), 0.01);
            ctx.rotate_object_local(Vec3::X, 0.02);
        }
        let length = ctx.transform_3d().rotation.length();
        assert!((length - 1.0).abs() < 1e-5, "{length}");
    });
}

#[test]
#[should_panic(expected = "a node that is not 3D")]
fn a_2d_node_has_no_3d_transform() {
    let mut tree = SceneTree::new();
    let id = tree.add_child(tree.root(), Node::node2d("N"));
    with_ctx(&mut tree, id, |ctx| ctx.move_3d(Vec3::X));
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "'N' is a 3D node: use Ctx::move_3d")]
fn a_3d_node_is_not_moved_in_2d() {
    let mut tree = SceneTree::new();
    let id = tree.add_child(tree.root(), Node::node3d("N"));
    with_ctx(&mut tree, id, |ctx| ctx.translate(Vec2::X));
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "Node::with_position does nothing for 'N', a Node3D")]
fn a_3d_node_is_not_built_in_2d() {
    let _ = Node::node3d("N").with_position(Vec2::X);
}

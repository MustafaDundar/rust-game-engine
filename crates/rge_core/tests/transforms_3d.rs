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

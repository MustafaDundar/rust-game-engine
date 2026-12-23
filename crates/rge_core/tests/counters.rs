//! `SceneTree::counters`: how much work a frame takes, for benchmarks and CI.

use rge_core::prelude::*;
use rge_core::{Counters, RayQuery};

const DT: f32 = 1.0 / 60.0;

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
    tree.physics_step(DT);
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
    assert_eq!((walk.pairs_tested, walk.draw_items), (0, 0));

    // A frame walks the tree some number of times, whatever the tree's size.
    let frame = |n: usize| {
        let mut tree = with_nodes(n);
        let c = count(&mut tree, |t| {
            t.physics_step(DT);
            t.process_step(DT);
        });
        assert_eq!(c.nodes_visited % (n as u64 + 2), 0, "whole walks only");
        c.nodes_visited / (n as u64 + 2)
    };
    assert_eq!(frame(10), frame(200));
}

#[test]
fn adding_and_removing_count_siblings() {
    let mut tree = with_nodes(10);
    let group = tree.get_node("Group").unwrap();
    let add = count(&mut tree, |t| {
        t.add_child(group, Node::node2d("New"));
    });
    // Ten names compared, then the new node's transform.
    assert_eq!(add.nodes_visited, 11);
    let taken = count(&mut tree, |t| {
        t.add_child(group, Node::node2d("N0"));
    });
    // "N0" is taken by the first child, "N02" by none of the eleven.
    assert_eq!(taken.nodes_visited, 1 + 11 + 1);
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
    // A ray can not look at more shapes than there are.
    assert!((1..=5).contains(&ray.pairs_tested), "{ray:?}");

    // Two falling bodies meet each other and the static ones.
    for i in 0..2 {
        tree.add_child(
            root,
            Node::rigid_body(format!("R{i}"), circle).with_position(vec2(i as f32 * 100.0, -200.0)),
        );
    }
    tree.physics_step(DT);
    let step = count(&mut tree, |t| t.physics_step(DT));
    assert!(step.pairs_tested > 0, "{step:?}");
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

//! The scenes do what the table says, at small sizes, and their counters are
//! the same in every run.

use rge_bench::scenes;
use rge_core::prelude::*;
use rge_core::{Counters, DrawList};

const DT: f32 = 1.0 / 60.0;

/// Plays `frames` frames; the counters of the last one, and its draw list.
fn play(tree: &mut SceneTree, frames: usize) -> (Counters, DrawList) {
    let mut last = None;
    for _ in 0..frames {
        let before = tree.counters();
        tree.physics_step(DT);
        tree.process_step(DT);
        let list = tree.draw_list();
        tree.input.end_frame();
        last = Some((tree.counters().since(before), list));
    }
    last.expect("at least one frame")
}

/// The nodes in all groups, in order.
fn grouped(tree: &SceneTree) -> Vec<NodeId> {
    let children = |id: NodeId| tree.node(id).unwrap().children().to_vec();
    let groups = children(tree.root()).into_iter();
    groups
        .filter(|id| tree.node(*id).unwrap().name.starts_with("Group"))
        .flat_map(children)
        .collect()
}

fn positions(tree: &SceneTree) -> Vec<Vec2> {
    let nodes = grouped(tree).into_iter();
    nodes
        .map(|id| tree.global_transform(id).translation)
        .collect()
}

#[test]
fn nodes_idle_or_move() {
    let mut tree = scenes::idle_nodes(250);
    let before = positions(&tree);
    assert_eq!(before.len(), 250);
    let (c, _) = play(&mut tree, 3);
    assert_eq!(positions(&tree), before);
    // Only the draw list walks over the root, three groups and 250 nodes.
    assert_eq!(c.nodes_visited, 254);
    assert_eq!((c.transforms_updated, c.transforms_walked), (0, 0));
    assert_eq!((c.pairs_tested, c.draw_items), (0, 0));

    let mut tree = scenes::moving_nodes(250);
    let before = positions(&tree);
    let (c, _) = play(&mut tree, 3);
    assert!(positions(&tree).iter().zip(&before).all(|(a, b)| a != b));
    assert_eq!((c.transforms_updated, c.transforms_walked), (250, 0));
}

#[test]
fn rigid_bodies_stay_in_the_pit() {
    let mut tree = scenes::rigid_bodies(150);
    let (c, _) = play(&mut tree, 120);
    assert!(c.pairs_tested > 0);
    for p in positions(&tree) {
        assert!((40.0..1240.0).contains(&p.x) && p.y < 690.0, "{p}");
    }
}

#[test]
fn characters_walk_on_floors() {
    let mut tree = scenes::characters(100);
    play(&mut tree, 30);
    let before = positions(&tree);
    play(&mut tree, 100);
    let after = positions(&tree);
    // The first 200 nodes are floors and walls.
    for (i, (a, b)) in before.iter().zip(&after).enumerate().skip(200) {
        assert!(a != b, "character {i} is stuck at {a}");
        assert!(
            (a.y - b.y).abs() < 1.0,
            "character {i} fell from {a} to {b}"
        );
        let column = |p: Vec2| (p.x / 200.0) as i32;
        assert_eq!(column(*a), column(*b), "character {i} walked away");
    }
}

#[test]
fn characters_walk_on_tiles() {
    let mut tree = scenes::tile_map_characters(100, 40);
    play(&mut tree, 30);
    let before = positions(&tree);
    let (c, _) = play(&mut tree, 200);
    assert!(c.pairs_tested > 0);
    for (a, b) in before.iter().zip(positions(&tree)) {
        assert!(*a != b && (a.y - b.y).abs() < 1.0, "{a} {b}");
    }
}

#[test]
fn rays_are_cast_once_per_step() {
    let mut tree = scenes::ray_casts(500, 100);
    let (few, _) = play(&mut tree, 2);
    let mut tree = scenes::ray_casts(1000, 100);
    let (many, _) = play(&mut tree, 2);
    // The first half of the rays is the same: 500 more look at 100 bodies each,
    // or at fewer once something sorts them out.
    let more = many.pairs_tested - few.pairs_tested;
    assert!((1..=500 * 100).contains(&more), "{more}");
}

#[test]
fn sprites_and_tiles_are_drawn() {
    let (c, list) = play(&mut scenes::sprites(500), 2);
    assert_eq!((c.draw_items, list.items.len()), (500, 500));
    let mut tree = scenes::tile_map(200);
    let (_, first) = play(&mut tree, 1);
    let (_, later) = play(&mut tree, 20);
    // At least the 80 x 45 cells that fill the window, but not the whole map.
    assert!((3600..10_000).contains(&later.items.len()));
    assert_ne!(
        first.camera_center, later.camera_center,
        "the camera scrolls"
    );
}

#[test]
fn counters_do_not_change_between_runs() {
    let run = || {
        [
            play(&mut scenes::rigid_bodies(100), 60).0,
            play(&mut scenes::characters(50), 20).0,
            play(&mut scenes::ray_casts(100, 100), 5).0,
            play(&mut scenes::sprites(300), 5).0,
        ]
    };
    assert_eq!(run(), run());
}

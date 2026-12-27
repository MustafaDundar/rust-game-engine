//! The scenes do what the table says, at small sizes, and their counters are
//! the same in every run.

use rge_bench::scenes;
use rge_core::prelude::*;
use rge_core::{Counters, DrawList};
use rge_render::Renderer;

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
fn nodes_in_3d_idle_or_move() {
    let places = |tree: &SceneTree, nodes: &[NodeId]| {
        let places = nodes.iter().map(|&id| tree.global_position_3d(id));
        places.collect::<Vec<_>>()
    };
    let mut tree = scenes::idle_nodes_3d(250);
    let nodes = grouped(&tree);
    let before = places(&tree, &nodes);
    assert_eq!(before.len(), 250);
    let (c, _) = play(&mut tree, 3);
    assert_eq!(places(&tree, &nodes), before);
    assert_eq!((c.transforms_updated, c.transforms_walked), (0, 0));

    let mut tree = scenes::moving_nodes_3d(250);
    let nodes = grouped(&tree);
    let before = places(&tree, &nodes);
    let (c, _) = play(&mut tree, 3);
    let after = places(&tree, &nodes);
    assert!(after.iter().zip(&before).all(|(a, b)| a != b));
    assert_eq!((c.transforms_updated, c.transforms_walked), (250, 0));

    let mut tree = scenes::moving_parent_3d(250);
    let parent = tree.node(tree.root()).unwrap().children()[0];
    let nodes = tree.node(parent).unwrap().children().to_vec();
    let before = places(&tree, &nodes);
    let (c, _) = play(&mut tree, 3);
    let after = places(&tree, &nodes);
    assert!(after.iter().zip(&before).all(|(a, b)| a != b));
    assert_eq!((c.transforms_updated, c.transforms_walked), (251, 0));
}

/// At full size, since this is about how many are drawn at once.
#[test]
fn meshes_are_drawn_together() {
    let window = scenes::WINDOW.as_uvec2();
    let renderer = pollster::block_on(Renderer::new_headless(window.x, window.y, true));
    let mut renderer = match renderer {
        Ok(renderer) => renderer,
        Err(e) => {
            let ci = std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "false");
            assert!(!ci, "no software graphics driver: {e}");
            eprintln!("SKIPPED, nothing was drawn: {e}");
            return;
        }
    };
    let mut draw = |tree: &mut SceneTree| {
        let (counters, list) = play(tree, 1);
        renderer.render(&list, tree.textures.take_pending());
        assert!(renderer.take_errors().is_empty());
        let drawn = (renderer.draw_calls(), renderer.meshes_drawn());
        (drawn, counters)
    };
    let mut tree = scenes::meshes_3d(10_000);
    let (drawn, _) = draw(&mut tree);
    assert_eq!(drawn, (4, 10_000));
    // The second frame has nothing left to do but to walk over the nodes.
    let (drawn, second) = draw(&mut tree);
    assert_eq!(drawn, (4, 10_000));
    assert_eq!(second.transforms_updated, 0);
    let (drawn, third) = draw(&mut tree);
    assert_eq!((drawn, third), ((4, 10_000), second));

    let mut tree = scenes::material_maps_3d(10_000);
    assert_eq!(draw(&mut tree).0, (4, 10_000));
    assert_eq!(draw(&mut tree).0, (4, 10_000));

    let mut tree = scenes::meshes_3d_around(10_000);
    for _ in 0..3 {
        let ((draw_calls, meshes), _) = draw(&mut tree);
        assert!(
            draw_calls <= 4 && (500..5_000).contains(&meshes),
            "{meshes}"
        );
    }

    let mut tree = scenes::moving_meshes_3d(10_000);
    // The first frame also places them.
    assert_eq!(draw(&mut tree).0, (4, 10_000));
    let (drawn, counters) = draw(&mut tree);
    assert_eq!((drawn, counters.transforms_updated), ((4, 10_000), 10_000));
}

#[test]
fn rigid_bodies_stay_in_the_pit() {
    let mut tree = scenes::rigid_bodies(150);
    let (c, _) = play(&mut tree, 60);
    assert!(c.pairs_tested > 0);
    // Then all sleep, and none are compared.
    play(&mut tree, 60);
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
    // The first half of the rays is the same. Of 100 bodies, few are near.
    let more = many.pairs_tested - few.pairs_tested;
    assert!((1..=500 * 10).contains(&more), "{more}");
}

/// Only shapes that are near each other are compared, and a search looks at few
/// boxes, also when there are more elsewhere. The limits are what was measured,
/// and a quarter more.
#[test]
fn work_grows_with_what_is_near() {
    /// The most pairs and boxes of any frame, for each of `count`.
    fn most(tree: &mut SceneTree, count: usize) -> (f64, f64) {
        let (mut pairs, mut boxes) = (0, 0);
        for _ in 0..40 {
            let (c, _) = play(tree, 1);
            pairs = pairs.max(c.pairs_tested);
            boxes = boxes.max(c.boxes_tested);
        }
        (pairs as f64 / count as f64, boxes as f64 / count as f64)
    }
    // Four times as many each: bodies, characters, and bodies that rays look for.
    // Rays are cast near the first 500 bodies only.
    let scenes = [
        (
            "bodies",
            2.2,
            [500, 2000].map(|n| most(&mut scenes::rigid_bodies(n), n)),
        ),
        (
            "characters",
            7.4,
            [250, 1000].map(|n| most(&mut scenes::characters(n), n)),
        ),
        (
            "rays",
            3.1,
            [500, 2000].map(|n| most(&mut scenes::ray_casts(1000, n), 1000)),
        ),
        (
            "tiles",
            3.8,
            [100, 200].map(|n| most(&mut scenes::tile_map_characters(n, 100), 100)),
        ),
    ];
    for (name, limit, [few, many]) in scenes {
        println!("{name}: {few:?}, then {many:?}");
        assert!(few.0 > 0.0 && few.0 <= limit, "{name}: {few:?}");
        assert!(many.0 <= few.0 * 1.5, "{name}: {few:?}, then {many:?}");
        assert!(many.1 <= few.1 * 2.0, "{name}: {few:?}, then {many:?}");
    }
    let idle = most(&mut scenes::idle_nodes(250), 1);
    assert_eq!(idle, (0.0, 0.0));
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

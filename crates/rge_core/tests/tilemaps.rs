//! TileMapLayer physics, areas, drawing and scene files.

use rge_core::prelude::*;
use rge_core::{TileChoice, TileCollision, TileMapLayer, TileSet};

const DT: f32 = 1.0 / 60.0;

fn tile_set() -> TileSet {
    TileSet::new(TextureId::WHITE, (16, 16), (8, 5))
        .with_terrain("grass", (0, 0), TileCollision::Solid)
        .with_collision((0, 4), TileCollision::OneWay)
}

/// 60 tiles of floor at row 10 (top edge y = 160), a 3-tile wall at x = 40 and a ledge.
fn level() -> (SceneTree, NodeId) {
    let mut layer = TileMapLayer::new(tile_set());
    let floor: Vec<_> = (0..60).map(|x| (x, 10)).collect();
    layer.set_cells_terrain(&floor, 0);
    layer.set_cells_terrain(&[(40, 9), (40, 8), (40, 7)], 0);
    for x in 5..9 {
        layer.set_cell((x, 6), (0, 4));
    }
    let mut tree = SceneTree::new();
    let map = tree.add_child(tree.root(), Node::tilemap("Map", layer));
    tree.flush_ready();
    (tree, map)
}

fn spawn(tree: &mut SceneTree, at: Vec2) -> NodeId {
    let p = tree.add_child(
        tree.root(),
        Node::character_body(
            "P",
            Shape2D::Rect {
                size: vec2(12.0, 14.0),
            },
        )
        .with_position(at),
    );
    tree.flush_ready();
    p
}

fn step(tree: &mut SceneTree, p: NodeId, vx: f32) {
    let b = tree.body_mut(p).unwrap();
    b.velocity.x = vx;
    b.velocity.y += 1400.0 * DT;
    tree.move_and_slide(p, DT);
}

#[test]
fn walking_across_many_tiles_never_snags_on_seams() {
    let (mut tree, _) = level();
    let p = spawn(&mut tree, vec2(20.0, 150.0));
    for _ in 0..30 {
        step(&mut tree, p, 0.0);
    }
    let start_x = tree.node(p).unwrap().transform.position.x;
    for _ in 0..60 {
        step(&mut tree, p, 200.0);
        let b = tree.body_mut(p).unwrap();
        assert!(
            b.is_on_floor() && !b.is_on_wall(),
            "no ghost wall hits while walking on flat tiles"
        );
    }
    let moved = tree.node(p).unwrap().transform.position.x - start_x;
    assert!(
        (moved - 200.0).abs() < 0.5,
        "full speed for 1s: moved {moved}"
    );
}

#[test]
fn tile_walls_block_and_one_way_tiles_can_be_jumped_through() {
    let (mut tree, map) = level();
    let p = spawn(&mut tree, vec2(560.0, 150.0));
    for _ in 0..120 {
        step(&mut tree, p, 300.0);
    }
    let b = tree.body_mut(p).unwrap().clone();
    assert!(b.is_on_wall());
    assert_eq!(
        b.slide_collisions()
            .iter()
            .find(|c| c.normal.x < -0.5)
            .unwrap()
            .collider,
        map
    );
    let right = tree.node(p).unwrap().transform.position.x + 6.0;
    assert!(
        (right - 640.0).abs() < 0.2,
        "stopped at the wall's left edge: {right}"
    );

    // Jump up through the one-way ledge at row 6 (top y = 96) and land on it.
    let q = spawn(&mut tree, vec2(100.0, 150.0));
    for _ in 0..10 {
        step(&mut tree, q, 0.0);
    }
    tree.body_mut(q).unwrap().velocity.y = -560.0;
    for _ in 0..90 {
        step(&mut tree, q, 0.0);
    }
    let bottom = tree.node(q).unwrap().transform.position.y + 7.0;
    assert!(tree.body_mut(q).unwrap().is_on_floor());
    assert!(
        (bottom - 96.0).abs() < 0.2,
        "standing on the ledge: {bottom}"
    );
}

#[test]
fn areas_detect_tilemaps_as_bodies() {
    let (mut tree, map) = level();
    struct Hit(Option<NodeId>);
    impl Script for Hit {
        fn on_signal(&mut self, _ctx: &mut Ctx, _m: &str, args: &[Variant]) {
            self.0 = args.first().and_then(Variant::as_node);
        }
    }
    let probe = tree.add_child(
        tree.root(),
        Node::area("Probe", Shape2D::Circle { radius: 4.0 })
            .with_position(vec2(100.0, 162.0))
            .with_script(Hit(None))
            .with_connection(".", "body_entered", "hit"),
    );
    tree.physics_step(DT);
    assert_eq!(tree.script_mut::<Hit>(probe).unwrap().0, Some(map));
}

#[test]
fn only_visible_cells_are_drawn() {
    let mut layer = TileMapLayer::new(tile_set());
    for y in 0..200 {
        for x in 0..200 {
            layer.set_cell((x, y), (1, 1));
        }
    }
    let mut tree = SceneTree::new();
    tree.set_viewport_size(vec2(320.0, 160.0));
    tree.add_child(tree.root(), Node::tilemap("Big", layer));
    let n = tree.draw_list().items.len();
    // 320x160 view of 16px tiles: 21 x 11 cells (edges included), not 40 000.
    assert!((20 * 10..=21 * 11).contains(&n), "{n} quads");
}

#[test]
fn runtime_edits_update_collision() {
    let (mut tree, map) = level();
    let p = spawn(&mut tree, vec2(300.0, 150.0));
    for _ in 0..30 {
        step(&mut tree, p, 0.0);
    }
    assert!(tree.body_mut(p).unwrap().is_on_floor());
    // Dig a hole under the player.
    for x in 17..21 {
        tree.tilemap_mut(map).unwrap().erase_cell((x, 10));
    }
    for _ in 0..30 {
        step(&mut tree, p, 0.0);
    }
    assert!(
        tree.node(p).unwrap().transform.position.y > 200.0,
        "fell into the hole"
    );
}

#[test]
fn ascii_fill_with_terrains() {
    let mut layer = TileMapLayer::new(tile_set());
    layer.fill_ascii(
        &["####", "#  #", "####"],
        (0, 0),
        &[('#', TileChoice::Terrain("grass".into()))],
    );
    // Top-left corner: neighbours east and south -> mask 6 -> atlas (2, 1).
    assert_eq!(layer.get_cell((0, 0)), Some((2, 1)));
    assert_eq!(layer.colliders().len(), 4, "ring of 4 merged rectangles");
}

#[cfg(all(feature = "scene", feature = "image"))]
#[test]
fn tilemaps_in_scene_files_round_trip() {
    use rge_core::PackedScene;
    let dir = std::env::temp_dir().join(format!("rge-tiles-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    image::RgbaImage::new(128, 80)
        .save(dir.join("tiles.png"))
        .unwrap();
    std::fs::write(
        dir.join("level.ron"),
        r###"(name: "Level", children: [
            (name: "Ground", type: "TileMapLayer",
             tile_set: (texture: "tiles.png", tile_size: (16, 16),
                        tiles: [(atlas: (0, 4), collision: OneWay)],
                        terrains: [(name: "grass", origin: (0, 0), collision: Solid)]),
             map_origin: (2, 3),
             legend: {"X": "grass", "=": (0, 4)},
             map: [
                "  ==  ",
                "XXXXXX",
             ]),
        ])"###,
    )
    .unwrap();
    let scene = PackedScene::load(dir.join("level.ron")).unwrap();
    assert_eq!(scene.dependencies(), vec![dir.join("tiles.png")]);

    let mut tree = SceneTree::new();
    let level = tree.instantiate_scene(tree.root(), &scene).unwrap();
    let ground = tree.get_node_from(level, "Ground").unwrap();
    let t = tree.tilemap(ground).unwrap();
    assert_eq!(t.tile_set.atlas_size, (8, 5), "from the image size");
    assert_eq!(t.cell_count(), 8);
    assert_eq!(t.get_cell((4, 3)), Some((0, 4)));
    assert_eq!(t.get_cell_terrain((2, 4)), Some("grass"));

    // Pack -> text -> load gives the same scene.
    let packed = PackedScene::pack(&tree, level, &dir).unwrap();
    let again = PackedScene::parse(&packed.to_ron().unwrap(), &dir).unwrap();
    let mut tree2 = SceneTree::new();
    let level2 = tree2.instantiate_scene(tree2.root(), &again).unwrap();
    assert_eq!(
        PackedScene::pack(&tree2, level2, &dir).unwrap().root,
        packed.root
    );
    // Terrain membership survives, so editing still connects edges.
    // (2, 4) is the left end of the bottom row: only an east neighbour (mask 2).
    let g2 = tree2.get_node_from(level2, "Ground").unwrap();
    assert_eq!(tree2.tilemap(g2).unwrap().get_cell((2, 4)), Some((2, 0)));
    tree2
        .tilemap_mut(g2)
        .unwrap()
        .set_cells_terrain(&[(2, 5)], 0);
    assert_eq!(
        tree2.tilemap(g2).unwrap().get_cell((2, 4)),
        Some((2, 1)),
        "east + south: mask 6"
    );
}

// ---------------------------------------------------------------------------
// Animated tiles and custom data
// ---------------------------------------------------------------------------

use rge_core::{TileAnimation, TileAnimationMode};

/// The atlas tile drawn for the cell at the given map position (one 16x16 cell).
fn drawn_atlas(tree: &mut SceneTree, cell_x: f32) -> (u32, u32) {
    let list = tree.draw_list();
    let item = list
        .items
        .iter()
        .find(|i| i.transform.translation.x == cell_x * 16.0)
        .expect("cell drawn");
    // The atlas is 8 x 5 tiles: uv.x * 8, uv.y * 5 (inset a hair) is the tile.
    ((item.uv[0] * 8.0) as u32, (item.uv[1] * 5.0) as u32)
}

#[test]
fn animated_tiles_step_through_their_frames() {
    // Water at (0, 4): 3 frames in a row (0,4) (1,4) (2,4), the last one longer.
    let mut anim = TileAnimation::new(3, 0.25);
    anim.frame_durations[2] = 0.5;
    assert_eq!(anim.total_duration(), 1.0);
    assert_eq!(anim.frame_atlas((0, 4), 2), (2, 4));
    let set = TileSet::new(TextureId::WHITE, (16, 16), (8, 5)).with_tile_animation((0, 4), anim);
    let mut layer = TileMapLayer::new(set);
    layer.set_cell((0, 0), (0, 4));
    layer.set_cell((1, 0), (5, 1)); // not animated
    let mut tree = SceneTree::new();
    tree.add_child(tree.root(), Node::tilemap("Map", layer));

    let mut seen = Vec::new();
    for _ in 0..8 {
        seen.push(drawn_atlas(&mut tree, 0.0));
        assert_eq!(drawn_atlas(&mut tree, 1.0), (5, 1));
        tree.process_step(0.125);
    }
    // 0.125 s steps: frame 0 for 2 steps, frame 1 for 2, frame 2 for 4, then loop.
    assert_eq!(
        seen,
        [
            (0, 4),
            (0, 4),
            (1, 4),
            (1, 4),
            (2, 4),
            (2, 4),
            (2, 4),
            (2, 4)
        ]
    );
    assert_eq!(drawn_atlas(&mut tree, 0.0), (0, 4), "loops");
}

#[test]
fn animation_layout_speed_and_random_starts() {
    // Godot's layout: frame i at first + (1 + separation) * (i % columns, i / columns).
    let mut a = TileAnimation::new(4, 1.0);
    a.columns = 2;
    a.separation = (1, 0);
    assert_eq!(
        (0..4).map(|i| a.frame_atlas((1, 1), i)).collect::<Vec<_>>(),
        [(1, 1), (3, 1), (1, 2), (3, 2)]
    );
    a.speed = 2.0;
    assert_eq!(a.frame_at(0.0, 0.0), 0);
    assert_eq!(a.frame_at(0.6, 0.0), 1, "twice as fast");
    assert_eq!(a.frame_at(2.1, 0.0), 0, "loops after 2 seconds");
    assert_eq!(a.frame_at(0.0, 0.5), 2, "an offset of half a loop");

    // Random start times: cells differ, but each cell is stable.
    let mut lava = TileAnimation::new(4, 0.5);
    lava.mode = TileAnimationMode::RandomStartTimes;
    let mut layer = TileMapLayer::new(
        TileSet::new(TextureId::WHITE, (16, 16), (8, 5)).with_tile_animation((0, 0), lava),
    );
    let cells: Vec<_> = (0..16).map(|x| (x, 0)).collect();
    for &c in &cells {
        layer.set_cell(c, (0, 0));
    }
    let frames: Vec<_> = cells
        .iter()
        .map(|&c| layer.cell_frame_atlas(c, 0.0, 7).unwrap())
        .collect();
    assert!(frames.iter().any(|f| *f != frames[0]), "varied: {frames:?}");
    let again: Vec<_> = cells
        .iter()
        .map(|&c| layer.cell_frame_atlas(c, 0.0, 7).unwrap())
        .collect();
    assert_eq!(frames, again);
}

#[test]
fn tiles_carry_custom_data() {
    let set = TileSet::new(TextureId::WHITE, (16, 16), (8, 5))
        .with_custom_data_layer("damage", 0)
        .with_custom_data((1, 4), "damage", 25)
        .with_custom_data((1, 4), "kind", "spikes");
    let mut layer = TileMapLayer::new(set);
    layer.set_cell((3, 3), (1, 4));
    layer.set_cell((4, 3), (2, 4));
    assert_eq!(
        layer.get_cell_custom_data((3, 3), "damage"),
        Some(&Variant::Int(25))
    );
    assert_eq!(
        layer
            .get_cell_custom_data((3, 3), "kind")
            .and_then(Variant::as_str),
        Some("spikes")
    );
    // Tiles that don't set a layer get its default; unknown names and empty cells nothing.
    assert_eq!(
        layer.get_cell_custom_data((4, 3), "damage"),
        Some(&Variant::Int(0))
    );
    assert_eq!(layer.get_cell_custom_data((4, 3), "kind"), None);
    assert_eq!(layer.get_cell_custom_data((9, 9), "damage"), None);
}

#[cfg(feature = "scene")]
#[test]
fn animations_and_custom_data_in_scene_files() {
    use rge_core::PackedScene;
    let text = r#"(
        name: "Map", type: "TileMapLayer",
        tile_set: (
            texture: "x.png", tile_size: (16, 16), atlas_size: (8, 5),
            custom_data_layers: {"damage": 0},
            tiles: [
                (atlas: (1, 4), custom_data: {"damage": 25, "kind": "spikes"}),
                (atlas: (0, 3), collision: OneWay, animation_frames: [0.2, 0.2, 0.4],
                 animation_columns: 2, animation_speed: 1.5, animation_mode: RandomStartTimes),
            ],
            terrains: [(name: "grass", origin: (0, 0), collision: Solid)],
        ),
        cells: [(0, 0, 1, 4), (1, 0, 0, 3)],
    )"#;
    let dir = std::env::temp_dir().join("rge_tile_anim_test");
    std::fs::create_dir_all(&dir).unwrap();
    image_png(&dir.join("x.png"));
    let scene = PackedScene::parse(text, &dir).unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let map = tree.add_child(tree.root(), node);
    let layer = tree.tilemap(map).unwrap();
    let a = layer.tile_set.tile_animation((0, 3)).unwrap();
    assert_eq!(a.frame_durations, [0.2, 0.2, 0.4]);
    assert_eq!(
        (a.columns, a.speed, a.mode),
        (2, 1.5, TileAnimationMode::RandomStartTimes)
    );
    assert_eq!(layer.tile_set.collision_of((0, 3)), TileCollision::OneWay);
    // A tile with only custom data keeps its terrain collision.
    assert_eq!(layer.tile_set.collision_of((1, 1)), TileCollision::Solid);
    assert_eq!(
        layer.get_cell_custom_data((0, 0), "damage"),
        Some(&Variant::Int(25))
    );
    assert_eq!(
        layer.get_cell_custom_data((1, 0), "damage"),
        Some(&Variant::Int(0))
    );

    let saved = PackedScene::pack(&tree, map, &dir)
        .unwrap()
        .to_ron()
        .unwrap();
    let back = PackedScene::parse(&saved, &dir).unwrap();
    let mut tree2 = SceneTree::new();
    let node = back.instantiate(&mut tree2).unwrap();
    let map2 = tree2.add_child(tree2.root(), node);
    assert_eq!(
        tree2.tilemap(map2).unwrap().tile_set,
        tree.tilemap(map).unwrap().tile_set
    );
}

/// Writes a small PNG for scene files that need a texture on disk.
#[cfg(feature = "scene")]
fn image_png(path: &std::path::Path) {
    let img = image::RgbaImage::from_pixel(128, 80, image::Rgba([255, 255, 255, 255]));
    img.save(path).unwrap();
}

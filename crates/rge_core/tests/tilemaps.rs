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

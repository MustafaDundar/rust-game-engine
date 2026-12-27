//! CanvasModulate and PointLight2D: what reaches the renderer.

use rge_core::DrawShape;
use rge_core::prelude::*;

#[test]
fn no_lighting_without_light_nodes() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(root, Node::rect("R", vec2(10.0, 10.0), Color::WHITE));
    tree.process_step(0.016);
    assert!(
        tree.draw_list().lighting.is_none(),
        "unlit scenes render exactly as before"
    );
}

#[test]
fn canvas_modulate_and_lights_make_the_lighting() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let night = Color::hex(0x202040);
    tree.add_child(root, Node::canvas_modulate("Night", night));
    tree.add_child(
        root,
        Node::point_light("Torch", 100.0, Color::hex(0xffaa55))
            .with_position(vec2(50.0, 60.0))
            .with_light(|l| l.energy = 1.6),
    );
    tree.add_child(
        root,
        Node::point_light("Off", 100.0, Color::WHITE).with_light(|l| l.enabled = false),
    );
    // Lights and modulates inside a canvas layer (UI) don't light the world.
    tree.add_child(
        root,
        Node::canvas_layer("Ui", 1)
            .with_child(Node::canvas_modulate("UiTint", Color::BLACK))
            .with_child(Node::point_light("UiLight", 50.0, Color::WHITE)),
    );
    tree.process_step(0.016);
    let lighting = tree.draw_list().lighting.expect("lit");
    assert_eq!(lighting.ambient, night);
    assert_eq!(lighting.lights.len(), 1);
    let l = &lighting.lights[0];
    assert_eq!(l.shape, DrawShape::Light);
    // A 200 x 200 quad centered on the light; energy (halved) rides in alpha.
    assert_eq!(l.transform.translation, vec2(-50.0, -40.0));
    assert_eq!(l.transform.matrix2.x_axis.x, 200.0);
    assert_eq!(l.color.a, 0.8);
    assert!(!l.screen_space);
}

#[test]
fn unshaded_drawing_leaves_the_lighting_out() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(root, Node::canvas_modulate("Night", Color::hex(0x202040)));
    tree.debug.unshaded = true;
    assert!(tree.draw_list().lighting.is_none());
    tree.debug.unshaded = false;
    assert!(tree.draw_list().lighting.is_some());
}

#[test]
fn lights_alone_light_a_white_world_and_animate() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let tex = tree
        .textures
        .create_rgba(64, 32, vec![255; 64 * 32 * 4], false);
    let lamp = tree.add_child(
        root,
        Node::point_light("Lamp", 10.0, Color::WHITE).with_light(|l| {
            l.texture = Some(tex);
            l.texture_scale = 2.0;
            l.offset = vec2(0.0, 16.0);
        }),
    );
    tree.process_step(0.016);
    let lighting = tree.draw_list().lighting.unwrap();
    assert_eq!(lighting.ambient, Color::WHITE);
    let l = &lighting.lights[0];
    assert_eq!(
        l.shape,
        DrawShape::Rect,
        "textured lights draw their texture"
    );
    assert_eq!(l.texture, tex);
    assert_eq!(
        (l.transform.matrix2.x_axis.x, l.transform.matrix2.y_axis.y),
        (128.0, 64.0)
    );
    assert_eq!(l.transform.translation, vec2(-64.0, -16.0));

    // "energy" and "color" animate like other properties (a flickering torch).
    tree.create_tween(lamp)
        .tween_property(lamp, "energy", 0.2f32, 0.1);
    for _ in 0..10 {
        tree.process_step(0.016);
    }
    assert_eq!(tree.point_light(lamp).unwrap().energy, 0.2);
}

#[cfg(feature = "scene")]
#[test]
fn lights_load_and_save_in_scene_files() {
    use rge_core::PackedScene;
    let text = r##"(
        name: "Level", type: "Node2D",
        children: [
            (name: "Night", type: "CanvasModulate", color: "#202040"),
            (name: "Torch", type: "PointLight2D", position: (100, 50), color: "#ffaa55",
             energy: 1.5, radius: 90, offset: (0, -10)),
        ],
    )"##;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let level = tree.add_child(root, node);
    tree.process_step(0.016);
    let torch = tree.get_node_from(level, "Torch").unwrap();
    let l = tree.point_light(torch).unwrap();
    assert_eq!(
        (l.energy, l.radius, l.offset),
        (1.5, 90.0, vec2(0.0, -10.0))
    );
    let saved = PackedScene::pack(&tree, level, ".")
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "type: \"CanvasModulate\"",
        "type: \"PointLight2D\"",
        "energy: 1.5",
        "radius: 90.0",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
}

// ---------------------------------------------------------------------------
// Shadows: LightOccluder2D
// ---------------------------------------------------------------------------

use rge_core::{CullMode, DrawItem, Lighting};

/// The corners of a shadow triangle (see `DrawItem::triangle_transform`).
fn corners(t: &DrawItem) -> [Vec2; 3] {
    let a = t.transform.translation;
    let b = a + t.transform.matrix2.x_axis;
    [a, b, b + t.transform.matrix2.y_axis]
}

fn shaded(lighting: &Lighting, p: Vec2) -> bool {
    lighting.shadows.iter().flat_map(|s| &s.triangles).any(|t| {
        let [a, b, c] = corners(t);
        let d = [
            (b - a).perp_dot(p - a),
            (c - b).perp_dot(p - b),
            (a - c).perp_dot(p - c),
        ];
        d.iter().all(|&x| x >= 0.0) || d.iter().all(|&x| x <= 0.0)
    })
}

fn square(half: f32) -> Vec<Vec2> {
    vec![
        vec2(-half, -half),
        vec2(half, -half),
        vec2(half, half),
        vec2(-half, half),
    ]
}

fn lit_scene(shadows: bool, occluder: Node) -> SceneTree {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::point_light("Lamp", 200.0, Color::WHITE).with_light(|l| l.shadow_enabled = shadows),
    );
    tree.add_child(root, occluder);
    tree.process_step(0.016);
    tree
}

#[test]
fn occluders_cast_shadows_away_from_the_light() {
    let box_ = Node::light_occluder("Box", square(10.0)).with_position(vec2(100.0, 0.0));
    let mut tree = lit_scene(true, box_);
    let lighting = tree.draw_list().lighting.unwrap();
    assert_eq!(lighting.shadows.len(), 1);
    let s = &lighting.shadows[0];
    assert_eq!((s.light, s.color), (0, Color::TRANSPARENT));
    assert_eq!(
        s.triangles.len(),
        4 * 3,
        "every edge casts (3 triangles each)"
    );
    assert!(shaded(&lighting, vec2(150.0, 0.0)), "behind the box");
    assert!(
        shaded(&lighting, vec2(400.0, 30.0)),
        "far behind, past the light's reach"
    );
    assert!(
        shaded(&lighting, vec2(100.0, 0.0)),
        "the box itself, as in Godot"
    );
    assert!(
        !shaded(&lighting, vec2(50.0, 0.0)),
        "between the light and the box"
    );
    assert!(!shaded(&lighting, vec2(150.0, 40.0)), "beside the shadow");
    assert!(
        !shaded(&lighting, vec2(-150.0, 0.0)),
        "the other side of the light"
    );

    // Without shadow_enabled (Godot's default) the light ignores occluders.
    let box_ = Node::light_occluder("Box", square(10.0)).with_position(vec2(100.0, 0.0));
    let mut tree = lit_scene(false, box_);
    assert!(tree.draw_list().lighting.unwrap().shadows.is_empty());
}

#[test]
fn masks_reach_culling_and_open_outlines() {
    let count = |occluder: Node| {
        let mut tree = lit_scene(true, occluder);
        tree.draw_list().lighting.unwrap().shadows[0]
            .triangles
            .len()
            / 3
    };
    let at = vec2(100.0, 0.0);
    let o = |f: fn(&mut rge_core::LightOccluder)| {
        Node::light_occluder("O", square(10.0))
            .with_position(at)
            .with_occluder(f)
    };
    assert_eq!(count(o(|_| {})), 4);
    assert_eq!(
        count(o(|o| o.occluder_light_mask = 2)),
        0,
        "light mask doesn't match"
    );
    // The square winds clockwise on screen. Seen from the light on its left,
    // only its left edge (the one facing the light) runs counter-clockwise.
    assert_eq!(count(o(|o| o.cull_mode = CullMode::Clockwise)), 1);
    assert_eq!(count(o(|o| o.cull_mode = CullMode::CounterClockwise)), 3);
    assert_eq!(
        count(o(|o| o.closed = false)),
        3,
        "an open outline has no closing edge"
    );
    let far = Node::light_occluder("Far", square(10.0)).with_position(vec2(1000.0, 0.0));
    assert_eq!(count(far), 0, "out of the light's reach");

    // A wall right next to the light still shades everything behind it.
    let wall = Node::light_occluder("Wall", vec![vec2(5.0, -300.0), vec2(5.0, 300.0)]);
    let mut tree = lit_scene(true, wall);
    let lighting = tree.draw_list().lighting.unwrap();
    for p in [
        vec2(10.0, 0.0),
        vec2(150.0, -150.0),
        vec2(150.0, 150.0),
        vec2(250.0, 0.0),
    ] {
        assert!(shaded(&lighting, p), "{p} is behind the wall");
    }
    assert!(!shaded(&lighting, vec2(-10.0, 100.0)));
}

#[cfg(feature = "scene")]
#[test]
fn shadows_load_and_save_in_scene_files() {
    use rge_core::PackedScene;
    let text = r##"(
        name: "Level", type: "Node2D",
        children: [
            (name: "Lamp", type: "PointLight2D", shadow_enabled: true, shadow_color: "#00000080",
             shadow_item_cull_mask: 3),
            (name: "Pillar", type: "LightOccluder2D", position: (60, 0),
             points: [(-8, -40), (8, -40), (8, 40), (-8, 40)], cull_mode: Clockwise,
             occluder_light_mask: 2),
            (name: "Fence", type: "LightOccluder2D", points: [(0, 0), (50, 0)], closed: false),
        ],
    )"##;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let level = tree.add_child(root, node);
    tree.process_step(0.016);
    let lamp = tree
        .point_light(tree.get_node_from(level, "Lamp").unwrap())
        .unwrap();
    assert!(lamp.shadow_enabled);
    assert_eq!(
        (lamp.shadow_color.a, lamp.shadow_item_cull_mask),
        (128.0 / 255.0, 3)
    );
    let pillar = tree
        .light_occluder(tree.get_node_from(level, "Pillar").unwrap())
        .unwrap();
    assert_eq!(
        (
            pillar.polygon.len(),
            pillar.cull_mode,
            pillar.occluder_light_mask
        ),
        (4, CullMode::Clockwise, 2)
    );
    let fence = tree
        .light_occluder(tree.get_node_from(level, "Fence").unwrap())
        .unwrap();
    assert!(!fence.closed);
    let saved = PackedScene::pack(&tree, level, ".")
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "shadow_enabled: true",
        "type: \"LightOccluder2D\"",
        "cull_mode: Clockwise",
        "occluder_light_mask: 2",
        "closed: false",
        "shadow_item_cull_mask: 3",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
}

// ---------------------------------------------------------------------------
// Tiles that block light, soft shadows
// ---------------------------------------------------------------------------

use rge_core::{ShadowFilter, TileCollision, TileMapLayer, TileOccluder, TileSet};

#[test]
fn tiles_block_light_with_merged_edges() {
    let set = TileSet::new(TextureId::WHITE, (16, 16), (8, 5))
        .with_terrain("stone", (4, 0), TileCollision::Solid)
        .with_terrain_occluder("stone")
        // A post: a 4 px wide outline in the middle of the tile.
        .with_occluder(
            (1, 4),
            TileOccluder::Polygon(vec![
                vec2(6.0, 0.0),
                vec2(10.0, 0.0),
                vec2(10.0, 16.0),
                vec2(6.0, 16.0),
            ]),
        );
    let mut layer = TileMapLayer::new(set);
    // A 3 x 2 block of stone: one outline of 10 tile sides, not 24.
    let block: Vec<_> = (0..3)
        .flat_map(|x| (0..2).map(move |y| (x + 5, y)))
        .collect();
    layer.set_cells_terrain(&block, 0);
    assert_eq!(layer.occluder_edges().len(), 10);
    layer.set_cell((0, 0), (1, 4));
    assert_eq!(layer.occluder_edges().len(), 14, "plus the post's 4 sides");
    layer.set_cell((1, 0), (0, 4)); // no occluder
    assert_eq!(layer.occluder_edges().len(), 14);

    // A light left of the block: the area right of it is dark.
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::point_light("Lamp", 300.0, Color::WHITE)
            .with_position(vec2(40.0, 16.0))
            .with_light(|l| l.shadow_enabled = true),
    );
    tree.add_child(root, Node::tilemap("Map", layer));
    tree.process_step(0.016);
    let lighting = tree.draw_list().lighting.unwrap();
    assert!(
        shaded(&lighting, vec2(160.0, 16.0)),
        "behind the stone block"
    );
    assert!(shaded(&lighting, vec2(100.0, 16.0)), "inside it");
    assert!(
        !shaded(&lighting, vec2(60.0, 16.0)),
        "between the light and the block"
    );
    assert!(
        !shaded(&lighting, vec2(160.0, 100.0)),
        "below the block's shadow"
    );
    // The post at x 6..10 shades the light's left.
    assert!(shaded(&lighting, vec2(2.0, 16.0)));
}

#[test]
fn shadows_carry_their_filter() {
    let mut tree = lit_scene(
        true,
        Node::light_occluder("Box", square(10.0)).with_position(vec2(100.0, 0.0)),
    );
    let lamp = tree.get_node("/root/Lamp").unwrap();
    {
        let l = tree.point_light_mut(lamp).unwrap();
        l.shadow_filter = ShadowFilter::Pcf13;
        l.shadow_filter_smooth = 4.0;
    }
    tree.process_step(0.016);
    let lighting = tree.draw_list().lighting.unwrap();
    let s = &lighting.shadows[0];
    assert_eq!(
        (s.filter, s.filter_smooth, s.origin),
        (ShadowFilter::Pcf13, 4.0, Vec2::ZERO)
    );
}

#[cfg(feature = "scene")]
#[test]
fn tile_occluders_and_filters_in_scene_files() {
    use rge_core::PackedScene;
    let dir = std::env::temp_dir().join("rge_tile_occluders");
    std::fs::create_dir_all(&dir).unwrap();
    image::RgbaImage::from_pixel(128, 80, image::Rgba([255; 4]))
        .save(dir.join("t.png"))
        .unwrap();
    let text = r#"(
        name: "Level", type: "Node2D",
        children: [
            (name: "Lamp", type: "PointLight2D", shadow_enabled: true, shadow_filter: Pcf5,
             shadow_filter_smooth: 3),
            (name: "Map", type: "TileMapLayer",
             tile_set: (texture: "t.png", tile_size: (16, 16), occlusion_light_mask: 3,
                        terrains: [(name: "stone", origin: (4, 0), collision: Solid, occluder: true)],
                        tiles: [(atlas: (0, 4), occluder: true),
                                (atlas: (1, 4), occluder_polygon: [(6, 0), (10, 0), (10, 16), (6, 16)])]),
             cells: [(0, 0, 0, 4), (1, 0, 1, 4)]),
        ],
    )"#;
    let scene = PackedScene::parse(text, &dir).unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let level = tree.add_child(root, node);
    let map = tree.get_node_from(level, "Map").unwrap();
    let set = &tree.tilemap(map).unwrap().tile_set;
    assert_eq!(set.occluder_of((0, 4)), Some(&TileOccluder::Full));
    assert_eq!(
        set.occluder_of((5, 1)),
        Some(&TileOccluder::Full),
        "a stone terrain tile"
    );
    assert!(matches!(set.occluder_of((1, 4)), Some(TileOccluder::Polygon(p)) if p.len() == 4));
    assert_eq!(set.occlusion_light_mask, 3);
    let lamp = tree
        .point_light(tree.get_node_from(level, "Lamp").unwrap())
        .unwrap();
    assert_eq!(
        (lamp.shadow_filter, lamp.shadow_filter_smooth),
        (ShadowFilter::Pcf5, 3.0)
    );
    let saved = PackedScene::pack(&tree, level, &dir)
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "shadow_filter: Pcf5",
        "occluder: true",
        "occluder_polygon:",
        "occlusion_light_mask: 3",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
}

// ---------------------------------------------------------------------------
// DirectionalLight2D and normal maps
// ---------------------------------------------------------------------------

use rge_core::{Image, LightNormal};

#[test]
fn directional_lights_cover_the_view_and_shine_along_y() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    // Rotated a quarter turn: +y becomes -x, so it shines to the left.
    tree.add_child(
        root,
        Node::directional_light("Sun", Color::rgb(1.0, 0.9, 0.8), 0.8)
            .with_rotation(std::f32::consts::FRAC_PI_2)
            .with_directional_light(|l| l.height = 0.25),
    );
    tree.process_step(0.016);
    let lighting = tree.draw_list().lighting.unwrap();
    assert_eq!(lighting.lights.len(), 1);
    let quad = &lighting.lights[0];
    assert!((quad.color.a - 0.4).abs() < 1e-6, "half the energy");
    // The quad covers the whole view (and then some).
    let view = tree.viewport_size();
    let (min, max) = (
        quad.transform.translation,
        quad.transform.translation + quad.transform.matrix2 * Vec2::ONE,
    );
    assert!(min.x <= 0.0 && min.y <= 0.0 && max.x >= view.x && max.y >= view.y);
    match lighting.light_normals[0] {
        LightNormal::Directional { toward, height } => {
            assert!(toward.distance(vec2(1.0, 0.0)) < 1e-5, "{toward}");
            assert_eq!(height, 0.25);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn directional_shadows_stretch_along_the_light() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::directional_light("Sun", Color::WHITE, 1.0).with_directional_light(|l| {
            l.shadow_enabled = true;
            l.max_distance = 300.0;
        }),
    );
    tree.add_child(
        root,
        Node::light_occluder("Box", square(10.0)).with_position(vec2(400.0, 100.0)),
    );
    tree.process_step(0.016);
    let lighting = tree.draw_list().lighting.unwrap();
    // Shining down: below the box is dark up to max_distance, above is not.
    assert!(shaded(&lighting, vec2(400.0, 200.0)));
    assert!(shaded(&lighting, vec2(400.0, 390.0)));
    assert!(!shaded(&lighting, vec2(400.0, 450.0)));
    assert!(!shaded(&lighting, vec2(400.0, 50.0)));
    assert!(!shaded(&lighting, vec2(450.0, 200.0)));
    // A crate that stays lit itself: only edges facing away cast.
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::directional_light("Sun", Color::WHITE, 1.0)
            .with_directional_light(|l| l.shadow_enabled = true),
    );
    tree.add_child(
        root,
        Node::light_occluder("Box", square(10.0))
            .with_position(vec2(400.0, 100.0))
            .with_occluder(|o| o.cull_mode = CullMode::CounterClockwise),
    );
    tree.process_step(0.016);
    let lighting = tree.draw_list().lighting.unwrap();
    assert!(!shaded(&lighting, vec2(400.0, 95.0)));
    assert!(shaded(&lighting, vec2(400.0, 150.0)));
}

#[test]
fn point_lights_report_their_height() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::point_light("Torch", 100.0, Color::WHITE)
            .with_position(vec2(50.0, 60.0))
            .with_light(|l| {
                l.height = 40.0;
                l.offset = vec2(10.0, 0.0);
            }),
    );
    tree.process_step(0.016);
    let lighting = tree.draw_list().lighting.unwrap();
    assert_eq!(
        lighting.light_normals,
        [LightNormal::Point {
            position: vec2(60.0, 60.0),
            height: 40.0
        }]
    );
    assert!(lighting.normal_maps.is_empty());
}

#[test]
fn textures_carry_normal_maps_to_the_renderer() {
    let mut tree = SceneTree::new();
    let tex = tree.textures.create_rgba(1, 1, vec![255; 4], false);
    let normal = tree
        .textures
        .create_rgba(1, 1, vec![128, 128, 255, 255], false);
    tree.textures.set_normal_map(tex, Some(normal));
    assert_eq!(tree.textures.normal_map(tex), Some(normal));
    let root = tree.root();
    tree.add_child(root, Node::point_light("L", 50.0, Color::WHITE));
    tree.process_step(0.016);
    assert_eq!(
        tree.draw_list().lighting.unwrap().normal_maps,
        [(tex, normal)]
    );
    tree.textures.set_normal_map(tex, None);
    assert_eq!(tree.textures.normal_map(tex), None);
}

#[test]
fn bump_maps_become_normal_maps_like_godot() {
    // A ramp rising to the right: normals lean left (red below 128), and a
    // flat row stays straight (128, 128, 255).
    let mut img = Image {
        width: 4,
        height: 1,
        rgba: [0u8, 64, 128, 192]
            .iter()
            .flat_map(|&h| [h, h, h, 255])
            .collect(),
    };
    img.bump_map_to_normal_map(4.0);
    let px = |x: usize| &img.rgba[x * 4..x * 4 + 4];
    assert!(px(0)[0] < 100, "{:?}", px(0));
    assert_eq!(px(0)[1], 127, "{:?}", px(0));
    assert_eq!(px(0)[3], 255);
    // Wrapping: the last pixel steps down to the first, so leans right.
    assert!(px(3)[0] > 155, "{:?}", px(3));
    // Rising downward (toward the next row) leans up: green above 128.
    let mut img = Image {
        width: 1,
        height: 2,
        rgba: vec![0, 0, 0, 255, 200, 200, 200, 255],
    };
    img.bump_map_to_normal_map(2.0);
    assert!(img.rgba[1] > 150, "{:?}", img.rgba);
    let flat_img = |v| Image {
        width: 2,
        height: 2,
        rgba: vec![v; 16],
    };
    let mut flat = flat_img(90);
    flat.bump_map_to_normal_map(5.0);
    assert_eq!(&flat.rgba[..4], &[127, 127, 255, 255]);

    // 3D OpenGL/Godot convention check with exact numbers:
    // - rising to the right: dx = (64/255)*4 -> n.x < 0 -> R = 37 (< 128), G = 127
    // - rising toward the top (y=0 high, y=1 lower): dy = (64/255)*4 -> n.y < 0 -> G = 37 (< 128)
    // - bottom wraps to top, right wraps to left, alpha is always 255.
    let mut right_ramp = Image {
        width: 4,
        height: 1,
        rgba: [0u8, 64, 128, 192]
            .iter()
            .flat_map(|&h| [h, 0, 0, 10])
            .collect(),
    };
    right_ramp.bump_map_to_normal_map(4.0);
    assert_eq!(&right_ramp.rgba[0..4], &[37, 127, 217, 255]);
    assert_eq!(&right_ramp.rgba[12..16], &[248, 127, 167, 255]);

    let mut top_ramp = Image {
        width: 1,
        height: 4,
        rgba: [192u8, 128, 64, 0]
            .iter()
            .flat_map(|&h| [h, 0, 0, 0])
            .collect(),
    };
    top_ramp.bump_map_to_normal_map(4.0);
    assert_eq!(&top_ramp.rgba[0..4], &[127, 37, 217, 255]);
    assert_eq!(&top_ramp.rgba[12..16], &[127, 248, 167, 255]);
}

#[cfg(all(feature = "scene", feature = "image"))]
#[test]
fn directional_lights_and_normal_maps_in_scene_files() {
    use rge_core::PackedScene;
    let dir = std::env::temp_dir().join("rge_normal_map_scene");
    std::fs::create_dir_all(&dir).unwrap();
    let mut png = Image {
        width: 1,
        height: 1,
        rgba: vec![200, 100, 50, 255],
    };
    std::fs::write(dir.join("rock.png"), png.to_png().unwrap()).unwrap();
    png.rgba = vec![128, 128, 255, 255];
    std::fs::write(dir.join("rock_n.png"), png.to_png().unwrap()).unwrap();
    let text = r##"(
        name: "Level", type: "Node2D",
        children: [
            (name: "Sun", type: "DirectionalLight2D", rotation_degrees: 30, color: "#ffeecc",
             energy: 0.7, height: 0.3, max_distance: 500, shadow_enabled: true),
            (name: "Torch", type: "PointLight2D", height: 64),
            (name: "Rock", type: "Sprite2D", texture: "rock.png", normal_map: "rock_n.png"),
        ],
    )"##;
    let scene = PackedScene::parse(text, &dir).unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let level = tree.add_child(root, node);
    let sun = tree.get_node_from(level, "Sun").unwrap();
    let l = tree.directional_light(sun).unwrap();
    assert_eq!(
        (l.energy, l.height, l.max_distance, l.shadow_enabled),
        (0.7, 0.3, 500.0, true)
    );
    let torch = tree.get_node_from(level, "Torch").unwrap();
    assert_eq!(tree.point_light(torch).unwrap().height, 64.0);
    let rock = tree.get_node_from(level, "Rock").unwrap();
    let NodeKind::Sprite2D { texture, .. } = tree.node(rock).unwrap().kind else {
        panic!("not a sprite");
    };
    assert!(tree.textures.normal_map(texture).is_some());
    let saved = PackedScene::pack(&tree, level, &dir)
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "type: \"DirectionalLight2D\"",
        "max_distance: 500.0",
        "height: 0.3",
        "height: 64.0",
        "normal_map: \"rock_n.png\"",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
}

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

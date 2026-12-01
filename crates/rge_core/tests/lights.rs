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

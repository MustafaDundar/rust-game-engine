//! Numbers no game means to use, but a slip of the finger in a scene file
//! can hold: they must not crash the game, use up its memory or hang it.
#![cfg(all(feature = "scene", feature = "image"))]

use std::time::{Duration, Instant};

use rge_core::prelude::*;
use rge_core::{PackedScene, SceneError, TileMapLayer, TileSet};

/// Loads a scene, runs and draws a few frames, all in reasonable time.
fn run(text: &str) -> Result<SceneTree, SceneError> {
    let start = Instant::now();
    let mut tree = SceneTree::new();
    let scene = PackedScene::parse(text, env!("CARGO_MANIFEST_DIR"))
        .unwrap_or_else(|e| panic!("{text}: {e}"));
    let root = tree.root();
    let result = tree.instantiate_scene(root, &scene);
    tree.draw_list();
    for _ in 0..3 {
        tree.physics_step(1.0 / 60.0);
        tree.process_step(1.0 / 60.0);
    }
    tree.draw_list();
    let took = start.elapsed();
    assert!(took < Duration::from_secs(5), "{text} took {took:?}");
    result.map(|_| tree)
}

#[test]
fn text_of_any_size() {
    for size in [
        "-5", "0", "1500", "20000", "100000", "1e9", "1e30", "inf", "NaN",
    ] {
        for node in [
            r#"type: "Label", text: "Hi", font_size: S"#,
            r#"type: "Label", text: "Hi", msdf: true, font_size: S"#,
            r#"type: "RichTextLabel", text: "Hello world", font_size: S"#,
            r#"type: "TextEdit", text: "Hello world", font_size: S"#,
            r#"type: "LineEdit", text: "Hello world", font_size: S"#,
            r#"type: "Tree", tree_items: [(text: ["Hello world"])], font_size: S"#,
            r#"type: "ItemList", items: ["Hello world"], font_size: S"#,
            r#"type: "Button", text: "Hi", theme_overrides: {"font_size": S}"#,
        ] {
            run(&format!("(name: \"N\", {})", node.replace('S', size))).unwrap();
        }
    }
}

#[test]
fn too_large_glyphs_keep_their_width() {
    let mut tree = SceneTree::new();
    let font = rge_core::FontId::DEFAULT;
    let small = tree.fonts.measure(font, "Hi", 100.0);
    let large = tree.fonts.measure(font, "Hi", 100_000.0);
    assert!((large.x / small.x / 1000.0 - 1.0).abs() < 0.02, "{large}");
    assert_eq!(tree.fonts.measure(font, "Hi", f32::NAN), Vec2::ZERO);
}

#[test]
fn curves_of_any_length() {
    for curve in [
        "curve: [(0, 0), (1e30, 0)]",
        "curve: [(0, 0), (1000000, 0)], bake_interval: 0.01",
        "curve: [(position: (0, 0), out: (1e30, 0)), (100, 0)]",
        "curve: [(position: (0, 0), out: (inf, 0)), (100, 0)]",
        "curve: [(0, 0), (NaN, 0)]",
        "curve: [(0, 0), (100, 0)], bake_interval: NaN",
        "curve: [(0, 0), (100, 0)], bake_interval: 0",
    ] {
        run(&format!(
            r#"(name: "P", type: "Path2D", {curve}, children: [(name: "F", type: "PathFollow2D", progress: 5)])"#
        ))
        .unwrap();
    }
}

#[test]
fn a_long_curve_is_baked_with_a_wider_interval() {
    let mut curve = Curve2D::from_points([vec2(0.0, 0.0), vec2(1_000_000.0, 0.0)]);
    curve.bake_interval = 0.01;
    assert!(curve.baked_points().len() <= 100_000);
    assert!((curve.baked_length() - 1_000_000.0).abs() < 1.0);
    let p = curve.sample_baked(400_000.0, false);
    assert!((p.x - 400_000.0).abs() < 1.0, "{p}");
    // Points that are no place are left out.
    let mut curve = Curve2D::from_points([vec2(0.0, 0.0), vec2(f32::NAN, 0.0), vec2(50.0, 0.0)]);
    assert_eq!(curve.baked_length(), 50.0);
}

#[test]
fn navigation_outlines_out_of_range_are_an_error() {
    for region in [
        "outlines: [[(0, 0), (1e30, 0), (0, 1e30)]]",
        "outlines: [[(0, 0), (NaN, 0), (0, 100)]]",
        "outlines: [[(0, 0), (100, 0), (0, 100)]], agent_radius: 1e30",
    ] {
        let error = run(&format!(
            r#"(name: "N", type: "NavigationRegion2D", {region})"#
        ))
        .err()
        .expect(region);
        assert!(error.to_string().contains("outlines"), "{error}");
    }
    run(r#"(name: "N", type: "NavigationRegion2D", outlines: [[(0, 0), (1000000, 0), (0, 1000000)]])"#)
        .unwrap();
}

#[test]
fn tiles_of_no_size() {
    let tiles = |set: &str| {
        run(&format!(
            r#"(name: "T", type: "TileMapLayer", tile_set: (texture: "../rge/examples/assets/tileset.png", {set}),
                cells: [(0, 0, 0, 0)], map: ["\#"], legend: {{"\#": (1, 0)}})"#
        ).replace("\\#", "#"))
    };
    let error = tiles("tile_size: (0, 16)").err().unwrap();
    assert!(error.to_string().contains("tile_size"), "{error}");
    tiles("tile_size: (16, 16), atlas_size: (0, 0)").unwrap();
    tiles(
        "tile_size: (16, 16), terrains: [(name: \"g\", origin: (4294967295, 4294967295))], \
         tiles: [(atlas: (0, 0), animation_frames: [0.1, 0.1], animation_separation: (4294967295, 0))]",
    )
    .unwrap();

    // Made by code, such a layer draws without an overflow.
    let mut tree = SceneTree::new();
    let tex = tree.textures.create_rgba(1, 1, vec![255; 4], false);
    let mut layer = TileMapLayer::new(TileSet::new(tex, (0, 0), (1, 1)));
    layer.set_cell((0, 0), (0, 0));
    tree.add_child(tree.root(), Node::tilemap("T", layer));
    tree.process_step(0.016);
    tree.draw_list();
}

#[test]
fn other_numbers_out_of_range() {
    for node in [
        r#"type: "Node2D", z_index: 2147483647, children: [(name: "B", type: "ColorRect", z_index: 5)]"#,
        r#"type: "AnimatedSprite2D", hframes: 4, animations: [(name: "a", fps: 1e30, frames: [0, 1])]"#,
        r#"type: "ItemList", max_columns: 3, size: (0, 0), items: ["a"]"#,
        r#"type: "ScrollContainer", size: (-5, NaN), children: [(name: "B", type: "Button", size: (1e30, 1e30))]"#,
    ] {
        run(&format!("(name: \"N\", {node})")).unwrap();
    }
}

//! Loading, instancing and saving scene files.
#![cfg(all(feature = "scene", feature = "image"))]

use std::path::PathBuf;

use rge_core::prelude::*;
use rge_core::{PackedScene, SceneError};

#[derive(Default)]
struct Player {
    speed: f32,
    hits: u32,
}

impl Script for Player {
    fn ready(&mut self, ctx: &mut Ctx) {
        self.speed = ctx.meta_f32("speed", 100.0);
    }
    fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, _args: &[Variant]) {
        if method == "on_hit" {
            self.hits += 1;
        }
    }
}

fn tree() -> SceneTree {
    let mut tree = SceneTree::new();
    tree.scripts.register::<Player>("Player");
    tree
}

/// A fresh temp directory for file-based tests.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rge-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const LEVEL: &str = r##"
// Comments are allowed in RON.
(
    name: "Level",
    children: [
        (name: "Floor", type: "StaticBody2D", position: (400, 560), shape: Rect(size: (800, 40)),
         children: [(name: "Fill", type: "ColorRect", size: (800, 40), position: (-400, -20), color: "#6a994e")]),
        (name: "Ledge", type: "StaticBody2D", one_way: true, shape: Rect(size: (100, 10)), collision_layer: 2),
        (name: "Player", type: "CharacterBody2D", script: "Player", shape: Rect(size: (30, 30)),
         groups: ["player"], meta: {"speed": 280.0, "label": "hero"}, collision_mask: 3,
         connections: [(from: "../Spikes", signal: "body_entered", method: "on_hit")]),
        (name: "Spikes", type: "Area2D", shape: Circle(radius: 10), position: (0, 0)),
        (name: "Sparks", type: "CPUParticles2D", amount: 12, one_shot: true, explosiveness: 1.0,
         emission: Circle(radius: 4), initial_velocity: (50, 120), color: (1.0, 0.8, 0.2), color_end: "#ff000000"),
        (name: "Hud", type: "CanvasLayer", layer: 3, children: [
            (name: "Score", type: "Label", text: "Skor: 0", font_size: 24, align: "center", anchor: (0.5, 0.0)),
            (name: "Play", type: "Button", text: "Play", size: (200, 50), color: (0.1, 0.5, 0.4, 1.0)),
        ]),
        (name: "Tick", type: "Timer", wait_time: 0.5, autostart: true),
    ],
)
"##;

#[test]
fn parses_and_instantiates_a_hand_written_scene() {
    let mut tree = tree();
    let scene = PackedScene::parse(LEVEL, ".").unwrap();
    let root = tree.instantiate_scene(tree.root(), &scene).unwrap();
    tree.flush_ready();

    let get = |tree: &SceneTree, path: &str| {
        tree.get_node_from(root, path)
            .unwrap_or_else(|| panic!("{path}"))
    };
    let player = get(&tree, "Player");
    assert_eq!(
        tree.script_mut::<Player>(player).unwrap().speed,
        280.0,
        "meta reached the script"
    );
    assert!(tree.node(player).unwrap().is_in_group("player"));
    assert_eq!(tree.body_mut(player).unwrap().collision_mask, 3);
    assert!(matches!(
        tree.node(get(&tree, "Ledge")).unwrap().kind,
        NodeKind::StaticBody2D {
            one_way: true,
            collision_layer: 2,
            ..
        }
    ));
    let NodeKind::ColorRect { color, .. } = tree.node(get(&tree, "Floor/Fill")).unwrap().kind
    else {
        panic!()
    };
    assert_eq!(color, Color::hex(0x6a994e));
    let NodeKind::CpuParticles2D(p) = &tree.node(get(&tree, "Sparks")).unwrap().kind else {
        panic!()
    };
    assert_eq!(
        (p.amount, p.one_shot, p.initial_velocity),
        (12, true, (50.0, 120.0))
    );
    assert_eq!(p.color_end.unwrap().a, 0.0);
    assert!(
        matches!(&tree.node(get(&tree, "Hud/Score")).unwrap().kind, NodeKind::Label { text, align: HAlign::Center, .. } if text == "Skor: 0")
    );
    assert!(tree.node(get(&tree, "Hud/Score")).unwrap().anchor.is_some());

    // The connection declared in the file works.
    tree.emit_signal(
        get(&tree, "Spikes"),
        "body_entered",
        [Variant::Node(player)],
    );
    tree.flush_signals();
    assert_eq!(tree.script_mut::<Player>(player).unwrap().hits, 1);
}

#[test]
fn helpful_errors() {
    let mut tree = tree();
    let unknown_type = PackedScene::parse(r#"(name: "A", type: "Spaceship")"#, ".").unwrap();
    assert!(matches!(
        unknown_type.instantiate(&mut tree),
        Err(SceneError::UnknownType { .. })
    ));

    let unknown_script = PackedScene::parse(r#"(name: "A", script: "Enemy")"#, ".").unwrap();
    let err = unknown_script.instantiate(&mut tree).err().unwrap();
    assert!(err.to_string().contains("register"), "{err}");

    // Areas and static bodies may get their shapes from CollisionPolygon2D children;
    // characters and rigid bodies need one.
    let missing_shape = PackedScene::parse(r#"(name: "A", type: "CharacterBody2D")"#, ".").unwrap();
    assert!(matches!(
        missing_shape.instantiate(&mut tree),
        Err(SceneError::MissingField { field: "shape", .. })
    ));

    // Typos in field names are caught instead of silently ignored.
    let typo = PackedScene::parse(r#"(name: "A", positon: (1, 2))"#, ".");
    assert!(matches!(typo, Err(SceneError::Parse { .. })));
}

#[test]
fn sub_scenes_are_instanced_with_overrides_and_cycles_are_rejected() {
    let dir = temp_dir("instances");
    std::fs::write(
        dir.join("coin.ron"),
        r##"(name: "Coin", type: "Area2D", shape: Circle(radius: 12), groups: ["coins"],
            children: [(name: "Look", type: "Circle2D", radius: 12, color: "#ffd166")])"##,
    )
    .unwrap();
    std::fs::write(
        dir.join("level.ron"),
        r#"(name: "Level", children: [
            (name: "CoinA", instance: "coin.ron", position: (100, 50)),
            (name: "CoinB", instance: "coin.ron", position: (200, 50), groups: ["bonus"]),
        ])"#,
    )
    .unwrap();
    let mut tree = tree();
    let level = tree.load_scene(tree.root(), dir.join("level.ron")).unwrap();
    let b = tree.get_node_from(level, "CoinB").unwrap();
    assert_eq!(tree.node(b).unwrap().transform.position, vec2(200.0, 50.0));
    assert!(
        tree.node(b).unwrap().is_in_group("coins") && tree.node(b).unwrap().is_in_group("bonus")
    );
    assert!(tree.get_node_from(level, "CoinA/Look").is_some());
    assert_eq!(tree.get_nodes_in_group("coins").len(), 2);

    std::fs::write(
        dir.join("loop.ron"),
        r#"(name: "Loop", children: [(instance: "loop.ron")])"#,
    )
    .unwrap();
    let err = tree
        .load_scene(tree.root(), dir.join("loop.ron"))
        .err()
        .unwrap();
    assert!(matches!(err, SceneError::Recursive(_)), "{err}");
}

#[test]
fn scenes_that_instance_each_other_are_an_error() {
    let dir = std::env::temp_dir().join(format!("rge_scene_circle_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for folder in ["a", "b"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    let write = |file: &str, text: &str| std::fs::write(dir.join(file), text).unwrap();
    // Each round makes the path longer: a/../b/../a/...
    write(
        "a/a.ron",
        r#"(name: "A", children: [(name: "B", instance: "../b/b.ron"), (name: "B2", instance: "../b/b.ron")])"#,
    );
    write(
        "b/b.ron",
        r#"(name: "B", children: [(name: "A", instance: "../a/a.ron"), (name: "A2", instance: "../a/a.ron")])"#,
    );
    let scene = PackedScene::load(dir.join("a/a.ron")).unwrap();
    let err = scene.instantiate(&mut tree()).err().unwrap();
    assert!(matches!(err, SceneError::Recursive(_)), "{err}");
    let (_, problems) = scene.instantiate_lenient(&mut tree());
    assert_eq!(problems.len(), 8);
    assert!(
        problems
            .iter()
            .all(|p| matches!(p.error, SceneError::Recursive(_)))
    );
    assert!(scene.dependencies().len() < 8);

    // Through a link every path is a new one; the system stops at some depth.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(".", dir.join("again")).unwrap();
        write(
            "link.ron",
            r#"(name: "L", children: [(name: "M", instance: "again/link.ron")])"#,
        );
        let scene = PackedScene::load(dir.join("link.ron")).unwrap();
        assert!(scene.instantiate(&mut tree()).is_err());
        assert_eq!(scene.instantiate_lenient(&mut tree()).1.len(), 1);
        assert!(scene.dependencies().len() < 60);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn packing_a_live_tree_round_trips() {
    let mut original = tree();
    let level = original.add_child(
        original.root(),
        Node::node2d("Level").with_children([
            Node::static_body(
                "Floor",
                Shape2D::Rect {
                    size: vec2(800.0, 40.0),
                },
            )
            .with_position(vec2(400.0, 560.0))
            .with_child(
                Node::rect("Fill", vec2(800.0, 40.0), Color::hex(0x6a994e))
                    .with_position(vec2(-400.0, -20.0)),
            ),
            Node::character_body("Player", Shape2D::Circle { radius: 15.0 })
                .with_script(Player::default())
                .with_meta("speed", 300.0)
                .with_rotation(std::f32::consts::FRAC_PI_2)
                .with_connection("../Spikes", "body_entered", "on_hit"),
            Node::area(
                "Spikes",
                Shape2D::Rect {
                    size: vec2(10.0, 10.0),
                },
            )
            .with_collision_mask(6),
            Node::canvas_layer("Hud", 2).with_child(
                Node::label("Score", "Skor: 0", 24.0, Color::WHITE)
                    .with_align(HAlign::Right)
                    .with_anchor(vec2(1.0, 0.0)),
            ),
            Node::particles(
                "Smoke",
                rge_core::Particles {
                    amount: 30,
                    color_end: Some(Color::rgba(0.5, 0.5, 0.5, 0.0)),
                    emission_shape: rge_core::EmissionShape::Ring {
                        inner: 2.0,
                        outer: 6.0,
                    },
                    ..Default::default()
                },
            ),
        ]),
    );
    original.flush_ready();

    let packed = PackedScene::pack(&original, level, ".").unwrap();
    let text = packed.to_ron().unwrap();
    assert!(
        text.contains("\"Player\"") && text.contains("speed"),
        "{text}"
    );
    assert!(
        !text.contains("Some("),
        "implicit_some keeps the file clean:\n{text}"
    );

    let reparsed = PackedScene::parse(&text, ".").unwrap();
    assert_eq!(reparsed.root, packed.root, "text round trip is lossless");

    let mut copy = tree();
    let level2 = copy.instantiate_scene(copy.root(), &reparsed).unwrap();
    copy.flush_ready();
    assert_eq!(copy.tree_string(), original.tree_string());

    let player = copy.get_node_from(level2, "Player").unwrap();
    assert_eq!(copy.script_mut::<Player>(player).unwrap().speed, 300.0);
    assert!(
        (copy.node(player).unwrap().transform.rotation - std::f32::consts::FRAC_PI_2).abs() < 1e-5
    );
    let spikes = copy.get_node_from(level2, "Spikes").unwrap();
    assert!(copy.is_connected(spikes, "body_entered", player, "on_hit"));
    assert_eq!(
        PackedScene::pack(&copy, level2, ".").unwrap().root,
        packed.root,
        "pack(instantiate(pack(x))) == pack(x)"
    );
}

#[test]
fn textures_are_loaded_once_and_saved_as_relative_paths() {
    let dir = temp_dir("textures");
    let img = image::RgbaImage::from_raw(4, 2, vec![255; 4 * 2 * 4]).unwrap();
    std::fs::create_dir_all(dir.join("art")).unwrap();
    img.save(dir.join("art/hero.png")).unwrap();
    std::fs::write(
        dir.join("scene.ron"),
        r#"(name: "S", children: [
            (name: "A", type: "Sprite2D", texture: "art/hero.png"),
            (name: "B", type: "Sprite2D", texture: "art/hero.png", size: (64, 32)),
        ])"#,
    )
    .unwrap();
    let mut tree = tree();
    let s = tree.load_scene(tree.root(), dir.join("scene.ron")).unwrap();
    let tex = |path: &str| match tree
        .node(tree.get_node_from(s, path).unwrap())
        .unwrap()
        .kind
    {
        NodeKind::Sprite2D { texture, size, .. } => (texture, size),
        _ => unreachable!(),
    };
    let (ta, sa) = tex("A");
    let (tb, sb) = tex("B");
    assert_eq!(ta, tb, "cached");
    assert_eq!(sa, vec2(4.0, 2.0), "defaults to the image size");
    assert_eq!(sb, vec2(64.0, 32.0));

    let packed = PackedScene::pack(&tree, s, &dir).unwrap();
    assert_eq!(
        packed.root.children[0].texture.as_deref(),
        Some("art/hero.png")
    );
}

#[test]
fn scenes_and_textures_load_from_embedded_files() {
    // Nothing exists on disk: everything comes from `rge_core::fs` (as in a browser).
    let dir = PathBuf::from("/rge-embedded-test/game");
    let mut png = Vec::new();
    image::RgbaImage::from_raw(3, 5, vec![200; 3 * 5 * 4])
        .unwrap()
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    rge_core::fs::embed(dir.join("../art/gem.png"), png.leak());
    rge_core::fs::embed(
        dir.join("gem.ron"),
        br#"(name: "Gem", type: "Sprite2D", texture: "../art/gem.png")"#,
    );
    rge_core::fs::embed(
        dir.join("level.ron"),
        br#"(name: "Level", children: [(instance: "gem.ron", position: (5, 6))])"#,
    );
    assert!(!dir.join("level.ron").exists());

    let mut tree = tree();
    let level = tree.load_scene(tree.root(), dir.join("level.ron")).unwrap();
    let gem = tree.get_node_from(level, "Gem").unwrap();
    assert_eq!(tree.node(gem).unwrap().transform.position, vec2(5.0, 6.0));
    match tree.node(gem).unwrap().kind {
        NodeKind::Sprite2D { size, .. } => assert_eq!(size, vec2(3.0, 5.0)),
        _ => unreachable!(),
    }
}

#[test]
fn lenient_instantiation_keeps_what_it_can() {
    let dir = temp_dir("lenient");
    std::fs::write(
        dir.join("sub.ron"),
        r#"(name: "Sub", type: "Node2D", children: [
            (name: "Lost", type: "Sprite2D", texture: "gone.png"),
        ])"#,
    )
    .unwrap();
    std::fs::write(dir.join("loop.ron"), r#"(name: "L", instance: "loop.ron")"#).unwrap();
    let text = r##"(name: "Level", children: [
        (name: "New", type: "Later3D", position: (3, 4), children: [
            (name: "Child", type: "Label", text: "kept", script: "Missing"),
        ]),
        (name: "Tree", type: "Sprite2D", texture: "gone.png", size: (10, 20)),
        (name: "Text", type: "Label", text: "Hi", font: "gone.ttf", font_size: 30),
        (name: "Box", type: "RigidBody2D", visible: false),
        (name: "Tiles", type: "TileMapLayer"),
        (name: "A", instance: "sub.ron", position: (1, 2), children: [
            (name: "Extra", type: "What"),
        ]),
        (name: "B", instance: "nowhere.ron", rotation_degrees: 90),
        (name: "C", instance: "loop.ron"),
        (name: "Styled", type: "Button", text: "x", theme: "gone.ron",
         theme_overrides: {"font_color": "nonsense", "font_size": 20},
         material: (blend_mode: Add, shader: "gone.wgsl")),
        (name: "Fine", type: "ColorRect", size: (5, 5)),
    ])"##;
    let scene = PackedScene::parse(text, &dir).unwrap();
    let mut tree = tree();
    assert!(scene.instantiate(&mut tree).is_err());

    let (node, problems) = scene.instantiate_lenient(&mut tree);
    let list: Vec<(&[usize], String)> = problems
        .iter()
        .map(|p| (&p.path[..], p.error.to_string()))
        .collect();
    let paths: Vec<&[usize]> = list.iter().map(|(p, _)| *p).collect();
    assert_eq!(
        paths,
        [
            &[0][..],
            &[0, 0],
            &[1],
            &[2],
            &[3],
            &[4],
            &[5],
            &[5, 0],
            &[6],
            &[7],
            &[8],
            &[8],
            &[8],
        ],
        "{list:#?}"
    );
    assert!(matches!(
        problems[1].error,
        SceneError::UnknownScript { .. }
    ));
    let id = tree.add_child(tree.root(), node);
    let get = |path: &str| {
        tree.node(tree.get_node_from(id, path).expect(path))
            .unwrap()
    };
    assert_eq!(get("New").kind.class_name(), "Node2D");
    assert_eq!(get("New").transform.position, vec2(3.0, 4.0));
    assert_eq!(get("New/Child").kind.class_name(), "Label");
    assert!(matches!(
        get("Tree").kind,
        NodeKind::Sprite2D { size, .. } if size == vec2(10.0, 20.0)
    ));
    assert_eq!(get("Text").kind.class_name(), "Label");
    assert!(!get("Box").visible);
    assert_eq!(get("A").transform.position, vec2(1.0, 2.0));
    assert_eq!(get("A/Lost").kind.class_name(), "Sprite2D");
    assert_eq!(get("A/Extra").kind.class_name(), "Node2D");
    assert_eq!(get("B").kind.class_name(), "Node2D");
    assert_eq!(get("Styled").kind.class_name(), "Button");
    assert_eq!(get("Fine").kind.class_name(), "ColorRect");
    tree.process_step(0.016);
    tree.draw_list();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn normal_maps_are_dependencies() {
    let scene = PackedScene::parse(
        r#"(name: "S", type: "Sprite2D", texture: "a.png", normal_map: "a_n.png")"#,
        "art",
    )
    .unwrap();
    assert_eq!(
        scene.dependencies(),
        [PathBuf::from("art/a.png"), PathBuf::from("art/a_n.png")]
    );
}

#[test]
fn color_values() {
    use rge_core::scene_file::ColorValue;
    let red = ColorValue::from_color(Color::rgb(1.0, 0.0, 0.0));
    assert_eq!(red, ColorValue::Hex("#ff0000".into()));
    assert_eq!(red.color(), Some(Color::rgb(1.0, 0.0, 0.0)));
    assert_eq!(ColorValue::Hex("reddish".into()).color(), None);
}

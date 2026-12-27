//! The scene in the editor: it is shown, and that is all it does.

use std::path::{Path, PathBuf};

use rge::rge_core::{CanvasView, Rect2, node_types};
use rge::{NodeKind, SceneTree, Vec2, vec2};
use rge_editor::document::{Document, Edit, FieldChange};
use rge_editor::file::from_text;
use rge_editor::stage::{Stage, Sync};
use rge_editor::text::NodeUid;

const WINDOW: Vec2 = Vec2::new(1280.0, 720.0);

fn view() -> CanvasView {
    CanvasView {
        size: vec2(800.0, 600.0),
        scale: 1.0,
        center: WINDOW * 0.5,
        zoom: 0.5,
    }
}

fn scenes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../rge/examples/scenes")
}

/// A document and its stage. Paths start at the example scenes.
fn show(text: &str) -> (Document, Stage) {
    let d = from_text(text).expect("a scene");
    let mut stage = Stage::new(WINDOW);
    assert_eq!(stage.sync(d.scene(), &scenes()), Sync::Fresh);
    (d, stage)
}

fn find(d: &Document, name: &str) -> NodeUid {
    let found = d.scene().nodes().find(|n| n.desc().name == name);
    found.unwrap_or_else(|| panic!("no node {name}")).uid()
}

fn names(d: &Document, nodes: &[NodeUid]) -> Vec<String> {
    let name = |n: &NodeUid| d.scene().node(*n).expect("exists").desc().name.clone();
    nodes.iter().map(name).collect()
}

fn set(d: &mut Document, node: &str, field: &str, value: &str) {
    let edit = Edit::Set(vec![FieldChange::new(find(d, node), field, value)]);
    d.apply(edit, "Set", None, 0.0).expect("a good value");
}

/// What the stage draws, as text.
fn drawn(stage: &mut Stage) -> String {
    let mut list = stage.tree_mut().draw_list_in(view());
    for item in &mut list.items {
        // Glyphs are where the texture had room when they were first drawn.
        if item.texture == rge::TextureId(1) {
            item.uv = [0.0; 4];
        }
    }
    format!("{list:?}")
}

/// It is a canvas: what a camera sees in 3D would only hide behind it.
#[test]
fn nothing_3d_is_drawn() {
    let text = r#"(format: 4, name: "World", type: "Node3D", children: [
        (name: "Eyes", type: "Camera3D"),
        (name: "Crate", type: "MeshInstance3D", properties: {"mesh": {"type": "BoxMesh"}}),
        (name: "Sun", type: "DirectionalLight3D"),
        (name: "Lamp", type: "OmniLight3D"),
        (name: "Spot", type: "SpotLight3D"),
        (name: "Sky", type: "WorldEnvironment", properties: {"background_mode": "color"}),
    ])"#;
    let (_, mut stage) = show(text);
    let tree = stage.tree_mut();
    assert!(tree.current_camera_3d().is_some());
    let shown = tree.get_node("World/Crate").expect("a crate");
    let mesh = tree.mesh_instance_3d(shown).expect("shows a mesh").mesh;
    assert!(tree.meshes.get(mesh).is_some());
    assert!(tree.draw_list_in(view()).scene_3d.is_none());
}

#[test]
fn nothing_in_the_scene_acts() {
    let (d, mut stage) = show(
        r##"(name: "All", script: "Boom", children: [
            (name: "Timer", type: "Timer", autostart: true, wait_time: 0.01,
             connections: [(from: ".", signal: "timeout", method: "boom")]),
            (name: "Sound", type: "AudioStreamPlayer", stream: "x.ogg", autoplay: true),
            (name: "Camera", type: "Camera2D", position: (5000, 5000), current: true, zoom: (9, 9)),
            (name: "Edit", type: "LineEdit", text: "abc", size: (100, 30)),
            (name: "Body", type: "RigidBody2D", shape: Circle(radius: 5), position: (100, 100)),
            (name: "Box", type: "ColorRect", size: (10, 10), color: "#ff0000"),
            (name: "Anim", type: "AnimationPlayer", autoplay: "a", library: {
                "a": (length: 1, tracks: [(path: "Box:position", keys: [(0, (70, 70)), (1, (90, 90))])]),
            }),
            (name: "Coin", instance: "coin.ron"),
            (name: "Night", type: "CanvasModulate", color: "#000000"),
        ])"##,
    );
    let mut editor = SceneTree::new();
    let picture = editor.textures.create_rgba(1, 1, vec![0; 4], true);
    // The editor's own user types and clicks.
    editor.input.set_mouse_position(vec2(5.0, 5.0));
    let before = drawn(&mut stage);
    for _ in 0..100 {
        stage.refresh();
        assert!(stage.draw(&mut editor, picture, view()));
        assert_eq!(stage.sync(d.scene(), &scenes()), Sync::Same);
        editor.process_step(0.1);
    }
    assert_eq!(drawn(&mut stage), before);
    assert_eq!(stage.error(), None);
    let kind = |name: &str| {
        let id = stage.node(find(&d, name)).expect("alive");
        stage.tree().node(id).expect("alive")
    };
    assert!(matches!(
        kind("Timer").kind,
        NodeKind::Timer { running: false, .. }
    ));
    assert!(matches!(
        kind("Sound").kind,
        NodeKind::AudioStreamPlayer { playing: false, .. }
    ));
    assert_eq!(kind("Box").transform.position, Vec2::ZERO);
    assert_eq!(kind("Body").transform.position, vec2(100.0, 100.0));
    let text = stage
        .tree()
        .node(stage.node(find(&d, "Edit")).expect("alive"));
    assert!(matches!(&text.expect("alive").kind, NodeKind::LineEdit(e) if e.text() == "abc"));
    // Scripts are no problem here, a missing sound is.
    let problems = names(
        &d,
        &stage.problems().iter().map(|p| p.0).collect::<Vec<_>>(),
    );
    assert!(
        problems.iter().all(|p| p == "Sound"),
        "{:?}",
        stage.problems()
    );
    // The scene's darkness ends at the picture.
    assert!(editor.draw_list().lighting.is_none());
}

#[test]
fn live_nodes_belong_to_nodes_of_the_file() {
    let (d, stage) = show(
        r#"(name: "R", children: [
            (name: "A"), (name: "A", position: (1, 1)),
            (name: "Coin", instance: "coin.ron", children: [(name: "Mine"), (name: "Body")]),
            (name: "Gone", instance: "none.ron", children: [(name: "Kept")]),
            (name: "Odd", type: "FromAGame"),
        ])"#,
    );
    for (i, node) in d.scene().nodes().enumerate() {
        let id = stage
            .node(node.uid())
            .unwrap_or_else(|| panic!("node {i} is alive"));
        let live = stage.tree().node(id).expect("alive");
        // The engine numbers a second name.
        assert!(live.name.starts_with(&node.desc().name), "{}", live.name);
    }
    let coin = stage
        .tree()
        .node(stage.node(find(&d, "Coin")).expect("alive"))
        .expect("alive");
    assert_eq!(coin.children().len(), 6);
    let mine = stage.node(find(&d, "Mine")).expect("alive");
    assert_eq!(coin.children()[4], mine);
    let mut problems = names(
        &d,
        &stage.problems().iter().map(|p| p.0).collect::<Vec<_>>(),
    );
    problems.dedup();
    assert_eq!(problems, ["Gone", "Odd"]);
}

#[test]
fn moving_nodes_is_the_same_as_building_them_again() {
    let text = std::fs::read_to_string(scenes().join("level.ron")).expect("readable");
    let menu = r#"(name: "Menu", type: "CanvasLayer", children: [
        (name: "List", type: "VBoxContainer", position: (50, 60), children: [
            (name: "Play", type: "Button", text: "Play", size: (100, 30), position: (3, 4)),
            (name: "Quit", type: "Button", text: "Quit", size: (120, 30)),
        ]),
        (name: "Path", type: "Path2D", curve: [(0, 0), (100, 0)], children: [
            (name: "On", type: "PathFollow2D", progress: 50, children: [
                (name: "Dot", type: "Circle2D", radius: 4)]),
        ]),
        (name: "Corner", type: "Label", text: "x", anchor: (1, 1), position: (-20, -20)),
    ])"#;
    for (text, changes) in [
        (
            &*text,
            &[
                ("Coin1", "position", "(310, 420)"),
                ("Coin1", "scale", "(2, 0.5)"),
                ("Player", "rotation_degrees", "30"),
                ("Moon", "z_index", "7"),
                ("Hud", "visible", "false"),
                ("Hud", "visible", "true"),
                ("Help", "position", "(5, 6)"),
            ][..],
        ),
        (
            menu,
            &[
                ("List", "position", "(70, 80)"),
                ("Play", "position", "(9, 9)"),
                ("Play", "visible", "false"),
                ("Play", "visible", "true"),
                ("On", "position", "(1, 1)"),
                ("Path", "rotation_degrees", "90"),
                ("Corner", "position", "(-40, -30)"),
            ],
        ),
    ] {
        let (mut d, mut stage) = show(text);
        for (node, field, value) in changes {
            set(&mut d, node, field, value);
            assert_eq!(
                stage.sync(d.scene(), &scenes()),
                Sync::Patch,
                "{node} {field}"
            );
            let (_, mut new) = show(&d.scene().print());
            assert_eq!(drawn(&mut stage), drawn(&mut new), "{node} {field} {value}");
        }
        // Undo takes the values out again.
        while d.undo() {}
        stage.sync(d.scene(), &scenes());
        let (_, mut new) = show(text);
        assert_eq!(drawn(&mut stage), drawn(&mut new));
    }
}

#[test]
fn what_a_change_takes() {
    let (mut d, mut stage) = show(
        r##"(name: "R", children: [
            (name: "A", type: "Circle2D", radius: 5),
            (name: "Coin", instance: "coin.ron"),
        ])"##,
    );
    let mut sync = |d: &Document| stage.sync(d.scene(), &scenes());
    assert_eq!(sync(&d), Sync::Same);
    set(&mut d, "A", "radius", "6");
    assert_eq!(sync(&d), Sync::Rebuild);
    d.undo();
    assert_eq!(sync(&d), Sync::Rebuild);
    set(&mut d, "A", "position", "(1, 2)");
    assert_eq!(sync(&d), Sync::Patch);
    d.undo();
    assert_eq!(sync(&d), Sync::Rebuild, "its default is not known");
    set(&mut d, "A", "normal_map", "\"no.png\"");
    assert_eq!(sync(&d), Sync::Fresh);
    let edit = Edit::Remove(vec![find(&d, "A")]);
    d.apply(edit, "Delete", None, 0.0).expect("works");
    assert_eq!(sync(&d), Sync::Fresh, "the normal map goes");
    let edit = Edit::Remove(vec![find(&d, "Coin")]);
    d.apply(edit, "Delete", None, 0.0).expect("works");
    assert_eq!(sync(&d), Sync::Rebuild);
    d.undo();
    assert_eq!(sync(&d), Sync::Rebuild);
    // Another folder, or a file that changed.
    assert_eq!(stage.sync(d.scene(), Path::new("/")), Sync::Fresh);
    assert_eq!(stage.sync(d.scene(), Path::new("/")), Sync::Same);
    stage.files_changed();
    assert_eq!(stage.sync(d.scene(), Path::new("/")), Sync::Fresh);
    // Now and then the tree is replaced: it keeps every texture.
    let mut fresh = 0;
    for i in 0..450 {
        let edit = set_text(&d, "Coin", i);
        d.apply(edit, "Set", None, 0.0).expect("works");
        fresh += u32::from(stage.sync(d.scene(), Path::new("/")) == Sync::Fresh);
    }
    assert_eq!(fresh, 2);
    assert_eq!(stage.tree().node_count(), 3);
}

fn set_text(d: &Document, node: &str, i: i32) -> Edit {
    let value = format!("{{\"i\": {i}}}");
    Edit::Set(vec![FieldChange::new(find(d, node), "meta", value)])
}

#[test]
fn picking_nodes() {
    let (d, mut stage) = show(
        r##"(name: "R", children: [
            (name: "Low", type: "ColorRect", size: (100, 100), color: "#ff0000"),
            (name: "High", type: "ColorRect", size: (100, 100), position: (50, 0), z_index: 2),
            (name: "Late", type: "ColorRect", size: (100, 100), position: (50, 50)),
            (name: "Hidden", type: "ColorRect", size: (1000, 1000), visible: false, children: [
                (name: "HiddenToo", type: "ColorRect", size: (1000, 1000)),
            ]),
            (name: "Turned", position: (400, 100), rotation_degrees: 45, scale: (2, 1), children: [
                (name: "Bar", type: "ColorRect", size: (100, 10)),
            ]),
            (name: "Round", type: "Circle2D", radius: 50, position: (600, 100)),
            (name: "Body", type: "StaticBody2D", shape: Rect(size: (80, 80)), position: (600, 100), children: [
                (name: "Lamp", type: "PointLight2D", radius: 500, position: (0, 200)),
            ]),
            (name: "Coin", instance: "coin.ron", position: (800, 100), scale: (3, 3)),
            (name: "Ray", type: "RayCast2D", position: (800, 300), target_position: (100, 0)),
            (name: "Star", type: "Polygon2D", points: [(0, 0), (100, 0), (0, 100)], position: (1000, 100)),
            (name: "Flat", type: "ColorRect", size: (100, 100), position: (1000, 400), scale: (0, 1)),
            (name: "Logic", type: "Node", children: [
                (name: "Far", type: "ColorRect", size: (20, 20), position: (0, 600)),
            ]),
            (name: "Hud", type: "CanvasLayer", children: [
                (name: "Panel", type: "ColorRect", size: (30, 30)),
            ]),
            (name: "Song", type: "AudioStreamPlayer"),
        ])"##,
    );
    let mut at = |x: f32, y: f32| {
        let found = stage.pick(vec2(x, y), 6.0);
        names(&d, &found).join(" ")
    };
    assert_eq!(at(10.0, 10.0), "Panel Low", "layers are above");
    assert_eq!(at(40.0, 60.0), "Low");
    assert_eq!(at(75.0, 75.0), "High Late Low", "then z, then the order");
    assert_eq!(at(75.0, 120.0), "Late");
    // Turned and scaled: the bar goes down to the right.
    assert_eq!(at(500.0, 205.0), "Bar");
    assert_eq!(at(540.0, 240.0), "Bar", "its scaled end");
    assert_eq!(at(500.0, 100.0), "");
    assert_eq!(at(400.0, 98.0), "Turned", "a marker where it has no size");
    // Exact outlines, and what is not drawn last.
    assert_eq!(at(600.0, 100.0), "Round Body");
    assert_eq!(at(638.0, 138.0), "Body", "outside the circle");
    assert_eq!(at(600.0, 304.0), "Lamp", "not by its light");
    assert_eq!(at(600.0, 220.0), "");
    assert_eq!(at(820.0, 100.0), "Coin", "one entry for all of an instance");
    assert_eq!(at(850.0, 304.0), "Ray", "near a thin line");
    assert_eq!(at(1020.0, 120.0), "Star");
    assert_eq!(at(1080.0, 180.0), "", "in its rectangle but not in it");
    assert_eq!(at(1003.0, 400.0), "Flat", "scaled to nothing");
    assert_eq!(at(10.0, 610.0), "Far", "below a plain Node");
}

#[test]
fn what_is_hardly_seen_can_be_found() {
    let (d, mut stage) = show(
        r##"(name: "R", children: [
            (name: "New", type: "Sprite2D", position: (100, 100)),
            (name: "Lost", type: "Sprite2D", texture: "nothere.png", position: (200, 100)),
            (name: "Pixel", type: "Sprite2D", position: (300, 100), scale: (100, 100)),
            (name: "Rule", type: "ColorRect", size: (200, 1), position: (400, 100)),
        ])"##,
    );
    for name in ["New", "Lost"] {
        assert!(stage.has_marker(find(&d, name)), "{name}");
        assert!(stage.outline(find(&d, name)).is_none(), "{name}");
    }
    // One that is large on the canvas has its size.
    assert!(!stage.has_marker(find(&d, "Pixel")));
    assert!(stage.outline(find(&d, "Pixel")).is_some());
    let mut at = |x: f32, y: f32| names(&d, &stage.pick(vec2(x, y), 6.0)).join(" ");
    assert_eq!(at(104.0, 103.0), "New");
    assert_eq!(at(196.0, 100.0), "Lost");
    assert_eq!(at(345.0, 100.0), "Pixel");
    assert_eq!(at(355.0, 100.0), "");
    assert_eq!(at(500.0, 104.0), "Rule");
    assert_eq!(at(500.0, 110.0), "");
}

#[test]
fn rectangles_and_places() {
    let (d, mut stage) = show(
        r##"(name: "R", position: (100, 0), children: [
            (name: "Box", type: "ColorRect", size: (10, 20), position: (10, 10), rotation_degrees: 90),
            (name: "Coin", instance: "coin.ron", position: (200, 100), children: [
                (name: "Mine", type: "ColorRect", size: (500, 500)),
            ]),
            (name: "Lamp", type: "PointLight2D", position: (300, 100)),
            (name: "List", type: "VBoxContainer", children: [
                (name: "Play", type: "Button", text: "Play", size: (100, 30)),
                (name: "Free", type: "Node2D"),
            ]),
            (name: "Path", type: "Path2D", curve: [(0, 0), (100, 0)], children: [
                (name: "On", type: "PathFollow2D"),
            ]),
            (name: "Corner", type: "Label", text: "x", anchor: (1, 1), position: (-20, -20)),
        ])"##,
    );
    let near = |a: Vec2, b: Vec2| assert!(a.distance(b) < 1e-3, "{a} is not {b}");
    let corners = stage.outline(find(&d, "Box")).expect("has a size");
    near(corners[0], vec2(110.0, 10.0));
    near(corners[2], vec2(90.0, 20.0));
    // The whole coin (its glow is the largest), but not what was added to it.
    let corners = stage.outline(find(&d, "Coin")).expect("has a size");
    near(corners[0], vec2(284.0, 84.0));
    near(corners[2], vec2(316.0, 116.0));
    assert!(stage.outline(find(&d, "Lamp")).is_none());
    assert!(stage.has_marker(find(&d, "Lamp")));
    assert!(!stage.has_marker(find(&d, "Coin")));

    let mut placed = |name: &str| stage.placed_by(find(&d, name));
    assert_eq!(placed("Play"), Some("VBoxContainer"));
    assert_eq!(placed("Free"), None);
    assert_eq!(placed("On"), Some("PathFollow2D"));
    assert_eq!(placed("Corner"), None, "anchored nodes can be moved");
    assert_eq!(placed("Box"), None);

    near(
        stage.parent_transform(find(&d, "Box")).translation,
        vec2(100.0, 0.0),
    );
    near(
        stage.transform(find(&d, "Coin")).translation,
        vec2(300.0, 100.0),
    );

    let mut within = |x: f32, y: f32, w: f32, h: f32| {
        let found = stage.pick_in(Rect2::new(vec2(x, y), vec2(w, h)));
        names(&d, &found).join(" ")
    };
    assert_eq!(within(80.0, 5.0, 40.0, 40.0), "Box");
    assert_eq!(within(280.0, 80.0, 200.0, 40.0), "Coin Lamp");

    // A drag that is given up.
    let id = stage.node(find(&d, "Box")).expect("alive");
    let node = stage.tree_mut().node_mut(id).expect("alive");
    node.transform.position = vec2(500.0, 500.0);
    stage.refresh();
    near(
        stage.transform(find(&d, "Box")).translation,
        vec2(600.0, 500.0),
    );
    stage.reset();
    near(
        stage.transform(find(&d, "Box")).translation,
        vec2(110.0, 10.0),
    );
}

#[test]
fn anchored_nodes_follow_the_games_window() {
    let (d, mut stage) = show("(name: \"A\", type: \"Label\", text: \"x\", anchor: (1, 1))");
    let place = |s: &Stage| s.transform(find(&d, "A")).translation;
    assert_eq!(place(&stage), WINDOW);
    stage.set_window(vec2(300.0, 200.0));
    assert_eq!(place(&stage), vec2(300.0, 200.0));
    drawn(&mut stage);
    assert_eq!(place(&stage), vec2(300.0, 200.0), "not that of the picture");
}

#[test]
fn every_type_is_shown() {
    for t in node_types() {
        let comma = if t.template.is_empty() { "" } else { ", " };
        let text = format!("(type: \"{}\"{comma}{})", t.name, t.template);
        let (d, mut stage) = show(&text);
        drawn(&mut stage);
        let uid = d.scene().root().uid();
        stage.outline(uid);
        stage.has_marker(uid);
        stage.pick(Vec2::ZERO, 5.0);
        assert_eq!(stage.error(), None, "{}", t.name);
        assert!(
            stage.problems().is_empty(),
            "{}: {:?}",
            t.name,
            stage.problems()
        );
    }
}

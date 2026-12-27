//! Scenes with 3D nodes, which the editor changes and saves without showing
//! them.

use std::path::{Path, PathBuf};

use rge::rge_core::{
    Property3DKind, ResourceKind3D, node_type_3d, node_types_3d, resource_types_3d,
};
use rge::{Mesh, PackedScene, SceneTree, Vec2};
use rge_editor::document::{Document, Edit, FieldChange};
use rge_editor::file::{from_text, open};
use rge_editor::stage::{Stage, Sync};
use rge_editor::text::{NodeUid, SceneText};
use rge_editor::view::{Moving, keep_place, outline};

fn scenes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../rge_core/tests/scenes")
}

fn mixed() -> Document {
    open(scenes().join("mixed_3d.ron")).expect("the shared scene")
}

fn find(d: &Document, name: &str) -> NodeUid {
    let found = d.scene().nodes().find(|n| n.desc().name == name);
    found.unwrap_or_else(|| panic!("no node {name}")).uid()
}

fn entry(d: &Document, name: &str, key: &str) -> Option<String> {
    let node = d.scene().node(find(d, name)).expect("exists");
    node.entry("properties", key).map(str::to_owned)
}

/// What the engine says about the scene. It must be able to load it.
fn check(d: &Document) {
    let text = d.scene().print();
    let scene = PackedScene::parse(&text, d.base_dir()).expect("it can be read");
    let built = scene.instantiate(&mut SceneTree::new());
    built.unwrap_or_else(|e| panic!("{e}: {text}"));
}

/// Applies an edit, then checks undo and redo: the same bytes.
#[track_caller]
fn apply(d: &mut Document, edit: Edit) -> Vec<String> {
    let before = d.scene().print();
    let notes = d.apply(edit, "Edit", None, 0.0).expect("a good edit");
    let after = d.scene().print();
    if after != before {
        assert!(d.undo());
        assert_eq!(d.scene().print(), before);
        assert!(d.redo());
        assert_eq!(d.scene().print(), after);
    }
    notes.into_iter().map(|n| n.text).collect()
}

fn change(node: NodeUid, field: &str, value: Option<&str>) -> Edit {
    Edit::Set(vec![FieldChange {
        node,
        field: field.to_owned(),
        value: value.map(str::to_owned),
    }])
}

#[track_caller]
fn set(d: &mut Document, name: &str, field: &str, value: &str) -> Vec<String> {
    let node = find(d, name);
    apply(d, change(node, field, Some(value)))
}

#[track_caller]
fn reset(d: &mut Document, name: &str, field: &str) {
    let node = find(d, name);
    apply(d, change(node, field, None));
}

fn refused(d: &mut Document, name: &str, field: &str, value: &str) -> String {
    let node = find(d, name);
    let before = d.scene().print();
    let error = d.apply(change(node, field, Some(value)), "Edit", None, 0.0);
    let error = error.expect_err(&format!("{field}: {value}"));
    assert_eq!(d.scene().print(), before);
    assert_eq!(error.field.as_deref(), Some(field));
    error.message
}

fn add(d: &mut Document, parent: &str, text: &str) {
    let edit = Edit::Add {
        parent: find(d, parent),
        index: 100,
        text: text.to_owned(),
    };
    apply(d, edit);
}

#[test]
fn a_scene_without_an_edit_keeps_its_bytes() {
    for file in ["mixed_3d.ron", "crate_3d.ron"] {
        let text = std::fs::read_to_string(scenes().join(file)).unwrap();
        let mut d = open(scenes().join(file)).expect("a scene");
        assert_eq!(d.scene().print(), text);
        assert!(!d.is_modified());
        check(&d);
        // Without its version, too. The first edit adds that.
        let old = text.replace("format: 2,", "").replace("\r\n", "\n");
        d = from_text(&old).expect("a scene");
        assert_eq!(d.scene().print(), old);
        assert_eq!(d.scene().root().desc().format, None);
    }
}

#[test]
fn every_property_can_be_set_and_taken_away() {
    for t in node_types_3d() {
        let text = format!(
            "(name: \"A\", children: [(name: \"N\", type: \"{}\")])",
            t.name
        );
        for p in t.properties.iter().filter(|p| p.in_files) {
            let mut d = from_text(&text).expect("a scene");
            let value = match p.kind {
                Property3DKind::Bool => "true",
                Property3DKind::Float { max, .. } => {
                    if max < 7.5 {
                        "0.75"
                    } else {
                        "7.5"
                    }
                }
                Property3DKind::Int { .. } => "5",
                Property3DKind::Vec3 { .. } => "(1, -2.5, 3)",
                Property3DKind::Quat => "(0, 0.6, 0, 0.8)",
                Property3DKind::Enum(names) => &format!("\"{}\"", names[1]),
                Property3DKind::Color => "(0.45, 0.1, 0.9)",
                Property3DKind::Resource(ResourceKind3D::Mesh) => {
                    "{\"type\": \"SphereMesh\", \"radius\": 2}"
                }
                Property3DKind::Resource(ResourceKind3D::Material) => {
                    "{\"type\": \"StandardMaterial3D\", \"uv1_scale\": (2, 1, 1)}"
                }
                other => panic!("{other:?} is not tested"),
            };
            let format = t.since.max(p.since);
            let field = format!("properties/{}", p.name);
            assert_eq!(set(&mut d, "N", &field, value), [""; 0]);
            let expected = format!(
                "(format: {format}, name: \"A\", children: [(name: \"N\", type: \"{}\", \
                 properties: {{\"{}\": {value}}})])",
                t.name, p.name
            );
            assert_eq!(d.scene().print(), expected);
            check(&d);
            // Both ends of a range can be typed, and nothing beyond.
            if let Property3DKind::Float { min, max, .. } = p.kind {
                for (value, expected) in
                    [(min, min), (max, max), (min - 1.0, min), (max * 2.0, max)]
                {
                    set(&mut d, "N", &field, &value.to_string());
                    let got = entry(&d, "N", p.name).expect("it was set");
                    assert_eq!(got.parse(), Ok(expected), "{}: {value}", p.name);
                }
            }
            // The field goes with its last entry.
            reset(&mut d, "N", &field);
            let expected = format!("(format: {format}, {}", &text[1..]);
            assert_eq!(d.scene().print(), expected);
        }
    }
}

#[test]
fn comments_and_other_entries_stay() {
    let text = "(
    name: \"A\",
    type: \"Camera3D\", // an eye
    properties: { // all of it
        \"fov\": 60, // wide
        /* where */ \"position\": (1, // left
            2, 3),
        // The last one.
        \"near\": 0.1
    },
)
";
    let mut d = from_text(text).expect("a scene");
    let with_format = text.replace("(\n    name", "(\n    format: 2,\n    name");
    set(&mut d, "A", "properties/fov", "70");
    let expected = with_format.replace("60", "70");
    assert_eq!(d.scene().print(), expected);
    set(&mut d, "A", "properties/far", "100");
    let expected = expected.replace("0.1\n", "0.1,\n        \"far\": 100\n");
    assert_eq!(d.scene().print(), expected);
    // A comment in a value that is replaced is not lost.
    set(&mut d, "A", "properties/position", "(4, 5, 6)");
    for comment in [
        "// left",
        "/* where */",
        "// wide",
        "// all of it",
        "// The last one.",
    ] {
        assert_eq!(d.scene().print().matches(comment).count(), 1, "{comment}");
    }
    check(&d);
    for name in ["position", "far", "near", "fov"] {
        reset(&mut d, "A", &format!("properties/{name}"));
        let printed = d.scene().print();
        assert!(!printed.contains(&format!("\"{name}\"")), "{printed}");
        for comment in [
            "// left",
            "/* where */",
            "// wide",
            "// all of it",
            "// The last one.",
        ] {
            assert_eq!(
                printed.matches(comment).count(),
                1,
                "{comment} in {printed}"
            );
        }
        check(&d);
    }
    assert!(!d.scene().print().contains("properties"));

    // On one line, with a key twice, of which the last one counts.
    let text = "(type: \"Camera3D\", properties: {\"fov\": 1, \"far\": 2, \"fov\": 3, })";
    let mut d = from_text(text).expect("a scene");
    let root = d.scene().root().uid();
    apply(&mut d, change(root, "properties/fov", Some("4")));
    let expected = "properties: {\"fov\": 1, \"far\": 2, \"fov\": 4, }";
    assert!(d.scene().print().contains(expected));
    apply(&mut d, change(root, "properties/fov", None));
    let printed = d.scene().print();
    assert!(printed.contains("properties: {\"far\": 2, }"), "{printed}");
}

/// Each comment is there once, and what follows it is not a part of it.
#[test]
fn comments_on_the_line_of_a_bracket() {
    let count = |d: &Document, comment: &str| d.scene().print().matches(comment).count();
    let text = "(name: \"N\", type: \"Node3D\",
    properties: {\"position\": (1, 2, 3), // here
        \"rotation_degrees\": (1, 2, 3), \"scale\": (2, // big
            2, 2)},
    // Last.
    visible: false, // seen
    z_index: 3 // high
    )";
    for reset_it in [true, false] {
        let mut d = from_text(text).expect("a scene");
        if reset_it {
            reset(&mut d, "N", "properties/position");
        } else {
            set(&mut d, "N", "properties/quaternion", "(0, 0, 0, 1)");
        }
        assert_eq!(count(&d, "here"), 1, "{}", d.scene().print());
        check(&d);
        reset(&mut d, "N", "properties/scale");
        assert_eq!(count(&d, "big"), 1, "{}", d.scene().print());
        check(&d);
        for field in ["visible", "z_index"] {
            reset(&mut d, "N", field);
        }
        for comment in ["here", "big", "Last.", "seen", "high"] {
            assert_eq!(count(&d, comment), 1, "{comment}: {}", d.scene().print());
        }
        check(&d);
    }
    // A field that is no map: the same.
    let text = "(name: \"N\", // name
    position: (1, // left
        2))";
    let mut d = from_text(text).expect("a scene");
    reset(&mut d, "N", "position");
    assert_eq!(count(&d, "// left"), 1, "{}", d.scene().print());
    check(&d);
}

#[test]
fn a_node_is_turned_in_one_way() {
    let mut d = mixed();
    set(&mut d, "Player", "properties/quaternion", "(0, 0, 0, 1)");
    assert_eq!(entry(&d, "Player", "rotation_degrees"), None);
    check(&d);
    set(&mut d, "Map", "properties/rotation_degrees", "(-90, 0, 0)");
    assert_eq!(entry(&d, "Map", "quaternion"), None);
    check(&d);
}

#[test]
fn what_the_engine_would_refuse_is_refused() {
    let mut d = mixed();
    for (name, field, value, says) in [
        ("Player", "properties/position", "(1, 2)", "three numbers"),
        ("Player", "properties/position", "(1, 2, 1e99)", "1e99"),
        (
            "Player",
            "properties/position",
            "(1, 2, 3) 4",
            "more than one",
        ),
        ("Player", "properties/quaternion", "(1, 2, 3)", "quaternion"),
        ("Player", "properties/fov", "3", "Node3D"),
        ("Player", "properties/rotation", "(1, 2, 3)", "Node3D"),
        ("Eyes", "properties/fov", "\"wide\"", "number"),
        ("Eyes", "properties/fov", "(5)", "number"),
        ("Eyes", "properties/current", "1", "true or false"),
        ("Eyes", "properties/projection", "\"flat\"", "orthogonal"),
        ("Player", "position", "(1, 2)", "Node3D"),
        ("Eyes", "anchor", "(1, 1)", "Camera3D"),
        ("Crate", "position", "(1, 2)", "Node3D"),
        ("Crate", "rotation_degrees", "5", "Node3D"),
        ("Crate", "scale", "(1, 2)", "Node3D"),
        ("Crate", "anchor", "(1, 2)", "Node3D"),
        ("Crate", "properties/fov", "5", "Node3D"),
        ("Bar", "properties/position", "(1, 2, 3)", "ColorRect"),
        ("Player", "properties", "{}", "this way"),
        ("World", "position", "(1, 2)", "is for 2D nodes"),
        ("World", "format", "3", "this way"),
    ] {
        let message = refused(&mut d, name, field, value);
        assert!(message.contains(says), "{field}: {message}");
    }
    // Out of range is another number.
    let notes = set(&mut d, "Eyes", "properties/fov", "500");
    assert_eq!(notes, ["fov: 500 is out of range, 179 is used"]);
    assert_eq!(entry(&d, "Eyes", "fov").as_deref(), Some("179"));

    // The same for nodes that come from the clipboard.
    for text in [
        "(type: \"Node3D\", position: (1, 2))",
        "(type: \"Node2D\", properties: {\"position\": (1, 2, 3)})",
        "(type: \"Node3D\", children: [(type: \"Node3D\", properties: {\"fov\": 3})])",
        "(type: \"Node3D\", properties: {\"quaternion\": (0, 0, 0, 1), \
         \"rotation_degrees\": (1, 2, 3)})",
        "(instance: \"crate_3d.ron\", position: (1, 2))",
        "(instance: \"crate_3d.ron\", properties: {\"fov\": 3})",
        "(instance: \"crate_3d.ron\", properties: {\"position\": 3})",
        "(instance: \"gone.ron\", properties: {\"quaternion\": (0, 0, 0, 1), \
         \"rotation_degrees\": (1, 2, 3)})",
    ] {
        let edit = Edit::Add {
            parent: find(&d, "World"),
            index: 0,
            text: text.to_owned(),
        };
        assert!(d.apply(edit, "Paste", None, 0.0).is_err(), "{text}");
    }
}

/// A node does not become one that cannot have what it has.
#[test]
fn another_type_or_instance_must_fit() {
    let mut d = mixed();
    for (name, field, value, says) in [
        ("Eyes", "type", "\"Node2D\"", "is for 3D nodes"),
        ("Bar", "type", "\"Node3D\"", "is for 2D nodes"),
    ] {
        let edit = change(find(&d, name), field, Some(value));
        let before = d.scene().print();
        let error = d.apply(edit, "Edit", None, 0.0).expect_err(name);
        assert!(error.message.contains(says), "{error}");
        assert_eq!(d.scene().print(), before);
    }
    set(&mut d, "Eyes", "properties/fov", "50");
    let to_node = change(find(&d, "Eyes"), "type", Some("\"Node3D\""));
    let error = d.apply(to_node.clone(), "Edit", None, 0.0);
    let error = error.expect_err("a camera has more");
    assert!(
        error.message.contains("a Node3D does not have it"),
        "{error}"
    );
    // Without them it does, also in one step.
    for field in ["fov", "near", "far", "current"] {
        reset(&mut d, "Eyes", &format!("properties/{field}"));
    }
    apply(&mut d, to_node);
    check(&d);

    let text = "(name: \"A\", children: [(name: \"B\", instance: \"gone.ron\", scale: (2, 2))])";
    let crate_file = scenes().join("crate_3d.ron");
    let crate_file = format!("{:?}", crate_file.to_string_lossy());
    let mut d = from_text(text).unwrap();
    let to_crate = change(find(&d, "B"), "instance", Some(&crate_file));
    assert!(d.apply(to_crate.clone(), "Edit", None, 0.0).is_err());
    // A mistake that the file had before is no reason to refuse others.
    let mut d =
        from_text("(name: \"A\", children: [(name: \"B\", type: \"Node3D\", position: (2, 2))])")
            .unwrap();
    set(&mut d, "B", "type", "\"Camera3D\"");
}

/// Its place is one in 2D, or nobody knows, and then the editor says so.
#[test]
fn a_moved_instance_without_its_file() {
    let text = "(name: \"A\", children: [
        (name: \"To\", position: (10, 0)),
        (name: \"Flat\", instance: \"gone.ron\", scale: (2, 2)),
        (name: \"Odd\", instance: \"gone.ron\"),
    ])";
    let d = from_text(text).unwrap();
    let mut stage = Stage::new(Vec2::new(1280.0, 720.0));
    stage.sync(d.scene(), d.base_dir());
    let to = find(&d, "To");
    let (changes, note) = keep_place(&d, &mut stage, &[find(&d, "Flat")], to);
    assert_eq!(note, None);
    let expected = FieldChange::new(find(&d, "Flat"), "position", "(-10, 0)");
    assert_eq!(changes, [expected]);
    let (changes, note) = keep_place(&d, &mut stage, &[find(&d, "Odd")], to);
    assert_eq!(changes, []);
    let expected = "Odd keeps its numbers: its scene cannot be read";
    assert_eq!(note.as_deref(), Some(expected));
}

/// An instance is what the root of its scene is.
#[test]
fn an_instance_with_a_3d_root() {
    let mut d = mixed();
    set(&mut d, "Crate", "properties/position", "(1, 2, 3)");
    set(&mut d, "Crate", "properties/scale", "(2, 2, 2)");
    set(&mut d, "Crate", "visible", "false");
    check(&d);
    reset(&mut d, "Crate", "properties/position");
    reset(&mut d, "Crate", "properties/scale");
    let node = d.scene().node(find(&d, "Crate")).expect("exists");
    assert_eq!(node.field("properties"), None);

    // A file that nobody can read takes both, and loses nothing.
    let mut d = from_text("(name: \"A\", instance: \"gone.ron\", position: (1, 2))").unwrap();
    set(&mut d, "A", "position", "(3, 4)");
    set(&mut d, "A", "properties/position", "(1, 2, 3)");
}

#[test]
fn scenes_get_the_version_with_the_node() {
    let old = "// Old.\n(\n    name: \"A\",\n    children: [\n        (name: \"B\"),\n    ],\n)\n";
    let versioned = |d: &Document| {
        d.scene()
            .print()
            .starts_with("// Old.\n(\n    format: 2,\n")
    };
    let node = "(name: \"N\", type: \"Node3D\", properties: {\"position\": (1, 2, 3)})";

    let mut d = from_text(old).unwrap();
    add(&mut d, "B", "(name: \"C\")");
    assert!(!d.scene().print().contains("format"));
    // `apply` checks that one undo takes the node and the version away.
    add(&mut d, "B", node);
    assert!(versioned(&d), "{}", d.scene().print());
    check(&d);

    // Several at once, deep inside, and with another version of their own.
    let mut d = from_text(old).unwrap();
    add(
        &mut d,
        "A",
        &format!("[(name: \"X\", children: [{node}]), (name: \"Y\")]"),
    );
    assert!(versioned(&d));
    let mut d = from_text(old).unwrap();
    add(&mut d, "A", &node.replace("(name", "(format: 3, name"));
    assert!(versioned(&d));
    check(&d);

    // A scene that has them without a version gets it with any edit.
    let text = old.replace("(name: \"B\")", node);
    let mut d = from_text(&text).unwrap();
    let edit = Edit::Move {
        nodes: vec![find(&d, "N")],
        parent: find(&d, "A"),
        index: 0,
        changes: Vec::new(),
    };
    apply(&mut d, edit);
    assert_eq!(d.scene().print(), text, "nothing moved");
    add(&mut d, "A", "(name: \"Z\")");
    let edit = Edit::Move {
        nodes: vec![find(&d, "N")],
        parent: find(&d, "Z"),
        index: 0,
        changes: Vec::new(),
    };
    apply(&mut d, edit);
    assert!(versioned(&d));

    // One that is higher stays, and so does it without 3D nodes.
    let mut d = from_text("(format: 2, name: \"A\", type: \"Node3D\")").unwrap();
    add(&mut d, "A", "(name: \"B\")");
    assert!(d.scene().print().starts_with("(format: 2, name"));

    let d = Document::new("Node3D");
    assert_eq!(d.scene().root().desc().format, Some(2));
    assert!(!d.is_modified());
    assert_eq!(Document::new("Node2D").scene().root().desc().format, None);
}

#[test]
fn versions_of_files() {
    // Below the root it means nothing, however high it is.
    let text =
        "(name: \"A\", children: [(format: 3, name: \"B\"), (name: \"C\", format: Some(4))])";
    let mut d = from_text(text).expect("opens");
    assert_eq!(d.scene().print(), text);
    set(&mut d, "B", "visible", "false");
    let scene = SceneText::parse("(name: \"A\", format: 9)").expect("a node alone");
    assert_eq!(scene.root().desc().format, Some(9));

    for text in [
        "(format: 9, name: \"A\")",
        "(format: 9, name: \"A\", gravity: 1)",
    ] {
        let error = from_text(text).err().expect("it is newer");
        let says = "this scene has format 9; this version of RGE reads up to 8";
        assert!(error.contains(says), "{error}");
    }
}

#[test]
fn shadow_properties_raise_format_to_5() {
    let mut d =
        from_text("(format: 3, name: \"A\", type: \"DirectionalLight3D\")").expect("a scene");
    set(&mut d, "A", "properties/light_specular", "0.5");
    assert_eq!(d.scene().root().desc().format, Some(4));
    set(&mut d, "A", "properties/shadow_enabled", "true");
    assert_eq!(d.scene().root().desc().format, Some(5));
    set(
        &mut d,
        "A",
        "properties/directional_shadow_mode",
        "\"parallel_2_splits\"",
    );
    assert_eq!(d.scene().root().desc().format, Some(5));
    check(&d);

    let mut d = from_text("(format: 3, name: \"M\", type: \"MeshInstance3D\")").expect("a scene");
    set(&mut d, "M", "properties/cast_shadow", "\"double_sided\"");
    assert_eq!(d.scene().root().desc().format, Some(5));
    check(&d);

    let mut d = from_text("(format: 4, name: \"O\", type: \"OmniLight3D\")").expect("a scene");
    set(&mut d, "O", "properties/omni_range", "10");
    assert_eq!(d.scene().root().desc().format, Some(4));
    set(&mut d, "O", "properties/shadow_opacity", "0.5");
    assert_eq!(d.scene().root().desc().format, Some(5));
    check(&d);
}

#[test]
fn normal_map_properties_raise_format_to_6_and_keep_materials_apart() {
    // Shared resource: old fields stay at format 3/4, normal map raises to 6,
    // and undo/redo restores the format.
    let mut d = from_text(SHARED).expect("a scene");
    let root = d.scene().root().uid();
    apply(
        &mut d,
        change(root, "resources/wood/albedo_color", Some("\"#112233\"")),
    );
    assert_eq!(d.scene().root().desc().format, Some(3));
    apply(
        &mut d,
        change(root, "resources/wood/normal_enabled", Some("true")),
    );
    assert_eq!(d.scene().root().desc().format, Some(6));
    assert!(d.undo());
    assert_eq!(d.scene().root().desc().format, Some(3));
    assert!(d.redo());
    assert_eq!(d.scene().root().desc().format, Some(6));
    apply(
        &mut d,
        change(root, "resources/wood/normal_scale", Some("-2.5")),
    );
    assert_eq!(d.scene().root().desc().format, Some(6));
    // Out-of-range normal_scale clamps to [-16, 16].
    let notes = apply(
        &mut d,
        change(root, "resources/wood/normal_scale", Some("-20")),
    );
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(d.scene().print().contains("\"normal_scale\": -16"));
    let notes = apply(
        &mut d,
        change(root, "resources/wood/normal_scale", Some("25")),
    );
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(d.scene().print().contains("\"normal_scale\": 16"));
    check(&d);

    // Inline material inside a mesh raises format to 6 too.
    let mut d = from_text(SHARED).expect("a scene");
    set(&mut d, "C", "properties/mesh/material/normal_scale", "-1.5");
    assert_eq!(d.scene().root().desc().format, Some(6));
    check(&d);

    // A material differing only in normal_enabled/normal_scale is not merged
    // with an existing shared resource on paste.
    let mut from = from_text(SHARED).expect("a scene");
    let from_root = from.scene().root().uid();
    apply(
        &mut from,
        change(from_root, "resources/wood/normal_enabled", Some("true")),
    );
    let mut into = from_text(SHARED).expect("a scene");
    let notes = paste(&from, "A", &mut into);
    assert!(
        notes
            .iter()
            .any(|n| n.contains("\"#wood\" is another one here: it is called \"#wood2\"")),
        "{notes:?}"
    );
    assert_eq!(into.scene().root().desc().format, Some(6));
}

#[test]
fn lamps_and_shiny_materials_raise_format_to_4() {
    let mut d = from_text(SHARED).expect("a scene");
    // Editing an old material property keeps format 3.
    let root = d.scene().root().uid();
    apply(
        &mut d,
        change(root, "resources/wood/albedo_color", Some("\"#112233\"")),
    );
    assert_eq!(d.scene().root().desc().format, Some(3));
    // Editing a new material property raises format to 4.
    apply(&mut d, change(root, "resources/wood/metallic", Some("0.8")));
    assert_eq!(d.scene().root().desc().format, Some(4));
    check(&d);

    // Inline material property raises format to 4 too.
    let mut d = from_text(SHARED).expect("a scene");
    set(&mut d, "C", "properties/mesh/material/roughness", "0.2");
    assert_eq!(d.scene().root().desc().format, Some(4));
    check(&d);

    // Adding a lamp raises format to 4; setting light_specular on a sun does too.
    for kind in ["OmniLight3D", "SpotLight3D"] {
        let mut d = from_text(SHARED).expect("a scene");
        add(
            &mut d,
            "Room",
            &format!("(name: \"Lamp\", type: \"{kind}\")"),
        );
        assert_eq!(d.scene().root().desc().format, Some(4));
        check(&d);
    }
    let mut d =
        from_text("(format: 3, name: \"A\", type: \"DirectionalLight3D\")").expect("a scene");
    set(&mut d, "A", "properties/light_energy", "2");
    assert_eq!(d.scene().root().desc().format, Some(3));
    set(&mut d, "A", "properties/light_specular", "0.5");
    assert_eq!(d.scene().root().desc().format, Some(4));
    check(&d);
}

#[test]
fn the_stage_shows_what_is_2d() {
    let mut d = mixed();
    let mut stage = Stage::new(Vec2::new(1280.0, 720.0));
    stage.sync(d.scene(), d.base_dir());
    assert_eq!(stage.problems(), []);
    for name in ["World", "Eyes", "Map", "Crate", "Marker"] {
        let uid = find(&d, name);
        assert!(!stage.has_marker(uid), "{name}");
        assert!(outline(&mut stage, uid).is_none(), "{name}");
        d.select([uid]);
        let error = Moving::new(&d, &mut stage).err().expect(name);
        assert!(error.contains("numbers"), "{error}");
    }
    assert_eq!(stage.pick(Vec2::ZERO, 8.0), []);
    let bar = find(&d, "Bar");
    assert_eq!(stage.pick(Vec2::new(30.0, 35.0), 1.0), [bar]);
    d.select([bar]);
    assert!(Moving::new(&d, &mut stage).is_ok());

    // Its numbers mean another place below another parent.
    let (map, player) = (find(&d, "Map"), find(&d, "Player"));
    let (changes, note) = keep_place(&d, &mut stage, &[find(&d, "Crate")], player);
    assert!(changes.is_empty());
    assert_eq!(
        note.as_deref(),
        Some("Crate keeps its numbers: it is in 3D")
    );
    let (changes, note) = keep_place(&d, &mut stage, &[bar], map);
    assert!(changes.is_empty() && note.is_none(), "{note:?}");

    // Every change is seen, and an old scene that is wrong says so.
    set(&mut d, "Eyes", "properties/fov", "50");
    assert_eq!(stage.sync(d.scene(), d.base_dir()), Sync::Rebuild);
    set(&mut d, "Eyes", "visible", "false");
    assert_eq!(stage.sync(d.scene(), d.base_dir()), Sync::Patch);
    let mut wrong = d.scene().clone();
    let crate_ = find(&d, "Crate");
    wrong.set_field(crate_, "position", Some("(1, 2)")).unwrap();
    assert_eq!(stage.sync(&wrong, d.base_dir()), Sync::Rebuild);
    assert_eq!(stage.problems().len(), 1);
    wrong.set_field(crate_, "position", Some("(3, 4)")).unwrap();
    assert_eq!(stage.sync(&wrong, d.base_dir()), Sync::Rebuild);
}

/// Every type can be added as the editor does it.
#[test]
fn all_types_are_there() {
    for t in node_types_3d() {
        let mut d = Document::new("Node2D");
        add(&mut d, "Scene", &format!("(type: \"{}\")", t.name));
        check(&d);
        assert!(node_type_3d(t.name).is_some());
    }
}

const SHARED: &str = r##"(
    format: 3,
    name: "Room",
    type: "Node3D",
    resources: {
        // Oak.
        "wood": {"type": "StandardMaterial3D", "albedo_color": "#aa7744"}, // brown
        "crate": {
            "type": "BoxMesh",
            "size": (1, 2, 1), // high
            "material": "#wood",
        },
    },
    children: [
        (name: "A", type: "MeshInstance3D", properties: {"mesh": "#crate"}),
        (name: "B", type: "MeshInstance3D", properties: {"mesh": "#crate"}),
        (name: "C", type: "MeshInstance3D", properties: {
            // A ball
            "mesh": {
                "type": "SphereMesh", // round
                "material": {"type": "StandardMaterial3D" /* plain */, "albedo_color": "#ffffff"},
            }, // end
        }),
    ],
)
"##;

/// Every number at both ends of its range and beyond, every name.
#[test]
fn every_property_of_a_resource_can_be_set() {
    let start = "(name: \"A\", children: [(name: \"N\", type: \"MeshInstance3D\")])";
    for t in resource_types_3d() {
        let field = match t.of {
            ResourceKind3D::Mesh => "properties/mesh",
            _ => "properties/material_override",
        };
        let mut d = from_text(start).expect("a scene");
        let first = format!("{{\"type\": \"{}\"}}", t.name);
        assert_eq!(set(&mut d, "N", field, &first), [""; 0]);
        check(&d);
        for p in t.properties {
            let (good, beyond): (Vec<String>, Vec<String>) = match p.kind {
                Property3DKind::Bool => (vec!["true".into(), "false".into()], vec![]),
                Property3DKind::Float { min, max, .. } => {
                    let ends = [min.max(-1e30), max.min(1e30)];
                    let beyond = [min, max].into_iter().filter(|v| v.is_finite());
                    let beyond = beyond.map(|v| if v == min { v - 1.0 } else { v * 2.0 });
                    (
                        ends.map(|v| format!("{v:?}")).to_vec(),
                        beyond.map(|v| format!("{v:?}")).collect(),
                    )
                }
                Property3DKind::Int { min, max } => (
                    vec![min.to_string(), max.to_string()],
                    vec![(min - 1).to_string(), (max + 1).to_string()],
                ),
                Property3DKind::Vec2 { .. } => (vec!["(1, 2.5)".into()], vec![]),
                Property3DKind::Vec3 { .. } => (vec!["(1, 2.5, 3)".into()], vec![]),
                Property3DKind::Color => {
                    (vec!["\"#336699\"".into(), "(0.1, 1, 0.3)".into()], vec![])
                }
                Property3DKind::Enum(names) => {
                    (names.iter().map(|n| format!("\"{n}\"")).collect(), vec![])
                }
                Property3DKind::Resource(ResourceKind3D::Material) => {
                    (vec!["{\"type\": \"StandardMaterial3D\"}".into()], vec![])
                }
                // The file need not be there to be named, but to be loaded.
                Property3DKind::Texture => continue,
                other => panic!("{other:?} is not tested"),
            };
            let inner = format!("{field}/{}", p.name);
            for value in good {
                assert_eq!(set(&mut d, "N", &inner, &value), [""; 0], "{inner}");
                assert!(
                    d.scene()
                        .print()
                        .contains(&format!("\"{}\": {value}", p.name))
                );
                // Few enough points to build them.
                if p.name != "radial_segments" && !p.name.contains("subdivide") {
                    check(&d);
                }
            }
            for value in beyond {
                let notes = set(&mut d, "N", &inner, &value);
                assert_eq!(notes.len(), 1, "{inner}: {value}");
                assert!(notes[0].contains("out of range"), "{notes:?}");
                // The same as a part of the whole.
                let whole = format!("{{\"type\": \"{}\", \"{}\": {value}}}", t.name, p.name);
                let after = entry(&d, "N", field.strip_prefix("properties/").unwrap());
                let notes = set(&mut d, "N", field, &whole);
                assert!(notes[0].contains("the nearest one"), "{notes:?}");
                assert_eq!(entry(&d, "N", &field[11..]), after, "{inner}");
            }
            reset(&mut d, "N", &inner);
            assert_eq!(entry(&d, "N", &field[11..]), Some(first.clone()));
        }
    }
}

#[test]
fn shared_ones_are_changed_in_the_root() {
    let mut d = from_text(SHARED).expect("a scene");
    let root = d.scene().root().uid();
    apply(
        &mut d,
        change(root, "resources/crate/size", Some("(3, 3, 3)")),
    );
    let expected = SHARED.replace("(1, 2, 1)", "(3, 3, 3)");
    assert_eq!(d.scene().print(), expected);
    apply(
        &mut d,
        change(root, "resources/wood/albedo_color", Some("\"#000000\"")),
    );
    let expected = expected.replace("#aa7744", "#000000");
    assert_eq!(d.scene().print(), expected);
    let texts = "resources/wood/uv1_scale";
    apply(&mut d, change(root, texts, Some("(2, 2, 2)")));
    let with_scale = expected.replace("\"#000000\"}", "\"#000000\", \"uv1_scale\": (2, 2, 2)}");
    assert_eq!(d.scene().print(), with_scale);
    apply(&mut d, change(root, texts, None));
    assert_eq!(d.scene().print(), expected);
    // Inside of others.
    set(
        &mut d,
        "C",
        "properties/mesh/material/albedo_color",
        "\"#123456\"",
    );
    let expected = expected.replace("#ffffff", "#123456");
    assert_eq!(d.scene().print(), expected);
    set(&mut d, "C", "properties/mesh/radius", "2");
    reset(&mut d, "C", "properties/mesh/material/albedo_color");
    reset(&mut d, "C", "properties/mesh/material");
    let printed = d.scene().print();
    for comment in [
        "// Oak.",
        "// brown",
        "// high",
        "// A ball",
        "// round",
        "/* plain */",
        "// end",
    ] {
        assert_eq!(
            printed.matches(comment).count(),
            1,
            "{comment} in {printed}"
        );
    }
    check(&d);

    // A used one that goes is told, and the engine says it too.
    let resources = "{\"crate\": {\"type\": \"BoxMesh\"}}";
    let notes = apply(&mut d, change(root, "resources", Some(resources)));
    assert_eq!(notes, [""; 0]);
    let notes = apply(&mut d, change(root, "resources", None));
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].contains("no \"crate\""), "{notes:?}");
}

#[test]
fn wrong_resources_are_refused() {
    let mut d = from_text(SHARED).expect("a scene");
    for (name, field, value, says) in [
        ("A", "properties/mesh", "\"#wood\"", "is no mesh"),
        (
            "A",
            "properties/material_override",
            "\"#crate\"",
            "is no material",
        ),
        ("A", "properties/mesh", "\"#gone\"", "there is no \"gone\""),
        ("A", "properties/mesh", "\"crate\"", "#"),
        (
            "A",
            "properties/mesh",
            "{\"type\": \"StandardMaterial3D\"}",
            "one of",
        ),
        (
            "A",
            "properties/mesh",
            "{\"type\": \"TorusMesh\"}",
            "one of",
        ),
        ("A", "properties/mesh", "{\"size\": (1, 1, 1)}", "type"),
        (
            "A",
            "properties/mesh",
            "{\"type\": \"BoxMesh\", \"radius\": 1}",
            "radius",
        ),
        (
            "A",
            "properties/mesh",
            "{\"type\": \"BoxMesh\", \"size\": (1, 1)}",
            "size",
        ),
        (
            "A",
            "properties/mesh",
            "{\"type\": \"BoxMesh\", \"material\": \"#gone\"}",
            "gone",
        ),
        (
            "A",
            "properties/mesh/size",
            "(1, 1, 1)",
            "changed in the \"resources\"",
        ),
        (
            "A",
            "properties/material_override/albedo_color",
            "\"#ffffff\"",
            "there is no",
        ),
        (
            "C",
            "properties/mesh/size",
            "(1, 1, 1)",
            "SphereMesh does not have it",
        ),
        ("C", "properties/mesh/radius", "\"big\"", "number"),
        (
            "C",
            "properties/mesh/material/albedo_color",
            "\"blue\"",
            "color",
        ),
        ("C", "properties/mesh/material", "\"#gone\"", "gone"),
        ("C", "properties/position/x", "1", "no position"),
        ("C", "resources", "{}", "root"),
        ("C", "resources/wood/albedo_color", "\"#ffffff\"", "root"),
        ("Room", "resources/gone/size", "(1, 1, 1)", "no gone"),
        (
            "Room",
            "resources/crate/radius",
            "1",
            "BoxMesh does not have it",
        ),
        (
            "Room",
            "resources/a#b",
            "{\"type\": \"BoxMesh\"}",
            "cannot be a name",
        ),
        (
            "Room",
            "resources",
            "{\"a/b\": {\"type\": \"BoxMesh\"}}",
            "cannot be a name",
        ),
        (
            "Room",
            "resources",
            "{\"a\": {\"type\": \"BoxMesh\", \"material\": \"#b\"}}",
            "\"b\"",
        ),
        // Was a material, and is a mesh with this very change.
        (
            "Room",
            "resources/wood",
            "{\"type\": \"SphereMesh\", \"material\": \"#wood\"}",
            "is no material",
        ),
        (
            "Room",
            "resources",
            "{\"a\": {\"type\": \"BoxMesh\", \"material\": \"#a\"}}",
            "is no material",
        ),
        ("Room", "resources", "{\"a\": 5}", "a"),
        ("Room", "resources", "5", ""),
    ] {
        let message = refused(&mut d, name, field, value);
        assert!(message.contains(says), "{field} {value}: {message}");
    }
    // Nor added with nodes.
    for text in [
        "(type: \"MeshInstance3D\", properties: {\"mesh\": \"#gone\"})",
        "(type: \"MeshInstance3D\", properties: {\"mesh\": \"#wood\"})",
        "(type: \"Node3D\", children: [(type: \"MeshInstance3D\", properties: \
         {\"mesh\": {\"type\": \"BoxMesh\", \"material\": \"#gone\"}})])",
    ] {
        let edit = Edit::Add {
            parent: find(&d, "Room"),
            index: 0,
            text: text.to_owned(),
        };
        assert!(d.apply(edit, "Paste", None, 0.0).is_err(), "{text}");
    }
    assert_eq!(d.scene().print(), SHARED);
}

/// Written by hand: the scene opens, and says what is wrong.
#[test]
fn meshes_that_name_each_other_can_be_opened() {
    let text = r##"(format: 3, name: "Room", type: "Node3D", resources: {
        "a": {"type": "BoxMesh", "material": "#b"},
        "b": {"type": "SphereMesh", "material": "#a"},
        "c": {"type": "BoxMesh", "material": "#c"},
    }, children: [
        (name: "A", type: "MeshInstance3D", properties: {"mesh": "#a"}),
        (name: "B", type: "MeshInstance3D", properties: {"mesh": "#c"}),
    ])"##;
    let d = from_text(text).expect("a scene");
    let mut stage = Stage::new(Vec2::new(1280.0, 720.0));
    stage.sync(d.scene(), d.base_dir());
    let nodes = ["A", "B"].map(|name| find(&d, name));
    assert_eq!(
        stage.problems().iter().map(|p| p.0).collect::<Vec<_>>(),
        nodes
    );
    for (uid, problem) in stage.problems() {
        assert!(problem.contains("is no material"), "{problem}");
        let node = stage.node(*uid).expect("shown");
        let mesh = stage.tree().mesh_instance_3d(node).unwrap().mesh;
        assert!(stage.tree().meshes.get(mesh).is_some());
    }
}

/// What the stage has of a mesh or a material goes with the last edit of it, and
/// it shows nothing 3D.
#[test]
fn the_stage_keeps_no_old_resources() {
    let mut d = from_text(SHARED).expect("a scene");
    let mut stage = Stage::new(Vec2::new(1280.0, 720.0));
    stage.sync(d.scene(), d.base_dir());
    assert_eq!(stage.problems(), []);
    let root = d.scene().root().uid();
    for i in 1..20 {
        let value = format!("({i}, 1, 1)");
        apply(&mut d, change(root, "resources/crate/size", Some(&value)));
        assert_eq!(stage.sync(d.scene(), d.base_dir()), Sync::Rebuild);
        set(&mut d, "C", "properties/mesh/radius", &format!("{i}"));
        assert_eq!(stage.sync(d.scene(), d.base_dir()), Sync::Rebuild);
        assert_eq!(stage.problems(), []);
        assert_eq!(stage.tree_mut().remove_unused_resources_3d(), 0, "{i}");
    }
    // It is the new one that the stage has.
    let mut boxes = Vec::new();
    for name in ["A", "B"] {
        let node = stage.node(find(&d, name)).expect("it is there");
        let shape = stage.tree().mesh_instance_3d(node).expect("a mesh");
        boxes.push(shape.mesh);
        match stage.tree().meshes.get(shape.mesh) {
            Some(Mesh::Box(b)) => assert_eq!(b.size.x, 19.0),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(boxes[0], boxes[1]);
}

/// Adds what is copied from one scene to another. Returns the notes.
fn paste(from: &Document, name: &str, to: &mut Document) -> Vec<String> {
    let copy = from.copy(&[find(from, name)]).expect("a text");
    let (text, _) = to.pasted(&copy).expect("it can be read");
    let root = to.scene().root().uid();
    let edit = Edit::Add {
        parent: root,
        index: 100,
        text,
    };
    let notes = apply(to, edit);
    check(to);
    notes
}

fn resources(d: &Document) -> String {
    let text = d.scene().root().field("resources").unwrap_or_default();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn copied_nodes_bring_their_resources() {
    let from = from_text(SHARED).expect("a scene");
    // Into an empty scene, with the material of the mesh.
    let mut d = from_text("(name: \"New\", type: \"Node3D\")").expect("a scene");
    assert_eq!(paste(&from, "A", &mut d), [""; 0]);
    assert_eq!(entry(&d, "A", "mesh").as_deref(), Some("\"#crate\""));
    let first = resources(&d);
    assert!(
        first.contains("\"#aa7744\"") && first.contains("(1, 2, 1)"),
        "{first}"
    );
    assert!(first.contains("// high"), "{first}");
    assert_eq!(d.scene().root().desc().format, Some(3));
    // They are there now.
    assert_eq!(paste(&from, "B", &mut d), [""; 0]);
    assert_eq!(resources(&d), first);
    // One without shared ones brings nothing.
    let copy = from.copy(&[find(&from, "C")]).expect("a text");
    assert!(copy.starts_with('('), "{copy}");

    // Beside others with the same names: the names in the nodes and in the mesh
    // follow. The second time nothing is new.
    let other = "(name: \"New\", type: \"Node3D\", resources: {\"wood\": \
                 {\"type\": \"StandardMaterial3D\", \"albedo_color\": \"#000000\"}})";
    let mut d = from_text(other).expect("a scene");
    let notes = paste(&from, "A", &mut d);
    assert_eq!(
        notes,
        ["\"#wood\" is another one here: it is called \"#wood2\""]
    );
    let first = resources(&d);
    assert!(
        first.contains(
            "\"wood\": {\"type\": \"StandardMaterial3D\", \"albedo_color\": \"#000000\"}"
        )
    );
    assert!(first.contains("\"material\": \"#wood2\""), "{first}");
    assert_eq!(entry(&d, "A", "mesh").as_deref(), Some("\"#crate\""));
    assert_eq!(paste(&from, "B", &mut d), [""; 0]);
    assert_eq!(resources(&d), first);
    let root = d.scene().root().uid();
    apply(
        &mut d,
        change(root, "resources/crate/size", Some("(9, 9, 9)")),
    );
    paste(&from, "B", &mut d);
    let last = d.scene().root().children().last().expect("a child").clone();
    assert_eq!(last.entry("properties", "mesh"), Some("\"#crate2\""));
    assert!(resources(&d).contains("(9, 9, 9)"));

    // In the same scene nothing is new either.
    let mut same = from_text(SHARED).expect("a scene");
    paste(&from, "A", &mut same);
    assert!(
        same.scene()
            .print()
            .contains(&SHARED[..SHARED.find("children").unwrap()])
    );
    // A broken line is no reason to lose the nodes' names silently.
    let edit = Edit::Add {
        parent: find(&d, "New"),
        index: 0,
        text: "// With resources \"{\"\n(type: \"MeshInstance3D\", properties: {\"mesh\": \"#x\"})"
            .to_owned(),
    };
    assert!(d.apply(edit, "Paste", None, 0.0).is_err());
}
/// They are lines of the file like those that somebody wrote.
#[test]
fn copied_resources_look_as_before() {
    let from = from_text(SHARED).expect("a scene");
    for line_break in ["\n", "\r\n"] {
        let start = "(\n    name: \"New\",\n    type: \"Node3D\",\n)\n";
        let start = start.replace('\n', line_break);
        let mut d = from_text(&start).expect("a scene");
        paste(&from, "A", &mut d);
        let expected = r##"
    resources: {
        "wood": {"type": "StandardMaterial3D", "albedo_color": "#aa7744"},
        "crate": {
            "type": "BoxMesh",
            "size": (1, 2, 1), // high
            "material": "#wood",
        },
    },
    children: [
        (name: "A", type: "MeshInstance3D", properties: {"mesh": "#crate"}),
    ],
)
"##;
        let printed = d.scene().print();
        assert!(
            printed.ends_with(&expected.replace('\n', line_break)),
            "{printed}"
        );

        // The root of a scene brings its own.
        let mut d = from_text(&start).expect("a scene");
        paste(&from, "Room", &mut d);
        let printed = d.scene().print();
        assert_eq!(printed.matches("resources:").count(), 1, "{printed}");
        assert!(
            d.scene()
                .at(&[0])
                .expect("Room")
                .field("resources")
                .is_none()
        );
        assert_eq!(entry(&d, "A", "mesh").as_deref(), Some("\"#crate\""));
    }
    // Other nodes have none.
    let mut d = from_text(SHARED).expect("a scene");
    let edit = Edit::Add {
        parent: find(&d, "Room"),
        index: 0,
        text: "(type: \"Node3D\", children: [(type: \"MeshInstance3D\", \
               resources: {\"z\": {\"type\": \"BoxMesh\"}})])"
            .to_owned(),
    };
    let error = d.apply(edit, "Paste", None, 0.0).expect_err("no root");
    assert!(error.message.contains("root"), "{error}");
    assert_eq!(d.scene().print(), SHARED);
}

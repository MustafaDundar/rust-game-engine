//! Scenes with 3D nodes, which the editor changes and saves without showing
//! them.

use std::path::{Path, PathBuf};

use rge::rge_core::{Property3DKind, ResourceKind3D, node_type_3d, node_types_3d};
use rge::{PackedScene, SceneTree, Vec2};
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
                Property3DKind::Float { .. } => "7.5",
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
        "(format: 4, name: \"A\")",
        "(format: 4, name: \"A\", gravity: 1)",
    ] {
        let error = from_text(text).err().expect("it is newer");
        let says = "this scene has format 4; this version of RGE reads up to 3";
        assert!(error.contains(says), "{error}");
    }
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

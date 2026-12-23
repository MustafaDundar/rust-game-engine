//! Edits of a scene: what they do, what they refuse, and undo.

use std::path::Path;

use rge::rge_core::{node_type, node_types};
use rge::{Color, Vec2};
use rge_editor::document::{Document, Edit, EditError, FieldChange, MergeKey, Note};
use rge_editor::file::from_text;
use rge_editor::literal;
use rge_editor::refs::dangling;
use rge_editor::text::{NodeUid, read_scene};

const LEVEL: &str = r##"// A level.
(
    name: "Level",
    children: [
        // The player.
        (name: "Player", type: "CharacterBody2D", script: "Player", position: (200, 540), z_index: 5,
         shape: Rect(size: (28, 28)), meta: {"speed": 260.0},
         children: [
            (name: "Body", type: "Circle2D", radius: 15, color: "#f4a261"),
            (name: "Anim", type: "AnimationPlayer", library: {
                "spin": (length: 1, tracks: [
                    (path: "Body:scale", keys: [(0, (1, 1))]), // turn
                    (path: ".:position", keys: [(0, (1, 1))]),
                ]),
            }),
         ]),
        (name: "Coin1", instance: "coin.ron", position: (300, 420)),
        (name: "Coin2", instance: "coin.ron", position: (560, 320)),
        (name: "Hud", type: "CanvasLayer", children: [
            (name: "Score", type: "Label", text: "0", connections: [
                (from: "../../Player/Body", signal: "a", method: "b"),
                (from: "../../Coin1/Shine", signal: "c", method: "d"),
                (from: "/root/Level/Player", signal: "e", method: "f"),
                (from: "../Lost", signal: "g", method: "h"),
            ]),
        ]),
        (name: "Joint", type: "PinJoint2D", node_a: "../Player", node_b: "../Coin2"),
    ],
)
"##;

fn open(text: &str) -> Document {
    from_text(text).expect("a scene")
}

fn find(d: &Document, name: &str) -> NodeUid {
    let found = d.scene().nodes().find(|n| n.desc().name == name);
    found.unwrap_or_else(|| panic!("no node {name}")).uid()
}

fn names(d: &Document, parent: &str) -> Vec<String> {
    let parent = d.scene().node(find(d, parent)).expect("exists");
    parent.children().map(|c| c.desc().name.clone()).collect()
}

/// Applies an edit, then checks undo and redo: the same bytes and selection.
#[track_caller]
fn apply(d: &mut Document, edit: Edit) -> Vec<Note> {
    let (before, selected) = (d.scene().print(), d.selection().to_vec());
    let notes = d.apply(edit, "Edit", None, 0.0).expect("a good edit");
    let (after, selected_after) = (d.scene().print(), d.selection().to_vec());
    assert_eq!(read_scene(&after).expect("a scene"), d.scene().desc());
    if after != before {
        assert_eq!(d.undo_label(), Some("Edit"));
        assert!(d.undo());
        assert_eq!(d.scene().print(), before);
        assert_eq!(d.selection(), selected);
        assert_eq!(d.redo_label(), Some("Edit"));
        assert!(d.redo());
        assert_eq!(d.scene().print(), after);
        assert_eq!(d.selection(), selected_after);
    }
    notes
}

/// An edit that must be refused and change nothing.
#[track_caller]
fn refuse(d: &mut Document, edit: Edit) -> EditError {
    let before = d.scene().print();
    let (undo, modified) = (d.undo_label().map(str::to_owned), d.is_modified());
    let error = d.apply(edit, "Edit", None, 0.0).expect_err("a bad edit");
    assert_eq!(d.scene().print(), before);
    assert_eq!(d.undo_label().map(str::to_owned), undo);
    assert_eq!(d.is_modified(), modified);
    assert!(!error.to_string().is_empty());
    error
}

fn set(d: &Document, node: &str, field: &str, value: &str) -> Edit {
    Edit::Set(vec![FieldChange::new(find(d, node), field, value)])
}

fn field(d: &Document, node: &str, field: &str) -> Option<String> {
    let node = d.scene().node(find(d, node)).expect("exists");
    node.field(field).map(str::to_owned)
}

#[test]
fn setting_values() {
    let mut d = open(LEVEL);
    assert!(!d.is_modified());
    let edit = set(&d, "Player", "position", "(210, 540)");
    assert!(apply(&mut d, edit).is_empty());
    assert!(d.is_modified());
    assert_eq!(
        d.scene().print(),
        LEVEL.replace("(200, 540)", "(210, 540)"),
        "nothing else changes"
    );
    // Several at once are one step.
    let edit = Edit::Set(vec![
        FieldChange::new(find(&d, "Coin1"), "position", "(1, 1)"),
        FieldChange::new(find(&d, "Coin2"), "position", "(2, 2)"),
    ]);
    apply(&mut d, edit);
    d.undo();
    assert_eq!(
        field(&d, "Coin1", "position").as_deref(),
        Some("(300, 420)")
    );
    assert_eq!(
        field(&d, "Coin2", "position").as_deref(),
        Some("(560, 320)")
    );
    d.undo();
    assert!(!d.is_modified(), "undone to what is in the file");
    assert!(!d.undo());
    // Back to the default.
    let change = FieldChange {
        node: find(&d, "Player"),
        field: "z_index".into(),
        value: None,
    };
    apply(&mut d, Edit::Set(vec![change]));
    assert_eq!(field(&d, "Player", "z_index"), None);
}

#[test]
fn values_out_of_range_are_moved_into_it() {
    let mut d = open(LEVEL);
    let edit = set(&d, "Score", "font_size", "100000");
    let notes = apply(&mut d, edit);
    assert_eq!(notes.len(), 1, "{notes:?}");
    let size: f64 = field(&d, "Score", "font_size")
        .expect("set")
        .parse()
        .expect("a number");
    assert!(size < 100000.0);
    let edit = set(&d, "Player", "z_index", "99999999");
    assert_eq!(apply(&mut d, edit).len(), 1);
}

#[test]
fn bad_values_are_refused() {
    let mut d = open(LEVEL);
    for (node, field, value) in [
        ("Player", "position", ""),
        ("Player", "position", "(1, 2"),
        ("Player", "position", "(1, 2))"),
        ("Player", "position", "(1, 2), z_index: 5"),
        ("Player", "position", "(1, 2) // x"),
        ("Player", "position", "5"),
        ("Player", "position", "(inf, 0)"),
        ("Player", "position", "(0, -NaN)"),
        ("Player", "position", "(1e60, 0)"),
        ("Player", "position", "(1, 2, 3)"),
        ("Player", "z_index", "1.5"),
        ("Player", "z_index", "many"),
        ("Player", "visible", "maybe"),
        ("Player", "motion_mode", "Swimming"),
        ("Player", "no_such_field", "1"),
        ("Player", "shape", "Rect(size: 5)"),
        ("Player", "type", "\"Nothing\""),
        ("Player", "name", "\"Other\""),
        ("Player", "children", "[]"),
        ("Player", "groups", "[1]"),
        ("Body", "color", "\"red\""),
        ("Body", "color", "\"#12345\""),
        ("Score", "text", "hello"),
        ("Score", "align", "\"middle\""),
        ("Coin1", "text", "\"not on instances\""),
    ] {
        let edit = set(&d, node, field, value);
        let error = refuse(&mut d, edit);
        assert_eq!(error.field.as_deref(), Some(field), "{error}");
        assert_eq!(error.node, Some(find(&d, node)));
        assert!(!error.to_string().contains("1:"), "{error}");
    }
    // One bad value of several stops them all.
    let edit = Edit::Set(vec![
        FieldChange::new(find(&d, "Coin1"), "position", "(1, 1)"),
        FieldChange::new(find(&d, "Coin2"), "position", "(1, x)"),
    ]);
    refuse(&mut d, edit);
}

/// Every default in the table is a value the editor takes.
#[test]
fn every_default_can_be_set() {
    for t in node_types() {
        let mut d = Document::new(t.name);
        let node = d.scene().root().uid();
        for p in t.sections.iter().flat_map(|s| s.properties) {
            let Some(default) = p.default else { continue };
            let edit = Edit::Set(vec![FieldChange::new(node, p.name, default)]);
            let notes = apply(&mut d, edit);
            assert!(notes.is_empty(), "{} {}: {notes:?}", t.name, p.name);
        }
    }
}

#[test]
fn renaming_changes_the_paths_too() {
    let mut d = open(LEVEL);
    let node = find(&d, "Player");
    let rename = |node, name: &str| Edit::Rename {
        node,
        name: name.into(),
    };
    assert!(apply(&mut d, rename(node, " Hero ")).is_empty());
    let expected = LEVEL
        .replace("name: \"Player\"", "name: \"Hero\"")
        .replace("../../Player/Body", "../../Hero/Body")
        .replace("node_a: \"../Player\"", "node_a: \"../Hero\"");
    assert_eq!(d.scene().print(), expected);

    let node = find(&d, "Body");
    apply(&mut d, rename(node, "Skin"));
    let expected = expected
        .replace("name: \"Body\"", "name: \"Skin\"")
        .replace("Hero/Body", "Hero/Skin")
        .replace("Body:scale", "Skin:scale");
    assert_eq!(d.scene().print(), expected);

    // Into an instance: the part that the file knows.
    let node = find(&d, "Coin1");
    apply(&mut d, rename(node, "Gold"));
    let expected = expected
        .replace("\"Coin1\"", "\"Gold\"")
        .replace("../../Coin1/Shine", "../../Gold/Shine");
    assert_eq!(d.scene().print(), expected);

    // A name that is taken.
    let notes = apply(&mut d, rename(node, "Coin2"));
    assert_eq!(notes.len(), 1);
    assert_eq!(d.scene().node(node).expect("exists").desc().name, "Coin3");
    // The same name again is no step.
    let label = |d: &Document| d.scene().print();
    let before = label(&d);
    apply(&mut d, rename(node, "Coin3"));
    assert_eq!(label(&d), before);
    for bad in ["", "  ", "a/b", "a:b", ".."] {
        let edit = rename(node, bad);
        refuse(&mut d, edit);
    }
}

#[test]
fn moving_changes_the_paths_too() {
    let mut d = open(LEVEL);
    let (player, hud) = (find(&d, "Player"), find(&d, "Hud"));
    let edit = Edit::Move {
        nodes: vec![player],
        parent: hud,
        index: 9,
        changes: vec![FieldChange::new(player, "position", "(7, 8)")],
    };
    assert!(apply(&mut d, edit).is_empty());
    assert_eq!(names(&d, "Level"), ["Coin1", "Coin2", "Hud", "Joint"]);
    assert_eq!(names(&d, "Hud"), ["Score", "Player"]);
    let text = d.scene().print();
    assert!(
        text.contains("            // The player.\n            (name: \"Player\""),
        "{text}"
    );
    assert!(text.contains("node_a: \"../Hud/Player\""), "{text}");
    assert!(text.contains("from: \"../Player/Body\""), "{text}");
    assert!(
        text.contains("from: \"/root/Level/Player\""),
        "left alone: {text}"
    );
    assert!(text.contains("\"Body:scale\""), "moved along: {text}");
    assert!(text.contains("position: (7, 8)"));

    // An animation keeps what it animates, also with a root nobody wrote down.
    let mut d = open(LEVEL);
    let anim = find(&d, "Anim");
    let edit = Edit::Move {
        nodes: vec![anim],
        parent: d.scene().root().uid(),
        index: 0,
        changes: Vec::new(),
    };
    apply(&mut d, edit);
    assert_eq!(
        field(&d, "Anim", "root_node").as_deref(),
        Some("\"../Player\"")
    );
    assert!(d.scene().print().contains("\"Body:scale\""));
    let body = find(&d, "Body");
    let edit = Edit::Move {
        nodes: vec![body],
        parent: d.scene().root().uid(),
        index: 0,
        changes: Vec::new(),
    };
    apply(&mut d, edit);
    assert!(d.scene().print().contains("\"../Body:scale\""));
}

#[test]
fn moving_among_siblings() {
    let mut d = open(
        "(name: \"R\", children: [\n (name: \"A\"),\n (name: \"B\"),\n (name: \"C\"),\n (name: \"D\", children: [\n  (name: \"A\"),\n ]),\n])",
    );
    let to = |d: &Document, nodes: &[&str], parent: &str, index| Edit::Move {
        nodes: nodes.iter().map(|n| find(d, n)).collect(),
        parent: find(d, parent),
        index,
        changes: Vec::new(),
    };
    for (nodes, index, order) in [
        // The order of the scene, not of the selection.
        (&["C", "B"][..], 0, "BCAD"),
        (&["B"], 3, "CABD"),
        (&["A"], 1, "CABD"),
        (&["A"], 2, "CABD"),
        (&["C", "B"], 9, "ADCB"),
        (&["C", "B"], 0, "CBAD"),
        (&["C"], 2, "BCAD"),
        (&["B"], 2, "CBAD"),
        (&["A"], 0, "ACBD"),
        (&["C"], 3, "ABCD"),
    ] {
        let edit = to(&d, nodes, "R", index);
        apply(&mut d, edit);
        assert_eq!(names(&d, "R").concat(), order);
    }
    // A child with its parent goes along, and names stay free.
    let edit = to(&d, &["A", "B"], "D", 0);
    let notes = apply(&mut d, edit);
    assert_eq!(names(&d, "D"), ["A2", "B", "A"]);
    assert_eq!(notes.len(), 1);
    let edit = to(&d, &["D"], "B", 0);
    refuse(&mut d, edit);
    let edit = to(&d, &["D"], "D", 0);
    refuse(&mut d, edit);
    let edit = to(&d, &["R"], "D", 0);
    refuse(&mut d, edit);
}

#[test]
fn adding_and_removing() {
    let mut d = open(LEVEL);
    let root = d.scene().root().uid();
    let add = |index, text: &str| Edit::Add {
        parent: root,
        index,
        text: text.into(),
    };
    let notes = apply(&mut d, add(2, "(name: \"Coin1\", instance: \"coin.ron\")"));
    assert_eq!(notes.len(), 1);
    assert_eq!(names(&d, "Level")[1..4], ["Coin1", "Coin3", "Coin2"]);
    assert_eq!(d.selection(), [find(&d, "Coin3")]);
    apply(
        &mut d,
        add(9, "[(instance: \"a/torch.ron\"), (type: \"Label\")]"),
    );
    assert_eq!(names(&d, "Level")[6..], ["torch", "Label"]);
    assert_eq!(d.selection().len(), 2);
    for bad in [
        "hello",
        "(name: \"A\"",
        "(name: \"A\") b",
        "(name: \"A\", nothing: 1)",
        "(name: \"A\", children: [(name: \"B\", type: \"Label\", color: \"red\")])",
    ] {
        refuse(&mut d, add(0, bad));
    }
    // Nesting that RON cannot read again.
    let deep = format!("{}{}", "(children: [".repeat(20), "])".repeat(20));
    apply(&mut d, add(0, &deep));
    let inner = d.scene().nodes().find(|n| n.child_count() == 0);
    let edit = Edit::Add {
        parent: inner.expect("one").uid(),
        index: 0,
        text: deep,
    };
    refuse(&mut d, edit);

    // Undoing everything gives the file.
    while d.undo() {}
    assert_eq!(d.scene().print(), LEVEL);
    assert!(!d.is_modified());

    let player = find(&d, "Player");
    d.select([player, find(&d, "Body"), find(&d, "Hud")]);
    let edit = Edit::Remove(d.selection().to_vec());
    let notes = apply(&mut d, edit);
    assert_eq!(names(&d, "Level"), ["Coin1", "Coin2", "Joint"]);
    assert!(d.selection().is_empty());
    let text = format!("{notes:?}");
    assert!(text.contains("1 comment beside it"), "{text}");
    assert!(text.contains("no node at \\\"../Player\\\""), "{text}");
    assert_eq!(
        field(&d, "Joint", "node_a").as_deref(),
        Some("\"../Player\"")
    );
    refuse(&mut d, Edit::Remove(vec![root]));
    refuse(&mut d, Edit::Remove(vec![player]));
}

#[test]
fn every_template_can_be_added() {
    let mut d = Document::new("Node2D");
    let root = d.scene().root().uid();
    for (i, t) in node_types().iter().enumerate() {
        let comma = if t.template.is_empty() { "" } else { ", " };
        let text = format!("(type: \"{}\"{comma}{})", t.name, t.template);
        let edit = Edit::Add {
            parent: root,
            index: i,
            text,
        };
        let notes = apply(&mut d, edit);
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(names(&d, "Scene")[i], t.name);
    }
}

#[test]
fn quick_steps_become_one() {
    let mut d = open(LEVEL);
    let coin = find(&d, "Coin1");
    let key = |what: &str| {
        Some(MergeKey {
            what: what.into(),
            nodes: vec![coin],
        })
    };
    let nudge = |d: &mut Document, x: i32, key: Option<MergeKey>, at: f64| {
        let edit = Edit::Set(vec![FieldChange::new(
            coin,
            "position",
            format!("({x}, 0)"),
        )]);
        d.apply(edit, "Nudge", key, at).expect("works");
    };
    let steps = |d: &mut Document| {
        let mut n = 0;
        while d.undo() {
            n += 1;
        }
        while d.redo() {}
        n
    };
    nudge(&mut d, 1, key("x"), 10.0);
    nudge(&mut d, 2, key("x"), 10.5);
    nudge(&mut d, 3, key("x"), 11.2);
    assert_eq!(steps(&mut d), 1);
    nudge(&mut d, 4, key("x"), 12.1);
    assert_eq!(steps(&mut d), 2, "too late");
    nudge(&mut d, 5, key("y"), 12.2);
    nudge(&mut d, 6, None, 12.3);
    nudge(&mut d, 7, None, 12.4);
    assert_eq!(steps(&mut d), 5);
    d.undo();
    d.undo();
    nudge(&mut d, 8, key("z"), 12.5);
    assert!(!d.redo(), "a new edit forgets what was undone");
    while d.undo() {}
    assert_eq!(d.scene().print(), LEVEL);
}

#[test]
fn names_that_a_file_has_twice() {
    let text = "(children: [\n (name: \"A\"),\n (name: \"A\"),\n (name: \"J\", type: \"PinJoint2D\", node_a: \"../A2\", node_b: \"../A\"),\n])";
    let mut d = open(text);
    // The engine calls the second one A2.
    assert!(dangling(d.scene(), Path::new("")).is_empty());
    let edit = set(&d, "J", "z_index", "1");
    apply(&mut d, edit);
    assert_eq!(names(&d, "J").len(), 0);
    let second = d.scene().at(&[1]).expect("exists").uid();
    let edit = Edit::Rename {
        node: second,
        name: "B".into(),
    };
    apply(&mut d, edit);
    assert_eq!(field(&d, "J", "node_a").as_deref(), Some("\"../B\""));
    assert_eq!(field(&d, "J", "node_b").as_deref(), Some("\"../A\""));
}

#[test]
fn paths_that_lead_nowhere() {
    let d = open(LEVEL);
    let found = dangling(d.scene(), Path::new(""));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, find(&d, "Score"));
    assert!(found[0].1.contains("../Lost"));
}

#[test]
fn a_new_scene() {
    let mut d = Document::new("Node2D");
    assert!(!d.is_modified() && d.path().is_none());
    let edit = set(&d, "Scene", "position", "(1, 2)");
    apply(&mut d, edit);
    assert!(d.is_modified());
    let gone = find(&open(LEVEL), "Player");
    d.select([gone, d.scene().root().uid()]);
    assert_eq!(d.selection().len(), 1, "only nodes that are there");
}

#[test]
fn values_as_text() {
    assert_eq!(literal::vec2(Vec2::new(-0.0, 0.1)), "(0, 0.1)");
    assert_eq!(
        literal::to_vec2("(1, /* y */ -2.5)"),
        Some(Vec2::new(1.0, -2.5))
    );
    assert_eq!(literal::to_vec2("(1, 2, 3)"), None);
    assert_eq!(literal::numbers("0x10"), Some(vec![16.0]));
    assert_eq!(
        literal::unquote(&literal::quote("a \"b\"\n\u{e9}\\")).as_deref(),
        Some("a \"b\"\n\u{e9}\\")
    );
    assert_eq!(literal::unquote("r#\"a\"#").as_deref(), Some("a"));
    assert_eq!(literal::unquote("5"), None);
    assert_eq!(literal::color(Color::rgb(1.0, 0.0, 0.0)), "\"#ff0000\"");
    for value in ["\"#ff000080\"", "(1, 0, 0)", "(1, 0, 0, 0.5)"] {
        assert!(literal::to_color(value).is_some(), "{value}");
    }
    assert_eq!(literal::to_color("\"red\""), None);
    assert!(node_type("Node2D").is_some());
}

/// Many random edits: every path that led to a node still does, and undoing
/// all of them gives the file again.
#[test]
fn random_edits_keep_paths_and_can_be_undone() {
    let mut seed = 0x1234_5678_u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % n.max(1)
    };
    let scenes = concat!(env!("CARGO_MANIFEST_DIR"), "/../rge/examples/scenes/");
    let file = |name: &str| std::fs::read_to_string(format!("{scenes}{name}")).expect("readable");
    for text in [
        LEVEL.to_owned(),
        file("coin.ron"),
        file("torch.ron"),
        file("level.ron"),
    ] {
        let mut d = open(&text);
        let lost = dangling(d.scene(), Path::new("")).len();
        for step in 0..120 {
            let nodes: Vec<NodeUid> = d.scene().nodes().map(|n| n.uid()).collect();
            let node = nodes[below(nodes.len())];
            let other = nodes[below(nodes.len())];
            let edit = match below(4) {
                0 => Edit::Rename {
                    node,
                    name: ["A", "B", "Coin", "Body"][below(4)].into(),
                },
                1 => Edit::Move {
                    nodes: vec![node, nodes[below(nodes.len())]],
                    parent: other,
                    index: below(6),
                    changes: vec![FieldChange::new(node, "position", "(1, 2)")],
                },
                2 => Edit::Add {
                    parent: other,
                    index: below(6),
                    // Not the ones with paths, which start somewhere else then.
                    text: "(name: \"Coin\", type: \"Node2D\", position: (3, 4))".into(),
                },
                _ => Edit::Set(vec![FieldChange::new(
                    node,
                    "z_index",
                    below(9).to_string(),
                )]),
            };
            // Into itself, for example. Such an edit does nothing.
            let before = d.scene().print();
            match d.apply(edit.clone(), "Random", None, 0.0) {
                Ok(_) => {
                    let found = dangling(d.scene(), Path::new(""));
                    assert_eq!(
                        found.len(),
                        lost,
                        "step {step}: {edit:?} {found:?}\n{before}"
                    );
                }
                Err(_) => assert_eq!(d.scene().print(), before),
            }
            if below(5) == 0 {
                d.undo();
            }
        }
        let end = d.scene().print();
        assert_eq!(read_scene(&end), Ok(d.scene().desc()));
        while d.undo() {}
        assert_eq!(d.scene().print(), text);
    }
}

/// A folder with files, gone at the end.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let folder = format!("rge_editor_{name}_{}", std::process::id());
        let folder = Self(std::env::temp_dir().join(folder));
        let _ = std::fs::remove_dir_all(&folder.0);
        for (file, text) in files {
            let file = folder.0.join(file);
            std::fs::create_dir_all(file.parent().expect("one")).expect("a folder");
            std::fs::write(file, text).expect("written");
        }
        folder
    }

    fn open(&self, file: &str) -> Document {
        rge_editor::file::open(self.0.join(file)).expect("a scene")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn move_to(node: NodeUid, parent: NodeUid, index: usize) -> Edit {
    Edit::Move {
        nodes: vec![node],
        parent,
        index,
        changes: Vec::new(),
    }
}

#[test]
fn moving_keeps_paths_out_of_the_scene() {
    let text = r#"(name: "Player", children: [
    (name: "Body"),
    (name: "Area", type: "Area2D", connections: [
        (from: "../../Door", signal: "a", method: "b"),
        (from: "../../../World/Sun", signal: "a", method: "b"),
        (from: "../..", signal: "a", method: "b"),
        (from: "/root/Game", signal: "a", method: "b"),
    ]),
])"#;
    let mut d = open(text);
    let edit = move_to(find(&d, "Area"), find(&d, "Body"), 0);
    assert!(apply(&mut d, edit).is_empty());
    let moved = d.scene().print();
    for path in [
        "\"../../../Door\"",
        "\"../../../../World/Sun\"",
        "\"../../..\"",
        "\"/root/Game\"",
    ] {
        assert!(moved.contains(path), "{path} in {moved}");
    }
    let edit = move_to(find(&d, "Area"), d.scene().root().uid(), 1);
    assert!(apply(&mut d, edit).is_empty());
    assert!(d.scene().print().contains("\"../../Door\""));
}

#[test]
fn deleting_one_of_two_with_the_same_name() {
    let text = r#"(children: [
    (name: "Coin", type: "Timer"),
    (name: "Coin", type: "Timer"),
    (name: "L", connections: [
        (from: "../Coin2", signal: "a", method: "b"),
        (from: "../Coin", signal: "c", method: "d"),
    ]),
])"#;
    let mut d = open(text);
    let first = d.scene().at(&[0]).expect("exists").uid();
    let notes = apply(&mut d, Edit::Remove(vec![first]));
    let connections = field(&d, "L", "connections").expect("some");
    assert!(
        connections.contains("(from: \"../Coin\", signal: \"a\""),
        "the one that is left is called Coin now: {connections}"
    );
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].node, Some(find(&d, "L")));
    assert!(notes[0].text.contains("another node"), "{notes:?}");

    // One more in front of them changes their names too, but not where the
    // paths lead.
    let mut d = open(text);
    let edit = Edit::Add {
        parent: d.scene().root().uid(),
        index: 0,
        text: "(name: \"Coin\")".into(),
    };
    apply(&mut d, edit);
    assert_eq!(names(&d, "")[0], "Coin3");
    assert_eq!(
        field(&d, "L", "connections"),
        field(&open(text), "L", "connections")
    );
}

#[test]
fn paths_to_instances_that_keep_their_name() {
    let folder = Folder::new(
        "unnamed",
        &[
            ("coin.ron", "(name: \"Coin\", type: \"Area2D\")"),
            ("sub/gold.ron", "(instance: \"../coin.ron\")"),
            (
                "main.ron",
                r#"(name: "Main", children: [
    (instance: "coin.ron"),
    (instance: "sub/gold.ron"),
    (instance: "lost.ron"),
    (name: "Box"),
    (name: "L", connections: [
        (from: "../Coin", signal: "a", method: "b"),
        (from: "../Coin2", signal: "a", method: "b"),
        (from: "../Lost", signal: "a", method: "b"),
    ]),
])"#,
            ),
        ],
    );
    let mut d = folder.open("main.ron");
    // Nobody knows the name of the third.
    assert_eq!(dangling(d.scene(), d.base_dir()), []);
    let edit = move_to(find(&d, "L"), find(&d, "Box"), 0);
    assert!(apply(&mut d, edit).is_empty());
    let text = d.scene().print();
    assert!(text.contains("\"../../Coin\""), "{text}");
    assert!(text.contains("\"../../Coin2\""), "{text}");
    let first = d.scene().at(&[0]).expect("exists").uid();
    let edit = Edit::Rename {
        node: first,
        name: "Gold".into(),
    };
    assert!(apply(&mut d, edit).is_empty());
    let text = d.scene().print();
    assert!(text.contains("\"../../Gold\""), "{text}");
    assert!(
        text.contains("\"../../Coin\""),
        "the other one is Coin now: {text}"
    );
    // A new instance is called like the root of its scene, not like the file.
    let edit = Edit::Add {
        parent: d.scene().root().uid(),
        index: 9,
        text: "(instance: \"sub/gold.ron\")".into(),
    };
    apply(&mut d, edit);
    assert_eq!(names(&d, "Main").last().expect("one"), "Coin2");
}

#[test]
fn pages_keep_their_tab_titles() {
    let text = r#"(name: "T", type: "TabContainer", current_tab: 1, tab_titles: {0: "General", 1: "Sound", 7: "Later"}, children: [
    (name: "Timer", type: "Timer"),
    (name: "A", type: "Label"),
    (name: "B", type: "Label"),
    (name: "C", type: "VBoxContainer"),
])"#;
    let mut d = open(text);
    let root = d.scene().root().uid();
    let tabs = |d: &Document| {
        let desc = d.scene().root().desc().clone();
        let titles: Vec<_> = desc.tab_titles.into_iter().collect();
        (format!("{titles:?}"), desc.current_tab)
    };
    let edit = move_to(find(&d, "B"), root, 0);
    assert!(apply(&mut d, edit).is_empty());
    let expected = r#"[(0, "Sound"), (1, "General"), (7, "Later")]"#;
    assert_eq!(tabs(&d), (expected.to_owned(), Some(0)));
    // Moving what is no page changes nothing.
    let edit = move_to(find(&d, "Timer"), root, 9);
    apply(&mut d, edit);
    assert_eq!(tabs(&d), (expected.to_owned(), Some(0)));
    let edit = Edit::Add {
        parent: root,
        index: 0,
        text: "[(name: \"D\", type: \"Label\"), (name: \"E\", type: \"Node2D\")]".into(),
    };
    apply(&mut d, edit);
    let expected = r#"[(1, "Sound"), (2, "General"), (8, "Later")]"#;
    assert_eq!(tabs(&d), (expected.to_owned(), Some(1)));
    let edit = Edit::Remove(vec![find(&d, "D"), find(&d, "B")]);
    apply(&mut d, edit);
    let expected = r#"[(0, "General"), (6, "Later")]"#;
    assert_eq!(tabs(&d).0, expected);
    // A page that goes elsewhere leaves its title behind.
    let edit = move_to(find(&d, "A"), find(&d, "C"), 0);
    let notes = apply(&mut d, edit);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].text.contains("\"General\""), "{notes:?}");
}

/// What a file may have, copies of its nodes may have too.
#[test]
fn unusual_numbers_can_be_pasted() {
    let node = "(name: \"C\", type: \"RigidBody2D\", max_value: inf, mass: 0, z_index: 99999999, position: (1e60, -inf))";
    let mut d = open(&format!("(name: \"A\", children: [{node}])"));
    let copy = d.scene().copy(&[find(&d, "C")]).expect("a text");
    let edit = Edit::Remove(vec![find(&d, "C")]);
    apply(&mut d, edit);
    let edit = Edit::Add {
        parent: d.scene().root().uid(),
        index: 0,
        text: copy,
    };
    assert!(apply(&mut d, edit).is_empty());
    assert!(d.scene().print().contains(node), "{}", d.scene().print());
}

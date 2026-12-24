//! The file as a tree of its text: nothing is lost, and edits look as if they
//! were written by hand.

use std::path::{Path, PathBuf};

use rge::rge_core::scene_file::NodeDesc;
use rge::rge_core::{PropertyKind, node_types};
use rge::{PackedScene, SceneTree};
use rge_editor::text::{NodeUid, SceneText, read_scene, single_value};

/// Every scene file of the repository.
fn scene_files() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("a folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "target") {
                    walk(&path, out);
                }
            } else if path.extension().is_some_and(|e| e == "ron") {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join(".."), &mut out);
    // Themes are no scenes.
    out.retain(|p| PackedScene::load(p).is_ok());
    assert!(out.len() >= 6, "{out:?}");
    out
}

/// A scene with every node type and every field it has.
fn everything() -> String {
    let mut text = String::from("(name: \"All\", children: [\n");
    for t in node_types() {
        text.push_str(&format!("    (name: \"A {0}\", type: \"{0}\"", t.name));
        for p in t.sections.iter().flat_map(|s| s.properties) {
            let value = match (p.default, p.kind) {
                (Some(v), _) => v,
                (None, PropertyKind::Bool) => "true",
                (None, PropertyKind::Int { .. } | PropertyKind::Float { .. }) => "0",
                (None, PropertyKind::Vec2) => "(0.5, 1)",
                (None, PropertyKind::Color) => "\"#123456\"",
                (None, PropertyKind::File(_)) => "\"no such file\"",
                (None, PropertyKind::Text | PropertyKind::NodePath) => "\"some \\\"text\\\"\"",
                (None, _) => match p.name {
                    "material" => "(blend_mode: Add, params: {\"a\": [1, 2]})",
                    "shape" => "Rect(size: (32, 32))",
                    "tile_set" => "(texture: \"\", tile_size: (16, 16))",
                    "tree_root_item" => "(text: [\"Root\"])",
                    "tree_root" => "Animation((animation: \"idle\"))",
                    "actions" => "(\"a\", \"b\", \"c\", \"d\")",
                    other => panic!("no value for {other}"),
                },
            };
            text.push_str(&format!(",\n     {}: {value}", p.name));
        }
        text.push_str("),\n");
    }
    text + "])\n"
}

fn parse(text: &str) -> SceneText {
    let scene = SceneText::parse(text).unwrap_or_else(|e| panic!("{e}: {text}"));
    assert_eq!(scene.print(), text);
    assert_eq!(scene.desc(), read_scene(text).expect("the engine reads it"));
    scene
}

/// The node called `name`.
fn find(scene: &SceneText, name: &str) -> NodeUid {
    let found = scene.nodes().find(|n| n.desc().name == name);
    found.unwrap_or_else(|| panic!("no node {name}")).uid()
}

#[test]
fn files_stay_as_they_are() {
    for path in scene_files() {
        let text = std::fs::read_to_string(&path).expect("readable");
        parse(&text);
        parse(&text.replace('\n', "\r\n"));
        let engine = PackedScene::load(&path).expect("loads");
        parse(&engine.to_ron().expect("serializes"));
    }
}

#[test]
fn every_type_and_field_stays() {
    let text = everything();
    let scene = parse(&text);
    assert_eq!(scene.root().child_count(), node_types().len());
    let packed = PackedScene {
        root: scene.desc(),
        base_dir: PathBuf::new(),
    };
    parse(&packed.to_ron().expect("serializes"));
    // And the engine can build it.
    packed.instantiate_lenient(&mut SceneTree::new());
}

#[test]
fn odd_writing_stays() {
    for text in [
        "()",
        "(\n)",
        " // before\n(name: \"A\")// after",
        "#![enable(implicit_some)]\n// about\n#![enable(unwrap_newtypes)]\n(name: \"A\")\n",
        "NodeDesc(name: \"A\", children: [NodeDesc()])",
        "(r#type: \"Node\", r#name:/*x*/\"A\")",
        "(name /* a */ : /* b */ \"A\" /* c */ , /* d */ children /* e */ : [ /* f */ ] /* g */ )",
        "(name: r\"C:\\dir\", script: r#\"a \"quoted\" ) name\"#)",
        "(name: \"\\\" ) ] \\\\\", text: \"// no /* comment\")",
        "(/* a /* nested ) */ one */ name: \"A\")",
        "(name: \"A\", children: [\n\t(name: \"B\"), // one\n\t// two\n\n\t(name: \"C\") // three\n\t])",
        "(shape: Convex /* odd */ (points: [(0, 0), (1, 0), (1, 1)]), rotation_degrees: -1.5e1)",
        "(groups: [], meta: {\"a\": 'x', \"b\": 1}, visible: Some(true))",
        "(name: \"\u{e9}\u{1f600}\", text: \"line\none\\u{e9}\")\n\n\n",
        "(position: (+1, .5), z_index: 1_000, collision_mask: 0xFF)",
        "(name:\"A\",\n  scale\n  :\n  (1,\n   2)\n  ,\n)",
    ] {
        // Not all of it is right for a scene; the engine decides.
        match read_scene(text) {
            Ok(_) => drop(parse(text)),
            Err(_) => assert!(SceneText::parse(text).is_err(), "{text}"),
        }
    }
    for text in [
        "",
        "(",
        "(name: \"A\"",
        "(name: )",
        "[]",
        "(name: \"A)",
        "() ()",
        "(/*)",
    ] {
        assert!(SceneText::parse(text).is_err(), "{text}");
    }
    let deep = "(children: [".repeat(500);
    assert!(SceneText::parse(&deep).is_err());
}

#[test]
fn one_value() {
    assert_eq!(single_value(" (1, 2) "), Ok("(1, 2)"));
    assert_eq!(
        single_value("Rect (size: (1, 2))"),
        Ok("Rect (size: (1, 2))")
    );
    for bad in [
        "",
        "1, z_index: 5",
        "1)",
        "(1",
        "\"a",
        "1 2",
        "(1, 2]",
        "1 // x",
        ")",
    ] {
        assert!(single_value(bad).is_err(), "{bad}");
    }
}

/// Checks the text after an edit, and that the tree agrees with it.
#[track_caller]
fn edited(before: &str, edit: impl FnOnce(&mut SceneText) -> Result<(), String>, after: &str) {
    let mut scene = parse(before);
    let old = scene.clone();
    edit(&mut scene).expect("a good edit");
    let text = scene.print();
    assert_eq!(text, after, "\n--- got\n{text}\n--- expected\n{after}\n");
    assert_eq!(scene.desc(), read_scene(&text).expect("still a scene"));
    assert_eq!(old.print(), before, "the old tree changed");
}

/// Sets a field of the node `A`.
#[track_caller]
fn set(before: &str, field: &str, value: Option<&str>, after: &str) {
    let edit = |s: &mut SceneText| s.set_field(find(s, "A"), field, value);
    edited(before, edit, after);
}

#[test]
fn setting_a_field() {
    set(
        "(name: \"A\", position: (1, 2), z_index: 3)",
        "position",
        Some(" (5, 6) "),
        "(name: \"A\", position: (5, 6), z_index: 3)",
    );
    // Comments inside the old value move before the field.
    set(
        "(\n    name: \"A\",\n    position: (1, // left\n        2 /* top */), // here\n)",
        "position",
        Some("(5, 6)"),
        "(\n    name: \"A\",\n    // left\n    /* top */\n    position: (5, 6), // here\n)",
    );
    set(
        "(name: \"A\", position: (1, // left\n 2))",
        "position",
        Some("(5, 6)"),
        "(name: \"A\", /* left */ position: (5, 6))",
    );
    // Unless the new value has them.
    set(
        "(name: \"A\", groups: [\n    \"a\", // one\n])",
        "groups",
        Some("[\n    \"b\", // one\n]"),
        "(name: \"A\", groups: [\n    \"b\", // one\n])",
    );
    // Line breaks are those of the file, except in strings.
    set(
        "(name: \"A\",\r\n groups: [])",
        "groups",
        Some("[\n\"a\nb\"]"),
        "(name: \"A\",\r\n groups: [\r\n\"a\nb\"])",
    );
}

#[test]
fn a_new_field() {
    set(
        "(name: \"A\")",
        "z_index",
        Some("3"),
        "(name: \"A\", z_index: 3)",
    );
    set(
        "(\n    name: \"A\",\n    visible: false,\n    children: [],\n)",
        "z_index",
        Some("3"),
        "(\n    name: \"A\",\n    visible: false,\n    z_index: 3,\n    children: [],\n)",
    );
    // Without a comma at the end there is none afterwards.
    set(
        "(\n    name: \"A\" // me\n)",
        "z_index",
        Some("3"),
        "(\n    name: \"A\", // me\n    z_index: 3\n)",
    );
    set(
        "(name: \"A\", visible: false, // hidden\n children: [])",
        "z_index",
        Some("3"),
        "(name: \"A\", visible: false, // hidden\n z_index: 3,\n children: [])",
    );
    set(
        "(children: [(name: \"A\", // me\n)])",
        "z_index",
        Some("3"),
        "(children: [(name: \"A\", // me\n    z_index: 3,\n)])",
    );
    edited(
        "(children: [])",
        |s| s.set_field(s.root().uid(), "type", Some("\"Node\"")),
        "(type: \"Node\", children: [])",
    );
    edited(
        "()",
        |s| s.set_field(s.root().uid(), "type", Some("\"Node\"")),
        "(type: \"Node\")",
    );
    // A name comes first.
    edited(
        "(\n    // What it is.\n    type: \"Node\",\n)",
        |s| s.set_field(s.root().uid(), "name", Some("\"New\"")),
        "(\n    name: \"New\",\n    // What it is.\n    type: \"Node\",\n)",
    );
    edited(
        "(type: \"Node\")",
        |s| s.set_field(s.root().uid(), "name", Some("\"New\"")),
        "(name: \"New\", type: \"Node\")",
    );
}

#[test]
fn removing_a_field() {
    set(
        "(name: \"A\", position: (1, 2), z_index: 3)",
        "position",
        None,
        "(name: \"A\", z_index: 3)",
    );
    set(
        "(name: \"A\", z_index: 3)",
        "z_index",
        None,
        "(name: \"A\")",
    );
    set(
        "(z_index: 3, name: \"A\")",
        "z_index",
        None,
        "(name: \"A\")",
    );
    set("(name: \"A\")", "z_index", None, "(name: \"A\")");
    // Its comments stay.
    set(
        "(\n    name: \"A\",\n    // In front.\n    z_index: 3, // three\n    visible: false,\n)",
        "z_index",
        None,
        "(\n    name: \"A\",\n    // In front.\n    // three\n    visible: false,\n)",
    );
    set(
        "(name: \"A\", // me\n z_index: 3, // three\n)",
        "z_index",
        None,
        "(name: \"A\", // me\n // three\n)",
    );
    set(
        "(name: \"A\", /* z */ z_index: /* deep */ 3)",
        "z_index",
        None,
        "(name: \"A\" /* z */ /* deep */)",
    );
}

/// Adds nodes to the node `A`.
#[track_caller]
fn add(before: &str, index: usize, text: &str, after: &str) {
    let edit = |s: &mut SceneText| {
        let parent = find(s, "A");
        for (i, piece) in s.pieces(text)?.into_iter().enumerate() {
            s.insert(parent, index + i, piece)?;
        }
        Ok(())
    };
    edited(before, edit, after);
}

#[test]
fn adding_a_node() {
    let new = "(name: \"New\")";
    // Without children so far.
    add(
        "(\n    name: \"A\",\n)",
        0,
        new,
        "(\n    name: \"A\",\n    children: [\n        (name: \"New\"),\n    ],\n)",
    );
    add(
        "(children: [\n    (name: \"A\"), // a\n])",
        0,
        new,
        "(children: [\n    (name: \"A\",\n        children: [\n            (name: \"New\"),\n        ]), // a\n])",
    );
    add(
        "(children: [\n    (name: \"A\", z_index: 1,\n     visible: false),\n])",
        0,
        new,
        "(children: [\n    (name: \"A\", z_index: 1,\n     visible: false,\n     children: [\n        (name: \"New\"),\n     ]),\n])",
    );
    // With an empty list.
    add(
        "(name: \"A\", children: [])",
        5,
        new,
        "(name: \"A\", children: [\n    (name: \"New\"),\n])",
    );
    // Beside others.
    let lines = "(name: \"A\", children: [\n  // one\n  (name: \"B\"), // b\n  (name: \"C\")\n])";
    add(
        lines,
        0,
        new,
        "(name: \"A\", children: [\n  (name: \"New\"),\n  // one\n  (name: \"B\"), // b\n  (name: \"C\")\n])",
    );
    add(
        lines,
        1,
        new,
        "(name: \"A\", children: [\n  // one\n  (name: \"B\"), // b\n  (name: \"New\"),\n  (name: \"C\")\n])",
    );
    add(
        lines,
        2,
        new,
        "(name: \"A\", children: [\n  // one\n  (name: \"B\"), // b\n  (name: \"C\"),\n  (name: \"New\")\n])",
    );
    // All on one line.
    add(
        "(name: \"A\", children: [(name: \"B\"), (name: \"C\")])",
        1,
        new,
        "(name: \"A\", children: [(name: \"B\"), (name: \"New\"), (name: \"C\")])",
    );
    add(
        "(name: \"A\", children: [(name: \"B\"), (name: \"C\")])",
        0,
        new,
        "(name: \"A\", children: [(name: \"New\"), (name: \"B\"), (name: \"C\")])",
    );
    // One that starts on the line of its parent.
    add(
        "(name: \"A\", children: [(name: \"B\")])",
        1,
        new,
        "(name: \"A\", children: [(name: \"B\"),\n                       (name: \"New\")])",
    );
    // Tabs and Windows line breaks.
    add(
        "(\r\n\tname: \"A\",\r\n)",
        0,
        new,
        "(\r\n\tname: \"A\",\r\n\tchildren: [\r\n\t\t(name: \"New\"),\r\n\t],\r\n)",
    );
}

#[test]
fn adding_several_nodes_with_lines_and_comments() {
    add(
        "(\n    name: \"A\",\n    children: [\n        (name: \"B\"),\n    ],\n)",
        1,
        "[\n// first\n(name: \"X\",\n text: \"two\nlines\"), // x\n(name: \"Y\")]",
        "(\n    name: \"A\",\n    children: [\n        (name: \"B\"),\n        // first\n        (name: \"X\",\n         text: \"two\nlines\"), // x\n        (name: \"Y\"),\n    ],\n)",
    );
    let scene = parse("(name: \"A\")");
    for bad in [
        "",
        "// x",
        "[]",
        "5",
        "(name: 5)",
        "(name: \"B\") x",
        "[(name: \"B\")] ()",
    ] {
        assert!(scene.pieces(bad).is_err(), "{bad}");
    }
}

const COINS: &str = r#"(
    children: [
        // Coins

        // The first.
        // It is easy.
        (name: "One",
         z_index: 1), // gold
        (name: "Two"),
        (name: "Box", children: [
            (name: "In"),
        ]),
        (name: "Last") // end
    ],
)"#;

#[test]
fn removing_a_node() {
    let remove = |name: &'static str| {
        move |s: &mut SceneText| {
            let piece = s.remove(find(s, name))?;
            assert_eq!(piece.node().desc().name, name);
            Ok(())
        }
    };
    edited(
        COINS,
        remove("One"),
        &COINS.replace(
            "        // The first.\n        // It is easy.\n        (name: \"One\",\n         z_index: 1), // gold\n",
            "",
        ),
    );
    edited(
        COINS,
        remove("Two"),
        &COINS.replace("        (name: \"Two\"),\n", ""),
    );
    edited(
        COINS,
        remove("Last"),
        &COINS.replace(",\n        (name: \"Last\") // end", ""),
    );
    edited(
        COINS,
        remove("In"),
        &COINS.replace("[\n            (name: \"In\"),\n        ]", "[]"),
    );
    edited(
        "(children: [ // list\n    (name: \"B\"),\n])",
        remove("B"),
        "(children: [ // list\n])",
    );
    edited(
        "(children: [(name: \"B\"), (name: \"C\")])",
        remove("B"),
        "(children: [(name: \"C\")])",
    );
    edited(
        "(children: [(name: \"B\"), (name: \"C\")])",
        remove("C"),
        "(children: [(name: \"B\")])",
    );
    let mut scene = parse(COINS);
    let root = scene.root().uid();
    assert!(scene.remove(root).is_err());
}

#[test]
fn moving_a_node() {
    let moved = |name: &'static str, to: &'static str, index: usize| {
        move |s: &mut SceneText| {
            let node = find(s, name);
            let piece = s.remove(node)?;
            let to = if to.is_empty() {
                s.root().uid()
            } else {
                find(s, to)
            };
            s.insert(to, index, piece)?;
            assert_eq!(find(s, name), node, "it is still the same");
            Ok(())
        }
    };
    edited(
        COINS,
        moved("One", "Box", 1),
        r#"(
    children: [
        // Coins

        (name: "Two"),
        (name: "Box", children: [
            (name: "In"),
            // The first.
            // It is easy.
            (name: "One",
             z_index: 1), // gold
        ]),
        (name: "Last") // end
    ],
)"#,
    );
    edited(
        COINS,
        moved("Box", "", 3),
        &COINS
            .replace("        (name: \"Box\", children: [\n            (name: \"In\"),\n        ]),\n", "")
            .replace(
                "(name: \"Last\") // end",
                "(name: \"Last\"), // end\n        (name: \"Box\", children: [\n            (name: \"In\"),\n        ])",
            ),
    );
    edited(
        COINS,
        moved("Last", "Two", 0),
        &COINS
            .replace(",\n        (name: \"Last\") // end", "")
            .replace(
                "(name: \"Two\")",
                "(name: \"Two\",\n            children: [\n                (name: \"Last\"), // end\n            ])",
            ),
    );
    // There and back again.
    edited(
        COINS,
        |s| {
            moved("Two", "Box", 0)(s)?;
            moved("Two", "", 1)(s)
        },
        COINS,
    );
    // Lines that continue at an odd column keep it.
    let level = "(children: [\n    (name: \"A\", children: [(name: \"B\",\n                            z_index: 1)]),\n    (name: \"C\"),\n])";
    edited(
        level,
        moved("B", "", 2),
        "(children: [\n    (name: \"A\", children: []),\n    (name: \"C\"),\n    (name: \"B\",\n     z_index: 1),\n])",
    );
}

#[test]
fn copies_can_be_pasted() {
    let scene = parse(COINS);
    let one = find(&scene, "One");
    let copy = scene.copy(&[one]).expect("exists");
    assert_eq!(copy, "(name: \"One\",\n z_index: 1)");
    let both = scene.copy(&[one, find(&scene, "Box")]).expect("exist");
    let pieces = scene.pieces(&both).expect("readable");
    assert_eq!(pieces.len(), 2);
    assert_ne!(pieces[0].uid(), one, "a copy is another node");
    let mut scene = scene;
    let root = scene.root().uid();
    for piece in pieces {
        scene.insert(root, 9, piece).expect("goes in");
    }
    let end = scene.print();
    let end = &end[end.find("// end").expect("still there")..];
    assert_eq!(
        end,
        "// end\n        (name: \"One\",\n         z_index: 1),\n        (name: \"Box\", children: [\n            (name: \"In\"),\n        ])\n    ],\n)"
    );
}

#[test]
fn finding_nodes() {
    let scene = parse(COINS);
    let within = find(&scene, "In");
    let of = find(&scene, "Box");
    assert_eq!(scene.path(within), Some(vec![2, 0]));
    assert_eq!(scene.at(&[2, 0]).expect("exists").uid(), within);
    let (parent, index) = scene.parent(within).expect("has one");
    assert_eq!((parent.uid(), index), (of, 0));
    assert!(scene.is_inside(within, of) && scene.is_inside(of, of));
    assert!(!scene.is_inside(of, within));
    assert!(scene.parent(scene.root().uid()).is_none());
    assert_eq!(scene.nodes().count(), 6);
    let one = scene.node(find(&scene, "One")).expect("exists");
    assert_eq!(one.field_names().collect::<Vec<_>>(), ["name", "z_index"]);
    assert_eq!(one.field("z_index"), Some("1"));
}

/// Numbers that look random and are the same every time.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }
}

fn comment_count(text: &str) -> usize {
    text.matches("//").count() + text.matches("/*").count()
}

/// Many edits in a row against the engine's own description of the scene.
#[test]
fn random_edits_do_what_they_say() {
    fn at<'a>(root: &'a mut NodeDesc, path: &[usize]) -> &'a mut NodeDesc {
        path.iter().fold(root, |n, &i| &mut n.children[i])
    }
    let mut files: Vec<String> = scene_files()
        .iter()
        .map(|p| std::fs::read_to_string(p).expect("readable"))
        .filter(|t| t.len() < 20_000)
        .collect();
    files.push(COINS.to_owned());
    files.push(COINS.replace('\n', "\r\n").replace("    ", "\t"));
    let mut random = Random(0x5EED_CAFE);
    for file in files {
        let mut scene = parse(&file);
        let mut model = scene.desc();
        for step in 0..150 {
            let nodes: Vec<NodeUid> = scene.nodes().map(|n| n.uid()).collect();
            let node = nodes[random.below(nodes.len())];
            let path = scene.path(node).expect("exists");
            let mut comments = comment_count(&scene.print());
            match random.below(6) {
                0 | 1 => {
                    let z = random.below(100) as i32;
                    let value = z.to_string();
                    let field = scene.set_field(node, "z_index", Some(&value));
                    field.expect("a good value");
                    at(&mut model, &path).z_index = Some(z);
                }
                2 => {
                    scene.set_field(node, "position", None).expect("works");
                    at(&mut model, &path).position = None;
                }
                3 => {
                    let index = random.below(5);
                    let text = format!("// new\n(name: \"New{step}\",\n visible: false)");
                    let piece = scene.pieces(&text).expect("a node").remove(0);
                    scene.insert(node, index, piece).expect("goes in");
                    let children = &mut at(&mut model, &path).children;
                    children.insert(
                        index.min(children.len()),
                        NodeDesc {
                            name: format!("New{step}"),
                            visible: Some(false),
                            ..NodeDesc::default()
                        },
                    );
                    comments += 1;
                }
                kind => {
                    let Some((&index, parent)) = path.split_last() else {
                        continue;
                    };
                    let desc = at(&mut model, parent).children.remove(index);
                    let piece = scene.remove(node).expect("not the root");
                    if kind == 4 && nodes.len() > 6 {
                        comments -= piece.comment_count();
                        comments -= comment_count(&copy_of(&piece));
                    } else {
                        let nodes: Vec<NodeUid> = scene.nodes().map(|n| n.uid()).collect();
                        let to = nodes[random.below(nodes.len())];
                        let index = random.below(9);
                        let path = scene.path(to).expect("exists");
                        scene.insert(to, index, piece).expect("goes in");
                        let children = &mut at(&mut model, &path).children;
                        children.insert(index.min(children.len()), desc);
                    }
                }
            }
            let text = scene.print();
            assert_eq!(scene.desc(), model, "step {step}\n{text}");
            assert_eq!(comment_count(&text), comments, "step {step}\n{text}");
            parse(&text);
        }
    }
}

/// The text of a node that was taken out.
fn copy_of(piece: &rge_editor::text::Piece) -> String {
    let mut scene = SceneText::parse("()").expect("a node");
    let root = scene.root().uid();
    scene.insert(root, 0, piece.clone()).expect("goes in");
    scene.copy(&[piece.uid()]).expect("exists")
}

/// Entries of maps inside of each other, against a model of them.
#[test]
fn entries_of_maps_in_maps() {
    use std::collections::BTreeMap;
    let start = "(
    properties: { // one
        \"a\": {\"b\": {\"c\": 1 /* two */, \"d\": 2}, // three
            \"e\": 3},
        // four
        \"f\": 4,
    }, // five
)";
    let read = |scene: &SceneText| -> BTreeMap<String, String> {
        // Every number with the way to it.
        fn numbers(way: &str, text: &str, out: &mut BTreeMap<String, String>) {
            let value: ron::Value = ron::from_str(text).expect("RON");
            fn walk(way: &str, value: &ron::Value, out: &mut BTreeMap<String, String>) {
                match value {
                    ron::Value::Map(map) => {
                        for (key, value) in map.iter() {
                            let ron::Value::String(key) = key else {
                                panic!("{key:?}");
                            };
                            walk(&format!("{way}/{key}"), value, out);
                        }
                    }
                    other => drop(out.insert(way.to_owned(), format!("{other:?}"))),
                }
            }
            walk(way, &value, out);
        }
        let mut out = BTreeMap::new();
        if let Some(text) = scene.root().field("properties") {
            numbers("", text, &mut out);
        }
        out
    };
    for seed in 1..=60 {
        let mut random = Random(seed);
        let mut scene = SceneText::parse(start).expect("a node");
        let root = scene.root().uid();
        for step in 0..40 {
            let mut model = read(&scene);
            let depth = 1 + random.below(3);
            let keys = ["a", "b", "c", "x"];
            let path: Vec<&str> = (0..depth).map(|_| keys[random.below(4)]).collect();
            let way = format!("/{}", path.join("/"));
            let value = (random.below(3) > 0).then(|| (step + 10).to_string());
            let before = scene.print();
            let done = scene.set_in_entry(root, "properties", &path, value.as_deref());
            // A number on the way is no map.
            let blocked =
                (1..depth).any(|i| model.contains_key(&format!("/{}", path[..i].join("/"))));
            if blocked {
                assert!(done.is_err(), "{path:?} in {before}");
                assert_eq!(scene.print(), before);
                continue;
            }
            done.unwrap_or_else(|e| panic!("{path:?}: {e} in {before}"));
            model.retain(|k, _| *k != way && !k.starts_with(&format!("{way}/")));
            if let Some(value) = &value {
                let value: ron::Value = ron::from_str(value).expect("a number");
                model.insert(way, format!("{value:?}"));
            }
            let text = scene.print();
            assert_eq!(read(&scene), model, "{path:?} {value:?} in {before}");
            for comment in ["one", "two", "three", "four", "five"] {
                let count = text.matches(comment).count();
                assert_eq!(count, 1, "{comment}: {path:?} {value:?}\n{before}\n{text}");
            }
        }
    }
    // A new line has the indentation of its map.
    let mut scene = SceneText::parse(
        "(
    properties: {
        \"mesh\": {
            \"type\": \"BoxMesh\",
        },
    },
)",
    )
    .expect("a node");
    let root = scene.root().uid();
    let way = ["mesh", "size"];
    let size = scene.set_in_entry(root, "properties", &way, Some("(1, 2, 3)"));
    size.expect("a map");
    let expected =
        "            \"type\": \"BoxMesh\",\n            \"size\": (1, 2, 3),\n        },";
    assert!(scene.print().contains(expected), "{}", scene.print());
}

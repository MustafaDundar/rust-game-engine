//! The table of node types against what loading scenes really does.
#![cfg(feature = "scene")]

use std::collections::{BTreeMap, BTreeSet};

use rge_core::prelude::*;
use rge_core::scene_file::NodeDesc;
use rge_core::{
    INSTANCE_OVERRIDES, NodeTypeInfo, PackedScene, PropertyInfo, PropertyKind, node_type,
    node_types,
};

/// The fields of a node that are no properties: the table leaves them out.
const NOT_PROPERTIES: &[&str] = &[
    "format",
    "name",
    "type",
    "instance",
    "properties",
    "resources",
    "children",
];

/// Loads a node with these fields and packs it again.
fn packed(type_name: &str, fields: &str) -> Result<NodeDesc, String> {
    let text = format!("(name: \"Node\", type: \"{type_name}\", {fields})");
    let scene = PackedScene::parse(&text, "assets").map_err(|e| format!("{text}: {e}"))?;
    let mut tree = SceneTree::new();
    tree.scripts.register::<Idle>("Script");
    let root = tree.root();
    let id = tree
        .instantiate_scene(root, &scene)
        .map_err(|e| format!("{text}: {e}"))?;
    Ok(PackedScene::pack(&tree, id, "assets").expect("exists").root)
}

#[derive(Default)]
struct Idle;
impl Script for Idle {}

/// The fields the type cannot do without.
fn needed(t: &NodeTypeInfo) -> &'static str {
    match packed(t.name, "") {
        Ok(_) => "",
        Err(_) => t.template,
    }
}

fn is_in(template: &str, name: &str) -> bool {
    template
        .split([',', ' '])
        .any(|w| w == format!("{name}:").as_str())
}

/// A valid value that is not the default.
fn sample(p: &PropertyInfo) -> String {
    let default = p.default.unwrap_or_default();
    match p.kind {
        PropertyKind::Bool => (default != "true").to_string(),
        PropertyKind::Int { min, max } => {
            let now = default.parse().unwrap_or(min);
            (if now < max { now + 1 } else { now - 1 }).to_string()
        }
        PropertyKind::Float { min, max, step } => {
            let now = default.parse().unwrap_or(min);
            (if now + step <= max { now + step } else { min }).to_string()
        }
        PropertyKind::Text | PropertyKind::MultilineText | PropertyKind::NodePath => match p.name {
            "script" => "\"Script\"",
            _ => "\"Other\"",
        }
        .to_owned(),
        PropertyKind::Vec2 | PropertyKind::Range => "(3, 7)".to_owned(),
        PropertyKind::Sides => "(0.25, 0.5, 0.75, 1.5)".to_owned(),
        PropertyKind::Color => "\"#12345678\"".to_owned(),
        PropertyKind::Enum(names) => names
            .iter()
            .find(|n| **n != default)
            .expect("two names")
            .to_string(),
        PropertyKind::Choice(names) => names
            .iter()
            .map(|n| format!("\"{n}\""))
            .find(|n| *n != default)
            .expect("two names"),
        PropertyKind::Layers => "6".to_owned(),
        // Files are not looked for here.
        PropertyKind::File(_) => String::new(),
        PropertyKind::Ron => match p.name {
            "shape" => "Circle(radius: 3)",
            "material" => "(blend_mode: Add)",
            "groups" => "[\"group\"]",
            "meta" => "{\"key\": 1}",
            "connections" => "[(signal: \"ready\", method: \"go\")]",
            "theme_overrides" => "{\"font_color\": \"#ff0000\"}",
            "points" => "[(0, 0), (9, 0), (9, 9)]",
            "outlines" => "[[(0, 0), (90, 0), (90, 90)]]",
            "curve" => "[(0, 0), (9, 0)]",
            "items" => "[\"One\"]",
            "animations" => "[(name: \"run\", frames: [0], fps: 5)]",
            "library" => "{\"a\": (length: 1)}",
            "parameters" => "{\"speed\": 2.0}",
            "tree_root" => "Animation((animation: \"idle\"))",
            "tree_items" => "[(text: [\"Root\"])]",
            "tree_columns" => "[(title: \"One\")]",
            "tree_style" => "{\"item_margin\": 24}",
            "tab_titles" => "{0: \"First\"}",
            "actions" => "(\"a\", \"b\", \"c\", \"d\")",
            "emission" => "Circle(radius: 3)",
            "tile_set" => "(texture: \"\", tile_size: (8, 8))",
            "cells" => "[(1, 1, 0, 0)]",
            // Nothing alone (see `EXCEPTIONS`).
            _ => "",
        }
        .to_owned(),
    }
}

#[test]
fn every_type_is_listed() {
    let source = include_str!("../src/scene_file.rs");
    let start = source.find("Ok(match type_name {").expect("fn kind");
    let end = source[start..].find("other => {").expect("its last arm");
    // The arms: `"A" => ...` and `"A" | "B" ...`, eight spaces in.
    let mut known = BTreeSet::new();
    let mut arm = false;
    for line in source[start..start + end].lines() {
        let starts = line.starts_with("        \"");
        arm = starts || (arm && line.trim_start().starts_with('|'));
        if arm {
            let names = line.split("=>").next().unwrap_or_default();
            known.extend(names.split('"').skip(1).step_by(2));
            arm = !line.contains("=>");
        }
    }
    let listed: Vec<&str> = node_types().iter().map(|t| t.name).collect();
    assert_eq!(known, listed.iter().copied().collect::<BTreeSet<_>>());
    assert_eq!(known.len(), listed.len(), "a type is listed twice");
    assert_eq!(node_type("Timer").expect("listed").name, "Timer");
    assert!(node_type("Later3D").is_none());
}

#[test]
fn templates_make_nodes() {
    for t in node_types() {
        let desc = packed(t.name, t.template).expect("builds");
        let name = desc.type_name.as_deref().unwrap_or("Node2D");
        assert_eq!(name, t.name);
        let text = format!("(type: \"{}\", {})", t.name, t.template);
        let mut tree = SceneTree::new();
        let root = tree.root();
        let scene = PackedScene::parse(&text, "").expect("parses");
        tree.instantiate_scene(root, &scene).expect("builds");
        tree.physics_step(0.02);
        tree.process_step(0.02);
        tree.draw_list();
        assert!(!t.description.is_empty() && !t.description.ends_with('.'));
    }
}

/// The answers that `is_2d` gave before there was anything else.
#[test]
fn all_but_three_types_are_2d() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    for t in node_types().iter().filter(|t| t.group != "3D") {
        let text = format!("(type: \"{}\", {})", t.name, t.template);
        let scene = PackedScene::parse(&text, "").expect("parses");
        let id = tree.instantiate_scene(root, &scene).expect("builds");
        let has_no_place = matches!(t.name, "Node" | "Timer" | "AudioStreamPlayer");
        let kind = &tree.node(id).unwrap().kind;
        assert_eq!(kind.is_2d(), !has_no_place, "{}", t.name);
    }
}

#[test]
fn controls_are_pages_of_a_tab_container() {
    for t in node_types() {
        let text = format!(
            "(type: \"TabContainer\", children: [(type: \"{}\", {})])",
            t.name, t.template
        );
        let mut tree = SceneTree::new();
        let root = tree.root();
        let scene = PackedScene::parse(&text, "").expect("parses");
        let id = tree.instantiate_scene(root, &scene).expect("builds");
        assert_eq!(tree.tab_count(id) == 1, t.is_control(), "{}", t.name);
    }
}

#[test]
fn defaults_change_nothing() {
    for t in node_types() {
        let needed = needed(t);
        let plain = packed(t.name, needed).expect("builds");
        let mut seen = BTreeSet::new();
        for p in t.sections.iter().flat_map(|s| s.properties) {
            assert!(seen.insert(p.name), "{}: {} twice", t.name, p.name);
            let Some(default) = p.default else { continue };
            assert!(!is_in(needed, p.name), "{}: {}", t.name, p.name);
            let set = packed(t.name, &format!("{}: {default}, {needed}", p.name));
            assert_eq!(set, Ok(plain.clone()), "{}: {}", t.name, p.name);
        }
    }
}

/// Each property has an effect on the types that list it, and on no others.
#[test]
fn types_have_the_properties_they_list() {
    // Not kept by packing, or nothing without other fields.
    const EXCEPTIONS: &[&str] = &[
        "pixelated",
        "looping",
        "legend",
        "map",
        "map_origin",
        "cell_terrains",
        "tree_root_item",
        "msdf",
        "title_msdf",
        "progress_ratio",
        "selected",
        "value",
        "current_tab",
    ];
    // Read for every container, but only one kind uses them.
    const OF_SOME_CONTAINERS: &[&str] = &[
        "alignment",
        "separation",
        "follow_focus",
        "horizontal_scroll_mode",
        "vertical_scroll_mode",
        "scroll_deadzone",
    ];
    let everywhere = node_type("Node2D").expect("listed");
    let everywhere: Vec<&str> = everywhere
        .sections
        .iter()
        .flat_map(|s| s.properties)
        .map(|p| p.name)
        .chain(["theme", "theme_type_variation", "theme_overrides"])
        .collect();
    let mut all: BTreeMap<&str, Vec<&PropertyInfo>> = BTreeMap::new();
    for p in node_types()
        .iter()
        .flat_map(|t| t.sections)
        .flat_map(|s| s.properties)
    {
        all.entry(p.name).or_default().push(p);
    }
    let mut wrong = Vec::new();
    for t in node_types() {
        let needed = needed(t);
        let plain = packed(t.name, needed).expect("builds");
        for (name, infos) in &all {
            let listed = t.property(name);
            if EXCEPTIONS.contains(name) || (listed.is_none() && everywhere.contains(name)) {
                continue;
            }
            // Without a listing, any type's idea of a value may do something.
            let tries: Vec<&PropertyInfo> = listed.map_or(infos.clone(), |p| vec![p]);
            let effect = tries.iter().any(|p| {
                let value = sample(p);
                if value.is_empty() || is_in(needed, name) {
                    return listed.is_some();
                }
                match packed(t.name, &format!("{name}: {value}, {needed}")) {
                    Ok(desc) => desc != plain,
                    Err(e) if listed.is_some() => panic!("{e}"),
                    Err(_) => true,
                }
            });
            let unused = t.name.ends_with("Container") && OF_SOME_CONTAINERS.contains(name);
            if effect != listed.is_some() && !unused {
                let what = if effect { "misses" } else { "ignores" };
                wrong.push(format!("{} {what} {name}", t.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn every_field_of_the_format_is_listed() {
    let e = PackedScene::parse("(no_such_field: 1)", "").expect_err("no such field");
    let e = e.to_string();
    let fields = e.split("one of").nth(1).expect("the list of fields");
    let fields: BTreeSet<&str> = fields.split('`').skip(1).step_by(2).collect();
    assert!(fields.len() > 200, "{e}");
    let listed: BTreeSet<&str> = node_types()
        .iter()
        .flat_map(|t| t.sections)
        .flat_map(|s| s.properties)
        .map(|p| p.name)
        .chain(NOT_PROPERTIES.iter().copied())
        .collect();
    let only = |a: &BTreeSet<&str>, b: &BTreeSet<&str>| -> Vec<String> {
        a.difference(b).map(|s| s.to_string()).collect()
    };
    assert_eq!(only(&fields, &listed), [""; 0], "not in the table");
    assert_eq!(only(&listed, &fields), [""; 0], "not in the format");
}

#[test]
fn instances_take_exactly_the_overrides() {
    let dir = std::env::temp_dir().join(format!("rge_overrides_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let sub = "(name: \"Sub\", type: \"Label\", text: \"Hi\")";
    std::fs::write(dir.join("sub.ron"), sub).expect("a file");
    let load = |field: &str| {
        let text = format!("(name: \"Node\", instance: \"sub.ron\", {field})");
        let scene = PackedScene::parse(&text, &dir).expect("parses");
        let mut tree = SceneTree::new();
        tree.scripts.register::<Idle>("Script");
        let root = tree.root();
        let id = tree.instantiate_scene(root, &scene).expect("builds");
        PackedScene::pack(&tree, id, &dir).map(|s| s.root)
    };
    let plain = load("");
    let mut done = BTreeSet::new();
    for p in node_types()
        .iter()
        .flat_map(|t| t.sections)
        .flat_map(|s| s.properties)
        .filter(|p| done.insert(p.name))
    {
        let mut value = sample(p);
        if p.name == "theme" {
            std::fs::write(dir.join("theme.ron"), "(types: {})").expect("a file");
            value = "\"theme.ron\"".to_owned();
        }
        if !value.is_empty() {
            let changed = load(&format!("{}: {value}", p.name)) != plain;
            assert_eq!(changed, INSTANCE_OVERRIDES.contains(&p.name), "{}", p.name);
        }
    }
    done.insert("properties");
    assert!(INSTANCE_OVERRIDES.iter().all(|n| done.contains(n)));

    // A 3D root takes `properties` in place of the 2D transform.
    let sub = "(name: \"Sub\", type: \"Camera3D\", properties: {\"fov\": 50})";
    std::fs::write(dir.join("sub.ron"), sub).expect("a file");
    let plain = load("").expect("exists");
    let changed = load("properties: {\"position\": (1, 2, 3)}").expect("exists");
    assert_eq!(plain.properties.len(), 1);
    assert_eq!(changed.properties.len(), 2);
    for field in [
        "position: (1, 2)",
        "rotation_degrees: 3",
        "scale: (1, 2)",
        "anchor: (0, 1)",
    ] {
        let text = format!("(name: \"Node\", instance: \"sub.ron\", {field})");
        let scene = PackedScene::parse(&text, &dir).expect("parses");
        let error = scene.instantiate(&mut SceneTree::new()).err().expect(field);
        let name = field.split(':').next().unwrap();
        assert!(error.to_string().contains(name), "{error}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

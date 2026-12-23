//! The scenes of the examples are saved exactly as before: loaded and written
//! again, and also built, packed and written.
//!
//! The recording was made with the engine as it was before it had 3D nodes
//! (commit 2ecbd03). After an intended change of the scene format:
//!
//! ```text
//! RGE_UPDATE_RECORDING=1 cargo test -p rge_core --test saved_texts
//! ```
#![cfg(all(feature = "scene", feature = "image"))]

use std::path::{Path, PathBuf};

use rge_core::prelude::*;
use rge_core::{NodeTypeInfo, PackedScene, node_types};

/// Scripts are saved by the name of their type, so each has its own.
macro_rules! scripts {
    ($($name:ident)*) => {
        $(
            #[derive(Default)]
            struct $name;
            impl Script for $name {}
        )*

        fn tree() -> SceneTree {
            let mut tree = SceneTree::new();
            $(tree.scripts.register::<$name>(stringify!($name));)*
            tree
        }
    };
}

scripts! { AutoFree Coin Player Slime }

fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

/// The texts of a scene: only read, and packed from the tree.
fn texts(scene: &PackedScene) -> [String; 2] {
    let mut tree = tree();
    let root = tree.root();
    let id = tree.instantiate_scene(root, scene).unwrap();
    tree.update_transforms();
    let packed = PackedScene::pack(&tree, id, &scene.base_dir).unwrap();
    [scene, &packed].map(|s| s.to_ron().unwrap())
}

fn line(name: &str, scene: &PackedScene) -> String {
    let [read, packed] = texts(scene).map(|t| format!("{:016x} {}", hash(&t), t.len()));
    format!("{name} read {read} packed {packed}\n")
}

fn check(file: &str, lines: &str) {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/recorded")
        .join(file);
    if std::env::var_os("RGE_UPDATE_RECORDING").is_some() {
        std::fs::write(&file, lines).unwrap();
    }
    let recorded = std::fs::read_to_string(&file).unwrap();
    for (line, recorded) in lines.lines().zip(recorded.lines()) {
        assert_eq!(line, recorded, "this scene is saved differently");
    }
    assert_eq!(lines.lines().count(), recorded.lines().count());
}

#[test]
fn the_scenes_of_the_examples_are_saved_as_before() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rge/examples/scenes");
    let files = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path());
    let is_scene = |f: &PathBuf| f.extension().is_some_and(|e| e == "ron");
    let mut files: Vec<PathBuf> = files.filter(is_scene).collect();
    files.sort();
    assert!(files.len() >= 6, "{files:?}");
    let lines = files.iter().map(|f| {
        let name = f.file_name().unwrap().to_string_lossy();
        line(&name, &PackedScene::load(f).unwrap())
    });
    check("saved_examples.txt", &lines.collect::<String>());
}

/// A node of every type there was, moved, turned and scaled, below another one.
#[test]
fn every_type_of_node_is_saved_as_before() {
    let recorded_types = |t: &&NodeTypeInfo| t.group != "3D";
    let lines = node_types().iter().filter(recorded_types).map(|t| {
        let text = format!(
            "(name: \"Top\", children: [(name: \"N\", type: \"{}\", position: (3, -4.5), \
             rotation_degrees: 30, scale: (2, 0.1), z_index: 2, visible: false, \
             anchor: (0.5, 1), groups: [\"g\"], meta: {{\"a\": 0.1, \"b\": (1, 2)}}, \
             children: [(name: \"Below\", type: \"Node2D\", position: (0.1, 0.2))], {})])",
            t.name, t.template
        );
        line(t.name, &PackedScene::parse(&text, "").unwrap())
    });
    check("saved_types.txt", &lines.collect::<String>());
}

//! Scene files with what is in 3D: nodes, values and the version of the format.
#![cfg(feature = "scene")]

use rge_core::prelude::*;
use rge_core::{PackedScene, TweenValue};

fn parse(text: &str) -> PackedScene {
    PackedScene::parse(text, "").unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// Builds the scene in a new tree.
fn load(scene: &PackedScene) -> (SceneTree, NodeId) {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let id = tree
        .instantiate_scene(root, scene)
        .unwrap_or_else(|e| panic!("{e}"));
    (tree, id)
}

/// The text of the scene, built, packed and written.
fn saved(scene: &PackedScene) -> String {
    let (tree, id) = load(scene);
    let packed = PackedScene::pack(&tree, id, "").unwrap();
    packed.to_ron().unwrap()
}

/// Metadata of nodes, tree items, animation parameters and tiles.
#[test]
fn metadata_keeps_vectors_and_quaternions() {
    let text = r#"(name: "Top", meta: {"at": (1, 2.5, -3), "turn": (0, 0.6, 0, 0.8), "flat": (1, 2)},
        children: [
            (name: "Items", type: "Tree", tree_items: [
                (text: ["A"], cells: {0: (metadata: (4, 5, 6))}),
            ]),
            (name: "Blend", type: "AnimationTree", tree_root: Animation((animation: "a")),
             parameters: {"aim": (7, 8, 9), "q": (1, 0, 0, 0)}),
            (name: "Tiles", type: "TileMapLayer", tile_set: (texture: "", tile_size: (8, 8),
             custom_data_layers: {"push": (0, 1, 0)},
             tiles: [(atlas: (1, 1), custom_data: {"push": (0, 9, 0)})])),
        ])"#;
    let text = saved(&parse(text));
    let (tree, id) = load(&parse(&text));
    let meta = &tree.node(id).unwrap().meta;
    assert_eq!(meta["at"], vec3(1.0, 2.5, -3.0).into());
    assert_eq!(meta["turn"], Quat::from_xyzw(0.0, 0.6, 0.0, 0.8).into());
    assert_eq!(meta["flat"], vec2(1.0, 2.0).into());
    for place in [
        "\"at\": (1.0, 2.5, -3.0)",
        "\"turn\": (0.0, 0.6, 0.0, 0.8)",
        "metadata: (4.0, 5.0, 6.0)",
        "\"aim\": (7.0, 8.0, 9.0)",
        "\"q\": (1.0, 0.0, 0.0, 0.0)",
        "\"push\": (0.0, 1.0, 0.0)",
        "\"push\": (0.0, 9.0, 0.0)",
    ] {
        assert!(text.contains(place), "{place} in {text}");
    }
    assert_eq!(text, saved(&parse(&text)));
    assert!(!text.contains("format:"), "no node is in 3D");
}

/// The property says whether three and four numbers are a color.
#[test]
fn keys_are_what_the_property_takes() {
    let text = r##"(name: "Player", type: "AnimationPlayer", library: {"a": (length: 1, tracks: [
        (path: "A:position", keys: [(0, (1, 2, 3)), (1, (4, 5), 2)]),
        (path: "A:quaternion", keys: [(0, (0, 0.6, 0, 0.8))]),
        (path: "A:rotation_degrees:y", keys: [(0, 270)]),
        (path: "A:modulate", keys: [(0, (1, 0.5, 0)), (1, (1, 0.5, 0, 0.3))]),
        (path: "A:color", keys: [(0, "#ff0000")]),
    ])})"##;
    let expected: [&[TweenValue]; 5] = [
        &[vec3(1.0, 2.0, 3.0).into(), vec2(4.0, 5.0).into()],
        &[Quat::from_xyzw(0.0, 0.6, 0.0, 0.8).into()],
        &[270.0.into()],
        &[
            Color::rgb(1.0, 0.5, 0.0).into(),
            Color::rgba(1.0, 0.5, 0.0, 0.3).into(),
        ],
        &[Color::rgb(1.0, 0.0, 0.0).into()],
    ];
    let again = saved(&parse(text));
    for text in [text, &again] {
        let (tree, id) = load(&parse(text));
        let animation = tree.animation_player(id).unwrap().animation("a").unwrap();
        assert_eq!(animation.tracks.len(), 5);
        for (track, expected) in animation.tracks.iter().zip(expected) {
            let rge_core::TrackKind::Value { keys, .. } = &track.kind else {
                panic!("{track:?}");
            };
            let values: Vec<TweenValue> = keys.iter().map(|k| k.value).collect();
            assert_eq!(values, expected, "{}", track.property_path);
        }
    }
    assert_eq!(again, saved(&parse(&again)));
}

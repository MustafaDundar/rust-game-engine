//! Scene files with what is in 3D: nodes, values and the version of the format.
#![cfg(feature = "scene")]

use std::path::{Path, PathBuf};

use rge_core::prelude::*;
use rge_core::scene_file::{NodeDesc, PropertyValue};
use rge_core::{
    PackedScene, Property3DKind, RenderTonemap, ResourceKind3D, SceneError, TweenValue,
    node_type_3d, node_types_3d, resource_types_3d,
};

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

const EXAMPLE: &str = r#"(
    format: 2,
    name: "World",
    children: [
        (name: "Player", type: "Node3D", properties: {"position": (0.0, 1.0, -4.0), "rotation_degrees": (0.0, 270.0, 0.0)}, children: [
            (name: "Eyes", type: "Camera3D", properties: {"current": true, "fov": 60, "position": (0, 1.6, 0)}),
        ]),
        (name: "Hud", type: "CanvasLayer", children: [(name: "Score", type: "Label", text: "0")]),
        (name: "Crate", instance: "crate_3d.ron", properties: {"position": (3, 0, 0)}),
    ],
)"#;

fn scenes() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scenes")
}

fn mixed() -> PackedScene {
    PackedScene::load(scenes().join("mixed_3d.ron")).unwrap()
}

/// Path, place and camera of every 3D node.
fn places(tree: &SceneTree, id: NodeId) -> Vec<(String, Transform3D, Transform3D, NodeKind)> {
    let mut out = Vec::new();
    let mut stack = vec![(id, String::new())];
    while let Some((id, path)) = stack.pop() {
        let node = tree.node(id).unwrap();
        if let Some(local) = tree.transform_3d(id) {
            let global = tree.global_transform_3d(id).to_scale_rotation_translation();
            let global = Transform3D {
                position: global.2,
                rotation: global.1,
                scale: global.0,
            };
            out.push((path.clone(), local, global, node.kind.clone()));
        }
        for &child in node.children() {
            let name = &tree.node(child).unwrap().name;
            stack.push((child, format!("{path}/{name}")));
        }
    }
    out
}

/// The same transforms and cameras. What went through angles may differ in the
/// last digits.
fn assert_same(a: &SceneTree, a_root: NodeId, b: &SceneTree, b_root: NodeId) {
    let (a, b) = (places(a, a_root), places(b, b_root));
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(&b) {
        assert_eq!(a.0, b.0);
        for (x, y) in [(a.1, b.1), (a.2, b.2)] {
            assert!(x.position.abs_diff_eq(y.position, 1e-5), "{}", a.0);
            assert!(x.scale.abs_diff_eq(y.scale, 1e-5), "{}", a.0);
            assert!(x.rotation.dot(y.rotation).abs() > 1.0 - 1e-6, "{}", a.0);
        }
        assert_eq!(format!("{:?}", a.3), format!("{:?}", b.3), "{}", a.0);
    }
}

#[test]
fn scenes_survive_saving() {
    let example = PackedScene::parse(EXAMPLE, scenes()).unwrap();
    for (scene, count) in [(example, 4), (mixed(), 7)] {
        let (tree, id) = load(&scene);
        assert_eq!(places(&tree, id).len(), count);
        let packed = PackedScene::pack(&tree, id, scenes()).unwrap();
        let text = packed.to_ron().unwrap();
        assert!(text.starts_with("(\n    format: 2,\n    name:"), "{text}");
        let again = PackedScene::parse(&text, scenes()).unwrap();
        let (new_tree, new_id) = load(&again);
        assert_same(&tree, id, &new_tree, new_id);
        assert_eq!(saved(&again), text);
        // Written as it was read, nothing is lost either.
        let copy = PackedScene::parse(&scene.to_ron().unwrap(), scenes()).unwrap();
        let (copy_tree, copy_id) = load(&copy);
        assert_same(&tree, id, &copy_tree, copy_id);
    }
}

#[test]
fn nodes_are_as_the_file_says() {
    let (tree, id) = load(&mixed());
    let get = |path: &str| tree.get_node_from(id, path).expect(path);
    let player = tree.transform_3d(get("Player")).unwrap();
    assert_eq!(player.position, vec3(0.0, 1.0, -4.0));
    assert_eq!(
        tree.rotation_degrees_3d(get("Player")),
        vec3(0.0, 270.0, 0.0)
    );
    let camera = |path| match &tree.node(get(path)).unwrap().kind {
        NodeKind::Camera3D(c) => c.clone(),
        other => panic!("{other:?}"),
    };
    let eyes = camera("Player/Eyes");
    assert!(eyes.current && eyes.fov == 60.0 && eyes.near == 0.1);
    let map = camera("Map");
    assert_eq!(map.projection, Projection::Orthogonal);
    assert_eq!(map.keep_aspect, KeepAspect::KeepWidth);
    assert!(!map.current && map.size == 40.0 && map.far == 200.0);
    assert!(!tree.node(get("Map")).unwrap().visible);
    // An instance keeps what the scene does not change.
    let place = tree.transform_3d(get("Crate")).unwrap();
    assert_eq!(place.position, vec3(3.0, 0.0, 0.0));
    assert_eq!(place.scale, Vec3::splat(0.5));
    let bar = tree.node(get("Player/Bar")).unwrap();
    assert_eq!(bar.transform.position, vec2(20.0, 30.0));
}

/// Only what is not the default is written, with the fewest digits.
#[test]
fn values_are_written_short() {
    let text = |node: Node| {
        let mut tree = SceneTree::new();
        let id = tree.add_child(tree.root(), node);
        let packed = PackedScene::pack(&tree, id, "").unwrap();
        let text = packed.to_ron().unwrap();
        let (new_tree, new_id) = load(&parse(&text));
        assert_same(&tree, id, &new_tree, new_id);
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let camera = |near, far, fov| {
        let camera = Camera3D {
            near,
            far,
            fov,
            ..Default::default()
        };
        text(Node::new("C", NodeKind::Camera3D(camera)))
    };
    let plain = "( format: 2, name: \"C\", type: \"Camera3D\", )";
    assert_eq!(camera(0.05, 4000.0, 75.0), plain);
    let near = camera(0.1, 4000.0, 75.0);
    assert!(near.contains("properties: { \"near\": 0.1, }"), "{near}");
    let more = camera(0.3, 0.7, 60.1);
    assert!(
        more.contains("{ \"far\": 0.7, \"fov\": 60.1, \"near\": 0.3, }"),
        "{more}"
    );

    let node = || Node::new("N", NodeKind::Node3D);
    assert_eq!(
        text(node()),
        plain.replace("C", "N").replace("Namera", "Node")
    );
    // Angles as they were given; a quaternion if there are no such angles.
    let turned = text(node().with_rotation_degrees_3d(vec3(10.0, 725.0, 0.0)));
    assert!(
        turned.contains("{ \"rotation_degrees\": (10.0, 725.0, 0.0), }"),
        "{turned}"
    );
    // Looking almost straight up, the angles that fit it must belong together.
    let up = Quat::from_xyzw(-0.23574068, -0.66665304, 0.6666539, -0.23573902);
    let near = text(node().with_rotation_3d(up));
    assert!(near.contains("{ \"rotation_degrees\": (89.9"), "{near}");
    let long = text(node().with_rotation_3d(up * 2.0));
    assert!(long.contains("{ \"quaternion\": (-0.4714"), "{long}");
    // A 2D place that is left over means nothing.
    let mut tree = SceneTree::new();
    let flat = Node::new("N", NodeKind::Node2D).with_position(vec2(3.0, 4.0));
    let id = tree.add_child(tree.root(), flat);
    let data = tree.node_mut(id).unwrap();
    data.anchor = Some(vec2(1.0, 1.0));
    data.transform.rotation = 1.0;
    data.transform.scale = vec2(2.0, 2.0);
    data.kind = NodeKind::Node3D;
    tree.update_transforms();
    let packed = PackedScene::pack(&tree, id, "").unwrap();
    let expected = NodeDesc {
        format: Some(2),
        name: "N".to_owned(),
        type_name: Some("Node3D".to_owned()),
        ..Default::default()
    };
    assert_eq!(packed.root, expected);
}

fn error(text: &str) -> String {
    let scene = parse_there(text);
    let error = match scene {
        Ok(scene) => scene.instantiate(&mut SceneTree::new()).err(),
        Err(e) => Some(e),
    };
    let error = error.unwrap_or_else(|| panic!("no error: {text}"));
    assert!(matches!(error, SceneError::Parse { .. }), "{error:?}");
    error.to_string()
}

fn parse_there(text: &str) -> Result<PackedScene, SceneError> {
    PackedScene::parse(text, scenes())
}

#[test]
fn errors_name_the_node_and_the_property() {
    let camera = r#"type: "Camera3D", properties"#;
    let cases = [
        (r#"type: "Node3D", properties: {"fov": 3}"#, "fov"),
        (r#"type: "Node3D", properties: {"colour": 3}"#, "colour"),
        (
            r#"type: "Node3D", properties: {"position:x": 3}"#,
            "position:x",
        ),
        (
            r#"type: "Node3D", properties: {"rotation": (0, 1, 0)}"#,
            "rotation",
        ),
        (
            r#"type: "Node3D", properties: {"position": (1, 2)}"#,
            "position",
        ),
        (r#"type: "Node3D", properties: {"position": 1}"#, "position"),
        (
            r#"type: "Node3D", properties: {"quaternion": (1, 2, 3)}"#,
            "quaternion",
        ),
        (
            r#"type: "Node3D", properties: {"quaternion": (0, 0, 0, 1), "rotation_degrees": (0, 0, 0)}"#,
            "'quaternion' and 'rotation_degrees'",
        ),
        (&format!("{camera}: {{\"fov\": \"wide\"}}"), "fov"),
        (&format!("{camera}: {{\"current\": 1}}"), "current"),
        (
            &format!("{camera}: {{\"projection\": \"flat\"}}"),
            "projection",
        ),
        (&format!("{camera}: {{\"keep_aspect\": 1}}"), "keep_aspect"),
        (
            r#"type: "Node2D", properties: {"position": (1, 2, 3)}"#,
            "'properties'",
        ),
        (
            r#"type: "Label", properties: {"text": "a"}"#,
            "'properties'",
        ),
        (r#"type: "Node3D", position: (1, 2)"#, "position"),
        (r#"type: "Node3D", rotation_degrees: 5"#, "rotation_degrees"),
        (r#"type: "Camera3D", scale: (1, 2)"#, "scale"),
        (r#"type: "Camera3D", anchor: (1, 1)"#, "anchor"),
        (r#"instance: "crate_3d.ron", position: (1, 2)"#, "position"),
        (
            r#"instance: "crate_3d.ron", rotation_degrees: 5"#,
            "rotation_degrees",
        ),
        (r#"instance: "crate_3d.ron", scale: (1, 2)"#, "scale"),
        (r#"instance: "crate_3d.ron", anchor: (1, 1)"#, "anchor"),
        (r#"instance: "crate_3d.ron", properties: {"fov": 3}"#, "fov"),
    ];
    for (fields, name) in cases {
        let text = format!("(name: \"Top\", children: [(name: \"Odd\", {fields})])");
        let message = error(&text);
        assert!(message.contains("Odd"), "{message}");
        assert!(message.contains(name), "{message}");
        assert!(!message.contains("newer"), "{message}");
        // The rest is built, and nothing is reported twice.
        let scene = parse_there(&text).unwrap();
        let (node, problems) = scene.instantiate_lenient(&mut SceneTree::new());
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].path, [0]);
        let mut tree = SceneTree::new();
        let id = tree.add_child(tree.root(), node);
        assert_eq!(tree.node(id).unwrap().children().len(), 1);
    }
}

/// An `AnimationPlayer` with a track, as a child of the node that `path` starts
/// at.
fn animated(path: &str) -> String {
    let library = format!(
        r#"library: {{"x": (length: 1, tracks: [(path: "{path}", keys: [(0, 1), (1, 5)])])}}"#
    );
    format!(r#"(name: "P", type: "AnimationPlayer", {library})"#)
}

/// A name that only 3D nodes have is a mistake in a track for another node, as
/// it was before there were 3D nodes.
#[test]
fn tracks_lead_to_nodes_that_have_the_property() {
    let body = r#"(name: "Body", type: "ColorRect", size: (10, 10))"#;
    for property in ["rotation_degrees", "position:z", "scale:x", "size", "fov"] {
        let player = animated(&format!("Body:{property}"));
        let tree = player.replace("Player", "Tree");
        for animated in [player, tree] {
            let text = format!("(name: \"Top\", children: [{body}, {animated}])");
            let message = error(&text);
            let expected = format!("'Body:{property}': a ColorRect has no property '{property}'");
            assert!(message.contains(&expected), "{message}");
            assert!(message.contains("modulate:a"), "{message}");
            // The track stays, so that saving does not lose it.
            let scene = parse_there(&text).unwrap();
            let (node, problems) = scene.instantiate_lenient(&mut SceneTree::new());
            assert_eq!(problems.len(), 1, "{problems:?}");
            assert_eq!(problems[0].path, [1]);
            let mut tree = SceneTree::new();
            let id = tree.add_child(tree.root(), node);
            let again = PackedScene::pack(&tree, id, "").unwrap();
            assert_eq!(again.root.children[1].library.len(), 1);
        }
    }
    let load = |children: &str, player: &str| {
        let text = format!("(name: \"Top\", children: [{children}, {player}])");
        let scene = parse_there(&text).unwrap();
        let (_, problems) = scene.instantiate_lenient(&mut SceneTree::new());
        let strict = scene.instantiate(&mut SceneTree::new());
        assert_eq!(strict.is_ok(), problems.is_empty(), "{problems:?}");
        let problems = problems.into_iter();
        let problems = problems.map(|p| (p.path, p.error.to_string()));
        problems.collect::<Vec<_>>()
    };
    let eye = r#"(name: "Eye", type: "Camera3D", children: [(name: "N", type: "Node3D")])"#;
    // Those that fit, and those that nobody can know here.
    for path in [
        "Eye:fov",
        "Eye/N:position:z",
        "Eye/N/../.:rotation_degrees",
        "Eye:position:x",
        "Later:position:z",
        "../../Above:fov",
        "/root/Body:fov",
    ] {
        assert_eq!(load(eye, &animated(path)), [], "{path}");
    }
    let [(place, message)] = &load(eye, &animated("Eye/N:fov"))[..] else {
        panic!("one problem");
    };
    assert_eq!(place, &[1]);
    assert!(message.contains("a Node3D has no property 'fov'"));
    // Below an instance, and into one: the crate has children of its own.
    let inner = animated("../Lid:fov");
    let instance =
        format!("(name: \"I\", instance: \"crate_3d.ron\", children: [{body}, {inner}])");
    assert_eq!(load(&instance, eye), []);
    let inner = animated("Body:fov");
    let instance = instance.replace(&animated("../Lid:fov"), &inner);
    let problems = load(&format!("{eye}, {instance}"), eye);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].0, [1, 1]);
    // What only stands in for a node may have it.
    for body in [
        r#"(name: "Body", type: "Later3D")"#,
        r#"(name: "Body", instance: "gone.ron")"#,
    ] {
        let text = format!(
            "(name: \"Top\", children: [{body}, {}])",
            animated("Body:fov")
        );
        let scene = parse_there(&text).unwrap();
        let (_, problems) = scene.instantiate_lenient(&mut SceneTree::new());
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].path, [0]);
    }
}

#[test]
fn what_is_unknown_may_be_newer() {
    let hint = "or the scene was made with a newer RGE";
    let odd = r#"properties: {"colour": 3}"#;
    for (fields, name) in [
        (format!("type: \"Node3D\", {odd}"), "colour"),
        ("type: \"Later3D\"".to_owned(), "Later3D"),
    ] {
        let with = error(&format!("(format: 2, name: \"A\", {fields})"));
        assert!(with.contains(hint) && with.contains(name), "{with}");
    }
    // Without a version it is the error that it always was.
    let scene = parse(r#"(name: "A", type: "Later3D")"#);
    let error = scene.instantiate(&mut SceneTree::new()).err().unwrap();
    assert!(matches!(error, SceneError::UnknownType { .. }));

    // One with `properties` stands in as a 3D node.
    let scene = parse(
        r#"(name: "A", type: "Later3D", properties: {"position": (1, 2, 3), "colour": 3},
            children: [(name: "B", type: "Node3D")])"#,
    );
    let mut tree = SceneTree::new();
    let (node, problems) = scene.instantiate_lenient(&mut tree);
    assert_eq!(problems.len(), 1, "{problems:?}");
    let id = tree.add_child(tree.root(), node);
    assert_eq!(tree.node(id).unwrap().kind.class_name(), "Node3D");
    assert_eq!(tree.global_position_3d(id), vec3(1.0, 2.0, 3.0));
}

#[test]
fn newer_files_are_refused() {
    let says = "this scene has format 9; this version of RGE reads up to 8";
    for text in [
        "(format: 9, name: \"A\")",
        "(format: 9, name: \"A\", gravity: 3, children: [(shape: Round((1, 2)), b: {\"x\": [1]})])",
        "/* new */ NodeDesc(name: \"A\", what: Some(\"a\"), format: Some(9))",
    ] {
        let message = error(text);
        assert!(message.contains(says), "{message}");
    }
    // Known fields with new values.
    assert!(error("(format: 9, name: \"A\", position: (1, 2, 3))").contains(says));
    // In the root alone. What else is wrong is said of files that are not newer.
    let child = parse("(name: \"A\", children: [(name: \"B\", format: 9)])");
    load(&child);
    for text in ["(format: 8, gravity: 3)", "(gravity: 3)", "(format: 2"] {
        assert!(!error(text).contains("this scene has"), "{text}");
    }

    let dir = std::env::temp_dir().join(format!("rge_newer_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("new.ron"), "(format: 9, name: \"N\", odd: 1)").unwrap();
    let scene = PackedScene::parse(
        "(name: \"A\", children: [(name: \"B\", instance: \"new.ron\")])",
        &dir,
    );
    let error = scene.unwrap().instantiate(&mut SceneTree::new()).err();
    assert!(error.unwrap().to_string().contains(says));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn scenes_get_the_format_they_need() {
    let format = |text: &str| {
        let text = parse(text).to_ron().unwrap();
        parse(&text).root.format
    };
    assert_eq!(format("(name: \"A\")"), None);
    assert_eq!(format("(name: \"A\", format: 1)"), Some(1));
    assert_eq!(format("(name: \"A\", format: 2)"), Some(2));
    let child = "(name: \"A\", children: [(name: \"B\", type: \"Node3D\")])";
    assert_eq!(format(child), Some(2));
    assert_eq!(
        format(&child.replace("(name: \"A\"", "(format: 1")),
        Some(2)
    );
    let instance = "(name: \"A\", instance: \"b.ron\", properties: {\"scale\": (1, 1, 2)})";
    assert_eq!(format(instance), Some(2));
    assert_eq!(format("(name: \"A\", instance: \"b.ron\")"), None);

    // What can be read is what the tables have.
    let since = node_types_3d()
        .iter()
        .flat_map(|t| t.properties.iter().map(|p| p.since).chain([t.since]))
        .chain(
            resource_types_3d()
                .iter()
                .flat_map(|t| t.properties.iter().map(|p| p.since).chain([t.since])),
        )
        .max()
        .unwrap();
    parse(&format!("(format: {since})"));
    assert!(PackedScene::parse(&format!("(format: {})", since + 1), "").is_err());

    let values = &mixed().root.children[1].properties;
    assert_eq!(values["size"], PropertyValue::Int(40));
    assert_eq!(values["position"], PropertyValue::Vec3((0.0, 50.0, 0.0)));
}

/// The animation in the scene moves its 3D nodes.
#[test]
fn the_shared_scene_plays() {
    let (mut tree, id) = load(&mixed());
    let get = |path: &str| tree.get_node_from(id, path).expect(path);
    let (crate_, bar) = (get("Crate"), get("Player/Bar"));
    // The animation starts in the first frame.
    tree.process_step(0.1);
    tree.process_step(0.5);
    let place = tree.transform_3d(crate_).unwrap();
    let height = vec3(3.0, 0.5, 0.0);
    assert!(place.position.abs_diff_eq(height, 1e-5), "{place:?}");
    let degrees = tree.rotation_degrees_3d(crate_);
    assert!(degrees.abs_diff_eq(vec3(0.0, 90.0, 0.0), 1e-3), "{degrees}");
    let NodeKind::ColorRect { color, .. } = tree.node(bar).unwrap().kind else {
        panic!("not a ColorRect");
    };
    assert!((color.a - 0.75).abs() < 1e-5, "{color:?}");
}

// ---------------------------------------------------------------------------
// Meshes, materials, lights
// ---------------------------------------------------------------------------

/// A folder with a picture in it, for one test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("rge_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let folder = Self(dir);
        folder.picture("wood.png");
        folder
    }

    fn picture(&self, name: &str) {
        let image = rge_core::Image {
            width: 1,
            height: 1,
            rgba: vec![200, 150, 100, 255],
        };
        image.save_png(self.0.join(name)).unwrap();
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.0.join(name), text).unwrap();
    }

    fn parse(&self, text: &str) -> PackedScene {
        PackedScene::parse(text, &self.0).unwrap_or_else(|e| panic!("{e}: {text}"))
    }

    fn load(&self, name: &str, tree: &mut SceneTree) -> NodeId {
        let root = tree.root();
        tree.load_scene(root, self.0.join(name))
            .unwrap_or_else(|e| panic!("{e}"))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const ROOM: &str = r##"(
    format: 3,
    name: "Room", type: "Node3D",
    resources: {
        "wood": {"type": "StandardMaterial3D", "albedo_color": "#aa7744", "albedo_texture": "wood.png"},
        "crate": {"type": "BoxMesh", "size": (1, 1, 1), "material": "#wood"},
    },
    children: [
        (name: "Crate", type: "MeshInstance3D", properties: {"mesh": "#crate", "position": (0, 0.5, 0)}),
        (name: "Floor", type: "MeshInstance3D", properties: {
            "mesh": {"type": "PlaneMesh", "size": (20, 20)},
            "material_override": {"type": "StandardMaterial3D", "albedo_color": "#667755"},
        }),
        (name: "Sun", type: "DirectionalLight3D", properties: {"rotation_degrees": (-50, 30, 0)}),
        (name: "World", type: "WorldEnvironment", properties: {
            "ambient_light_source": "color", "ambient_light_color": "#404850"},
         children: [(name: "Below", type: "MeshInstance3D", properties: {"position": (1, 2, 3)})]),
    ],
)"##;

fn material_text(tree: &SceneTree, id: Material3DId) -> String {
    let Some(material) = tree.materials_3d.get(id) else {
        return "none".to_owned();
    };
    let albedo = tree.textures.path_of(material.albedo_texture);
    let normal = tree.textures.path_of(material.normal_texture);
    let mut material = material.clone();
    material.albedo_texture = TextureId::WHITE;
    material.normal_texture = TextureId::WHITE;
    format!("{material:?} {albedo:?} {normal:?}")
}

/// What every node below `id` is and shows, by path. The ids of meshes and
/// materials are numbered in the order in which they come.
fn shown(tree: &SceneTree, id: NodeId) -> Vec<String> {
    let (mut meshes, mut materials) = (vec![MeshId::NONE], vec![Material3DId::NONE]);
    fn number<T: PartialEq + Copy>(known: &mut Vec<T>, id: T) -> usize {
        known.iter().position(|k| *k == id).unwrap_or_else(|| {
            known.push(id);
            known.len() - 1
        })
    }
    let mut out = Vec::new();
    for (path, local, global, kind) in places(tree, id) {
        let NodeKind::MeshInstance3D(m) = kind else {
            out.push(format!("{path} {local:?} {kind:?}"));
            continue;
        };
        let mut mesh = tree.meshes.get(m.mesh).cloned();
        let own = match &mut mesh {
            Some(Mesh::Box(m)) => std::mem::take(&mut m.material),
            Some(Mesh::Sphere(m)) => std::mem::take(&mut m.material),
            Some(Mesh::Plane(m)) => std::mem::take(&mut m.material),
            Some(Mesh::Cylinder(m)) => std::mem::take(&mut m.material),
            Some(Mesh::Capsule(m)) => std::mem::take(&mut m.material),
            _ => Material3DId::NONE,
        };
        let number_of_mesh = number(&mut meshes, m.mesh);
        let [own, over] = [own, m.material_override].map(|id| {
            let number = number(&mut materials, id);
            format!("{number} {}", material_text(tree, id))
        });
        let place = (local, global.position);
        out.push(format!(
            "{path} {place:?} {number_of_mesh} {mesh:?} own {own} over {over}"
        ));
    }
    let mut stack = vec![id];
    while let Some(id) = stack.pop() {
        out.extend(tree.environment(id).map(|e| format!("{e:?}")));
        stack.extend(tree.node(id).unwrap().children());
    }
    out
}

fn mesh_of(tree: &SceneTree, path: &str) -> MeshId {
    let id = tree.get_node(path).unwrap_or_else(|| panic!("{path}"));
    tree.mesh_instance_3d(id).unwrap().mesh
}

fn override_of(tree: &SceneTree, path: &str) -> Material3DId {
    let id = tree.get_node(path).unwrap_or_else(|| panic!("{path}"));
    tree.mesh_instance_3d(id).unwrap().material_override
}

/// The material of a box or a plane.
fn material_in(tree: &SceneTree, mesh: MeshId) -> Material3DId {
    match tree.meshes.get(mesh) {
        Some(Mesh::Box(m)) => m.material,
        Some(Mesh::Plane(m)) => m.material,
        other => panic!("{other:?}"),
    }
}

#[test]
fn meshes_and_materials_survive_saving() {
    let folder = Folder::new("room");
    let scene = folder.parse(ROOM);
    let (tree, id) = load(&scene);
    let mesh = mesh_of(&tree, "Room/Crate");
    let wood = tree.materials_3d.get(material_in(&tree, mesh)).unwrap();
    assert_eq!(wood.albedo_color, Color::hex(0xaa7744));
    assert_eq!(
        tree.textures.path_of(wood.albedo_texture),
        Some(&*folder.0.join("wood.png"))
    );
    let Some(Mesh::Plane(floor)) = tree.meshes.get(mesh_of(&tree, "Room/Floor")) else {
        panic!("no plane");
    };
    assert_eq!(floor.size, vec2(20.0, 20.0));
    // A `WorldEnvironment` has no place that its children go along with.
    let below = tree.get_node("Room/World/Below").unwrap();
    assert_eq!(tree.global_position_3d(below), vec3(1.0, 2.0, 3.0));

    let packed = PackedScene::pack(&tree, id, &folder.0).unwrap();
    let text = packed.to_ron().unwrap();
    for expected in [
        "format: 3",
        "\"wood\": {",
        "\"albedo_texture\": \"wood.png\"",
        "\"material\": \"#wood\"",
        "\"mesh\": \"#crate\"",
        "\"albedo_color\": \"#667755\"",
        "\"ambient_light_color\": \"#404850\"",
    ] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
    // The size is the default, and what one node uses has no name.
    assert!(!text.contains("(1.0, 1.0, 1.0)"), "{text}");
    assert_eq!(packed.root.resources.len(), 2);
    for text in [text.clone(), scene.to_ron().unwrap()] {
        let again = folder.parse(&text);
        let (new_tree, new_id) = load(&again);
        assert_eq!(shown(&tree, id), shown(&new_tree, new_id));
    }
    let (new_tree, new_id) = load(&folder.parse(&text));
    let again = PackedScene::pack(&new_tree, new_id, &folder.0).unwrap();
    assert_eq!(again.to_ron().unwrap(), text);
}

/// Each property of each type: the default of the table is that of a new one,
/// and another value is saved and loaded.
#[test]
fn every_property_of_a_resource_is_saved() {
    let folder = Folder::new("every");
    let scene = |fields: &str, of| {
        let property = match of {
            ResourceKind3D::Mesh => "mesh",
            _ => "material_override",
        };
        folder.parse(&format!(
            "(name: \"M\", type: \"MeshInstance3D\", properties: {{\"{property}\": {{{fields}}}}})"
        ))
    };
    for t in resource_types_3d() {
        let plain = scene(&format!("\"type\": \"{}\"", t.name), t.of);
        let (plain_tree, plain_id) = load(&plain);
        let plain = shown(&plain_tree, plain_id);
        for p in t.properties {
            let other: Vec<String> = match p.kind {
                Property3DKind::Bool => vec![(p.default != "true").to_string()],
                Property3DKind::Float { min, max, .. } => vec![min.to_string(), max.to_string()],
                Property3DKind::Int { min, max } => vec![min.to_string(), max.to_string()],
                Property3DKind::Vec2 { .. } => vec!["(0.25, 0.1)".into()],
                Property3DKind::Vec3 { .. } => vec!["(0.25, 0.1, -3)".into()],
                Property3DKind::Color => vec!["(0.45, 0.1, 0.9)".into(), "\"#01020304\"".into()],
                Property3DKind::Enum(names) => names.iter().map(|n| format!("\"{n}\"")).collect(),
                Property3DKind::Texture => vec!["\"wood.png\"".into()],
                Property3DKind::Resource(_) => {
                    vec!["{\"type\": \"StandardMaterial3D\", \"uv1_scale\": (3, 2, 1)}".into()]
                }
                other => panic!("{other:?} is not tested"),
            };
            for value in other.iter().map(|v| &**v).chain([p.default]) {
                if value.is_empty() {
                    continue;
                }
                let text = format!("\"type\": \"{}\", \"{}\": {value}", t.name, p.name);
                let (tree, id) = load(&scene(&text, t.of));
                assert_eq!(
                    shown(&tree, id) == plain,
                    value == p.default,
                    "{} {}: {value}",
                    t.name,
                    p.name
                );
                let packed = PackedScene::pack(&tree, id, &folder.0).unwrap();
                let saved = packed.to_ron().unwrap();
                assert_eq!(
                    saved.contains(&format!("\"{}\"", p.name)),
                    value != p.default
                );
                let (again, new) = load(&folder.parse(&saved));
                assert_eq!(shown(&tree, id), shown(&again, new), "{saved}");
            }
        }
    }
}

/// The same for the settings of a `WorldEnvironment`, down to both ends of the
/// range of each number.
#[test]
fn every_property_of_an_environment_is_saved() {
    let environment = |tree: &SceneTree, id| tree.environment(id).cloned().expect("it is one");
    let of = |fields: &str| {
        let text = format!("(type: \"WorldEnvironment\", properties: {{{fields}}})");
        load(&parse(&text))
    };
    let t = node_type_3d("WorldEnvironment").unwrap();
    for p in t.properties {
        let other: Vec<String> = match p.kind {
            Property3DKind::Float { min, max, .. } => vec![min.to_string(), max.to_string()],
            Property3DKind::Color => vec!["(0.45, 0.1, 0.9)".into()],
            Property3DKind::Enum(names) => names.iter().map(|n| format!("\"{n}\"")).collect(),
            other => panic!("{other:?} is not tested"),
        };
        for value in other.iter().map(|v| &**v).chain([p.default]) {
            let (tree, id) = of(&format!("\"{}\": {value}", p.name));
            let loaded = environment(&tree, id);
            let what = format!("{}: {value}", p.name);
            let is_default = loaded == Environment::default();
            let is_same = match (value.parse::<f32>(), p.default.parse::<f32>()) {
                (Ok(a), Ok(b)) => a == b,
                _ => value == p.default,
            };
            assert_eq!(is_default, is_same, "{what}");
            let saved = PackedScene::pack(&tree, id, "").unwrap().to_ron().unwrap();
            assert_eq!(saved.contains(p.name), !is_default, "{saved}");
            assert!(saved.contains("format: 3"), "{saved}");
            let (again, id) = load(&parse(&saved));
            assert_eq!(environment(&again, id), loaded, "{saved}");
        }
    }
    let (tree, id) = of("\"tonemap_mode\": \"agx\", \"tonemap_exposure\": 1.5");
    let e = environment(&tree, id);
    assert_eq!((e.tonemap_mode, e.tonemap_exposure), (ToneMapper::Agx, 1.5));
    // Both ends count as they are.
    let white = "\"tonemap_mode\": \"reinhardt\", \"tonemap_white\": 1000";
    let (tree, id) = of(&format!("{white}, \"tonemap_exposure\": 1000"));
    let tonemap = RenderTonemap::new(&environment(&tree, id));
    assert_eq!((tonemap.exposure, tonemap.params[0]), (1000.0, 1e6));
    let message = error("(type: \"WorldEnvironment\", properties: {\"tonemap_mode\": \"soft\"})");
    let names = "\"linear\" or \"reinhardt\" or \"filmic\" or \"aces\" or \"agx\"";
    assert!(message.contains(names), "{message}");
}

#[test]
fn errors_say_what_is_wrong_with_a_resource() {
    let hint = "or the scene was made with a newer RGE";
    let material = r#"{"type": "StandardMaterial3D"}"#;
    let mesh = |value: &str| format!("\"mesh\": {value}");
    let cases = [
        (
            mesh("\"wood\""),
            "'mesh': write \"#name\" or {\"type\": ...}",
            false,
        ),
        (mesh("\"crate.glb#Mesh\""), "'mesh': write \"#name\"", false),
        (mesh("3"), "'mesh': write \"#name\"", false),
        (
            mesh("\"#Wood\""),
            "'mesh': there is no \"Wood\" in the 'resources'",
            false,
        ),
        (mesh("\"#\""), "'mesh': there is no \"\"", false),
        (mesh("{}"), "'mesh': it needs a \"type\"", false),
        (mesh("{\"type\": 3}"), "'mesh': it needs a \"type\"", false),
        (
            mesh("{\"type\": \"Cube\"}"),
            "'mesh': unknown type 'Cube'",
            true,
        ),
        (
            mesh(material),
            "'mesh': a StandardMaterial3D is no mesh",
            false,
        ),
        (mesh("\"#wood\""), "'mesh': '#wood' is no mesh", false),
        (
            "\"material_override\": {\"type\": \"BoxMesh\"}".into(),
            "'material_override': a BoxMesh is no material",
            false,
        ),
        (
            "\"material_override\": \"#crate\"".into(),
            "'material_override': '#crate' is no material",
            false,
        ),
        (
            mesh("{\"type\": \"BoxMesh\", \"radius\": 3}"),
            "'mesh': a BoxMesh has no property 'radius'",
            true,
        ),
        (
            mesh("{\"type\": \"BoxMesh\", \"size\": 3}"),
            "'mesh': 'size' takes three numbers",
            false,
        ),
        (
            mesh("{\"type\": \"SphereMesh\", \"rings\": 3.5}"),
            "'mesh': 'rings' takes a whole number",
            false,
        ),
        (
            mesh("{\"type\": \"PlaneMesh\", \"orientation\": \"up\"}"),
            "'mesh': 'orientation' takes \"face_x\" or",
            false,
        ),
        (
            mesh("{\"type\": \"PlaneMesh\", \"size\": {\"x\": 3}}"),
            "'mesh': 'size' does not take a map",
            false,
        ),
        (
            mesh("{\"type\": \"BoxMesh\", \"material\": \"#crate\"}"),
            "'mesh': 'material': '#crate' is no material",
            false,
        ),
        (
            mesh(
                "{\"type\": \"BoxMesh\", \"material\": {\"type\": \"StandardMaterial3D\", \"albedo_color\": \"red\"}}",
            ),
            "'mesh': 'material': 'albedo_color' takes a color such as",
            false,
        ),
        (
            mesh(
                "{\"type\": \"BoxMesh\", \"material\": {\"type\": \"StandardMaterial3D\", \"albedo_texture\": 3}}",
            ),
            "'mesh': 'material': 'albedo_texture': write the path",
            false,
        ),
        (
            mesh("\"#odd\""),
            "'mesh': '#odd': a BoxMesh has no property 'colour'",
            true,
        ),
        (
            "\"position\": {\"type\": \"BoxMesh\"}".into(),
            "'position' does not take a map",
            false,
        ),
        (
            "\"meshes\": {\"type\": \"BoxMesh\"}".into(),
            "no property 'meshes'",
            true,
        ),
    ];
    let resources = r#""wood": {"type": "StandardMaterial3D"}, "crate": {"type": "BoxMesh"},
        "odd": {"type": "BoxMesh", "colour": 3}"#;
    for (property, says, may_be_newer) in cases {
        for format in ["", "format: 3, "] {
            let text = format!(
                "({format}name: \"Top\", resources: {{{resources}}}, children: [
                    (name: \"Odd\", type: \"MeshInstance3D\", properties: {{{property}, \"scale\": (1, 1, 2)}})])"
            );
            let message = error(&text);
            assert!(message.starts_with("Odd: "), "{message}");
            assert!(message.contains(says), "{message}");
            let is_newer = may_be_newer && !format.is_empty();
            assert_eq!(message.contains(hint), is_newer, "{message}");
            // The node stays, with all else that it has.
            let scene = parse_there(&text).unwrap();
            let mut tree = SceneTree::new();
            let (node, problems) = scene.instantiate_lenient(&mut tree);
            assert_eq!(problems.len(), 1, "{problems:?}");
            assert_eq!(problems[0].path, [0]);
            tree.add_child(tree.root(), node);
            let odd = tree.get_node("Top/Odd").unwrap();
            assert_eq!(tree.transform_3d(odd).unwrap().scale.z, 2.0);
            assert_eq!(override_of(&tree, "Top/Odd"), Material3DId::NONE);
        }
    }

    // A picture that is not there, told once for all who use it.
    let user = |i| {
        format!(
            "(name: \"N{i}\", type: \"MeshInstance3D\", properties: {{\"material_override\": \"#wood\"}})"
        )
    };
    let scene = parse(&format!(
        "(name: \"Top\", resources: {{\"wood\": {{\"type\": \"StandardMaterial3D\", \"albedo_texture\": \"gone.png\", \"albedo_color\": \"#ff0000\"}}}},
          children: [{}, {}])",
        user(0),
        user(1)
    ));
    let strict = scene.instantiate(&mut SceneTree::new()).err().unwrap();
    assert!(matches!(strict, SceneError::Asset { .. }), "{strict}");
    let mut tree = SceneTree::new();
    let (node, problems) = scene.instantiate_lenient(&mut tree);
    assert_eq!(problems.len(), 1, "{problems:?}");
    tree.add_child(tree.root(), node);
    let wood = override_of(&tree, "Top/N1");
    assert_eq!(wood, override_of(&tree, "Top/N0"));
    let wood = tree.materials_3d.get(wood).unwrap();
    assert_eq!(wood.albedo_color, Color::RED);

    for (text, says) in [
        (
            "(name: \"Odd\", resources: {\"a/b\": {\"type\": \"BoxMesh\"}})",
            "'a/b' cannot be a name",
        ),
        (
            "(name: \"Odd\", resources: {\"\": {\"type\": \"BoxMesh\"}})",
            "'' cannot be a name",
        ),
        (
            "(name: \"Top\", children: [(name: \"Odd\", resources: {\"a\": {\"type\": \"BoxMesh\"}})])",
            "'resources' belong into the root",
        ),
        (
            "(name: \"Odd\", type: \"WorldEnvironment\", position: (1, 2))",
            "a WorldEnvironment cannot use 'position': it has no place",
        ),
        (
            "(name: \"Odd\", type: \"WorldEnvironment\", properties: {\"position\": (1, 2, 3)})",
            "a WorldEnvironment has no property 'position'",
        ),
        (
            "(name: \"Odd\", type: \"Node2D\", properties: {\"mesh\": \"#a\"})",
            "'properties' are for 3D nodes",
        ),
    ] {
        let message = error(text);
        assert!(message.starts_with("Odd: "), "{message}");
        assert!(message.contains(says), "{message}");
    }
}

/// Names that go round in a circle are wrong like others, and no way without an
/// end.
#[test]
fn a_mesh_that_names_itself_is_refused() {
    let scene = |resources: &str| {
        parse(&format!(
            "(format: 3, name: \"Top\", type: \"Node3D\", resources: {{{resources}}}, children: [
                (name: \"Odd\", type: \"MeshInstance3D\", properties: {{\"mesh\": \"#a\"}})])"
        ))
    };
    for (resources, says) in [
        (
            r##""a": {"type": "BoxMesh", "material": "#a"}"##,
            "Odd: 'mesh': '#a': 'material': '#a' is no material",
        ),
        (
            r##""a": {"type": "BoxMesh", "material": "#b"},
                "b": {"type": "SphereMesh", "material": "#a"}"##,
            "Odd: 'mesh': '#a': 'material': '#b' is no material",
        ),
    ] {
        let scene = scene(resources);
        let strict = scene.instantiate(&mut SceneTree::new()).err().unwrap();
        assert_eq!(strict.to_string(), says);
        let mut tree = SceneTree::new();
        let (node, problems) = scene.instantiate_lenient(&mut tree);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].error.to_string(), says);
        // The mesh is there, with the default material.
        tree.add_child(tree.root(), node);
        let mesh = mesh_of(&tree, "Top/Odd");
        assert!(tree.meshes.get(mesh).is_some());
        assert_eq!(material_in(&tree, mesh), Material3DId::NONE);
    }
}

/// Each node that has no mesh because of it says why.
#[test]
fn an_entry_that_cannot_be_made_is_told_for_each_node() {
    let node = |name: &str| {
        format!("(name: \"{name}\", type: \"MeshInstance3D\", properties: {{\"mesh\": \"#c\"}})")
    };
    for (entry, says) in [
        ("{\"type\": \"BoxMash\"}", "unknown type 'BoxMash'"),
        ("{\"size\": (1, 1, 1)}", "it needs a \"type\""),
    ] {
        let scene = parse(&format!(
            "(name: \"Top\", resources: {{\"c\": {entry}}}, children: [{}, {}])",
            node("A"),
            node("B")
        ));
        let (_, problems) = scene.instantiate_lenient(&mut SceneTree::new());
        assert_eq!(problems.len(), 2, "{problems:?}");
        for (i, (problem, name)) in problems.iter().zip(["A", "B"]).enumerate() {
            assert_eq!(problem.path, [i]);
            let message = problem.error.to_string();
            let start = format!("{name}: 'mesh': '#c': {says}");
            assert!(message.starts_with(&start), "{message}");
        }
    }
}

#[test]
fn scenes_with_meshes_need_format_3() {
    let format = |text: &str| parse(&parse(text).to_ron().unwrap()).root.format;
    for (text, expected) in [
        ("(type: \"MeshInstance3D\")", Some(3)),
        ("(children: [(type: \"DirectionalLight3D\")])", Some(3)),
        ("(type: \"WorldEnvironment\")", Some(3)),
        ("(resources: {\"a\": {\"type\": \"BoxMesh\"}})", Some(3)),
        ("(resources: {\"a\": {}})", Some(3)),
        (
            "(instance: \"b.ron\", properties: {\"mesh\": \"#a\"})",
            Some(3),
        ),
        (
            "(instance: \"b.ron\", properties: {\"scale\": (1, 1, 2)})",
            Some(2),
        ),
        ("(type: \"Camera3D\")", Some(2)),
        ("(type: \"Label\", text: \"a\")", None),
    ] {
        assert_eq!(format(text), expected, "{text}");
    }
    // What needs no more is written as it always was.
    let (tree, id) = load(&mixed());
    let text = PackedScene::pack(&tree, id, scenes()).unwrap().to_ron();
    let text = text.unwrap();
    assert!(text.starts_with("(\n    format: 2,\n    name:"), "{text}");
    let same = PackedScene::parse(&text, scenes()).unwrap();
    assert_eq!(same.to_ron().unwrap(), text);
}

#[test]
fn scenes_with_lamps_or_shiny_materials_need_format_4() {
    let format = |text: &str| parse(&parse(text).to_ron().unwrap()).root.format;
    for (text, expected) in [
        ("(type: \"OmniLight3D\")", Some(4)),
        ("(type: \"SpotLight3D\")", Some(4)),
        ("(children: [(type: \"OmniLight3D\")])", Some(4)),
        (
            "(type: \"DirectionalLight3D\", properties: {\"light_specular\": 0.5})",
            Some(4),
        ),
        (
            "(type: \"DirectionalLight3D\", properties: {\"light_energy\": 2})",
            Some(3),
        ),
        (
            "(instance: \"b.ron\", properties: {\"light_specular\": 0.5})",
            Some(4),
        ),
        (
            "(instance: \"b.ron\", properties: {\"omni_range\": 10})",
            Some(4),
        ),
        (
            "(instance: \"b.ron\", properties: {\"spot_angle\": 30})",
            Some(4),
        ),
        (
            "(instance: \"b.ron\", properties: {\"light_color\": \"#ffffff\"})",
            Some(3),
        ),
        (
            "(resources: {\"m\": {\"type\": \"StandardMaterial3D\", \"metallic\": 1}})",
            Some(4),
        ),
        (
            "(resources: {\"m\": {\"type\": \"StandardMaterial3D\", \"metallic_specular\": 0.2}})",
            Some(4),
        ),
        (
            "(resources: {\"m\": {\"type\": \"StandardMaterial3D\", \"roughness\": 0.3}})",
            Some(4),
        ),
        (
            "(resources: {\"m\": {\"type\": \"StandardMaterial3D\", \"emission_enabled\": true}})",
            Some(4),
        ),
        (
            "(resources: {\"m\": {\"type\": \"StandardMaterial3D\", \"emission\": \"#ff0000\"}})",
            Some(4),
        ),
        (
            "(resources: {\"m\": {\"type\": \"StandardMaterial3D\", \"emission_energy_multiplier\": 2}})",
            Some(4),
        ),
        (
            "(resources: {\"c\": {\"type\": \"BoxMesh\", \"material\": \
             {\"type\": \"StandardMaterial3D\", \"metallic\": 0.5}}})",
            Some(4),
        ),
        (
            "(type: \"MeshInstance3D\", properties: {\"material_override\": \
             {\"type\": \"StandardMaterial3D\", \"roughness\": 0.2}})",
            Some(4),
        ),
        (
            "(type: \"MeshInstance3D\", properties: {\"mesh\": {\"type\": \"BoxMesh\", \
             \"material\": {\"type\": \"StandardMaterial3D\", \"emission_enabled\": true}}})",
            Some(4),
        ),
        (
            "(resources: {\"m\": {\"type\": \"StandardMaterial3D\", \"albedo_color\": \"#ff0000\"}})",
            Some(3),
        ),
        (
            "(type: \"MeshInstance3D\", properties: {\"material_override\": \
             {\"type\": \"StandardMaterial3D\", \"albedo_color\": \"#ff0000\"}})",
            Some(3),
        ),
        (
            "(children: [(name: \"Sun\", type: \"DirectionalLight3D\"), (type: \"AnimationPlayer\", \
             library: {\"a\": (length: 1, tracks: [(path: \"Sun:light_specular\", \
             keys: [(0, 0), (1, 1)])])})])",
            Some(4),
        ),
        (
            "(children: [(name: \"Sun\", type: \"DirectionalLight3D\"), (type: \"AnimationPlayer\", \
             library: {\"a\": (length: 1, tracks: [(path: \"Sun:light_energy\", \
             keys: [(0, 0), (1, 1)])])})])",
            Some(3),
        ),
        // Not a mesh or material.
        (
            "(type: \"Node3D\", properties: {\"custom\": {\"a\": 1}})",
            Some(2),
        ),
    ] {
        assert_eq!(format(text), expected, "{text}");
    }
    // A format-3 scene without any of the new properties stays format 3 byte for byte.
    let folder = Folder::new("format3");
    let parsed = folder.parse(ROOM);
    let (tree, id) = load(&parsed);
    let packed = PackedScene::pack(&tree, id, &folder.0).unwrap();
    let saved = packed.to_ron().unwrap();
    assert!(saved.starts_with("(\n    format: 3,\n"), "{saved}");
    assert_eq!(folder.parse(&saved).to_ron().unwrap(), saved);
}

#[test]
fn every_property_of_a_node_is_saved() {
    for type_name in [
        "DirectionalLight3D",
        "OmniLight3D",
        "SpotLight3D",
        "MeshInstance3D",
        "StaticBody3D",
        "RigidBody3D",
        "CharacterBody3D",
    ] {
        let t = node_type_3d(type_name).unwrap();
        let plain = load(&parse(&format!("(type: \"{type_name}\")")));
        let read_kind = |(tree, id): &(SceneTree, NodeId)| tree.node(*id).unwrap().kind.clone();
        let plain_kind = read_kind(&plain);
        for p in t
            .properties
            .iter()
            .filter(|p| p.in_files && p.section != "Transform")
        {
            let other: Vec<String> = match p.kind {
                Property3DKind::Bool => {
                    vec![if p.default == "true" { "false" } else { "true" }.into()]
                }
                Property3DKind::Float { min, max, .. } => vec![min.to_string(), max.to_string()],
                Property3DKind::Color => vec!["(0.45, 0.1, 0.9)".into()],
                Property3DKind::Enum(names) => names
                    .iter()
                    .map(|n| format!("\"{n}\""))
                    .filter(|quoted| quoted != p.default)
                    .collect(),
                Property3DKind::Resource(_) => continue,
                Property3DKind::Int { min, max } => vec![min.to_string(), max.to_string()],
                Property3DKind::Vec3 { .. } => vec!["(0.25, -2, 3)".into()],
                other => panic!("{other:?} is not tested"),
            };
            for value in other.iter().map(|v| &**v).chain([p.default]) {
                let text = format!(
                    "(type: \"{type_name}\", properties: {{\"{}\": {value}}})",
                    p.name
                );
                let (tree, id) = load(&parse(&text));
                let loaded = read_kind(&(tree, id));
                let is_default = loaded == plain_kind;
                let is_same = match (value.parse::<f32>(), p.default.parse::<f32>()) {
                    (Ok(a), Ok(b)) => a == b,
                    _ => value == p.default,
                };
                assert_eq!(is_default, is_same, "{type_name} {}: {value}", p.name);
                let (tree, id) = load(&parse(&text));
                let saved = PackedScene::pack(&tree, id, "").unwrap().to_ron().unwrap();
                assert_eq!(saved.contains(p.name), !is_default, "{saved}");
                let expected_format = if is_default {
                    t.since
                } else {
                    t.since.max(p.since)
                };
                assert!(
                    saved.contains(&format!("format: {expected_format}")),
                    "{type_name} {}: {saved}",
                    p.name
                );
                let again = load(&parse(&saved));
                assert_eq!(read_kind(&again), loaded, "{saved}");
            }
        }
    }
}

#[test]
fn scenes_with_shadows_need_format_5_and_others_stay_as_before() {
    let format = |text: &str| parse(&parse(text).to_ron().unwrap()).root.format;
    for (text, expected) in [
        (
            "(type: \"DirectionalLight3D\", properties: {\"shadow_enabled\": true})",
            Some(5),
        ),
        (
            "(type: \"DirectionalLight3D\", properties: {\"directional_shadow_mode\": \"orthogonal\"})",
            Some(5),
        ),
        (
            "(type: \"DirectionalLight3D\", properties: {\"directional_shadow_max_distance\": 50})",
            Some(5),
        ),
        (
            "(type: \"OmniLight3D\", properties: {\"shadow_bias\": 0.2})",
            Some(5),
        ),
        (
            "(type: \"SpotLight3D\", properties: {\"shadow_blur\": 2})",
            Some(5),
        ),
        (
            "(type: \"MeshInstance3D\", properties: {\"cast_shadow\": \"double_sided\"})",
            Some(5),
        ),
        (
            "(instance: \"b.ron\", properties: {\"cast_shadow\": \"off\"})",
            Some(5),
        ),
        (
            "(instance: \"b.ron\", properties: {\"shadow_opacity\": 0.5})",
            Some(5),
        ),
        (
            "(children: [(name: \"Sun\", type: \"DirectionalLight3D\"), (type: \"AnimationPlayer\", \
             library: {\"a\": (length: 1, tracks: [(path: \"Sun:shadow_opacity\", \
             keys: [(0, 1), (1, 0)])])})])",
            Some(5),
        ),
        (
            "(children: [(name: \"Sun\", type: \"DirectionalLight3D\"), (type: \"AnimationPlayer\", \
             library: {\"a\": (length: 1, tracks: [(path: \"Sun:directional_shadow_max_distance\", \
             keys: [(0, 50), (1, 100)])])})])",
            Some(5),
        ),
        // Without shadow properties, format 4 stays format 4.
        (
            "(type: \"OmniLight3D\", properties: {\"omni_range\": 10})",
            Some(4),
        ),
        (
            "(type: \"SpotLight3D\", properties: {\"spot_angle\": 30})",
            Some(4),
        ),
        (
            "(type: \"DirectionalLight3D\", properties: {\"light_specular\": 0.5})",
            Some(4),
        ),
        // Format 3 stays format 3.
        ("(type: \"MeshInstance3D\")", Some(3)),
    ] {
        assert_eq!(format(text), expected, "{text}");
    }
    // Packing a format-4 scene with default shadow fields keeps format 4 byte for byte.
    let lamp_scene = parse(
        "(format: 4, name: \"Root\", children: [\
         (name: \"Omni\", type: \"OmniLight3D\", properties: {\"omni_range\": 12}), \
         (name: \"Spot\", type: \"SpotLight3D\", properties: {\"spot_angle\": 30})\
         ])",
    );
    let (tree, id) = load(&lamp_scene);
    let saved = PackedScene::pack(&tree, id, "").unwrap().to_ron().unwrap();
    assert!(saved.starts_with("(\n    format: 4,\n"), "{saved}");
    assert!(!saved.contains("shadow"), "{saved}");
    assert_eq!(parse(&saved).to_ron().unwrap(), saved);
}

#[test]
fn dependencies_are_found_inside_resources() {
    let text = r##"(name: "A", resources: {
            "wood": {"type": "StandardMaterial3D", "albedo_texture": "wood.png"},
            "crate": {"type": "BoxMesh", "material": {"type": "StandardMaterial3D", "albedo_texture": "in/crate.png"}},
        }, children: [
            (name: "B", type: "MeshInstance3D", properties: {
                "mesh": {"type": "BoxMesh", "material": {"type": "StandardMaterial3D", "albedo_texture": "b.png"}},
                "material_override": {"type": "StandardMaterial3D", "albedo_texture": "c.png", "shading_mode": "unshaded"},
            }),
            (name: "C", instance: "gone.ron", properties: {
                "material_override": {"type": "StandardMaterial3D", "albedo_texture": "d.png"},
            }),
        ])"##;
    let found = PackedScene::parse(text, "base").unwrap().dependencies();
    let files = [
        "b.png",
        "c.png",
        "d.png",
        "gone.ron",
        "in/crate.png",
        "wood.png",
    ];
    assert_eq!(found, files.map(|f| Path::new("base").join(f)));
}

const ENEMY: &str = r##"(format: 3, name: "Enemy", type: "Node3D",
    resources: {"red": {"type": "StandardMaterial3D", "albedo_color": "#ff0000"}},
    children: [
        (name: "Body", type: "MeshInstance3D", properties: {"mesh": {"type": "BoxMesh", "material": "#red"}}),
        (name: "Head", type: "MeshInstance3D", properties: {"mesh": {"type": "BoxMesh", "material": "#red"}}),
    ])"##;

#[test]
fn instances_of_a_file_share_their_resources() {
    let folder = Folder::new("share");
    folder.write("enemy.ron", ENEMY);
    folder.write("copy.ron", ENEMY);
    let mut tree = SceneTree::new();
    let enemy = |tree: &mut SceneTree, file: &str, name: &str| {
        let id = folder.load(file, tree);
        tree.node_mut(id).unwrap().name = name.to_owned();
        let path = |part: &str| format!("{name}/{part}");
        let [body, head] = ["Body", "Head"].map(|p| mesh_of(tree, &path(p)));
        // Two places of one file with the same text are two meshes, with one
        // material.
        assert_ne!(body, head);
        assert_eq!(material_in(tree, body), material_in(tree, head));
        (body, head)
    };
    let first = enemy(&mut tree, "enemy.ron", "A");
    assert_eq!(enemy(&mut tree, "enemy.ron", "B"), first);
    // The same file by another way.
    std::fs::create_dir_all(folder.0.join("in")).unwrap();
    assert_eq!(enemy(&mut tree, "in/../enemy.ron", "C"), first);
    // Another file with the same text.
    let copy = enemy(&mut tree, "copy.ron", "D");
    assert!(copy.0 != first.0 && copy.1 != first.1);
    assert_ne!(material_in(&tree, copy.0), material_in(&tree, first.0));

    // A text that was parsed, and what was packed, shares with itself alone.
    let [one, two] = [(); 2].map(|_| folder.parse(ENEMY));
    let packed = PackedScene::pack(&tree, tree.get_node("A").unwrap(), &folder.0).unwrap();
    let mut seen = vec![first.0, copy.0];
    for scene in [&one, &two, &packed] {
        let [a, b, c] = [scene, scene, &scene.clone()].map(|scene| {
            let root = tree.root();
            let id = tree.instantiate_scene(root, scene).unwrap();
            let body = tree.get_node_from(id, "Body").unwrap();
            tree.mesh_instance_3d(body).unwrap().mesh
        });
        assert!(a == b && b == c, "{a:?} {b:?} {c:?}");
        assert!(!seen.contains(&a));
        seen.push(a);
    }

    // An edited description is another mesh; older nodes keep theirs. What was
    // not edited is still shared.
    let edited = ENEMY.replacen("\"BoxMesh\"", "\"BoxMesh\", \"size\": (2, 2, 2)", 1);
    folder.write("enemy.ron", &edited);
    let new = enemy(&mut tree, "enemy.ron", "E");
    assert!(new.0 != first.0 && new.1 == first.1);
    assert_eq!(mesh_of(&tree, "A/Body"), first.0);

    // One made in code shares in one build only.
    let mut desc = one.root.clone();
    desc.origin = Default::default();
    let made = PackedScene {
        root: desc,
        base_dir: folder.0.clone(),
    };
    let [a, b] = [(); 2].map(|_| {
        let root = tree.root();
        let id = tree.instantiate_scene(root, &made).unwrap();
        let get = |part| {
            let id = tree.get_node_from(id, part).unwrap();
            tree.mesh_instance_3d(id).unwrap().mesh
        };
        let (body, head) = (get("Body"), get("Head"));
        assert_eq!(material_in(&tree, body), material_in(&tree, head));
        body
    });
    assert_ne!(a, b);
}

/// Where a mesh is in its file counts, not where the file is used.
#[test]
fn places_are_those_in_the_file_itself() {
    let folder = Folder::new("places");
    folder.write("enemy.ron", ENEMY);
    folder.write(
        "level.ron",
        r##"(format: 3, name: "Level", resources: {
                "red": {"type": "StandardMaterial3D", "albedo_color": "#0000ff"},
                "ball": {"type": "SphereMesh"},
            }, children: [
                (name: "A", instance: "enemy.ron"),
                (name: "B", instance: "enemy.ron", children: [
                    (name: "Hat", type: "MeshInstance3D", properties: {"material_override": "#red"}),
                ]),
                (name: "C", instance: "body.ron", properties: {"mesh": "#ball", "material_override": "#red"}),
                (name: "D", instance: "body.ron"),
            ])"##,
    );
    folder.write(
        "body.ron",
        r##"(format: 3, name: "Body", type: "MeshInstance3D",
             resources: {"red": {"type": "StandardMaterial3D", "albedo_color": "#ff0000"}},
             properties: {"mesh": {"type": "BoxMesh"}, "material_override": "#red"})"##,
    );
    let mut tree = SceneTree::new();
    folder.load("level.ron", &mut tree);
    let [a, a2] = ["Body", "Head"].map(|p| mesh_of(&tree, &format!("Level/A/{p}")));
    let [b, b2] = ["Body", "Head"].map(|p| mesh_of(&tree, &format!("Level/B/{p}")));
    assert!(a == b && a2 == b2 && a != a2);
    // `#red` is that of the file in which it is written.
    let color = |id| tree.materials_3d.get(id).unwrap().albedo_color;
    assert_eq!(color(material_in(&tree, a)), Color::RED);
    let blue = override_of(&tree, "Level/B/Hat");
    assert_eq!(color(blue), Color::BLUE);
    assert_eq!(override_of(&tree, "Level/C"), blue);
    assert_eq!(color(override_of(&tree, "Level/D")), Color::RED);
    let ball = tree.meshes.get(mesh_of(&tree, "Level/C"));
    assert!(matches!(ball, Some(Mesh::Sphere(_))), "{ball:?}");
}

#[test]
fn what_code_changed_is_shared_while_it_is_shown() {
    let folder = Folder::new("changed");
    folder.write("enemy.ron", ENEMY);
    let mut tree = SceneTree::new();
    let color = |tree: &SceneTree, id: NodeId| {
        let body = tree.get_node_from(id, "Body").unwrap();
        let mesh = tree.mesh_instance_3d(body).unwrap().mesh;
        let Some(Mesh::Box(b)) = tree.meshes.get(mesh) else {
            panic!("no box");
        };
        let material = tree.materials_3d.get(b.material).unwrap();
        (b.size.x, material.albedo_color)
    };
    let first = folder.load("enemy.ron", &mut tree);
    let mesh = mesh_of(&tree, "Enemy/Body");
    let red = material_in(&tree, mesh);
    tree.materials_3d.get_mut(red).unwrap().albedo_color = Color::GREEN;
    let second = folder.load("enemy.ron", &mut tree);
    assert_eq!(color(&tree, second), (1.0, Color::GREEN));
    if let Some(Mesh::Box(b)) = tree.meshes.get_mut(mesh) {
        b.size = vec3(5.0, 5.0, 5.0);
    }
    let third = folder.load("enemy.ron", &mut tree);
    assert_eq!(color(&tree, third), (5.0, Color::GREEN));
    // Others still show it when the first one goes, and when the next one gets
    // something else.
    tree.queue_free(first);
    let next = folder.load("enemy.ron", &mut tree);
    assert_eq!(color(&tree, next), (5.0, Color::GREEN));
    for part in ["Body", "Head"] {
        let node = tree.get_node_from(second, part).unwrap();
        tree.mesh_instance_3d_mut(node).unwrap().mesh = MeshId::NONE;
    }
    let last = folder.load("enemy.ron", &mut tree);
    assert_eq!(color(&tree, last), (5.0, Color::GREEN));

    // All gone, or about to go: as in the file again.
    for id in [first, second, third, next, last] {
        tree.queue_free(id);
    }
    let fourth = folder.load("enemy.ron", &mut tree);
    assert_eq!(color(&tree, fourth), (1.0, Color::RED));
    assert_eq!(color(&tree, first), (5.0, Color::GREEN));
    let fifth = folder.load("enemy.ron", &mut tree);
    assert_eq!(color(&tree, fifth), (1.0, Color::RED));
    let mesh_in = |tree: &SceneTree, id| {
        let body = tree.get_node_from(id, "Body").unwrap();
        tree.mesh_instance_3d(body).unwrap().mesh
    };
    assert_eq!(mesh_in(&tree, fourth), mesh_in(&tree, fifth));

    // What was removed is made again.
    tree.process_step(0.1);
    tree.meshes.remove(mesh_in(&tree, fourth));
    let sixth = folder.load("enemy.ron", &mut tree);
    assert_eq!(color(&tree, sixth), (1.0, Color::RED));

    // Only what is inside of the mesh was changed.
    let red = material_in(&tree, mesh_in(&tree, sixth));
    tree.materials_3d.get_mut(red).unwrap().albedo_color = Color::BLUE;
    for id in [fourth, fifth, sixth] {
        tree.queue_free(id);
    }
    let seventh = folder.load("enemy.ron", &mut tree);
    assert_eq!(color(&tree, seventh), (1.0, Color::RED));
}

#[test]
fn unused_resources_of_files_are_removed() {
    let folder = Folder::new("unused");
    folder.write("enemy.ron", ENEMY);
    let mut tree = SceneTree::new();
    let by_code = tree.meshes.add(BoxMesh::default());
    let first = folder.load("enemy.ron", &mut tree);
    let (body, head) = (mesh_of(&tree, "Enemy/Body"), mesh_of(&tree, "Enemy/Head"));
    let red = material_in(&tree, body);
    assert_eq!(tree.remove_unused_resources_3d(), 0);
    let node = tree.get_node_from(first, "Head").unwrap();
    tree.queue_free(node);
    assert_eq!(tree.remove_unused_resources_3d(), 1);
    assert!(tree.meshes.get(head).is_none() && tree.meshes.get(body).is_some());
    tree.queue_free(first);
    assert_eq!(tree.remove_unused_resources_3d(), 2);
    assert!(tree.materials_3d.get(red).is_none() && tree.meshes.get(by_code).is_some());
    tree.process_step(0.1);
    folder.load("enemy.ron", &mut tree);
    assert_ne!(mesh_of(&tree, "Enemy/Body"), body);
    let red = material_in(&tree, mesh_of(&tree, "Enemy/Body"));
    assert!(tree.materials_3d.get(red).is_some());
}

/// What is shared stays shared, under a name of its own.
#[test]
fn saved_resources_have_names_of_their_own() {
    let mut tree = SceneTree::new();
    let folder = Folder::new("names");
    // Two files with the same names, and one of them has a name that would be
    // the first choice for another.
    let file = |color: &str, name: &str| {
        format!(
            r##"(format: 3, name: "File", type: "MeshInstance3D", resources: {{
                "red": {{"type": "StandardMaterial3D", "albedo_color": "{color}"}},
                "{name}": {{"type": "BoxMesh", "material": "#red"}},
            }}, properties: {{"mesh": "#{name}"}})"##
        )
    };
    folder.write("a.ron", &file("#ff0000", "BoxMesh"));
    folder.write("b.ron", &file("#00ff00", "box"));
    let level = tree.add_child(tree.root(), Node::node3d("Level"));
    // In code: a material for two meshes, and a mesh for two nodes.
    let glass = tree.materials_3d.add(StandardMaterial3D {
        transparency: rge_core::Transparency::Alpha,
        ..Default::default()
    });
    let small = tree.meshes.add(BoxMesh {
        size: Vec3::splat(0.5),
        material: glass,
        ..Default::default()
    });
    let ball = tree.meshes.add(SphereMesh {
        material: glass,
        ..Default::default()
    });
    let once = tree.meshes.add(CapsuleMesh::default());
    for (name, mesh) in [("S1", small), ("S2", small), ("Ball", ball), ("Once", once)] {
        tree.add_child(level, Node::mesh_instance_3d(name, mesh));
    }
    for (file, name) in [("a.ron", "A"), ("b.ron", "B")] {
        let scene = PackedScene::load(folder.0.join(file)).unwrap();
        let id = tree.instantiate_scene(level, &scene).unwrap();
        tree.node_mut(id).unwrap().name = name.to_owned();
    }
    let packed = PackedScene::pack(&tree, level, &folder.0).unwrap();
    let names: Vec<&String> = packed.root.resources.keys().collect();
    assert_eq!(
        names,
        [
            "BoxMesh",
            "BoxMesh2",
            "StandardMaterial3D",
            "box",
            "red",
            "red2"
        ]
    );
    let of = |i: usize| match &packed.root.children[i].properties["mesh"] {
        PropertyValue::Str(name) => name.clone(),
        PropertyValue::Map(map) => format!("{:?}", map["type"]),
        other => panic!("{other:?}"),
    };
    let shown_as: Vec<String> = (0..6).map(of).collect();
    assert_eq!(
        shown_as,
        [
            "#BoxMesh2",
            "#BoxMesh2",
            "Str(\"SphereMesh\")",
            "Str(\"CapsuleMesh\")",
            "#BoxMesh",
            "#box"
        ]
    );
    let text = packed.to_ron().unwrap();
    let (again, id) = load(&folder.parse(&text));
    assert_eq!(shown(&tree, level), shown(&again, id));
    let text_again = PackedScene::pack(&again, id, &folder.0).unwrap().to_ron();
    assert_eq!(text_again.unwrap(), text);
}

/// What cannot be saved is left out, and the rest stays.
#[test]
fn meshes_from_code_are_left_out() {
    let mut tree = SceneTree::new();
    let picture = tree.textures.create_rgba(1, 1, vec![255; 4], true);
    let painted = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: picture,
        albedo_color: Color::rgb(0.45, 0.1, 0.9),
        ..Default::default()
    });
    let sail = tree.meshes.add(ArrayMesh::default());
    let removed = tree.meshes.add(BoxMesh::default());
    tree.meshes.remove(removed);
    let top = tree.add_child(tree.root(), Node::node3d("Top"));
    let sail = Node::mesh_instance_3d("Sail", sail).with_material_override(painted);
    tree.add_child(top, sail);
    tree.add_child(top, Node::mesh_instance_3d("Gone", removed));
    let packed = PackedScene::pack(&tree, top, "").unwrap();
    assert!(packed.root.resources.is_empty());
    let [sail, gone] = &packed.root.children[..] else {
        panic!("two children");
    };
    assert!(gone.properties.is_empty());
    let PropertyValue::Map(map) = &sail.properties["material_override"] else {
        panic!("no map");
    };
    assert_eq!(sail.properties.len(), 1);
    assert_eq!(
        map["albedo_color"],
        PropertyValue::Quat((0.45, 0.1, 0.9, 1.0))
    );
    assert_eq!(map.len(), 2);
    load(&parse(&packed.to_ron().unwrap()));
}

/// A color that no text can have goes through files, tracks and tweens.
#[test]
fn colors_stay_colors() {
    let purple = Color::rgb(0.45, 0.1, 0.9);
    let text = r##"(name: "Top", type: "Node3D", children: [
        (name: "Sun", type: "DirectionalLight3D", properties: {"light_color": (0.45, 0.1, 0.9)}),
        (name: "Shape", type: "MeshInstance3D", properties: {"material_override":
            {"type": "StandardMaterial3D", "albedo_color": (0.45, 0.1, 0.9, 0.25)}}),
        (name: "World", type: "WorldEnvironment"),
        (name: "Player", type: "AnimationPlayer", root_node: "..", autoplay: "a", library: {"a": (length: 1, tracks: [
            (path: "Sun:light_color", keys: [(0, (0.45, 0.1, 0.9)), (1, (0, 0.5, 1, 0.5))]),
            (path: "World:background_color", keys: [(0, "#000000"), (1, "#ffffff")]),
            (path: "World:ambient_light_energy", keys: [(0, 1), (1, 3)]),
        ])}),
    ])"##;
    let again = saved(&parse(text));
    assert!(
        again.contains("\"light_color\": (0.45, 0.1, 0.9, 1.0)"),
        "{again}"
    );
    for text in [text, &again] {
        let (mut tree, id) = load(&parse(text));
        let get = |path: &str| tree.get_node_from(id, path).unwrap();
        let (sun, world) = (get("Sun"), get("World"));
        let color = |tree: &SceneTree| tree.directional_light_3d(sun).unwrap().light_color;
        assert_eq!(color(&tree), purple);
        let shape = override_of(&tree, "Top/Shape");
        let shape = tree.materials_3d.get(shape).unwrap().albedo_color;
        assert_eq!(shape, Color::rgba(0.45, 0.1, 0.9, 0.25));
        tree.directional_light_3d_mut(sun).unwrap().light_color = Color::WHITE;
        tree.process_step(0.0);
        assert_eq!(color(&tree), purple, "the first key");
        tree.process_step(0.5);
        let half = color(&tree);
        let expected = purple.lerp(Color::rgba(0.0, 0.5, 1.0, 0.5), 0.5);
        for (a, b) in [
            (half.r, expected.r),
            (half.g, expected.g),
            (half.b, expected.b),
            (half.a, expected.a),
        ] {
            assert!((a - b).abs() < 1e-5, "{half:?} {expected:?}");
        }
        let environment = tree.environment(world).unwrap();
        assert!((environment.ambient_light_energy - 2.0).abs() < 1e-5);
        assert!((environment.background_color.g - 0.5).abs() < 1e-5);
    }

    let mut tree = SceneTree::new();
    let sun = Node::directional_light_3d("Sun", DirectionalLight3D::default());
    let sun = tree.add_child(tree.root(), sun);
    let world = tree.add_child(
        tree.root(),
        Node::world_environment("World", Environment::default()),
    );
    tree.create_tween(sun)
        .tween_property(sun, "light_color", purple, 1.0)
        .parallel()
        .tween_property(sun, "light_energy", 3.0, 1.0)
        .parallel()
        .tween_property(world, "ambient_light_color", Color::RED, 1.0);
    tree.process_step(0.5);
    let light = *tree.directional_light_3d(sun).unwrap();
    assert!((light.light_color.g - 0.55).abs() < 1e-5, "{light:?}");
    assert!((light.light_energy - 2.0).abs() < 1e-5, "{light:?}");
    tree.process_step(0.5);
    let light = *tree.directional_light_3d(sun).unwrap();
    assert!((light.light_color.r - 0.45).abs() < 1e-6, "{light:?}");
    let environment = tree.environment(world).unwrap();
    assert_eq!(environment.ambient_light_color, Color::RED);
    // Of the wrong kind: nothing starts.
    let tweens = |tree: &mut SceneTree, property: &str, to: TweenValue| {
        tree.create_tween(sun)
            .tween_property(sun, property, to, 1.0);
        tree.process_step(0.5);
        *tree.directional_light_3d(sun).unwrap()
    };
    assert_eq!(tweens(&mut tree, "light_color", Vec3::ONE.into()), light);
    assert_eq!(tweens(&mut tree, "light_energy", Color::RED.into()), light);
}

/// A material and a sprite with the same picture: it is loaded once, and looks
/// the same in 2D whoever came first.
#[test]
fn pictures_are_shared_with_2d() {
    let folder = Folder::new("picture");
    let sprite = r#"(name: "S", type: "Sprite2D", texture: "wood.png")"#;
    let shape = r#"(name: "M", type: "MeshInstance3D", properties: {"material_override": {"type": "StandardMaterial3D", "albedo_texture": "wood.png"}})"#;
    let uploads = [[sprite, shape], [shape, sprite]].map(|children| {
        let text = format!("(name: \"Top\", children: [{}])", children.join(", "));
        let (mut tree, _) = load(&folder.parse(&text));
        let material = tree.materials_3d.get(override_of(&tree, "Top/M")).unwrap();
        let picture = material.albedo_texture;
        let sprite = tree.get_node("Top/S").unwrap();
        let NodeKind::Sprite2D { texture, .. } = tree.node(sprite).unwrap().kind else {
            panic!("no sprite");
        };
        assert_eq!(texture, picture);
        let uploads = tree.textures.take_pending();
        let of_picture: Vec<_> = uploads.into_iter().filter(|u| u.id == picture).collect();
        assert_eq!(of_picture.len(), 1);
        of_picture.into_iter().map(|u| (u.pixelated, u.rgba)).next()
    });
    assert_eq!(uploads[0], uploads[1]);
}

#[test]
fn scenes_with_normal_maps_need_format_6_and_others_stay_as_before() {
    let format = |text: &str| parse(&parse(text).to_ron().unwrap()).root.format;
    for (text, expected) in [
        (
            "(resources: {\"m\": {\"type\": \"StandardMaterial3D\", \"normal_enabled\": true}})",
            Some(6),
        ),
        (
            "(resources: {\"m\": {\"type\": \"StandardMaterial3D\", \"normal_scale\": -2.5}})",
            Some(6),
        ),
        (
            "(resources: {\"m\": {\"type\": \"StandardMaterial3D\", \"normal_texture\": \"n.png\"}})",
            Some(6),
        ),
        (
            "(type: \"MeshInstance3D\", properties: {\"material_override\": \
             {\"type\": \"StandardMaterial3D\", \"normal_enabled\": true}})",
            Some(6),
        ),
        (
            "(type: \"MeshInstance3D\", properties: {\"mesh\": {\"type\": \"BoxMesh\", \
             \"material\": {\"type\": \"StandardMaterial3D\", \"normal_scale\": 0.5}}})",
            Some(6),
        ),
        (
            "(instance: \"crate.ron\", properties: {\"material_override\": \
             {\"type\": \"StandardMaterial3D\", \"normal_texture\": \"n.png\"}})",
            Some(6),
        ),
        // Without normal map fields, lower formats stay unchanged.
        (
            "(type: \"DirectionalLight3D\", properties: {\"shadow_enabled\": true})",
            Some(5),
        ),
        (
            "(children: [(name: \"Sun\", type: \"DirectionalLight3D\"), (type: \"AnimationPlayer\", \
             library: {\"a\": (length: 1, tracks: [(path: \"Sun:shadow_opacity\", \
             keys: [(0, 1), (1, 0)])])})])",
            Some(5),
        ),
        (
            "(resources: {\"m\": {\"type\": \"StandardMaterial3D\", \"metallic\": 0.5}})",
            Some(4),
        ),
        (
            "(instance: \"crate.ron\", properties: {\"material_override\": \
             {\"type\": \"StandardMaterial3D\", \"albedo_color\": \"#aa8866\"}})",
            Some(3),
        ),
        (
            "(type: \"MeshInstance3D\", properties: {\"material_override\": \
             {\"type\": \"StandardMaterial3D\", \"albedo_texture\": \"wood.png\"}})",
            Some(3),
        ),
        ("(name: \"Flat\", type: \"Node2D\")", None),
    ] {
        assert_eq!(format(text), expected, "{text}");
    }

    // Packing a format-5 scene with default normal fields keeps format 5 byte for byte.
    let shadow_scene = parse(
        "(format: 5, name: \"Root\", children: [\
         (name: \"Sun\", type: \"DirectionalLight3D\", properties: {\"shadow_enabled\": true}), \
         (name: \"Box\", type: \"MeshInstance3D\", properties: {\
             \"mesh\": {\"type\": \"BoxMesh\", \"material\": {\"type\": \"StandardMaterial3D\", \
             \"albedo_color\": \"#aa8866\"}}\
         })\
         ])",
    );
    let (tree, id) = load(&shadow_scene);
    let saved = PackedScene::pack(&tree, id, "").unwrap().to_ron().unwrap();
    assert!(saved.starts_with("(\n    format: 5,\n"), "{saved}");
    assert!(!saved.contains("normal_"), "{saved}");
    assert_eq!(parse(&saved).to_ron().unwrap(), saved);
}

#[test]
fn normal_textures_round_trip_list_dependencies_and_report_missing() {
    let folder = Folder::new("normal_maps");
    folder.picture("bump.png");
    let text = r##"(
        name: "Room", type: "Node3D",
        resources: {
            "brick": {
                "type": "StandardMaterial3D",
                "albedo_texture": "wood.png",
                "normal_enabled": true,
                "normal_scale": -2.5,
                "normal_texture": "bump.png",
            },
            "same": {
                "type": "StandardMaterial3D",
                "albedo_texture": "wood.png",
                "normal_enabled": true,
                "normal_texture": "wood.png",
            },
            "flat": {
                "type": "StandardMaterial3D",
                "albedo_texture": "wood.png",
                "normal_enabled": false,
                "normal_texture": "wood.png",
            },
        },
        children: [
            (name: "A", type: "MeshInstance3D", properties: {"material_override": "#brick"}),
            (name: "B", type: "MeshInstance3D", properties: {"material_override": "#same"}),
            (name: "C", type: "MeshInstance3D", properties: {"material_override": "#flat"}),
            (name: "D", type: "MeshInstance3D", properties: {
                "mesh": {"type": "BoxMesh", "material": {
                    "type": "StandardMaterial3D", "normal_enabled": true, "normal_texture": "bump.png"
                }},
            }),
            (name: "E", instance: "other.ron", properties: {
                "material_override": {"type": "StandardMaterial3D", "normal_texture": "extra.png"},
            }),
        ],
    )"##;
    let scene = folder.parse(text);
    assert_eq!(
        scene.dependencies(),
        ["bump.png", "extra.png", "other.ron", "wood.png"].map(|f| folder.0.join(f))
    );

    // Load, verify fields, sharing, and pack round-trip (without missing other.ron/extra.png).
    let live_text = r##"(
        name: "Room", type: "Node3D",
        resources: {
            "brick": {
                "type": "StandardMaterial3D",
                "albedo_texture": "wood.png",
                "normal_enabled": true,
                "normal_scale": -2.5,
                "normal_texture": "bump.png",
            },
            "same": {
                "type": "StandardMaterial3D",
                "albedo_texture": "wood.png",
                "normal_enabled": true,
                "normal_texture": "wood.png",
            },
            "flat": {
                "type": "StandardMaterial3D",
                "albedo_texture": "wood.png",
                "normal_enabled": false,
                "normal_texture": "wood.png",
            },
        },
        children: [
            (name: "A", type: "MeshInstance3D", properties: {"material_override": "#brick"}),
            (name: "B", type: "MeshInstance3D", properties: {"material_override": "#same"}),
            (name: "C", type: "MeshInstance3D", properties: {"material_override": "#flat"}),
        ],
    )"##;
    let (tree, id) = load(&folder.parse(live_text));
    let [a, b, c] = ["Room/A", "Room/B", "Room/C"].map(|p| override_of(&tree, p));
    assert_ne!(
        b, c,
        "materials differing only in normal_enabled stay distinct"
    );
    let brick = tree.materials_3d.get(a).unwrap();
    assert!(brick.normal_enabled);
    assert_eq!(brick.normal_scale, -2.5);
    assert_ne!(brick.albedo_texture, TextureId::WHITE);
    assert_ne!(brick.normal_texture, TextureId::WHITE);
    assert_ne!(brick.albedo_texture, brick.normal_texture);
    let same = tree.materials_3d.get(b).unwrap();
    assert_eq!(same.albedo_texture, same.normal_texture);

    let packed = PackedScene::pack(&tree, id, &folder.0).unwrap();
    let ron = packed.to_ron().unwrap();
    assert!(ron.starts_with("(\n    format: 6,\n"), "{ron}");
    // Packing a material that uses the same file for both keeps both paths.
    let same_desc = &packed.root.resources["same"];
    assert_eq!(
        same_desc.get("albedo_texture"),
        Some(&PropertyValue::Str("wood.png".into()))
    );
    assert_eq!(
        same_desc.get("normal_texture"),
        Some(&PropertyValue::Str("wood.png".into()))
    );
    let (again, id_again) = load(&folder.parse(&ron));
    assert_eq!(shown(&tree, id), shown(&again, id_again));

    // A missing normal_texture fails strict load and is reported by lenient load.
    let missing = folder.parse(
        "(name: \"M\", type: \"MeshInstance3D\", properties: {\"material_override\": \
         {\"type\": \"StandardMaterial3D\", \"normal_enabled\": true, \"normal_texture\": \"gone.png\"}})",
    );
    assert!(matches!(
        missing.instantiate(&mut SceneTree::new()),
        Err(SceneError::Asset { .. })
    ));
    let mut lenient_tree = SceneTree::new();
    let (node, problems) = missing.instantiate_lenient(&mut lenient_tree);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].error.to_string().contains("gone.png"));
    let root = lenient_tree.root();
    let node_id = lenient_tree.add_child(root, node);
    let mat = lenient_tree
        .materials_3d
        .get(
            lenient_tree
                .mesh_instance_3d(node_id)
                .unwrap()
                .material_override,
        )
        .unwrap();
    assert!(mat.normal_enabled);
    assert_eq!(mat.normal_texture, TextureId::WHITE);
}

#[test]
fn models_and_material_textures_need_format_7() {
    let format = |text: &str| parse(&parse(text).to_ron().unwrap()).root.format;
    let material = |fields: &str| {
        format!("(resources: {{\"m\": {{\"type\": \"StandardMaterial3D\", {fields}}}}})")
    };
    for fields in [
        "\"metallic_texture\": \"m.png\"",
        "\"roughness_texture_channel\": \"green\"",
        "\"emission_operator\": \"multiply\"",
        "\"emission_texture\": \"e.png\"",
        "\"transparency\": \"alpha_scissor\"",
        "\"alpha_scissor_threshold\": 0.25",
    ] {
        assert_eq!(format(&material(fields)), Some(7), "{fields}");
    }
    assert_eq!(format(&material("\"transparency\": \"alpha\"")), Some(3));
    for file in ["house.glb", "in/House.GLTF"] {
        let text = format!("(children: [(instance: \"{file}\")])");
        assert_eq!(format(&text), Some(7), "{file}");
    }
    assert_eq!(format("(children: [(instance: \"house.ron\")])"), None);
}

#[test]
fn material_textures_round_trip() {
    let text = "(name: \"Box\", type: \"MeshInstance3D\", properties: {\"material_override\": \
        {\"type\": \"StandardMaterial3D\", \"emission_operator\": \"multiply\", \
        \"metallic_texture_channel\": \"blue\", \"roughness_texture_channel\": \"grayscale\", \
        \"transparency\": \"alpha_scissor\", \"alpha_scissor_threshold\": 0.25}})";
    let (tree, id) = load(&parse(text));
    let saved = PackedScene::pack(&tree, id, "").unwrap();
    let (again, id) = load(&parse(&saved.to_ron().unwrap()));
    let material = again.mesh_instance_3d(id).unwrap().material_override;
    let m = again.materials_3d.get(material).unwrap();
    assert_eq!(m.emission_operator, EmissionOperator::Multiply);
    assert_eq!(m.metallic_texture_channel, TextureChannel::Blue);
    assert_eq!(m.roughness_texture_channel, TextureChannel::Grayscale);
    assert_eq!(m.transparency, Transparency::AlphaScissor);
    assert_eq!(m.alpha_scissor_threshold, 0.25);
    assert_eq!(saved.root.format, Some(7));
}

#[test]
fn a_model_is_not_read_as_a_scene_file() {
    let error = PackedScene::load("models/house.glb").unwrap_err();
    assert!(error.to_string().contains("load_gltf"), "{error}");
}

#[test]
fn bodies_need_format_8() {
    let text = r#"(name: "World", type: "Node3D", children: [
        (name: "Floor", type: "StaticBody3D", properties: {"shape": "world_boundary"}),
        (name: "Crate", type: "RigidBody3D", properties: {
            "shape_size": (1, 2, 3), "mass": 5, "position": (0, 4, 0),
        }),
        (name: "Player", type: "CharacterBody3D", properties: {"collision_mask": 3}),
    ])"#;
    let folder = Folder::new("bodies");
    let (tree, id) = load(&folder.parse(text));
    let saved = PackedScene::pack(&tree, id, &folder.0).unwrap();
    let saved = saved.to_ron().unwrap();
    assert!(saved.starts_with("(\n    format: 8,\n"), "{saved}");
    // What is as in a new body is left out.
    assert!(!saved.contains("shape_radius") && !saved.contains("friction"));
    let (again, id) = load(&folder.parse(&saved));
    let body = again.rigid_body_3d(again.get_node_from(id, "Crate").unwrap());
    let body = body.unwrap();
    assert_eq!(body.shape, Shape3D::new_box(vec3(1.0, 2.0, 3.0)));
    assert_eq!(body.mass, 5.0);
}

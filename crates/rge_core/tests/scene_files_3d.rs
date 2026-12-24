//! Scene files with what is in 3D: nodes, values and the version of the format.
#![cfg(feature = "scene")]

use std::path::{Path, PathBuf};

use rge_core::prelude::*;
use rge_core::scene_file::{NodeDesc, PropertyValue};
use rge_core::{PackedScene, SceneError, TweenValue, node_types_3d};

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
    let says = "this scene has format 3; this version of RGE reads up to 2";
    for text in [
        "(format: 3, name: \"A\")",
        "(format: 3, name: \"A\", gravity: 3, children: [(shape: Round((1, 2)), b: {\"x\": [1]})])",
        "/* new */ NodeDesc(name: \"A\", what: Some(\"a\"), format: Some(3))",
    ] {
        let message = error(text);
        assert!(message.contains(says), "{message}");
    }
    // Known fields with new values.
    assert!(error("(format: 3, name: \"A\", position: (1, 2, 3))").contains(says));
    // In the root alone. What else is wrong is said of files that are not newer.
    let child = parse("(name: \"A\", children: [(name: \"B\", format: 3)])");
    load(&child);
    for text in ["(format: 2, gravity: 3)", "(gravity: 3)", "(format: 2"] {
        assert!(!error(text).contains("this scene has"), "{text}");
    }

    let dir = std::env::temp_dir().join(format!("rge_newer_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("new.ron"), "(format: 3, name: \"N\", odd: 1)").unwrap();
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

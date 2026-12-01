//! Path2D / PathFollow2D, and characters and rigid bodies riding moving platforms.

use rge_core::prelude::*;
use rge_core::{Curve2D, PlatformOnLeave};

const DT: f32 = 1.0 / 60.0;

fn pos(tree: &SceneTree, id: NodeId) -> Vec2 {
    tree.global_transform(id).translation
}

#[test]
fn followers_sit_on_the_path_with_offsets_and_rotation() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let path = tree.add_child(
        root,
        Node::path(
            "Path",
            Curve2D::from_points([vec2(0.0, 0.0), vec2(100.0, 0.0), vec2(100.0, 100.0)]),
        )
        .with_position(vec2(50.0, 50.0))
        .with_child(Node::path_follow("Follow").with_path_follow(|f| f.v_offset = -10.0)),
    );
    let f = tree.get_node_from(path, "Follow").unwrap();
    tree.set_path_progress(f, 50.0);
    tree.process_step(DT);
    // v_offset is "up" in the turned frame: the path heads +x here, so -y.
    assert!(
        pos(&tree, f).distance(vec2(100.0, 40.0)) < 1e-3,
        "{}",
        pos(&tree, f)
    );
    assert!(tree.node(f).unwrap().transform.rotation.abs() < 1e-4);

    tree.set_path_progress(f, 150.0);
    tree.process_step(DT);
    let r = tree.node(f).unwrap().transform.rotation;
    assert!((r - std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{r}");
    assert!(
        pos(&tree, f).distance(vec2(160.0, 100.0)) < 1e-3,
        "heading down, -y offset points +x: {}",
        pos(&tree, f)
    );

    // The path is 200 px long. Loops wrap; an exact lap stays at the end.
    tree.set_path_progress(f, 400.0);
    assert_eq!(tree.path_follow(f).unwrap().progress(), 200.0);
    tree.set_path_progress(f, 330.0);
    assert_eq!(tree.path_follow(f).unwrap().progress(), 130.0);
    tree.path_follow_mut(f).unwrap().looping = false;
    tree.set_path_progress(f, -5.0);
    assert_eq!(tree.path_follow(f).unwrap().progress(), 0.0);

    // progress_ratio and no rotation.
    tree.path_follow_mut(f).unwrap().rotates = false;
    tree.set_path_progress_ratio(f, 0.5);
    tree.process_step(DT);
    // Without rotation the offsets are plain x / y.
    assert!(
        pos(&tree, f).distance(vec2(150.0, 40.0)) < 1e-3,
        "{}",
        pos(&tree, f)
    );
}

#[test]
fn tweens_and_animations_drive_progress() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let path = tree.add_child(
        root,
        Node::path(
            "Path",
            Curve2D::from_points([vec2(0.0, 0.0), vec2(200.0, 0.0)]),
        )
        .with_child(Node::path_follow("A"))
        .with_child(Node::path_follow("B")),
    );
    let a = tree.get_node_from(path, "A").unwrap();
    let b = tree.get_node_from(path, "B").unwrap();
    tree.create_tween(a)
        .tween_property(a, "progress_ratio", 1.0f32, 1.0);
    let anim = Animation::new(1.0).value_track("B:progress", [(0.0, 0.0), (1.0, 200.0)]);
    let player = tree.add_child(
        path,
        Node::animation_player("Anim", AnimationPlayer::new().with_animation("go", anim)),
    );
    tree.flush_ready();
    tree.play_animation(player, "go");
    for _ in 0..31 {
        tree.process_step(DT);
    }
    let (xa, xb) = (pos(&tree, a).x, pos(&tree, b).x);
    assert!((xa - 100.0).abs() < 8.0, "the tween is half way: {xa}");
    assert!((xb - 100.0).abs() < 8.0, "the animation is half way: {xb}");
}

/// A 120 px platform on a horizontal path, and a character standing on it.
fn platform_scene(points: [Vec2; 2]) -> (SceneTree, NodeId, NodeId, NodeId) {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let path = tree.add_child(
        root,
        Node::path("Path", Curve2D::from_points(points)).with_child(
            Node::path_follow("Follow")
                .with_path_follow(|f| {
                    f.rotates = false;
                    f.looping = false;
                })
                .with_child(Node::static_body(
                    "Platform",
                    Shape2D::Rect {
                        size: vec2(120.0, 20.0),
                    },
                )),
        ),
    );
    let follow = tree.get_node_from(path, "Follow").unwrap();
    let start = points[0];
    let player = tree.add_child(
        root,
        Node::character_body(
            "Player",
            Shape2D::Rect {
                size: vec2(20.0, 40.0),
            },
        )
        .with_position(start + vec2(0.0, -40.0)),
    );
    let platform = tree.get_node_from(follow, "Platform").unwrap();
    (tree, follow, player, platform)
}

/// One physics frame of a character that only falls (and maybe jumps).
fn step(tree: &mut SceneTree, player: NodeId, jump: bool) {
    let body = tree.body_mut(player).unwrap();
    body.velocity.y += 980.0 * DT;
    if jump && body.is_on_floor() {
        body.velocity.y = -400.0;
    }
    tree.move_and_slide(player, DT);
    tree.physics_step(DT);
}

#[test]
fn characters_ride_moving_platforms_and_keep_their_speed_when_jumping_off() {
    let (mut tree, follow, player, platform) =
        platform_scene([vec2(0.0, 300.0), vec2(600.0, 300.0)]);
    for _ in 0..30 {
        step(&mut tree, player, false);
    }
    assert!(tree.body_mut(player).unwrap().is_on_floor());
    let start = pos(&tree, player);
    // The platform moves right at 120 px/s for one second.
    for i in 1..=60 {
        tree.set_path_progress(follow, i as f32 * 2.0);
        step(&mut tree, player, false);
    }
    let moved = pos(&tree, player) - start;
    assert!((moved.x - 118.0).abs() < 4.0, "carried along: {moved}");
    assert!(moved.y.abs() < 0.5, "still standing on it: {moved}");
    let body = tree.body_mut(player).unwrap();
    assert!(body.is_on_floor());
    assert!(
        (body.platform_velocity().x - 120.0).abs() < 1.0,
        "{}",
        body.platform_velocity()
    );
    assert_eq!(tree.body_velocity(platform).y, 0.0);

    // Jumping off keeps the platform's speed (Godot's ADD_VELOCITY).
    tree.set_path_progress(follow, 122.0);
    step(&mut tree, player, true);
    let v = tree.body_mut(player).unwrap().velocity;
    assert!((v.x - 120.0).abs() < 1.0, "{v}");

    // DoNothing keeps none of it.
    let (mut tree, follow, player, _) = platform_scene([vec2(0.0, 300.0), vec2(600.0, 300.0)]);
    tree.body_mut(player).unwrap().platform_on_leave = PlatformOnLeave::DoNothing;
    for i in 0..40 {
        tree.set_path_progress(follow, i as f32 * 2.0);
        step(&mut tree, player, false);
    }
    step(&mut tree, player, true);
    assert_eq!(tree.body_mut(player).unwrap().velocity.x, 0.0);
}

#[test]
fn elevators_lift_and_lower_characters() {
    let (mut tree, follow, player, _) = platform_scene([vec2(0.0, 400.0), vec2(0.0, 100.0)]);
    for _ in 0..30 {
        step(&mut tree, player, false);
    }
    let start = pos(&tree, player).y;
    for i in 1..=60 {
        tree.set_path_progress(follow, i as f32 * 4.0);
        step(&mut tree, player, false);
        assert!(tree.body_mut(player).unwrap().is_on_floor(), "frame {i}");
    }
    let up = start - pos(&tree, player).y;
    assert!((up - 240.0).abs() < 5.0, "lifted with the platform: {up}");
    for i in (0..60).rev() {
        tree.set_path_progress(follow, i as f32 * 4.0);
        step(&mut tree, player, false);
    }
    assert!(
        (pos(&tree, player).y - start).abs() < 5.0,
        "and lowered back"
    );
    assert!(tree.body_mut(player).unwrap().is_on_floor());
}

#[test]
fn rigid_bodies_ride_platforms_by_friction() {
    let (mut tree, follow, player, _) = platform_scene([vec2(0.0, 300.0), vec2(600.0, 300.0)]);
    tree.queue_free(player);
    let root = tree.root();
    let crate_ = tree.add_child(
        root,
        Node::rigid_body(
            "Crate",
            Shape2D::Rect {
                size: vec2(30.0, 30.0),
            },
        )
        .with_position(vec2(0.0, 270.0)),
    );
    for _ in 0..90 {
        tree.physics_step(DT);
        tree.process_step(DT);
    }
    assert!(
        tree.rigid_body(crate_).unwrap().sleeping,
        "rests on the still platform"
    );
    let start = pos(&tree, crate_);
    for i in 1..=60 {
        tree.set_path_progress(follow, i as f32 * 1.5);
        tree.physics_step(DT);
        tree.process_step(DT);
    }
    let moved = pos(&tree, crate_) - start;
    assert!(moved.x > 70.0, "woke up and was carried: {moved}");
    assert!(moved.y.abs() < 1.0, "{moved}");
}

#[cfg(feature = "scene")]
#[test]
fn paths_load_and_save_in_scene_files() {
    use rge_core::PackedScene;
    let text = r#"(
        name: "Track", type: "Path2D", bake_interval: 2,
        curve: [(0, 0), (position: (100, 0), in: (-40, 0), out: (40, 0)), (200, 100)],
        children: [
            (name: "Cart", type: "PathFollow2D", progress: 50, v_offset: -8, rotates: false, looping: false),
        ],
    )"#;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let track = tree.add_child(root, node);
    tree.process_step(DT);
    let cart = tree.get_node_from(track, "Cart").unwrap();
    assert!(
        pos(&tree, cart).distance(vec2(50.0, -8.0)) < 1.0,
        "{}",
        pos(&tree, cart)
    );
    let curve = tree.curve(track).unwrap();
    assert_eq!((curve.point_count(), curve.bake_interval), (3, 2.0));

    let saved = PackedScene::pack(&tree, track, ".")
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "in_handle",
        "bake_interval: 2.0",
        "progress: 50.0",
        "rotates: false",
        "looping: false",
    ] {
        assert!(
            saved.contains(needle) || (needle == "in_handle" && saved.contains("in: (-40.0, 0.0)")),
            "missing {needle} in {saved}"
        );
    }
}

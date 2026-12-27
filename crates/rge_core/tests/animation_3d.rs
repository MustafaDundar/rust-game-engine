//! Tweens, AnimationPlayer and AnimationTree on 3D nodes.

use rge_core::prelude::*;
use rge_core::{Interpolation, Keyframe, TweenValue, UpdateMode};

const QUARTER: f32 = std::f32::consts::FRAC_PI_2;

fn add(tree: &mut SceneTree, node: Node) -> NodeId {
    tree.add_child(tree.root(), node)
}

/// A tree with a `Node3D` and a `Camera3D`.
fn tree() -> (SceneTree, NodeId, NodeId) {
    let mut tree = SceneTree::new();
    let node = add(&mut tree, Node::node3d("Node"));
    let camera = add(&mut tree, Node::camera_3d("Camera", Camera3D::default()));
    (tree, node, camera)
}

fn at(tree: &SceneTree, id: NodeId) -> Vec3 {
    tree.transform_3d(id).unwrap().position
}

fn rotation(tree: &SceneTree, id: NodeId) -> Quat {
    tree.transform_3d(id).unwrap().rotation
}

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-3
}

/// Whether both turn everything the same way.
fn same_turn(a: Quat, b: Quat) -> bool {
    a.dot(b).abs() > 1.0 - 1e-5
}

fn steps(tree: &mut SceneTree, seconds: f32, n: usize) {
    for _ in 0..n {
        tree.process_step(seconds);
    }
}

/// What games wrote before there were values in 3D still compiles, and without
/// types: `0.0` is an `f32`.
#[test]
fn a_tween_takes_every_kind_of_value() {
    let (mut tree, node, _) = tree();
    let flat = add(&mut tree, Node::rect("Flat", Vec2::ONE, Color::WHITE));
    let value = TweenValue::Float(3.0);
    tree.create_tween(flat)
        .set_parallel(true)
        .tween_property(flat, "position:x", 0.0, 1.0)
        .from(5.0)
        .tween_property(flat, "scale", Vec2::splat(2.0), 1.0)
        .tween_property(flat, "modulate", Color::RED, 1.0)
        .tween_property(flat, "position:y", value, 1.0)
        .tween_property(node, "position", vec3(1.0, 2.0, 3.0), 1.0)
        .from(Vec3::ZERO)
        .tween_property(node, "scale:y", 4.0, 1.0)
        .tween_property(node, "quaternion", Quat::from_rotation_x(1.0), 1.0)
        .from(Quat::IDENTITY);
    steps(&mut tree, 0.5, 1);
    assert_eq!(tree.node(flat).unwrap().transform.position, vec2(2.5, 1.5));
    assert_eq!(at(&tree, node), vec3(0.5, 1.0, 1.5));
    assert!(same_turn(rotation(&tree, node), Quat::from_rotation_x(0.5)));
    steps(&mut tree, 0.5, 1);
    let t = tree.transform_3d(node).unwrap();
    assert_eq!(t.position, vec3(1.0, 2.0, 3.0));
    assert_eq!(t.scale, vec3(1.0, 4.0, 1.0));
    assert_eq!(t.rotation, Quat::from_rotation_x(1.0));
    assert_eq!(tree.global_position_3d(node), vec3(1.0, 2.0, 3.0));
}

/// The names that 2D nodes have too mean the 3D transform here.
#[test]
fn names_shared_with_2d_are_those_of_the_3d_transform() {
    let (mut tree, node, camera) = tree();
    tree.create_tween(node)
        .set_parallel(true)
        .tween_property(node, "position:x", 1.0, 1.0)
        .tween_property(node, "position:y", 2.0, 1.0)
        .tween_property(node, "position:z", 3.0, 1.0)
        .tween_property(node, "rotation", vec3(0.0, QUARTER, 0.0), 1.0)
        .tween_property(node, "scale", Vec3::splat(2.0), 1.0)
        .tween_property(camera, "fov", 30.0, 1.0)
        .tween_property(camera, "size", 9.0, 1.0);
    steps(&mut tree, 1.0, 1);
    let t = tree.transform_3d(node).unwrap();
    assert_eq!(
        (t.position, t.scale),
        (vec3(1.0, 2.0, 3.0), Vec3::splat(2.0))
    );
    assert!(same_turn(t.rotation, Quat::from_rotation_y(QUARTER)));
    let c = tree.camera_3d(camera).unwrap();
    assert_eq!((c.fov, c.size), (30.0, 9.0));
    // The 2D transform of the same name stays as it is.
    assert_eq!(tree.node(node).unwrap().transform, Transform2D::IDENTITY);
}

#[test]
fn what_does_not_fit_adds_no_tween() {
    let (mut tree, node, camera) = tree();
    let flat = add(&mut tree, Node::node2d("Flat"));
    let wrong: [(NodeId, &str, TweenValue); 9] = [
        (node, "position", Vec2::ONE.into()),
        (node, "position", Color::RED.into()),
        (node, "rotation", 1.0.into()),
        (node, "rotation", Quat::from_rotation_x(1.0).into()),
        (node, "modulate", Color::RED.into()),
        (node, "fov", 60.0.into()),
        (camera, "projection", 1.0.into()),
        (camera, "fov", Vec3::ONE.into()),
        (flat, "position:z", 1.0.into()),
    ];
    for (id, name, value) in wrong {
        let old = tree.transform_3d(id);
        let tween = tree
            .create_tween(id)
            .tween_property(id, name, value, 1.0)
            .id();
        steps(&mut tree, 0.25, 1);
        // A tween without steps ends at once.
        assert!(!tree.is_tween_running(tween), "{name}");
        assert_eq!(tree.transform_3d(id), old);
    }
}

/// A relative tween in a loop goes on from where it is, also beyond a half turn
/// and at angles that look straight up.
#[test]
fn a_relative_tween_does_not_roll_back() {
    let (mut tree, node, _) = tree();
    tree.create_tween(node)
        .tween_property(node, "rotation_degrees", vec3(30.0, 0.0, 0.0), 0.5)
        .as_relative()
        .set_loops(20);
    for i in 1..=40 {
        steps(&mut tree, 0.25, 1);
        let x = tree.rotation_degrees_3d(node).x;
        assert!((x - 15.0 * i as f32).abs() < 1e-2, "{x} after {i} steps");
    }
}

#[test]
fn a_relative_turn_adds_up() {
    let (mut tree, node, _) = tree();
    let start = Quat::from_rotation_y(QUARTER);
    tree.transform_3d_mut(node).unwrap().rotation = start;
    let turn = Quat::from_rotation_x(QUARTER);
    tree.create_tween(node)
        .tween_property(node, "quaternion", turn, 0.5)
        .as_relative()
        .set_loops(3);
    steps(&mut tree, 0.5, 3);
    assert!(same_turn(rotation(&tree, node), start * turn * turn * turn));
}

#[test]
fn two_angles_turn_side_by_side() {
    let (mut tree, node, _) = tree();
    tree.create_tween(node)
        .set_parallel(true)
        .tween_property(node, "rotation_degrees:x", 90.0, 1.0)
        .tween_property(node, "rotation_degrees:y", 270.0, 1.0)
        .tween_property(node, "rotation_degrees:z", -720.0, 1.0);
    for i in 1..=8 {
        steps(&mut tree, 0.125, 1);
        let expected = vec3(90.0, 270.0, -720.0) * (i as f32 / 8.0);
        assert!(near(tree.rotation_degrees_3d(node), expected), "step {i}");
    }
}

#[test]
fn a_quaternion_turns_the_short_way_at_an_even_speed() {
    // 200 degrees to the left are 160 to the right. Either sign is the same.
    for sign in [1.0, -1.0] {
        let (mut tree, node, _) = tree();
        let to = Quat::from_rotation_y(200f32.to_radians()) * sign;
        tree.create_tween(node)
            .tween_property(node, "quaternion", to, 1.0);
        for i in 1..=7 {
            steps(&mut tree, 0.125, 1);
            let q = rotation(&tree, node);
            assert!((q.length() - 1.0).abs() < 1e-5);
            let expected = Quat::from_rotation_y(-(20.0 * i as f32).to_radians());
            assert!(same_turn(q, expected), "step {i}: {q}");
        }
        steps(&mut tree, 0.125, 1);
        assert_eq!(rotation(&tree, node), to);
    }
}

/// `Trans::Back` goes past the target and comes back.
#[test]
fn a_quaternion_may_go_beyond_its_target() {
    let (mut tree, node, _) = tree();
    tree.create_tween(node)
        .tween_property(node, "quaternion", Quat::from_rotation_y(1.0), 1.0)
        .with_trans(Trans::Back)
        .with_ease(Ease::Out);
    let mut farthest = 0f32;
    for _ in 0..20 {
        steps(&mut tree, 0.05, 1);
        let angle = tree.transform_3d(node).unwrap().euler().y;
        farthest = farthest.max(angle);
    }
    assert!((1.05..1.2).contains(&farthest), "{farthest}");
    assert_eq!(rotation(&tree, node), Quat::from_rotation_y(1.0));
}

// ---------------------------------------------------------------------------
// AnimationPlayer
// ---------------------------------------------------------------------------

/// Adds a player for the nodes beside it, and starts it.
fn play(tree: &mut SceneTree, animation: Animation) -> NodeId {
    let player = AnimationPlayer::new()
        .with_animation("a", animation)
        .with_autoplay("a");
    let id = add(tree, Node::animation_player("Player", player));
    // The first step shows the start.
    steps(tree, 0.0, 1);
    id
}

#[test]
fn tracks_move_and_turn_3d_nodes() {
    let (mut tree, node, camera) = tree();
    let half_turn = Quat::from_rotation_y(3.0);
    let animation = Animation::new(2.0)
        .value_track(
            "Node:position",
            [(0.0, Vec3::ZERO), (2.0, vec3(2.0, 4.0, 6.0))],
        )
        .value_track("Node:quaternion", [(0.0, Quat::IDENTITY), (2.0, half_turn)])
        .value_track("Node:scale:z", [(0.0, 1.0), (2.0, 3.0)])
        .value_track(
            "Camera:rotation_degrees",
            [(0.0, Vec3::ZERO), (2.0, vec3(0.0, 540.0, 0.0))],
        )
        .value_track("Camera:fov", [(0.0, 75.0), (2.0, 25.0)]);
    assert_eq!(animation.tracks.len(), 5);
    play(&mut tree, animation);
    steps(&mut tree, 1.0, 1);
    let t = tree.transform_3d(node).unwrap();
    assert_eq!(
        (t.position, t.scale),
        (vec3(1.0, 2.0, 3.0), vec3(1.0, 1.0, 2.0))
    );
    assert!(same_turn(t.rotation, Quat::from_rotation_y(1.5)));
    assert_eq!(tree.rotation_degrees_3d(camera), vec3(0.0, 270.0, 0.0));
    assert_eq!(tree.camera_3d(camera).unwrap().fov, 50.0);
    steps(&mut tree, 1.0, 1);
    assert!(same_turn(rotation(&tree, node), half_turn));
    assert_eq!(at(&tree, node), vec3(2.0, 4.0, 6.0));
}

#[test]
fn curves_go_through_the_keys_of_3d_values() {
    let turns = [0.0, 1.0, 0.5, 2.0].map(Quat::from_rotation_z);
    let keys = |i: usize| Keyframe::new(i as f32, turns[i]);
    let places = [0.0, 1.0, 0.5, 2.0].map(Vec3::splat);
    let animation = Animation::new(3.0)
        .value_track_keys("Node:quaternion", [0, 1, 2, 3].map(keys))
        .with_interpolation(Interpolation::Cubic)
        .value_track_keys(
            "Node:position",
            (0..4).map(|i| Keyframe::new(i as f32, places[i])),
        )
        .with_interpolation(Interpolation::Cubic);
    let (mut tree, node, _) = tree();
    play(&mut tree, animation);
    for i in 1..=12 {
        steps(&mut tree, 0.25, 1);
        let (place, q) = (at(&tree, node), rotation(&tree, node));
        if i % 4 == 0 {
            assert!(same_turn(q, turns[i / 4]) && near(place, places[i / 4]));
        }
        // Around one axis, turns follow the same curve as numbers.
        assert!(same_turn(q, Quat::from_rotation_z(place.x)), "step {i}");
    }
}

/// A track is read once and may belong to any node, so what does not fit is
/// noticed when it plays: nothing changes, and nothing panics.
#[test]
fn tracks_that_do_not_fit_change_nothing() {
    let (mut tree, node, camera) = tree();
    let flat = add(&mut tree, Node::node2d("Flat"));
    let animation = Animation::new(1.0)
        .value_track("Node:position", [(0.0, Vec2::ONE)])
        .value_track("Node:rotation", [(0.0, 1.0)])
        .value_track("Node:fov", [(0.0, 1.0)])
        .value_track("Node:modulate", [(0.0, Color::RED)])
        .value_track("Camera:quaternion", [(0.0, Vec3::ONE)])
        .value_track("Flat:position:z", [(0.0, 1.0)])
        .value_track("Flat:quaternion", [(0.0, Quat::IDENTITY)]);
    assert_eq!(animation.tracks.len(), 7);
    let cameras = tree.camera_3d(camera).cloned();
    play(&mut tree, animation);
    steps(&mut tree, 0.25, 3);
    assert_eq!(tree.transform_3d(node), Some(Transform3D::IDENTITY));
    assert_eq!(tree.transform_3d(camera), Some(Transform3D::IDENTITY));
    assert_eq!(tree.camera_3d(camera).cloned(), cameras);
    assert_eq!(tree.node(flat).unwrap().transform, Transform2D::IDENTITY);
    assert_eq!(tree.node(node).unwrap().transform, Transform2D::IDENTITY);
}

// ---------------------------------------------------------------------------
// AnimationTree
// ---------------------------------------------------------------------------

fn hold(turn: Quat, place: Vec3) -> Animation {
    Animation::new(1.0)
        .with_loop(LoopMode::Linear)
        .value_track("Node:quaternion", [(0.0, turn)])
        .value_track("Node:position", [(0.0, place)])
}

/// Blends two animations half and half, and one to a quarter.
#[test]
fn a_tree_blends_turns_the_short_way() {
    // 170 and -170 degrees: between them is 180, not 0.
    let turn = |degrees: f32| Quat::from_rotation_y(degrees.to_radians());
    for sign in [1.0, -1.0] {
        let (mut tree, node, _) = tree();
        let blend = BlendSpace1D::new(0.0, 1.0)
            .with_point("a", 0.0)
            .with_point("b", 1.0);
        let player = AnimationTree::new(blend)
            .with_animation("RESET", hold(turn(160.0), Vec3::ZERO))
            .with_animation("a", hold(turn(170.0), vec3(1.0, 0.0, 0.0)))
            .with_animation("b", hold(turn(-170.0) * sign, vec3(0.0, 3.0, 0.0)))
            .with_parameter("blend_position", 0.5);
        let player = add(&mut tree, Node::animation_tree("Tree", player));
        steps(&mut tree, 0.1, 2);
        assert!(same_turn(rotation(&tree, node), turn(180.0)));
        assert!(near(at(&tree, node), vec3(0.5, 1.5, 0.0)));
        let blender = tree.animation_tree_mut(player).unwrap();
        blender.set("blend_position", 0.25);
        steps(&mut tree, 0.1, 1);
        assert!(same_turn(rotation(&tree, node), turn(175.0)));
        assert!(near(at(&tree, node), vec3(0.75, 0.75, 0.0)));
        assert!((rotation(&tree, node).length() - 1.0).abs() < 1e-5);
    }
}

/// Without `RESET`, a tree starts from where the node is.
#[test]
fn a_tree_starts_from_the_place_of_the_node() {
    let (mut tree, node, _) = tree();
    let start = Quat::from_rotation_x(0.5);
    let t = tree.transform_3d_mut(node).unwrap();
    (t.position, t.rotation) = (vec3(0.0, 0.0, 9.0), start);
    let to = start * Quat::from_rotation_z(1.0);
    let jump = Animation::new(1.0)
        .with_loop(LoopMode::Linear)
        .value_track("Node:position", [(0.0, vec3(0.0, 0.0, 5.0))])
        .with_update(UpdateMode::Discrete);
    let player = AnimationTree::new(AnimationNode::animation("a"))
        .with_animation("a", hold(to, vec3(1.0, 1.0, 9.0)))
        .with_animation("unused", jump);
    add(&mut tree, Node::animation_tree("Tree", player));
    steps(&mut tree, 0.1, 2);
    assert!(same_turn(rotation(&tree, node), to));
    assert!(near(at(&tree, node), vec3(1.0, 1.0, 9.0)));
}

#[test]
fn tweens_and_animations_change_lamp_properties() {
    let mut tree = SceneTree::new();
    let sun = add(
        &mut tree,
        Node::directional_light_3d("Sun", DirectionalLight3D::default()),
    );
    let omni = add(
        &mut tree,
        Node::omni_light_3d("Omni", OmniLight3D::default()),
    );
    let spot = add(
        &mut tree,
        Node::spot_light_3d("Spot", SpotLight3D::default()),
    );

    tree.create_tween(sun)
        .set_parallel(true)
        .tween_property(sun, "light_specular", 0.0, 1.0)
        .tween_property(omni, "omni_range", 15.0, 1.0)
        .tween_property(omni, "omni_attenuation", 3.0, 1.0)
        .tween_property(omni, "light_specular", 1.5, 1.0)
        .tween_property(spot, "spot_angle", 85.0, 1.0)
        .tween_property(spot, "spot_angle_attenuation", 5.0, 1.0);
    steps(&mut tree, 0.5, 1);
    assert!((tree.directional_light_3d(sun).unwrap().light_specular - 0.5).abs() < 1e-5);
    let o = tree.omni_light_3d(omni).unwrap();
    assert!((o.omni_range - 10.0).abs() < 1e-5);
    assert!((o.omni_attenuation - 2.0).abs() < 1e-5);
    assert!((o.light_specular - 1.0).abs() < 1e-5);
    let s = tree.spot_light_3d(spot).unwrap();
    assert!((s.spot_angle - 65.0).abs() < 1e-5);
    assert!((s.spot_angle_attenuation - 3.0).abs() < 1e-5);
    // Finish the tween before starting the animation.
    steps(&mut tree, 0.5, 1);

    let animation = Animation::new(1.0)
        .value_track(
            "Omni:light_color",
            [(0.0, Color::BLACK), (1.0, Color::WHITE)],
        )
        .value_track("Omni:omni_range", [(0.0, 2.0), (1.0, 10.0)])
        .value_track("Spot:spot_range", [(0.0, 4.0), (1.0, 12.0)])
        .value_track("Spot:spot_attenuation", [(0.0, 0.0), (1.0, 2.0)])
        .value_track("Spot:spot_angle", [(0.0, 20.0), (1.0, 60.0)]);
    play(&mut tree, animation);
    steps(&mut tree, 0.5, 1);
    let o = tree.omni_light_3d(omni).unwrap();
    assert!((o.light_color.r - 0.5).abs() < 1e-5 && (o.omni_range - 6.0).abs() < 1e-5);
    let s = tree.spot_light_3d(spot).unwrap();
    assert!((s.spot_range - 8.0).abs() < 1e-5);
    assert!((s.spot_attenuation - 1.0).abs() < 1e-5);
    assert!((s.spot_angle - 40.0).abs() < 1e-5);
}

#[test]
fn tweens_and_animations_change_shadow_properties() {
    let mut tree = SceneTree::new();
    let sun = add(
        &mut tree,
        Node::directional_light_3d("Sun", DirectionalLight3D::default()),
    );
    let omni = add(
        &mut tree,
        Node::omni_light_3d("Omni", OmniLight3D::default()),
    );
    let spot = add(
        &mut tree,
        Node::spot_light_3d("Spot", SpotLight3D::default()),
    );

    tree.create_tween(sun)
        .set_parallel(true)
        .tween_property(sun, "shadow_bias", 0.5, 1.0)
        .tween_property(sun, "shadow_normal_bias", 4.0, 1.0)
        .tween_property(sun, "shadow_opacity", 0.0, 1.0)
        .tween_property(sun, "shadow_blur", 3.0, 1.0)
        .tween_property(sun, "directional_shadow_split_1", 0.3, 1.0)
        .tween_property(sun, "directional_shadow_fade_start", 0.4, 1.0)
        .tween_property(sun, "directional_shadow_max_distance", 200.0, 1.0)
        .tween_property(omni, "shadow_opacity", 0.2, 1.0)
        .tween_property(spot, "shadow_blur", 5.0, 1.0);
    steps(&mut tree, 0.5, 1);
    let l = tree.directional_light_3d(sun).unwrap();
    assert!((l.shadow_bias - 0.3).abs() < 1e-5);
    assert!((l.shadow_normal_bias - 3.0).abs() < 1e-5);
    assert!((l.shadow_opacity - 0.5).abs() < 1e-5);
    assert!((l.shadow_blur - 2.0).abs() < 1e-5);
    assert!((l.directional_shadow_split_1 - 0.2).abs() < 1e-5);
    assert!((l.directional_shadow_fade_start - 0.6).abs() < 1e-5);
    assert!((l.directional_shadow_max_distance - 150.0).abs() < 1e-4);
    assert!((tree.omni_light_3d(omni).unwrap().shadow_opacity - 0.6).abs() < 1e-5);
    assert!((tree.spot_light_3d(spot).unwrap().shadow_blur - 3.0).abs() < 1e-5);
    steps(&mut tree, 0.5, 1);

    let animation = Animation::new(1.0)
        .value_track("Sun:shadow_opacity", [(0.0, 0.0), (1.0, 1.0)])
        .value_track("Omni:shadow_bias", [(0.0, 0.0), (1.0, 0.4)])
        .value_track("Spot:shadow_normal_bias", [(0.0, 0.0), (1.0, 2.0)]);
    play(&mut tree, animation);
    steps(&mut tree, 0.5, 1);
    assert!((tree.directional_light_3d(sun).unwrap().shadow_opacity - 0.5).abs() < 1e-5);
    assert!((tree.omni_light_3d(omni).unwrap().shadow_bias - 0.2).abs() < 1e-5);
    assert!((tree.spot_light_3d(spot).unwrap().shadow_normal_bias - 1.0).abs() < 1e-5);

    // Non-animatable bool and enum shadow fields do not start a tween.
    let mesh = add(&mut tree, Node::mesh_instance_3d("Mesh", MeshId::NONE));
    for (id, prop) in [
        (sun, "shadow_enabled"),
        (sun, "directional_shadow_mode"),
        (mesh, "cast_shadow"),
    ] {
        let tween = tree
            .create_tween(id)
            .tween_property(id, prop, 1.0, 1.0)
            .id();
        steps(&mut tree, 0.25, 1);
        assert!(!tree.is_tween_running(tween), "{prop}");
    }
}

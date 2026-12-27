//! Motion in meters and seconds.

use rge_core::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

const DT: f32 = 1.0 / 60.0;
const G: f32 = 9.8;

fn undamped() -> SceneTree {
    let mut tree = SceneTree::new();
    let s = tree.physics_settings_3d_mut();
    s.default_linear_damp = 0.0;
    s.default_angular_damp = 0.0;
    tree
}

fn run(tree: &mut SceneTree, steps: usize) {
    for _ in 0..steps {
        tree.physics_step(DT);
    }
}

fn floor(tree: &mut SceneTree) -> NodeId {
    tree.add_child(
        tree.root(),
        Node::static_body_3d("Floor", Shape3D::world_boundary()),
    )
}

fn spawn(tree: &mut SceneTree, shape: Shape3D, at: Vec3) -> NodeId {
    tree.add_child(
        tree.root(),
        Node::rigid_body_3d("Body", RigidBody3D::new(shape)).with_position_3d(at),
    )
}

fn body(tree: &SceneTree, id: NodeId) -> &RigidBody3D {
    tree.rigid_body_3d(id).unwrap()
}

#[test]
fn fall_time_and_bounce_height() {
    let mut tree = undamped();
    let ground = floor(&mut tree);
    tree.static_body_3d_mut(ground).unwrap().bounce = 0.25;
    let height = G * 0.5;
    let id = spawn(&mut tree, Shape3D::sphere(0.5), Vec3::Y * (height + 0.5));
    tree.rigid_body_3d_mut(id).unwrap().bounce = 0.5;
    let dt = 1.0 / 120.0;
    let mut impact = None;
    let mut peak = 0.0f32;
    for step in 1..=240 {
        tree.physics_step(dt);
        let speed = body(&tree, id).linear_velocity.y;
        if speed > 0.0 {
            impact.get_or_insert(step as f32 * dt);
        }
        if impact.is_some() {
            peak = peak.max(tree.global_position_3d(id).y - 0.5);
        }
    }
    assert!((impact.unwrap() - (2.0 * height / G).sqrt()).abs() <= dt * 1.1);
    assert!(
        (peak - height * 0.75f32.powi(2)).abs() < G * dt * 1.5,
        "{peak}"
    );
    run(&mut tree, 600);
    assert!(body(&tree, id).sleeping);
}

fn ramp(angle: f32, shape: Shape3D) -> (SceneTree, NodeId, Vec3) {
    let mut tree = undamped();
    let ground = floor(&mut tree);
    tree.static_body_3d_mut(ground).unwrap().friction = 0.5;
    let turn = Quat::from_rotation_z(angle);
    tree.transform_3d_mut(ground).unwrap().rotation = turn;
    let id = spawn(&mut tree, shape, turn * Vec3::Y * 0.5);
    tree.transform_3d_mut(id).unwrap().rotation = turn;
    (tree, id, turn * Vec3::NEG_X)
}

#[test]
fn box_slides_above_the_friction_angle() {
    for degrees in [24.0f32, 30.0] {
        let angle = degrees.to_radians();
        let (mut tree, id, down) = ramp(angle, Shape3D::default());
        run(&mut tree, 60);
        let speed = body(&tree, id).linear_velocity.dot(down);
        let accel = G * (angle.sin() - 0.5 * angle.cos()).max(0.0);
        assert!(
            (speed - accel).abs() < 0.04,
            "{degrees} degrees, {speed} m/s"
        );
        if angle.tan() < 0.5 {
            assert!(body(&tree, id).sleeping);
        }
    }
}

#[test]
fn solid_ball_rolls_without_slipping() {
    let angle = 20.0f32.to_radians();
    let (mut tree, id, down) = ramp(angle, Shape3D::sphere(0.5));
    run(&mut tree, 60);
    let b = body(&tree, id);
    let v = b.linear_velocity.dot(down);
    assert!((v - G * angle.sin() * 5.0 / 7.0).abs() < 0.02, "{v}");
    assert!((b.angular_velocity.z * 0.5 - v).abs() < 0.01);
}

fn tower(tree: &mut SceneTree, n: usize) -> Vec<NodeId> {
    (0..n)
        .map(|i| spawn(tree, Shape3D::default(), Vec3::Y * (0.5 + i as f32 * 1.01)))
        .collect()
}

#[test]
fn ten_boxes_settle_and_wake_together() {
    let mut tree = SceneTree::new();
    floor(&mut tree);
    let ids = tower(&mut tree, 10);
    run(&mut tree, 360);
    for (i, &id) in ids.iter().enumerate() {
        let p = tree.global_position_3d(id);
        assert!(
            p.x.hypot(p.z) < 0.05 && (p.y - i as f32 - 0.5).abs() < 0.11,
            "{i} at {p}"
        );
        assert!(body(&tree, id).sleeping, "{i} awake at {p}");
    }
    let ball = spawn(&mut tree, Shape3D::sphere(0.5), vec3(-1.0, 9.5, 0.0));
    tree.apply_central_impulse_3d(ball, Vec3::X * 6.0);
    run(&mut tree, 2);
    assert!(ids.iter().all(|&id| !body(&tree, id).sleeping));
}

#[test]
fn pyramid_stands_and_replays_bit_for_bit() {
    let play = || {
        let mut tree = SceneTree::new();
        floor(&mut tree);
        let mut boxes = vec![];
        for y in 0..5 {
            let width = 5 - y;
            for x in 0..width {
                let at = vec3(
                    (x as f32 - (width - 1) as f32 / 2.0) * 1.04,
                    0.5 + y as f32 * 1.01,
                    0.0,
                );
                boxes.push((spawn(&mut tree, Shape3D::default(), at), at));
            }
        }
        run(&mut tree, 240);
        boxes
            .iter()
            .map(|&(id, at)| {
                let p = tree.global_position_3d(id);
                assert!(
                    at.distance(p) < 0.1 && body(&tree, id).sleeping,
                    "{at} -> {p}"
                );
                tree.global_transform_3d(id)
                    .to_cols_array()
                    .map(f32::to_bits)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(play(), play());
}

#[test]
fn capsules_rest_on_the_side_and_on_the_end() {
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::static_body_3d("Slab", Shape3D::new_box(vec3(12.0, 1.0, 12.0)))
            .with_position_3d(-Vec3::Y * 0.5),
    );
    let shape = Shape3D::capsule(0.5, 2.0);
    let side = spawn(&mut tree, shape, Vec3::Y * 3.0);
    tree.transform_3d_mut(side).unwrap().rotation =
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let end = spawn(&mut tree, shape, vec3(3.0, 3.0, 0.0));
    run(&mut tree, 180);
    for (id, y) in [(side, 0.5), (end, 1.0)] {
        let p = tree.global_position_3d(id);
        assert!((p.y - y).abs() < 0.015 && body(&tree, id).sleeping, "{p}");
    }
}

#[test]
fn a_fast_hit_conserves_momentum_and_either_rigid_mask_counts() {
    let mut tree = undamped();
    tree.physics_settings_3d_mut().gravity = Vec3::ZERO;
    let ball = spawn(&mut tree, Shape3D::sphere(0.1), Vec3::NEG_X * 1.1);
    let target = spawn(&mut tree, Shape3D::default(), Vec3::ZERO);
    let b = tree.rigid_body_3d_mut(ball).unwrap();
    b.mass = 0.25;
    b.collision_mask = 0;
    b.linear_velocity = Vec3::X * 30.0;
    b.bounce = 1.0;
    run(&mut tree, 3);
    let (v, w) = (
        body(&tree, ball).linear_velocity,
        body(&tree, target).linear_velocity,
    );
    assert!((v * 0.25 + w).abs_diff_eq(Vec3::X * 7.5, 1e-4));
    assert!(
        (w.x - 12.0).abs() < 1e-4 && (v.x + 18.0).abs() < 1e-4,
        "{v} {w}"
    );
}

#[test]
fn layers_and_immovable_bodies() {
    let mut tree = SceneTree::new();
    floor(&mut tree);
    let solid = spawn(&mut tree, Shape3D::default(), Vec3::Y * 2.0);
    tree.rigid_body_3d_mut(solid).unwrap().freeze = true;
    let top = spawn(&mut tree, Shape3D::default(), Vec3::Y * 4.0);
    let through = spawn(&mut tree, Shape3D::default(), vec3(3.0, 2.0, 0.0));
    tree.rigid_body_3d_mut(through).unwrap().collision_mask = 0;
    let character = tree.add_child(
        tree.root(),
        Node::character_body_3d("Player", CharacterBody3D::default())
            .with_position_3d(vec3(-3.0, 1.0, 0.0)),
    );
    let cap = spawn(&mut tree, Shape3D::sphere(0.5), vec3(-3.0, 3.0, 0.0));
    run(&mut tree, 120);
    assert_eq!(tree.global_position_3d(solid).y, 2.0);
    assert!((tree.global_position_3d(top).y - 3.0).abs() < 0.02);
    assert!(tree.global_position_3d(through).y < 0.0);
    assert_eq!(tree.global_position_3d(character).y, 1.0);
    assert!((tree.global_position_3d(cap).y - 2.5).abs() < 0.02);
}

#[test]
fn losing_a_support_wakes_the_whole_stack() {
    for change in 0..4 {
        let mut tree = SceneTree::new();
        let ground = floor(&mut tree);
        let ids = tower(&mut tree, 3);
        run(&mut tree, 120);
        assert!(ids.iter().all(|&id| body(&tree, id).sleeping));
        match change {
            0 => tree.queue_free(ground),
            1 => tree.transform_3d_mut(ground).unwrap().position.y = -2.0,
            2 => tree.static_body_3d_mut(ground).unwrap().collision_layer = 2,
            _ => tree.static_body_3d_mut(ground).unwrap().shape = Shape3D::new_box(Vec3::ZERO),
        }
        run(&mut tree, 1);
        assert!(
            ids.iter()
                .all(|&id| body(&tree, id).linear_velocity.y < -0.15)
        );
    }
}

#[test]
fn signals_can_free_the_other_body() {
    struct Recorder(Rc<RefCell<Vec<(String, NodeId)>>>);
    impl Script for Recorder {
        fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
            let other = args[0].as_node().unwrap();
            self.0.borrow_mut().push((method.into(), other));
            if method == "enter" {
                ctx.tree.queue_free(other);
            }
        }
    }
    let mut tree = SceneTree::new();
    let ground = floor(&mut tree);
    let log = Rc::new(RefCell::new(vec![]));
    let mut rb = RigidBody3D::default();
    rb.contact_monitor = true;
    let id = tree.add_child(
        tree.root(),
        Node::rigid_body_3d("Box", rb)
            .with_position_3d(Vec3::Y * 0.5)
            .with_script(Recorder(log.clone()))
            .with_connection(".", "body_entered", "enter")
            .with_connection(".", "body_exited", "exit"),
    );
    run(&mut tree, 1);
    assert_eq!(body(&tree, id).colliding_bodies(), &[ground]);
    assert!(!tree.is_alive(ground));
    run(&mut tree, 3);
    assert!(body(&tree, id).colliding_bodies().is_empty());
    assert_eq!(
        *log.borrow(),
        [("enter".into(), ground), ("exit".into(), ground)]
    );
}

#[test]
fn forces_last_one_step_and_use_scaled_world_inertia() {
    let mut tree = undamped();
    tree.physics_settings_3d_mut().gravity = Vec3::ZERO;
    let id = spawn(&mut tree, Shape3D::default(), Vec3::ZERO);
    let b = tree.rigid_body_3d_mut(id).unwrap();
    b.mass = 3.0;
    b.constant_force = Vec3::Z * 3.0;
    b.can_sleep = false;
    let t = tree.transform_3d_mut(id).unwrap();
    t.scale = vec3(1.0, 2.0, 3.0);
    let q = Quat::from_rotation_z(0.7);
    t.rotation = q;
    tree.apply_impulse_3d(id, q * Vec3::Z, q * Vec3::Y);
    // Unit torque impulse about local X, I = m (y² + z²) / 12.
    assert!(
        body(&tree, id)
            .angular_velocity
            .abs_diff_eq(q * Vec3::X * (4.0 / 13.0), 1e-5)
    );
    tree.apply_central_force_3d(id, Vec3::X * 3.0);
    tree.apply_torque_3d(id, q * Vec3::X * 3.25);
    run(&mut tree, 1);
    assert!(
        body(&tree, id)
            .angular_velocity
            .abs_diff_eq(q * Vec3::X * (4.0 / 13.0 + DT), 1e-5)
    );
    run(&mut tree, 59);
    assert!(
        body(&tree, id)
            .linear_velocity
            .abs_diff_eq(vec3(DT, 0.0, 4.0 / 3.0), 1e-5)
    );
    tree.rigid_body_3d_mut(id).unwrap().lock_rotation = true;
    tree.apply_torque_impulse_3d(id, Vec3::ONE);
    run(&mut tree, 1);
    assert_eq!(body(&tree, id).angular_velocity, Vec3::ZERO);
}

#[test]
fn scale_survives_a_turn_under_a_scaled_parent() {
    let mut tree = undamped();
    tree.physics_settings_3d_mut().gravity = Vec3::ZERO;
    let parent = tree.add_child(
        tree.root(),
        Node::node3d("Parent")
            .with_rotation_3d(Quat::from_rotation_x(1.3))
            .with_scale_3d(vec3(2.0, 1.5, 3.0)),
    );
    let scale = vec3(1.1, 0.7, 0.9);
    let id = tree.add_child(
        parent,
        Node::rigid_body_3d("Box", RigidBody3D::default()).with_scale_3d(scale),
    );
    let start = tree.global_rotation_3d(id);
    let b = tree.rigid_body_3d_mut(id).unwrap();
    b.linear_velocity = Vec3::X;
    b.angular_velocity = Vec3::Y;
    run(&mut tree, 60);
    assert_eq!(tree.transform_3d(id).unwrap().scale, scale);
    assert!(tree.global_position_3d(id).abs_diff_eq(Vec3::X, 1e-4));
    assert!(
        tree.global_rotation_3d(id)
            .dot(Quat::from_rotation_y(1.0) * start)
            .abs()
            > 0.99999
    );
    tree.transform_3d_mut(parent).unwrap().scale = Vec3::ZERO;
    run(&mut tree, 3);
    assert!(tree.transform_3d(id).unwrap().to_affine().is_finite());
}

#[test]
fn invalid_values_do_not_spread() {
    let mut tree = SceneTree::new();
    floor(&mut tree);
    let id = spawn(&mut tree, Shape3D::default(), Vec3::Y * 0.5);
    let other = spawn(&mut tree, Shape3D::default(), Vec3::Y * 1.5);
    let b = tree.rigid_body_3d_mut(other).unwrap();
    b.angular_velocity = Vec3::NAN;
    b.bounce = f32::NAN;
    b.friction = f32::INFINITY;
    b.constant_force = Vec3::INFINITY;
    tree.apply_torque_3d(id, Vec3::NAN);
    for mass in [1.0, 0.0, -1.0, f32::NAN, f32::INFINITY] {
        tree.rigid_body_3d_mut(other).unwrap().mass = mass;
        run(&mut tree, 2);
        assert!(
            tree.global_transform_3d(id).is_finite() && body(&tree, id).linear_velocity.is_finite()
        );
    }
}

#[test]
fn no_per_node_physics_work_without_bodies() {
    let cost = |n| {
        let mut tree = SceneTree::new();
        for i in 0..n {
            tree.add_child(tree.root(), Node::node3d(format!("Empty{i}")));
        }
        run(&mut tree, 3);
        let before = tree.counters();
        run(&mut tree, 10);
        tree.counters().since(before)
    };
    assert_eq!(cost(0), cost(1000));
}

#[test]
fn tilted_box_tumbles_and_settles_flat() {
    let mut tree = SceneTree::new();
    floor(&mut tree);
    let id = spawn(&mut tree, Shape3D::default(), Vec3::Y * 2.0);
    tree.transform_3d_mut(id).unwrap().rotation =
        Quat::from_rotation_x(0.5) * Quat::from_rotation_y(0.2);
    let mut spun = false;
    for _ in 0..300 {
        run(&mut tree, 1);
        spun |= body(&tree, id).angular_velocity.length() > 0.5;
    }
    assert!(spun && body(&tree, id).sleeping);
    let q = tree.global_rotation_3d(id);
    assert!((q.inverse() * Vec3::Y).abs().max_element() > 0.999);
    assert!((tree.global_position_3d(id).y - 0.5).abs() < 0.02);
}

#[test]
fn changing_a_floor_wakes_only_its_island() {
    let mut tree = SceneTree::new();
    let ground = floor(&mut tree);
    let id = spawn(&mut tree, Shape3D::default(), Vec3::Y * 0.5);
    let separate = spawn(&mut tree, Shape3D::default(), Vec3::X * 4.0 + Vec3::Y * 0.5);
    tree.rigid_body_3d_mut(separate).unwrap().can_sleep = false;
    run(&mut tree, 90);
    assert!(body(&tree, id).sleeping && !body(&tree, separate).sleeping);
    tree.static_body_3d_mut(ground).unwrap().friction = 0.0;
    run(&mut tree, 1);
    assert!(!body(&tree, id).sleeping);
}

#[test]
fn angular_and_linear_damping_precede_forces() {
    let mut tree = SceneTree::new();
    let id = spawn(&mut tree, Shape3D::sphere(1.0), Vec3::ZERO);
    let b = tree.rigid_body_3d_mut(id).unwrap();
    b.linear_damp = 0.9;
    b.angular_damp = 1.9;
    b.angular_velocity = Vec3::Y;
    b.linear_velocity = Vec3::X;
    tree.apply_torque_3d(id, Vec3::Z * 0.4);
    run(&mut tree, 1);
    let b = body(&tree, id);
    assert!(
        b.angular_velocity
            .abs_diff_eq(vec3(0.0, 1.0 - 2.0 * DT, DT), 1e-6)
    );
    assert!(
        b.linear_velocity
            .abs_diff_eq(vec3(1.0 - DT, -G * DT, 0.0), 1e-6)
    );
}

#[test]
fn capsule_inertia_includes_both_caps() {
    let mut tree = SceneTree::new();
    let id = spawn(&mut tree, Shape3D::capsule(1.0, 4.0), Vec3::ZERO);
    // Unit density rescaled to 5 kg gives the cylinder 3 kg, each cap 1 kg.
    tree.rigid_body_3d_mut(id).unwrap().mass = 5.0;
    let along = 1.5 + 2.0 * 0.4;
    let across = 3.0 * (0.25 + 1.0 / 3.0) + 2.0 * (0.4 + 1.0 + 0.75);
    tree.apply_torque_impulse_3d(id, vec3(across, along, across));
    assert!(
        body(&tree, id)
            .angular_velocity
            .abs_diff_eq(Vec3::ONE, 1e-5)
    );
}

#[test]
fn moving_static_floor_carries_a_sleeping_box() {
    let mut tree = SceneTree::new();
    let ground = floor(&mut tree);
    let id = spawn(&mut tree, Shape3D::default(), Vec3::Y * 0.5);
    run(&mut tree, 90);
    assert!(body(&tree, id).sleeping);
    for _ in 0..60 {
        tree.transform_3d_mut(ground).unwrap().position.x += DT;
        run(&mut tree, 1);
    }
    // One second at 1 m/s, less the time it takes friction to catch up.
    let x = tree.global_position_3d(id).x;
    assert!((x - (1.0 - 0.5 / G)).abs() < 0.03, "{x}");
}

#[test]
fn pressure_does_not_start_a_bounce() {
    for shape in [Shape3D::sphere(0.5), Shape3D::default()] {
        for (force, bounce) in [(100.0, 1.0), (100.0, 0.5), (50.0, 0.8)] {
            let mut tree = SceneTree::new();
            floor(&mut tree);
            let id = spawn(&mut tree, shape, Vec3::Y * 0.5);
            let b = tree.rigid_body_3d_mut(id).unwrap();
            b.constant_force = -Vec3::Y * force;
            b.bounce = bounce;
            for _ in 0..120 {
                run(&mut tree, 1);
                assert!(body(&tree, id).linear_velocity.length() < 0.001);
                assert!((tree.global_position_3d(id).y - 0.5).abs() < 0.001);
            }
            assert!(body(&tree, id).sleeping);
        }
    }
    let mut tree = SceneTree::new();
    floor(&mut tree);
    let id = spawn(&mut tree, Shape3D::default(), Vec3::Y * 0.5);
    tree.rigid_body_3d_mut(id).unwrap().bounce = 1.0;
    tree.apply_force_3d(id, Vec3::NEG_Y * 100.0, Vec3::X * 0.2);
    run(&mut tree, 1);
    assert!(body(&tree, id).linear_velocity.length() < 0.001);
    assert!(body(&tree, id).angular_velocity.length() < 0.001);
}

#[test]
fn slow_conveyor_and_lift_keep_their_pile_awake_until_they_stop() {
    for axis in [Vec3::X, Vec3::Y] {
        let mut tree = SceneTree::new();
        let ground = floor(&mut tree);
        let ids = tower(&mut tree, 2);
        run(&mut tree, 120);
        let start = tree.global_position_3d(ids[1]);
        for _ in 0..600 {
            tree.transform_3d_mut(ground).unwrap().position += axis * (0.05 * DT);
            run(&mut tree, 1);
            assert!(ids.iter().all(|&id| !body(&tree, id).sleeping));
        }
        let travel = tree.global_position_3d(ids[1]) - start;
        assert!(travel.abs_diff_eq(axis * 0.5, 0.005), "{travel}");
        run(&mut tree, 120);
        assert!(ids.iter().all(|&id| body(&tree, id).sleeping));
    }
}

#[test]
fn putting_a_moving_body_to_sleep_clears_its_motion_until_a_new_push() {
    let mut tree = SceneTree::new();
    let id = spawn(&mut tree, Shape3D::default(), Vec3::Y * 50.0);
    tree.apply_torque_impulse_3d(id, Vec3::X);
    run(&mut tree, 30);
    let at = tree.global_transform_3d(id);
    tree.rigid_body_3d_mut(id).unwrap().sleeping = true;
    run(&mut tree, 30);
    assert_eq!(tree.global_transform_3d(id), at);
    assert!(body(&tree, id).sleeping);
    assert_eq!(body(&tree, id).linear_velocity, Vec3::ZERO);
    assert_eq!(body(&tree, id).angular_velocity, Vec3::ZERO);
    tree.rigid_body_3d_mut(id).unwrap().linear_velocity = Vec3::X;
    run(&mut tree, 1);
    assert!(!body(&tree, id).sleeping && tree.global_position_3d(id).x > 0.0);
}

#[test]
fn a_sleeping_boulder_stays_on_its_slope_until_the_ground_moves() {
    let mut tree = SceneTree::new();
    let slope = floor(&mut tree);
    let turn = Quat::from_rotation_z(0.9);
    tree.transform_3d_mut(slope).unwrap().rotation = turn;
    let at = turn * Vec3::Y * 0.5;
    let id = spawn(&mut tree, Shape3D::sphere(0.5), at);
    tree.rigid_body_3d_mut(id).unwrap().sleeping = true;
    run(&mut tree, 60);
    assert!(body(&tree, id).sleeping);
    assert_eq!(tree.global_position_3d(id), at);
    assert_eq!(body(&tree, id).colliding_bodies(), &[slope]);
    tree.transform_3d_mut(slope).unwrap().position.y = -2.0;
    run(&mut tree, 1);
    assert!(!body(&tree, id).sleeping && tree.global_position_3d(id).y < at.y);
}

#[test]
fn thawing_starts_from_rest() {
    let mut tree = SceneTree::new();
    let id = spawn(&mut tree, Shape3D::default(), Vec3::Y * 50.0);
    tree.apply_torque_impulse_3d(id, Vec3::Z);
    run(&mut tree, 60);
    let at = tree.global_transform_3d(id);
    tree.rigid_body_3d_mut(id).unwrap().freeze = true;
    run(&mut tree, 60);
    assert_eq!(tree.global_transform_3d(id), at);
    assert_eq!(
        tree.body_velocity_3d(id, at.translation + Vec3::X),
        Vec3::ZERO
    );
    tree.rigid_body_3d_mut(id).unwrap().freeze = false;
    run(&mut tree, 1);
    assert_eq!(body(&tree, id).angular_velocity, Vec3::ZERO);
    assert_eq!(body(&tree, id).linear_velocity, Vec3::NEG_Y * (G * DT));
}

#[test]
fn nearly_flat_crossed_beams_settle() {
    for (tilt, yaw) in [(0.002, 0.0), (0.01, 0.0), (0.03, 0.0), (0.01, 0.4)] {
        let mut tree = SceneTree::new();
        tree.add_child(
            tree.root(),
            Node::static_body_3d("Beam", Shape3D::new_box(vec3(0.5, 0.2, 4.0)))
                .with_rotation_3d(Quat::from_rotation_x(tilt)),
        );
        let id = spawn(
            &mut tree,
            Shape3D::new_box(vec3(4.0, 0.2, 0.5)),
            Vec3::Y * 0.21,
        );
        tree.transform_3d_mut(id).unwrap().rotation = Quat::from_rotation_y(yaw);
        run(&mut tree, 300);
        let p = tree.global_position_3d(id);
        assert!(
            body(&tree, id).sleeping && (p.y - 0.2).abs() < 0.015,
            "{tilt} {yaw} {p} {:?}",
            body(&tree, id)
        );
    }
}

fn log_on_slab(radius: f32, height: f32, y: f32, tilt: f32) -> (SceneTree, NodeId) {
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::static_body_3d("Ground", Shape3D::new_box(vec3(10.0, 1.0, 10.0)))
            .with_position_3d(Vec3::NEG_Y * 0.5),
    );
    let id = spawn(&mut tree, Shape3D::capsule(radius, height), Vec3::Y * y);
    tree.transform_3d_mut(id).unwrap().rotation =
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2 + tilt);
    (tree, id)
}

#[test]
fn tilted_logs_settle_on_boxes_and_on_other_logs() {
    for (r, h) in [(0.05, 1.0), (0.1, 1.0), (0.2, 1.5)] {
        let (mut tree, id) = log_on_slab(r, h, r + 0.01, 0.01);
        run(&mut tree, 240);
        let y = tree.global_position_3d(id).y;
        assert!(
            body(&tree, id).sleeping && (y - r).abs() <= 0.0101,
            "{r} {y} {:?}",
            body(&tree, id)
        );
    }
    let mut tree = SceneTree::new();
    let shape = Shape3D::capsule(0.1, 1.0);
    let flat = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    for z in [-0.1, 0.1] {
        tree.add_child(
            tree.root(),
            Node::static_body_3d("Base", shape)
                .with_position_3d(Vec3::Z * z)
                .with_rotation_3d(flat),
        );
    }
    let id = spawn(&mut tree, shape, Vec3::Y * 0.19);
    tree.transform_3d_mut(id).unwrap().rotation = Quat::from_rotation_z(0.002) * flat;
    run(&mut tree, 300);
    assert!(body(&tree, id).sleeping, "{:?}", body(&tree, id));
    assert!((tree.global_position_3d(id).y - 0.03f32.sqrt()).abs() < 0.015);
}

#[test]
fn deep_horizontal_log_landings_do_not_spin() {
    for y in [1.0, 2.5, 4.0] {
        let (mut tree, id) = log_on_slab(0.05, 1.0, y, 0.0);
        for _ in 0..180 {
            run(&mut tree, 1);
            let spin = body(&tree, id).angular_velocity.length();
            assert!(spin < 0.01, "{y}: {spin}");
        }
        assert!(body(&tree, id).sleeping);
        assert!((tree.global_position_3d(id).y - 0.05).abs() <= 0.0101);
    }
}

#[test]
fn a_plank_across_another_comes_to_rest() {
    let mut tree = SceneTree::new();
    floor(&mut tree);
    let plank = Shape3D::new_box(vec3(3.0, 0.08, 0.3));
    let ids = [
        (vec3(0.75, 0.6, 0.52), vec3(-0.13, -1.76, -0.16)),
        (vec3(0.22, 0.9, 0.83), vec3(-0.17, 1.04, 0.16)),
    ]
    .map(|(at, turn)| {
        let id = spawn(&mut tree, plank, at);
        tree.transform_3d_mut(id).unwrap().rotation = Quat::from_scaled_axis(turn);
        id
    });
    run(&mut tree, 300);
    for id in ids {
        assert!(body(&tree, id).sleeping);
    }
}

#[test]
fn a_bounce_gives_no_energy() {
    // At 30 steps per second a ball is deep in the floor when it bounces.
    let dt = 1.0 / 30.0;
    let mut tree = undamped();
    floor(&mut tree);
    let id = spawn(&mut tree, Shape3D::sphere(0.5), Vec3::Y * 1.5);
    tree.rigid_body_3d_mut(id).unwrap().bounce = 1.0;
    let mut peak = 0.0f32;
    for step in 0..900 {
        tree.physics_step(dt);
        if step > 20 {
            peak = peak.max(tree.global_position_3d(id).y);
        }
    }
    assert!(peak < 1.52, "{peak}");

    let mut tree = SceneTree::new();
    floor(&mut tree);
    let id = spawn(&mut tree, Shape3D::sphere(0.5), Vec3::Y * 1.5);
    tree.rigid_body_3d_mut(id).unwrap().bounce = 0.9;
    for _ in 0..450 {
        tree.physics_step(dt);
    }
    assert!(body(&tree, id).sleeping);
}

#[test]
fn a_monitor_switched_on_late_reports_what_is_touched() {
    struct Log(Rc<RefCell<Vec<String>>>);
    impl Script for Log {
        fn on_signal(&mut self, _: &mut Ctx, method: &str, _: &[Variant]) {
            self.0.borrow_mut().push(method.into());
        }
    }
    let log = Rc::new(RefCell::new(vec![]));
    let mut tree = undamped();
    floor(&mut tree);
    let id = tree.add_child(
        tree.root(),
        Node::rigid_body_3d("Body", RigidBody3D::default())
            .with_position_3d(Vec3::Y * 0.5)
            .with_script(Log(log.clone()))
            .with_connection(".", "body_entered", "enter")
            .with_connection(".", "body_exited", "exit"),
    );
    run(&mut tree, 10);
    tree.rigid_body_3d_mut(id).unwrap().contact_monitor = true;
    run(&mut tree, 10);
    tree.apply_central_impulse_3d(id, Vec3::Y * 5.0);
    run(&mut tree, 10);
    assert_eq!(*log.borrow(), ["enter", "exit"]);
}

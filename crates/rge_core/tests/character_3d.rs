//! `CharacterBody3D` movement, collisions, corners, ceilings, platforms, layers
//! and parent transforms.

use std::f32::consts::{FRAC_PI_2, PI};

use rge_core::prelude::*;
use rge_core::{MotionMode, PlatformOnLeave};

const DT: f32 = 1.0 / 60.0;
const GRAVITY: f32 = 9.8;

fn spawn_char(tree: &mut SceneTree, body: CharacterBody3D, pos: Vec3) -> NodeId {
    let id = tree.add_child(
        tree.root(),
        Node::character_body_3d("Player", body).with_position_3d(pos),
    );
    tree.flush_ready();
    id
}

fn step_walk(tree: &mut SceneTree, id: NodeId, horiz: Vec3) {
    let b = tree.character_body_3d_mut(id).unwrap();
    b.velocity.x = horiz.x;
    b.velocity.z = horiz.z;
    b.velocity.y -= GRAVITY * DT;
    tree.move_and_slide_3d(id, DT);
}

#[test]
fn falls_and_lands_with_safe_margin() {
    for (is_boundary, safe_margin) in [(true, 0.001_f32), (false, 0.001), (false, 0.05)] {
        let mut tree = SceneTree::new();
        let root = tree.root();
        if is_boundary {
            tree.add_child(
                root,
                Node::static_body_3d("Floor", Shape3D::world_boundary()),
            );
        } else {
            tree.add_child(
                root,
                Node::static_body_3d("Floor", Shape3D::new_box(vec3(20.0, 2.0, 20.0)))
                    .with_position_3d(vec3(0.0, -1.0, 0.0)),
            );
        }
        let mut cb = CharacterBody3D::new(Shape3D::capsule(0.5, 2.0));
        cb.safe_margin = safe_margin;
        // Bottom starts at y = 4.0 above floor y = 0.0.
        // Fall time sqrt(2 * (4.0 - safe_margin) / 9.8) ≈ 0.903 s (54 frames).
        let p = spawn_char(&mut tree, cb, vec3(0.0, 5.0, 0.0));

        for _ in 0..48 {
            step_walk(&mut tree, p, Vec3::ZERO);
        }
        assert!(
            !tree.character_body_3d(p).unwrap().is_on_floor(),
            "should still be falling at 0.8s"
        );
        for _ in 0..18 {
            step_walk(&mut tree, p, Vec3::ZERO);
        }
        let b = tree.character_body_3d(p).unwrap();
        assert!(b.is_on_floor(), "should have landed by 1.1s");
        assert!((b.floor_normal() - Vec3::Y).length() < 1e-4);
        assert!(b.velocity.y.abs() < 1e-4, "vy = {}", b.velocity.y);
        let bottom = tree.global_position_3d(p).y - 1.0;
        assert!(
            (bottom - safe_margin).abs() < 2e-3,
            "boundary={is_boundary} margin={safe_margin}: bottom={bottom}"
        );
        // Stays on floor frame after frame.
        for _ in 0..30 {
            step_walk(&mut tree, p, Vec3::ZERO);
            assert!(tree.character_body_3d(p).unwrap().is_on_floor());
        }
    }
}

#[test]
fn walks_over_seams_of_box_floor_at_constant_speed() {
    let shapes = [
        (Shape3D::capsule(0.4, 1.8), 0.9_f32, Quat::IDENTITY),
        (Shape3D::sphere(0.5), 0.5, Quat::IDENTITY),
        (Shape3D::new_box(vec3(0.8, 1.8, 0.8)), 0.9, Quat::IDENTITY),
        (
            Shape3D::new_box(vec3(0.8, 1.8, 0.8)),
            0.9,
            Quat::from_rotation_y(0.4),
        ),
    ];

    for (idx, (shape, half_h, rot)) in shapes.into_iter().enumerate() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        // 10 boxes lying flat side by side with seams at x = 0, 2, 4, ..., 16.
        for i in 0..10 {
            let x = -1.0 + i as f32 * 2.0;
            tree.add_child(
                root,
                Node::static_body_3d(format!("Tile{i}"), Shape3D::new_box(vec3(2.0, 1.0, 10.0)))
                    .with_position_3d(vec3(x, -0.5, 0.0)),
            );
        }
        let id = tree.add_child(
            root,
            Node::character_body_3d("Walker", CharacterBody3D::new(shape)).with_transform_3d(
                Transform3D {
                    position: vec3(-1.0, half_h + 0.001, 0.0),
                    rotation: rot,
                    scale: Vec3::ONE,
                },
            ),
        );
        tree.flush_ready();

        // Settle onto the first box, then walk across 6 seams for 2.0 seconds at 5 m/s.
        for _ in 0..5 {
            step_walk(&mut tree, id, Vec3::ZERO);
        }
        let start_x = tree.global_position_3d(id).x;
        let speed = 5.0;
        let frames = 120;
        for f in 0..frames {
            step_walk(&mut tree, id, vec3(speed, 0.0, 0.0));
            let b = tree.character_body_3d(id).unwrap();
            assert!(b.is_on_floor(), "shape {idx} frame {f}: left floor");
            assert!(
                !b.is_on_wall(),
                "shape {idx} frame {f}: caught on seam wall {:?}",
                b.wall_normal()
            );
            assert!(
                (b.real_velocity().x - speed).abs() < 0.05,
                "shape {idx} frame {f}: speed dipped to {}",
                b.real_velocity().x
            );
        }
        let dist = tree.global_position_3d(id).x - start_x;
        let expected = speed * frames as f32 * DT;
        assert!(
            (dist - expected).abs() < 0.02,
            "shape {idx}: travelled {dist} vs {expected}"
        );
    }
}

#[test]
fn walls_at_all_angles() {
    for deg in [0.0_f32, 15.0, 30.0, 45.0, 60.0, 75.0, 90.0, 135.0, 210.0] {
        let mut tree = SceneTree::new();
        let root = tree.root();
        tree.add_child(
            root,
            Node::static_body_3d("Floor", Shape3D::world_boundary()),
        );
        let yaw = deg.to_radians();
        let wall_normal = Quat::from_rotation_y(yaw) * Vec3::Z;
        let wall_tangent = Quat::from_rotation_y(yaw) * Vec3::X;
        // Place the wall 2 m away in `-wall_normal`, facing `+wall_normal`.
        let wall_pos = -wall_normal * 2.5 + vec3(0.0, 2.0, 0.0);
        tree.add_child(
            root,
            Node::static_body_3d("Wall", Shape3D::new_box(vec3(20.0, 4.0, 1.0))).with_transform_3d(
                Transform3D {
                    position: wall_pos,
                    rotation: Quat::from_rotation_y(yaw),
                    scale: Vec3::ONE,
                },
            ),
        );
        let p = spawn_char(
            &mut tree,
            CharacterBody3D::new(Shape3D::capsule(0.4, 1.8)),
            vec3(0.0, 0.901, 0.0),
        );
        // Walk at 45 degrees into the wall.
        let speed = 6.0;
        let walk = (-wall_normal + wall_tangent).normalize() * speed;
        for _ in 0..90 {
            step_walk(&mut tree, p, walk);
        }
        let b = tree.character_body_3d(p).unwrap();
        assert!(b.is_on_wall() && b.is_on_floor(), "deg {deg}");
        assert!(
            (b.wall_normal() - wall_normal).length() < 1e-3,
            "deg {deg}: normal {} vs {wall_normal}",
            b.wall_normal()
        );
        // Stopped in front of the wall face (wall surface is at -2.0 along wall_normal).
        let signed_from_wall = tree.global_position_3d(p).dot(wall_normal) + 2.0;
        assert!(
            (signed_from_wall - 0.4).abs() < 0.01,
            "deg {deg}: dist from wall {signed_from_wall}"
        );
        // Sliding along the wall at `speed * cos(45°)`.
        let along = b.real_velocity().dot(wall_tangent);
        let expected_along = speed * std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            (along - expected_along).abs() < 0.1,
            "deg {deg}: slide speed {along} vs {expected_along}"
        );
    }
}

#[test]
fn inner_corners_do_not_shake_or_slip_through() {
    // Test both a 90-degree corner and a tight 60-degree acute corner.
    for (half_angle_deg, shape) in [
        (45.0_f32, Shape3D::capsule(0.4, 1.8)),
        (30.0_f32, Shape3D::capsule(0.4, 1.8)),
        (30.0_f32, Shape3D::new_box(vec3(0.8, 1.8, 0.8))),
    ] {
        let mut tree = SceneTree::new();
        let root = tree.root();
        tree.add_child(
            root,
            Node::static_body_3d("Floor", Shape3D::world_boundary()),
        );
        // Two walls meeting in a V whose apex is at (0, 0, -3) and opens toward +Z.
        let a = half_angle_deg.to_radians();
        let apex = vec3(0.0, 2.0, -3.0);
        let left_dir = vec3(-a.sin(), 0.0, a.cos());
        let right_dir = vec3(a.sin(), 0.0, a.cos());
        let left_normal = vec3(a.cos(), 0.0, a.sin());
        let right_normal = vec3(-a.cos(), 0.0, a.sin());
        for (name, dir, normal, yaw) in [
            ("Left", left_dir, left_normal, -a),
            ("Right", right_dir, right_normal, a),
        ] {
            let center = apex + dir * 5.0 - normal * 0.5;
            tree.add_child(
                root,
                Node::static_body_3d(name, Shape3D::new_box(vec3(1.0, 4.0, 12.0)))
                    .with_transform_3d(Transform3D {
                        position: center,
                        rotation: Quat::from_rotation_y(yaw),
                        scale: Vec3::ONE,
                    }),
            );
        }
        let p = spawn_char(
            &mut tree,
            CharacterBody3D::new(shape),
            vec3(0.0, 0.901, 1.0),
        );
        // Push hard straight into the corner apex along -Z, then slightly off-axis.
        for _ in 0..90 {
            step_walk(&mut tree, p, vec3(0.5, 0.0, -8.0));
        }
        let settled = tree.global_position_3d(p);
        // Must remain strictly in front of the apex (z > -3.0) and on the inside of both walls.
        assert!(
            settled.z > -3.0,
            "angle {half_angle_deg}: slipped through corner to {settled}"
        );
        assert!(
            (settled - apex).dot(left_normal) > 0.35 && (settled - apex).dot(right_normal) > 0.35,
            "angle {half_angle_deg}: penetrated corner walls at {settled}"
        );
        // No shaking over the next 30 frames.
        for f in 0..30 {
            step_walk(&mut tree, p, vec3(0.5, 0.0, -8.0));
            let cur = tree.global_position_3d(p);
            assert!(
                cur.distance(settled) < 1e-3,
                "angle {half_angle_deg} frame {f}: shaking from {settled} to {cur}"
            );
        }
    }
}

#[test]
fn ceilings_with_both_settings_of_slide_on_ceiling() {
    // 1. Flat ceiling: straight jump stops cleanly at the ceiling with upward velocity removed.
    {
        let mut tree = SceneTree::new();
        let root = tree.root();
        tree.add_child(
            root,
            Node::static_body_3d("Ceiling", Shape3D::new_box(vec3(10.0, 1.0, 10.0)))
                .with_position_3d(vec3(0.0, 3.5, 0.0)),
        );
        let p = spawn_char(
            &mut tree,
            CharacterBody3D::new(Shape3D::capsule(0.4, 1.8)),
            vec3(0.0, 1.5, 0.0),
        );
        tree.character_body_3d_mut(p).unwrap().velocity = vec3(0.0, 6.0, 0.0);
        // Top is at y = 2.4, ceiling bottom is at y = 3.0 -> 0.6 m at 0.1 m/frame = 6 frames.
        let mut hit_frame = None;
        for frame in 1..=10 {
            tree.move_and_slide_3d(p, DT);
            if hit_frame.is_none() && tree.character_body_3d(p).unwrap().is_on_ceiling() {
                hit_frame = Some(frame);
            }
        }
        assert_eq!(hit_frame, Some(6));
        let top = tree.global_position_3d(p).y + 0.9;
        assert!((top - 3.0).abs() < 0.01, "top at {top}");
        assert!(tree.character_body_3d(p).unwrap().velocity.y <= 1e-4);
    }

    // 2. Sloped ceiling (30 deg): slide_on_ceiling=true slides up-sideways, false bonks straight down.
    let mut results = Vec::new();
    for slide_on_ceiling in [true, false] {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let tilt = 30f32.to_radians();
        tree.add_child(
            root,
            Node::static_body_3d("SlopedCeiling", Shape3D::new_box(vec3(10.0, 0.5, 10.0)))
                .with_transform_3d(Transform3D {
                    position: vec3(0.0, 3.0, 0.0),
                    rotation: Quat::from_rotation_z(tilt),
                    scale: Vec3::ONE,
                }),
        );
        let mut cb = CharacterBody3D::new(Shape3D::sphere(0.5));
        cb.slide_on_ceiling = slide_on_ceiling;
        cb.velocity = vec3(0.0, 10.0, 0.0);
        let p = spawn_char(&mut tree, cb, vec3(0.0, 1.5, 0.0));
        let mut saw_ceiling = false;
        let mut max_y = 0.0_f32;
        for _ in 0..30 {
            tree.character_body_3d_mut(p).unwrap().velocity.y -= GRAVITY * DT;
            tree.move_and_slide_3d(p, DT);
            if tree.character_body_3d(p).unwrap().is_on_ceiling() {
                saw_ceiling = true;
            }
            max_y = max_y.max(tree.global_position_3d(p).y);
        }
        assert!(saw_ceiling, "slide_on_ceiling={slide_on_ceiling}");
        results.push((tree.global_position_3d(p).x, max_y));
    }
    let (slide_x, slide_max_y) = results[0];
    let (bonk_x, bonk_max_y) = results[1];
    // Physics: hitting a 30-deg ceiling at y = 3 - 0.75 / cos(30°) = 2.134 m with
    // v_hit = sqrt(100 - 2 * 9.8 * 0.634) = 9.36 m/s projects to vertical speed
    // v_y = v_hit * sin(30°) * cos(30°) = 4.05 * 0.577 = 2.34 m/s, giving an
    // extra parabolic rise v_y^2 / (2g) ≈ 0.279 m above the bonk height.
    let v_hit = (100.0 - 2.0 * GRAVITY * (2.134 - 1.5)).sqrt();
    let tilt = 30f32.to_radians();
    let v_slide_y = v_hit * tilt.sin() * tilt.sin();
    let expected_extra_rise = v_slide_y * v_slide_y / (2.0 * GRAVITY);
    assert!(
        slide_x > 1.5 && ((slide_max_y - bonk_max_y) - expected_extra_rise).abs() < 0.05,
        "slide_on_ceiling=true: slide=({slide_x}, {slide_max_y}) bonk=({bonk_x}, {bonk_max_y}) expected_rise={expected_extra_rise}"
    );
    assert!(
        bonk_x.abs() < 1e-3,
        "slide_on_ceiling=false should fall straight down: bonk_x={bonk_x}"
    );
}

#[test]
fn jumps_reach_physics_apex_and_land() {
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::static_body_3d("Floor", Shape3D::world_boundary()),
    );
    let mut cb = CharacterBody3D::new(Shape3D::capsule(0.4, 1.8));
    cb.floor_snap_length = 0.25;
    let p = spawn_char(&mut tree, cb, vec3(0.0, 0.901, 0.0));
    for _ in 0..10 {
        step_walk(&mut tree, p, Vec3::ZERO);
    }
    assert!(tree.character_body_3d(p).unwrap().is_on_floor());

    let y0 = tree.global_position_3d(p).y;
    let v0 = 6.0_f32;
    tree.character_body_3d_mut(p).unwrap().velocity.y = v0;

    let mut peak = y0;
    let mut left_ground = false;
    let mut landed = false;
    for frame in 1..=120 {
        tree.character_body_3d_mut(p).unwrap().velocity.y -= GRAVITY * DT;
        tree.move_and_slide_3d(p, DT);
        let y = tree.global_position_3d(p).y;
        peak = peak.max(y);
        let on_floor = tree.character_body_3d(p).unwrap().is_on_floor();
        if frame == 1 {
            assert!(!on_floor, "jump must detach even with floor_snap_length");
            left_ground = true;
        }
        if frame > 10 && on_floor {
            landed = true;
            break;
        }
    }
    assert!(left_ground && landed);
    let expected_rise = v0 * v0 / (2.0 * GRAVITY);
    let actual_rise = peak - y0;
    assert!(
        (actual_rise - expected_rise).abs() < 0.08,
        "jump rise {actual_rise} vs v0^2/(2g) = {expected_rise}"
    );
}

#[test]
fn floating_mode_with_wall_min_slide_angle() {
    let min_angle = 20f32.to_radians();
    // 10 deg from normal (< 20 deg): stops without sliding.
    // 35 deg from normal (> 20 deg): slides at constant speed.
    for (angle_deg, should_slide) in [(10.0_f32, false), (35.0, true)] {
        let mut tree = SceneTree::new();
        tree.add_child(
            tree.root(),
            Node::static_body_3d("Wall", Shape3D::new_box(vec3(20.0, 10.0, 1.0)))
                .with_position_3d(vec3(0.0, 0.0, -2.5)),
        );
        let mut cb = CharacterBody3D::new(Shape3D::sphere(0.5));
        cb.motion_mode = MotionMode::Floating;
        cb.wall_min_slide_angle = min_angle;
        let speed = 6.0;
        let a = angle_deg.to_radians();
        cb.velocity = vec3(speed * a.sin(), 0.0, -speed * a.cos());
        let p = spawn_char(&mut tree, cb, vec3(0.0, 0.0, -1.49));

        for _ in 0..30 {
            tree.move_and_slide_3d(p, DT);
        }
        let b = tree.character_body_3d(p).unwrap();
        assert!(b.is_on_wall() && !b.is_on_floor(), "angle {angle_deg}");
        let pos = tree.global_position_3d(p);
        if should_slide {
            // Constant speed in Floating mode: moves at full `speed` along X.
            let expected_x = speed * 30.0 * DT;
            assert!(
                (pos.x - expected_x).abs() < 0.15,
                "angle {angle_deg}: x={} vs constant-speed {expected_x}",
                pos.x
            );
            assert!(
                (b.real_velocity().length() - speed).abs() < 0.1,
                "real speed {}",
                b.real_velocity().length()
            );
        } else {
            assert!(
                pos.x.abs() < 0.05,
                "angle {angle_deg}: should not slide, got x={}",
                pos.x
            );
        }
    }
}

#[test]
fn rides_moving_static_platform_and_keeps_velocity_on_leave() {
    for mode in [
        PlatformOnLeave::AddVelocity,
        PlatformOnLeave::AddUpwardVelocity,
        PlatformOnLeave::DoNothing,
    ] {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let plat = tree.add_child(
            root,
            Node::static_body_3d("Plat", Shape3D::new_box(vec3(6.0, 0.5, 6.0)))
                .with_position_3d(vec3(0.0, 10.0, 0.0)),
        );
        let mut cb = CharacterBody3D::new(Shape3D::capsule(0.4, 1.8));
        cb.platform_on_leave = mode;
        let p = spawn_char(&mut tree, cb, vec3(0.0, 11.151, 0.0));
        // Land on the platform while stationary, then ride it as it moves at (4, -2, 0).
        tree.physics_step(DT);
        step_walk(&mut tree, p, Vec3::ZERO);
        assert!(tree.character_body_3d(p).unwrap().is_on_floor(), "{mode:?}");

        let plat_v = vec3(4.0, -2.0, 0.0);
        for _ in 0..30 {
            tree.transform_3d_mut(plat).unwrap().position += plat_v * DT;
            tree.physics_step(DT);
            step_walk(&mut tree, p, Vec3::ZERO);
        }
        let b = tree.character_body_3d(p).unwrap();
        assert!(b.is_on_floor(), "{mode:?}");
        assert!(
            (b.platform_velocity() - plat_v).length() < 0.05,
            "{mode:?}: platform_velocity {:?}",
            b.platform_velocity()
        );
        let carried_x = tree.global_position_3d(p).x;
        let expected_x = plat_v.x * 30.0 * DT;
        assert!(
            (carried_x - expected_x).abs() < 0.05,
            "{mode:?}: carried to x={carried_x} vs {expected_x}"
        );

        // Jump straight up off the moving platform.
        tree.transform_3d_mut(plat).unwrap().position += plat_v * DT;
        tree.physics_step(DT);
        tree.character_body_3d_mut(p).unwrap().velocity = vec3(0.0, 6.0, 0.0);
        tree.move_and_slide_3d(p, DT);
        let b = tree.character_body_3d(p).unwrap();
        assert!(!b.is_on_floor(), "{mode:?}: left platform");
        let expected_v = match mode {
            PlatformOnLeave::AddVelocity => vec3(4.0, 4.0, 0.0),
            PlatformOnLeave::AddUpwardVelocity => vec3(4.0, 6.0, 0.0),
            PlatformOnLeave::DoNothing => vec3(0.0, 6.0, 0.0),
        };
        assert!(
            (b.velocity - expected_v).length() < 0.05,
            "{mode:?}: velocity {:?} vs {expected_v:?}",
            b.velocity
        );
    }
}

#[test]
fn rides_turning_platform_in_circular_arc() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let disk = tree.add_child(
        root,
        Node::static_body_3d("Carousel", Shape3D::new_box(vec3(8.0, 0.5, 8.0))),
    );
    let p = spawn_char(
        &mut tree,
        CharacterBody3D::new(Shape3D::capsule(0.4, 1.8)),
        vec3(2.0, 1.151, 0.0),
    );
    // Land on the stationary disk first.
    tree.physics_step(DT);
    step_walk(&mut tree, p, Vec3::ZERO);
    assert!(tree.character_body_3d(p).unwrap().is_on_floor());

    // Rotate around Y at 1.0 rad/s for 60 frames (= 1.0 rad).
    let omega = 1.0_f32;
    let frames = 60;
    for i in 1..=frames {
        let angle = omega * i as f32 * DT;
        tree.transform_3d_mut(disk).unwrap().rotation = Quat::from_rotation_y(angle);
        tree.physics_step(DT);
        step_walk(&mut tree, p, Vec3::ZERO);
        assert!(tree.character_body_3d(p).unwrap().is_on_floor());
    }
    let pos = tree.global_position_3d(p);
    // Rotating (2, 0, 0) by +1 rad around +Y gives (2 cos 1, 0, -2 sin 1).
    let expected = vec3(2.0 * 1.0_f32.cos(), pos.y, -2.0 * 1.0_f32.sin());
    assert!(
        (pos - expected).length() < 0.05,
        "carousel pos {pos} vs {expected}"
    );
    // Jump off: keeps tangential velocity omega × r.
    let r = vec3(pos.x, 0.0, pos.z);
    let expected_tangential = vec3(0.0, omega, 0.0).cross(r);
    let angle = omega * (frames + 1) as f32 * DT;
    tree.transform_3d_mut(disk).unwrap().rotation = Quat::from_rotation_y(angle);
    tree.physics_step(DT);
    tree.character_body_3d_mut(p).unwrap().velocity = vec3(0.0, 5.0, 0.0);
    tree.move_and_slide_3d(p, DT);
    let v = tree.character_body_3d(p).unwrap().velocity;
    assert!(
        (vec3(v.x, 0.0, v.z) - expected_tangential).length() < 0.15,
        "tangential launch {v} vs {expected_tangential}"
    );
}

#[test]
fn rides_rigid_and_character_platforms_and_reports_body_velocity_3d() {
    // RigidBody3D with linear and angular velocity set directly.
    let mut tree = SceneTree::new();
    let root = tree.root();
    let mut rb = RigidBody3D::new(Shape3D::new_box(vec3(8.0, 0.5, 8.0)));
    rb.linear_velocity = vec3(3.0, 0.0, 0.0);
    rb.angular_velocity = vec3(0.0, 1.0, 0.0);
    let rigid = tree.add_child(root, Node::rigid_body_3d("RigidPlat", rb));
    let p = spawn_char(
        &mut tree,
        CharacterBody3D::new(Shape3D::sphere(0.4)),
        vec3(0.0, 0.651, 2.0),
    );

    // At point (0, 0.25, 2), velocity = (3, 0, 0) + (0, 1, 0) x (0, 0.25, 2) = (5, 0, 0).
    let v_at = tree.body_velocity_3d(rigid, vec3(0.0, 0.25, 2.0));
    assert!((v_at - vec3(5.0, 0.0, 0.0)).length() < 1e-4, "{v_at}");

    step_walk(&mut tree, p, Vec3::ZERO);
    assert!(tree.character_body_3d(p).unwrap().is_on_floor());
    assert!(
        (tree.character_body_3d(p).unwrap().platform_velocity() - vec3(5.0, 0.0, 0.0)).length()
            < 0.05
    );
    let x0 = tree.global_position_3d(p).x;
    step_walk(&mut tree, p, Vec3::ZERO);
    let dx = tree.global_position_3d(p).x - x0;
    assert!((dx - 5.0 * DT).abs() < 0.01, "rigid ride dx={dx}");

    // Another CharacterBody3D acting as a moving platform.
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body_3d("Floor", Shape3D::world_boundary()),
    );
    let carrier = spawn_char(
        &mut tree,
        CharacterBody3D::new(Shape3D::new_box(vec3(4.0, 1.0, 4.0))),
        vec3(0.0, 0.501, 0.0),
    );
    let rider = spawn_char(
        &mut tree,
        CharacterBody3D::new(Shape3D::sphere(0.4)),
        vec3(0.0, 1.402, 0.0),
    );
    for _ in 0..30 {
        step_walk(&mut tree, carrier, vec3(3.0, 0.0, 0.0));
        step_walk(&mut tree, rider, Vec3::ZERO);
    }
    assert!(tree.character_body_3d(rider).unwrap().is_on_floor());
    assert!(
        (tree.body_velocity_3d(carrier, Vec3::ZERO).x - 3.0).abs() < 0.05,
        "carrier body_velocity_3d"
    );
    let rider_x = tree.global_position_3d(rider).x;
    assert!(
        (rider_x - 3.0 * 30.0 * DT).abs() < 0.1,
        "rider carried to {rider_x}"
    );
}

#[test]
fn collision_masks_filter_only_by_characters_own_mask() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    // Floor on layer 2 with mask 0 (does not mask the character, but character masks layer 2).
    let mut floor = StaticBody3D::new(Shape3D::new_box(vec3(20.0, 1.0, 20.0)));
    floor.collision_layer = 0b10;
    floor.collision_mask = 0;
    tree.add_child(
        root,
        Node::new("FloorL2", NodeKind::StaticBody3D(Box::new(floor)))
            .with_position_3d(vec3(0.0, -0.5, 0.0)),
    );

    // Character masking layer 2 stops on it even though floor.collision_mask == 0.
    let mut solid_cb = CharacterBody3D::new(Shape3D::sphere(0.5));
    solid_cb.collision_layer = 0b01;
    solid_cb.collision_mask = 0b10;
    let solid_char = spawn_char(&mut tree, solid_cb, vec3(-2.0, 1.0, 0.0));

    // Character masking only layer 1 falls right through floor on layer 2.
    let mut ghost_cb = CharacterBody3D::new(Shape3D::sphere(0.5));
    ghost_cb.collision_layer = 0b01;
    ghost_cb.collision_mask = 0b01;
    let ghost_char = spawn_char(&mut tree, ghost_cb, vec3(2.0, 1.0, 0.0));

    for _ in 0..60 {
        step_walk(&mut tree, solid_char, Vec3::ZERO);
        step_walk(&mut tree, ghost_char, Vec3::ZERO);
    }
    assert!(tree.character_body_3d(solid_char).unwrap().is_on_floor());
    assert!(tree.global_position_3d(solid_char).y > 0.45);
    assert!(!tree.character_body_3d(ghost_char).unwrap().is_on_floor());
    assert!(tree.global_position_3d(ghost_char).y < -2.0);
}

#[test]
fn fast_motion_does_not_tunnel_through_thin_wall() {
    for shape in [
        Shape3D::capsule(0.4, 1.8),
        Shape3D::sphere(0.4),
        Shape3D::new_box(vec3(0.8, 1.8, 0.8)),
    ] {
        let mut tree = SceneTree::new();
        tree.add_child(
            tree.root(),
            Node::static_body_3d("Thin", Shape3D::new_box(vec3(0.02, 10.0, 10.0)))
                .with_position_3d(vec3(10.0, 0.0, 0.0)),
        );
        let p = spawn_char(&mut tree, CharacterBody3D::new(shape), Vec3::ZERO);
        tree.character_body_3d_mut(p).unwrap().velocity = vec3(60_000.0, 0.0, 0.0);
        assert!(tree.move_and_slide_3d(p, DT));
        let x = tree.global_position_3d(p).x;
        // Must stop before 10.0 - 0.01 (wall half) - 0.4 (body half) = 9.59.
        assert!(
            (x - 9.589).abs() < 0.01,
            "{shape:?}: stopped at x={x} instead of ~9.589"
        );
    }
}

#[test]
fn starting_inside_a_box_recovers_cleanly() {
    for shape in [
        Shape3D::capsule(0.4, 1.8),
        Shape3D::sphere(0.4),
        Shape3D::new_box(vec3(0.8, 1.8, 0.8)),
    ] {
        let mut tree = SceneTree::new();
        tree.add_child(
            tree.root(),
            Node::static_body_3d("Block", Shape3D::new_box(vec3(4.0, 4.0, 4.0))),
        );
        // Start well inside the box, offset toward +X.
        let p = spawn_char(&mut tree, CharacterBody3D::new(shape), vec3(1.2, 0.0, 0.0));
        tree.move_and_slide_3d(p, DT);
        let x = tree.global_position_3d(p).x;
        assert!(
            x >= 2.39,
            "{shape:?}: expected pushed past box face + radius (2.4), got x={x}"
        );
    }
}

#[test]
fn shape_turns_with_node_and_preserves_scale_and_rotation_under_parents() {
    // 1. Turned long thin box character: stops at its rotated extent, not unrotated.
    {
        let mut tree = SceneTree::new();
        let root = tree.root();
        tree.add_child(
            root,
            Node::static_body_3d("WallX", Shape3D::new_box(vec3(1.0, 4.0, 10.0)))
                .with_position_3d(vec3(5.5, 0.0, 0.0)),
        );
        let id = tree.add_child(
            root,
            Node::character_body_3d(
                "Long",
                CharacterBody3D::new(Shape3D::new_box(vec3(4.0, 1.0, 0.5))),
            )
            .with_transform_3d(Transform3D {
                position: Vec3::ZERO,
                rotation: Quat::from_rotation_y(FRAC_PI_2),
                scale: Vec3::ONE,
            }),
        );
        tree.flush_ready();
        tree.character_body_3d_mut(id).unwrap().velocity = vec3(600.0, 0.0, 0.0);
        tree.move_and_slide_3d(id, DT);
        // Turned 90 deg: X half-extent is 0.25 (not 2.0!), wall face is at x = 5.0.
        let x = tree.global_position_3d(id).x;
        assert!(
            (x - 4.749).abs() < 0.01,
            "rotated character stopped at {x} instead of ~4.749"
        );
    }

    // 2. Character with local rotation and scale under a turned and scaled 3D parent.
    {
        let mut tree = SceneTree::new();
        let root = tree.root();
        tree.add_child(
            root,
            Node::static_body_3d("Floor", Shape3D::world_boundary()),
        );
        let parent_rot = Quat::from_rotation_y(PI / 6.0);
        let parent = tree.add_child(
            root,
            Node::node3d("Rig").with_transform_3d(Transform3D {
                position: vec3(3.0, 1.0, -2.0),
                rotation: parent_rot,
                scale: Vec3::splat(2.0),
            }),
        );
        let local_rot = Quat::from_rotation_y(0.7);
        let local_scale = vec3(1.0, 1.5, 1.0);
        let child = tree.add_child(
            parent,
            Node::character_body_3d(
                "Hero",
                CharacterBody3D::new(Shape3D::new_box(vec3(0.5, 1.0, 0.5))),
            )
            .with_transform_3d(Transform3D {
                position: vec3(0.0, 2.0, 0.0),
                rotation: local_rot,
                scale: local_scale,
            }),
        );
        tree.flush_ready();
        for _ in 0..90 {
            step_walk(&mut tree, child, vec3(2.0, 0.0, 0.0));
        }
        assert!(tree.character_body_3d(child).unwrap().is_on_floor());
        // World half-height = 0.5 * parent_scale(2.0) * local_scale(1.5) = 1.5.
        let gy = tree.global_position_3d(child).y;
        assert!(
            (gy - 1.501).abs() < 0.01,
            "expected scaled world y ~1.501, got {gy}"
        );
        // Local rotation and scale must be preserved untouched.
        let t = tree.transform_3d(child).unwrap();
        assert!(t.rotation.abs_diff_eq(local_rot, 1e-6));
        assert!(t.scale.abs_diff_eq(local_scale, 1e-6));
    }
}

#[test]
fn deterministic_bit_for_bit() {
    let run = || {
        let mut tree = SceneTree::new();
        let root = tree.root();
        tree.add_child(
            root,
            Node::static_body_3d("Floor", Shape3D::new_box(vec3(20.0, 1.0, 20.0)))
                .with_position_3d(vec3(0.0, -0.5, 0.0)),
        );
        tree.add_child(
            root,
            Node::static_body_3d("Wall", Shape3D::new_box(vec3(1.0, 4.0, 10.0))).with_transform_3d(
                Transform3D {
                    position: vec3(2.5, 2.0, 0.0),
                    rotation: Quat::from_rotation_y(0.5),
                    scale: Vec3::ONE,
                },
            ),
        );
        let p = spawn_char(
            &mut tree,
            CharacterBody3D::new(Shape3D::capsule(0.4, 1.8)),
            vec3(0.0, 2.0, 0.0),
        );
        for f in 0..90 {
            if f == 40 {
                tree.character_body_3d_mut(p).unwrap().velocity.y = 4.0;
            }
            step_walk(&mut tree, p, vec3(3.0, 0.0, -1.5));
        }
        let pos = tree.global_position_3d(p);
        let b = tree.character_body_3d(p).unwrap();
        (
            pos.to_array().map(f32::to_bits),
            b.velocity.to_array().map(f32::to_bits),
            b.real_velocity().to_array().map(f32::to_bits),
        )
    };
    assert_eq!(run(), run());
}

const MARGIN: f32 = 0.001;

fn all_shapes() -> [(Shape3D, f32); 3] {
    [
        (Shape3D::capsule(0.5, 2.0), 1.0),
        (Shape3D::new_box(vec3(1.0, 2.0, 1.0)), 1.0),
        (Shape3D::sphere(0.5), 0.5),
    ]
}

fn add_solid(tree: &mut SceneTree, shape: Shape3D, pos: Vec3, rot: Quat) -> NodeId {
    tree.add_child(
        tree.root(),
        Node::static_body_3d("Solid", shape).with_transform_3d(Transform3D {
            position: pos,
            rotation: rot,
            scale: Vec3::ONE,
        }),
    )
}

fn add_rigid_box(tree: &mut SceneTree, size: Vec3, pos: Vec3) -> NodeId {
    tree.add_child(
        tree.root(),
        Node::rigid_body_3d("Crate", RigidBody3D::new(Shape3D::new_box(size)))
            .with_position_3d(pos),
    )
}

struct WalkScript(f32);
impl Script for WalkScript {
    fn physics_process(&mut self, ctx: &mut Ctx, _dt: f32) {
        step_walk(ctx.tree, ctx.id, vec3(self.0, 0.0, 0.0));
    }
}

fn spawn_scripted(tree: &mut SceneTree, shape: Shape3D, pos: Vec3, vx: f32) -> NodeId {
    tree.add_child(
        tree.root(),
        Node::character_body_3d("Walker", CharacterBody3D::new(shape))
            .with_position_3d(pos)
            .with_script(WalkScript(vx)),
    )
}

#[test]
fn incoming_rigid_bodies_do_not_displace_character_or_pass_through() {
    // 1. Falling from above and hitting from the side on a floor.
    for (shape, h) in all_shapes() {
        for above in [true, false] {
            let mut tree = SceneTree::new();
            add_solid(
                &mut tree,
                Shape3D::world_boundary(),
                Vec3::ZERO,
                Quat::IDENTITY,
            );
            let id = spawn_scripted(&mut tree, shape, Vec3::Y * (h + MARGIN), 0.0);
            let r = add_rigid_box(
                &mut tree,
                Vec3::ONE,
                if above {
                    Vec3::Y * 4.0
                } else {
                    vec3(3.0, h + MARGIN, 0.0)
                },
            );
            let rb = tree.rigid_body_3d_mut(r).unwrap();
            rb.lock_rotation = true;
            if !above {
                rb.gravity_scale = 0.0;
                rb.linear_velocity.x = -4.0;
            }
            for _ in 0..180 {
                tree.physics_step(DT);
                let drift = tree.global_position_3d(id).distance(Vec3::Y * (h + MARGIN));
                assert!(
                    drift < 0.002 && tree.character_body_3d(id).unwrap().is_on_floor(),
                    "{:?} above={above}: drift={drift}",
                    shape.kind
                );
            }
            let p = tree.global_position_3d(r);
            let expected = if above { 2.0 * h + MARGIN + 0.5 } else { 1.0 };
            let got = if above { p.y } else { p.x };
            // Rigid solver allows up to contact_max_allowed_penetration (0.01 m).
            assert!(
                (got - expected).abs() <= 0.012,
                "{:?} above={above}: rigid at {got}, expected ~{expected}",
                shape.kind
            );
        }
    }

    // 2. Pinned against a wall by a slow rigid body, and walking into a resting rigid body.
    {
        let mut tree = SceneTree::new();
        add_solid(
            &mut tree,
            Shape3D::world_boundary(),
            Vec3::ZERO,
            Quat::IDENTITY,
        );
        add_solid(
            &mut tree,
            Shape3D::new_box(vec3(1.0, 4.0, 6.0)),
            vec3(-1.0, 2.0, 0.0),
            Quat::IDENTITY,
        );
        let id = spawn_scripted(
            &mut tree,
            Shape3D::capsule(0.5, 2.0),
            vec3(0.001, 1.001, 0.0),
            0.0,
        );
        let r = add_rigid_box(&mut tree, Vec3::ONE, vec3(1.3, 1.001, 0.0));
        let rb = tree.rigid_body_3d_mut(r).unwrap();
        rb.gravity_scale = 0.0;
        rb.lock_rotation = true;
        rb.linear_velocity.x = -0.5;
        for _ in 0..120 {
            tree.physics_step(DT);
            let p = tree.global_position_3d(id);
            assert!(p.x >= 0.0 && p.y >= 1.0 && tree.character_body_3d(id).unwrap().is_on_floor());
        }
        // Walking into the resting rigid body must be blocked rather than passing through.
        let before_x = tree.global_position_3d(id).x;
        for _ in 0..30 {
            step_walk(&mut tree, id, vec3(3.0, 0.0, 0.0));
        }
        assert!(tree.global_position_3d(id).x <= before_x + 0.02);
    }

    // 3. Static overlap from above must not push a grounded character through the floor.
    {
        let mut tree = SceneTree::new();
        add_solid(
            &mut tree,
            Shape3D::world_boundary(),
            Vec3::ZERO,
            Quat::IDENTITY,
        );
        let id = spawn_char(
            &mut tree,
            CharacterBody3D::new(Shape3D::capsule(0.5, 2.0)),
            vec3(0.0, 1.001, 0.0),
        );
        step_walk(&mut tree, id, Vec3::ZERO);
        add_solid(
            &mut tree,
            Shape3D::new_box(vec3(4.0, 1.0, 4.0)),
            vec3(0.0, 2.45, 0.0),
            Quat::IDENTITY,
        );
        tree.flush_ready();
        step_walk(&mut tree, id, Vec3::ZERO);
        assert!(tree.global_position_3d(id).y >= 1.0);
    }
}

#[test]
fn rigid_lifts_carry_rider_up_down_and_turning() {
    // Vertical rigid lifts (up and down at moderate and fast speeds).
    for speed in [3.0_f32, -3.0, 9.0, -9.0] {
        let mut tree = SceneTree::new();
        tree.physics_settings_3d_mut().default_linear_damp = 0.0;
        let lift = add_rigid_box(&mut tree, vec3(6.0, 1.0, 6.0), Vec3::ZERO);
        let rb = tree.rigid_body_3d_mut(lift).unwrap();
        rb.gravity_scale = 0.0;
        rb.lock_rotation = true;
        let id = spawn_scripted(&mut tree, Shape3D::capsule(0.5, 2.0), Vec3::Y * 1.501, 0.0);
        tree.physics_step(DT);
        assert!(tree.character_body_3d(id).unwrap().is_on_floor());

        tree.rigid_body_3d_mut(lift).unwrap().linear_velocity.y = speed;
        for _ in 0..60 {
            tree.physics_step(DT);
            assert!(
                tree.character_body_3d(id).unwrap().is_on_floor(),
                "speed {speed}: lost grounding"
            );
            let rel = tree.global_position_3d(id).y - tree.global_position_3d(lift).y;
            if speed > 0.0 {
                assert!((rel - 1.501).abs() < 0.002, "speed {speed}: rel {rel}");
            }
        }
        let lift_y = tree.global_position_3d(lift).y;
        assert!(
            (lift_y - speed).abs() < 0.002,
            "speed {speed}: lift_y {lift_y}"
        );
        assert!(
            (tree.character_body_3d(id).unwrap().real_velocity().y - speed).abs() < 0.02,
            "speed {speed}: rider vy {}",
            tree.character_body_3d(id).unwrap().real_velocity().y
        );
        // Once the lift stops, the rider settles at exact clearance in either direction.
        tree.rigid_body_3d_mut(lift).unwrap().linear_velocity.y = 0.0;
        tree.physics_step(DT);
        let final_rel = tree.global_position_3d(id).y - tree.global_position_3d(lift).y;
        assert!(
            (final_rel - 1.501).abs() < 0.002,
            "speed {speed}: final rel {final_rel}"
        );
    }

    // Turning rigid turntable (1 rad/s around Y for 1 second).
    {
        let mut tree = SceneTree::new();
        tree.physics_settings_3d_mut().default_angular_damp = 0.0;
        let disk = add_rigid_box(&mut tree, vec3(8.0, 1.0, 8.0), Vec3::ZERO);
        tree.rigid_body_3d_mut(disk).unwrap().gravity_scale = 0.0;
        let id = spawn_scripted(
            &mut tree,
            Shape3D::capsule(0.5, 2.0),
            vec3(2.0, 1.501, 0.0),
            0.0,
        );
        tree.physics_step(DT);
        tree.rigid_body_3d_mut(disk).unwrap().angular_velocity.y = 1.0;
        for _ in 0..60 {
            tree.physics_step(DT);
            assert!(tree.character_body_3d(id).unwrap().is_on_floor());
        }
        let p = tree.global_position_3d(id);
        let expected = vec3(2.0 * 1.0_f32.cos(), 1.501, -2.0 * 1.0_f32.sin());
        assert!(
            p.distance(expected) < 0.02,
            "turntable pos {p} vs {expected}"
        );
    }
}

#[test]
fn pushed_sleeping_rigid_platform_leaves_no_rider_drift() {
    for (shape, h) in all_shapes() {
        let mut tree = SceneTree::new();
        add_solid(
            &mut tree,
            Shape3D::world_boundary(),
            Vec3::ZERO,
            Quat::IDENTITY,
        );
        let lift = add_rigid_box(&mut tree, vec3(5.0, 1.0, 5.0), Vec3::Y * 0.5);
        let id = spawn_scripted(&mut tree, shape, Vec3::Y * (1.001 + h), 0.0);
        for _ in 0..120 {
            tree.physics_step(DT);
            assert!(tree.character_body_3d(id).unwrap().is_on_floor());
        }
        assert!(tree.rigid_body_3d(lift).unwrap().sleeping);

        tree.apply_central_impulse_3d(lift, Vec3::X * 4.0);
        let mut worst = 0.0_f32;
        for _ in 0..120 {
            tree.physics_step(DT);
            let delta = tree.global_position_3d(id) - tree.global_position_3d(lift);
            worst = worst.max((delta - Vec3::Y * (0.501 + h)).length());
            assert!(tree.character_body_3d(id).unwrap().is_on_floor());
        }
        let lift_x = tree.global_position_3d(lift).x;
        let rider_x = tree.global_position_3d(id).x;
        assert!(
            lift_x > 0.3 && worst < 0.005 && (rider_x - lift_x).abs() < 1e-4,
            "{:?}: worst={worst}, lift_x={lift_x}, rider_x={rider_x}",
            shape.kind
        );
    }
}

#[test]
fn static_scripted_and_character_lifts_follow_actual_motion() {
    // 1. Static lift moved before physics_step (up, stop, down, sideways).
    for (shape, h) in all_shapes() {
        let mut tree = SceneTree::new();
        let lift = add_solid(
            &mut tree,
            Shape3D::new_box(vec3(4.0, 1.0, 4.0)),
            Vec3::ZERO,
            Quat::IDENTITY,
        );
        let id = spawn_scripted(&mut tree, shape, Vec3::Y * (h + 0.501), 0.0);
        tree.physics_step(DT);
        for v in [
            Vec3::Y * 4.0,
            Vec3::ZERO,
            Vec3::NEG_Y * 6.0,
            Vec3::X * 5.0,
            Vec3::ZERO,
        ] {
            for _ in 0..30 {
                tree.transform_3d_mut(lift).unwrap().position += v * DT;
                tree.physics_step(DT);
                let diff = tree.global_position_3d(id) - tree.global_position_3d(lift);
                assert!(
                    tree.character_body_3d(id).unwrap().is_on_floor()
                        && diff.distance(Vec3::Y * (h + 0.501)) < 1e-4
                        && tree
                            .character_body_3d(id)
                            .unwrap()
                            .platform_velocity()
                            .distance(v)
                            < 0.001,
                    "{:?} {v} {diff}",
                    shape.kind
                );
            }
        }
    }

    // 2. Static lift moved by its own script inside physics_process.
    struct LiftScript(usize);
    impl Script for LiftScript {
        fn physics_process(&mut self, ctx: &mut Ctx, dt: f32) {
            let speed = match self.0 {
                1..=30 => 3.0,
                31..=60 => -3.0,
                _ => 0.0,
            };
            ctx.tree.transform_3d_mut(ctx.id).unwrap().position.y += dt * speed;
            self.0 += 1;
        }
    }
    {
        let mut tree = SceneTree::new();
        let lift = tree.add_child(
            tree.root(),
            Node::static_body_3d("Lift", Shape3D::new_box(vec3(4.0, 1.0, 4.0)))
                .with_script(LiftScript(0)),
        );
        let id = spawn_scripted(&mut tree, Shape3D::capsule(0.5, 2.0), Vec3::Y * 1.501, 0.0);
        for _ in 0..90 {
            tree.physics_step(DT);
            let rel = tree.global_position_3d(id).y - tree.global_position_3d(lift).y;
            assert!(
                tree.character_body_3d(id).unwrap().is_on_floor() && (rel - 1.501).abs() < 0.002,
                "script lift rel={rel}"
            );
        }
    }

    // 3. CharacterBody3D platform moving up, down, and sideways.
    {
        let mut tree = SceneTree::new();
        let mut carrier_cb = CharacterBody3D::new(Shape3D::new_box(vec3(4.0, 1.0, 4.0)));
        carrier_cb.motion_mode = MotionMode::Floating;
        let carrier = spawn_char(&mut tree, carrier_cb, Vec3::ZERO);
        let rider = spawn_char(
            &mut tree,
            CharacterBody3D::new(Shape3D::capsule(0.5, 2.0)),
            Vec3::Y * 1.501,
        );
        step_walk(&mut tree, rider, Vec3::ZERO);
        for v in [Vec3::Y * 3.0, Vec3::NEG_Y * 3.0, Vec3::X * 4.0] {
            for _ in 0..60 {
                tree.character_body_3d_mut(carrier).unwrap().velocity = v;
                tree.move_and_slide_3d(carrier, DT);
                step_walk(&mut tree, rider, Vec3::ZERO);
                let rel = tree.global_position_3d(rider) - tree.global_position_3d(carrier);
                assert!(
                    tree.character_body_3d(rider).unwrap().is_on_floor()
                        && rel.distance(Vec3::Y * 1.501) < 0.002,
                    "char lift {v}: rel {rel}"
                );
            }
        }
    }
}

#[test]
fn tumbling_rigid_platform_stays_finite_and_grounded() {
    for (shape, h) in all_shapes() {
        let mut tree = SceneTree::new();
        let platform = add_rigid_box(&mut tree, vec3(4.0, 1.0, 4.0), Vec3::ZERO);
        tree.rigid_body_3d_mut(platform).unwrap().gravity_scale = 0.0;
        let id = spawn_scripted(&mut tree, shape, vec3(0.8, 0.501 + h, 0.0), 0.0);
        tree.physics_step(DT);
        tree.rigid_body_3d_mut(platform).unwrap().angular_velocity.z = 2.0;
        for i in 1..=120 {
            tree.physics_step(DT);
            let p = tree.global_position_3d(id);
            let r = tree.transform_3d(platform).unwrap();
            assert!(p.is_finite() && r.rotation.is_finite() && r.position.is_finite());
            if i <= 12 {
                let n = r.rotation * Vec3::Y;
                let reach = if shape.kind == ShapeKind3D::Box {
                    0.5 * n.x.abs() + n.y.abs()
                } else {
                    0.5 + (h - 0.5) * n.y.abs()
                };
                let gap = n.dot(p - r.position) - 0.5 - reach;
                assert!(
                    tree.character_body_3d(id).unwrap().is_on_floor() && gap.abs() < 0.05,
                    "{:?} step {i} gap {gap}",
                    shape.kind
                );
            }
        }
    }
}

#[test]
fn floor_contact_is_retained_after_overlap_recovery() {
    for (shape, h) in all_shapes() {
        let mut tree = SceneTree::new();
        add_solid(
            &mut tree,
            Shape3D::world_boundary(),
            Vec3::ZERO,
            Quat::IDENTITY,
        );
        let id = spawn_char(&mut tree, CharacterBody3D::new(shape), Vec3::Y * (h - 0.01));
        for f in 0..120 {
            tree.character_body_3d_mut(id).unwrap().velocity = Vec3::X * 3.0;
            tree.move_and_slide_3d(id, DT);
            assert!(
                tree.character_body_3d(id).unwrap().is_on_floor(),
                "{:?} frame {f}: lost floor",
                shape.kind
            );
        }
        let p = tree.global_position_3d(id);
        assert!(
            (p.y - h - MARGIN).abs() < 1e-5,
            "{:?}: expected clearance {}, got {}",
            shape.kind,
            h + MARGIN,
            p.y
        );
    }
}

#[test]
fn grounding_does_not_flicker_at_high_rate_or_zero_snap() {
    for (snap, margin, hz) in [
        (0.0, MARGIN, 120),
        (0.0, MARGIN, 60),
        (0.1, 0.05, 60),
        (0.1, MARGIN, 120),
    ] {
        let mut tree = SceneTree::new();
        add_solid(
            &mut tree,
            Shape3D::world_boundary(),
            Vec3::ZERO,
            Quat::IDENTITY,
        );
        let mut cb = CharacterBody3D::new(Shape3D::capsule(0.5, 2.0));
        cb.floor_snap_length = snap;
        cb.safe_margin = margin;
        let id = spawn_char(&mut tree, cb, Vec3::Y * (1.0 + margin));
        tree.character_body_3d_mut(id).unwrap().velocity = -Vec3::Y * 6.0;
        tree.move_and_slide_3d(id, DT);
        assert!(tree.character_body_3d(id).unwrap().is_on_floor());

        let dt = 1.0 / hz as f32;
        for f in 0..120 {
            tree.character_body_3d_mut(id).unwrap().velocity.y -= GRAVITY * dt;
            tree.move_and_slide_3d(id, dt);
            let y = tree.global_position_3d(id).y;
            assert!(
                tree.character_body_3d(id).unwrap().is_on_floor()
                    && (y - 1.0 - margin).abs() < 1e-5,
                "snap={snap} margin={margin} hz={hz} frame {f}: y={y}"
            );
        }
    }
}

#[test]
fn acute_corners_zero_blocked_velocity() {
    for (shape, h) in all_shapes() {
        for degrees in [30.0_f32, 60.0, 90.0] {
            let mut tree = SceneTree::new();
            add_solid(
                &mut tree,
                Shape3D::world_boundary(),
                Vec3::ZERO,
                Quat::IDENTITY,
            );
            let a = degrees.to_radians() / 2.0;
            for sign in [-1.0_f32, 1.0] {
                let q = Quat::from_rotation_y(sign * a);
                let n = q * Vec3::X * (-sign);
                add_solid(
                    &mut tree,
                    Shape3D::new_box(vec3(1.0, 6.0, 20.0)),
                    q * Vec3::Z * 6.0 - n * 0.5,
                    q,
                );
            }
            let id = spawn_char(
                &mut tree,
                CharacterBody3D::new(shape),
                vec3(0.0, h + MARGIN, 6.0),
            );
            for _ in 0..90 {
                step_walk(&mut tree, id, vec3(0.5, 0.0, -8.0));
            }
            let b = tree.character_body_3d(id).unwrap();
            assert!(
                b.velocity.length() < 0.001 && b.real_velocity().length() < 0.001,
                "{:?} {degrees}deg: velocity {:?}, real {:?}",
                shape.kind,
                b.velocity,
                b.real_velocity()
            );
        }
    }
}

#[test]
fn low_ceilings_wedges_and_extreme_scales() {
    // 1. Sloped wedge ceiling blocks entry without losing grounding or trapping exit.
    for (shape, h) in all_shapes() {
        let mut tree = SceneTree::new();
        add_solid(
            &mut tree,
            Shape3D::world_boundary(),
            Vec3::ZERO,
            Quat::IDENTITY,
        );
        let q = Quat::from_rotation_z(-30f32.to_radians());
        let corner = Vec3::Y * (2.0 * h - 0.1);
        add_solid(
            &mut tree,
            Shape3D::new_box(vec3(16.0, 1.0, 40.0)),
            corner + q * vec3(8.0, 0.5, 0.0),
            q,
        );
        let id = spawn_char(
            &mut tree,
            CharacterBody3D::new(shape),
            vec3(-3.0, h + MARGIN, 0.0),
        );
        for i in 0..180 {
            step_walk(
                &mut tree,
                id,
                vec3(4.0, 0.0, if i < 90 { 0.0 } else { 2.0 }),
            );
            assert!(tree.character_body_3d(id).unwrap().is_on_floor());
            assert!((tree.global_position_3d(id).y - h - MARGIN).abs() < 0.002);
        }
        let wedged = tree.global_position_3d(id);
        for _ in 0..60 {
            step_walk(&mut tree, id, vec3(-4.0, 0.0, 0.0));
        }
        assert!(wedged.x <= 0.0 && tree.global_position_3d(id).x < wedged.x - 3.99);
    }

    // 2. Extreme scales and 10 km world coordinates stay grounded and accurate.
    for (shape, h) in all_shapes() {
        for (origin, scale) in [(0.0_f32, 0.01_f32), (10_000.0, 50.0)] {
            let mut tree = SceneTree::new();
            let base = Vec3::splat(origin);
            add_solid(
                &mut tree,
                Shape3D::new_box(vec3(1000.0, 1.0, 1000.0)),
                base - Vec3::Y * 0.5,
                Quat::IDENTITY,
            );
            let expected_y = origin + h * scale + MARGIN;
            let id = spawn_char(
                &mut tree,
                CharacterBody3D::new(shape),
                vec3(origin, expected_y, origin),
            );
            tree.transform_3d_mut(id).unwrap().scale = Vec3::splat(scale);
            for i in 0..120 {
                step_walk(
                    &mut tree,
                    id,
                    vec3(if i < 30 { 0.0 } else { 3.75 }, 0.0, 0.0),
                );
                assert!(tree.character_body_3d(id).unwrap().is_on_floor());
                assert!((tree.global_position_3d(id).y - expected_y).abs() < 0.001);
            }
            let dx = tree.global_position_3d(id).x - origin;
            assert!(
                (dx - 3.75 * 90.0 * DT).abs() < 0.002,
                "{:?}: dx={dx}",
                shape.kind
            );
        }
    }
}

#[test]
fn idle_character_on_tilted_rigid_crate_settles_without_flinging() {
    let crate_rot = Quat::from_xyzw(-0.23868495, 0.18212761, 0.27003276, 0.914845).normalize();
    for shape in [
        Shape3D::new_box(vec3(0.8, 1.8, 0.8)),
        Shape3D::capsule(0.4, 1.8),
        Shape3D::sphere(0.4),
    ] {
        let mut tree = SceneTree::new();
        add_solid(
            &mut tree,
            Shape3D::new_box(vec3(40.0, 2.0, 40.0)),
            vec3(0.0, -1.0, 0.0),
            Quat::IDENTITY,
        );
        let crate_id = tree.add_child(
            tree.root(),
            Node::rigid_body_3d("Crate", RigidBody3D::new(Shape3D::new_box(Vec3::ONE)))
                .with_transform_3d(Transform3D {
                    position: vec3(-0.3, 1.0, 0.0),
                    rotation: crate_rot,
                    scale: Vec3::ONE,
                }),
        );
        let id = spawn_scripted(&mut tree, shape, vec3(0.0, 2.8, 0.0), 0.0);

        let mut max_speed = 0.0_f32;
        for _ in 0..240 {
            tree.physics_step(DT);
            let b = tree.character_body_3d(id).unwrap();
            max_speed = max_speed.max(b.real_velocity().length());
        }
        let crate_pos = tree.global_position_3d(crate_id);
        let char_pos = tree.global_position_3d(id);
        // Falling 1.8 m under gravity reaches sqrt(2 * 9.8 * 1.8) ≈ 5.9 m/s; never 60 m/s.
        assert!(
            max_speed < 8.0,
            "{:?}: flung at {max_speed} m/s (char={char_pos}, crate={crate_pos})",
            shape.kind
        );
        assert!(
            char_pos.x.abs() < 3.0 && char_pos.z.abs() < 3.0,
            "{:?}: drifted across floor to {char_pos}",
            shape.kind
        );
    }
}

#[test]
fn overhanging_moving_slab_pushes_character_and_zero_margin_blocks() {
    // 1. Moving overhanging static slab pushes character sideways along the floor
    //    and blocks walking back through it.
    for deg in [20.0_f32, 40.0] {
        let rot = Quat::from_rotation_z(deg.to_radians());
        let n = rot * Vec3::NEG_X;
        let move_dist = 2.0_f32;
        let steps = 240;
        for (shape, half_h, support_n) in [
            (Shape3D::capsule(0.4, 1.8), 0.9_f32, 0.4 + 0.5 * n.y.abs()),
            (Shape3D::sphere(0.4), 0.4, 0.4),
            (
                Shape3D::new_box(vec3(0.8, 1.8, 0.8)),
                0.9,
                0.4 * n.x.abs() + 0.9 * n.y.abs(),
            ),
        ] {
            let mut tree = SceneTree::new();
            add_solid(
                &mut tree,
                Shape3D::new_box(vec3(40.0, 2.0, 40.0)),
                vec3(0.0, -1.0, 0.0),
                Quat::IDENTITY,
            );
            let slab = add_solid(
                &mut tree,
                Shape3D::new_box(vec3(1.0, 6.0, 6.0)),
                vec3(0.0, half_h, 0.0) - n * 2.0,
                rot,
            );
            let id = spawn_char(
                &mut tree,
                CharacterBody3D::new(shape),
                vec3(0.0, half_h + MARGIN, 0.0),
            );
            let step_dx = move_dist / steps as f32;
            for _ in 0..steps {
                tree.transform_3d_mut(slab).unwrap().position.x -= step_dx;
                tree.physics_step(DT);
                step_walk(&mut tree, id, Vec3::ZERO);
            }
            let expected_x = -move_dist + (0.5 + support_n + MARGIN - MARGIN * n.y - 2.0) / n.x;
            let pushed_x = tree.global_position_3d(id).x;
            assert!(
                (pushed_x - expected_x).abs() < 0.01,
                "{:?} {deg}deg: pushed_x={pushed_x} vs expected {expected_x}",
                shape.kind
            );
            for _ in 0..60 {
                step_walk(&mut tree, id, vec3(3.0, 0.0, 0.0));
            }
            let final_x = tree.global_position_3d(id).x;
            assert!(
                final_x <= pushed_x + 0.02,
                "{:?} {deg}deg: walked through slab from {pushed_x} to {final_x}",
                shape.kind
            );
        }
    }

    // 2. With safe_margin = 0, walking into a tilted static box stops in front of it.
    {
        let mut tree = SceneTree::new();
        add_solid(
            &mut tree,
            Shape3D::new_box(vec3(40.0, 2.0, 40.0)),
            vec3(0.0, -1.0, 0.0),
            Quat::IDENTITY,
        );
        add_solid(
            &mut tree,
            Shape3D::new_box(vec3(1.0, 6.0, 12.0)),
            vec3(3.0, 1.0, 0.0),
            Quat::from_rotation_y(0.3) * Quat::from_rotation_z(0.5),
        );
        let mut cb = CharacterBody3D::new(Shape3D::new_box(vec3(0.8, 1.8, 0.8)));
        cb.safe_margin = 0.0;
        let id = spawn_char(&mut tree, cb, vec3(0.0, 0.9, 0.0));
        for _ in 0..240 {
            step_walk(&mut tree, id, vec3(4.0, 0.0, 0.0));
        }
        let x = tree.global_position_3d(id).x;
        assert!(
            x < 2.8,
            "zero-margin character walked through slab to x={x}"
        );
    }
}

#[test]
fn large_safe_margin_does_not_shake_against_wall() {
    for (margin, vel) in [
        (0.04_f32, vec3(1.0, 0.0, 0.0)),
        (0.1, vec3(3.0, 0.0, 3.0)),
        (0.01, vec3(0.5, 0.0, 4.0)),
        (0.001, vec3(0.03, 0.0, 0.0)),
    ] {
        let mut tree = SceneTree::new();
        add_solid(
            &mut tree,
            Shape3D::new_box(vec3(40.0, 2.0, 200.0)),
            vec3(0.0, -1.0, 0.0),
            Quat::IDENTITY,
        );
        add_solid(
            &mut tree,
            Shape3D::new_box(vec3(1.0, 6.0, 200.0)),
            vec3(2.5, 3.0, 0.0),
            Quat::IDENTITY,
        );
        let mut cb = CharacterBody3D::new(Shape3D::capsule(0.4, 1.8));
        cb.safe_margin = margin;
        let start_x = (1.6 - margin - vel.x * 0.5).max(0.0);
        let id = spawn_char(&mut tree, cb, vec3(start_x, 0.9 + margin, 0.0));

        let mut settled_x = 0.0_f32;
        let mut backward_steps = 0usize;
        for step in 0..600 {
            step_walk(&mut tree, id, vel);
            let x = tree.global_position_3d(id).x;
            let rvx = tree.character_body_3d(id).unwrap().real_velocity().x;
            if step == 120 {
                settled_x = x;
            } else if step > 120 {
                if rvx < -1e-4 {
                    backward_steps += 1;
                }
                assert!(
                    (x - settled_x).abs() < 1e-3,
                    "margin={margin} vel={vel} step {step}: x drifted from {settled_x} to {x}"
                );
            }
        }
        assert_eq!(
            backward_steps, 0,
            "margin={margin} vel={vel}: {backward_steps} backward steps"
        );
        assert!(settled_x <= 1.6 + 1e-4, "margin={margin}: x={settled_x}");
    }

    // Large safe_margin must still yield the floor air gap to escape a descending ceiling.
    {
        let mut tree = SceneTree::new();
        add_solid(
            &mut tree,
            Shape3D::new_box(vec3(20.0, 2.0, 20.0)),
            vec3(0.0, -1.0, 0.0),
            Quat::IDENTITY,
        );
        let roof = add_solid(
            &mut tree,
            Shape3D::new_box(vec3(6.0, 0.4, 6.0)),
            vec3(0.0, 1.4, 0.0),
            Quat::IDENTITY,
        );
        let mut cb = CharacterBody3D::new(Shape3D::new_box(vec3(0.8, 1.0, 0.8)));
        cb.safe_margin = 0.04;
        let id = spawn_char(&mut tree, cb, vec3(0.0, 0.54, 0.0));
        step_walk(&mut tree, id, Vec3::ZERO);
        // Lower roof bottom to y = 1.02 (0.02 m above the 1.0 m tall character: fits with room).
        tree.transform_3d_mut(roof).unwrap().position.y = 1.22;
        tree.physics_step(DT);
        step_walk(&mut tree, id, Vec3::ZERO);
        let y = tree.global_position_3d(id).y;
        assert!(
            (0.5..=0.52 + 1e-4).contains(&y),
            "expected character to yield floor margin under roof: y={y}"
        );
    }
}

#[test]
fn freed_platform_clears_platform_velocity_on_leave() {
    for reuse_slot in [false, true] {
        let mut tree = SceneTree::new();
        let plat = add_solid(
            &mut tree,
            Shape3D::new_box(vec3(6.0, 0.5, 6.0)),
            Vec3::ZERO,
            Quat::IDENTITY,
        );
        let id = spawn_char(
            &mut tree,
            CharacterBody3D::new(Shape3D::capsule(0.4, 1.8)),
            vec3(0.0, 1.151, 0.0),
        );
        for _ in 0..30 {
            tree.transform_3d_mut(plat).unwrap().position.x += 4.0 * DT;
            tree.physics_step(DT);
            step_walk(&mut tree, id, Vec3::ZERO);
        }
        assert!(tree.character_body_3d(id).unwrap().is_on_floor());

        tree.queue_free(plat);
        tree.physics_step(DT);
        if reuse_slot {
            add_solid(
                &mut tree,
                Shape3D::new_box(Vec3::ONE),
                vec3(0.0, 50.0, 0.0),
                Quat::IDENTITY,
            );
            tree.flush_ready();
        }
        let b = tree.character_body_3d_mut(id).unwrap();
        b.velocity.x = 0.0;
        b.velocity.y -= GRAVITY * DT;
        tree.move_and_slide_3d(id, DT);

        let b = tree.character_body_3d(id).unwrap();
        assert!(!b.is_on_floor(), "reuse_slot={reuse_slot}");
        assert!(
            b.velocity.x.abs() < 1e-4,
            "reuse_slot={reuse_slot}: leaked platform velocity {:?}",
            b.velocity
        );
    }
}

/// Runs towards +X into a slope of this many degrees. Returns the highest rise.
fn rise_at_cliff(shape: Shape3D, deg: f32, speed: f32, dt: f32, jump: bool, block: bool) -> f32 {
    let mut tree = SceneTree::new();
    let floor = Shape3D::new_box(vec3(40.0, 2.0, 40.0));
    add_solid(&mut tree, floor, vec3(0.0, -1.0, 0.0), Quat::IDENTITY);
    let turn = Quat::from_rotation_z(deg.to_radians());
    let cliff = Shape3D::new_box(vec3(120.0, 2.0, 40.0));
    let at = vec3(2.0, 0.0, 0.0) - turn * Vec3::Y;
    add_solid(&mut tree, cliff, at, turn);
    let mut cb = CharacterBody3D::new(shape);
    cb.floor_block_on_wall = block;
    let id = spawn_char(&mut tree, cb, vec3(0.0, 0.901, 0.0));
    let steps = (5.0 / dt) as usize;
    let mut top = 0.0f32;
    for step in 0..steps {
        let b = tree.character_body_3d_mut(id).unwrap();
        b.velocity.x = speed;
        b.velocity.y -= GRAVITY * dt;
        if jump && step == steps / 10 {
            b.velocity.y = 5.0;
        }
        tree.move_and_slide_3d(id, dt);
        top = top.max(tree.global_position_3d(id).y - 0.901);
    }
    top
}

#[test]
fn pressing_against_a_cliff_does_not_lift() {
    let capsule = Shape3D::capsule(0.4, 1.8);
    let cube = Shape3D::new_box(vec3(0.8, 1.8, 0.8));
    for deg in [50.0, 60.0, 70.0, 80.0, 85.0] {
        for (shape, speed, dt) in [
            (capsule, 5.0, DT),
            (cube, 5.0, DT),
            (cube, 8.0, 1.0 / 120.0),
        ] {
            let rise = rise_at_cliff(shape, deg, speed, dt, true, true);
            assert!(rise < 1.4, "{deg} degrees: jumped {rise} m");
            let rise = rise_at_cliff(shape, deg, speed, dt, false, true);
            assert!(rise < 0.02, "{deg} degrees: walked up {rise} m");
            // Allowed to slide up a little, but not to fly.
            let rise = rise_at_cliff(shape, deg, speed, dt, true, false);
            assert!(rise < 8.0, "{deg} degrees, not blocked: {rise} m");
        }
    }
}

#[test]
fn a_jump_into_a_wide_corner_comes_down() {
    for block in [true, false] {
        for inner in [91.0f32, 100.0, 120.0, 135.0, 150.0] {
            let mut tree = SceneTree::new();
            let floor = Shape3D::new_box(vec3(40.0, 2.0, 40.0));
            add_solid(&mut tree, floor, vec3(0.0, -1.0, 0.0), Quat::IDENTITY);
            let half = ((180.0 - inner) / 2.0).to_radians();
            for turn in [half, -half] {
                let turn = Quat::from_rotation_y(turn);
                let wall = Shape3D::new_box(vec3(2.0, 10.0, 16.0));
                add_solid(&mut tree, wall, turn * Vec3::NEG_X, turn);
            }
            let mut cb = CharacterBody3D::new(Shape3D::capsule(0.4, 1.8));
            cb.floor_block_on_wall = block;
            let id = spawn_char(&mut tree, cb, vec3(3.0, 0.901, 0.0));
            for step in 0..150 {
                if step == 60 {
                    tree.character_body_3d_mut(id).unwrap().velocity.y = 5.0;
                }
                step_walk(&mut tree, id, vec3(-5.0, 0.0, 0.0));
            }
            let on_floor = tree.character_body_3d(id).unwrap().is_on_floor();
            assert!(on_floor, "{inner} degrees hangs, block {block}");
        }
    }
}

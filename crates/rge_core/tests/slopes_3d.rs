//! Slopes, steps, `floor_max_angle`, `floor_stop_on_slope`,
//! `floor_constant_speed`, `floor_snap_length`, and `floor_block_on_wall`.

use rge_core::prelude::*;

const DT: f32 = 1.0 / 60.0;
const GRAVITY: f32 = 9.8;

/// Builds a long ramp tilted around Z by `angle_deg` (positive rises toward +X).
fn ramp_world(angle_deg: f32, cb: CharacterBody3D, start: Vec3) -> (SceneTree, NodeId) {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body_3d("Ramp", Shape3D::new_box(vec3(40.0, 1.0, 10.0))).with_transform_3d(
            Transform3D {
                position: vec3(0.0, 0.0, 0.0),
                rotation: Quat::from_rotation_z(angle_deg.to_radians()),
                scale: Vec3::ONE,
            },
        ),
    );
    let p = tree.add_child(
        root,
        Node::character_body_3d("Player", cb).with_position_3d(start),
    );
    tree.flush_ready();
    (tree, p)
}

fn step_walk(tree: &mut SceneTree, id: NodeId, vx: f32, vz: f32) {
    let b = tree.character_body_3d_mut(id).unwrap();
    b.velocity.x = vx;
    b.velocity.z = vz;
    b.velocity.y -= GRAVITY * DT;
    tree.move_and_slide_3d(id, DT);
}

#[test]
fn slopes_just_below_and_above_floor_max_angle() {
    for (max_deg, below_deg, above_deg) in [(45.0_f32, 43.0, 47.0), (30.0, 28.0, 32.0)] {
        // Just below floor_max_angle -> floor.
        let mut cb = CharacterBody3D::new(Shape3D::capsule(0.4, 1.8));
        cb.floor_max_angle = max_deg.to_radians();
        let (mut tree, p) = ramp_world(below_deg, cb, vec3(0.0, 2.5, 0.0));
        for _ in 0..60 {
            step_walk(&mut tree, p, 0.0, 0.0);
        }
        let b = tree.character_body_3d(p).unwrap();
        assert!(
            b.is_on_floor() && !b.is_on_wall(),
            "max={max_deg} slope={below_deg} should be floor"
        );
        let a = below_deg.to_radians();
        let expected_n = vec3(-a.sin(), a.cos(), 0.0);
        assert!(
            (b.floor_normal() - expected_n).length() < 1e-3,
            "normal {} vs {expected_n}",
            b.floor_normal()
        );

        // Just above floor_max_angle -> wall (slides down).
        let mut cb = CharacterBody3D::new(Shape3D::capsule(0.4, 1.8));
        cb.floor_max_angle = max_deg.to_radians();
        let (mut tree, p) = ramp_world(above_deg, cb, vec3(0.0, 2.5, 0.0));
        for _ in 0..60 {
            let b = tree.character_body_3d_mut(p).unwrap();
            b.velocity.y -= GRAVITY * DT;
            tree.move_and_slide_3d(p, DT);
        }
        let b = tree.character_body_3d(p).unwrap();
        assert!(
            b.is_on_wall() && !b.is_on_floor(),
            "max={max_deg} slope={above_deg} should be wall"
        );
        assert!(
            tree.global_position_3d(p).x < -0.5,
            "should slide down steep {above_deg}-deg wall: {}",
            tree.global_position_3d(p)
        );
    }
}

#[test]
fn floor_stop_on_slope_true_holds_still_and_false_slides_by_gravity() {
    let slope_deg = 30.0_f32;
    let a = slope_deg.to_radians();

    // floor_stop_on_slope = true: stands still on 30-degree slope.
    {
        let mut cb = CharacterBody3D::new(Shape3D::capsule(0.4, 1.8));
        cb.floor_stop_on_slope = true;
        let (mut tree, p) = ramp_world(slope_deg, cb, vec3(0.0, 2.2, 0.0));
        for _ in 0..60 {
            let b = tree.character_body_3d_mut(p).unwrap();
            b.velocity.y -= GRAVITY * DT;
            tree.move_and_slide_3d(p, DT);
        }
        assert!(tree.character_body_3d(p).unwrap().is_on_floor());
        let settled = tree.global_position_3d(p);
        for _ in 0..120 {
            let b = tree.character_body_3d_mut(p).unwrap();
            b.velocity.y -= GRAVITY * DT;
            tree.move_and_slide_3d(p, DT);
        }
        assert!(
            tree.global_position_3d(p).distance(settled) < 1e-3,
            "drifted from {settled} to {}",
            tree.global_position_3d(p)
        );
    }

    // floor_stop_on_slope = false: accelerates down the 30-degree slope at g * sin(30°).
    {
        let mut cb = CharacterBody3D::new(Shape3D::sphere(0.4));
        cb.floor_stop_on_slope = false;
        let (mut tree, p) = ramp_world(slope_deg, cb, vec3(0.0, 1.5, 0.0));
        // Land first, then zero velocity to measure a clean 1.0 s slide from rest.
        for _ in 0..45 {
            let b = tree.character_body_3d_mut(p).unwrap();
            b.velocity.y -= GRAVITY * DT;
            tree.move_and_slide_3d(p, DT);
        }
        assert!(tree.character_body_3d(p).unwrap().is_on_floor());
        tree.character_body_3d_mut(p).unwrap().velocity = Vec3::ZERO;
        let start = tree.global_position_3d(p);
        for _ in 0..60 {
            let b = tree.character_body_3d_mut(p).unwrap();
            b.velocity.y -= GRAVITY * DT;
            tree.move_and_slide_3d(p, DT);
        }
        let dist = tree.global_position_3d(p).distance(start);
        // Physics: s = 0.5 * g * sin(30°) * 1^2 = 2.45 m.
        let expected = 0.5 * GRAVITY * a.sin() * 1.0;
        assert!(
            (dist - expected).abs() < 0.25,
            "slope slide distance {dist} vs 0.5*g*sin(30)*t^2 = {expected}"
        );
        assert!(tree.global_position_3d(p).x < start.x - 1.5);
    }
}

#[test]
fn floor_constant_speed_uphill_and_downhill() {
    let slope_deg = 30.0_f32;
    let a = slope_deg.to_radians();
    let speed = 4.0_f32;
    let frames = 60;
    let t = frames as f32 * DT;

    let measure = |constant_speed: bool, vx: f32| -> f32 {
        let mut cb = CharacterBody3D::new(Shape3D::capsule(0.4, 1.8));
        cb.floor_constant_speed = constant_speed;
        cb.floor_snap_length = 0.25;
        let (mut tree, p) = ramp_world(slope_deg, cb, vec3(0.0, 2.0, 0.0));
        for _ in 0..45 {
            step_walk(&mut tree, p, 0.0, 0.0);
        }
        assert!(tree.character_body_3d(p).unwrap().is_on_floor());
        let start = tree.global_position_3d(p);
        for f in 0..frames {
            step_walk(&mut tree, p, vx, 0.0);
            assert!(
                tree.character_body_3d(p).unwrap().is_on_floor(),
                "constant={constant_speed} vx={vx} frame {f}: left slope"
            );
        }
        tree.global_position_3d(p).distance(start)
    };

    // Without floor_constant_speed: slower uphill (v * cos 30°), faster downhill (v / cos 30°).
    let slow_up = measure(false, speed);
    let fast_down = measure(false, -speed);
    assert!(
        (slow_up - speed * t * a.cos()).abs() < 0.15,
        "non-constant uphill {slow_up} vs {}",
        speed * t * a.cos()
    );
    assert!(
        (fast_down - speed * t / a.cos()).abs() < 0.15,
        "non-constant downhill {fast_down} vs {}",
        speed * t / a.cos()
    );

    // With floor_constant_speed: same speed uphill and downhill as on flat ground (4.0 m).
    let const_up = measure(true, speed);
    let const_down = measure(true, -speed);
    assert!(
        (const_up - speed * t).abs() < 0.15,
        "constant uphill {const_up} vs {}",
        speed * t
    );
    assert!(
        (const_down - speed * t).abs() < 0.15,
        "constant downhill {const_down} vs {}",
        speed * t
    );
}

#[test]
fn snapping_down_steps() {
    let run_step_drop = |drop_height: f32, snap_length: f32| -> (bool, f32) {
        let mut tree = SceneTree::new();
        let root = tree.root();
        // Upper step: x in [-5, 0], top at y = 0.
        tree.add_child(
            root,
            Node::static_body_3d("Upper", Shape3D::new_box(vec3(5.0, 1.0, 4.0)))
                .with_position_3d(vec3(-2.5, -0.5, 0.0)),
        );
        // Lower step: x in [0, 10], top at y = -drop_height.
        tree.add_child(
            root,
            Node::static_body_3d("Lower", Shape3D::new_box(vec3(10.0, 1.0, 4.0)))
                .with_position_3d(vec3(5.0, -0.5 - drop_height, 0.0)),
        );
        let mut cb = CharacterBody3D::new(Shape3D::new_box(vec3(0.6, 1.6, 0.6)));
        cb.floor_snap_length = snap_length;
        let p = tree.add_child(
            root,
            Node::character_body_3d("Player", cb).with_position_3d(vec3(-1.0, 0.801, 0.0)),
        );
        tree.flush_ready();
        for _ in 0..5 {
            step_walk(&mut tree, p, 0.0, 0.0);
        }
        let mut always_on_floor = true;
        // Walk past x = 0.5 so the whole box clears the upper step onto the lower step.
        for _ in 0..40 {
            step_walk(&mut tree, p, 3.0, 0.0);
            if !tree.character_body_3d(p).unwrap().is_on_floor() {
                always_on_floor = false;
            }
        }
        (always_on_floor, tree.global_position_3d(p).y)
    };

    // Step drop 0.08 m < floor_snap_length 0.1 m: stays glued to the floor the whole way.
    let (snapped, y) = run_step_drop(0.08, 0.1);
    assert!(snapped, "should snap down 0.08m step");
    assert!((y - (0.801 - 0.08)).abs() < 0.01, "landed at y={y}");

    // Step drop 0.25 m > floor_snap_length 0.1 m: detaches and falls into the air.
    let (snapped_big, _) = run_step_drop(0.25, 0.1);
    assert!(!snapped_big, "should detach over 0.25m drop");
}

#[test]
fn floor_block_on_wall_stops_climbing_steep_slopes() {
    let run = |block: bool| -> (Vec3, bool) {
        let mut tree = SceneTree::new();
        let root = tree.root();
        tree.add_child(
            root,
            Node::static_body_3d("Floor", Shape3D::world_boundary()),
        );
        // 60-degree steep wall rising toward +X (too steep for 45-degree floor_max_angle).
        tree.add_child(
            root,
            Node::static_body_3d("Steep", Shape3D::new_box(vec3(20.0, 0.5, 6.0)))
                .with_transform_3d(Transform3D {
                    position: vec3(4.0, 5.0, 0.0),
                    rotation: Quat::from_rotation_z(60f32.to_radians()),
                    scale: Vec3::ONE,
                }),
        );
        let mut cb = CharacterBody3D::new(Shape3D::capsule(0.4, 1.8));
        cb.floor_block_on_wall = block;
        let p = tree.add_child(
            root,
            Node::character_body_3d("Player", cb).with_position_3d(vec3(-1.0, 0.901, 0.0)),
        );
        tree.flush_ready();
        for _ in 0..5 {
            step_walk(&mut tree, p, 0.0, 0.0);
        }
        let mut top = tree.global_position_3d(p);
        for _ in 0..240 {
            step_walk(&mut tree, p, 4.0, 0.0);
            let at = tree.global_position_3d(p);
            if at.y > top.y {
                top = at;
            }
        }
        (top, tree.character_body_3d(p).unwrap().is_on_wall())
    };

    let (blocked_pos, blocked_wall) = run(true);
    let (unblocked_pos, unblocked_wall) = run(false);
    assert!(blocked_wall, "should report on_wall when blocked");
    assert!(
        (blocked_pos.y - 0.901).abs() < 0.05,
        "floor_block_on_wall=true must not climb steep wall: {blocked_pos}"
    );
    assert!(unblocked_wall, "steep slope is still classified as wall");
    assert!(
        (1.8..4.0).contains(&unblocked_pos.y),
        "floor_block_on_wall=false should run up the steep slope a little: {unblocked_pos}"
    );
}

#[test]
fn walks_smoothly_across_seams_of_sloped_box_floor() {
    let slope_deg = 25.0_f32;
    let a = slope_deg.to_radians();
    let rot = Quat::from_rotation_z(a);
    let along = vec3(a.cos(), a.sin(), 0.0);
    let normal = vec3(-a.sin(), a.cos(), 0.0);

    for (shape, half_h) in [
        (Shape3D::capsule(0.4, 1.8), 0.9_f32),
        (Shape3D::new_box(vec3(0.8, 1.8, 0.8)), 0.9),
    ] {
        let mut tree = SceneTree::new();
        let root = tree.root();
        for i in 0..4 {
            let center = along * (i as f32 * 3.0) - normal * 0.5;
            tree.add_child(
                root,
                Node::static_body_3d(
                    format!("SlopeTile{i}"),
                    Shape3D::new_box(vec3(3.0, 1.0, 6.0)),
                )
                .with_transform_3d(Transform3D {
                    position: center,
                    rotation: rot,
                    scale: Vec3::ONE,
                }),
            );
        }
        let mut cb = CharacterBody3D::new(shape);
        cb.floor_constant_speed = true;
        cb.floor_snap_length = 0.25;
        let p = tree.add_child(
            root,
            Node::character_body_3d("Player", cb).with_position_3d(vec3(0.0, half_h + 0.5, 0.0)),
        );
        tree.flush_ready();
        for _ in 0..30 {
            step_walk(&mut tree, p, 0.0, 0.0);
        }
        let start = tree.global_position_3d(p);
        for f in 0..90 {
            step_walk(&mut tree, p, 4.0, 0.0);
            let b = tree.character_body_3d(p).unwrap();
            assert!(b.is_on_floor(), "{shape:?} frame {f}: left sloped floor");
            assert!(
                !b.is_on_wall(),
                "{shape:?} frame {f}: hit seam wall {:?}",
                b.wall_normal()
            );
        }
        let climbed = tree.global_position_3d(p);
        assert!(climbed.x > start.x + 4.5 && climbed.y > start.y + 2.0);
    }
}

const MARGIN: f32 = 0.001;

fn all_shapes() -> [(Shape3D, f32); 3] {
    [
        (Shape3D::capsule(0.5, 2.0), 1.0),
        (Shape3D::new_box(vec3(1.0, 2.0, 1.0)), 1.0),
        (Shape3D::sphere(0.5), 0.5),
    ]
}

fn add_plane(tree: &mut SceneTree, angle_deg: f32) -> NodeId {
    tree.add_child(
        tree.root(),
        Node::static_body_3d("Plane", Shape3D::world_boundary()).with_transform_3d(Transform3D {
            position: Vec3::ZERO,
            rotation: Quat::from_rotation_z(angle_deg.to_radians()),
            scale: Vec3::ONE,
        }),
    )
}

fn add_box(tree: &mut SceneTree, size: Vec3, pos: Vec3, rot: Quat) -> NodeId {
    tree.add_child(
        tree.root(),
        Node::static_body_3d("Solid", Shape3D::new_box(size)).with_transform_3d(Transform3D {
            position: pos,
            rotation: rot,
            scale: Vec3::ONE,
        }),
    )
}

fn spawn_player(tree: &mut SceneTree, shape: Shape3D, pos: Vec3) -> NodeId {
    let id = tree.add_child(
        tree.root(),
        Node::character_body_3d("Player", CharacterBody3D::new(shape)).with_position_3d(pos),
    );
    tree.flush_ready();
    id
}

#[test]
fn slow_uphill_walk_does_not_stick_under_gravity() {
    for (shape, _) in all_shapes() {
        let mut tree = SceneTree::new();
        add_plane(&mut tree, 30.0);
        let id = spawn_player(&mut tree, shape, Vec3::Y * 2.0);
        tree.character_body_3d_mut(id).unwrap().floor_constant_speed = true;
        for _ in 0..60 {
            step_walk(&mut tree, id, 0.0, 0.0);
        }
        let start = tree.global_position_3d(id);
        for _ in 0..120 {
            step_walk(&mut tree, id, 0.08, 0.0);
        }
        let dist = tree.global_position_3d(id).distance(start);
        assert!(
            (dist - 0.16).abs() < 0.001,
            "{:?}: expected 0.16 m uphill, got {dist}",
            shape.kind
        );
    }
}

#[test]
fn steep_trough_counts_as_supported_floor() {
    let mut tree = SceneTree::new();
    add_plane(&mut tree, 60.0);
    add_plane(&mut tree, -60.0);
    let id = spawn_player(&mut tree, Shape3D::sphere(0.5), Vec3::Y * 1.002);
    for f in 0..180 {
        let b = tree.character_body_3d_mut(id).unwrap();
        b.velocity.y -= GRAVITY * DT;
        b.velocity.z = 2.0;
        tree.move_and_slide_3d(id, DT);
        assert!(
            tree.character_body_3d(id).unwrap().is_on_floor(),
            "frame {f}: lost grounding in trough"
        );
    }
    let b = tree.character_body_3d(id).unwrap();
    let p = tree.global_position_3d(id);
    assert!(
        (p.z - 6.0).abs() < 0.001 && b.floor_normal().distance(Vec3::Y) < 0.001,
        "pos={p} floor_normal={}",
        b.floor_normal()
    );
}

#[test]
fn constant_speed_does_not_shorten_horizontal_travel_on_landing() {
    let mut tree = SceneTree::new();
    add_plane(&mut tree, 0.0);
    let id = spawn_player(&mut tree, Shape3D::capsule(0.5, 2.0), Vec3::Y * 1.101);
    tree.character_body_3d_mut(id).unwrap().floor_constant_speed = true;
    tree.character_body_3d_mut(id).unwrap().velocity = vec3(3.0, -12.0, 0.0);
    tree.move_and_slide_3d(id, DT);
    let p = tree.global_position_3d(id);
    assert!(
        (p.x - 3.0 * DT).abs() < 1e-5,
        "expected horizontal 0.05 m, got {p}"
    );
}

#[test]
fn cresting_ramp_onto_flat_deck_does_not_hop() {
    for (shape, h) in all_shapes() {
        for deg in [30.0_f32, 44.0] {
            let q = Quat::from_rotation_z(deg.to_radians());
            let end = q * Vec3::X * 6.0;
            let mut tree = SceneTree::new();
            add_plane(&mut tree, 0.0);
            add_box(
                &mut tree,
                vec3(6.0, 0.5, 5.0),
                end * 0.5 - q * Vec3::Y * 0.25,
                q,
            );
            add_box(
                &mut tree,
                vec3(40.0, 1.0, 5.0),
                end + vec3(20.0, -0.5, 0.0),
                Quat::IDENTITY,
            );
            let id = spawn_player(&mut tree, shape, vec3(-2.0, h + MARGIN, 0.0));
            tree.character_body_3d_mut(id).unwrap().floor_constant_speed = true;
            step_walk(&mut tree, id, 0.0, 0.0);

            let mut max_y = 0.0_f32;
            let mut max_fall = 0.0_f32;
            for _ in 0..180 {
                let prev = tree.global_position_3d(id);
                step_walk(&mut tree, id, 4.0, 0.0);
                let p = tree.global_position_3d(id);
                assert!(tree.character_body_3d(id).unwrap().is_on_floor());
                max_y = max_y.max(p.y);
                max_fall = max_fall.max(prev.y - p.y);
            }
            let target = end.y + h + MARGIN;
            assert!(
                max_y <= target + 0.002 && max_fall <= 0.002,
                "{:?} {deg}deg: target={target} max_y={max_y} max_fall={max_fall}",
                shape.kind
            );

            // Walk back down the ramp onto the lower floor cleanly.
            for _ in 0..240 {
                step_walk(&mut tree, id, -4.0, 0.0);
                assert!(tree.character_body_3d(id).unwrap().is_on_floor());
                if tree.global_position_3d(id).x < -1.0 {
                    break;
                }
            }
            assert!((tree.global_position_3d(id).y - h - MARGIN).abs() < 0.001);
        }
    }
}

#[test]
fn floor_against_steep_slope_and_far_ramps() {
    // 1. Flat floor meeting steep walls (> floor_max_angle): stays grounded and slides sideways.
    for (shape, h) in all_shapes() {
        let mut tree = SceneTree::new();
        add_plane(&mut tree, 0.0);
        add_plane(&mut tree, 60.0);
        let id = spawn_player(&mut tree, shape, vec3(-2.0, h + MARGIN, 0.0));
        for i in 0..180 {
            step_walk(&mut tree, id, 4.0, if i < 90 { 0.0 } else { 2.0 });
            assert!(tree.character_body_3d(id).unwrap().is_on_floor());
            assert!((tree.global_position_3d(id).y - h - MARGIN).abs() < 0.002);
        }
        let p = tree.global_position_3d(id);
        assert!(
            p.x <= 0.01 && (p.z - 3.0).abs() < 0.002,
            "{:?} {p}",
            shape.kind
        );
    }

    // 2. Constant-speed ramp walking at 10 km world coordinates.
    for (shape, _) in all_shapes() {
        let base = Vec3::splat(10_000.0);
        let q = Quat::from_rotation_z(30f32.to_radians());
        let mut tree = SceneTree::new();
        add_box(
            &mut tree,
            vec3(1000.0, 1.0, 1000.0),
            base - q * Vec3::Y * 0.5,
            q,
        );
        let id = spawn_player(&mut tree, shape, base + Vec3::Y * 2.5);
        tree.character_body_3d_mut(id).unwrap().floor_constant_speed = true;
        for _ in 0..60 {
            step_walk(&mut tree, id, 0.0, 0.0);
        }
        for v in [4.0_f32, -4.0] {
            for _ in 0..90 {
                let prev = tree.global_position_3d(id);
                step_walk(&mut tree, id, v, 0.0);
                let p = tree.global_position_3d(id);
                assert!(tree.character_body_3d(id).unwrap().is_on_floor());
                assert!(
                    (p - prev - q * Vec3::X * v * DT).length() < 0.003,
                    "{:?} v={v}",
                    shape.kind
                );
            }
        }
    }
}

#[test]
fn wedged_between_vertical_wall_and_steep_edge_is_on_floor() {
    for (shape, edge_x) in [
        (Shape3D::capsule(0.4, 1.8), 0.72_f32),
        (Shape3D::capsule(0.4, 1.8), 0.70),
        (Shape3D::capsule(0.4, 1.8), 0.76),
        (Shape3D::sphere(0.5), 0.72),
    ] {
        let mut tree = SceneTree::new();
        add_box(
            &mut tree,
            vec3(2.0, 10.0, 10.0),
            vec3(-1.0, 0.0, 0.0),
            Quat::IDENTITY,
        );
        add_box(
            &mut tree,
            vec3(4.0, 2.0, 10.0),
            vec3(edge_x + 2.0, 0.0, 0.0),
            Quat::IDENTITY,
        );
        let id = spawn_player(&mut tree, shape, vec3(0.45, 3.0, 0.0));
        for _ in 0..120 {
            step_walk(&mut tree, id, -1.0, 0.0);
        }
        for f in 0..120 {
            step_walk(&mut tree, id, 0.0, 0.0);
            assert!(
                tree.character_body_3d(id).unwrap().is_on_floor(),
                "{:?} edge_x={edge_x} rest frame {f}: expected on_floor",
                shape.kind
            );
        }
    }
}

#[test]
fn walking_down_along_a_leaning_wall_keeps_the_floor() {
    for (slope, lean, vx, vz) in [
        (-15.0f32, 10.0f32, 2.828, -2.828),
        (-30.0, 3.0, 2.828, -2.828),
        (-20.0, 5.0, 4.0, -1.0),
    ] {
        let mut tree = SceneTree::new();
        let ramp = Quat::from_rotation_z(slope.to_radians());
        let wall = Quat::from_rotation_x(-lean.to_radians());
        for (size, at, rotation) in [
            (vec3(60.0, 2.0, 60.0), ramp * Vec3::NEG_Y, ramp),
            (vec3(60.0, 60.0, 2.0), wall * Vec3::NEG_Z, wall),
        ] {
            let solid = Node::static_body_3d("Solid", Shape3D::new_box(size));
            let place = Transform3D {
                position: at,
                rotation,
                scale: Vec3::ONE,
            };
            tree.add_child(tree.root(), solid.with_transform_3d(place));
        }
        let cb = CharacterBody3D::new(Shape3D::capsule(0.4, 1.8));
        let body = Node::character_body_3d("Player", cb).with_position_3d(vec3(0.0, 2.1, 4.0));
        let id = tree.add_child(tree.root(), body);
        tree.flush_ready();
        for _ in 0..60 {
            step_walk(&mut tree, id, 0.0, 0.0);
        }
        for step in 60..300 {
            step_walk(&mut tree, id, vx, vz);
            let on_floor = tree.character_body_3d(id).unwrap().is_on_floor();
            assert!(on_floor, "slope {slope}, wall {lean}: in the air at {step}");
        }
    }
}

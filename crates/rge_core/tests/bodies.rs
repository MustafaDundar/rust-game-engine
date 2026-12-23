//! CharacterBody2D / StaticBody2D behaviour.

use rge_core::MotionMode;
use rge_core::prelude::*;

const DT: f32 = 1.0 / 60.0;
const GRAVITY: f32 = 1400.0;

/// Floor whose top edge is at y = 500, plus a wall at x = 600..640 and a ceiling at y = 100..120.
fn level() -> SceneTree {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body(
            "Floor",
            Shape2D::Rect {
                size: vec2(2000.0, 100.0),
            },
        )
        .with_position(vec2(0.0, 550.0)),
    );
    tree.add_child(
        root,
        Node::static_body(
            "Wall",
            Shape2D::Rect {
                size: vec2(40.0, 600.0),
            },
        )
        .with_position(vec2(620.0, 200.0)),
    );
    tree.add_child(
        root,
        Node::static_body(
            "Ceiling",
            Shape2D::Rect {
                size: vec2(400.0, 20.0),
            },
        )
        .with_position(vec2(0.0, 110.0)),
    );
    tree.flush_ready();
    tree
}

fn spawn(tree: &mut SceneTree, shape: Shape2D, pos: Vec2) -> NodeId {
    let id = tree.add_child(
        tree.root(),
        Node::character_body("Player", shape).with_position(pos),
    );
    tree.flush_ready();
    id
}

/// Applies gravity and moves for `frames` physics frames.
fn simulate(tree: &mut SceneTree, id: NodeId, frames: u32, walk: f32) {
    for _ in 0..frames {
        let body = tree.body_mut(id).unwrap();
        body.velocity.y += GRAVITY * DT;
        body.velocity.x = walk;
        tree.move_and_slide(id, DT);
    }
}

fn pos(tree: &SceneTree, id: NodeId) -> Vec2 {
    tree.node(id).unwrap().transform.position
}

#[test]
fn falls_and_lands_on_the_floor() {
    let mut tree = level();
    let p = spawn(
        &mut tree,
        Shape2D::Rect {
            size: vec2(20.0, 40.0),
        },
        vec2(0.0, 300.0),
    );
    simulate(&mut tree, p, 120, 0.0);
    let body = tree.body_mut(p).unwrap().clone();
    assert!(body.is_on_floor());
    assert_eq!(body.floor_normal(), Vec2::NEG_Y);
    assert!(
        body.velocity.y.abs() < 1e-3,
        "vertical velocity is cancelled: {:?}",
        body.velocity
    );
    // Bottom of the box rests just above y = 500 (safe margin).
    let bottom = pos(&tree, p).y + 20.0;
    assert!((bottom - 500.0).abs() < 0.2, "bottom at {bottom}");
}

#[test]
fn stays_on_floor_frame_after_frame() {
    let mut tree = level();
    let p = spawn(
        &mut tree,
        Shape2D::Rect {
            size: vec2(20.0, 40.0),
        },
        vec2(0.0, 470.0),
    );
    simulate(&mut tree, p, 30, 0.0);
    for _ in 0..30 {
        simulate(&mut tree, p, 1, 0.0);
        assert!(tree.body_mut(p).unwrap().is_on_floor());
    }
}

#[test]
fn walking_into_a_wall_stops_and_reports_it() {
    let mut tree = level();
    let p = spawn(
        &mut tree,
        Shape2D::Rect {
            size: vec2(20.0, 40.0),
        },
        vec2(400.0, 470.0),
    );
    simulate(&mut tree, p, 120, 300.0);
    let body = tree.body_mut(p).unwrap().clone();
    assert!(body.is_on_wall() && body.is_on_floor());
    assert_eq!(body.wall_normal(), Vec2::NEG_X);
    let right = pos(&tree, p).x + 10.0;
    assert!((right - 600.0).abs() < 0.2, "right edge at {right}");
}

#[test]
fn slides_along_the_floor_when_landing_diagonally() {
    let mut tree = level();
    let p = spawn(
        &mut tree,
        Shape2D::Circle { radius: 10.0 },
        vec2(0.0, 400.0),
    );
    simulate(&mut tree, p, 60, 120.0);
    let x = pos(&tree, p).x;
    // One second at 120 px/s: horizontal motion is not eaten by the landing.
    assert!((x - 120.0).abs() < 1.0, "x = {x}");
    assert!(tree.body_mut(p).unwrap().is_on_floor());
}

#[test]
fn jumping_into_the_ceiling() {
    let mut tree = level();
    let p = spawn(
        &mut tree,
        Shape2D::Rect {
            size: vec2(20.0, 40.0),
        },
        vec2(0.0, 200.0),
    );
    tree.body_mut(p).unwrap().velocity = vec2(0.0, -900.0);
    // 60px to the ceiling at 15px per frame: it is reached on the 4th frame.
    let mut hit_on = None;
    for frame in 1..=6 {
        tree.move_and_slide(p, DT);
        if hit_on.is_none() && tree.body_mut(p).unwrap().is_on_ceiling() {
            hit_on = Some(frame);
        }
    }
    assert_eq!(hit_on, Some(4));
    let body = tree.body_mut(p).unwrap().clone();
    assert!(
        body.velocity.y >= 0.0,
        "upward velocity removed: {:?}",
        body.velocity
    );
    let top = pos(&tree, p).y - 20.0;
    assert!((top - 120.0).abs() < 0.2, "top at {top}");
}

#[test]
fn fast_bodies_do_not_tunnel_through_thin_walls() {
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::static_body(
            "Thin",
            Shape2D::Rect {
                size: vec2(2.0, 200.0),
            },
        )
        .with_position(vec2(100.0, 0.0)),
    );
    let p = spawn(&mut tree, Shape2D::Circle { radius: 4.0 }, vec2(0.0, 0.0));
    tree.body_mut(p).unwrap().velocity = vec2(60_000.0, 0.0); // 1000 px per frame
    tree.move_and_slide(p, DT);
    assert!(
        pos(&tree, p).x < 95.0,
        "stopped before the wall: {}",
        pos(&tree, p).x
    );
}

#[test]
fn collision_masks_filter_solids() {
    let mut tree = level();
    let p = tree.add_child(
        tree.root(),
        Node::character_body(
            "Ghost",
            Shape2D::Rect {
                size: vec2(20.0, 40.0),
            },
        )
        .with_position(vec2(0.0, 400.0))
        .with_collision_mask(0b10),
    );
    tree.flush_ready();
    simulate(&mut tree, p, 60, 0.0);
    assert!(pos(&tree, p).y > 600.0, "fell through the floor on layer 1");
    assert!(!tree.body_mut(p).unwrap().is_on_floor());
}

#[test]
fn floating_mode_treats_everything_as_walls() {
    let mut tree = level();
    let p = spawn(
        &mut tree,
        Shape2D::Circle { radius: 10.0 },
        vec2(0.0, 470.0),
    );
    tree.body_mut(p).unwrap().motion_mode = MotionMode::Floating;
    // 30px per frame, the floor is 20px below.
    tree.body_mut(p).unwrap().velocity = vec2(0.0, 1800.0);
    tree.move_and_slide(p, DT);
    let body = tree.body_mut(p).unwrap().clone();
    assert!(body.is_on_wall() && !body.is_on_floor());
}

#[test]
fn bodies_in_child_positions_move_in_world_space() {
    let mut tree = level();
    let holder = tree.add_child(
        tree.root(),
        Node::node2d("Holder").with_position(vec2(100.0, 0.0)),
    );
    let p = tree.add_child(
        holder,
        Node::character_body(
            "P",
            Shape2D::Rect {
                size: vec2(20.0, 40.0),
            },
        )
        .with_position(vec2(0.0, 300.0)),
    );
    tree.flush_ready();
    simulate(&mut tree, p, 120, 0.0);
    // Local x is unchanged and it still lands on the floor at the right world height.
    assert_eq!(pos(&tree, p).x, 0.0);
    assert!((tree.global_transform(p).translation.y + 20.0 - 500.0).abs() < 0.2);
}

#[test]
fn areas_report_bodies_entering_and_leaving() {
    struct Counter {
        entered: u32,
        exited: u32,
    }
    impl Script for Counter {
        fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, _args: &[Variant]) {
            match method {
                "in" => self.entered += 1,
                "out" => self.exited += 1,
                _ => {}
            }
        }
    }
    let mut tree = level();
    let coin = tree.add_child(
        tree.root(),
        Node::area("Coin", Shape2D::Circle { radius: 10.0 })
            .with_position(vec2(200.0, 480.0))
            .with_script(Counter {
                entered: 0,
                exited: 0,
            })
            .with_connection(".", "body_entered", "in")
            .with_connection(".", "body_exited", "out"),
    );
    let p = spawn(
        &mut tree,
        Shape2D::Rect {
            size: vec2(20.0, 40.0),
        },
        vec2(0.0, 470.0),
    );
    // Walk right across the coin, driving the full physics step.
    for _ in 0..180 {
        let body = tree.body_mut(p).unwrap();
        body.velocity = vec2(150.0, body.velocity.y + GRAVITY * DT);
        tree.move_and_slide(p, DT);
        tree.physics_step(DT);
    }
    let c = tree.script_mut::<Counter>(coin).unwrap();
    assert_eq!((c.entered, c.exited), (1, 1));
}

#[test]
fn areas_without_a_size_meet_as_before() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let body = Shape2D::Circle { radius: 20.0 };
    let body = tree.add_child(root, Node::static_body("Body", body));
    let mut met = Vec::new();
    for size in [Vec2::ZERO, vec2(-10.0, -10.0), vec2(10.0, 0.0)] {
        for angle in [0.0, 0.5] {
            let area = Node::area("Area", Shape2D::Rect { size }).with_rotation(angle);
            let area = tree.add_child(root, area);
            tree.physics_step(DT);
            met.push(tree.get_overlapping_bodies(area) == [body]);
        }
    }
    // A turned one becomes a polygon, which is never empty.
    assert_eq!(met, [false, false, false, true, false, false]);
}

#[test]
fn one_way_platforms_can_be_jumped_through_and_stood_on() {
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::one_way_platform(
            "Ledge",
            Shape2D::Rect {
                size: vec2(200.0, 20.0),
            },
        )
        .with_position(vec2(0.0, 300.0)),
    );
    // Start below the ledge and jump up through it.
    let p = spawn(
        &mut tree,
        Shape2D::Rect {
            size: vec2(20.0, 40.0),
        },
        vec2(0.0, 400.0),
    );
    tree.body_mut(p).unwrap().velocity = vec2(0.0, -900.0);
    let mut lowest_top = f32::MAX;
    for _ in 0..90 {
        let body = tree.body_mut(p).unwrap();
        body.velocity.y += GRAVITY * DT;
        tree.move_and_slide(p, DT);
        lowest_top = lowest_top.min(pos(&tree, p).y);
    }
    assert!(lowest_top < 250.0, "rose above the ledge: {lowest_top}");
    let body = tree.body_mut(p).unwrap().clone();
    assert!(body.is_on_floor(), "landed on top");
    assert!(
        (pos(&tree, p).y + 20.0 - 290.0).abs() < 0.2,
        "standing on the ledge top (y = 290)"
    );

    // Walking sideways into it from the side at its height passes through.
    let side = spawn(
        &mut tree,
        Shape2D::Rect {
            size: vec2(20.0, 10.0),
        },
        vec2(-200.0, 300.0),
    );
    tree.body_mut(side).unwrap().velocity = vec2(600.0, 0.0);
    for _ in 0..30 {
        tree.move_and_slide(side, DT);
    }
    assert!(pos(&tree, side).x > 100.0, "not blocked from the side");
}

#[test]
fn dropping_through_a_one_way_platform_with_masks() {
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::one_way_platform(
            "Ledge",
            Shape2D::Rect {
                size: vec2(200.0, 20.0),
            },
        )
        .with_position(vec2(0.0, 300.0))
        .with_collision_layer(0b10),
    );
    let p = tree.add_child(
        tree.root(),
        Node::character_body(
            "P",
            Shape2D::Rect {
                size: vec2(20.0, 40.0),
            },
        )
        .with_position(vec2(0.0, 260.0))
        .with_collision_mask(0b11),
    );
    tree.flush_ready();
    simulate(&mut tree, p, 30, 0.0);
    assert!(tree.body_mut(p).unwrap().is_on_floor());
    // Stop colliding with layer 2 to drop down.
    tree.body_mut(p).unwrap().collision_mask = 0b01;
    simulate(&mut tree, p, 30, 0.0);
    assert!(pos(&tree, p).y > 330.0, "fell through: {}", pos(&tree, p).y);
}

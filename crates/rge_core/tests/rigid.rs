//! RigidBody2D simulation: falling, resting, stacking, bouncing, friction,
//! ramps, impulses, sleeping and interaction with other node types.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{RigidBody, Shape2D};

const DT: f32 = 1.0 / 60.0;

fn run(tree: &mut SceneTree, seconds: f32) {
    for _ in 0..(seconds / DT).round() as usize {
        tree.physics_step(DT);
        tree.process_step(DT);
        tree.input.end_frame();
    }
}

fn ground(tree: &mut SceneTree) -> NodeId {
    let root = tree.root();
    // Top surface at y = 500.
    tree.add_child(
        root,
        Node::static_body(
            "Ground",
            Shape2D::Rect {
                size: vec2(2000.0, 100.0),
            },
        )
        .with_position(vec2(0.0, 550.0)),
    )
}

fn crate_at(tree: &mut SceneTree, name: &str, pos: Vec2) -> NodeId {
    let root = tree.root();
    tree.add_child(
        root,
        Node::rigid_body(
            name,
            Shape2D::Rect {
                size: vec2(40.0, 40.0),
            },
        )
        .with_position(pos),
    )
}

fn body(tree: &SceneTree, id: NodeId) -> &RigidBody {
    tree.rigid_body(id).unwrap()
}

fn pos(tree: &SceneTree, id: NodeId) -> Vec2 {
    tree.node(id).unwrap().transform.position
}

#[test]
fn falls_with_godot_gravity_and_damping() {
    let mut tree = SceneTree::new();
    let id = crate_at(&mut tree, "Box", vec2(0.0, 0.0));
    run(&mut tree, 1.0);
    let v = body(&tree, id).linear_velocity;
    // 980 px/s² for one second, minus the default linear damp of 0.1/s.
    assert!(v.y > 900.0 && v.y < 980.0, "{v}");
    assert!(pos(&tree, id).y > 440.0 && pos(&tree, id).y < 490.0);
}

#[test]
fn a_box_lands_rests_and_falls_asleep() {
    let mut tree = SceneTree::new();
    ground(&mut tree);
    let id = crate_at(&mut tree, "Box", vec2(0.0, 300.0));
    run(&mut tree, 3.0);
    let y = pos(&tree, id).y;
    // Resting on y = 500 with half height 20: center at 480 (minus allowed overlap).
    assert!((y - 480.0).abs() < 1.0, "{y}");
    assert!(body(&tree, id).sleeping, "settles and sleeps");
    assert!(tree.node(id).unwrap().transform.rotation.abs() < 1e-3);
}

#[test]
fn a_stack_of_boxes_stays_up() {
    let mut tree = SceneTree::new();
    ground(&mut tree);
    let ids: Vec<NodeId> = (0..6)
        .map(|i| {
            crate_at(
                &mut tree,
                &format!("B{i}"),
                vec2(0.0, 480.0 - i as f32 * 40.5),
            )
        })
        .collect();
    run(&mut tree, 6.0);
    for (i, &id) in ids.iter().enumerate() {
        let p = pos(&tree, id);
        assert!(p.x.abs() < 2.0, "box {i} drifted to {p}");
        assert!(
            (p.y - (480.0 - i as f32 * 40.0)).abs() < 2.5,
            "box {i} at {p}"
        );
    }
    assert!(
        ids.iter().all(|&id| body(&tree, id).sleeping),
        "the stack sleeps"
    );
}

#[test]
fn bouncy_balls_bounce() {
    let mut tree = SceneTree::new();
    ground(&mut tree);
    let root = tree.root();
    let ball = tree.add_child(
        root,
        Node::rigid_body("Ball", Shape2D::Circle { radius: 10.0 })
            .with_position(vec2(0.0, 290.0))
            .with_rigid(|b| b.bounce = 0.8),
    );
    // Falls ~200 px, hits the ground, then moves up again.
    let mut lowest = f32::MIN;
    let mut rose = false;
    for _ in 0..90 {
        run(&mut tree, DT);
        let y = pos(&tree, ball).y;
        if y > lowest {
            lowest = y;
        } else if lowest - y > 60.0 {
            rose = true;
        }
    }
    assert!(lowest > 485.0, "reached the ground ({lowest})");
    assert!(rose, "bounced back up");
}

#[test]
fn friction_stops_sliding_and_ice_does_not() {
    let mut tree = SceneTree::new();
    ground(&mut tree);
    let rough = crate_at(&mut tree, "Rough", vec2(-500.0, 480.0));
    let ice = crate_at(&mut tree, "Ice", vec2(0.0, 480.0));
    tree.rigid_body_mut(rough).unwrap().linear_velocity = vec2(300.0, 0.0);
    let b = tree.rigid_body_mut(ice).unwrap();
    b.linear_velocity = vec2(300.0, 0.0);
    b.friction = 0.0;
    b.lock_rotation = true;
    run(&mut tree, 1.0);
    assert!(body(&tree, rough).linear_velocity.x.abs() < 5.0, "stopped");
    let v = body(&tree, ice).linear_velocity.x;
    assert!(v > 250.0, "ice keeps sliding (only air damping): {v}");
}

#[test]
fn balls_roll_down_ramps() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body(
            "Ramp",
            Shape2D::Rect {
                size: vec2(800.0, 20.0),
            },
        )
        .with_position(vec2(0.0, 300.0))
        .with_rotation(0.3),
    );
    let ball = tree.add_child(
        root,
        Node::rigid_body("Ball", Shape2D::Circle { radius: 12.0 })
            .with_position(vec2(-200.0, 200.0)),
    );
    run(&mut tree, 1.5);
    let b = body(&tree, ball);
    assert!(
        b.linear_velocity.x > 100.0,
        "rolls downhill: {}",
        b.linear_velocity
    );
    assert!(
        b.angular_velocity > 2.0,
        "and spins clockwise: {}",
        b.angular_velocity
    );
    assert!(pos(&tree, ball).x > -150.0);
}

#[test]
fn impulses_push_and_wake_bodies() {
    let mut tree = SceneTree::new();
    ground(&mut tree);
    let id = crate_at(&mut tree, "Box", vec2(0.0, 480.0));
    run(&mut tree, 2.0);
    assert!(body(&tree, id).sleeping);
    tree.apply_central_impulse(id, vec2(0.0, -400.0));
    assert!(!body(&tree, id).sleeping);
    assert_eq!(body(&tree, id).linear_velocity, vec2(0.0, -400.0));
    run(&mut tree, 0.2);
    assert!(pos(&tree, id).y < 450.0, "jumped");
    // An off-center impulse also spins the body: pushing the top to the right
    // turns it clockwise, which is positive with +y down (like Godot).
    tree.apply_impulse(id, vec2(100.0, 0.0), vec2(0.0, -20.0));
    assert!(body(&tree, id).angular_velocity > 0.0);
}

#[test]
fn a_falling_box_wakes_a_sleeping_one() {
    let mut tree = SceneTree::new();
    ground(&mut tree);
    let bottom = crate_at(&mut tree, "Bottom", vec2(0.0, 480.0));
    run(&mut tree, 2.0);
    assert!(body(&tree, bottom).sleeping);
    let top = crate_at(&mut tree, "Top", vec2(10.0, 300.0));
    run(&mut tree, 1.0);
    // The top box landed on the bottom one instead of falling through it.
    assert!(
        (pos(&tree, top).y - 440.0).abs() < 2.0,
        "{}",
        pos(&tree, top)
    );
    assert!(pos(&tree, bottom).y > 478.0);
}

#[test]
fn a_platform_that_hits_a_sleeping_pile_wakes_it() {
    let mut tree = SceneTree::new();
    ground(&mut tree);
    let root = tree.root();
    let boxes =
        [480.0, 440.0, 400.0].map(|y| crate_at(&mut tree, &format!("Box{y}"), vec2(0.0, y)));
    let rail = tree.add_child(root, Node::node2d("Rail"));
    let size = vec2(100.0, 20.0);
    let platform = Node::static_body("Platform", Shape2D::Rect { size });
    tree.add_child(rail, platform.with_position(vec2(-100.0, 480.0)));
    run(&mut tree, 3.0);
    assert!(boxes.iter().all(|&b| body(&tree, b).sleeping));
    for _ in 0..60 {
        tree.node_mut(rail).unwrap().transform.position.x += 1.0;
        run(&mut tree, DT);
    }
    let bottom = pos(&tree, boxes[0]);
    assert!(bottom.x > 25.0 && bottom.y < 481.0, "{bottom}");
    assert!(pos(&tree, boxes[2]).y < 481.0);
}

#[test]
fn contact_monitor_reports_bodies() {
    let log: Rc<RefCell<Vec<String>>> = Default::default();
    struct Rec(Rc<RefCell<Vec<String>>>);
    impl Script for Rec {
        fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
            let other = args[0]
                .as_node()
                .and_then(|n| ctx.tree.node(n))
                .map(|n| n.name.clone());
            self.0
                .borrow_mut()
                .push(format!("{method}:{}", other.unwrap_or_default()));
        }
    }
    let mut tree = SceneTree::new();
    ground(&mut tree);
    let root = tree.root();
    let id = tree.add_child(
        root,
        Node::rigid_body(
            "Box",
            Shape2D::Rect {
                size: vec2(40.0, 40.0),
            },
        )
        .with_position(vec2(0.0, 420.0))
        .with_rigid(|b| b.contact_monitor = true)
        .with_script(Rec(log.clone()))
        .with_connection(".", "body_entered", "body_entered")
        .with_connection(".", "body_exited", "body_exited"),
    );
    run(&mut tree, 1.0);
    assert_eq!(*log.borrow(), ["body_entered:Ground"]);
    assert_eq!(body(&tree, id).colliding_bodies().len(), 1);
    tree.apply_central_impulse(id, vec2(0.0, -600.0));
    run(&mut tree, 0.1);
    assert_eq!(*log.borrow(), ["body_entered:Ground", "body_exited:Ground"]);
}

#[test]
fn characters_stand_on_rigid_bodies_and_areas_see_them() {
    let mut tree = SceneTree::new();
    ground(&mut tree);
    let root = tree.root();
    let box_ = crate_at(&mut tree, "Box", vec2(0.0, 480.0));
    tree.rigid_body_mut(box_).unwrap().mass = 50.0;
    let player = tree.add_child(
        root,
        Node::character_body(
            "Player",
            Shape2D::Rect {
                size: vec2(20.0, 40.0),
            },
        )
        .with_position(vec2(0.0, 380.0)),
    );
    let area = tree.add_child(
        root,
        Node::area(
            "Sensor",
            Shape2D::Rect {
                size: vec2(100.0, 100.0),
            },
        )
        .with_position(vec2(0.0, 480.0)),
    );
    for _ in 0..60 {
        if let Some(c) = tree.body_mut(player) {
            c.velocity.y += 980.0 * DT;
        }
        tree.move_and_slide(player, DT);
        run(&mut tree, DT);
    }
    let c = tree.node(player).unwrap();
    let NodeKind::CharacterBody2D(cb) = &c.kind else {
        unreachable!()
    };
    assert!(cb.is_on_floor(), "standing on the box");
    assert!(
        (c.transform.position.y - 440.0).abs() < 1.5,
        "{}",
        c.transform.position
    );
    let _ = area;
    assert!(tree.get_overlapping_bodies(area).contains(&box_));
}

#[test]
fn frozen_bodies_hold_still_and_block() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let shelf = tree.add_child(
        root,
        Node::rigid_body(
            "Shelf",
            Shape2D::Rect {
                size: vec2(200.0, 20.0),
            },
        )
        .with_position(vec2(0.0, 300.0))
        .with_rigid(|b| b.freeze = true),
    );
    let id = crate_at(&mut tree, "Box", vec2(0.0, 200.0));
    run(&mut tree, 2.0);
    assert_eq!(pos(&tree, shelf), vec2(0.0, 300.0));
    assert!((pos(&tree, id).y - 270.0).abs() < 1.0, "{}", pos(&tree, id));
}

#[cfg(all(feature = "scene", feature = "image"))]
#[test]
fn rigid_bodies_round_trip_through_scene_files() {
    use rge_core::PackedScene;
    let text = r#"(name: "Ball", type: "RigidBody2D", shape: Circle(radius: 8), mass: 2,
        bounce: 0.5, friction: 0.3, linear_velocity: (100, 0), angular_speed: 3,
        lock_rotation: true, contact_monitor: true, position: (5, 6))"#;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let id = tree.add_child(root, node);
    let b = body(&tree, id);
    assert_eq!((b.mass, b.bounce, b.friction), (2.0, 0.5, 0.3));
    assert_eq!(
        (b.linear_velocity, b.angular_velocity),
        (vec2(100.0, 0.0), 3.0)
    );
    assert!(b.lock_rotation && b.contact_monitor);
    let packed = PackedScene::pack(&tree, id, ".").unwrap();
    let again = PackedScene::parse(&packed.to_ron().unwrap(), ".").unwrap();
    assert_eq!(again.root, packed.root);
}

#[test]
fn a_tilted_box_tips_over_and_lies_flat() {
    let mut tree = SceneTree::new();
    ground(&mut tree);
    let root = tree.root();
    let id = tree.add_child(
        root,
        Node::rigid_body(
            "Box",
            Shape2D::Rect {
                size: vec2(60.0, 20.0),
            },
        )
        .with_position(vec2(0.0, 420.0))
        .with_rotation(1.2),
    );
    run(&mut tree, 4.0);
    let r = tree.node(id).unwrap().transform.rotation;
    // Lands on a corner, falls onto one of its faces.
    let quarter = std::f32::consts::FRAC_PI_2;
    let off = (r / quarter - (r / quarter).round()).abs() * quarter;
    assert!(off < 0.02, "rotation {r}");
    let y = pos(&tree, id).y;
    let half_h = if ((r / quarter).round() as i32) % 2 == 0 {
        10.0
    } else {
        30.0
    };
    assert!((y - (500.0 - half_h)).abs() < 1.0, "y {y} for rotation {r}");
}

#[test]
#[ignore]
fn bench_many_boxes() {
    let mut tree = SceneTree::new();
    ground(&mut tree);
    for i in 0..200 {
        let x = (i % 20) as f32 * 45.0 - 450.0;
        let y = 470.0 - (i / 20) as f32 * 45.0;
        crate_at(&mut tree, &format!("B{i}"), vec2(x, y));
    }
    let t = std::time::Instant::now();
    run(&mut tree, 2.0);
    println!("200 boxes, 120 steps: {:?} per step", t.elapsed() / 120);
}

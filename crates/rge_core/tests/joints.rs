//! PinJoint2D, DampedSpringJoint2D and GrooveJoint2D.

use rge_core::JointKind;
use rge_core::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn run(tree: &mut SceneTree, seconds: f32, mut each: impl FnMut(&SceneTree)) {
    for _ in 0..(seconds / DT).round() as usize {
        tree.physics_step(DT);
        tree.process_step(DT);
        each(tree);
    }
}

fn pos(tree: &SceneTree, id: NodeId) -> Vec2 {
    tree.global_transform(id).translation
}

fn ball(name: &str, at: Vec2) -> Node {
    Node::rigid_body(name, Shape2D::Circle { radius: 8.0 }).with_position(at)
}

#[test]
fn a_pin_to_the_world_makes_a_pendulum() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let b = tree.add_child(root, ball("Ball", vec2(100.0, 0.0)));
    tree.add_child(root, Node::pin_joint("Pin", "../Ball", ""));
    let (mut min_x, mut max_dev) = (f32::MAX, 0.0f32);
    run(&mut tree, 3.0, |t| {
        let p = pos(t, b);
        min_x = min_x.min(p.x);
        max_dev = max_dev.max((p.length() - 100.0).abs());
    });
    assert!(max_dev < 2.0, "the rope keeps its length: off by {max_dev}");
    assert!(min_x < -85.0, "it swings to the other side: {min_x}");
}

#[test]
fn chains_hold_together_and_sleep_as_one() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body(
            "Hook",
            Shape2D::Rect {
                size: vec2(20.0, 20.0),
            },
        ),
    );
    // Five 30 px links hanging down, each pinned to the previous one at its top.
    let mut links = Vec::new();
    for i in 0..5 {
        let top = 10.0 + i as f32 * 30.0;
        links.push(
            tree.add_child(
                root,
                Node::rigid_body(
                    format!("L{i}"),
                    Shape2D::Rect {
                        size: vec2(8.0, 30.0),
                    },
                )
                .with_position(vec2(0.0, top + 15.0)),
            ),
        );
        let prev = if i == 0 {
            "../Hook".to_owned()
        } else {
            format!("../L{}", i - 1)
        };
        tree.add_child(
            root,
            Node::pin_joint(format!("J{i}"), &prev, &format!("../L{i}"))
                .with_position(vec2(0.0, top)),
        );
    }
    // A kick sideways makes it swing; Godot's default damping slowly calms it.
    tree.apply_central_impulse(links[4], vec2(200.0, 0.0));
    let mut max_stretch = 0.0f32;
    run(&mut tree, 1.0, |t| {
        for w in links.windows(2) {
            // Neighbouring centers stay one link apart.
            max_stretch = max_stretch.max(((pos(t, w[1]) - pos(t, w[0])).length() - 30.0).abs());
        }
    });
    assert!(max_stretch < 1.5, "links stay joined: {max_stretch}");
    let last = pos(&tree, links[4]);
    assert!(last.length() < 146.0, "never longer than the chain: {last}");

    // Without the kick it rests at once, and the whole chain sleeps together.
    let mut tree2 = SceneTree::new();
    let root = tree2.root();
    tree2.add_child(
        root,
        Node::static_body(
            "Hook",
            Shape2D::Rect {
                size: vec2(20.0, 20.0),
            },
        ),
    );
    let mut links2 = Vec::new();
    for i in 0..5 {
        let top = 10.0 + i as f32 * 30.0;
        links2.push(
            tree2.add_child(
                root,
                Node::rigid_body(
                    format!("L{i}"),
                    Shape2D::Rect {
                        size: vec2(8.0, 30.0),
                    },
                )
                .with_position(vec2(0.0, top + 15.0)),
            ),
        );
        let prev = if i == 0 {
            "../Hook".to_owned()
        } else {
            format!("../L{}", i - 1)
        };
        tree2.add_child(
            root,
            Node::pin_joint(format!("J{i}"), &prev, &format!("../L{i}"))
                .with_position(vec2(0.0, top)),
        );
    }
    let mut first_asleep = Vec::new();
    for step in 0..180 {
        tree2.physics_step(DT);
        for (k, &l) in links2.iter().enumerate() {
            if tree2.rigid_body(l).unwrap().sleeping && !first_asleep.iter().any(|(kk, _)| *kk == k)
            {
                first_asleep.push((k, step));
            }
        }
    }
    assert_eq!(first_asleep.len(), 5, "all links sleep: {first_asleep:?}");
    assert!(
        first_asleep.iter().all(|(_, s)| *s == first_asleep[0].1),
        "at the same step: {first_asleep:?}"
    );
    assert!((pos(&tree2, links2[4]).y - 145.0).abs() < 1.0);
}

#[test]
fn motors_spin_and_limits_stop_turning() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body(
            "Axle",
            Shape2D::Rect {
                size: vec2(4.0, 4.0),
            },
        ),
    );
    let wheel = tree.add_child(
        root,
        ball("Wheel", Vec2::ZERO).with_rigid(|r| r.gravity_scale = 0.0),
    );
    tree.add_child(
        root,
        Node::pin_joint("Motor", "../Axle", "../Wheel").with_joint(|j| {
            if let JointKind::Pin {
                motor_enabled,
                motor_target_velocity,
                ..
            } = &mut j.kind
            {
                *motor_enabled = true;
                *motor_target_velocity = 3.0;
            }
        }),
    );
    run(&mut tree, 1.0, |_| {});
    let w = tree.rigid_body(wheel).unwrap().angular_velocity;
    assert!((w - 3.0).abs() < 0.05, "spins at the motor's speed: {w}");
    assert!(pos(&tree, wheel).length() < 0.5, "around the axle");

    // A bar pinned at one end, starting level, may only drop 0.5 rad.
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body(
            "Wall",
            Shape2D::Rect {
                size: vec2(4.0, 4.0),
            },
        ),
    );
    let bar = tree.add_child(
        root,
        Node::rigid_body(
            "Bar",
            Shape2D::Rect {
                size: vec2(80.0, 10.0),
            },
        )
        .with_position(vec2(40.0, 0.0)),
    );
    tree.add_child(
        root,
        Node::pin_joint("Hinge", "../Wall", "../Bar").with_joint(|j| {
            if let JointKind::Pin {
                angular_limit_enabled,
                angular_limit_lower,
                angular_limit_upper,
                ..
            } = &mut j.kind
            {
                *angular_limit_enabled = true;
                *angular_limit_lower = -0.5;
                *angular_limit_upper = 0.5;
            }
        }),
    );
    run(&mut tree, 3.0, |_| {});
    let p = pos(&tree, bar);
    let angle = p.y.atan2(p.x);
    // It comes to rest on the limit instead of bouncing off it.
    assert!((angle - 0.5).abs() < 0.01, "stopped by the limit: {angle}");
    assert!(tree.rigid_body(bar).unwrap().sleeping, "and settles");
}

#[test]
fn springs_settle_at_their_rest_length_plus_the_weight() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body(
            "Ceiling",
            Shape2D::Rect {
                size: vec2(40.0, 4.0),
            },
        ),
    );
    let weight = tree.add_child(root, ball("Weight", vec2(0.0, 50.0)));
    // length 50 straight down (the joint's +Y); rest length defaults to it.
    tree.add_child(
        root,
        Node::spring_joint("Spring", "../Ceiling", "../Weight", 50.0),
    );
    run(&mut tree, 8.0, |_| {});
    // Hooke: stretch = m g / k = 1 * 980 / 20 = 49 px.
    let y = pos(&tree, weight).y;
    assert!((y - 99.0).abs() < 3.0, "{y}");
    assert!(
        tree.rigid_body(weight).unwrap().linear_velocity.length() < 5.0,
        "damped"
    );
}

#[test]
fn grooves_let_a_body_slide_between_two_ends() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body(
            "Rail",
            Shape2D::Rect {
                size: vec2(4.0, 4.0),
            },
        ),
    );
    let slider = tree.add_child(root, ball("Slider", vec2(0.0, 20.0)));
    // A 100 px groove straight down; the slider starts 20 px along it.
    tree.add_child(
        root,
        Node::groove_joint("Groove", "../Rail", "../Slider", 100.0, 20.0),
    );
    let mut max_dx = 0.0f32;
    run(&mut tree, 2.0, |t| {
        max_dx = max_dx.max(pos(t, slider).x.abs())
    });
    let p = pos(&tree, slider);
    assert!(
        (p.y - 100.0).abs() < 2.0,
        "slid to the end and stopped: {p}"
    );
    assert!(max_dx < 1.0, "never left the groove: {max_dx}");
}

#[test]
fn joined_bodies_collide_only_if_asked() {
    for disable in [true, false] {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let a = tree.add_child(
            root,
            Node::rigid_body(
                "A",
                Shape2D::Rect {
                    size: vec2(40.0, 40.0),
                },
            )
            .with_rigid(|r| r.gravity_scale = 0.0),
        );
        let b = tree.add_child(
            root,
            Node::rigid_body(
                "B",
                Shape2D::Rect {
                    size: vec2(40.0, 40.0),
                },
            )
            .with_position(vec2(20.0, 0.0))
            .with_rigid(|r| r.gravity_scale = 0.0),
        );
        tree.add_child(
            root,
            Node::spring_joint("S", "../A", "../B", 0.0).with_joint(|j| {
                j.disable_collision = disable;
                if let JointKind::DampedSpring { stiffness, .. } = &mut j.kind {
                    *stiffness = 0.0;
                }
            }),
        );
        run(&mut tree, 0.5, |_| {});
        let gap = (pos(&tree, b) - pos(&tree, a)).length();
        if disable {
            assert!((gap - 20.0).abs() < 0.5, "overlapping is allowed: {gap}");
        } else {
            assert!(gap > 38.0, "pushed apart: {gap}");
        }
    }
}

#[cfg(feature = "scene")]
#[test]
fn joints_load_and_save_in_scene_files() {
    use rge_core::PackedScene;
    let text = r#"(
        name: "Rig", type: "Node2D",
        children: [
            (name: "Anchor", type: "StaticBody2D", shape: Rect(size: (10, 10))),
            (name: "Bob", type: "RigidBody2D", position: (0, 60), shape: Circle(radius: 6)),
            (name: "Rope", type: "DampedSpringJoint2D", node_a: "../Anchor", node_b: "../Bob",
             length: 60, stiffness: 50, damping: 0.5),
            (name: "Pin", type: "PinJoint2D", node_a: "../Bob", softness: 0.1, motor_enabled: true,
             motor_target_velocity: 2, disable_collision: false),
            (name: "Track", type: "GrooveJoint2D", node_a: "../Anchor", node_b: "../Bob", length: 80, initial_offset: 60),
        ],
    )"#;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let rig = tree.add_child(root, node);
    tree.flush_ready();
    let rope = tree.get_node_from(rig, "Rope").unwrap();
    assert_eq!(
        tree.node(rope).unwrap().kind.class_name(),
        "DampedSpringJoint2D"
    );
    let saved = PackedScene::pack(&tree, rig, ".")
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "type: \"PinJoint2D\"",
        "node_b: \"../Bob\"",
        "stiffness: 50.0",
        "damping: 0.5",
        "softness: 0.1",
        "motor_target_velocity: 2.0",
        "disable_collision: false",
        "initial_offset: 60.0",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
    run(&mut tree, 0.5, |_| {});
}

#[test]
fn a_moving_body_far_away_wakes_what_is_joined_to_it() {
    for one_way in [false, true] {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let shape = Shape2D::Rect {
            size: vec2(20.0, 20.0),
        };
        let far = match one_way {
            false => Node::static_body("Far", shape),
            true => Node::one_way_platform("Far", shape),
        };
        let far = tree.add_child(root, far.with_position(vec2(5000.0, 0.0)));
        let b = tree.add_child(root, ball("Ball", Vec2::ZERO));
        tree.add_child(root, Node::pin_joint("Pin", "../Ball", "../Far"));
        run(&mut tree, 0.1, |_| ());
        tree.rigid_body_mut(b).unwrap().sleeping = true;
        run(&mut tree, 0.1, |_| ());
        assert!(tree.rigid_body(b).unwrap().sleeping);
        tree.node_mut(far).unwrap().transform.position.x += 1.0;
        tree.physics_step(DT);
        // One-way platforms do not exist for rigid bodies.
        assert_eq!(tree.rigid_body(b).unwrap().sleeping, one_way);
    }
}

/// A joint whose bodies are gone still knows them, though their slots may have
/// new nodes.
#[test]
fn old_joints_do_not_hide_new_bodies() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let mut ends = Vec::new();
    for i in 0..30 {
        let names = ["A", "B"].map(|end| format!("{end}{i}"));
        ends.extend(
            names
                .each_ref()
                .map(|n| tree.add_child(root, ball(n, Vec2::ZERO))),
        );
        let [a, b] = names.map(|n| format!("../{n}"));
        tree.add_child(root, Node::pin_joint("Pin", &a, &b));
    }
    tree.physics_step(DT);
    for &id in &ends {
        tree.queue_free(id);
    }
    tree.process_step(DT);
    // The joints still know the slots that the floors get now.
    let size = vec2(40.0, 20.0);
    let place = |i: usize| vec2((i % 10) as f32 * 100.0, (i / 10) as f32 * 100.0);
    let floors: Vec<NodeId> = (0..60)
        .map(|i| Node::static_body("Floor", Shape2D::Rect { size }).with_position(place(i)))
        .map(|floor| tree.add_child(root, floor))
        .collect();
    let slots = |ids: &[NodeId]| {
        let slot = |id: &NodeId| format!("{id:?}").split(',').next().map(String::from);
        let mut slots: Vec<_> = ids.iter().map(slot).collect();
        slots.sort();
        slots
    };
    assert_eq!(slots(&floors), slots(&ends));
    let balls: Vec<NodeId> = (0..60)
        .map(|i| ball("Ball", place(i) - vec2(0.0, 30.0)))
        .map(|ball| tree.add_child(root, ball))
        .collect();
    run(&mut tree, 1.0, |_| ());
    for (i, (&ball, &floor)) in balls.iter().zip(&floors).enumerate() {
        let above = place(i).y - pos(&tree, ball).y;
        assert!((above - 18.0).abs() < 1.0, "ball {i} is {above} above");
        let touching = tree.rigid_body(ball).unwrap().colliding_bodies();
        assert_eq!(touching, [floor], "ball {i}");
    }
}

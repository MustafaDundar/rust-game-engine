//! Characters on turned static bodies: slopes, steep walls, turned areas.

use rge_core::Shape2D;
use rge_core::prelude::*;

const DT: f32 = 1.0 / 60.0;

fn world(angle_deg: f32) -> (SceneTree, NodeId) {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body(
            "Ramp",
            Shape2D::Rect {
                size: vec2(1000.0, 40.0),
            },
        )
        .with_position(vec2(0.0, 300.0))
        .with_rotation(angle_deg.to_radians()),
    );
    let player = tree.add_child(
        root,
        Node::character_body(
            "Player",
            Shape2D::Rect {
                size: vec2(20.0, 40.0),
            },
        )
        .with_position(vec2(0.0, 150.0)),
    );
    (tree, player)
}

/// One physics tick with gravity and a horizontal speed, like a platformer script.
fn step(tree: &mut SceneTree, player: NodeId, vx: f32) {
    let b = tree.body_mut(player).unwrap();
    b.velocity.x = vx;
    b.velocity.y += 980.0 * DT;
    tree.move_and_slide(player, DT);
    tree.physics_step(DT);
}

fn body(tree: &SceneTree, id: NodeId) -> &rge_core::CharacterBody {
    match &tree.node(id).unwrap().kind {
        NodeKind::CharacterBody2D(b) => b,
        _ => unreachable!(),
    }
}

fn pos(tree: &SceneTree, id: NodeId) -> Vec2 {
    tree.node(id).unwrap().transform.position
}

#[test]
fn characters_land_and_stand_on_slopes() {
    let (mut tree, player) = world(25.0);
    for _ in 0..90 {
        step(&mut tree, player, 0.0);
    }
    let b = body(&tree, player);
    assert!(b.is_on_floor());
    let a = 25f32.to_radians();
    let expected = Vec2::new(a.sin(), -a.cos());
    assert!(
        (b.floor_normal() - expected).length() < 1e-3,
        "{}",
        b.floor_normal()
    );
    // Standing still does not slide down the slope (Godot's floor_stop_on_slope).
    let x = pos(&tree, player).x;
    for _ in 0..120 {
        step(&mut tree, player, 0.0);
    }
    assert!(
        (pos(&tree, player).x - x).abs() < 1.0,
        "slid from {x} to {}",
        pos(&tree, player).x
    );
}

#[test]
fn characters_walk_up_and_down_slopes() {
    let (mut tree, player) = world(-25.0); // rises to the right
    for _ in 0..90 {
        step(&mut tree, player, 0.0);
    }
    let start = pos(&tree, player);
    for _ in 0..60 {
        step(&mut tree, player, 200.0);
    }
    let up = pos(&tree, player);
    assert!(up.x > start.x + 120.0, "walked right: {start} -> {up}");
    assert!(up.y < start.y - 50.0, "and up the slope: {start} -> {up}");
    assert!(body(&tree, player).is_on_floor());
    for _ in 0..60 {
        step(&mut tree, player, -200.0);
    }
    let down = pos(&tree, player);
    assert!(
        down.y > up.y + 50.0 && body(&tree, player).is_on_floor(),
        "{down}"
    );
}

#[test]
fn steep_turned_boxes_are_walls() {
    let (mut tree, player) = world(0.0);
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body(
            "Steep",
            Shape2D::Rect {
                size: vec2(300.0, 40.0),
            },
        )
        .with_position(vec2(120.0, 200.0))
        .with_rotation(-75f32.to_radians()),
    );
    for _ in 0..120 {
        step(&mut tree, player, 150.0);
    }
    assert!(body(&tree, player).is_on_wall(), "blocked by the steep box");
    assert!(pos(&tree, player).x < 110.0, "{}", pos(&tree, player));
}

#[test]
fn turned_areas_detect_bodies_exactly() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    // A thin diagonal sensor: its bounding box would cover (40, -40), the shape does not.
    let area = tree.add_child(
        root,
        Node::area(
            "Laser",
            Shape2D::Rect {
                size: vec2(200.0, 4.0),
            },
        )
        .with_rotation(std::f32::consts::FRAC_PI_4),
    );
    let on = tree.add_child(
        root,
        Node::static_body(
            "On",
            Shape2D::Rect {
                size: vec2(6.0, 6.0),
            },
        )
        .with_position(vec2(30.0, 30.0)),
    );
    let off = tree.add_child(
        root,
        Node::static_body(
            "Off",
            Shape2D::Rect {
                size: vec2(6.0, 6.0),
            },
        )
        .with_position(vec2(40.0, -40.0)),
    );
    tree.physics_step(DT);
    let hits = tree.get_overlapping_bodies(area);
    assert!(hits.contains(&on));
    assert!(!hits.contains(&off));
}

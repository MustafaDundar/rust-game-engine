//! Convex polygon shapes, CollisionPolygon2D terrain and areas, and the
//! Polygon2D / Line2D drawing nodes.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{DrawShape, LineCap, LineJoint, RayQuery as Ray};

const DT: f32 = 1.0 / 60.0;

fn run(tree: &mut SceneTree, seconds: f32) {
    for _ in 0..(seconds / DT).round() as usize {
        tree.physics_step(DT);
        tree.process_step(DT);
        tree.input.end_frame();
    }
}

fn pos(tree: &SceneTree, id: NodeId) -> Vec2 {
    tree.node(id).unwrap().transform.position
}

fn regular(n: usize, r: f32) -> Vec<Vec2> {
    (0..n)
        .map(|i| Vec2::from_angle(i as f32 / n as f32 * std::f32::consts::TAU) * r)
        .collect()
}

/// A floor whose top is at y = 500.
fn floor(tree: &mut SceneTree) -> NodeId {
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
    )
}

#[test]
fn convex_shapes_are_validated() {
    assert!(Shape2D::convex(&regular(6, 10.0)).is_some());
    assert!(
        Shape2D::convex(&regular(9, 10.0)).is_none(),
        "more than 8 points"
    );
    let dart = [
        vec2(0.0, 0.0),
        vec2(10.0, 5.0),
        vec2(0.0, 10.0),
        vec2(3.0, 5.0),
    ];
    assert!(Shape2D::convex(&dart).is_none(), "concave");
    let (size, center) = Shape2D::convex(&[vec2(0.0, 0.0), vec2(10.0, 0.0), vec2(0.0, 20.0)])
        .unwrap()
        .bounds();
    assert_eq!((size, center), (vec2(10.0, 20.0), vec2(5.0, 10.0)));
}

#[test]
fn rigid_polygons_fall_rest_and_sleep() {
    let mut tree = SceneTree::new();
    floor(&mut tree);
    let root = tree.root();
    // A hexagon with a flat bottom: apothem = r * cos(30°).
    // Corners at 0°, 60°…: flat top and bottom.
    let hex = regular(6, 20.0);
    let apothem = 20.0 * (std::f32::consts::PI / 6.0).cos();
    let h = tree.add_child(
        root,
        Node::rigid_body("Hex", Shape2D::convex(&hex).unwrap()).with_position(vec2(0.0, 300.0)),
    );
    // A triangle dropped point-down tips over onto a side.
    let tri = tree.add_child(
        root,
        Node::rigid_body(
            "Tri",
            Shape2D::convex(&[vec2(-20.0, -12.0), vec2(20.0, -12.0), vec2(0.0, 23.0)]).unwrap(),
        )
        .with_position(vec2(200.0, 300.0))
        // Perfectly upright it would balance on its point forever.
        .with_rotation(0.1),
    );
    // A ball and a box stacked on the hexagon.
    let ball = tree.add_child(
        root,
        Node::rigid_body("Ball", Shape2D::Circle { radius: 8.0 }).with_position(vec2(0.0, 200.0)),
    );
    run(&mut tree, 6.0);
    let p = pos(&tree, h);
    assert!(
        (p.y - (500.0 - apothem)).abs() < 1.0,
        "hexagon rests on its flat side: {p}"
    );
    assert!(p.x.abs() < 2.0, "{p}");
    let r = tree.rigid_body(h).unwrap();
    assert!(r.sleeping, "settles and sleeps");
    let t = pos(&tree, tri);
    assert!(
        t.y < 500.0 && t.y > 470.0,
        "the triangle lies on the floor: {t}"
    );
    let rot = tree.node(tri).unwrap().transform.rotation;
    assert!(rot.abs() > 0.3, "it tipped over: {rot}");
    let b = pos(&tree, ball);
    assert!(
        b.y < 500.0 - 2.0 * apothem + 1.0,
        "the ball is on top of the hexagon or off it: {b}"
    );
}

/// A U-shaped valley: a concave outline, 400 wide, bottom at y = 500.
fn valley(tree: &mut SceneTree) -> NodeId {
    let root = tree.root();
    let outline = vec![
        vec2(-200.0, 300.0),
        vec2(-150.0, 300.0),
        vec2(-100.0, 450.0),
        vec2(100.0, 450.0),
        vec2(150.0, 300.0),
        vec2(200.0, 300.0),
        vec2(200.0, 550.0),
        vec2(-200.0, 550.0),
    ];
    tree.add_child(
        root,
        Node::static_body("Valley", Shape2D::EMPTY)
            .with_child(Node::collision_polygon("Shape", outline.clone()))
            .with_child(Node::polygon("Look", outline, Color::hex(0x6a994e))),
    )
}

#[test]
fn concave_collision_polygons_hold_characters_balls_and_rays() {
    let mut tree = SceneTree::new();
    let v = valley(&mut tree);
    let root = tree.root();
    let player = tree.add_child(
        root,
        Node::character_body(
            "Player",
            Shape2D::Rect {
                size: vec2(20.0, 40.0),
            },
        )
        .with_position(vec2(0.0, 200.0)),
    );
    for _ in 0..120 {
        let body = tree.body_mut(player).unwrap();
        body.velocity.y += 980.0 * DT;
        tree.move_and_slide(player, DT);
        tree.physics_step(DT);
        tree.process_step(DT);
    }
    let p = pos(&tree, player);
    assert!((p.y - 430.0).abs() < 1.0, "stands on the valley floor: {p}");
    assert!(tree.body_mut(player).unwrap().is_on_floor());
    // A ball dropped on the left slope rolls down to the flat bottom (with
    // the character gone, or the ball would push it up the other side).
    tree.queue_free(player);
    let ball = tree.add_child(
        root,
        Node::rigid_body("Ball", Shape2D::Circle { radius: 10.0 })
            .with_position(vec2(-130.0, 250.0)),
    );
    run(&mut tree, 4.0);
    let b = pos(&tree, ball);
    assert!(
        b.x > -100.0 && (b.y - 440.0).abs() < 1.5,
        "rolled to the bottom: {b}"
    );

    // Rays hit the polygon's surfaces, slopes included.
    let hit = tree.intersect_ray(&Ray::new(vec2(0.0, 0.0), vec2(0.0, 1000.0)).with_exclude([ball]));
    assert_eq!(
        hit.map(|h| (h.collider, h.position)),
        Some((v, vec2(0.0, 450.0)))
    );
    let slope = tree
        .intersect_ray(&Ray::new(vec2(-125.0, 0.0), vec2(-125.0, 1000.0)))
        .unwrap();
    assert_eq!(slope.collider, v);
    assert!(
        (slope.position.y - 375.0).abs() < 1e-3,
        "{:?}",
        slope.position
    );
    assert!(
        slope.normal.x > 0.5 && slope.normal.y < 0.0,
        "faces up and right: {}",
        slope.normal
    );
    assert_eq!(tree.intersect_point(vec2(0.0, 500.0), u32::MAX), vec![v]);
    assert!(
        tree.intersect_point(vec2(0.0, 400.0), u32::MAX).is_empty(),
        "inside the U is air"
    );

    // Disabling the polygon lets things fall through.
    let shape = tree.get_node_from(v, "Shape").unwrap();
    if let NodeKind::CollisionPolygon2D(c) = &mut tree.node_mut(shape).unwrap().kind {
        c.disabled = true;
    }
    assert!(
        tree.intersect_ray(&Ray::new(vec2(0.0, 0.0), vec2(0.0, 1000.0)).with_exclude([ball]))
            .is_none()
    );
}

#[test]
fn areas_use_collision_polygons() {
    type Log = Rc<RefCell<Vec<String>>>;
    struct Rec(Log);
    impl Script for Rec {
        fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, _args: &[Variant]) {
            self.0.borrow_mut().push(method.to_owned());
        }
    }
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    // An L: the top-right 100 x 100 square of a 200 x 200 box is cut away.
    let l = tree.add_child(
        root,
        Node::area("L", Shape2D::EMPTY).with_child(Node::collision_polygon(
            "Shape",
            vec![
                vec2(0.0, 0.0),
                vec2(100.0, 0.0),
                vec2(100.0, 100.0),
                vec2(200.0, 100.0),
                vec2(200.0, 200.0),
                vec2(0.0, 200.0),
            ],
        )),
    );
    let watcher = tree.add_child(root, Node::node2d("W").with_script(Rec(log.clone())));
    tree.connect(l, "body_entered", watcher, "entered");
    tree.connect(l, "body_exited", watcher, "exited");
    let probe = tree.add_child(
        root,
        Node::character_body(
            "Probe",
            Shape2D::Rect {
                size: vec2(10.0, 10.0),
            },
        )
        .with_position(vec2(150.0, 50.0)),
    );
    run(&mut tree, 0.1);
    assert!(log.borrow().is_empty(), "the cut-out corner is outside");
    tree.node_mut(probe).unwrap().transform.position = vec2(150.0, 150.0);
    run(&mut tree, 0.1);
    tree.node_mut(probe).unwrap().transform.position = vec2(50.0, 50.0);
    run(&mut tree, 0.1);
    assert_eq!(
        *log.borrow(),
        ["entered"],
        "moving between pieces stays inside"
    );
    tree.node_mut(probe).unwrap().transform.position = vec2(150.0, 50.0);
    run(&mut tree, 0.1);
    assert_eq!(*log.borrow(), ["entered", "exited"]);
}

#[test]
fn polygons_and_lines_draw_as_triangles() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let star: Vec<Vec2> = (0..10)
        .map(|i| {
            let r = if i % 2 == 0 { 50.0 } else { 20.0 };
            Vec2::from_angle(i as f32 / 10.0 * std::f32::consts::TAU) * r
        })
        .collect();
    tree.add_child(root, Node::polygon("Star", star, Color::hex(0xffd166)));
    tree.process_step(DT);
    let list = tree.draw_list();
    let tris = list
        .items
        .iter()
        .filter(|i| i.shape == DrawShape::Triangle)
        .count();
    assert_eq!(tris, 8, "a 10-point star is 8 triangles");

    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::line(
            "Path",
            vec![
                vec2(0.0, 0.0),
                vec2(100.0, 0.0),
                vec2(100.0, 100.0),
                vec2(0.0, 100.0),
            ],
            8.0,
            Color::WHITE,
        )
        .with_line(|l| {
            l.joint_mode = LineJoint::Round;
            l.begin_cap_mode = LineCap::Round;
        }),
    );
    tree.process_step(DT);
    let list = tree.draw_list();
    let count = |s| list.items.iter().filter(|i| i.shape == s).count();
    assert_eq!((count(DrawShape::Rect), count(DrawShape::Circle)), (3, 3));
}

#[cfg(feature = "scene")]
#[test]
fn polygon_nodes_load_and_save_in_scene_files() {
    use rge_core::PackedScene;
    let text = r##"(
        name: "Level", type: "Node2D",
        children: [
            (name: "Hill", type: "StaticBody2D", children: [
                (name: "Shape", type: "CollisionPolygon2D", points: [(0, 0), (100, -50), (200, 0)]),
                (name: "Look", type: "Polygon2D", points: [(0, 0), (100, -50), (200, 0)], color: "#6a994e"),
                (name: "Edge", type: "Line2D", points: [(0, 0), (100, -50), (200, 0)], width: 4,
                 joint_mode: Round, end_cap_mode: Box),
            ]),
            (name: "Rock", type: "RigidBody2D", shape: Convex(points: [(-10, -10), (10, -10), (0, 12)])),
        ],
    )"##;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let level = tree.add_child(root, node);
    tree.flush_ready();
    let hill = tree.get_node_from(level, "Hill").unwrap();
    let hit = tree
        .intersect_ray(&Ray::new(vec2(100.0, -200.0), vec2(100.0, 200.0)))
        .unwrap();
    assert_eq!((hit.collider, hit.position), (hill, vec2(100.0, -50.0)));

    let saved = PackedScene::pack(&tree, level, ".")
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "type: \"CollisionPolygon2D\"",
        "type: \"Polygon2D\"",
        "joint_mode: Round",
        "end_cap_mode: Box",
        "Convex(",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
    assert!(
        !saved.contains("Rect(size: (0.0, 0.0))"),
        "empty shapes are not written: {saved}"
    );

    let bad = PackedScene::parse(
        r#"(name: "R", type: "RigidBody2D", shape: Convex(points: [(0, 0), (10, 5), (0, 10), (3, 5)]))"#,
        ".",
    )
    .unwrap();
    assert!(
        bad.instantiate(&mut tree).is_err(),
        "concave convex shapes are rejected"
    );
}

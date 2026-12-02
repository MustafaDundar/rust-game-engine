//! Navigation: regions, path queries, baking from the scene, agents, avoidance.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{NavigationAgent, NavigationObstacle, NavigationPolygon};

fn square(at: Vec2, size: f32) -> Vec<Vec2> {
    vec![
        at,
        at + vec2(size, 0.0),
        at + vec2(size, size),
        at + vec2(0.0, size),
    ]
}

fn region(name: &str, at: Vec2, size: f32) -> Node {
    let nav = NavigationPolygon::new()
        .with_agent_radius(0.0)
        .with_outline(square(Vec2::ZERO, size));
    let mut nav = nav;
    nav.bake();
    Node::navigation_region(name, nav).with_position(at)
}

#[test]
fn regions_join_and_paths_stay_on_them() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    // Two 100x100 squares side by side, a third far away.
    tree.add_child(root, region("A", Vec2::ZERO, 100.0));
    tree.add_child(root, region("B", vec2(100.0, 0.0), 100.0));
    let far = tree.add_child(root, region("C", vec2(500.0, 0.0), 100.0));
    let path = tree.navigation_get_path(vec2(10.0, 50.0), vec2(190.0, 50.0), true, 1);
    assert_eq!(path, vec![vec2(10.0, 50.0), vec2(190.0, 50.0)]);
    // Unreachable: the path ends at the closest reachable point.
    let path = tree.navigation_get_path(vec2(10.0, 50.0), vec2(550.0, 50.0), true, 1);
    assert_eq!(path.last(), Some(&vec2(200.0, 50.0)));
    // Off the map: snapped to it.
    assert_eq!(
        tree.navigation_closest_point(vec2(50.0, -30.0), 1),
        Some(vec2(50.0, 0.0))
    );
    // Moving a region updates the map.
    let v = tree.navigation_map().map_version();
    tree.node_mut(far).unwrap().transform.position = vec2(200.0, 0.0);
    tree.update_transforms();
    let path = tree.navigation_get_path(vec2(10.0, 50.0), vec2(290.0, 50.0), true, 1);
    assert_eq!(path.last(), Some(&vec2(290.0, 50.0)));
    assert!(tree.navigation_map().map_version() > v);
}

#[test]
fn layers_and_costs() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(root, region("A", Vec2::ZERO, 100.0));
    let b = tree.add_child(root, region("B", vec2(100.0, 0.0), 100.0));
    tree.navigation_region_mut(b).unwrap().navigation_layers = 2;
    let path = tree.navigation_get_path(vec2(10.0, 50.0), vec2(190.0, 50.0), true, 1);
    assert_eq!(path.last(), Some(&vec2(100.0, 50.0)));
    let path = tree.navigation_get_path(vec2(10.0, 50.0), vec2(190.0, 50.0), true, 3);
    assert_eq!(path.last(), Some(&vec2(190.0, 50.0)));
}

#[test]
fn bakes_around_static_bodies_and_obstacles() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    // A 300x100 corridor with a wall in the middle that leaves a gap at the bottom.
    let outline = vec![
        Vec2::ZERO,
        vec2(300.0, 0.0),
        vec2(300.0, 100.0),
        vec2(0.0, 100.0),
    ];
    let region = tree.add_child(
        root,
        Node::navigation_region_baked("Nav", outline, 5.0).with_children([
            Node::static_body(
                "Wall",
                Shape2D::Rect {
                    size: vec2(20.0, 140.0),
                },
            )
            .with_position(vec2(150.0, 30.0)),
            Node::navigation_obstacle(
                "Rock",
                NavigationObstacle::outline(square(vec2(-10.0, -10.0), 20.0)),
            )
            .with_position(vec2(60.0, 50.0)),
        ]),
    );
    tree.flush_ready();
    let path = tree.navigation_get_path(vec2(20.0, 50.0), vec2(280.0, 50.0), true, 1);
    assert!(!tree.navigation_region(region).unwrap().bake_on_ready);
    // The wall runs from y -40 to 100: no way past it.
    assert!(path.last().unwrap().x < 150.0, "{path:?}");

    // Shorten the wall to leave a gap.
    let wall = tree.get_node_from(region, "Wall").unwrap();
    tree.node_mut(wall).unwrap().transform.position = vec2(150.0, -10.0);
    tree.update_transforms();
    tree.bake_navigation_polygon(region);
    let path = tree.navigation_get_path(vec2(20.0, 50.0), vec2(280.0, 50.0), true, 1);
    assert_eq!(path.last(), Some(&vec2(280.0, 50.0)), "{path:?}");
    // It passes under the wall (bottom at y = 60), 5 px away.
    assert!(path.iter().any(|p| (p.y - 65.0).abs() < 1.0), "{path:?}");
    // And never through the rock (50..70 grown by 5).
    for w in path.windows(2) {
        let mid = (w[0] + w[1]) * 0.5;
        assert!(
            !(mid.x > 45.0 && mid.x < 75.0 && mid.y > 35.0 && mid.y < 65.0),
            "{path:?}"
        );
    }
}

type Log = Rc<RefCell<Vec<String>>>;

/// Moves toward the agent's next path position at `speed`; with avoidance,
/// moves by `velocity_computed` instead.
struct Walker {
    speed: f32,
    log: Log,
    safe: Option<Vec2>,
}

impl Script for Walker {
    fn ready(&mut self, ctx: &mut Ctx) {
        let agent = ctx.get_node("Agent").unwrap();
        for s in [
            "path_changed",
            "waypoint_reached",
            "target_reached",
            "navigation_finished",
            "velocity_computed",
        ] {
            ctx.connect(agent, s, s);
        }
    }

    fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, args: &[Variant]) {
        if method == "velocity_computed" {
            if let Some(Variant::Vec2(v)) = args.first() {
                self.safe = Some(*v);
            }
        } else {
            self.log.borrow_mut().push(method.to_owned());
        }
    }

    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let agent = ctx.get_node("Agent").unwrap();
        if let Some(v) = self.safe.take() {
            ctx.node().transform.position += v * delta;
        }
        if ctx.tree.is_navigation_finished(agent) {
            return;
        }
        let next = ctx.tree.navigation_agent_next_path_position(agent);
        let pos = ctx.tree.global_transform(ctx.id).translation;
        let v = (next - pos).normalize_or_zero() * self.speed;
        let a = ctx.tree.navigation_agent_mut(agent).unwrap();
        if a.avoidance_enabled {
            a.set_velocity(v);
        } else {
            ctx.node().transform.position += v * delta;
        }
    }
}

fn walker(name: &str, at: Vec2, agent: NavigationAgent, log: &Log) -> Node {
    Node::node2d(name)
        .with_position(at)
        .with_script(Walker {
            speed: 120.0,
            log: log.clone(),
            safe: None,
        })
        .with_child(Node::navigation_agent("Agent", agent))
}

#[test]
fn agents_follow_paths_and_finish() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let mut nav = NavigationPolygon::new().with_agent_radius(0.0);
    nav.add_outline(square(Vec2::ZERO, 300.0));
    nav.add_outline(square(vec2(100.0, 100.0), 100.0));
    nav.bake();
    tree.add_child(root, Node::navigation_region("Nav", nav));
    let log: Log = Rc::default();
    let w = tree.add_child(
        root,
        walker("W", vec2(50.0, 150.0), NavigationAgent::new(), &log),
    );
    tree.flush_ready();
    let agent = tree.get_node_from(w, "Agent").unwrap();
    tree.navigation_agent_mut(agent)
        .unwrap()
        .set_target_position(vec2(250.0, 150.0));
    for _ in 0..240 {
        tree.physics_step(1.0 / 60.0);
    }
    let pos = tree.global_transform(w).translation;
    assert!(pos.distance(vec2(250.0, 150.0)) < 10.0, "{pos}");
    let a = tree.navigation_agent(agent).unwrap();
    assert!(a.is_target_reached());
    assert_eq!(a.current_navigation_path().len(), 4);
    let l = log.borrow();
    assert_eq!(l.first().map(String::as_str), Some("path_changed"));
    assert_eq!(
        l.iter().filter(|s| *s == "waypoint_reached").count(),
        4,
        "{l:?}"
    );
    assert!(
        l.ends_with(&[
            "target_reached".to_owned(),
            "navigation_finished".to_owned()
        ]),
        "{l:?}"
    );
    assert!(tree.is_navigation_finished(agent));
}

#[test]
fn avoidance_keeps_agents_apart() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::navigation_region(
            "Nav",
            NavigationPolygon::from_rect(vec2(-300.0, -200.0), vec2(600.0, 400.0), 0.0),
        ),
    );
    let log: Log = Rc::default();
    let agent = || NavigationAgent::new().with_avoidance(15.0, 120.0);
    let a = tree.add_child(root, walker("A", vec2(-150.0, 0.0), agent(), &log));
    let b = tree.add_child(root, walker("B", vec2(150.0, 0.0), agent(), &log));
    // A post beside their way, avoided too.
    tree.add_child(
        root,
        Node::navigation_obstacle("Post", NavigationObstacle::circle(10.0))
            .with_position(vec2(0.0, 80.0)),
    );
    tree.flush_ready();
    let (aa, ba) = (
        tree.get_node_from(a, "Agent").unwrap(),
        tree.get_node_from(b, "Agent").unwrap(),
    );
    tree.navigation_agent_mut(aa)
        .unwrap()
        .set_target_position(vec2(150.0, 0.0));
    tree.navigation_agent_mut(ba)
        .unwrap()
        .set_target_position(vec2(-150.0, 0.0));
    let mut closest = f32::MAX;
    for _ in 0..360 {
        tree.physics_step(1.0 / 60.0);
        let d = tree
            .global_transform(a)
            .translation
            .distance(tree.global_transform(b).translation);
        closest = closest.min(d);
    }
    // They swapped sides without overlapping (2 × 15 apart, small slack).
    assert!(closest > 28.0, "{closest}");
    assert!(
        tree.global_transform(a)
            .translation
            .distance(vec2(150.0, 0.0))
            < 12.0
    );
    assert!(
        tree.global_transform(b)
            .translation
            .distance(vec2(-150.0, 0.0))
            < 12.0
    );
}

#[cfg(feature = "scene")]
#[test]
fn scene_files_round_trip() {
    use rge_core::PackedScene;
    let scene = PackedScene::parse(
        r#"(
    name: "Level",
    type: "Node2D",
    children: [
        (name: "Nav", type: "NavigationRegion2D", agent_radius: 0, outlines: [[(0, 0), (200, 0), (200, 100), (0, 100)]], navigation_layers: 3),
        (name: "Rock", type: "NavigationObstacle2D", radius: 12),
        (name: "Bot", type: "Node2D", children: [
            (name: "Agent", type: "NavigationAgent2D", avoidance_enabled: true, agent_radius: 14, max_speed: 90),
        ]),
    ],
)"#,
        ".",
    )
    .unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let level = tree.instantiate_scene(root, &scene).unwrap();
    let nav = tree.get_node_from(level, "Nav").unwrap();
    assert_eq!(
        tree.navigation_region(nav)
            .unwrap()
            .navigation_polygon
            .polygons()
            .len(),
        1
    );
    let agent = tree.get_node_from(level, "Bot/Agent").unwrap();
    let a = tree.navigation_agent(agent).unwrap();
    assert!(a.avoidance_enabled);
    assert_eq!((a.radius, a.max_speed), (14.0, 90.0));
    let path = tree.navigation_get_path(vec2(10.0, 10.0), vec2(190.0, 90.0), true, 2);
    assert_eq!(path.len(), 2);
    let saved = PackedScene::pack(&tree, level, ".").unwrap();
    let again = PackedScene::parse(&saved.to_ron().unwrap(), ".").unwrap();
    assert_eq!(saved.root, again.root);
    assert_eq!(again.root.children[0].navigation_layers, Some(3));
    assert_eq!(again.root.children[1].radius, Some(12.0));
}

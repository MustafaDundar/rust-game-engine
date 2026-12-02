//! Navigation — a crowd of bots finds its way around walls with Godot-style
//! navigation: a NavigationRegion2D baked from the scene (the walls, an
//! L-shaped CollisionPolygon2D and a carved obstacle are cut out, then the
//! area shrinks by the bots' radius), NavigationAgent2D path following, and
//! RVO avoidance between the bots and two moving NavigationObstacle2D posts.
//!
//! Run with: `cargo run --example navigation`
//! Controls: click: send the crowd · right click / S: scatter · A: avoidance
//! on/off · N: navigation mesh · P: paths · Esc: quit

use rge::prelude::*;
use rge::rge_core::{MotionMode, NavigationAgent, NavigationObstacle};

const W: f32 = 1280.0;
const H: f32 = 720.0;
const BOTS: usize = 14;
const BOT_RADIUS: f32 = 12.0;
const SPEED: f32 = 140.0;
const WALL: u32 = 1;

/// A tiny random generator (xorshift).
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 % 10_000) as f32 / 10_000.0
    }
}

/// A bot: moves along its agent's path, by the avoidance's safe velocity.
struct Bot {
    safe: Option<Vec2>,
}

impl Script for Bot {
    fn ready(&mut self, ctx: &mut Ctx) {
        ctx.body().motion_mode = MotionMode::Floating;
        if let Some(agent) = ctx.get_node("Agent") {
            ctx.connect(agent, "velocity_computed", "velocity_computed");
        }
    }

    fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, args: &[Variant]) {
        if let ("velocity_computed", Some(Variant::Vec2(v))) = (method, args.first()) {
            self.safe = Some(*v);
        }
    }

    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let Some(agent) = ctx.get_node("Agent") else {
            return;
        };
        // The wanted velocity: toward the next point of the path.
        let pos = ctx.tree.global_transform(ctx.id).translation;
        let desired = if ctx.tree.is_navigation_finished(agent) {
            Vec2::ZERO
        } else {
            let next = ctx.tree.navigation_agent_next_path_position(agent);
            (next - pos).normalize_or_zero() * SPEED
        };
        let avoid = ctx
            .tree
            .navigation_agent(agent)
            .is_some_and(|a| a.avoidance_enabled);
        // With avoidance the velocity comes back through `velocity_computed`
        // (one physics step later); idle bots still step aside for others.
        let velocity = if avoid {
            ctx.tree
                .navigation_agent_mut(agent)
                .unwrap()
                .set_velocity(desired);
            self.safe.take().unwrap_or(Vec2::ZERO)
        } else {
            desired
        };
        ctx.body().velocity = velocity;
        ctx.move_and_slide(delta);
        // Face where it goes.
        if velocity.length_squared() > 25.0
            && let Some(eye) = ctx.get_node("Eye")
        {
            let n = ctx.tree.node_mut(eye).unwrap();
            let target = velocity.normalize() * 6.0;
            n.transform.position = n.transform.position.lerp(target, (12.0 * delta).min(1.0));
        }
    }
}

struct Level {
    rng: Rng,
    show_paths: bool,
    avoidance: bool,
    mesh_built: bool,
    time: f32,
}

impl Level {
    fn bots(&self, ctx: &mut Ctx) -> Vec<(NodeId, NodeId)> {
        (0..BOTS)
            .filter_map(|i| {
                let bot = ctx.get_node(&format!("Bots/Bot{i}"))?;
                let agent = ctx.tree.get_node_from(bot, "Agent")?;
                Some((bot, agent))
            })
            .collect()
    }

    /// Polygons of the baked map, drawn once.
    fn build_mesh(&mut self, ctx: &mut Ctx) {
        let polys: Vec<Vec<Vec2>> = ctx
            .tree
            .navigation_map()
            .map_polygons()
            .map(|p| p.to_vec())
            .collect();
        if polys.is_empty() {
            return;
        }
        let Some(mesh) = ctx.get_node("NavMesh") else {
            return;
        };
        for (i, p) in polys.into_iter().enumerate() {
            let shade = [0x2a9d8f, 0x3aa99c, 0x248c80][i % 3];
            let fill = Node::polygon(
                format!("P{i}"),
                p.clone(),
                Color::hex(shade).with_alpha(0.22),
            );
            let mut edge = p.clone();
            edge.push(p[0]);
            let line = Node::line(
                format!("E{i}"),
                edge,
                1.0,
                Color::hex(0x8ecae6).with_alpha(0.35),
            );
            ctx.tree.add_child(mesh, fill);
            ctx.tree.add_child(mesh, line);
        }
        self.mesh_built = true;
    }

    fn send_all(&mut self, ctx: &mut Ctx, target: Vec2) {
        for (_, agent) in self.bots(ctx) {
            if let Some(a) = ctx.tree.navigation_agent_mut(agent) {
                a.set_target_position(target);
            }
        }
        if let Some(m) = ctx.get_node("Target") {
            let n = ctx.tree.node_mut(m).unwrap();
            n.transform.position = target;
            n.visible = true;
        }
    }

    fn scatter(&mut self, ctx: &mut Ctx) {
        for (_, agent) in self.bots(ctx) {
            let p = vec2(
                60.0 + self.rng.next() * (W - 120.0),
                60.0 + self.rng.next() * (H - 120.0),
            );
            let p = ctx.tree.navigation_closest_point(p, 1).unwrap_or(p);
            if let Some(a) = ctx.tree.navigation_agent_mut(agent) {
                a.set_target_position(p);
            }
        }
        if let Some(m) = ctx.get_node("Target") {
            ctx.tree.node_mut(m).unwrap().visible = false;
        }
    }
}

impl Script for Level {
    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        self.time += delta;
        if !self.mesh_built {
            self.build_mesh(ctx);
            self.scatter(ctx);
        }
        let input = ctx.input();
        let click = input.is_mouse_button_just_pressed(MouseButton::Left);
        let right = input.is_mouse_button_just_pressed(MouseButton::Right)
            || input.is_key_just_pressed(Key::S);
        let toggle_mesh = input.is_key_just_pressed(Key::N);
        let toggle_paths = input.is_key_just_pressed(Key::P);
        let toggle_avoid = input.is_key_just_pressed(Key::A);
        if input.is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
        let mouse = ctx.tree.global_mouse_position();
        if click {
            let target = ctx.tree.navigation_closest_point(mouse, 1).unwrap_or(mouse);
            self.send_all(ctx, target);
        }
        if right {
            self.scatter(ctx);
        }
        if toggle_mesh && let Some(m) = ctx.get_node("NavMesh") {
            let n = ctx.tree.node_mut(m).unwrap();
            n.visible = !n.visible;
        }
        if toggle_paths {
            self.show_paths = !self.show_paths;
        }
        if toggle_avoid {
            self.avoidance = !self.avoidance;
            for (_, agent) in self.bots(ctx) {
                if let Some(a) = ctx.tree.navigation_agent_mut(agent) {
                    a.avoidance_enabled = self.avoidance;
                }
            }
        }
        // The two posts drift back and forth; agents avoid them.
        for (i, (name, x0, y0)) in [("Post1", 640.0, 200.0), ("Post2", 900.0, 520.0)]
            .into_iter()
            .enumerate()
        {
            if let Some(post) = ctx.get_node(name) {
                let phase = self.time * (0.6 + 0.25 * i as f32);
                let pos = vec2(x0 + phase.sin() * 160.0, y0);
                let vel = vec2(phase.cos() * 160.0 * (0.6 + 0.25 * i as f32), 0.0);
                ctx.tree.node_mut(post).unwrap().transform.position = pos;
                if let Some(o) = ctx.tree.navigation_obstacle_mut(post) {
                    o.velocity = vel;
                }
            }
        }
        // Paths.
        let bots = self.bots(ctx);
        for (i, (bot, agent)) in bots.into_iter().enumerate() {
            let pos = ctx.tree.global_transform(bot).translation;
            let pts: Vec<Vec2> = match ctx.tree.navigation_agent(agent) {
                Some(a) if self.show_paths && !a.is_target_reached() => std::iter::once(pos)
                    .chain(
                        a.current_navigation_path()
                            .iter()
                            .skip(a.current_navigation_path_index())
                            .copied(),
                    )
                    .collect(),
                _ => Vec::new(),
            };
            if let Some(line) = ctx.get_node(&format!("Paths/Path{i}"))
                && let NodeKind::Line2D(l) = &mut ctx.tree.node_mut(line).unwrap().kind
            {
                l.points = pts;
            }
        }
        let text = format!(
            "{BOTS} NavigationAgent2D · avoidance {} · click: send the crowd · right click / S: scatter · A: avoidance · N: mesh · P: paths",
            if self.avoidance { "on" } else { "off" }
        );
        ctx.set_text("Hud/Help", text);
    }
}

/// A wall: a static body with a drawn rectangle.
fn wall(name: &str, x: f32, y: f32, w: f32, h: f32) -> Node {
    Node::static_body(name, Shape2D::Rect { size: vec2(w, h) })
        .with_collision_layer(WALL)
        .with_position(vec2(x + w * 0.5, y + h * 0.5))
        .with_child(
            Node::rect("Fill", vec2(w, h), Color::hex(0x415a77))
                .with_position(vec2(-w * 0.5, -h * 0.5)),
        )
}

fn bot(i: usize, at: Vec2) -> Node {
    let hue = i as f32 / BOTS as f32;
    let color = Color::from_hsv(hue, 0.55, 0.95);
    Node::character_body(format!("Bot{i}"), Shape2D::Circle { radius: BOT_RADIUS })
        .with_collision_layer(2)
        .with_collision_mask(WALL)
        .with_position(at)
        .with_script(Bot { safe: None })
        .with_children([
            Node::circle("Shape", BOT_RADIUS, color),
            Node::circle("Eye", 4.0, Color::hex(0x0d1b2a)).with_position(vec2(6.0, 0.0)),
            Node::navigation_agent(
                "Agent",
                NavigationAgent::new()
                    .with_avoidance(BOT_RADIUS + 2.0, SPEED)
                    .with_distances(16.0, 18.0),
            ),
        ])
}

fn main() {
    let config = AppConfig::new("RGE Navigation")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x0d1b2a);
        // The walkable outline: the room inside the border walls. Static
        // bodies, the L polygon and the carved crate are cut out when baking.
        let room = vec![
            vec2(20.0, 20.0),
            vec2(W - 20.0, 20.0),
            vec2(W - 20.0, H - 20.0),
            vec2(20.0, H - 20.0),
        ];
        let l_shape = vec![
            vec2(0.0, 0.0),
            vec2(180.0, 0.0),
            vec2(180.0, 40.0),
            vec2(40.0, 40.0),
            vec2(40.0, 170.0),
            vec2(0.0, 170.0),
        ];
        let crate_box = vec![
            vec2(-40.0, -40.0),
            vec2(40.0, -40.0),
            vec2(40.0, 40.0),
            vec2(-40.0, 40.0),
        ];
        let mut obstacle = NavigationObstacle::outline(crate_box.clone());
        obstacle.carve_navigation_mesh = false;
        let mut paths = Node::node2d("Paths");
        for i in 0..BOTS {
            let c = Color::from_hsv(i as f32 / BOTS as f32, 0.55, 0.95).with_alpha(0.6);
            paths = paths.with_child(Node::line(format!("Path{i}"), Vec::new(), 2.0, c));
        }
        let mut bots = Node::node2d("Bots");
        for i in 0..BOTS {
            let at = vec2(80.0 + (i % 7) as f32 * 40.0, 90.0 + (i / 7) as f32 * 40.0);
            bots = bots.with_child(bot(i, at));
        }
        let root = tree.root();
        tree.add_child(
            root,
            Node::node2d("Level")
                .with_script(Level {
                    rng: Rng(0x9e37_79b9),
                    show_paths: true,
                    avoidance: true,
                    mesh_built: false,
                    time: 0.0,
                })
                .with_children([
                    Node::navigation_region_baked("Region", room, BOT_RADIUS + 4.0).with_children(
                        [
                            wall("Top", 0.0, 0.0, W, 20.0),
                            wall("Bottom", 0.0, H - 20.0, W, 20.0),
                            wall("Left", 0.0, 0.0, 20.0, H),
                            wall("Right", W - 20.0, 0.0, 20.0, H),
                            wall("Mid", 380.0, 20.0, 30.0, 420.0),
                            wall("Shelf", 600.0, 330.0, 360.0, 30.0),
                            wall("Pillar", 1040.0, 140.0, 60.0, 60.0),
                            wall("Stub", 760.0, 560.0, 30.0, 140.0),
                            Node::static_body("Corner", Shape2D::EMPTY)
                                .with_collision_layer(WALL)
                                .with_position(vec2(150.0, 460.0))
                                .with_children([
                                    Node::collision_polygon("Shape", l_shape.clone()),
                                    Node::polygon("Fill", l_shape, Color::hex(0x415a77)),
                                ]),
                            Node::navigation_obstacle("Crate", obstacle)
                                .with_position(vec2(1060.0, 470.0))
                                .with_child(
                                    Node::polygon("Fill", crate_box, Color::hex(0x8d6e63))
                                        .with_child(Node::line(
                                            "X",
                                            vec![vec2(-40.0, -40.0), vec2(40.0, 40.0)],
                                            4.0,
                                            Color::hex(0x6d4c41),
                                        )),
                                ),
                        ],
                    ),
                    Node::node2d("NavMesh"),
                    paths,
                    Node::circle("Target", 9.0, Color::hex(0xffd166))
                        .with_visible(false)
                        .with_child(Node::circle("Dot", 3.0, Color::hex(0x0d1b2a))),
                    bots,
                    Node::navigation_obstacle("Post1", NavigationObstacle::circle(22.0))
                        .with_position(vec2(640.0, 200.0))
                        .with_child(Node::circle("Fill", 18.0, Color::hex(0xe63946))),
                    Node::navigation_obstacle("Post2", NavigationObstacle::circle(22.0))
                        .with_position(vec2(900.0, 520.0))
                        .with_child(Node::circle("Fill", 18.0, Color::hex(0xe63946))),
                    Node::canvas_layer("Hud", 1).with_child(
                        Node::label("Help", "", 16.0, Color::hex(0xe0e1dd))
                            .with_position(vec2(30.0, 26.0)),
                    ),
                ]),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

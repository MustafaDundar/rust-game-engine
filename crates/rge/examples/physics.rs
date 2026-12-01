//! Physics — RigidBody2D boxes, balls and polygon rocks: a pyramid, a ramp and
//! a concave bowl (a CollisionPolygon2D drawn with Polygon2D and Line2D).
//!
//! Run with: `cargo run --example physics`
//! Controls: left click / tap drops a box, right click drops a ball, middle
//! click (or E) drops a rock, Space blasts everything away from the mouse,
//! R resets, F4 shows the collision shapes and joints (sleeping bodies turn
//! grey), Esc quits. A wrecking ball hangs on a chain of PinJoint2Ds, and a
//! crate bobs on a DampedSpringJoint2D.

use rge::prelude::*;
use rge::rge_core::{JointKind, Shape2D};

const W: f32 = 1280.0;
const H: f32 = 720.0;
const FLOOR_Y: f32 = 680.0;

const PALETTE: [u32; 6] = [0xe76f51, 0xf4a261, 0xe9c46a, 0x2a9d8f, 0x8ab17d, 0x6d597a];

fn color(i: usize) -> Color {
    Color::hex(PALETTE[i % PALETTE.len()])
}

/// A rigid box with a colored rect child (the body itself is invisible).
fn crate_node(name: String, pos: Vec2, size: Vec2, tint: Color) -> Node {
    Node::rigid_body(name, Shape2D::Rect { size })
        .with_position(pos)
        .with_rigid(|b| b.friction = 0.8)
        .with_child(Node::rect("Look", size, tint).with_position(-size * 0.5))
        .with_child(
            // A darker stripe makes the rotation visible.
            Node::rect("Stripe", vec2(size.x, size.y * 0.2), tint.darkened(0.25))
                .with_position(vec2(-size.x * 0.5, -size.y * 0.1)),
        )
}

fn ball_node(name: String, pos: Vec2, radius: f32, tint: Color) -> Node {
    Node::rigid_body(name, Shape2D::Circle { radius })
        .with_position(pos)
        .with_rigid(|b| {
            b.bounce = 0.55;
            b.friction = 0.6;
        })
        .with_child(Node::circle("Look", radius, tint))
        .with_child(
            Node::rect("Spoke", vec2(radius, 3.0), Color::rgba(1.0, 1.0, 1.0, 0.7))
                .with_position(vec2(0.0, -1.5)),
        )
}

/// A rigid convex rock: Shape2D::convex for physics, Polygon2D + Line2D to draw it.
fn rock_node(name: String, pos: Vec2, sides: usize, radius: f32, tint: Color) -> Node {
    let pts: Vec<Vec2> = (0..sides)
        .map(|i| {
            // Slightly uneven corners look more like a rock.
            let wobble = 1.0 + 0.12 * ((i * 7 % 5) as f32 / 4.0 - 0.5);
            Vec2::from_angle(i as f32 / sides as f32 * std::f32::consts::TAU) * radius * wobble
        })
        .collect();
    let shape = Shape2D::convex(&pts).expect("a regular-ish polygon is convex");
    Node::rigid_body(name, shape)
        .with_position(pos)
        .with_rigid(|b| b.friction = 0.9)
        .with_child(Node::polygon("Look", pts.clone(), tint))
        .with_child(Node::line("Edge", pts, 3.0, tint.darkened(0.3)).with_line(|l| l.closed = true))
}

/// A concave bowl: one CollisionPolygon2D (split into convex pieces by the
/// engine), filled with a Polygon2D and edged with a Line2D.
fn bowl() -> Node {
    let mut top: Vec<Vec2> = vec![vec2(20.0, 560.0)];
    for i in 0..=12 {
        let t = i as f32 / 12.0;
        let x = 70.0 + t * 330.0;
        let y = 560.0 + (t * std::f32::consts::PI).sin() * 100.0;
        top.push(vec2(x, y));
    }
    top.push(vec2(450.0, 560.0));
    let mut outline = top.clone();
    outline.extend([vec2(450.0, FLOOR_Y), vec2(20.0, FLOOR_Y)]);
    Node::static_body("Bowl", Shape2D::EMPTY)
        .with_child(Node::collision_polygon("Shape", outline.clone()))
        .with_child(Node::polygon("Fill", outline, Color::hex(0x3d405b)))
        .with_child(
            Node::line("Rim", top, 6.0, Color::hex(0x81b29a)).with_line(|l| {
                l.joint_mode = LineJoint::Round;
                l.begin_cap_mode = LineCap::Round;
                l.end_cap_mode = LineCap::Round;
            }),
        )
}

/// A wrecking ball: links joined by PinJoint2Ds below a hook, and a heavy ball.
fn wrecking_ball(nodes: &mut Vec<Node>, hook: Vec2, links: usize) {
    let link = 26.0;
    nodes.push(
        Node::static_body(
            "Hook",
            Shape2D::Rect {
                size: vec2(24.0, 12.0),
            },
        )
        .with_position(hook)
        .with_child(
            Node::rect("Look", vec2(24.0, 12.0), Color::hex(0x3d405b))
                .with_position(vec2(-12.0, -6.0)),
        ),
    );
    for i in 0..links {
        let top = hook + vec2(0.0, 6.0 + i as f32 * link);
        nodes.push(
            Node::rigid_body(
                format!("Link{i}"),
                Shape2D::Rect {
                    size: vec2(6.0, link),
                },
            )
            .with_position(top + vec2(0.0, link * 0.5))
            .with_child(
                Node::rect("Look", vec2(6.0, link), Color::hex(0xc9d6df))
                    .with_position(vec2(-3.0, -link * 0.5)),
            ),
        );
        let above = if i == 0 {
            "../Hook".to_owned()
        } else {
            format!("../Link{}", i - 1)
        };
        nodes.push(
            Node::pin_joint(format!("Pin{i}"), &above, &format!("../Link{i}")).with_position(top),
        );
    }
    let bottom = hook + vec2(0.0, 6.0 + links as f32 * link);
    let r = 30.0;
    nodes.push(
        ball_node(
            "Wrecker".into(),
            bottom + vec2(0.0, r),
            r,
            Color::hex(0x495057),
        )
        .with_rigid(|b| {
            b.mass = 12.0;
            b.bounce = 0.1;
        }),
    );
    nodes.push(
        Node::pin_joint("PinBall", &format!("../Link{}", links - 1), "../Wrecker")
            .with_position(bottom),
    );
}

/// The starting scene: a pyramid of crates and a few balls on a ramp.
fn level() -> Vec<Node> {
    let mut nodes = Vec::new();
    let size = vec2(48.0, 48.0);
    let rows = 7;
    for row in 0..rows {
        for col in 0..(rows - row) {
            let x = 760.0 + (col as f32 - (rows - row) as f32 * 0.5) * (size.x + 1.0);
            let y = FLOOR_Y - size.y * 0.5 - row as f32 * size.y;
            nodes.push(crate_node(
                format!("Crate{row}_{col}"),
                vec2(x, y),
                size,
                color(row),
            ));
        }
    }
    for i in 0..4 {
        nodes.push(ball_node(
            format!("Ball{i}"),
            vec2(120.0 + i as f32 * 50.0, 160.0 - i as f32 * 30.0),
            16.0 + i as f32 * 3.0,
            color(i + 3),
        ));
    }
    wrecking_ball(&mut nodes, vec2(1080.0, 60.0), 9);
    // A crate hanging on a spring (rest length 80 px; it stretches under its weight).
    nodes.push(
        Node::static_body(
            "SpringHook",
            Shape2D::Rect {
                size: vec2(24.0, 12.0),
            },
        )
        .with_position(vec2(560.0, 60.0))
        .with_child(
            Node::rect("Look", vec2(24.0, 12.0), Color::hex(0x3d405b))
                .with_position(vec2(-12.0, -6.0)),
        ),
    );
    nodes.push(crate_node(
        "SpringCrate".into(),
        vec2(560.0, 140.0),
        vec2(40.0, 40.0),
        color(4),
    ));
    nodes.push(
        Node::spring_joint("Spring", "../SpringHook", "../SpringCrate", 80.0)
            .with_position(vec2(560.0, 60.0))
            .with_joint(|j| {
                if let JointKind::DampedSpring {
                    stiffness, damping, ..
                } = &mut j.kind
                {
                    *stiffness = 30.0;
                    *damping = 0.4;
                }
            }),
    );
    for i in 0..3 {
        nodes.push(rock_node(
            format!("Rock{i}"),
            vec2(200.0 + i as f32 * 60.0, 470.0 - i as f32 * 40.0),
            3 + i * 2,
            22.0,
            color(i + 1),
        ));
    }
    nodes
}

struct Playground {
    spawned: usize,
}

impl Playground {
    fn bodies(ctx: &mut Ctx) -> Vec<NodeId> {
        let Some(level) = ctx.get_node("Level") else {
            return Vec::new();
        };
        let children = ctx
            .tree
            .node(level)
            .map(|n| n.children().to_vec())
            .unwrap_or_default();
        children
            .into_iter()
            .filter(|&id| ctx.tree.rigid_body(id).is_some())
            .collect()
    }

    fn reset(&mut self, ctx: &mut Ctx) {
        if let Some(level) = ctx.get_node("Level") {
            ctx.tree.queue_free(level);
        }
        let me = ctx.id;
        ctx.tree
            .add_child(me, Node::node2d("Level").with_children(level()));
    }
}

impl Script for Playground {
    fn ready(&mut self, ctx: &mut Ctx) {
        self.reset(ctx);
    }

    fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
        let mouse = ctx.tree.global_mouse_position();
        let input = ctx.input();
        let drop_box = input.is_mouse_button_just_pressed(MouseButton::Left);
        let drop_ball = input.is_mouse_button_just_pressed(MouseButton::Right);
        let drop_rock = input.is_mouse_button_just_pressed(MouseButton::Middle)
            || input.is_key_just_pressed(Key::E);
        let blast = input.is_key_just_pressed(Key::Space);
        let reset = input.is_key_just_pressed(Key::R);
        if input.is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
        if reset {
            self.reset(ctx);
        }
        if let Some(level) = ctx.get_node("Level") {
            self.spawned += 1;
            let tint = color(self.spawned);
            if drop_box {
                let size = vec2(36.0 + (self.spawned % 3) as f32 * 12.0, 36.0);
                let node = crate_node(format!("Box{}", self.spawned), mouse, size, tint);
                ctx.tree.add_child(level, node);
            } else if drop_rock {
                let sides = 3 + self.spawned % 6;
                let node = rock_node(format!("Rock{}", self.spawned), mouse, sides, 20.0, tint);
                ctx.tree.add_child(level, node);
            } else if drop_ball {
                let r = 12.0 + (self.spawned % 4) as f32 * 4.0;
                let node = ball_node(format!("Spawned{}", self.spawned), mouse, r, tint);
                ctx.tree.add_child(level, node);
            }
        }
        if blast {
            for id in Self::bodies(ctx) {
                let center = ctx.tree.global_transform(id).translation;
                let away = center - mouse;
                let dist = away.length().max(20.0);
                if dist < 400.0 {
                    let mass = ctx.tree.rigid_body(id).map_or(1.0, |b| b.mass);
                    let strength = 900.0 * (1.0 - dist / 400.0);
                    ctx.tree
                        .apply_central_impulse(id, away / dist * strength * mass);
                }
            }
        }
        let count = Self::bodies(ctx).len();
        let asleep = Self::bodies(ctx)
            .into_iter()
            .filter(|&id| ctx.tree.rigid_body(id).is_some_and(|b| b.sleeping))
            .count();
        ctx.set_text("Hud/Count", format!("bodies: {count} (asleep: {asleep})"));
    }
}

fn wall(name: &str, pos: Vec2, size: Vec2, rotation: f32) -> Node {
    Node::static_body(name, Shape2D::Rect { size })
        .with_position(pos)
        .with_rotation(rotation)
        .with_child(Node::rect("Look", size, Color::hex(0x3d405b)).with_position(-size * 0.5))
}

fn main() {
    let config = AppConfig::new("RGE Physics")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x1d2033);
        let root = tree.root();
        tree.add_child(
            root,
            Node::node2d("World").with_children([
                wall(
                    "Floor",
                    vec2(W * 0.5, FLOOR_Y + 40.0),
                    vec2(W + 200.0, 80.0),
                    0.0,
                ),
                wall("LeftWall", vec2(-20.0, H * 0.5), vec2(40.0, H * 2.0), 0.0),
                wall(
                    "RightWall",
                    vec2(W + 20.0, H * 0.5),
                    vec2(40.0, H * 2.0),
                    0.0,
                ),
                wall("Ramp", vec2(260.0, 380.0), vec2(460.0, 18.0), 0.32),
                bowl(),
                Node::camera("Camera").with_position(vec2(W * 0.5, H * 0.5)),
                Node::node("Playground").with_script(Playground { spawned: 0 }),
            ]),
        );
        tree.add_child(
            root,
            Node::canvas_layer("Hud", 1).with_children([
                Node::label(
                    "Help",
                    "click: box · right click: ball · E: rock · Space: blast · R: reset · F4: shapes",
                    20.0,
                    Color::hex(0xc9d6df),
                )
                .with_position(vec2(16.0, 12.0)),
                Node::label("Count", "", 20.0, Color::hex(0xe9c46a))
                    .with_position(vec2(16.0, 40.0)),
            ]),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

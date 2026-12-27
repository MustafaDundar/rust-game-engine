//! Physics in 3D: walk through a yard, walk up a ramp, jump up large steps, ride
//! a lift, and throw balls at a wall of crates.
//!
//! Run with: `cargo run --example physics_3d`
//! Controls: WASD or arrows: walk · Space: jump · drag: look around · F or a
//! click: throw a ball · R: build everything again · Esc: quit

use std::f32::consts::TAU;

use rge::prelude::*;

const W: f32 = 1280.0;
const H: f32 = 720.0;

const SPEED: f32 = 5.0;
const JUMP: f32 = 5.2;
const START: Vec3 = vec3(0.0, 1.0, 7.0);
/// Balls beyond these are removed, the oldest first.
const MOST_BALLS: usize = 40;

const PALETTE: [u32; 6] = [0xe76f51, 0xf4a261, 0xe9c46a, 0x2a9d8f, 0x8ab17d, 0x6d597a];

/// What bodies look like: one mesh for each look is enough for all of them.
#[derive(Clone, Copy)]
struct Looks {
    crates: [MeshId; 6],
    ball: MeshId,
    pill: MeshId,
}

/// Walks, jumps and throws. The camera follows it.
struct Player {
    looks: Looks,
    /// Where the camera looks from, in radians.
    yaw: f32,
    pitch: f32,
    /// Where the mouse was pressed, and where it was last.
    pressed: Option<(Vec2, Vec2)>,
    throw: bool,
    thrown: usize,
    /// Seconds since the start.
    time: f32,
}

impl Player {
    fn throw_ball(&mut self, ctx: &mut Ctx) {
        let camera = ctx.get_node("/root/World/Camera").expect("a camera");
        let ahead = ctx.tree.global_forward_3d(camera);
        let ahead = (ahead + Vec3::Y * 0.25).normalize();
        let from = ctx.tree.global_position_3d(ctx.id) + Vec3::Y * 0.5 + ahead * 0.9;
        let mut ball = RigidBody3D::new(Shape3D::sphere(0.25));
        ball.mass = 4.0;
        ball.bounce = 0.4;
        ball.linear_velocity = ahead * 15.0;
        let name = format!("Ball{}", self.thrown);
        self.thrown += 1;
        let ball = Node::rigid_body_3d(name, ball)
            .with_position_3d(from)
            .with_group("ball")
            .with_child(Node::mesh_instance_3d("Look", self.looks.ball));
        let things = ctx.get_node("/root/World/Things").expect("the things");
        ctx.tree.add_child(things, ball);
        let balls = ctx.tree.get_nodes_in_group("ball");
        for &old in balls.iter().take(balls.len().saturating_sub(MOST_BALLS)) {
            ctx.tree.queue_free(old);
        }
    }

    fn rebuild(&mut self, ctx: &mut Ctx) {
        let world = ctx.get_node("/root/World").expect("the world");
        let old = ctx.get_node("/root/World/Things").expect("the things");
        // It is there until the end of the step: leave its name to the new one.
        if let Some(n) = ctx.tree.node_mut(old) {
            n.name = "Old".into();
        }
        ctx.tree.queue_free(old);
        ctx.tree.add_child(world, things(&self.looks));
        ctx.tree.set_global_position_3d(ctx.id, START);
        if let Some(body) = ctx.tree.character_body_3d_mut(ctx.id) {
            body.velocity = Vec3::ZERO;
        }
    }
}

impl Script for Player {
    fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
        let input = ctx.input();
        let mouse = input.mouse_position();
        if input.is_mouse_button_just_pressed(MouseButton::Left) {
            self.pressed = Some((mouse, mouse));
        }
        if let Some((from, last)) = &mut self.pressed {
            let by = mouse - *last;
            *last = mouse;
            self.yaw -= by.x * 0.006;
            self.pitch = (self.pitch + by.y * 0.006).clamp(0.05, 1.3);
            if !input.is_mouse_button_pressed(MouseButton::Left) {
                // A click that did not drag.
                self.throw |= from.distance(mouse) < 6.0;
                self.pressed = None;
            }
        }
        self.throw |= input.is_action_just_pressed("throw");
        let (quit, again) = (
            input.is_action_just_pressed("ui_cancel"),
            input.is_action_just_pressed("again"),
        );
        if quit {
            ctx.tree.quit();
        }
        if again {
            self.rebuild(ctx);
        }

        let from = vec3(self.yaw.sin(), 0.0, self.yaw.cos()) * self.pitch.cos();
        let from = (from + Vec3::Y * self.pitch.sin()) * 7.5;
        let middle = ctx.tree.global_position_3d(ctx.id) + Vec3::Y * 0.6;
        let camera = ctx.get_node("/root/World/Camera").expect("a camera");
        ctx.tree.set_global_position_3d(camera, middle + from);
        ctx.tree.look_at_3d(camera, middle, Vec3::Y);
    }

    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        self.time += delta;
        // The lift goes up and down, and carries who stands on it.
        let lift = ctx.get_node("/root/World/Lift").expect("a lift");
        let height = 1.1 - 1.2 * (self.time * 0.8).cos();
        ctx.tree.set_property_3d(lift, "position:y", height);

        let input = ctx.input();
        let walk = input.get_vector("left", "right", "up", "down");
        let jump = input.is_action_just_pressed("jump");
        // Ahead is where the camera looks.
        let walk = Quat::from_rotation_y(self.yaw) * vec3(walk.x, 0.0, walk.y) * SPEED;
        let gravity = ctx.tree.physics_settings_3d().gravity;
        if let Some(body) = ctx.tree.character_body_3d_mut(ctx.id) {
            let up = match body.is_on_floor() {
                true if jump => JUMP,
                _ => body.velocity.y + gravity.y * delta,
            };
            body.velocity = vec3(walk.x, up, walk.z);
        }
        ctx.tree.move_and_slide_3d(ctx.id, delta);
        if ctx.tree.global_position_3d(ctx.id).y < -15.0 {
            ctx.tree.set_global_position_3d(ctx.id, START);
        }
        if std::mem::take(&mut self.throw) {
            self.throw_ball(ctx);
        }
    }
}

/// What falls and rolls.
fn things(looks: &Looks) -> Node {
    let mut things = Node::node3d("Things");
    let size = 0.8;
    let mut count = 0;
    let mut add = |at: Vec3, turned: f32| {
        let mesh = looks.crates[count % looks.crates.len()];
        count += 1;
        let body = RigidBody3D::new(Shape3D::new_box(Vec3::splat(size)));
        Node::rigid_body_3d(format!("Crate{count}"), body)
            .with_position_3d(at)
            .with_rotation_degrees_3d(vec3(0.0, turned, 0.0))
            .with_child(Node::mesh_instance_3d("Look", mesh))
    };
    // A wall with fewer crates in each row.
    for row in 0..6 {
        for i in 0..6 - row {
            let x = (i as f32 - (5 - row) as f32 / 2.0) * (size + 0.04);
            let y = size / 2.0 + row as f32 * size;
            things = things.with_child(add(vec3(x, y, -3.0), 0.0));
        }
    }
    // A tower that is not quite straight.
    for i in 0..5 {
        let y = size / 2.0 + i as f32 * size;
        things = things.with_child(add(vec3(5.5, y, 2.0), i as f32 * 14.0));
    }
    for i in 0..6 {
        let body = RigidBody3D::new(Shape3D::capsule(0.3, 1.2));
        let turns = i as f32 / 6.0 * TAU;
        let at = vec3(-1.5 + turns.cos(), 3.0 + i as f32 * 0.7, 1.0 + turns.sin());
        things = things.with_child(
            Node::rigid_body_3d(format!("Pill{i}"), body)
                .with_position_3d(at)
                .with_rotation_degrees_3d(vec3(70.0, i as f32 * 50.0, 0.0))
                .with_child(Node::mesh_instance_3d("Look", looks.pill)),
        );
    }
    things
}

/// A static box that looks as large as it is.
fn block(tree: &mut SceneTree, name: &str, size: Vec3, material: Material3DId) -> Node {
    let mesh = tree.meshes.add(BoxMesh {
        size,
        material,
        ..Default::default()
    });
    Node::static_body_3d(name, Shape3D::new_box(size))
        .with_child(Node::mesh_instance_3d("Look", mesh))
}

fn yard(tree: &mut SceneTree) -> Node {
    let mut matte = |color: u32| {
        tree.materials_3d.add(StandardMaterial3D {
            albedo_color: Color::hex(color),
            ..Default::default()
        })
    };
    let (grass, stone, wall) = (matte(0x8fae7c), matte(0xc9c1ad), matte(0x8d8472));
    let mut yard = Node::node3d("Yard")
        .with_child(
            block(tree, "Ground", vec3(26.0, 1.0, 26.0), grass).with_position_3d(Vec3::Y * -0.5),
        )
        .with_child(
            block(tree, "Ramp", vec3(3.0, 0.3, 6.0), stone)
                .with_position_3d(vec3(-7.0, 0.95, 1.0))
                .with_rotation_degrees_3d(vec3(22.0, 0.0, 0.0)),
        )
        .with_child(
            block(tree, "Deck", vec3(5.0, 0.3, 4.0), stone)
                .with_position_3d(vec3(-7.0, 1.94, -3.7)),
        );
    for i in 0..5 {
        let height = 0.5 * (i + 1) as f32;
        yard =
            yard.with_child(
                block(tree, &format!("Step{i}"), vec3(2.5, height, 1.4), stone)
                    .with_position_3d(vec3(9.0, height / 2.0, 2.0 - i as f32 * 1.4)),
            );
    }
    for (name, size, at) in [
        ("North", vec3(26.0, 1.0, 0.4), vec3(0.0, 0.5, -12.8)),
        ("South", vec3(26.0, 1.0, 0.4), vec3(0.0, 0.5, 12.8)),
        ("West", vec3(0.4, 1.0, 26.0), vec3(-12.8, 0.5, 0.0)),
        ("East", vec3(0.4, 1.0, 26.0), vec3(12.8, 0.5, 0.0)),
    ] {
        yard = yard.with_child(block(tree, name, size, wall).with_position_3d(at));
    }
    yard
}

fn looks(tree: &mut SceneTree) -> Looks {
    let mut paint = |color: u32, metallic: f32, roughness: f32| {
        tree.materials_3d.add(StandardMaterial3D {
            albedo_color: Color::hex(color),
            metallic,
            roughness,
            ..Default::default()
        })
    };
    let crates = PALETTE.map(|color| paint(color, 0.0, 0.8));
    let brass = paint(0xeab64c, 1.0, 0.35);
    let blue = paint(0x3368b2, 0.0, 0.4);
    Looks {
        crates: crates.map(|material| {
            tree.meshes.add(BoxMesh {
                size: Vec3::splat(0.8),
                material,
                ..Default::default()
            })
        }),
        ball: tree.meshes.add(SphereMesh {
            radius: 0.25,
            height: 0.5,
            material: brass,
            ..Default::default()
        }),
        pill: tree.meshes.add(CapsuleMesh {
            radius: 0.3,
            height: 1.2,
            material: blue,
            ..Default::default()
        }),
    }
}

fn setup(tree: &mut SceneTree) {
    for (action, keys) in [
        ("left", &[Key::Left, Key::A][..]),
        ("right", &[Key::Right, Key::D]),
        ("up", &[Key::Up, Key::W]),
        ("down", &[Key::Down, Key::S]),
        ("jump", &[Key::Space]),
        ("throw", &[Key::F]),
        ("again", &[Key::R]),
    ] {
        tree.input.add_action(action, keys.iter().copied());
    }
    let looks = looks(tree);
    let coat = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::hex(0xf3efe6),
        roughness: 0.5,
        ..Default::default()
    });
    let figure = tree.meshes.add(CapsuleMesh {
        radius: 0.35,
        height: 1.6,
        material: coat,
        ..Default::default()
    });
    let orange = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::hex(0xf4a261),
        ..Default::default()
    });
    let lift = block(tree, "Lift", vec3(2.4, 0.2, 2.4), orange);
    let player = Player {
        looks,
        yaw: 0.12,
        pitch: 0.4,
        pressed: None,
        throw: false,
        thrown: 0,
        time: 0.0,
    };
    let world = Node::node3d("World").with_children([
        yard(tree),
        lift.with_position_3d(vec3(-2.5, -0.1, -7.5)),
        things(&looks),
        Node::character_body_3d("Player", CharacterBody3D::new(Shape3D::capsule(0.35, 1.6)))
            .with_position_3d(START)
            .with_script(player)
            .with_child(Node::mesh_instance_3d("Look", figure)),
        Node::camera_3d(
            "Camera",
            Camera3D {
                fov: 60.0,
                far: 200.0,
                ..Default::default()
            },
        ),
        Node::directional_light_3d(
            "Sun",
            DirectionalLight3D {
                shadow_enabled: true,
                directional_shadow_max_distance: 45.0,
                ..Default::default()
            },
        )
        .with_rotation_degrees_3d(vec3(-50.0, 35.0, 0.0)),
        Node::world_environment(
            "Sky",
            Environment {
                background_mode: BackgroundMode::Color,
                background_color: Color::hex(0xa9cfe6),
                ambient_light_source: AmbientLightSource::Color,
                ambient_light_color: Color::hex(0x8c9aac),
                ..Default::default()
            },
        ),
        Node::canvas_layer("Hud", 1).with_child(
            Node::label(
                "Help",
                "WASD: walk · Space: jump · drag: look · F or click: throw · R: again",
                17.0,
                Color::hex(0x202838),
            )
            .with_position(vec2(20.0, 16.0)),
        ),
    ]);
    tree.add_child(tree.root(), world);
}

fn main() {
    let config = AppConfig::new("RGE Physics in 3D")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H));
    if let Err(e) = rge::run(config, setup) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

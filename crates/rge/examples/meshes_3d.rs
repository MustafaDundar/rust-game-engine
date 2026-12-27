//! Meshes in 3D: Godot's primitive meshes and one made in code on a round
//! stage. A crane swings a crate and a spotlight around a warm lamp.
//! Turn the sun down to see the reflections on brass, glass and plastic.
//!
//! Run with: `cargo run --example meshes_3d`
//! Controls: drag or arrows: look from another side · wheel, W/S or a pinch:
//! distance · Q/E: turn the sun · U: without light · O: orthogonal · M: smooth
//! edges on and off · H: shadows · N: tile relief · Esc: quit

use std::f32::consts::{PI, TAU};

use rge::prelude::*;

const W: f32 = 1280.0;
const H: f32 = 720.0;
/// Height of the bar at the bottom.
const BAR: f32 = 64.0;

/// What the camera looks at.
const MIDDLE: Vec3 = vec3(0.0, 0.35, 0.0);
const FOV: f32 = 42.0;
const DISTANCE: (f32, f32) = (4.5, 22.0);
/// How high the camera stands, in radians: never below the floor.
const PITCH: (f32, f32) = (0.06, 1.5);
/// Where the sun can be on its way from one side to the other, in radians.
const SUN: (f32, f32) = (0.12, PI - 0.12);

const FLOOR_RADIUS: f32 = 5.4;
/// The stands are in a circle.
const STANDS: f32 = 3.2;
const STAND_HEIGHT: f32 = 0.45;

/// From where the camera looks.
#[derive(Clone, Copy)]
struct Orbit {
    yaw: f32,
    pitch: f32,
    distance: f32,
}

const START: Orbit = Orbit {
    yaw: 0.45,
    pitch: 0.42,
    distance: 12.0,
};

/// Moves the camera, the sun and the labels.
struct Stage {
    floor: Material3DId,
    /// Where the camera is going; it follows smoothly.
    to: Orbit,
    now: Orbit,
    /// Where the sun is going, and where it is.
    sun_to: f32,
    sun: f32,
    /// How far the crane has turned.
    crane: f32,
    /// The camera goes around by itself until somebody takes over.
    drifting: bool,
    /// Where the mouse was while it drags.
    grabbed: Option<Vec2>,
    /// Distance between two fingers in the last frame.
    pinch: Option<f32>,
    /// Since the time per frame was shown last: seconds and frames.
    passed: (f32, u32),
}

impl Stage {
    fn new(floor: Material3DId) -> Self {
        Self {
            floor,
            to: START,
            now: START,
            sun_to: 0.95,
            sun: 0.95,
            crane: -0.5,
            drifting: true,
            grabbed: None,
            pinch: None,
            passed: (0.0, 0),
        }
    }
}

/// From `a` to `b` in a way that depends on the time only, not on the frames.
fn follow(a: f32, b: f32, delta: f32) -> f32 {
    b + (a - b) * (-10.0 * delta).exp()
}

impl Stage {
    fn input(&mut self, ctx: &Ctx, delta: f32) {
        let input = ctx.input();
        let mut turn = input.get_vector("left", "right", "up", "down") * 1.6 * delta;
        let mut nearer = input.get_axis("farther", "nearer") * 2.0 * delta;
        nearer += (input.wheel_delta().y + input.wheel_pixel_delta().y / 60.0) * 0.12;

        let mouse = input.mouse_position();
        let fingers: Vec<Vec2> = input.touches().iter().map(|t| t.position).collect();
        if let [a, b] = fingers[..] {
            let distance = a.distance(b).max(1.0);
            if let Some(last) = self.pinch {
                nearer += (distance / last).ln();
            }
            self.pinch = Some(distance);
        } else {
            self.pinch = None;
        }
        let above_bar = mouse.y < ctx.tree.viewport_size().y - BAR;
        if input.is_mouse_button_just_pressed(MouseButton::Left) && above_bar {
            self.grabbed = Some(mouse);
        }
        if !input.is_mouse_button_pressed(MouseButton::Left) || fingers.len() > 1 {
            self.grabbed = None;
        }
        if let Some(last) = &mut self.grabbed {
            // The scene follows the hand.
            turn -= (mouse - *last) * 0.006;
            *last = mouse;
        }

        if turn != Vec2::ZERO || nearer != 0.0 || self.grabbed.is_some() {
            self.drifting = false;
        }
        if self.drifting {
            self.to.yaw += 0.08 * delta;
        }
        self.to.yaw += turn.x;
        self.to.pitch = (self.to.pitch - turn.y).clamp(PITCH.0, PITCH.1);
        self.to.distance = (self.to.distance * (-nearer).exp()).clamp(DISTANCE.0, DISTANCE.1);
        let sun = input.get_axis("sun_back", "sun_on") * 0.9 * delta;
        self.sun_to = (self.sun_to + sun).clamp(SUN.0, SUN.1);
    }

    fn place_camera(&mut self, ctx: &mut Ctx, delta: f32) {
        let (now, to) = (&mut self.now, self.to);
        now.yaw = follow(now.yaw, to.yaw, delta);
        now.pitch = follow(now.pitch, to.pitch, delta);
        now.distance = follow(now.distance, to.distance, delta);
        // A narrow window sees less at the sides: step back.
        let view = ctx.tree.viewport_size();
        let distance = now.distance * (W / H * view.y / view.x).max(1.0);
        let around = vec3(now.yaw.sin(), 0.0, now.yaw.cos()) * now.pitch.cos();
        let mut from = (around + Vec3::Y * now.pitch.sin()) * distance;

        let camera = ctx.get_node("Camera").expect("a camera");
        if let Some(c) = ctx.tree.camera_3d_mut(camera) {
            // As large as in perspective, in the middle.
            c.size = 2.0 * distance * (FOV.to_radians() / 2.0).tan();
            if c.projection == Projection::Orthogonal {
                // Only `size` counts then, so keep everything in front of it.
                from = from.normalize() * 25.0;
            }
        }
        ctx.tree.set_global_position_3d(camera, MIDDLE + from);
        ctx.tree.look_at_3d(camera, MIDDLE, Vec3::Y);
    }

    /// The light, the sky and the light of the sky, from morning to evening.
    fn place_sun(&mut self, ctx: &mut Ctx, delta: f32) {
        self.sun = follow(self.sun, self.sun_to, delta);
        // It shines from where it is to the middle.
        let from = vec3(self.sun.cos(), self.sun.sin(), 0.55) * 10.0;
        let day = ((self.sun.sin() - 0.1) / 0.6).clamp(0.0, 1.0);
        let day = day * day * (3.0 - 2.0 * day);
        let mix = |low: u32, high: u32| Color::hex(low).lerp(Color::hex(high), day);

        let sun = ctx.get_node("Sun").expect("a light");
        ctx.tree.set_global_position_3d(sun, from);
        ctx.tree.look_at_3d(sun, Vec3::ZERO, Vec3::Y);
        if let Some(light) = ctx.tree.directional_light_3d_mut(sun) {
            light.light_color = mix(0xff9a5a, 0xfff4e0);
            light.light_energy = 0.55 + 0.3 * day;
        }
        let world = ctx.get_node("World").expect("an environment");
        if let Some(e) = ctx.tree.environment_mut(world) {
            e.background_color = mix(0x4a4468, 0xa9cfe6);
            e.ambient_light_color = mix(0x5a5478, 0x8c9aac);
        }
    }

    /// Each label goes where the camera sees its place in the world.
    fn place_labels(ctx: &mut Ctx) {
        let camera = ctx.tree.current_camera_3d_view().expect("a camera");
        let depth = |place| camera.view_matrix().transform_point3(place).z;
        for mark in ctx.tree.get_nodes_in_group("mark") {
            let place = ctx.tree.global_position_3d(mark);
            let seen = !camera.is_position_behind(place);
            // In whole pixels, so that the text does not swim.
            let at = camera.unproject_position(place).round();
            // Those in the back are fainter.
            let nearness = (depth(place) - depth(MIDDLE)) / STANDS;
            let alpha = (0.7 + 0.3 * nearness).clamp(0.3, 1.0);
            let Some(name) = ctx.tree.node(mark).map(|n| n.name.clone()) else {
                continue;
            };
            let label = ctx.get_node(&format!("Labels/{name}")).expect("a label");
            let mut texts = Vec::new();
            if let Some(n) = ctx.tree.node_mut(label) {
                n.visible = seen;
                n.transform.position = at;
                texts.extend_from_slice(n.children());
            }
            for text in texts {
                if let Some(NodeKind::Label { color, .. }) =
                    ctx.tree.node_mut(text).map(|n| &mut n.kind)
                {
                    color.a = alpha;
                }
            }
        }
    }

    fn act(&mut self, ctx: &mut Ctx, method: &str) {
        let camera = ctx.get_node("Camera").expect("a camera");
        match method {
            // On to the evening in steps, and then a new morning.
            "move_sun" if self.sun_to >= SUN.1 => self.sun_to = SUN.0,
            "move_sun" => self.sun_to = (self.sun_to + 0.5).min(SUN.1),
            "unshaded" => ctx.tree.debug.unshaded = !ctx.tree.debug.unshaded,
            "orthogonal" => {
                if let Some(c) = ctx.tree.camera_3d_mut(camera) {
                    c.projection = match c.projection {
                        Projection::Perspective => Projection::Orthogonal,
                        Projection::Orthogonal => Projection::Perspective,
                    };
                }
            }
            "normals" => {
                let tiles = ctx
                    .tree
                    .materials_3d
                    .get_mut(self.floor)
                    .expect("stone floor");
                tiles.normal_enabled = !tiles.normal_enabled;
            }
            "shadows" => {
                let sun = ctx.get_node("Sun").unwrap();
                let lamp = ctx.get_node("Crane/Lamp").unwrap();
                let spot = ctx.get_node("Crane/Spot").unwrap();
                let enabled = !ctx.tree.directional_light_3d(sun).unwrap().shadow_enabled;
                ctx.tree
                    .directional_light_3d_mut(sun)
                    .unwrap()
                    .shadow_enabled = enabled;
                ctx.tree.omni_light_3d_mut(lamp).unwrap().shadow_enabled = enabled;
                ctx.tree.spot_light_3d_mut(spot).unwrap().shadow_enabled = enabled;
            }
            "msaa" => {
                let (msaa, text) = match ctx.tree.msaa_3d {
                    Msaa::Disabled => (Msaa::X4, "MSAA 4x (M)"),
                    _ => (Msaa::Disabled, "MSAA off (M)"),
                };
                ctx.tree.msaa_3d = msaa;
                let button = ctx.get_node("Hud/msaa").expect("a button");
                if let Some(NodeKind::Button(b)) = ctx.tree.node_mut(button).map(|n| &mut n.kind) {
                    b.text = text.into();
                }
            }
            _ => {}
        }
    }

    /// Twice in a second: how many draw calls there were in the last frame, and
    /// how long the frames took. That is never less than the screen takes.
    fn show_numbers(&mut self, ctx: &mut Ctx, delta: f32) {
        let (seconds, frames) = &mut self.passed;
        (*seconds, *frames) = (*seconds + delta, *frames + 1);
        if *seconds >= 0.5 {
            let time = *seconds * 1000.0 / *frames as f32;
            let calls = ctx.tree.debug.draw_calls();
            ctx.set_text("Hud/Calls", format!("{calls} draw calls, {time:.1} ms"));
            self.passed = (0.0, 0);
        }
    }
}

impl Script for Stage {
    fn ready(&mut self, ctx: &mut Ctx) {
        for method in [
            "move_sun",
            "unshaded",
            "orthogonal",
            "msaa",
            "shadows",
            "normals",
        ] {
            let button = ctx.get_node(&format!("Hud/{method}")).expect("a button");
            ctx.connect(button, "pressed", method);
        }
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, _args: &[Variant]) {
        self.act(ctx, method);
        // The arrows stay with the camera.
        ctx.tree.release_focus();
    }

    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        for method in ["unshaded", "orthogonal", "msaa", "shadows", "normals"] {
            if ctx.input().is_action_just_pressed(method) {
                self.act(ctx, method);
            }
        }
        if ctx.input().is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
        self.input(ctx, delta);
        self.place_camera(ctx, delta);
        self.place_sun(ctx, delta);
        // What hangs below it goes around with it.
        self.crane = (self.crane + 0.5 * delta) % TAU;
        let crane = ctx.get_node("Crane").expect("a crane");
        if let Some(t) = ctx.tree.transform_3d_mut(crane) {
            t.rotation = Quat::from_rotation_y(self.crane);
        }
        Self::place_labels(ctx);
        self.show_numbers(ctx, delta);
    }
}

/// A picture of `size` x `size` pixels, whose colors `color` tells.
fn picture(tree: &mut SceneTree, size: u32, color: impl Fn(u32, u32) -> Color) -> TextureId {
    let mut rgba = Vec::new();
    for y in 0..size {
        for x in 0..size {
            let c = color(x, y);
            rgba.extend([c.r, c.g, c.b, c.a].map(|v| (v * 255.0).round() as u8));
        }
    }
    tree.textures.create_rgba(size, size, rgba, false)
}

/// Two by two tiles in colors that are close to each other, with fine joints.
fn tiles(x: u32, y: u32) -> Color {
    let (column, row) = (x / 32, y / 32);
    if x.is_multiple_of(32) || y.is_multiple_of(32) {
        Color::hex(0xa59d8b)
    } else if (column + row).is_multiple_of(2) {
        Color::hex(0xc9c1ad)
    } else {
        Color::hex(0xbab19b)
    }
}

/// One side of a crate: boards in a frame, with a brace across.
fn boards(x: u32, y: u32) -> Color {
    const SIZE: u32 = 64;
    let edge = x.min(y).min(SIZE - 1 - x).min(SIZE - 1 - y);
    let brace = (x as f32 - y as f32).abs();
    let wood = Color::hex(0xc08a52);
    // The grain runs along the boards.
    let grain = ((x as f32 * 0.35).sin() + (y as f32 * 1.9 + x as f32 * 0.08).sin()) * 0.025;
    match edge {
        0 => wood.darkened(0.45),
        1..=7 => wood.lightened(0.1 + grain),
        8 => wood.darkened(0.45),
        _ if brace < 5.5 => wood.lightened(0.05 + grain),
        _ if brace < 6.5 => wood.darkened(0.4),
        _ if y % 12 == 2 => wood.darkened(0.35),
        _ => wood.darkened(0.14 - grain),
    }
}

fn matte(color: u32) -> StandardMaterial3D {
    StandardMaterial3D {
        albedo_color: Color::hex(color),
        ..Default::default()
    }
}

/// A pyramid with a square base, made triangle by triangle. Each side has
/// vertices of its own, so that its edges are sharp.
fn pyramid(material: Material3DId) -> ArrayMesh {
    let top = vec3(0.0, 0.95, 0.0);
    let base = [
        vec3(-0.5, 0.0, 0.5),
        vec3(0.5, 0.0, 0.5),
        vec3(0.5, 0.0, -0.5),
        vec3(-0.5, 0.0, -0.5),
    ];
    let mut surface = MeshSurface {
        material,
        ..Default::default()
    };
    for i in 0..4 {
        // Clockwise, seen from outside.
        let side = [base[i], top, base[(i + 1) % 4]];
        surface.vertices.extend(side);
        let foot = Color::hex(0xd1495b);
        let colors = [foot, Color::hex(0xffd97a), foot];
        surface.colors.extend(colors);
    }
    // Without normals they are made from the triangles.
    ArrayMesh::new(vec![surface])
}

/// Where a label in 2D has its place in the world.
fn mark(name: &str, at: Vec3) -> Node {
    Node::node3d(name).with_position_3d(at).with_group("mark")
}

/// The place in the circle that `turns` leads to, 0 at the front.
fn around(turns: f32, radius: f32) -> Vec3 {
    let (sin, cos) = (turns * TAU).sin_cos();
    vec3(sin, 0.0, cos) * radius
}

/// All that is 3D and does not turn, except for the lights.
fn stage(tree: &mut SceneTree) -> (Node, Material3DId) {
    let mut stage = Node::node3d("Stage");

    // The floor, and a wider step below it.
    let texture = picture(tree, 64, tiles);
    // A shallow groove follows each joint between tiles.
    let mut relief = rge::rge_core::Image {
        width: 64,
        height: 64,
        rgba: Vec::new(),
    };
    let edge = |x: u32| (x % 32).min(32 - x % 32);
    for y in 0..64 {
        for x in 0..64 {
            let h = [0, 96, 192, 240, 255][edge(x).min(edge(y)).min(4) as usize];
            relief.rgba.extend([h, h, h, 255]);
        }
    }
    relief.bump_map_to_normal_map(1.9);
    let normal_texture = tree.textures.create_linear(64, 64, relief.rgba, false);
    // The round end of a cylinder has a circle of the picture with a radius of
    // a quarter: so many times two tiles across.
    let floor = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: texture,
        normal_enabled: true,
        normal_texture,
        uv1_scale: vec3(FLOOR_RADIUS * 2.0, FLOOR_RADIUS * 2.0, 1.0),
        ..Default::default()
    });
    let stone = tree.materials_3d.add(matte(0x8d8472));
    for (name, radius, height, y, material) in [
        ("Floor", FLOOR_RADIUS, 0.1, -0.05, floor),
        ("Rim", FLOOR_RADIUS + 0.12, 0.3, -0.18, stone),
        ("Foot", FLOOR_RADIUS + 0.5, 0.25, -0.44, stone),
    ] {
        let mesh = tree.meshes.add(CylinderMesh {
            top_radius: radius,
            bottom_radius: radius,
            height,
            radial_segments: 96,
            rings: 0,
            material,
            ..Default::default()
        });
        stage = stage.with_child(Node::mesh_instance_3d(name, mesh).with_position_3d(Vec3::Y * y));
    }

    // Colors to choose from, each a material that any mesh can use.
    let red = tree.materials_3d.add(matte(0xe76f51));
    let brass = tree.materials_3d.add(StandardMaterial3D {
        metallic: 1.0,
        roughness: 0.32,
        ..matte(0xeab64c)
    });
    let green = tree.materials_3d.add(matte(0x2f9e8f));
    let blue = tree.materials_3d.add(StandardMaterial3D {
        roughness: 0.38,
        ..matte(0x3368b2)
    });
    let vertex_colors = tree.materials_3d.add(StandardMaterial3D {
        vertex_color_use_as_albedo: true,
        ..Default::default()
    });
    let glass = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::hex(0x7fc4e8).with_alpha(0.45),
        transparency: Transparency::Alpha,
        roughness: 0.25,
        // Seen from both sides.
        cull_mode: CullMode3D::Disabled,
        ..Default::default()
    });

    let cube = tree.meshes.add(BoxMesh {
        size: Vec3::splat(0.8),
        material: red,
        ..Default::default()
    });
    let sphere = tree.meshes.add(SphereMesh {
        radius: 0.48,
        height: 0.96,
        material: brass,
        ..Default::default()
    });
    let cylinder = tree.meshes.add(CylinderMesh {
        top_radius: 0.36,
        bottom_radius: 0.36,
        height: 0.95,
        material: green,
        ..Default::default()
    });
    let capsule = tree.meshes.add(CapsuleMesh {
        radius: 0.3,
        height: 1.2,
        material: blue,
        ..Default::default()
    });
    let pane = tree.meshes.add(PlaneMesh {
        size: vec2(1.0, 1.15),
        orientation: PlaneOrientation::FaceZ,
        material: glass,
        ..Default::default()
    });
    let pyramid = tree.meshes.add(pyramid(vertex_colors));

    // One mesh for all stands: it is on the GPU once.
    let stand = tree.materials_3d.add(matte(0xece6da));
    let stand = tree.meshes.add(BoxMesh {
        size: vec3(1.15, STAND_HEIGHT, 1.15),
        material: stand,
        ..Default::default()
    });
    for (i, (name, mesh, half_height, turned)) in [
        ("BoxMesh", cube, 0.4, -12.0),
        ("SphereMesh", sphere, 0.48, 0.0),
        ("CylinderMesh", cylinder, 0.475, 0.0),
        ("PlaneMesh of glass", pane, 0.6, 0.0),
        ("CapsuleMesh", capsule, 0.6, 0.0),
        ("ArrayMesh from code", pyramid, 0.0, 20.0),
    ]
    .into_iter()
    .enumerate()
    {
        let turns = i as f32 / 6.0;
        let height = if half_height > 0.0 {
            2.0 * half_height
        } else {
            0.95
        };
        let place = Node::node3d(format!("Place{i}"))
            .with_position_3d(around(turns, STANDS))
            .with_rotation_degrees_3d(vec3(0.0, turns * 360.0, 0.0))
            .with_children([
                Node::mesh_instance_3d("Stand", stand)
                    .with_position_3d(Vec3::Y * (STAND_HEIGHT / 2.0)),
                Node::mesh_instance_3d("Shown", mesh)
                    .with_position_3d(Vec3::Y * (STAND_HEIGHT + half_height))
                    .with_rotation_degrees_3d(vec3(0.0, turned, 0.0)),
                mark(name, Vec3::Y * (STAND_HEIGHT + height + 0.35)),
            ]);
        stage = stage.with_child(place);
    }
    // A frame around the pane: one box, four times, in other sizes.
    let bar = tree.materials_3d.add(matte(0x4a5260));
    let bar = tree.meshes.add(BoxMesh {
        material: bar,
        ..Default::default()
    });
    let frame = Node::node3d("Frame")
        .with_position_3d(around(0.5, STANDS) + Vec3::Y * (STAND_HEIGHT + 0.6))
        .with_children(
            [
                ("Left", vec2(-0.5, 0.0), vec2(0.06, 1.21)),
                ("Right", vec2(0.5, 0.0), vec2(0.06, 1.21)),
                ("Top", vec2(0.0, 0.575), vec2(1.0, 0.06)),
                ("Bottom", vec2(0.0, -0.575), vec2(1.0, 0.06)),
            ]
            .map(|(name, at, size)| {
                Node::mesh_instance_3d(name, bar)
                    .with_position_3d(at.extend(0.0))
                    .with_scale_3d(size.extend(0.06))
            }),
        );
    stage = stage.with_child(frame);

    // Trees between the stands.
    let leaves = tree.materials_3d.add(matte(0x5d9b5b));
    let bark = tree.materials_3d.add(matte(0x7d5a3f));
    let cone = tree.meshes.add(CylinderMesh {
        top_radius: 0.0,
        bottom_radius: 0.36,
        height: 0.8,
        material: leaves,
        ..Default::default()
    });
    let trunk = tree.meshes.add(CylinderMesh {
        top_radius: 0.07,
        bottom_radius: 0.09,
        height: 0.4,
        radial_segments: 16,
        material: bark,
        ..Default::default()
    });
    for i in 0..6 {
        // No two have the same size.
        let size = [1.1, 0.85, 1.25, 0.95, 1.15, 0.8][i];
        let at = around((i as f32 + 0.5) / 6.0, 4.4);
        let tree = Node::node3d(format!("Tree{i}"))
            .with_position_3d(at)
            .with_scale_3d(Vec3::splat(size))
            .with_children([
                Node::mesh_instance_3d("Trunk", trunk).with_position_3d(Vec3::Y * 0.2),
                Node::mesh_instance_3d("Low", cone).with_position_3d(Vec3::Y * 0.75),
                Node::mesh_instance_3d("High", cone)
                    .with_position_3d(Vec3::Y * 1.2)
                    .with_scale_3d(vec3(0.72, 0.85, 0.72)),
            ]);
        stage = stage.with_child(tree);
    }
    (stage, floor)
}

/// A post with a lamp, around which a crate turns, and another one that hangs
/// from it: a child goes wherever its parent goes.
fn crane(tree: &mut SceneTree) -> Node {
    let texture = picture(tree, 64, boards);
    let wood = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: texture,
        // A box has room for six pictures, in two rows. So each side shows all
        // of this one.
        uv1_scale: vec3(3.0, 2.0, 1.0),
        ..Default::default()
    });
    let iron = tree.materials_3d.add(StandardMaterial3D {
        metallic: 1.0,
        roughness: 0.55,
        ..matte(0x8894a0)
    });
    // Emission lights the bulb itself. The omni light around it lights the stage.
    let light = tree.materials_3d.add(StandardMaterial3D {
        emission_enabled: true,
        emission: Color::hex(0xffce76),
        emission_energy_multiplier: 1.25,
        ..matte(0x604530)
    });
    let warm = OmniLight3D {
        shadow_enabled: true,
        light_color: Color::hex(0xffac54),
        light_energy: 2.0,
        omni_range: 5.5,
        ..Default::default()
    };
    // On the other end of the turning arm, directed down and out.
    let spot = SpotLight3D {
        shadow_enabled: true,
        light_color: Color::hex(0x53caff),
        light_energy: 5.0,
        spot_angle: 21.0,
        spot_angle_attenuation: 0.5,
        ..Default::default()
    };
    let crate_mesh = tree.meshes.add(BoxMesh {
        size: Vec3::splat(0.9),
        material: wood,
        ..Default::default()
    });
    let rod = |tree: &mut SceneTree, radius, height| {
        tree.meshes.add(CylinderMesh {
            top_radius: radius,
            bottom_radius: radius,
            height,
            radial_segments: 24,
            material: iron,
            ..Default::default()
        })
    };
    let post = rod(tree, 0.07, 2.7);
    let arm = rod(tree, 0.045, 1.6);
    let rope = rod(tree, 0.018, 0.7);
    let lamp = tree.meshes.add(SphereMesh {
        radius: 0.24,
        height: 0.48,
        material: light,
        ..Default::default()
    });
    Node::node3d("Crane").with_children([
        Node::mesh_instance_3d("Post", post).with_position_3d(Vec3::Y * 1.35),
        Node::omni_light_3d("Lamp", warm)
            .with_position_3d(Vec3::Y * 2.88)
            .with_child(Node::mesh_instance_3d("Bulb", lamp)),
        Node::spot_light_3d("Spot", spot)
            .with_position_3d(vec3(-0.2, 2.65, 0.0))
            .with_rotation_degrees_3d(vec3(-40.0, 90.0, 0.0)),
        mark("OmniLight3D", Vec3::Y * 3.4),
        Node::mesh_instance_3d("Crate", crate_mesh).with_position_3d(Vec3::Y * 1.75),
        Node::mesh_instance_3d("Arm", arm)
            .with_position_3d(vec3(0.8, 1.9, 0.0))
            .with_rotation_degrees_3d(vec3(0.0, 0.0, 90.0)),
        Node::node3d("Hook")
            .with_position_3d(vec3(1.55, 1.9, 0.0))
            .with_children([
                Node::mesh_instance_3d("Rope", rope).with_position_3d(Vec3::Y * -0.35),
                // The same mesh, smaller.
                Node::mesh_instance_3d("Crate", crate_mesh)
                    .with_position_3d(Vec3::Y * -0.9)
                    .with_scale_3d(Vec3::splat(0.5)),
                mark("Child of the crate", Vec3::Y * 0.3),
            ]),
    ])
}

/// A label for each mark, with a dark copy behind it that keeps it readable.
fn label(name: &str) -> Node {
    let text = |node: &str, offset: Vec2, color| {
        Node::label(node, name, 17.0, color)
            .with_align(HAlign::Center)
            .with_position(offset + vec2(0.0, -10.0))
    };
    Node::node2d(name).with_children([
        text("Back", vec2(1.0, 1.0), Color::hex(0x202838)),
        text("Front", Vec2::ZERO, Color::WHITE),
    ])
}

fn hud() -> Node {
    let button = |name: &str, text: &str, x: f32| {
        Node::button(name, text, vec2(128.0, 40.0))
            .with_anchor(vec2(0.5, 1.0))
            .with_position(vec2(x, -BAR + 12.0))
    };
    let dim = Color::hex(0x9aa7c7);
    Node::canvas_layer("Hud", 2).with_children([
        Node::rect(
            "Bar",
            vec2(8000.0, BAR),
            Color::hex(0x141a2c).with_alpha(0.85),
        )
        .with_anchor(vec2(0.0, 1.0))
        .with_position(vec2(-2000.0, -BAR)),
        Node::label("Title", "Meshes in 3D", 20.0, Color::hex(0xffd166))
            .with_anchor(vec2(0.0, 1.0))
            .with_position(vec2(20.0, -BAR + 8.0)),
        Node::label("Calls", "", 15.0, dim)
            .with_anchor(vec2(0.0, 1.0))
            .with_position(vec2(20.0, -BAR + 35.0)),
        button("move_sun", "Sun (Q/E)", -404.0),
        button("unshaded", "Unshaded (U)", -268.0),
        button("orthogonal", "Ortho (O)", -132.0),
        button("msaa", "MSAA 4x (M)", 4.0),
        button("shadows", "Shadows (H)", 140.0),
        button("normals", "Relief (N)", 276.0),
        Node::label("Help", "drag or arrows: look around", 15.0, dim)
            .with_align(HAlign::Right)
            .with_anchor(vec2(1.0, 1.0))
            .with_position(vec2(-20.0, -BAR + 13.0)),
        Node::label("Help2", "wheel or W/S: distance", 15.0, dim)
            .with_align(HAlign::Right)
            .with_anchor(vec2(1.0, 1.0))
            .with_position(vec2(-20.0, -BAR + 35.0)),
    ])
}

fn config() -> AppConfig {
    AppConfig::new("RGE Meshes")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H))
}

fn setup(tree: &mut SceneTree) {
    for (action, keys) in [
        ("left", &[Key::Left, Key::A][..]),
        ("right", &[Key::Right, Key::D]),
        ("up", &[Key::Up]),
        ("down", &[Key::Down]),
        ("nearer", &[Key::W]),
        ("farther", &[Key::S]),
        ("sun_back", &[Key::Q]),
        ("sun_on", &[Key::E]),
        ("unshaded", &[Key::U]),
        ("orthogonal", &[Key::O]),
        ("msaa", &[Key::M]),
        ("shadows", &[Key::H]),
        ("normals", &[Key::N]),
    ] {
        tree.input.add_action(action, keys.iter().copied());
    }

    // `Stage` places the camera and the sun, and gives the light its colors.
    let camera = Camera3D {
        fov: FOV,
        near: 0.1,
        far: 200.0,
        ..Default::default()
    };
    let environment = Environment {
        background_mode: BackgroundMode::Color,
        ambient_light_source: AmbientLightSource::Color,
        ..Default::default()
    };
    let (stage, floor) = stage(tree);
    let crane = crane(tree);
    let labels = [
        "BoxMesh",
        "SphereMesh",
        "CylinderMesh",
        "PlaneMesh of glass",
        "CapsuleMesh",
        "ArrayMesh from code",
        "OmniLight3D",
        "Child of the crate",
    ];
    let root = tree.root();
    tree.add_child(
        root,
        Node::node("Meshes")
            .with_script(Stage::new(floor))
            .with_children([
                Node::camera_3d("Camera", camera),
                Node::directional_light_3d(
                    "Sun",
                    DirectionalLight3D {
                        shadow_enabled: true,
                        directional_shadow_max_distance: 30.0,
                        ..Default::default()
                    },
                ),
                Node::world_environment("World", environment),
                stage,
                crane,
                Node::canvas_layer("Labels", 1).with_children(labels.map(label)),
                hud(),
            ]),
    );
}

fn main() {
    if let Err(e) = rge::run(config(), setup) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

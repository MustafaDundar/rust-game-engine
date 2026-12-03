//! Lights — 2D lighting with normal maps, like Godot's: a brick wall, metal
//! shields and wooden crates whose normal maps (made from height maps with
//! `Image::bump_map_to_normal_map`) catch the light; a torch (`PointLight2D`
//! with a height) that follows the mouse; and a low sun (`DirectionalLight2D`)
//! whose shadows stretch away from the crates. Everything is generated in
//! code, no image files.
//!
//! Run with: `cargo run --example lights`
//! Controls: mouse: torch · wheel or W/S: torch height · Q/E: turn the sun ·
//! 1: sun on/off · 2: torch on/off · N: normal maps on/off · Esc: quit

use rge::prelude::*;
use rge::rge_core::{CullMode, Image, ShadowFilter};

const W: f32 = 1280.0;
const H: f32 = 720.0;
const FLOOR_Y: f32 = 600.0;

/// A height map drawn by `f(x, y) -> 0..1`, as an image (height in red).
fn height_map(size: u32, f: impl Fn(f32, f32) -> f32) -> Image {
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let h = (f(x as f32 + 0.5, y as f32 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
            rgba.extend_from_slice(&[h, h, h, 255]);
        }
    }
    Image {
        width: size,
        height: size,
        rgba,
    }
}

/// A cheap repeatable noise in 0..1.
fn noise(x: f32, y: f32) -> f32 {
    let n = ((x * 12.9898 + y * 78.233).sin() * 43758.547).fract();
    n.abs()
}

/// Rounded steps up from the edge of a box `size` wide, `bevel` pixels deep.
fn bevel(d: f32, bevel: f32) -> f32 {
    (d / bevel).clamp(0.0, 1.0).powf(0.6)
}

/// Bricks: 4 rows of 2 per 128 px tile, with mortar between them.
fn brick_height(x: f32, y: f32) -> f32 {
    let row = (y / 32.0).floor();
    let bx = (x + if row as i32 % 2 == 1 { 32.0 } else { 0.0 }).rem_euclid(64.0);
    let by = y.rem_euclid(32.0);
    let edge = bx.min(64.0 - bx).min(by).min(32.0 - by) - 2.0;
    if edge <= 0.0 {
        return 0.15 + noise(x, y) * 0.05;
    }
    0.55 * bevel(edge, 5.0) + 0.25 + noise(x.floor() * 0.3, y.floor() * 0.3) * 0.12
}

fn brick_color(x: f32, y: f32) -> [u8; 4] {
    let h = brick_height(x, y);
    if h < 0.25 {
        return [92, 86, 80, 255];
    }
    let row = (y / 32.0).floor();
    let col = ((x + row * 32.0) / 64.0).floor();
    let tint = noise(col, row) * 30.0;
    [
        (150.0 + tint) as u8,
        (72.0 + tint * 0.4) as u8,
        (56.0 + tint * 0.3) as u8,
        255,
    ]
}

/// A round shield: a dome with a rim and rivets.
fn shield_height(x: f32, y: f32) -> f32 {
    let p = vec2(x, y) - Vec2::splat(64.0);
    let r = p.length();
    if r > 60.0 {
        return 0.0;
    }
    let dome = (1.0 - (r / 60.0).powi(2)).sqrt() * 0.6;
    let rim = if r > 50.0 { 0.25 } else { 0.0 };
    let rivet = (0..8)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / 8.0;
            let c = vec2(a.cos(), a.sin()) * 55.0;
            (1.0 - p.distance(c) / 3.5).max(0.0)
        })
        .fold(0.0, f32::max);
    let boss = (1.0 - r / 14.0).max(0.0) * 0.4;
    (dome + rim + rivet * 0.35 + boss).min(1.0)
}

fn shield_color(x: f32, y: f32) -> [u8; 4] {
    let r = (vec2(x, y) - Vec2::splat(64.0)).length();
    if r > 60.0 {
        [0, 0, 0, 0]
    } else if r > 50.0 {
        [184, 150, 90, 255]
    } else {
        [150, 160, 172, 255]
    }
}

/// A crate: planks with gaps, and a frame.
fn crate_height(x: f32, y: f32) -> f32 {
    let frame = x.min(64.0 - x).min(y).min(64.0 - y);
    if frame < 7.0 {
        return 0.7 + bevel(frame, 3.0) * 0.2;
    }
    let plank = (y - 7.0).rem_euclid(12.5);
    if plank < 1.5 {
        return 0.1;
    }
    0.4 + bevel(plank.min(12.5 - plank), 2.0) * 0.15 + noise(x * 0.2, y.floor()) * 0.05
}

fn crate_color(x: f32, y: f32) -> [u8; 4] {
    let h = crate_height(x, y);
    if h < 0.2 {
        [60, 40, 25, 255]
    } else if h > 0.65 {
        [150, 105, 60, 255]
    } else {
        [176, 128, 78, 255]
    }
}

/// A texture and its normal map, from a color and a height function.
fn make(
    tree: &mut SceneTree,
    size: u32,
    color: impl Fn(f32, f32) -> [u8; 4],
    height: impl Fn(f32, f32) -> f32,
    bump: f32,
) -> (TextureId, TextureId) {
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            rgba.extend_from_slice(&color(x as f32 + 0.5, y as f32 + 0.5));
        }
    }
    let texture = tree.textures.create_rgba(size, size, rgba, false);
    let mut normals = height_map(size, height);
    normals.bump_map_to_normal_map(bump);
    let normal = tree.textures.create_rgba(size, size, normals.rgba, false);
    tree.textures.set_normal_map(texture, Some(normal));
    (texture, normal)
}

struct Scene {
    /// Texture and normal map pairs, to switch normal maps off and on.
    maps: Vec<(TextureId, TextureId)>,
    normals: bool,
    height: f32,
}

impl Script for Scene {
    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        let input = ctx.input();
        let wheel = input.wheel_delta().y;
        let up = input.is_key_pressed(Key::W) as i32 - input.is_key_pressed(Key::S) as i32;
        let turn = input.is_key_pressed(Key::E) as i32 - input.is_key_pressed(Key::Q) as i32;
        let (sun, torch, normals) = (
            input.is_key_just_pressed(Key::Num1),
            input.is_key_just_pressed(Key::Num2),
            input.is_key_just_pressed(Key::N),
        );
        if input.is_key_just_pressed(Key::Escape) {
            ctx.tree.quit();
        }
        self.height = (self.height + wheel * 10.0 + up as f32 * 120.0 * delta).clamp(0.0, 400.0);
        let mouse = ctx.tree.global_mouse_position();
        if let Some(t) = ctx.get_node("Torch") {
            ctx.tree.node_mut(t).unwrap().transform.position = mouse;
            let flicker = 1.0 + (ctx.tree.time() as f32 * 23.0).sin() * 0.03;
            let l = ctx.tree.point_light_mut(t).unwrap();
            l.height = self.height;
            l.energy = 1.4 * flicker;
            if torch {
                l.enabled = !l.enabled;
            }
        }
        if let Some(s) = ctx.get_node("Sun") {
            ctx.tree.node_mut(s).unwrap().transform.rotation += turn as f32 * 0.8 * delta;
            if sun {
                let l = ctx.tree.directional_light_mut(s).unwrap();
                l.enabled = !l.enabled;
            }
        }
        if normals {
            self.normals = !self.normals;
            for &(texture, normal) in &self.maps {
                let n = self.normals.then_some(normal);
                ctx.tree.textures.set_normal_map(texture, n);
            }
        }
        // Spin the middle shield; normals turn with it.
        if let Some(s) = ctx.get_node("Shields/Spinning") {
            ctx.tree.node_mut(s).unwrap().transform.rotation += 0.5 * delta;
        }
        let sun = ctx.get_node("Sun");
        let sun_deg = sun.map_or(0.0, |s| {
            ctx.tree.node(s).unwrap().transform.rotation.to_degrees()
        });
        let sun_on = sun
            .and_then(|s| ctx.tree.directional_light(s))
            .is_some_and(|l| l.enabled);
        ctx.set_text(
            "../Hud/Info",
            format!(
                "torch height: {:.0} px (wheel / W S)   sun: {} {:.0}° (Q E)   normal maps: {} (N)",
                self.height,
                if sun_on { "on" } else { "off" },
                sun_deg,
                if self.normals { "on" } else { "off" },
            ),
        );
    }
}

fn main() {
    let config = AppConfig::new("RGE Lights")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x101018);
        let bricks = make(tree, 128, brick_color, brick_height, 6.0);
        let shield = make(tree, 128, shield_color, shield_height, 10.0);
        let crate_tex = make(tree, 64, crate_color, crate_height, 6.0);

        let crate_node = |name: &str, x: f32, s: f32| {
            let half = 32.0 * s;
            Node::sprite(name, crate_tex.0, Vec2::splat(64.0 * s))
                .with_position(vec2(x, FLOOR_Y - half))
                .with_child(
                    Node::light_occluder(
                        "Occluder",
                        vec![
                            vec2(-half, -half),
                            vec2(half, -half),
                            vec2(half, half),
                            vec2(-half, half),
                        ],
                    )
                    // Listed clockwise: the crate itself stays lit, its
                    // shadow starts behind it.
                    .with_occluder(|o| o.cull_mode = CullMode::CounterClockwise),
                )
        };
        let shields = Node::node2d("Shields").with_children([
            Node::sprite("Left", shield.0, Vec2::splat(128.0)).with_position(vec2(330.0, 250.0)),
            Node::sprite("Spinning", shield.0, Vec2::splat(160.0))
                .with_position(vec2(640.0, 230.0)),
            // Mirrored: its normals mirror too.
            Node::sprite("Right", shield.0, Vec2::splat(128.0))
                .with_position(vec2(950.0, 250.0))
                .with_scale(vec2(-1.0, 1.0)),
        ]);

        let root = tree.root();
        tree.add_child(
            root,
            Node::node2d("World")
                .with_script(Scene {
                    maps: vec![bricks, shield, crate_tex],
                    normals: true,
                    height: 90.0,
                })
                .with_children([
                    Node::canvas_modulate("Night", Color::rgb(0.16, 0.17, 0.24)),
                    // A wall of bricks: one sprite, its texture repeated.
                    Node::sprite("Wall", bricks.0, vec2(W, FLOOR_Y))
                        .with_uv_rect([0.0, 0.0, W / 128.0, FLOOR_Y / 128.0])
                        .with_position(vec2(W * 0.5, FLOOR_Y * 0.5)),
                    Node::rect("Floor", vec2(W, H - FLOOR_Y), Color::hex(0x3a3530))
                        .with_position(vec2(0.0, FLOOR_Y)),
                    shields,
                    crate_node("Crate1", 260.0, 1.0),
                    crate_node("Crate2", 520.0, 1.5),
                    crate_node("Crate3", 900.0, 1.2),
                    crate_node("Crate4", 980.0, 0.8),
                    // A low winter sun from the upper left, casting long shadows.
                    Node::directional_light("Sun", Color::hex(0xbcd4ff), 0.55)
                        .with_rotation(-0.55)
                        .with_directional_light(|l| {
                            l.height = 0.35;
                            l.shadow_enabled = true;
                            l.shadow_color = Color::rgba(0.0, 0.0, 0.0, 0.85);
                            l.shadow_filter = ShadowFilter::Pcf5;
                            l.max_distance = 900.0;
                        }),
                    Node::point_light("Torch", 420.0, Color::hex(0xffb36b)).with_light(|l| {
                        l.height = 90.0;
                        l.shadow_enabled = true;
                        l.shadow_filter = ShadowFilter::Pcf13;
                        l.shadow_color = Color::rgba(0.0, 0.0, 0.0, 0.9);
                    }),
                ]),
        );
        tree.add_child(
            root,
            Node::canvas_layer("Hud", 1).with_children([
                Node::label(
                    "Help",
                    "mouse: torch · wheel / W S: torch height · Q E: turn the sun · 1: sun · 2: torch · N: normal maps",
                    16.0,
                    Color::hex(0xe0e1dd),
                )
                .with_position(vec2(16.0, 12.0)),
                Node::label("Info", "", 16.0, Color::hex(0xf4a261)).with_position(vec2(16.0, 36.0)),
            ]),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

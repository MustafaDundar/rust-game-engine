//! Shaders — Godot-style materials: custom fragment shaders (hit flash,
//! outline, dissolve, wave, grayscale, hue shift) with uniforms set from a
//! script, additive blending, and an unshaded sprite that stays bright when
//! the lights go out.
//!
//! The shaders are WGSL files in `examples/shaders/`.
//!
//! Run with: `cargo run --example shaders`
//! Controls: click a slime to flash it · Space: dissolve · L: lights out · Esc: quit

use rge::prelude::*;
use rge::rge_core::{BlendMode, LightMode, Material, MaterialId};

const W: f32 = 960.0;
const H: f32 = 540.0;

fn shader_path(name: &str) -> String {
    format!(
        "{}/examples/shaders/{name}.wgsl",
        env!("CARGO_MANIFEST_DIR")
    )
}

/// A 32x32 pixel-art slime, made in code.
fn slime_texture(tree: &mut SceneTree) -> TextureId {
    let (w, h) = (32u32, 32u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 - 15.5, y as f32 - 18.0);
            // A blob: round top, flat bottom.
            let inside = fy < 10.0 && (fx * fx) / 196.0 + (fy * fy) / 144.0 < 1.0;
            if !inside {
                continue;
            }
            let shade = if fy < -6.0 && fx < -2.0 { 40 } else { 0 };
            let mut c = [80 + shade, 200 + shade / 2, 90 + shade, 255];
            let eye = |ex: f32| (fx - ex).powi(2) + (fy + 1.0).powi(2) < 5.0;
            if eye(-5.0) || eye(5.0) {
                c = [25, 35, 60, 255];
            }
            if fy > 7.0 {
                c = [50, 140, 60, 255];
            }
            let i = ((y * w + x) * 4) as usize;
            px[i..i + 4].copy_from_slice(&c.map(|v: i32| v.clamp(0, 255) as u8));
        }
    }
    tree.textures.create_rgba(w, h, px, true)
}

struct Gallery {
    flash: Vec<(NodeId, MaterialId, f32)>,
    dissolve: MaterialId,
    dissolving: Option<f32>,
}

impl Script for Gallery {
    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        let input = ctx.input();
        let click = input.is_mouse_button_just_pressed(MouseButton::Left);
        let space = input.is_action_just_pressed("ui_accept");
        let lights = input.is_key_just_pressed(Key::L);
        if input.is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
        let mouse = ctx.tree.global_mouse_position();
        // Clicked slimes flash white and fade back.
        for (id, mat, t) in &mut self.flash {
            let at = ctx.tree.global_transform(*id).translation;
            if click && mouse.distance(at) < 48.0 {
                *t = 1.0;
            }
            *t = (*t - delta * 3.0).max(0.0);
            ctx.tree.materials.set_shader_parameter(*mat, "flash", *t);
        }
        // Space dissolves the slime and brings it back.
        if space && self.dissolving.is_none() {
            self.dissolving = Some(0.0);
        }
        if let Some(t) = &mut self.dissolving {
            *t += delta;
            let p = if *t < 1.5 {
                *t / 1.5
            } else {
                (3.0 - *t).max(0.0) / 1.5
            };
            ctx.tree
                .materials
                .set_shader_parameter(self.dissolve, "progress", p * 1.05);
            if *t >= 3.0 {
                self.dissolving = None;
            }
        }
        if lights && let Some(night) = ctx.get_node("../Night") {
            let n = ctx.tree.node_mut(night).unwrap();
            n.visible = !n.visible;
        }
    }
}

fn main() {
    #[cfg(target_arch = "wasm32")]
    rge::embed_files!(
        "examples/shaders/flash.wgsl",
        "examples/shaders/outline.wgsl",
        "examples/shaders/dissolve.wgsl",
        "examples/shaders/wave.wgsl",
        "examples/shaders/grayscale.wgsl",
        "examples/shaders/hue.wgsl",
    );
    let config = AppConfig::new("RGE Shaders")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x1f2a3a);
        let slime = slime_texture(tree);
        let mut shader = |name: &str| {
            let id = tree
                .materials
                .load_shader(shader_path(name))
                .unwrap_or_else(|e| panic!("{e}"));
            tree.materials.add(Material::shader(id))
        };
        let flash = [shader("flash"), shader("flash")];
        let outline = shader("outline");
        let dissolve = shader("dissolve");
        let wave = shader("wave");
        let gray = shader("grayscale");
        let hue = shader("hue");
        let glow = tree
            .materials
            .add(Material::canvas_item(BlendMode::Add, LightMode::Unshaded));
        let unshaded = tree
            .materials
            .add(Material::canvas_item(BlendMode::Mix, LightMode::Unshaded));
        tree.materials
            .set_shader_parameter(flash[1], "flash_color", Color::hex(0xff4d4d));
        tree.materials.set_shader_parameter(outline, "width", 1.0);

        // Cards: (title, material, x, y).
        let cards = [
            ("Hit flash (click)", flash[0], 0, 0),
            ("Red flash (click)", flash[1], 1, 0),
            ("Outline", outline, 2, 0),
            ("Dissolve (Space)", dissolve, 3, 0),
            ("Wave", wave, 0, 1),
            ("Grayscale", gray, 1, 1),
            ("Hue shift", hue, 2, 1),
            ("Unshaded (press L)", unshaded, 3, 1),
        ];
        let root = tree.root();
        let mut flashing = Vec::new();
        for (title, material, cx, cy) in cards {
            let at = vec2(150.0 + cx as f32 * 220.0, 150.0 + cy as f32 * 210.0);
            let id = tree.add_child(
                root,
                Node::sprite(title, slime, vec2(96.0, 96.0))
                    .with_position(at)
                    .with_material(material),
            );
            if flash.contains(&material) {
                flashing.push((id, material, 0.0));
            }
            tree.add_child(
                root,
                Node::label(format!("{title} label"), title, 18.0, Color::hex(0xc9d6df))
                    .with_align(HAlign::Center)
                    .with_position(at + vec2(0.0, 60.0)),
            );
        }
        // Additive glows: where they overlap they add up to white.
        for (i, c) in [0xff4040, 0x40ff40, 0x4060ff].into_iter().enumerate() {
            let a = i as f32 * std::f32::consts::TAU / 3.0;
            tree.add_child(
                root,
                Node::circle(format!("Glow{i}"), 34.0, Color::hex(c).with_alpha(0.8))
                    .with_position(vec2(W - 70.0, 60.0) + Vec2::from_angle(a) * 18.0)
                    .with_material(glow),
            );
        }
        tree.add_child(
            root,
            Node::label("GlowLabel", "Add blend", 16.0, Color::hex(0xc9d6df))
                .with_align(HAlign::Center)
                .with_position(vec2(W - 70.0, 110.0)),
        );
        // Night: everything but the unshaded slime goes dark (L toggles it).
        tree.add_child(
            root,
            Node::canvas_modulate("Night", Color::hex(0x202536)).with_visible(false),
        );
        tree.add_child(
            root,
            Node::node("Gallery").with_script(Gallery {
                flash: flashing,
                dissolve,
                dissolving: None,
            }),
        );
        tree.add_child(
            root,
            Node::canvas_layer("Hud", 1).with_child(
                Node::label(
                    "Help",
                    "Click a slime to flash it · Space: dissolve · L: lights out",
                    18.0,
                    Color::WHITE,
                )
                .with_anchor(vec2(0.5, 1.0))
                .with_align(HAlign::Center)
                .with_position(vec2(0.0, -34.0)),
            ),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

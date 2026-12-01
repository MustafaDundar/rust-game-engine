//! Stretch — one low-resolution design (320×180) shown in any window size, like
//! Godot's *Display → Window → Stretch* settings and its "Multiple Resolutions" demo.
//!
//! Run with: `cargo run --example stretch`, then resize the window.
//! Controls: 1 stretch mode · 2 aspect · 3 integer scaling · Q/E scale factor ·
//! arrows/WASD move · the cross follows the mouse · Esc quit.

use rge::prelude::*;

const BASE: Vec2 = Vec2::new(320.0, 180.0);

const MODES: [StretchMode; 3] = [
    StretchMode::Disabled,
    StretchMode::CanvasItems,
    StretchMode::Viewport,
];
const ASPECTS: [StretchAspect; 5] = [
    StretchAspect::Keep,
    StretchAspect::Expand,
    StretchAspect::KeepWidth,
    StretchAspect::KeepHeight,
    StretchAspect::Ignore,
];

/// A 12×12 pixel-art character, drawn in code.
fn hero() -> (u32, u32, Vec<u8>) {
    const ART: [&str; 12] = [
        "...######...",
        "..#oooooo#..",
        ".#oooooooo#.",
        "#oo#oooo#oo#",
        "#oo#oooo#oo#",
        "#oooooooooo#",
        "#oo#oooo#oo#",
        "#ooo####ooo#",
        ".#oooooooo#.",
        "..#oooooo#..",
        "..##....##..",
        ".###....###.",
    ];
    let mut rgba = Vec::with_capacity(12 * 12 * 4);
    for row in ART {
        for c in row.chars() {
            rgba.extend_from_slice(match c {
                '#' => &[0x2b, 0x1d, 0x3a, 0xff],
                'o' => &[0xff, 0xb3, 0x47, 0xff],
                _ => &[0, 0, 0, 0],
            });
        }
    }
    (12, 12, rgba)
}

struct Demo {
    mode: usize,
    aspect: usize,
    factor: f32,
}

impl Demo {
    fn content_scale(&self) -> ContentScale {
        ContentScale {
            mode: MODES[self.mode],
            aspect: ASPECTS[self.aspect],
            base_size: BASE,
            factor: self.factor,
            scale_mode: ScaleMode::Integer,
        }
    }
}

impl Script for Demo {
    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        let input = ctx.input();
        let next_mode = input.is_key_just_pressed(Key::Num1);
        let next_aspect = input.is_key_just_pressed(Key::Num2);
        let toggle_integer = input.is_key_just_pressed(Key::Num3);
        let bigger = input.is_key_just_pressed(Key::E);
        let smaller = input.is_key_just_pressed(Key::Q);
        if input.is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
        let mut cs = ctx.tree.content_scale();
        let mut changed = toggle_integer;
        if next_mode {
            self.mode = (self.mode + 1) % MODES.len();
            changed = true;
        }
        if next_aspect {
            self.aspect = (self.aspect + 1) % ASPECTS.len();
            changed = true;
        }
        if toggle_integer {
            cs.scale_mode = match cs.scale_mode {
                ScaleMode::Integer => ScaleMode::Fractional,
                ScaleMode::Fractional => ScaleMode::Integer,
            };
        }
        if bigger {
            self.factor = (self.factor + 0.5).min(4.0);
            changed = true;
        }
        if smaller {
            self.factor = (self.factor - 0.5).max(0.5);
            changed = true;
        }
        if changed {
            let scale_mode = cs.scale_mode;
            ctx.tree.set_content_scale(ContentScale {
                scale_mode,
                ..self.content_scale()
            });
        }

        // Move the hero; spin the "pixel-art in rotation" sign.
        let dir = ctx
            .input()
            .get_vector("ui_left", "ui_right", "ui_up", "ui_down");
        if let Some(n) = ctx.get_node("Hero").and_then(|id| ctx.tree.node_mut(id)) {
            n.transform.position = (n.transform.position + dir * 70.0 * delta)
                .clamp(Vec2::new(-200.0, 20.0), Vec2::new(520.0, 150.0));
        }
        if let Some(n) = ctx.get_node("Spinner").and_then(|id| ctx.tree.node_mut(id)) {
            n.transform.rotation += delta * 0.8;
        }
        let mouse = ctx.tree.global_mouse_position();
        if let Some(n) = ctx.get_node("Cursor").and_then(|id| ctx.tree.node_mut(id)) {
            n.transform.position = mouse;
        }

        let cs = ctx.tree.content_scale();
        let s = ctx.tree.stretch();
        let info = format!(
            "1 mode: {:?}\n2 aspect: {:?}\n3 scale: {:?}\nQ/E factor: {}\nviewport {}x{}  window {}x{}",
            cs.mode,
            cs.aspect,
            cs.scale_mode,
            cs.factor,
            s.viewport.x,
            s.viewport.y,
            s.window.x,
            s.window.y,
        );
        ctx.set_text("Hud/Info", info);
    }
}

fn corner(name: &str, anchor: Vec2, offset: Vec2) -> Node {
    Node::rect(name, vec2(6.0, 6.0), Color::hex(0xff4f6d))
        .with_anchor(anchor)
        .with_position(offset)
}

fn main() {
    let start = Demo {
        mode: 2,
        aspect: 0,
        factor: 1.0,
    };
    let config = AppConfig::new("RGE Stretch")
        .with_size(1280, 720)
        .with_stretch(start.content_scale());
    let result = rge::run(config, move |tree| {
        tree.clear_color = Color::hex(0x5fcde4);
        tree.input.add_action("ui_up", [Key::W]);
        tree.input.add_action("ui_down", [Key::S]);
        tree.input.add_action("ui_left", [Key::A]);
        tree.input.add_action("ui_right", [Key::D]);
        let (w, h, pixels) = hero();
        let hero = tree.textures.create_rgba(w, h, pixels, true);

        let mut world = vec![
            // The designed 320x180 area, outlined, plus the world around it
            // that only shows with Expand / KeepWidth / KeepHeight.
            Node::rect("Ground", vec2(1200.0, 300.0), Color::hex(0x6abe30))
                .with_position(vec2(-440.0, 150.0)),
            Node::rect("Dirt", vec2(1200.0, 300.0), Color::hex(0x8f563b))
                .with_position(vec2(-440.0, 162.0)),
            Node::rect(
                "Frame",
                vec2(320.0, 1.0),
                Color::hex(0xffffff).with_alpha(0.5),
            ),
            Node::rect(
                "Frame2",
                vec2(320.0, 1.0),
                Color::hex(0xffffff).with_alpha(0.5),
            )
            .with_position(vec2(0.0, 179.0)),
            Node::rect(
                "Frame3",
                vec2(1.0, 180.0),
                Color::hex(0xffffff).with_alpha(0.5),
            ),
            Node::rect(
                "Frame4",
                vec2(1.0, 180.0),
                Color::hex(0xffffff).with_alpha(0.5),
            )
            .with_position(vec2(319.0, 0.0)),
            Node::circle("Sun", 14.0, Color::hex(0xfbf236)).with_position(vec2(280.0, 34.0)),
            Node::label(
                "Outside",
                "outside the base size",
                8.0,
                Color::hex(0x222034),
            )
            .with_align(HAlign::Center)
            .with_position(vec2(-90.0, 120.0)),
            Node::label(
                "Outside2",
                "outside the base size",
                8.0,
                Color::hex(0x222034),
            )
            .with_align(HAlign::Center)
            .with_position(vec2(410.0, 120.0)),
            Node::node2d("Spinner")
                .with_position(vec2(230.0, 110.0))
                .with_child(
                    Node::sprite("Sign", hero, vec2(24.0, 24.0)).with_position(vec2(-12.0, -12.0)),
                ),
            Node::sprite("Hero", hero, vec2(12.0, 12.0)).with_position(vec2(80.0, 138.0)),
            Node::camera("Camera").with_position(BASE * 0.5),
            Node::node2d("Cursor").with_z_index(10).with_children([
                Node::rect("H", vec2(9.0, 1.0), Color::hex(0x222034))
                    .with_position(vec2(-4.0, 0.0)),
                Node::rect("V", vec2(1.0, 9.0), Color::hex(0x222034))
                    .with_position(vec2(0.0, -4.0)),
            ]),
        ];
        for x in (0..20).map(|i| -440.0 + i as f32 * 60.0) {
            world.push(
                Node::circle("Bush", 10.0, Color::hex(0x37946e)).with_position(vec2(x, 150.0)),
            );
        }
        world.push(
            // UI pinned to the corners of whatever the viewport currently is.
            Node::canvas_layer("Hud", 1).with_children([
                corner("TL", vec2(0.0, 0.0), vec2(2.0, 2.0)),
                corner("TR", vec2(1.0, 0.0), vec2(-8.0, 2.0)),
                corner("BL", vec2(0.0, 1.0), vec2(2.0, -8.0)),
                corner("BR", vec2(1.0, 1.0), vec2(-8.0, -8.0)),
                Node::label("Info", "", 8.0, Color::hex(0x222034)).with_position(vec2(12.0, 6.0)),
                Node::label("Title", "RGE stretch demo", 10.0, Color::WHITE)
                    .with_align(HAlign::Right)
                    .with_anchor(vec2(1.0, 0.0))
                    .with_position(vec2(-12.0, 6.0)),
            ]),
        );
        let root = tree.root();
        tree.add_child(
            root,
            Node::node2d("Demo").with_script(start).with_children(world),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

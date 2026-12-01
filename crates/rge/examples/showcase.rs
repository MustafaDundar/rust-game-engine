//! Showcase — text, alignment, AnimatedSprite2D, mouse input, camera zoom
//! and a screen-space HUD.
//!
//! Run with: `cargo run --example showcase`
//! Controls: A/D or arrows to walk, Space to jump, click to drop a ball,
//! Q/E to zoom, Esc to quit.

use rge::prelude::*;

const SAMPLE_RATE: u32 = 44_100;

// ---------------------------------------------------------------------------
// A slime that walks and jumps using two sprite-sheet animations.
// ---------------------------------------------------------------------------

struct Slime {
    jumping: bool,
}

impl Script for Slime {
    fn ready(&mut self, ctx: &mut Ctx) {
        let sprite = ctx.get_node("Sprite").expect("Sprite child");
        ctx.connect(sprite, "animation_finished", "on_animation_finished");
    }

    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        let dir = ctx.input().get_axis("ui_left", "ui_right");
        ctx.translate(vec2(dir * 180.0 * delta, 0.0));
        if dir != 0.0
            && let Some(NodeKind::AnimatedSprite2D(s)) = ctx
                .get_node("Sprite")
                .and_then(|id| ctx.tree.node_mut(id))
                .map(|n| &mut n.kind)
        {
            s.flip_h = dir < 0.0;
        }
        if ctx.input().is_action_just_pressed("jump") && !self.jumping {
            self.jumping = true;
            ctx.play_animation("Sprite", "jump");
        }
        if ctx.input().is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, _args: &[Variant]) {
        if method == "on_animation_finished" {
            self.jumping = false;
            ctx.play_animation("Sprite", "idle");
        }
    }
}

// ---------------------------------------------------------------------------
// Scene controller: mouse clicks, zoom and the HUD readout.
// ---------------------------------------------------------------------------

struct Controller {
    pop: SoundId,
    balls: u32,
}

impl Script for Controller {
    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        // Zoom the camera with Q/E. The HUD stays the same size.
        let zoom_dir = ctx.input().get_axis("zoom_out", "zoom_in");
        if let Some(NodeKind::Camera2D { zoom, .. }) = ctx
            .get_node("Camera")
            .and_then(|id| ctx.tree.node_mut(id))
            .map(|n| &mut n.kind)
        {
            *zoom = (*zoom * (1.0 + zoom_dir * delta)).clamp(Vec2::splat(0.4), Vec2::splat(3.0));
        }

        let world = ctx.tree.global_mouse_position();
        let screen = ctx.input().mouse_position();
        ctx.set_text(
            "Hud/Mouse",
            format!(
                "mouse  screen ({:.0}, {:.0})  world ({:.0}, {:.0})  balls {}",
                screen.x, screen.y, world.x, world.y, self.balls
            ),
        );

        if ctx.input().is_action_just_pressed("click") {
            self.balls += 1;
            let hue = (self.balls * 47 % 360) as f32;
            let color = hsv(hue, 0.6, 1.0);
            let balls = ctx.get_node("Balls").expect("Balls node");
            ctx.tree.add_child(
                balls,
                Node::circle("Ball", 12.0, color).with_position(world),
            );
            ctx.tree
                .audio
                .play_with(self.pop, -6.0, 0.8 + (self.balls % 5) as f32 * 0.1);
        }
    }
}

fn hsv(h: f32, s: f32, v: f32) -> Color {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    Color::rgb(r + m, g + m, b + m)
}

/// A 6x1 sheet of 24px slime frames: 0-3 idle wobble, 4-5 jump squash/stretch.
fn slime_sheet() -> (u32, u32, Vec<u8>) {
    const CELL: u32 = 24;
    let shapes: [(f32, f32); 6] = [
        (10.0, 8.0),
        (10.5, 7.6),
        (11.0, 7.2),
        (10.5, 7.6),
        (12.0, 6.0),
        (8.0, 10.5),
    ];
    let (w, h) = (CELL * shapes.len() as u32, CELL);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for (f, &(rx, ry)) in shapes.iter().enumerate() {
        let center = vec2(11.5, 23.0 - ry);
        for y in 0..CELL {
            for x in 0..CELL {
                let p = (vec2(x as f32, y as f32) - center) / vec2(rx, ry);
                let d = p.length();
                if d > 1.0 {
                    continue;
                }
                let eye = |ex: f32| {
                    (vec2(x as f32, y as f32) - (center + vec2(ex, -ry * 0.25))).length() < 1.6
                };
                let px = if eye(-3.5) || eye(3.5) {
                    [20, 30, 20, 255]
                } else if d > 0.85 {
                    [40, 120, 60, 255]
                } else if p.y < -0.45 && p.x < -0.1 {
                    [170, 240, 170, 255]
                } else {
                    [90, 200, 110, 255]
                };
                let i = ((y * w + f as u32 * CELL + x) * 4) as usize;
                rgba[i..i + 4].copy_from_slice(&px);
            }
        }
    }
    (w, h, rgba)
}

fn main() {
    let config = AppConfig::new("RGE Showcase").with_size(1024, 640);
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x1b1d2a);
        tree.input.add_action("jump", [Key::Space, Key::W, Key::Up]);
        tree.input.add_action("zoom_in", [Key::E]);
        tree.input.add_action("zoom_out", [Key::Q]);
        tree.input.add_action("click", [MouseButton::Left]);

        let (w, h, pixels) = slime_sheet();
        let slime = tree.textures.create_rgba(w, h, pixels, true);
        let pop = tree.audio.load_pcm(
            SAMPLE_RATE,
            synth::sweep(SAMPLE_RATE, 0.08, 600.0, 300.0, false),
        );

        let white = Color::WHITE;
        let dim = Color::hex(0x8a8fa8);
        let root = tree.root();
        tree.add_child(
            root,
            Node::node2d("Main")
                .with_script(Controller { pop, balls: 0 })
                .with_children([
                    Node::camera("Camera").with_position(vec2(512.0, 320.0)),
                    // World-space text: it moves and zooms with the camera.
                    Node::label("Title", "RGE Showcase", 48.0, white)
                        .with_align(HAlign::Center)
                        .with_position(vec2(512.0, 40.0)),
                    Node::label(
                        "Turkish",
                        "Türkçe karakterler: ğ ü ş ı ö ç  Ğ Ü Ş İ Ö Ç",
                        26.0,
                        Color::hex(0xffd54f),
                    )
                    .with_align(HAlign::Center)
                    .with_position(vec2(512.0, 110.0)),
                    // Alignment around a guide line at x = 512.
                    Node::rect("Guide", vec2(2.0, 110.0), Color::hex(0x3d4260))
                        .with_position(vec2(511.0, 160.0)),
                    Node::label("Left", "Left aligned", 22.0, dim)
                        .with_position(vec2(512.0, 170.0)),
                    Node::label("Center", "Centered", 22.0, dim)
                        .with_align(HAlign::Center)
                        .with_position(vec2(512.0, 205.0)),
                    Node::label("Right", "Right aligned", 22.0, dim)
                        .with_align(HAlign::Right)
                        .with_position(vec2(512.0, 240.0)),
                    Node::rect("Ground", vec2(1024.0, 8.0), Color::hex(0x3d4260))
                        .with_position(vec2(0.0, 470.0)),
                    Node::node2d("Slime")
                        .with_position(vec2(512.0, 446.0))
                        .with_script(Slime { jumping: false })
                        .with_child(
                            Node::animated_sprite("Sprite", slime, vec2(72.0, 72.0), 6, 1)
                                .with_animation("idle", [0, 1, 2, 3], 6.0, true)
                                .with_animation("jump", [4, 5, 5, 4], 8.0, false),
                        ),
                    Node::node2d("Balls"),
                    // Screen-space HUD.
                    Node::canvas_layer("Hud", 1).with_children([
                        Node::rect("Bar", vec2(4000.0, 36.0), Color::rgba(0.0, 0.0, 0.0, 0.5))
                            .with_anchor(vec2(0.0, 1.0))
                            .with_position(vec2(0.0, -36.0)),
                        Node::label("Mouse", "", 18.0, white)
                            .with_anchor(vec2(0.0, 1.0))
                            .with_position(vec2(12.0, -30.0)),
                        Node::label(
                            "Help",
                            "A/D walk · Space jump · click: ball · Q/E zoom · Esc quit",
                            18.0,
                            dim,
                        )
                        .with_align(HAlign::Right)
                        .with_anchor(vec2(1.0, 1.0))
                        .with_position(vec2(-12.0, -30.0)),
                    ]),
                ]),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

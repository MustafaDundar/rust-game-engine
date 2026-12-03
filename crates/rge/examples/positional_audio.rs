//! Positional audio — Godot-style `AudioStreamPlayer2D`s around a camp: a
//! crackling fire, a fountain, a radio and a bee flying in circles. Walk
//! around with the `AudioListener2D` on your character: sounds fade with
//! distance (`max_distance`, `attenuation`) and pan left or right. Rings
//! show how far each sound carries; the meters show what you hear in each
//! ear. All sounds are generated in code.
//!
//! Run with: `cargo run --example positional_audio`
//! Controls: WASD / arrows or click: walk · L: listener on/off (then the
//! screen center listens) · Esc: quit

use rge::prelude::*;
use rge::rge_core::{Spatial2D, db_to_linear};

const W: f32 = 1280.0;
const H: f32 = 720.0;
const RATE: u32 = 22_050;
const SPEED: f32 = 260.0;

/// Sound sources: name, position, color, max distance, attenuation.
const SOURCES: [(&str, Vec2, u32, f32, f32); 4] = [
    ("Fire", vec2(330.0, 420.0), 0xf4a261, 520.0, 1.0),
    ("Fountain", vec2(960.0, 230.0), 0x8ecae6, 700.0, 0.6),
    ("Radio", vec2(1010.0, 560.0), 0xb388eb, 460.0, 1.6),
    ("Bee", vec2(640.0, 300.0), 0xffd166, 420.0, 1.0),
];

/// A small random generator for the sounds (xorshift).
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32
    }
}

/// Fire: soft rumble with random crackles.
fn fire() -> Vec<f32> {
    let mut rng = Rng(0x1234_5678);
    let n = RATE as usize * 3;
    let mut low = 0.0;
    let mut crack = 0.0f32;
    (0..n)
        .map(|_| {
            let white = rng.next() * 2.0 - 1.0;
            low += (white - low) * 0.02;
            if rng.next() < 0.0009 {
                crack = 0.9;
            }
            crack *= 0.993;
            low * 1.6 + white * crack * 0.6
        })
        .collect()
}

/// Fountain: bright, steady filtered noise.
fn fountain() -> Vec<f32> {
    let mut rng = Rng(0x0bad_cafe);
    let mut lp = 0.0;
    let mut hp_in = 0.0;
    (0..RATE as usize * 2)
        .map(|i| {
            let white = rng.next() * 2.0 - 1.0;
            lp += (white - lp) * 0.35;
            let out = lp - hp_in;
            hp_in += (lp - hp_in) * 0.05;
            let swell = 0.8 + 0.2 * (i as f32 / RATE as f32 * std::f32::consts::TAU).sin();
            out * 0.5 * swell
        })
        .collect()
}

/// Radio: a little loop of notes with a square-ish tone.
fn radio() -> Vec<f32> {
    let notes = [
        (523.25, 0.5),
        (659.25, 0.5),
        (783.99, 0.5),
        (659.25, 0.5),
        (587.33, 0.5),
        (698.46, 0.5),
        (880.0, 0.5),
        (0.0, 0.5),
    ];
    rge::rge_core::synth::melody(RATE, 150.0, &notes)
        .into_iter()
        .map(|s| (s * 3.0).clamp(-0.5, 0.5))
        .collect()
}

/// Bee: a buzzing sawtooth with a wobble.
fn bee() -> Vec<f32> {
    let mut phase = 0.0f32;
    (0..RATE as usize)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let hz = 210.0 + 14.0 * (t * std::f32::consts::TAU * 6.0).sin();
            phase = (phase + hz / RATE as f32).fract();
            (phase * 2.0 - 1.0) * 0.35
        })
        .collect()
}

struct Camp {
    target: Option<Vec2>,
    time: f32,
}

impl Script for Camp {
    fn ready(&mut self, ctx: &mut Ctx) {
        for (name, ..) in SOURCES {
            if let Some(id) = ctx.get_node(&format!("{name}/Sound")) {
                ctx.tree.play_audio(id);
            }
        }
    }

    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        self.time += delta;
        let input = ctx.input();
        let dir = vec2(
            input.get_axis("ui_left", "ui_right"),
            input.get_axis("ui_up", "ui_down"),
        );
        let click = input.is_mouse_button_just_pressed(MouseButton::Left)
            || input.is_mouse_button_pressed(MouseButton::Left);
        let toggle = input.is_key_just_pressed(Key::L);
        if input.is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
        if click {
            self.target = Some(ctx.tree.global_mouse_position());
        }
        // Walk.
        let Some(me) = ctx.get_node("Me") else {
            return;
        };
        let pos = ctx.tree.node(me).unwrap().transform.position;
        let step = if dir != Vec2::ZERO {
            self.target = None;
            dir.normalize() * SPEED * delta
        } else if let Some(t) = self.target {
            let d = t - pos;
            if d.length() < 4.0 {
                self.target = None;
                Vec2::ZERO
            } else {
                d.clamp_length_max(SPEED * delta)
            }
        } else {
            Vec2::ZERO
        };
        let new = (pos + step).clamp(vec2(20.0, 20.0), vec2(W - 20.0, H - 20.0));
        ctx.tree.node_mut(me).unwrap().transform.position = new;
        // L: hear from the character, or (no current listener) the screen center.
        if toggle
            && let Some(ear) = ctx.get_node("Me/Ear")
            && let NodeKind::AudioListener2D { current } = &mut ctx.tree.node_mut(ear).unwrap().kind
        {
            *current = !*current;
        }
        // The bee flies in circles.
        if let Some(bee) = ctx.get_node("Bee") {
            let t = self.time * 0.9;
            ctx.tree.node_mut(bee).unwrap().transform.position =
                vec2(640.0, 300.0) + vec2(t.cos() * 220.0, (t * 2.0).sin() * 110.0);
        }
        // The fire flickers.
        if let Some(flame) = ctx.get_node("Fire/Flame") {
            let s = 1.0 + 0.08 * (self.time * 17.0).sin() * (self.time * 5.3).cos();
            ctx.tree.node_mut(flame).unwrap().transform.scale = Vec2::splat(s);
        }
        // Meters: what each ear hears from each source.
        let listening = ctx
            .get_node("Me/Ear")
            .and_then(|e| match ctx.tree.node(e).map(|n| &n.kind) {
                Some(NodeKind::AudioListener2D { current }) => Some(*current),
                _ => None,
            })
            .unwrap_or(false);
        let mut lines = vec![format!(
            "listener: {}",
            if listening {
                "on your character (AudioListener2D)"
            } else {
                "screen center (no current listener)"
            }
        )];
        for (i, (name, ..)) in SOURCES.into_iter().enumerate() {
            let Some(sound) = ctx.get_node(&format!("{name}/Sound")) else {
                continue;
            };
            let (db, pan) = ctx.tree.audio_mix_2d(sound).unwrap_or((-80.0, 0.0));
            let level = db_to_linear(db).min(1.0);
            // Constant-power panning, as the mixer does.
            let mix = (pan + 1.0) * 0.5;
            let (l, r) = ((1.0 - mix).sqrt() * level, mix.sqrt() * level);
            for (side, v) in [("L", l), ("R", r)] {
                if let Some(bar) = ctx.get_node(&format!("../Hud/Meters/M{i}{side}")) {
                    let n = ctx.tree.node_mut(bar).unwrap();
                    n.transform.scale.x = v.clamp(0.0, 1.2);
                }
            }
            lines.push(format!("{name:<9} {db:>6.1} dB   pan {pan:+.2}"));
        }
        ctx.set_text("../Hud/Info", lines.join("\n"));
    }
}

/// A sound source: its visual, a ring of how far it carries, the player.
fn source(
    name: &str,
    at: Vec2,
    color: u32,
    max_distance: f32,
    attenuation: f32,
    sound: SoundId,
) -> Node {
    let ring: Vec<Vec2> = (0..=72)
        .map(|i| Vec2::from_angle(i as f32 / 72.0 * std::f32::consts::TAU) * max_distance)
        .collect();
    let c = Color::hex(color);
    let look = match name {
        "Fire" => Node::node2d("Flame").with_children([
            Node::circle("Glow", 34.0, c.with_alpha(0.25)),
            Node::circle("Core", 18.0, c),
            Node::circle("Hot", 9.0, Color::hex(0xffe8a3)),
        ]),
        "Fountain" => Node::node2d("Basin").with_children([
            Node::circle("Rim", 34.0, Color::hex(0x5c677d)),
            Node::circle("Water", 27.0, c),
            Node::circle("Jet", 7.0, Color::WHITE),
        ]),
        "Radio" => Node::node2d("Box").with_children([
            Node::rect("Body", vec2(46.0, 30.0), c).with_position(vec2(-23.0, -15.0)),
            Node::circle("Speaker", 9.0, Color::hex(0x2b2d42)).with_position(vec2(-8.0, 0.0)),
            Node::rect("Antenna", vec2(3.0, 22.0), Color::hex(0xdee2e6))
                .with_position(vec2(12.0, -36.0)),
        ]),
        _ => Node::node2d("Body").with_children([
            Node::circle("Wing", 7.0, Color::WHITE.with_alpha(0.7)).with_position(vec2(-3.0, -8.0)),
            Node::circle("Fuzz", 9.0, c),
            Node::rect("Stripe", vec2(4.0, 16.0), Color::hex(0x2b2d42))
                .with_position(vec2(-2.0, -8.0)),
        ]),
    };
    Node::node2d(name).with_position(at).with_children([
        Node::line("Ring", ring, 1.5, c.with_alpha(0.35)),
        look,
        Node::label("Name", name, 15.0, c)
            .with_align(HAlign::Center)
            .with_position(vec2(0.0, 40.0)),
        Node::audio_player_2d("Sound", sound).with_spatial(Spatial2D {
            max_distance,
            attenuation,
            panning_strength: 1.0,
        }),
    ])
}

fn meters() -> Node {
    let mut m = Node::node2d("Meters").with_position(vec2(30.0, H - 150.0));
    for (i, (name, _, color, ..)) in SOURCES.into_iter().enumerate() {
        let y = i as f32 * 30.0;
        m = m.with_children([
            Node::label(format!("N{i}"), name, 14.0, Color::hex(color)).with_position(vec2(0.0, y)),
            Node::rect(
                format!("BL{i}"),
                vec2(120.0, 8.0),
                Color::WHITE.with_alpha(0.08),
            )
            .with_position(vec2(80.0, y + 3.0)),
            Node::rect(
                format!("BR{i}"),
                vec2(120.0, 8.0),
                Color::WHITE.with_alpha(0.08),
            )
            .with_position(vec2(210.0, y + 3.0)),
            // Bars grow from the middle: left to the left, right to the right.
            Node::node2d(format!("M{i}L"))
                .with_position(vec2(200.0, y + 3.0))
                .with_child(
                    Node::rect("Bar", vec2(120.0, 8.0), Color::hex(color))
                        .with_position(vec2(-120.0, 0.0)),
                ),
            Node::node2d(format!("M{i}R"))
                .with_position(vec2(210.0, y + 3.0))
                .with_child(Node::rect("Bar", vec2(120.0, 8.0), Color::hex(color))),
        ]);
    }
    m.with_children([
        Node::label("L", "L", 13.0, Color::WHITE).with_position(vec2(80.0, -20.0)),
        Node::label("R", "R", 13.0, Color::WHITE).with_position(vec2(318.0, -20.0)),
    ])
}

fn main() {
    let config = AppConfig::new("RGE Positional Audio")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x1b2a1f);
        tree.input.add_action("ui_left", [Key::A]);
        tree.input.add_action("ui_right", [Key::D]);
        tree.input.add_action("ui_up", [Key::W]);
        tree.input.add_action("ui_down", [Key::S]);
        let sounds = [fire(), fountain(), radio(), bee()].map(|s| {
            let id = tree.audio.load_pcm(RATE, s);
            tree.audio.set_looping(id, true);
            id
        });
        let mut camp = Node::node2d("Camp").with_script(Camp {
            target: None,
            time: 0.0,
        });
        // Grass tufts for a sense of place.
        let mut rng = Rng(0xdead_beef);
        for i in 0..90 {
            let p = vec2(rng.next() * W, rng.next() * H);
            camp = camp.with_child(
                Node::circle(
                    format!("Tuft{i}"),
                    2.0 + rng.next() * 3.0,
                    Color::hex(0x2d4a33),
                )
                .with_position(p),
            );
        }
        for ((name, at, color, max, att), sound) in SOURCES.into_iter().zip(sounds) {
            camp = camp.with_child(source(name, at, color, max, att, sound));
        }
        camp = camp.with_child(
            Node::node2d("Me")
                .with_position(vec2(560.0, 470.0))
                .with_children([
                    Node::circle("Head", 15.0, Color::hex(0xe9f5db)),
                    Node::circle("EarL", 5.0, Color::hex(0xe9f5db)).with_position(vec2(-15.0, 0.0)),
                    Node::circle("EarR", 5.0, Color::hex(0xe9f5db)).with_position(vec2(15.0, 0.0)),
                    Node::audio_listener("Ear"),
                ]),
        );
        let root = tree.root();
        tree.add_child(
            root,
            Node::node2d("World").with_children([
                camp,
                Node::canvas_layer("Hud", 1).with_children([
                    Node::label(
                        "Help",
                        "WASD / arrows or click: walk · L: listener on/off · Rings: how far each sound carries",
                        16.0,
                        Color::hex(0xe0e1dd),
                    )
                    .with_position(vec2(30.0, 20.0)),
                    Node::label("Info", "", 14.0, Color::hex(0xc7d1c3)).with_position(vec2(400.0, H - 158.0)),
                    meters(),
                ]),
            ]),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

//! Platformer — CharacterBody2D with move_and_slide, StaticBody2D level,
//! a moving platform, coins that pop with tweens, a start menu with Buttons,
//! an anchored HUD and generated sounds.
//!
//! Run with: `cargo run --example platformer`
//! Controls: A/D or arrows to run, Space/W/Up to jump (hold for higher), Esc for the menu,
//! M toggles the music (saved).
//! On touch screens on-screen buttons appear; press T to try them with the mouse.

use rge::prelude::*;
use rge::rge_core::{CharacterBody, Keyframe};

const SAMPLE_RATE: u32 = 44_100;
const START: Vec2 = Vec2::new(120.0, 480.0);
const LEVEL_WIDTH: f32 = 2600.0;

#[derive(Clone, Copy)]
struct Sounds {
    jump: SoundId,
    coin: SoundId,
    win: SoundId,
    fall: SoundId,
}

// ---------------------------------------------------------------------------
// Player
// ---------------------------------------------------------------------------

struct Player {
    sounds: Sounds,
    /// Time since last on the floor (for coyote time).
    air_time: f32,
    /// Time since jump was pressed (for jump buffering).
    jump_buffer: f32,
}

impl Player {
    const SPEED: f32 = 280.0;
    const ACCEL: f32 = 2200.0;
    const GRAVITY: f32 = 1600.0;
    const JUMP: f32 = 640.0;
    const MAX_FALL: f32 = 950.0;
    const COYOTE: f32 = 0.1;
    const BUFFER: f32 = 0.12;
}

impl Script for Player {
    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let input = ctx.input();
        let dir = input.get_axis("ui_left", "ui_right");
        let jump_pressed = input.is_action_just_pressed("jump");
        let jump_held = input.is_action_pressed("jump");

        self.jump_buffer = if jump_pressed {
            0.0
        } else {
            self.jump_buffer + delta
        };
        let body: &mut CharacterBody = ctx.body();
        self.air_time = if body.is_on_floor() {
            0.0
        } else {
            self.air_time + delta
        };

        // Horizontal: accelerate toward the target speed for a less floaty feel.
        let target = dir * Self::SPEED;
        let step = Self::ACCEL * delta;
        body.velocity.x += (target - body.velocity.x).clamp(-step, step);

        // Vertical: gravity, coyote time, jump buffering and variable jump height.
        body.velocity.y = (body.velocity.y + Self::GRAVITY * delta).min(Self::MAX_FALL);
        let mut jumped = false;
        if self.jump_buffer < Self::BUFFER && self.air_time < Self::COYOTE {
            body.velocity.y = -Self::JUMP;
            self.jump_buffer = f32::INFINITY;
            self.air_time = f32::INFINITY;
            jumped = true;
        }
        if !jump_held && body.velocity.y < 0.0 {
            body.velocity.y *= 0.55;
        }
        let on_floor_before = body.is_on_floor();
        let moving = body.velocity.x.abs() > 20.0;

        ctx.move_and_slide(delta);

        // Animation and facing.
        if jumped {
            ctx.play_sound(self.sounds.jump);
            ctx.play_animation("Sprite", "jump");
        } else if ctx.body().is_on_floor() && !on_floor_before {
            ctx.play_animation("Sprite", "idle");
        }
        if let Some(NodeKind::AnimatedSprite2D(s)) = ctx
            .get_node("Sprite")
            .and_then(|id| ctx.tree.node_mut(id))
            .map(|n| &mut n.kind)
        {
            if dir != 0.0 {
                s.flip_h = dir < 0.0;
            }
            // Wobble faster while running.
            if let Some((_, idle)) = s.animations.iter_mut().find(|(n, _)| n == "idle") {
                idle.fps = if moving { 12.0 } else { 7.0 };
            }
        }

        // Fell off the world.
        if ctx.position().y > 1300.0 {
            ctx.play_sound(self.sounds.fall);
            ctx.set_position(START);
            ctx.body().velocity = Vec2::ZERO;
            if let Some(cam) = ctx
                .get_node("Camera")
                .and_then(|id| ctx.tree.camera_mut(id))
            {
                cam.reset_smoothing();
                cam.shake(12.0, 0.3);
            }
            ctx.emit_signal("fell", []);
        }
    }
}

// ---------------------------------------------------------------------------
// Coin: pops with a tween when the player touches it.
// ---------------------------------------------------------------------------

struct Coin {
    taken: bool,
}

impl Script for Coin {
    fn ready(&mut self, ctx: &mut Ctx) {
        let me = ctx.id;
        ctx.connect(me, "body_entered", "on_body_entered");
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        match method {
            "on_body_entered" => {
                let Some(body) = args.first().and_then(Variant::as_node) else {
                    return;
                };
                if self.taken || !ctx.tree.node(body).is_some_and(|n| n.is_in_group("player")) {
                    return;
                }
                self.taken = true;
                let me = ctx.id;
                let sprite = ctx.get_node("Sprite").expect("Sprite child");
                ctx.create_tween()
                    .tween_property(me, "position:y", -40.0, 0.35)
                    .as_relative()
                    .with_trans(Trans::Quad)
                    .with_ease(Ease::Out)
                    .parallel()
                    .tween_property(me, "scale", Vec2::splat(1.6), 0.35)
                    .with_trans(Trans::Back)
                    .with_ease(Ease::Out)
                    .parallel()
                    .tween_property(sprite, "modulate:a", 0.0, 0.35)
                    .tween_callback(me, "remove");
                ctx.emit_signal("collected", []);
            }
            "remove" => ctx.queue_free(),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Game: menu, HUD, win and restart.
// ---------------------------------------------------------------------------

struct Game {
    total: u32,
    collected: u32,
    sounds: Sounds,
    playing: bool,
    /// Seconds since Play, until the level is won.
    run_time: f32,
    won: bool,
}

/// Saved between sessions in the game's `user://` folder (see `ConfigFile`).
const SAVE: &str = "user://platformer.cfg";

impl Game {
    fn show_record(&self, ctx: &mut Ctx) {
        let stats = ConfigFile::load(SAVE).unwrap_or_default();
        let text = match stats
            .get_value("stats", "best_time")
            .and_then(Variant::as_float)
        {
            Some(best) => {
                let by = stats
                    .get_value("stats", "best_name")
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .filter(|n| !n.is_empty())
                    .map(|n| format!(" by {n}"))
                    .unwrap_or_default();
                format!(
                    "Best time: {best:.1} s{by} · wins: {}",
                    stats.get_i64("stats", "wins", 0)
                )
            }
            None => "No record yet".to_owned(),
        };
        ctx.set_text("Menu/Box/Record", text);
    }

    fn set_music_muted(&self, ctx: &mut Ctx, muted: bool) {
        ctx.tree.audio.set_bus_mute("Music", muted);
        // The switch shows the state (and emits `toggled` only if it changed).
        if let Some(switch) = ctx.get_node("Menu/Box/Music") {
            ctx.tree.set_button_pressed(switch, !muted);
        }
    }

    /// Stores the finishing time; returns true for a new record.
    fn save_win(&self) -> bool {
        let mut stats = ConfigFile::load(SAVE).unwrap_or_default();
        let best = stats.get_f32("stats", "best_time", f32::INFINITY);
        let record = self.run_time < best;
        if record {
            stats.set_value("stats", "best_time", (self.run_time * 10.0).round() / 10.0);
            let name = stats
                .get_value("player", "name")
                .and_then(|v| v.as_str().map(str::to_owned));
            stats.set_value("stats", "best_name", name.unwrap_or_default());
        }
        stats.set_value("stats", "wins", stats.get_i64("stats", "wins", 0) + 1);
        if let Err(e) = stats.save(SAVE) {
            rge::log::warn!("could not save {SAVE}: {e}");
        }
        record
    }

    fn update_hud(&self, ctx: &mut Ctx) {
        ctx.set_text(
            "Hud/Coins",
            format!("Coins: {} / {}", self.collected, self.total),
        );
        if let Some(bar) = ctx.get_node("Hud/Progress") {
            ctx.tree.set_progress_value(
                bar,
                self.collected as f64 / self.total.max(1) as f64 * 100.0,
            );
        }
    }

    fn message(&self, ctx: &mut Ctx, text: &str) {
        ctx.set_text("Hud/Message", text);
        if let Some(msg) = ctx.get_node("Hud/Message") {
            // Stop the previous message's fade and make the label opaque again.
            ctx.tree.kill_tweens_of(msg);
            if let Some(NodeKind::Label { color, .. }) = ctx.tree.node_mut(msg).map(|n| &mut n.kind)
            {
                color.a = 1.0;
            }
            ctx.tree
                .create_tween(msg)
                .tween_property(msg, "scale", Vec2::ONE, 0.5)
                .from(Vec2::splat(0.3))
                .with_trans(Trans::Elastic)
                .with_ease(Ease::Out)
                .tween_interval(1.8)
                .tween_property(msg, "modulate:a", 0.0, 0.4);
        }
    }

    fn set_menu(&mut self, ctx: &mut Ctx, open: bool) {
        self.playing = !open;
        if let Some(menu) = ctx.get_node("Menu") {
            ctx.tree.node_mut(menu).unwrap().visible = open;
        }
        if let Some(player) = ctx.get_node("Level/Player") {
            ctx.tree.node_mut(player).unwrap().processing = !open;
        }
        // Keyboard and gamepad users start on "Play".
        if open && let Some(play) = ctx.get_node("Menu/Box/Play") {
            ctx.tree.grab_focus(play);
        }
        if open && let Some(title) = ctx.get_node("Menu/Title") {
            ctx.tree
                .create_tween(title)
                .tween_property(title, "scale", Vec2::ONE, 0.8)
                .from(Vec2::splat(0.4))
                .with_trans(Trans::Elastic)
                .with_ease(Ease::Out);
        }
    }
}

impl Script for Game {
    fn ready(&mut self, ctx: &mut Ctx) {
        let wire = [
            ("Level/Player", "fell", "on_fell"),
            ("Level/Goal", "body_entered", "on_goal"),
            ("Menu/Box/Play", "pressed", "on_play"),
            ("Menu/Box/Quit", "pressed", "on_quit"),
            ("Menu/Box/Music", "toggled", "on_music_toggled"),
            ("Menu/Box/Name", "text_changed", "on_name"),
            ("Menu/Box/Volume/Slider", "value_changed", "on_volume"),
        ];
        for (path, signal, method) in wire {
            let node = ctx
                .get_node(path)
                .unwrap_or_else(|| panic!("{path} exists"));
            ctx.connect(node, signal, method);
        }
        for coin in ctx.tree.get_nodes_in_group("coins") {
            ctx.connect(coin, "collected", "on_coin");
        }
        self.total = ctx.tree.get_nodes_in_group("coins").len() as u32;
        self.update_hud(ctx);
        self.show_record(ctx);
        let saved = ConfigFile::load(SAVE).unwrap_or_default();
        self.set_music_muted(ctx, saved.get_bool("audio", "music_muted", false));
        if let (Some(field), Some(name)) = (
            ctx.get_node("Menu/Box/Name"),
            saved
                .get_value("player", "name")
                .and_then(|v| v.as_str().map(str::to_owned)),
        ) {
            ctx.tree.set_line_edit_text(field, &name);
        }
        if let Some(slider) = ctx.get_node("Menu/Box/Volume/Slider") {
            let volume = saved.get_f32("audio", "music_volume", 0.5) as f64;
            ctx.tree.set_slider_value(slider, volume);
            ctx.tree
                .audio
                .set_bus_volume_linear("Music", volume as f32 * 0.5);
        }
        self.set_menu(ctx, true);
    }

    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        if self.playing && !self.won {
            self.run_time += delta;
        }
        if self.playing && ctx.input().is_action_just_pressed("ui_cancel") {
            self.set_menu(ctx, true);
        }
        // Raw key shortcuts must not fire while the name field is being typed in
        // (input actions are already muted then).
        let typing = ctx.tree.is_editing_text();
        if !typing && ctx.input().is_key_just_pressed(Key::M) {
            self.on_signal(ctx, "on_music", &[]);
        }
        // T: try the touch controls on a desktop, with the mouse as a finger.
        if !typing && ctx.input().is_key_just_pressed(Key::T) {
            let input = &mut ctx.tree.input;
            input.touchscreen_available = !input.touchscreen_available;
            input.emulate_touch_from_mouse = input.touchscreen_available;
        }
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        match method {
            "on_play" => {
                // Count the games started (another value in the save file).
                let mut stats = ConfigFile::load(SAVE).unwrap_or_default();
                stats.set_value("stats", "plays", stats.get_i64("stats", "plays", 0) + 1);
                if let Err(e) = stats.save(SAVE) {
                    rge::log::warn!("could not save {SAVE}: {e}");
                }
                self.set_menu(ctx, false);
                self.message(ctx, "Collect every coin, then reach the flag!");
            }
            "on_quit" => ctx.tree.quit(),
            "on_volume" => {
                let volume = args.first().and_then(Variant::as_float).unwrap_or(1.0);
                ctx.tree
                    .audio
                    .set_bus_volume_linear("Music", volume as f32 * 0.5);
                let mut stats = ConfigFile::load(SAVE).unwrap_or_default();
                stats.set_value("audio", "music_volume", volume);
                if let Err(e) = stats.save(SAVE) {
                    rge::log::warn!("could not save {SAVE}: {e}");
                }
            }
            "on_name" => {
                let name = args
                    .first()
                    .and_then(Variant::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                let mut stats = ConfigFile::load(SAVE).unwrap_or_default();
                stats.set_value("player", "name", name);
                if let Err(e) = stats.save(SAVE) {
                    rge::log::warn!("could not save {SAVE}: {e}");
                }
            }
            "on_music" | "on_music_toggled" => {
                let muted = match args.first() {
                    Some(Variant::Bool(on)) => !on,
                    _ => !ctx.tree.audio.is_bus_mute("Music"),
                };
                if muted == ctx.tree.audio.is_bus_mute("Music") && method == "on_music_toggled" {
                    return;
                }
                self.set_music_muted(ctx, muted);
                // Remember the choice for the next session.
                let mut stats = ConfigFile::load(SAVE).unwrap_or_default();
                stats.set_value("audio", "music_muted", muted);
                if let Err(e) = stats.save(SAVE) {
                    rge::log::warn!("could not save {SAVE}: {e}");
                }
            }
            "on_coin" => {
                self.collected += 1;
                ctx.play_sound(self.sounds.coin);
                self.update_hud(ctx);
            }
            "on_fell" => self.message(ctx, "Oops! Try again."),
            "on_goal" => {
                let is_player = args
                    .first()
                    .and_then(Variant::as_node)
                    .and_then(|b| ctx.tree.node(b))
                    .is_some_and(|n| n.is_in_group("player"));
                if !is_player {
                } else if self.collected == self.total && !self.won {
                    self.won = true;
                    ctx.play_sound(self.sounds.win);
                    let time = self.run_time;
                    if self.save_win() {
                        self.message(ctx, &format!("New record: {time:.1} s!"));
                    } else {
                        self.message(ctx, &format!("You win! {time:.1} s"));
                    }
                    self.show_record(ctx);
                } else {
                    let left = self.total - self.collected;
                    self.message(ctx, &format!("{left} coin(s) left!"));
                }
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Level and assets
// ---------------------------------------------------------------------------

/// A solid block: a StaticBody2D centered on `center` with a matching ColorRect.
fn block(name: &str, center: Vec2, size: Vec2, color: Color) -> Node {
    Node::static_body(name, Shape2D::Rect { size })
        .with_position(center)
        .with_children([
            Node::rect("Fill", size, color).with_position(-size * 0.5),
            Node::rect("Top", vec2(size.x, 5.0), color * Color::rgb(1.3, 1.3, 1.3))
                .with_position(-size * 0.5),
        ])
}

fn coin(name: &str, at: Vec2, sheet: TextureId) -> Node {
    Node::area(name, Shape2D::Circle { radius: 12.0 })
        .with_position(at)
        .with_group("coins")
        .with_script(Coin { taken: false })
        .with_child(
            Node::animated_sprite("Sprite", sheet, vec2(26.0, 26.0), 8, 1).with_animation(
                "spin",
                [0, 1, 2, 3, 4, 5, 6, 7],
                12.0,
                true,
            ),
        )
}

/// 8 spinning-coin frames of 16x16.
fn coin_sheet() -> (u32, u32, Vec<u8>) {
    let (cell, frames) = (16u32, 8u32);
    let (w, h) = (cell * frames, cell);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for f in 0..frames {
        let squash = (f as f32 / frames as f32 * std::f32::consts::PI)
            .cos()
            .abs()
            .max(0.15);
        for y in 0..cell {
            for x in 0..cell {
                let p = vec2((x as f32 - 7.5) / squash, y as f32 - 7.5);
                let d = p.length();
                let px = if d > 7.6 {
                    continue;
                } else if d > 6.2 {
                    [184, 120, 20, 255]
                } else {
                    [255, 200, 50, 255]
                };
                let i = ((y * w + f * cell + x) * 4) as usize;
                rgba[i..i + 4].copy_from_slice(&px);
            }
        }
    }
    (w, h, rgba)
}

/// 6 slime frames of 24x24: 0-3 idle wobble, 4-5 jump.
fn slime_sheet() -> (u32, u32, Vec<u8>) {
    const CELL: u32 = 24;
    let shapes: [(f32, f32); 6] = [
        (10.0, 8.0),
        (10.5, 7.6),
        (11.0, 7.2),
        (10.5, 7.6),
        (8.0, 10.5),
        (9.0, 9.5),
    ];
    let (w, h) = (CELL * 6, CELL);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for (f, &(rx, ry)) in shapes.iter().enumerate() {
        let center = vec2(11.5, 23.0 - ry);
        for y in 0..CELL {
            for x in 0..CELL {
                let q = vec2(x as f32, y as f32);
                let p = (q - center) / vec2(rx, ry);
                if p.length() > 1.0 {
                    continue;
                }
                let eye = |ex: f32| (q - (center + vec2(ex, -ry * 0.25))).length() < 1.6;
                let px = if eye(-1.0) || eye(5.0) {
                    [20, 30, 20, 255]
                } else if p.length() > 0.85 {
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

/// An 8-bar (32-beat) loop in C major: (frequency, beats); 0 Hz is a rest.
#[rustfmt::skip]
const TUNE: [(f32, f32); 32] = [
    (523.3, 1.0), (659.3, 0.5), (784.0, 0.5), (659.3, 1.0), (523.3, 1.0),
    (587.3, 1.0), (698.5, 0.5), (880.0, 0.5), (698.5, 1.0), (0.0, 1.0),
    (659.3, 1.0), (784.0, 0.5), (1046.5, 0.5), (784.0, 1.0), (659.3, 1.0),
    (587.3, 0.5), (659.3, 0.5), (587.3, 0.5), (523.3, 0.5), (493.9, 1.0), (0.0, 1.0),
    (440.0, 1.0), (523.3, 0.5), (659.3, 0.5), (523.3, 1.0), (440.0, 1.0),
    (392.0, 1.0), (493.9, 1.0), (587.3, 1.0), (523.3, 3.0), (0.0, 3.0), (0.0, 3.0),
];

fn arpeggio() -> Vec<f32> {
    [523.0, 659.0, 784.0, 1047.0]
        .iter()
        .flat_map(|&hz| synth::sweep(SAMPLE_RATE, 0.11, hz, hz, true))
        .collect()
}

pub fn main() {
    // Designed for 1024x640; on other screens (phones, browser windows) it is
    // scaled and shows more of the level instead of adding black bars.
    let config = AppConfig::new("RGE Platformer")
        .with_size(1024, 640)
        .with_stretch(ContentScale::canvas_items(1024.0, 640.0));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x8ecae6);
        tree.input.add_action("jump", [Key::Space, Key::W, Key::Up]);

        // Background music on its own bus, so it can be muted separately.
        tree.audio.add_bus("Music", "Master");
        let music = tree
            .audio
            .load_pcm(SAMPLE_RATE, synth::melody(SAMPLE_RATE, 140.0, &TUNE));
        tree.audio.set_looping(music, true);

        let (w, h, px) = coin_sheet();
        let coin_tex = tree.textures.create_rgba(w, h, px, true);
        let (w, h, px) = slime_sheet();
        let slime_tex = tree.textures.create_rgba(w, h, px, true);
        let sounds = Sounds {
            jump: tree.audio.load_pcm(
                SAMPLE_RATE,
                synth::sweep(SAMPLE_RATE, 0.15, 300.0, 700.0, true),
            ),
            coin: tree.audio.load_pcm(
                SAMPLE_RATE,
                synth::sweep(SAMPLE_RATE, 0.1, 1200.0, 1800.0, true),
            ),
            win: tree.audio.load_pcm(SAMPLE_RATE, arpeggio()),
            fall: tree.audio.load_pcm(
                SAMPLE_RATE,
                synth::sweep(SAMPLE_RATE, 0.4, 500.0, 80.0, false),
            ),
        };

        let mut camera = Camera {
            position_smoothing_enabled: true,
            position_smoothing_speed: 8.0,
            ..Default::default()
        };
        camera.set_limits(0.0, -2000.0, LEVEL_WIDTH, 640.0);
        tree.input.add_action("jump", [GamepadButton::South]);
        let ground = Color::hex(0x6a994e);
        let stone = Color::hex(0x7f8a99);
        let wood = Color::hex(0xb5835a);

        let mut level = vec![
            // Background hills (decoration only, drawn behind everything).
            Node::circle("Hill1", 260.0, Color::hex(0xa7c957))
                .with_position(vec2(300.0, 700.0))
                .with_z_index(-20),
            Node::circle("Hill2", 340.0, Color::hex(0x90b85a))
                .with_position(vec2(1200.0, 760.0))
                .with_z_index(-20),
            Node::circle("Hill3", 280.0, Color::hex(0xa7c957))
                .with_position(vec2(2100.0, 720.0))
                .with_z_index(-20),
            Node::circle("Sun", 60.0, Color::hex(0xffd166))
                .with_position(vec2(900.0, 120.0))
                .with_z_index(-30),
            // Ground with a gap.
            block("Ground1", vec2(500.0, 600.0), vec2(1000.0, 80.0), ground),
            block("Ground2", vec2(1950.0, 600.0), vec2(1300.0, 80.0), ground),
            // Platforms and steps.
            block("Step1", vec2(650.0, 500.0), vec2(160.0, 24.0), wood),
            block("Step2", vec2(860.0, 420.0), vec2(160.0, 24.0), wood),
            block("Pillar", vec2(1500.0, 500.0), vec2(60.0, 120.0), stone),
            block("High", vec2(1750.0, 380.0), vec2(200.0, 24.0), wood),
            block("LeftWall", vec2(-20.0, 300.0), vec2(40.0, 700.0), stone),
            block(
                "RightWall",
                vec2(LEVEL_WIDTH + 20.0, 300.0),
                vec2(40.0, 700.0),
                stone,
            ),
            // Moving platform across the gap: a PathFollow2D carries it along a
            // Path2D and an AnimationPlayer swings its progress back and forth.
            // The player rides along by itself (move_and_slide follows moving floors).
            Node::path(
                "MoverPath",
                Curve2D::from_points([vec2(1060.0, 470.0), vec2(1280.0, 470.0)]),
            )
            .with_children([
                Node::path_follow("Follow")
                    .with_path_follow(|f| {
                        f.rotates = false;
                        f.looping = false;
                    })
                    .with_child(block("Mover", Vec2::ZERO, vec2(140.0, 22.0), wood)),
                Node::animation_player(
                    "Anim",
                    AnimationPlayer::new()
                        .with_animation(
                            "swing",
                            Animation::new(1.5)
                                .with_loop(LoopMode::PingPong)
                                .value_track_keys(
                                    "Follow:progress_ratio",
                                    // Eases in and out at both ends.
                                    [
                                        Keyframe::new(0.0, 0.0).with_transition(-2.0),
                                        Keyframe::new(1.5, 1.0),
                                    ],
                                ),
                        )
                        .with_autoplay("swing"),
                ),
            ]),
            // Goal flag.
            Node::area(
                "Goal",
                Shape2D::Rect {
                    size: vec2(40.0, 120.0),
                },
            )
            .with_position(vec2(2450.0, 500.0))
            .with_children([
                Node::rect("Pole", vec2(6.0, 120.0), Color::hex(0x495057))
                    .with_position(vec2(-3.0, -60.0)),
                Node::rect("Flag", vec2(50.0, 32.0), Color::hex(0xe63946))
                    .with_position(vec2(3.0, -60.0)),
            ]),
            // Player.
            Node::character_body(
                "Player",
                Shape2D::Rect {
                    size: vec2(30.0, 30.0),
                },
            )
            .with_position(START)
            .with_group("player")
            .with_z_index(5)
            .with_script(Player {
                sounds,
                air_time: 0.0,
                jump_buffer: f32::INFINITY,
            })
            .with_children([
                Node::animated_sprite("Sprite", slime_tex, vec2(48.0, 48.0), 6, 1)
                    .with_animation("idle", [0, 1, 2, 3], 7.0, true)
                    .with_animation("jump", [4, 5], 8.0, false)
                    .with_position(vec2(0.0, -9.0)),
                // Built-in Camera2D: follows its parent, smoothed and kept inside the level.
                Node::camera_with("Camera", camera).with_position(vec2(0.0, -60.0)),
            ]),
        ];
        let coins = [
            (650.0, 450.0),
            (860.0, 370.0),
            (1060.0, 400.0),
            (1280.0, 400.0),
            (1500.0, 400.0),
            (1700.0, 320.0),
            (1800.0, 320.0),
            (2200.0, 530.0),
        ];
        for (i, &(x, y)) in coins.iter().enumerate() {
            level.push(coin(&format!("Coin{}", i + 1), vec2(x, y), coin_tex));
        }

        let root = tree.root();
        tree.add_child(
            root,
            Node::node("Game")
                .with_script(Game {
                    total: 0,
                    collected: 0,
                    sounds,
                    playing: false,
                    run_time: 0.0,
                    won: false,
                })
                .with_children([
                    Node::node2d("Level").with_children(level),
                    Node::audio_player("BgMusic", music)
                        .with_bus("Music")
                        .with_autoplay(true),
                    // The HUD and touch buttons stay clear of notches on phones.
                    Node::canvas_layer("Hud", 1)
                        .with_follow_safe_area(true)
                        .with_children([
                            Node::rect(
                                "Panel",
                                vec2(200.0, 70.0),
                                Color::rgba(0.0, 0.0, 0.0, 0.35),
                            )
                            .with_position(vec2(12.0, 12.0)),
                            Node::label("Coins", "", 24.0, Color::WHITE)
                                .with_position(vec2(24.0, 18.0)),
                            // Godot's ProgressBar: how many coins are collected.
                            Node::progress_bar("Progress", 0.0, 100.0, 0.0, vec2(176.0, 16.0))
                                .with_show_percentage(false)
                                .with_position(vec2(24.0, 54.0)),
                            // Anchored to the bottom center of the window.
                            Node::label("Message", "", 30.0, Color::WHITE)
                                .with_align(HAlign::Center)
                                .with_anchor(vec2(0.5, 1.0))
                                .with_position(vec2(0.0, -70.0)),
                            // Touch controls, shown only on touch screens. They press
                            // the same actions as the keyboard and gamepad.
                            Node::touch_button("TouchLeft", vec2(110.0, 110.0), "ui_left")
                                .with_touch_text("←", 48.0)
                                .with_passby_press(true)
                                .with_touch_visibility(TouchVisibility::TouchscreenOnly)
                                .with_anchor(vec2(0.0, 1.0))
                                .with_position(vec2(24.0, -134.0)),
                            Node::touch_button("TouchRight", vec2(110.0, 110.0), "ui_right")
                                .with_touch_text("→", 48.0)
                                .with_passby_press(true)
                                .with_touch_visibility(TouchVisibility::TouchscreenOnly)
                                .with_anchor(vec2(0.0, 1.0))
                                .with_position(vec2(146.0, -134.0)),
                            Node::touch_button_circle("TouchJump", 64.0, "jump")
                                .with_touch_text("↑", 52.0)
                                .with_touch_visibility(TouchVisibility::TouchscreenOnly)
                                .with_anchor(vec2(1.0, 1.0))
                                .with_position(vec2(-96.0, -96.0)),
                            Node::touch_button("TouchMenu", vec2(56.0, 56.0), "ui_cancel")
                                .with_touch_text("‖", 30.0)
                                .with_touch_visibility(TouchVisibility::TouchscreenOnly)
                                .with_anchor(vec2(1.0, 0.0))
                                .with_position(vec2(-68.0, 12.0)),
                        ]),
                    Node::canvas_layer("Menu", 2).with_children([
                        Node::rect(
                            "Dim",
                            vec2(4000.0, 4000.0),
                            Color::rgba(0.02, 0.05, 0.1, 0.65),
                        ),
                        Node::label("Title", "RGE Platformer", 64.0, Color::WHITE)
                            .with_align(HAlign::Center)
                            .with_anchor(vec2(0.5, 0.5))
                            .with_position(vec2(0.0, -150.0)),
                        Node::label(
                            "Hint",
                            "A/D run · Space jump · Esc menu · M music",
                            20.0,
                            Color::hex(0xc9d6df),
                        )
                        .with_align(HAlign::Center)
                        .with_anchor(vec2(0.5, 0.5))
                        .with_position(vec2(0.0, -60.0)),
                        // Buttons and options stacked by a container, centered
                        // below the title; arrows/gamepad move the focus.
                        Node::vbox("Box")
                            .with_anchor(vec2(0.5, 0.5))
                            .with_position(vec2(-130.0, -20.0))
                            .with_min_size(vec2(260.0, 0.0))
                            .with_separation(14.0)
                            .with_children([
                                Node::button("Play", "Play", vec2(260.0, 56.0)).with_button_colors(
                                    Color::hex(0x2a9d8f),
                                    Color::hex(0x38b2a3),
                                    Color::hex(0x1f776c),
                                ),
                                Node::button("Quit", "Quit", vec2(260.0, 52.0)),
                                Node::check_button("Music", "Music", vec2(260.0, 40.0))
                                    .with_button_pressed(true),
                                Node::line_edit("Name", "Your name", vec2(260.0, 40.0))
                                    .with_max_length(16),
                                Node::hbox("Volume").with_separation(12.0).with_children([
                                    Node::label("Label", "Volume", 20.0, Color::hex(0xc9d6df)),
                                    Node::hslider("Slider", 0.0, 1.0, 0.5, 170.0).with_step(0.05),
                                ]),
                                Node::label("Record", "", 20.0, Color::hex(0xffd166))
                                    .with_align(HAlign::Center),
                            ]),
                    ]),
                ]),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

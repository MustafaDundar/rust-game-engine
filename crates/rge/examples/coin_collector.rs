//! Coin Collector — a tiny game that exercises most engine features:
//! scene tree, scripts, signals, Timer, Area2D overlaps, groups, Camera2D,
//! a CanvasLayer HUD with Labels, AnimatedSprite2D, generated sounds,
//! procedural textures and the input action map.
//!
//! Run with: `cargo run --example coin_collector`
//! Controls: arrows / WASD to move, Esc to quit.

use rge::prelude::*;

const WORLD: Vec2 = Vec2::new(1600.0, 1000.0);
const SAMPLE_RATE: u32 = 44_100;

/// Sounds generated at startup and shared by scripts.
#[derive(Clone, Copy)]
struct Sounds {
    coin: SoundId,
    hit: SoundId,
    spawn: SoundId,
}

// ---------------------------------------------------------------------------
// Player
// ---------------------------------------------------------------------------

struct Player {
    speed: f32,
}

impl Script for Player {
    fn ready(&mut self, ctx: &mut Ctx) {
        // Listen to our own Area2D overlaps.
        let me = ctx.id;
        ctx.connect(me, "area_entered", "on_area_entered");
    }

    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let dir = ctx
            .input()
            .get_vector("ui_left", "ui_right", "ui_up", "ui_down");
        let pos =
            (ctx.position() + dir * self.speed * delta).clamp(Vec2::splat(20.0), WORLD - 20.0);
        ctx.set_position(pos);
        if dir != Vec2::ZERO {
            ctx.node().transform.rotation = dir.to_angle();
        }
    }

    fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
        if ctx.input().is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        if method != "on_area_entered" {
            return;
        }
        let Some(other) = args.first().and_then(Variant::as_node) else {
            return;
        };
        let Some(node) = ctx.tree.node(other) else {
            return;
        };
        if node.is_in_group("coins") {
            ctx.tree.queue_free(other);
            ctx.emit_signal("coin_collected", []);
        } else if node.is_in_group("enemies") {
            ctx.emit_signal("hit", []);
        }
    }
}

// ---------------------------------------------------------------------------
// Enemy
// ---------------------------------------------------------------------------

struct Enemy {
    speed: f32,
}

impl Script for Enemy {
    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let Some(player) = ctx.tree.get_nodes_in_group("player").first().copied() else {
            return;
        };
        let target = ctx.tree.global_transform(player).translation;
        let to_player = target - ctx.global_position();
        ctx.translate(to_player.normalize_or_zero() * self.speed * delta);
        ctx.rotate(delta * 3.0);
    }
}

// ---------------------------------------------------------------------------
// Game manager
// ---------------------------------------------------------------------------

struct Game {
    score: u32,
    best: u32,
    rng: u64,
    coin_sheet: TextureId,
    sounds: Sounds,
}

impl Game {
    fn random(&mut self) -> f32 {
        // xorshift64*: tiny, deterministic and good enough for spawning.
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn random_point(&mut self) -> Vec2 {
        vec2(
            60.0 + self.random() * (WORLD.x - 120.0),
            60.0 + self.random() * (WORLD.y - 120.0),
        )
    }

    fn update_hud(&self, ctx: &mut Ctx) {
        ctx.set_text("Hud/Score", format!("Score: {}", self.score));
        ctx.set_text("Hud/Best", format!("Best: {}", self.best));
    }

    fn show_message(&self, ctx: &mut Ctx, text: &str) {
        ctx.set_text("Hud/Message", text);
        if let Some(timer) = ctx.get_node("MessageTimer") {
            ctx.tree.start_timer(timer, None);
        }
    }

    fn spawn_coin(&mut self, ctx: &mut Ctx) {
        let Some(coins) = ctx.get_node("Coins") else {
            return;
        };
        if ctx.tree.node(coins).map_or(0, |n| n.children().len()) >= 12 {
            return;
        }
        let pos = self.random_point();
        let id = ctx.tree.add_child(
            coins,
            Node::area("Coin", Shape2D::Circle { radius: 14.0 })
                .with_position(pos)
                .with_group("coins")
                .with_child(
                    Node::animated_sprite("Sprite", self.coin_sheet, vec2(28.0, 28.0), 8, 1)
                        .with_animation("spin", [0, 1, 2, 3, 4, 5, 6, 7], 12.0, true),
                ),
        );
        // Start each coin at a different frame so they do not spin in sync.
        let start = (self.random() * 8.0) as usize;
        if let Some(NodeKind::AnimatedSprite2D(s)) = ctx
            .tree
            .get_node_from(id, "Sprite")
            .and_then(|s| ctx.tree.node_mut(s))
            .map(|n| &mut n.kind)
        {
            s.frame = start.min(7);
        }
    }

    fn spawn_enemy(&mut self, ctx: &mut Ctx) {
        let Some(enemies) = ctx.get_node("Enemies") else {
            return;
        };
        let player_pos = ctx
            .get_node("Player")
            .map(|p| ctx.tree.global_transform(p).translation)
            .unwrap_or(WORLD * 0.5);
        // Never spawn right on top of the player.
        let mut pos = self.random_point();
        while pos.distance(player_pos) < 350.0 {
            pos = self.random_point();
        }
        let speed = 90.0 + self.score as f32 * 4.0;
        ctx.tree.add_child(
            enemies,
            Node::area(
                "Enemy",
                Shape2D::Rect {
                    size: vec2(30.0, 30.0),
                },
            )
            .with_position(pos)
            .with_group("enemies")
            .with_script(Enemy { speed })
            .with_child(
                Node::rect("Body", vec2(30.0, 30.0), Color::hex(0xef5350))
                    .with_position(vec2(-15.0, -15.0)),
            ),
        );
        ctx.tree.audio.play_with(self.sounds.spawn, -8.0, 1.0);
    }

    fn reset(&mut self, ctx: &mut Ctx) {
        for id in ctx.tree.get_nodes_in_group("enemies") {
            ctx.tree.queue_free(id);
        }
        if let Some(player) = ctx.get_node("Player") {
            ctx.tree.node_mut(player).unwrap().transform.position = WORLD * 0.5;
        }
        self.score = 0;
        self.update_hud(ctx);
        self.spawn_enemy(ctx);
    }
}

impl Script for Game {
    fn ready(&mut self, ctx: &mut Ctx) {
        // Children are ready before their parent, so they can be wired up here.
        let player = ctx.get_node("Player").expect("Player exists");
        let spawn_timer = ctx.get_node("SpawnTimer").expect("SpawnTimer exists");
        let message_timer = ctx.get_node("MessageTimer").expect("MessageTimer exists");
        ctx.connect(player, "coin_collected", "on_coin_collected");
        ctx.connect(player, "hit", "on_player_hit");
        ctx.connect(spawn_timer, "timeout", "on_spawn_timer");
        ctx.connect(message_timer, "timeout", "on_message_timeout");

        for _ in 0..6 {
            self.spawn_coin(ctx);
        }
        self.spawn_enemy(ctx);
        self.update_hud(ctx);
        self.show_message(ctx, "Collect the coins!");
        log::info!("scene ready:\n{}", ctx.tree.tree_string());
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, _args: &[Variant]) {
        match method {
            "on_coin_collected" => {
                self.score += 1;
                self.best = self.best.max(self.score);
                // Pitch rises a little with every coin.
                let pitch = 1.0 + (self.score % 10) as f32 * 0.05;
                ctx.tree.audio.play_with(self.sounds.coin, -4.0, pitch);
                self.update_hud(ctx);
                if self.score.is_multiple_of(5) {
                    self.spawn_enemy(ctx);
                    self.show_message(ctx, "A new enemy appeared!");
                }
            }
            "on_player_hit" => {
                log::info!("caught! final score {}", self.score);
                ctx.play_sound(self.sounds.hit);
                let text = format!("Caught! You scored {}", self.score);
                self.show_message(ctx, &text);
                self.reset(ctx);
            }
            "on_spawn_timer" => self.spawn_coin(ctx),
            "on_message_timeout" => ctx.set_text("Hud/Message", ""),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Generated assets
// ---------------------------------------------------------------------------

/// An 8-frame spinning coin sheet (8 cells of 16x16), drawn in code.
fn coin_sheet() -> (u32, u32, Vec<u8>) {
    const CELL: u32 = 16;
    const FRAMES: u32 = 8;
    let (w, h) = (CELL * FRAMES, CELL);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for f in 0..FRAMES {
        // The coin's visible width follows |cos| as it spins.
        let squash = (f as f32 / FRAMES as f32 * std::f32::consts::PI)
            .cos()
            .abs()
            .max(0.15);
        for y in 0..CELL {
            for x in 0..CELL {
                let p = vec2((x as f32 - 7.5) / squash, y as f32 - 7.5);
                let d = p.length();
                let px = if d > 7.6 {
                    continue;
                } else if d > 6.2 {
                    [184, 120, 20, 255]
                } else if p.x.abs() < 1.2 / squash.max(0.5) && (4..12).contains(&y) {
                    [255, 245, 170, 255]
                } else {
                    [255, 196, 40, 255]
                };
                let i = ((y * w + f * CELL + x) * 4) as usize;
                rgba[i..i + 4].copy_from_slice(&px);
            }
        }
    }
    (w, h, rgba)
}

fn make_sounds(tree: &mut SceneTree) -> Sounds {
    Sounds {
        coin: tree.audio.load_pcm(
            SAMPLE_RATE,
            synth::sweep(SAMPLE_RATE, 0.12, 990.0, 1760.0, true),
        ),
        hit: tree
            .audio
            .load_pcm(SAMPLE_RATE, synth::noise(SAMPLE_RATE, 0.35, 42)),
        spawn: tree.audio.load_pcm(
            SAMPLE_RATE,
            synth::sweep(SAMPLE_RATE, 0.25, 220.0, 110.0, true),
        ),
    }
}

// ---------------------------------------------------------------------------
// Scene setup
// ---------------------------------------------------------------------------

fn main() {
    let config = AppConfig::new("Coin Collector").with_size(1024, 640);
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x101018);
        let (w, h, pixels) = coin_sheet();
        let coin_sheet = tree.textures.create_rgba(w, h, pixels, true);
        let floor = tree
            .textures
            .checkerboard(64, 32, [40, 44, 60, 255], [34, 37, 52, 255]);
        let sounds = make_sounds(tree);

        let root = tree.root();
        tree.add_child(
            root,
            Node::node2d("Game")
                .with_script(Game {
                    score: 0,
                    best: 0,
                    rng: 0x9e37_79b9_7f4a_7c15,
                    coin_sheet,
                    sounds,
                })
                .with_children([
                    // Floor: one big sprite repeating a 64px checker texture.
                    Node::sprite("Floor", floor, WORLD)
                        .with_tiling(WORLD / 64.0)
                        .with_position(WORLD * 0.5)
                        .with_z_index(-10),
                    Node::node2d("Coins"),
                    Node::node2d("Enemies").with_z_index(2),
                    Node::area("Player", Shape2D::Circle { radius: 18.0 })
                        .with_position(WORLD * 0.5)
                        .with_z_index(1)
                        .with_group("player")
                        .with_script(Player { speed: 320.0 })
                        .with_children([
                            Node::circle("Body", 18.0, Color::hex(0x4fc3f7)),
                            Node::circle("Eye", 5.0, Color::WHITE).with_position(vec2(9.0, 0.0)),
                            Node::camera("Camera"),
                        ]),
                    Node::timer("SpawnTimer", 1.2, false, true),
                    Node::timer("MessageTimer", 2.0, true, false),
                    // HUD: drawn in screen space, ignoring the camera.
                    Node::canvas_layer("Hud", 1).with_children([
                        Node::rect("Panel", vec2(170.0, 66.0), Color::rgba(0.0, 0.0, 0.0, 0.45))
                            .with_position(vec2(12.0, 12.0)),
                        Node::label("Score", "", 26.0, Color::hex(0xffd54f))
                            .with_position(vec2(24.0, 16.0)),
                        Node::label("Best", "", 18.0, Color::hex(0xb0bec5))
                            .with_position(vec2(24.0, 48.0)),
                        Node::label("Message", "", 30.0, Color::WHITE)
                            .with_align(HAlign::Center)
                            .with_anchor(vec2(0.5, 1.0))
                            .with_position(vec2(0.0, -80.0)),
                    ]),
                ]),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

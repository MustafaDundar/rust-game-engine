//! Coin Collector — a tiny game that exercises most engine features:
//! scene tree, scripts, signals, Timer, Area2D overlaps, groups, Camera2D,
//! procedural textures and the input action map.
//!
//! Run with: `cargo run --example coin_collector`
//! Controls: arrows / WASD to move, Esc to quit.

use rge::prelude::*;

const WORLD: Vec2 = Vec2::new(1600.0, 1000.0);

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
// Coin & Enemy
// ---------------------------------------------------------------------------

struct Coin {
    phase: f32,
}

impl Script for Coin {
    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        self.phase += delta * 4.0;
        let s = 1.0 + self.phase.sin() * 0.12;
        ctx.node().transform.scale = Vec2::splat(s);
    }
}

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
    coin_texture: TextureId,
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

    fn update_title(&self, ctx: &mut Ctx) {
        ctx.tree.set_window_title(format!(
            "Coin Collector — score {}  |  best {}",
            self.score, self.best
        ));
    }

    fn spawn_coin(&mut self, ctx: &mut Ctx) {
        let Some(coins) = ctx.get_node("Coins") else {
            return;
        };
        if ctx.tree.node(coins).map_or(0, |n| n.children().len()) >= 12 {
            return;
        }
        let pos = self.random_point();
        let phase = self.random() * 6.0;
        ctx.tree.add_child(
            coins,
            Node::area("Coin", Shape2D::Circle { radius: 14.0 })
                .with_position(pos)
                .with_group("coins")
                .with_script(Coin { phase })
                .with_child(Node::sprite("Sprite", self.coin_texture, vec2(28.0, 28.0))),
        );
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
    }

    fn reset(&mut self, ctx: &mut Ctx) {
        for id in ctx.tree.get_nodes_in_group("enemies") {
            ctx.tree.queue_free(id);
        }
        if let Some(player) = ctx.get_node("Player") {
            ctx.tree.node_mut(player).unwrap().transform.position = WORLD * 0.5;
        }
        self.score = 0;
        self.update_title(ctx);
        self.spawn_enemy(ctx);
    }
}

impl Script for Game {
    fn ready(&mut self, ctx: &mut Ctx) {
        // Children are ready before their parent, so they can be wired up here.
        let player = ctx.get_node("Player").expect("Player exists");
        let timer = ctx.get_node("SpawnTimer").expect("SpawnTimer exists");
        ctx.connect(player, "coin_collected", "on_coin_collected");
        ctx.connect(player, "hit", "on_player_hit");
        ctx.connect(timer, "timeout", "on_spawn_timer");

        for _ in 0..6 {
            self.spawn_coin(ctx);
        }
        self.spawn_enemy(ctx);
        self.update_title(ctx);
        log::info!("scene ready:\n{}", ctx.tree.tree_string());
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, _args: &[Variant]) {
        match method {
            "on_coin_collected" => {
                self.score += 1;
                self.best = self.best.max(self.score);
                self.update_title(ctx);
                if self.score.is_multiple_of(5) {
                    self.spawn_enemy(ctx);
                }
            }
            "on_player_hit" => {
                log::info!("caught! final score {}", self.score);
                self.reset(ctx);
            }
            "on_spawn_timer" => self.spawn_coin(ctx),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Scene setup
// ---------------------------------------------------------------------------

/// A 16x16 pixel-art coin generated in code.
fn coin_pixels() -> Vec<u8> {
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let d = vec2(x as f32 - 7.5, y as f32 - 7.5).length();
            let px = if d > 7.6 {
                [0, 0, 0, 0]
            } else if d > 6.2 {
                [184, 120, 20, 255]
            } else if (x == 6 || x == 7) && (4..12).contains(&y) {
                [255, 245, 170, 255]
            } else {
                [255, 196, 40, 255]
            };
            rgba.extend_from_slice(&px);
        }
    }
    rgba
}

fn main() {
    let config = AppConfig::new("Coin Collector").with_size(1024, 640);
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x101018);
        let coin_texture = tree.textures.create_rgba(16, 16, coin_pixels(), true);
        let floor = tree
            .textures
            .checkerboard(64, 32, [40, 44, 60, 255], [34, 37, 52, 255]);

        let root = tree.root();
        tree.add_child(
            root,
            Node::node2d("Game")
                .with_script(Game {
                    score: 0,
                    best: 0,
                    rng: 0x9e37_79b9_7f4a_7c15,
                    coin_texture,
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
                ]),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

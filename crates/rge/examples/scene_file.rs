//! Scene files — the whole level lives in `examples/scenes/*.ron`.
//!
//! Shows `PackedScene` loading, sub-scene instancing (coins, torches), scripts
//! registered by name, metadata read by scripts, CPUParticles2D (fire,
//! fountain, bursts), one-way platforms, 2D lighting (CanvasModulate night with
//! PointLight2D torches, moon and lantern), and saving the live tree back to RON.
//!
//! Run with: `cargo run --example scene_file`
//! The scene editor runs the scene that is open in it with the command
//! `cargo run -p rge --example scene_file`: it is in the variable `RGE_SCENE`.
//! Controls: A/D move, Space jump, Down+Space drop through a ledge,
//! L lights on/off, R reload the level from disk (it also reloads by itself when a .ron file is saved), Esc quit. "Save scene" writes the live tree.

use std::path::PathBuf;

use rge::prelude::*;
use rge::rge_core::{FileWatcher, PackedScene};

fn scenes_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/scenes"))
}

/// The scene to play: the one the editor runs, or the level.
fn level_path() -> PathBuf {
    match std::env::var_os("RGE_SCENE") {
        Some(path) => PathBuf::from(path),
        None => scenes_dir().join("level.ron"),
    }
}

const SOLID: u32 = 0b01;
const LEDGES: u32 = 0b10;

// ---------------------------------------------------------------------------
// Scripts referenced by name from the .ron files
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Player {
    drop_timer: f32,
}

impl Script for Player {
    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        // Tunable from level.ron without recompiling.
        let speed = ctx.meta_f32("speed", 250.0);
        let jump = ctx.meta_f32("jump", 600.0);

        let input = ctx.input();
        let dir = input.get_axis("ui_left", "ui_right");
        let jump_pressed = input.is_action_just_pressed("jump");
        let down = input.is_action_pressed("ui_down");

        self.drop_timer = (self.drop_timer - delta).max(0.0);
        let body = ctx.body();
        body.velocity.x = dir * speed;
        body.velocity.y = (body.velocity.y + 1500.0 * delta).min(900.0);
        if jump_pressed && body.is_on_floor() {
            if down {
                // Stop colliding with the ledge layer for a moment to fall through.
                self.drop_timer = 0.25;
            } else {
                body.velocity.y = -jump;
            }
        }
        body.collision_mask = if self.drop_timer > 0.0 {
            SOLID
        } else {
            SOLID | LEDGES
        };
        ctx.move_and_slide(delta);

        if ctx.position().y > 900.0 {
            ctx.set_position(vec2(200.0, 540.0));
        }
    }
}

/// Coins spawn a particle burst (another scene) and free themselves.
struct Coin {
    burst: PackedScene,
}

impl Script for Coin {
    fn ready(&mut self, ctx: &mut Ctx) {
        let me = ctx.id;
        ctx.connect(me, "body_entered", "on_body");
        // Bob up and down forever.
        ctx.create_tween()
            .set_trans(Trans::Sine)
            .tween_property(me, "position:y", -6.0, 0.6)
            .as_relative()
            .tween_property(me, "position:y", 6.0, 0.6)
            .as_relative()
            .set_loops(0);
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let Some(body) = args.first().and_then(Variant::as_node) else {
            return;
        };
        if method != "on_body" || !ctx.tree.node(body).is_some_and(|n| n.is_in_group("player")) {
            return;
        }
        let at = ctx.global_position();
        let parent = ctx
            .tree
            .node(ctx.id)
            .and_then(|n| n.parent())
            .expect("coin has a parent");
        match self.burst.instantiate(ctx.tree) {
            Ok(burst) => {
                ctx.tree.add_child(parent, burst.with_position(at));
            }
            Err(e) => log::error!("{e}"),
        }
        ctx.emit_signal("collected", []);
        ctx.queue_free();
    }
}

/// Frees its node when it emits `finished` (one-shot particles).
#[derive(Default)]
struct AutoFree;

impl Script for AutoFree {
    fn ready(&mut self, ctx: &mut Ctx) {
        let me = ctx.id;
        ctx.connect(me, "finished", "free");
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, _args: &[Variant]) {
        if method == "free" {
            ctx.queue_free();
        }
    }
}

// ---------------------------------------------------------------------------
// Game: loads/reloads/saves the level and keeps score.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Game {
    level: Option<NodeId>,
    coins: u32,
    watcher: Option<FileWatcher>,
}

impl Game {
    fn hud(&self, ctx: &mut Ctx, label: &str, text: impl Into<String>) {
        let Some(level) = self.level else { return };
        if let Some(id) = ctx.tree.get_node_from(level, &format!("Hud/{label}"))
            && let Some(NodeKind::Label { text: t, .. }) =
                ctx.tree.node_mut(id).map(|n| &mut n.kind)
        {
            *t = text.into();
        }
    }

    fn load_level(&mut self, ctx: &mut Ctx) {
        if let Some(old) = self.level.take() {
            ctx.tree.queue_free(old);
        }
        let me = ctx.id;
        let path = level_path();
        // Watch the level and every file it uses, to reload when one is saved.
        let mut files = PackedScene::load(&path)
            .map(|s| s.dependencies())
            .unwrap_or_default();
        files.push(path.clone());
        self.watcher = Some(FileWatcher::new(files));
        match ctx.tree.load_scene(me, &path) {
            Ok(level) => {
                self.level = Some(level);
                self.coins = 0;
                for coin in ctx.tree.get_nodes_in_group("coins") {
                    if ctx.tree.is_ancestor_of(level, coin) {
                        ctx.connect(coin, "collected", "on_coin");
                    }
                }
                if let Some(save) = ctx.tree.get_node_from(level, "Hud/Save") {
                    ctx.connect(save, "pressed", "on_save");
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.hud(ctx, "Message", format!("Loaded {name}"));
            }
            // A typo in the file shows up in the log instead of crashing the game.
            Err(e) => log::error!("could not load level: {e}"),
        }
    }
}

impl Script for Game {
    fn ready(&mut self, ctx: &mut Ctx) {
        self.load_level(ctx);
    }

    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        let changed = self
            .watcher
            .as_mut()
            .is_some_and(|w| !w.poll(delta).is_empty());
        if changed || ctx.input().is_key_just_pressed(Key::R) {
            self.load_level(ctx);
        }
        if ctx.input().is_key_just_pressed(Key::L) {
            // Hiding the CanvasModulate and the lights shows the unlit scene.
            for id in ctx.tree.get_nodes_in_group("lighting") {
                if let Some(node) = ctx.tree.node_mut(id) {
                    node.visible = !node.visible;
                }
            }
        }
        if ctx.input().is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, _args: &[Variant]) {
        match method {
            "on_coin" => {
                self.coins += 1;
                self.hud(ctx, "Score", format!("Coins: {}", self.coins));
            }
            "on_save" => {
                let Some(level) = self.level else { return };
                let out = std::env::temp_dir().join("rge_saved_level.ron");
                let folder = level_path().parent().map(PathBuf::from);
                let result = PackedScene::pack(ctx.tree, level, folder.unwrap_or_default())
                    .ok_or_else(|| "level is gone".to_string())
                    .and_then(|scene| scene.save(&out).map_err(|e| e.to_string()));
                let msg = match result {
                    Ok(()) => format!("Saved to {}", out.display()),
                    Err(e) => format!("Save failed: {e}"),
                };
                log::info!("{msg}");
                self.hud(ctx, "Message", msg);
            }
            _ => {}
        }
    }
}

// `tests/golden.rs` draws this example too, without a window.
pub fn config() -> AppConfig {
    AppConfig::new("RGE Scene File").with_size(1024, 640)
}

pub fn setup(tree: &mut SceneTree) {
    tree.clear_color = Color::hex(0x0b1d33);
    tree.input.add_action("jump", [Key::Space, Key::W, Key::Up]);

    // Scene files refer to scripts by these names.
    let burst = PackedScene::load(scenes_dir().join("burst.ron")).expect("burst.ron");
    tree.scripts.register::<Player>("Player");
    tree.scripts.register::<AutoFree>("AutoFree");
    tree.scripts.register_with("Coin", move || Coin {
        burst: burst.clone(),
    });

    let root = tree.root();
    tree.add_child(root, Node::node("Game").with_script(Game::default()));
}

fn main() {
    // Browsers have no filesystem: ship the scene files inside the binary.
    #[cfg(target_arch = "wasm32")]
    rge::embed_files!(
        "examples/scenes/level.ron",
        "examples/scenes/coin.ron",
        "examples/scenes/torch.ron",
        "examples/scenes/burst.ron",
    );
    if let Err(e) = rge::run(config(), setup) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

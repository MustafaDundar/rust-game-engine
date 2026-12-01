//! Tilemap — a level drawn with TileMapLayer from `examples/scenes/tile_level.ron`.
//!
//! Shows terrain auto-tiling, merged tile collision, jump-through planks, a
//! decoration layer, spike tiles checked from script, painting tiles with the
//! mouse at runtime, and hot reloading: save the .ron file while the game runs
//! and the level reloads automatically.
//!
//! Run with: `cargo run --example tilemap`

use std::path::PathBuf;

use rge::prelude::*;
use rge::rge_core::{FileWatcher, PackedScene};

fn scenes_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/scenes"))
}

// ---------------------------------------------------------------------------
// Player
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Player {
    drop_timer: f32,
    air_time: f32,
}

impl Player {
    fn respawn(&self, ctx: &mut Ctx, why: &str) {
        ctx.set_position(vec2(150.0, 440.0));
        ctx.body().velocity = Vec2::ZERO;
        ctx.emit_signal("died", [Variant::from(why)]);
    }
}

impl Script for Player {
    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let speed = ctx.meta_f32("speed", 280.0);
        let jump = ctx.meta_f32("jump", 620.0);
        let input = ctx.input();
        let dir = input.get_axis("ui_left", "ui_right");
        let jump_pressed = input.is_action_just_pressed("jump");
        let jump_held = input.is_action_pressed("jump");
        let down = input.is_action_pressed("ui_down");

        self.drop_timer = (self.drop_timer - delta).max(0.0);
        let body = ctx.body();
        self.air_time = if body.is_on_floor() {
            0.0
        } else {
            self.air_time + delta
        };
        body.velocity.x = dir * speed;
        body.velocity.y = (body.velocity.y + 1600.0 * delta).min(950.0);
        if jump_pressed && self.air_time < 0.1 {
            if down {
                // Ignore one-way tiles for a moment. Planks are one-way tiles on the
                // same layer as solid ground, so drop by skipping one-way collisions.
                self.drop_timer = 0.2;
            } else {
                body.velocity.y = -jump;
                self.air_time = 1.0;
            }
        }
        if !jump_held && body.velocity.y < 0.0 {
            body.velocity.y *= 0.6;
        }
        if self.drop_timer > 0.0 {
            // Nudge down through the plank: one-way tiles let bodies through from inside.
            ctx.translate(vec2(0.0, 2.0));
        }
        ctx.move_and_slide(delta);

        // Spike tiles have no collision: look up the tile under our feet instead.
        let feet = ctx.global_position() + vec2(0.0, 12.0);
        if let Some(hazards) = ctx.get_node("../Hazards") {
            let local = ctx
                .tree
                .global_transform(hazards)
                .inverse()
                .transform_point2(feet);
            if let Some(map) = ctx.tree.tilemap(hazards)
                && map.get_cell(map.local_to_map(local)).is_some()
            {
                self.respawn(ctx, "Ouch! Spikes.");
                return;
            }
        }
        if ctx.position().y > 1000.0 {
            self.respawn(ctx, "You fell!");
        }
    }
}

// ---------------------------------------------------------------------------
// Camera following the player, clamped to the Ground layer's used area.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct FollowCamera;

impl Script for FollowCamera {
    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        let (Some(player), Some(ground)) = (ctx.get_node("../Player"), ctx.get_node("../Ground"))
        else {
            return;
        };
        let target = ctx.tree.global_transform(player).translation;
        let g = ctx.tree.global_transform(ground);
        let Some(((x0, y0), (x1, y1))) = ctx.tree.tilemap(ground).and_then(|t| t.used_rect())
        else {
            return;
        };
        let tile = ctx.tree.tilemap(ground).unwrap().tile_size();
        let world_min = g.transform_point2(vec2(x0 as f32, y0 as f32) * tile);
        let world_max = g.transform_point2(vec2(x1 as f32, y1 as f32) * tile);
        let half = ctx.tree.viewport_size() * 0.5;
        let target = target.clamp(world_min + half, (world_max - half).max(world_min + half));
        let t = 1.0 - (-10.0 * delta).exp();
        let pos = ctx.position();
        ctx.set_position(pos + (target - pos) * t);
    }
}

// ---------------------------------------------------------------------------
// Coins (gems) from coin.ron, with a sparkle burst
// ---------------------------------------------------------------------------

struct Coin {
    burst: PackedScene,
}

impl Script for Coin {
    fn ready(&mut self, ctx: &mut Ctx) {
        let me = ctx.id;
        ctx.connect(me, "body_entered", "on_body");
        ctx.create_tween()
            .set_trans(Trans::Sine)
            .tween_property(me, "position:y", -5.0, 0.5)
            .as_relative()
            .tween_property(me, "position:y", 5.0, 0.5)
            .as_relative()
            .set_loops(0);
    }

    fn on_signal(&mut self, ctx: &mut Ctx, _method: &str, args: &[Variant]) {
        let Some(body) = args.first().and_then(Variant::as_node) else {
            return;
        };
        if !ctx.tree.node(body).is_some_and(|n| n.is_in_group("player")) {
            return;
        }
        let at = ctx.global_position();
        let parent = ctx
            .tree
            .node(ctx.id)
            .and_then(|n| n.parent())
            .expect("parent");
        if let Ok(burst) = self.burst.instantiate(ctx.tree) {
            ctx.tree.add_child(parent, burst.with_position(at));
        }
        ctx.emit_signal("collected", []);
        ctx.queue_free();
    }
}

#[derive(Default)]
struct AutoFree;

impl Script for AutoFree {
    fn ready(&mut self, ctx: &mut Ctx) {
        let me = ctx.id;
        ctx.connect(me, "finished", "free");
    }
    fn on_signal(&mut self, ctx: &mut Ctx, _method: &str, _args: &[Variant]) {
        ctx.queue_free();
    }
}

// ---------------------------------------------------------------------------
// Game: loading, hot reload, painting tiles, HUD
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Game {
    level: Option<NodeId>,
    gems: u32,
    watcher: Option<FileWatcher>,
}

impl Game {
    fn path() -> PathBuf {
        scenes_dir().join("tile_level.ron")
    }

    fn node(&self, ctx: &Ctx, path: &str) -> Option<NodeId> {
        ctx.tree.get_node_from(self.level?, path)
    }

    fn text(&self, ctx: &mut Ctx, label: &str, text: impl Into<String>) {
        if let Some(id) = self.node(ctx, &format!("Hud/{label}"))
            && let Some(NodeKind::Label { text: t, .. }) =
                ctx.tree.node_mut(id).map(|n| &mut n.kind)
        {
            *t = text.into();
        }
    }

    fn load(&mut self, ctx: &mut Ctx, message: &str) {
        let scene = match PackedScene::load(Self::path()) {
            Ok(s) => s,
            Err(e) => {
                // Keep playing the old level if the edited file has a mistake.
                log::error!("{e}");
                self.text(ctx, "Message", format!("Error: {e}"));
                return;
            }
        };
        let me = ctx.id;
        let level = match ctx.tree.instantiate_scene(me, &scene) {
            Ok(l) => l,
            Err(e) => {
                log::error!("{e}");
                self.text(ctx, "Message", format!("Error: {e}"));
                return;
            }
        };
        if let Some(old) = self.level.replace(level) {
            ctx.tree.queue_free(old);
        }
        // Watch the level and everything it uses (sub-scenes, the tileset image).
        let mut files = scene.dependencies();
        files.push(Self::path());
        self.watcher = Some(FileWatcher::new(files));

        self.gems = 0;
        for gem in ctx.tree.get_nodes_in_group("coins") {
            if ctx.tree.is_ancestor_of(level, gem) {
                ctx.connect(gem, "collected", "on_gem");
            }
        }
        if let Some(player) = self.node(ctx, "Player") {
            ctx.connect(player, "died", "on_died");
        }
        self.text(ctx, "Message", message);
    }

    fn paint(&mut self, ctx: &mut Ctx) {
        let Some(ground) = self.node(ctx, "Ground") else {
            return;
        };
        let world = ctx.tree.global_mouse_position();
        let g = ctx.tree.global_transform(ground);
        let local = g.inverse().transform_point2(world);
        let Some(map) = ctx.tree.tilemap(ground) else {
            return;
        };
        let cell = map.local_to_map(local);
        let cell_corner = g.transform_point2(vec2(cell.0 as f32, cell.1 as f32) * map.tile_size());
        let info = match (map.get_cell_terrain(cell), map.get_cell(cell)) {
            (Some(t), _) => t.to_owned(),
            (None, Some((x, y))) => format!("tile ({x}, {y})"),
            (None, None) => "empty".to_owned(),
        };
        self.text(
            ctx,
            "Cell",
            format!("cell ({}, {}): {info}", cell.0, cell.1),
        );
        if let Some(cursor) = self.node(ctx, "Cursor") {
            ctx.tree.node_mut(cursor).unwrap().transform.position = cell_corner;
        }

        let input = ctx.input();
        let left = input.is_mouse_button_pressed(MouseButton::Left);
        let right = input.is_mouse_button_pressed(MouseButton::Right);
        let shift = input.is_key_pressed(Key::LeftShift) || input.is_key_pressed(Key::RightShift);
        let map = ctx.tree.tilemap_mut(ground).unwrap();
        if left {
            let terrain = if shift { "stone" } else { "grass" };
            let t = map.tile_set.terrain_index(terrain).unwrap_or(0);
            if map.get_cell_terrain(cell) != Some(terrain) {
                map.set_cells_terrain(&[cell], t);
            }
        } else if right && map.get_cell(cell).is_some() {
            map.erase_cell(cell);
        }
    }
}

impl Script for Game {
    fn ready(&mut self, ctx: &mut Ctx) {
        self.load(ctx, "Loaded tile_level.ron");
    }

    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        if let Some(w) = &mut self.watcher
            && !w.poll(delta).is_empty()
        {
            self.load(ctx, "Reloaded: the file changed on disk");
        }
        self.paint(ctx);
        if ctx.input().is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        match method {
            "on_gem" => {
                self.gems += 1;
                self.text(ctx, "Gems", format!("Gems: {}", self.gems));
            }
            "on_died" => {
                let why = args
                    .first()
                    .and_then(Variant::as_str)
                    .unwrap_or("")
                    .to_owned();
                self.text(ctx, "Message", why);
            }
            _ => {}
        }
    }
}

fn main() {
    let config = AppConfig::new("RGE Tilemap").with_size(1024, 640);
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x7ec8e3);
        tree.input.add_action("jump", [Key::Space, Key::W, Key::Up]);
        let burst = PackedScene::load(scenes_dir().join("burst.ron")).expect("burst.ron");
        tree.scripts.register::<Player>("Player");
        tree.scripts.register::<FollowCamera>("FollowCamera");
        tree.scripts.register::<AutoFree>("AutoFree");
        tree.scripts.register_with("Coin", move || Coin {
            burst: burst.clone(),
        });
        let root = tree.root();
        tree.add_child(root, Node::node("Game").with_script(Game::default()));
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

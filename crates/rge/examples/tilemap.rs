//! Tilemap — a level drawn with TileMapLayer from `examples/scenes/tile_level.ron`.
//!
//! Shows terrain auto-tiling, a smoothed Camera2D with limits and shake, gamepad
//! support, the F3/F4 debug overlay, merged tile collision, jump-through planks, a
//! decoration layer with animated torches, spike and lava tiles found through their
//! custom data, painting tiles with the mouse at runtime, slimes that patrol with
//! RayCast2D, a night mode (N) where the terrain blocks the light of torches and
//! the player's lantern, and hot reloading: save the .ron file while the game
//! runs and the level reloads automatically.
//!
//! Run with: `cargo run --example tilemap`

use std::path::PathBuf;

use rge::prelude::*;
use rge::rge_core::{FileWatcher, PackedScene, ShadowFilter};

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
    /// Set by a slime that touched us; handled on our next physics frame.
    hurt: bool,
}

impl Player {
    fn respawn(&self, ctx: &mut Ctx, why: &str) {
        ctx.set_position(vec2(150.0, 440.0));
        ctx.body().velocity = Vec2::ZERO;
        if let Some(cam) = ctx
            .get_node("Camera")
            .and_then(|id| ctx.tree.camera_mut(id))
        {
            // Jump straight back instead of gliding across the level, then shake.
            cam.reset_smoothing();
            cam.shake(14.0, 0.35);
        }
        ctx.emit_signal("died", [Variant::from(why)]);
    }
}

impl Script for Player {
    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        if std::mem::take(&mut self.hurt) {
            self.respawn(ctx, "A slime got you! Jump on them instead.");
            return;
        }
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

        // Hazard tiles have no collision: read the "hazard" custom data of the
        // tile under our feet instead (set per tile in tile_level.ron).
        let feet = ctx.global_position() + vec2(0.0, 12.0);
        if let Some(hazards) = ctx.get_node("../Hazards") {
            let local = ctx
                .tree
                .global_transform(hazards)
                .inverse()
                .transform_point2(feet);
            let hazard = ctx.tree.tilemap(hazards).and_then(|map| {
                let message = map.get_cell_custom_data(map.local_to_map(local), "hazard")?;
                Some(message.as_str()?.to_owned()).filter(|m| !m.is_empty())
            });
            if let Some(message) = hazard {
                self.respawn(ctx, &message);
                return;
            }
        }
        if ctx.position().y > 1000.0 {
            self.respawn(ctx, "You fell!");
        }
    }
}

// ---------------------------------------------------------------------------
// Slime: walks until its rays see a wall or the end of the floor, then turns
// ---------------------------------------------------------------------------

struct Slime {
    dir: f32,
}

impl Default for Slime {
    fn default() -> Self {
        Self { dir: 1.0 }
    }
}

impl Slime {
    fn face(&self, ctx: &mut Ctx) {
        let d = self.dir;
        for (name, x) in [("Ledge", 14.0), ("Eye", 6.0), ("Shine", -5.0)] {
            if let Some(id) = ctx.get_node(name) {
                ctx.tree.node_mut(id).unwrap().transform.position.x = x * d;
            }
        }
        if let Some(r) = ctx.get_node("Wall").and_then(|id| ctx.tree.raycast_mut(id)) {
            r.target_position.x = 22.0 * d;
        }
    }
}

impl Script for Slime {
    fn ready(&mut self, ctx: &mut Ctx) {
        if let Some(hitbox) = ctx.get_node("Hitbox") {
            ctx.connect(hitbox, "body_entered", "on_touch");
        }
        self.face(ctx);
    }

    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        // Rays were updated at the start of this physics frame.
        let wall_ahead = ctx
            .raycast("Wall")
            .and_then(|r| r.collider())
            .is_some_and(|c| !ctx.tree.node(c).is_some_and(|n| n.is_in_group("player")));
        let floor_ahead = ctx.raycast("Ledge").is_some_and(|r| r.is_colliding());
        let speed = ctx.meta_f32("speed", 70.0);
        let body = ctx.body();
        if body.is_on_floor() && (wall_ahead || !floor_ahead || body.is_on_wall()) {
            self.dir = -self.dir;
            self.face(ctx);
        }
        let body = ctx.body();
        body.velocity.x = self.dir * speed;
        body.velocity.y = (body.velocity.y + 1600.0 * delta).min(950.0);
        ctx.move_and_slide(delta);
    }

    fn on_signal(&mut self, ctx: &mut Ctx, _method: &str, args: &[Variant]) {
        let Some(player) = args.first().and_then(Variant::as_node) else {
            return;
        };
        if !ctx
            .tree
            .node(player)
            .is_some_and(|n| n.is_in_group("player"))
        {
            return;
        }
        let above = ctx.tree.global_transform(player).translation.y < ctx.global_position().y - 8.0;
        let falling = ctx
            .tree
            .body_mut(player)
            .is_some_and(|b| b.velocity.y > 0.0);
        if above && falling {
            // Stomp: bounce the player and squash the slime.
            ctx.tree.body_mut(player).unwrap().velocity.y = -460.0;
            ctx.queue_free();
        } else if let Some(p) = ctx.script_of::<Player>(player) {
            p.hurt = true;
        }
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
    night: bool,
    torches: Vec<NodeId>,
    time: f32,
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
        self.add_torch_lights(ctx, level);
        self.set_night(ctx, self.night);
        self.text(ctx, "Message", message);
    }

    /// A shadow-casting light over every decoration tile whose custom data
    /// says `"light": true` (the animated torches).
    fn add_torch_lights(&mut self, ctx: &mut Ctx, level: NodeId) {
        self.torches.clear();
        let Some(decor) = self.node(ctx, "Decor") else {
            return;
        };
        let g = ctx.tree.global_transform(decor);
        let Some(map) = ctx.tree.tilemap(decor) else {
            return;
        };
        let spots: Vec<Vec2> = map
            .used_cells()
            .into_iter()
            .filter(|&c| {
                map.get_cell_custom_data(c, "light")
                    .is_some_and(|v| *v == Variant::Bool(true))
            })
            // The flame is near the top of the tile.
            .map(|c| g.transform_point2(map.map_to_local(c) + vec2(0.0, -4.0)))
            .collect();
        for (i, at) in spots.into_iter().enumerate() {
            let light = Node::point_light(format!("TorchLight{i}"), 200.0, Color::hex(0xffa64d))
                .with_position(at)
                .with_light(|l| {
                    l.energy = 1.5;
                    l.shadow_enabled = true;
                    l.shadow_filter = ShadowFilter::Pcf13;
                    l.shadow_filter_smooth = 4.0;
                })
                .with_group("night");
            let id = ctx.tree.add_child(level, light);
            self.torches.push(id);
        }
    }

    fn set_night(&mut self, ctx: &mut Ctx, night: bool) {
        self.night = night;
        // The sky is the clear color, which lighting doesn't touch.
        ctx.tree.clear_color = Color::hex(if night { 0x0b1020 } else { 0x7ec8e3 });
        for id in ctx.tree.get_nodes_in_group("night") {
            if let Some(n) = ctx.tree.node_mut(id) {
                n.visible = night;
            }
        }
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
        if ctx.input().is_key_just_pressed(Key::N) {
            let night = !self.night;
            self.set_night(ctx, night);
        }
        // Torches flicker: two waves at different speeds for each.
        self.time += delta;
        if self.night {
            for (i, &id) in self.torches.iter().enumerate() {
                let t = self.time + i as f32 * 1.7;
                if let Some(l) = ctx.tree.point_light_mut(id) {
                    l.energy = 1.5 + 0.15 * (t * 13.0).sin() + 0.1 * (t * 7.3).sin();
                }
            }
        }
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

// `tests/golden.rs` draws this example too, without a window.
pub fn config() -> AppConfig {
    AppConfig::new("RGE Tilemap").with_size(1024, 640)
}

pub fn setup(tree: &mut SceneTree) {
    tree.clear_color = Color::hex(0x7ec8e3);
    tree.input.add_action("jump", [Key::Space, Key::W, Key::Up]);
    tree.input.add_action("jump", [GamepadButton::South]);
    let burst = PackedScene::load(scenes_dir().join("burst.ron")).expect("burst.ron");
    tree.scripts.register::<Player>("Player");
    tree.scripts.register::<AutoFree>("AutoFree");
    tree.scripts.register::<Slime>("Slime");
    tree.scripts.register_with("Coin", move || Coin {
        burst: burst.clone(),
    });
    let root = tree.root();
    tree.add_child(root, Node::node("Game").with_script(Game::default()));
}

fn main() {
    // Browsers have no filesystem: ship the scene files inside the binary.
    // (Natively the real files are read, so hot reloading keeps working.)
    #[cfg(target_arch = "wasm32")]
    rge::embed_files!(
        "examples/scenes/tile_level.ron",
        "examples/scenes/coin.ron",
        "examples/scenes/slime.ron",
        "examples/scenes/burst.ron",
        "examples/assets/tileset.png",
    );
    if let Err(e) = rge::run(config(), setup) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

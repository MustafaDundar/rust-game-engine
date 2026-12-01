//! Path finding — Godot's AStarGrid2D over a TileMapLayer maze. Click to walk
//! there; the slimes chase you, finding a new way twice a second. Right-click
//! a cell to build or knock down a wall, and watch everyone take the new way.
//!
//! Run with: `cargo run --example pathfinding`
//! Controls: left click: walk · right click: wall on/off · D: diagonal mode ·
//! J: jump point search · Esc: quit

use rge::prelude::*;
use rge::rge_core::{
    AStarGrid2D, Affine2, DiagonalMode, Heuristic, TileChoice, TileCollision, TileMapLayer, TileSet,
};

const TILE: f32 = 32.0;
const SPEED: f32 = 170.0;
const ENEMY_SPEED: f32 = 95.0;

/// The maze: S stone wall, . floor, P player, E slime.
const MAZE: [&str; 15] = [
    "SSSSSSSSSSSSSSSSSSSSSSSSSSSSSS",
    "S.P..........S...............S",
    "S..SSSSSS....S....SSSSSSSS...S",
    "S.......S....S...........S...S",
    "S.......S........SSSSS...S...S",
    "SSSSS...S....S...S.......S..ES",
    "S.......SSSSSS...S...SSSSS...S",
    "S................S...........S",
    "S...SSSSSSSS.....SSSSSS..SSSSS",
    "S...S......S..E.......S......S",
    "S...S..SS..S.....S....S......S",
    "S......SS........S....SSSS...S",
    "S...SSSSSSSSSSS..S...........S",
    "S.E..............S......S....S",
    "SSSSSSSSSSSSSSSSSSSSSSSSSSSSSS",
];

fn cell_center(c: IVec2) -> Vec2 {
    (c.as_vec2() + 0.5) * TILE
}

fn cell_of(p: Vec2) -> IVec2 {
    (p / TILE).floor().as_ivec2()
}

/// A walker following a list of points.
#[derive(Default)]
struct Walker {
    path: Vec<Vec2>,
}

impl Walker {
    /// Moves `at` along the path by `step` pixels; returns the new position.
    fn advance(&mut self, mut at: Vec2, mut step: f32) -> Vec2 {
        while step > 0.0 && !self.path.is_empty() {
            let to = self.path[0];
            let d = at.distance(to);
            if d <= step {
                at = to;
                step -= d;
                self.path.remove(0);
            } else {
                at += (to - at) / d * step;
                step = 0.0;
            }
        }
        at
    }
}

struct Game {
    grid: AStarGrid2D,
    /// The map's transform: grid positions are in the map's own space.
    map: Affine2,
    player: Walker,
    enemies: Vec<(NodeId, Walker)>,
    repath: f32,
    caught: f32,
}

impl Game {
    fn new() -> Self {
        Self {
            grid: AStarGrid2D::new(),
            map: Affine2::IDENTITY,
            player: Walker::default(),
            enemies: Vec::new(),
            repath: 0.0,
            caught: 0.0,
        }
    }

    /// A path between two points in the world (empty if there is none). The
    /// partial path gets as close as it can when the goal is walled in.
    fn find(&mut self, from: Vec2, to: Vec2) -> Vec<Vec2> {
        let mut path = self.grid.get_point_path(cell_of(from), cell_of(to), true);
        if !path.is_empty() {
            path.remove(0); // the cell we are in
        }
        path.into_iter()
            .map(|p| self.map.transform_point2(p))
            .collect()
    }

    fn hud(&self, ctx: &mut Ctx, extra: &str) {
        let mode = match self.grid.diagonal_mode {
            DiagonalMode::Always => "always",
            DiagonalMode::Never => "never",
            DiagonalMode::AtLeastOneWalkable => "at least one walkable",
            DiagonalMode::OnlyIfNoObstacles => "only if no obstacles",
        };
        let jps = if self.grid.jumping_enabled {
            "on"
        } else {
            "off"
        };
        ctx.set_text(
            "Hud/Info",
            format!("Diagonals (D): {mode} · Jump points (J): {jps}{extra}"),
        );
    }

    fn set_diagonals(&mut self, mode: DiagonalMode) {
        self.grid.diagonal_mode = mode;
        // Octile distances fit 8 directions, Manhattan fits 4.
        let h = if mode == DiagonalMode::Never {
            Heuristic::Manhattan
        } else {
            Heuristic::Octile
        };
        self.grid.default_compute_heuristic = h;
        self.grid.default_estimate_heuristic = h;
    }
}

impl Script for Game {
    fn ready(&mut self, ctx: &mut Ctx) {
        let Some(map) = ctx.get_node("Maze") else {
            return;
        };
        self.grid = ctx.tree.tilemap(map).expect("maze").astar_grid(None);
        // Grid positions are cell centers in the map's space (16 px tiles);
        // the map is drawn at twice that size.
        self.map = ctx.tree.global_transform(map);
        self.set_diagonals(DiagonalMode::OnlyIfNoObstacles);
        for (y, row) in MAZE.iter().enumerate() {
            for (x, ch) in row.chars().enumerate() {
                let at = cell_center(IVec2::new(x as i32, y as i32));
                match ch {
                    'P' => {
                        if let Some(p) = ctx.get_node("Player") {
                            ctx.tree.node_mut(p).unwrap().transform.position = at;
                        }
                    }
                    'E' => {
                        let n = self.enemies.len();
                        let slime = Node::circle(format!("Slime{n}"), 12.0, Color::hex(0x6bd425))
                            .with_position(at)
                            .with_child(
                                Node::circle("Eye", 3.0, Color::hex(0x1d3557))
                                    .with_position(vec2(3.0, -3.0)),
                            );
                        let root = ctx.tree.root();
                        let id = ctx.tree.add_child(root, slime);
                        self.enemies.push((id, Walker::default()));
                    }
                    _ => {}
                }
            }
        }
        self.hud(ctx, "");
    }

    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        let input = ctx.input();
        let mouse = ctx.tree.global_mouse_position();
        let (left, right) = (
            input.is_mouse_button_just_pressed(MouseButton::Left),
            input.is_mouse_button_just_pressed(MouseButton::Right),
        );
        let (d, j) = (
            input.is_key_just_pressed(Key::D),
            input.is_key_just_pressed(Key::J),
        );
        if input.is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
        let Some(player) = ctx.get_node("Player") else {
            return;
        };
        let player_at = ctx.tree.global_transform(player).translation;

        if d {
            let next = match self.grid.diagonal_mode {
                DiagonalMode::OnlyIfNoObstacles => DiagonalMode::Never,
                DiagonalMode::Never => DiagonalMode::AtLeastOneWalkable,
                DiagonalMode::AtLeastOneWalkable => DiagonalMode::Always,
                DiagonalMode::Always => DiagonalMode::OnlyIfNoObstacles,
            };
            self.set_diagonals(next);
            self.hud(ctx, "");
        }
        if j {
            self.grid.jumping_enabled = !self.grid.jumping_enabled;
            self.hud(ctx, "");
        }
        if right {
            // Toggle a wall, in the tile map and in the grid.
            let c = cell_of(mouse);
            let inner =
                c.x > 0 && c.y > 0 && c.x < MAZE[0].len() as i32 - 1 && c.y < MAZE.len() as i32 - 1;
            if inner
                && cell_of(player_at) != c
                && let Some(map) = ctx.get_node("Maze")
            {
                let wall = !self.grid.is_point_solid(c);
                let layer = ctx.tree.tilemap_mut(map).unwrap();
                if wall {
                    layer.set_cells_terrain(&[(c.x, c.y)], 0);
                } else {
                    // The neighbors pick their edges again.
                    layer.erase_cell((c.x, c.y));
                }
                self.grid.set_point_solid(c, wall);
                self.repath = 0.0;
                if !self.player.path.is_empty() {
                    let goal = *self.player.path.last().unwrap();
                    self.player.path = self.find(player_at, goal);
                }
            }
        }
        if left {
            let path = self.find(player_at, mouse);
            let extra = if path.is_empty() && !self.grid.is_point_solid(cell_of(mouse)) {
                " · no way there"
            } else {
                ""
            };
            self.player.path = path;
            self.hud(ctx, extra);
        }

        // Move the player along its path, and draw what is left of it.
        let at = self.player.advance(player_at, SPEED * delta);
        ctx.tree.node_mut(player).unwrap().transform.position = at;
        if let Some(line) = ctx.get_node("Route")
            && let Some(NodeKind::Line2D(l)) = ctx.tree.node_mut(line).map(|n| &mut n.kind)
        {
            l.points = if self.player.path.is_empty() {
                Vec::new()
            } else {
                std::iter::once(at)
                    .chain(self.player.path.iter().copied())
                    .collect()
            };
        }

        // Slimes find a new way to the player twice a second.
        self.repath -= delta;
        let repath = self.repath <= 0.0;
        if repath {
            self.repath = 0.5;
        }
        let mut caught = false;
        for i in 0..self.enemies.len() {
            let id = self.enemies[i].0;
            let from = ctx.tree.global_transform(id).translation;
            if repath {
                let path = self.find(from, at);
                self.enemies[i].1.path = path;
            }
            let next = self.enemies[i].1.advance(from, ENEMY_SPEED * delta);
            ctx.tree.node_mut(id).unwrap().transform.position = next;
            caught |= next.distance(at) < 20.0;
        }
        self.caught = (self.caught - delta).max(0.0);
        if caught && self.caught == 0.0 {
            self.caught = 1.0;
            self.hud(ctx, " · caught! Run!");
        }
    }
}

fn main() {
    #[cfg(target_arch = "wasm32")]
    rge::embed_files!("examples/assets/tileset.png");
    let w = MAZE[0].len() as f32 * TILE;
    let h = MAZE.len() as f32 * TILE + 40.0;
    let config = AppConfig::new("RGE Path Finding")
        .with_size(w as u32, h as u32)
        .with_stretch(ContentScale::canvas_items(w, h));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x3b4a3f);
        let texture = tree
            .textures
            .load(
                concat!(env!("CARGO_MANIFEST_DIR"), "/examples/assets/tileset.png"),
                true,
            )
            .expect("tileset.png");
        let set = TileSet::new(texture, (16, 16), (8, 6)).with_terrain(
            "stone",
            (4, 0),
            TileCollision::Solid,
        );
        let mut layer = TileMapLayer::new(set);
        layer.fill_ascii(&MAZE, (0, 0), &[('S', TileChoice::Terrain("stone".into()))]);
        let root = tree.root();
        tree.add_child(
            root,
            Node::node("Game").with_script(Game::new()).with_children([
                // Tiles are 16 px drawn at 32: the map is scaled, so its
                // cells are 16 px in its own space and 32 px in the world.
                Node::tilemap("Maze", layer).with_scale(vec2(2.0, 2.0)),
                Node::line(
                    "Route",
                    Vec::new(),
                    4.0,
                    Color::hex(0xffd166).with_alpha(0.6),
                ),
                Node::circle("Player", 13.0, Color::hex(0xf4a261)).with_child(
                    Node::circle("Eye", 3.0, Color::hex(0x1d3557)).with_position(vec2(4.0, -3.0)),
                ),
                Node::canvas_layer("Hud", 1).with_child(
                    Node::label("Info", "", 18.0, Color::WHITE)
                        .with_anchor(vec2(0.0, 1.0))
                        .with_position(vec2(12.0, -32.0)),
                ),
            ]),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

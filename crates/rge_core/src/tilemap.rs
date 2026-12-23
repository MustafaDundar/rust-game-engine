//! Grid-based maps, modelled on Godot 4's `TileMapLayer` + `TileSet`.
//!
//! * Cells are addressed by integer map coordinates `(x, y)`.
//! * Each cell shows one tile from an atlas texture, picked by atlas coordinates.
//! * Tiles can be solid or one-way. Their collision is **merged into as few
//!   rectangles as possible**, which avoids "ghost collisions" where a body
//!   catches on the seams between neighbouring tiles.
//! * Terrains pick the right edge/corner tile automatically from the
//!   neighbours (Godot's "match sides" mode with a 4x4 block of 16 tiles).
//! * Tiles can be animated (frames laid out in the atlas after the tile, as
//!   in Godot's `TileSetAtlasSource`) and carry custom data that scripts read.

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use glam::Vec2;

use crate::boxes::{Blocks, Bounds};
use crate::{TextureId, Variant};

/// Map (cell) coordinates.
pub type Cell = (i32, i32);
/// Tile position inside the atlas, in tiles (not pixels).
pub type AtlasCoords = (u32, u32);

/// What a tile does to physics bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TileCollision {
    #[default]
    None,
    Solid,
    /// Only blocks bodies landing on top (jump-through).
    OneWay,
}

/// A terrain: 16 tiles laid out as a 4x4 block starting at `origin`.
///
/// The tile for a cell is chosen from which of its 4 neighbours share the
/// terrain, as a mask `N=1, E=2, S=4, W=8`; mask `m` is at `origin + (m % 4, m / 4)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Terrain {
    pub name: String,
    pub origin: AtlasCoords,
    pub collision: TileCollision,
    /// Its tiles block light from shadow-casting lights (whole tiles).
    pub occluder: bool,
}

impl Terrain {
    /// Whether an atlas tile is one of its 16.
    fn contains(&self, atlas: AtlasCoords) -> bool {
        let inside = |origin: u32, at: u32| at.checked_sub(origin).is_some_and(|d| d < 4);
        inside(self.origin.0, atlas.0) && inside(self.origin.1, atlas.1)
    }
}

/// How a tile blocks light (Godot's per-tile occluder polygons).
#[derive(Clone, Debug, PartialEq)]
pub enum TileOccluder {
    /// The whole tile. Edges shared with other whole-tile occluders are
    /// skipped, so a wall of tiles casts one shadow.
    Full,
    /// An outline in pixels, from the tile's top-left corner.
    Polygon(Vec<Vec2>),
}

/// The tiles a [`TileMapLayer`] can use.
#[derive(Clone, Debug, PartialEq)]
pub struct TileSet {
    pub texture: TextureId,
    /// Size of one tile in the atlas, in pixels.
    pub tile_size: (u32, u32),
    /// Size of the atlas, in tiles.
    pub atlas_size: (u32, u32),
    /// Collision per atlas tile. Tiles not listed have no collision.
    pub collisions: BTreeMap<AtlasCoords, TileCollision>,
    pub terrains: Vec<Terrain>,
    /// Animated tiles, by their first frame.
    pub animations: BTreeMap<AtlasCoords, TileAnimation>,
    /// Godot's custom data layers: a name and the value of tiles that don't set it.
    pub custom_data_layers: Vec<(String, Variant)>,
    /// Custom data set on single tiles.
    pub custom_data: BTreeMap<AtlasCoords, BTreeMap<String, Variant>>,
    /// Tiles that block light.
    pub occluders: BTreeMap<AtlasCoords, TileOccluder>,
    /// Lights whose `shadow_item_cull_mask` shares a bit with this cast
    /// shadows from these tiles (Godot's occlusion layer `light_mask`).
    pub occlusion_light_mask: u32,
    /// Which occluder edges cast (Godot's `OccluderPolygon2D.cull_mode`).
    /// Tile outlines run clockwise, so `CounterClockwise` keeps the tiles
    /// themselves lit and starts shadows behind them; `Disabled` (Godot's
    /// default) shades the tiles too.
    pub occlusion_cull_mode: crate::CullMode,
}

/// Whether the cells showing an animated tile play in step (Godot's `TileAnimationMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum TileAnimationMode {
    /// Every cell shows the same frame.
    #[default]
    Default,
    /// Each cell starts at its own (stable) random time, so they look varied.
    RandomStartTimes,
}

/// An animated tile (Godot's tile animation properties). Frame `i` is the tile
/// at `first + (size + separation) * (i % columns, i / columns)`, or in one row
/// after the first frame when `columns` is 0.
#[derive(Clone, Debug, PartialEq)]
pub struct TileAnimation {
    /// Frames per row in the atlas; 0 puts them all in one row.
    pub columns: u32,
    /// Tiles skipped between frames.
    pub separation: (u32, u32),
    /// Playback speed; durations are divided by it.
    pub speed: f32,
    /// How long each frame shows, in seconds (Godot's default is 1).
    pub frame_durations: Vec<f32>,
    pub mode: TileAnimationMode,
}

impl TileAnimation {
    /// `frames` frames of `duration` seconds each, in one row.
    pub fn new(frames: usize, duration: f32) -> Self {
        Self {
            columns: 0,
            separation: (0, 0),
            speed: 1.0,
            frame_durations: vec![duration; frames.max(1)],
            mode: TileAnimationMode::Default,
        }
    }

    /// Sum of the frame durations (divide by `speed` for the loop length).
    pub fn total_duration(&self) -> f32 {
        self.frame_durations.iter().sum()
    }

    /// Atlas coordinates of frame `frame` of the tile whose first frame is `first`.
    pub fn frame_atlas(&self, first: AtlasCoords, frame: usize) -> AtlasCoords {
        let f = frame as u32;
        let (fx, fy) = match self.columns {
            0 => (f, 0),
            c => (f % c, f / c),
        };
        (
            first
                .0
                .saturating_add(self.separation.0.saturating_add(1).saturating_mul(fx)),
            first
                .1
                .saturating_add(self.separation.1.saturating_add(1).saturating_mul(fy)),
        )
    }

    /// The frame showing at `time` seconds, with `offset` (0 to 1) of a loop
    /// added for random start times.
    pub fn frame_at(&self, time: f64, offset: f32) -> usize {
        let total = self.total_duration() as f64;
        if self.frame_durations.len() <= 1 || total <= 0.0 || self.speed <= 0.0 {
            return 0;
        }
        // Work in unscaled time, as Godot does, to avoid summing divided durations.
        let t = (time * self.speed as f64 + offset as f64 * total).rem_euclid(total);
        let mut end = 0.0;
        for (i, d) in self.frame_durations.iter().enumerate() {
            end += *d as f64;
            if t < end {
                return i;
            }
        }
        self.frame_durations.len() - 1
    }
}

impl TileSet {
    pub fn new(texture: TextureId, tile_size: (u32, u32), atlas_size: (u32, u32)) -> Self {
        Self {
            texture,
            tile_size,
            atlas_size,
            collisions: BTreeMap::new(),
            terrains: Vec::new(),
            animations: BTreeMap::new(),
            custom_data_layers: Vec::new(),
            custom_data: BTreeMap::new(),
            occluders: BTreeMap::new(),
            occlusion_light_mask: 1,
            occlusion_cull_mode: crate::CullMode::Disabled,
        }
    }

    /// Animates the tile at `first`: `frames` frames of `duration` seconds,
    /// laid out in the atlas right after it.
    pub fn with_animation(mut self, first: AtlasCoords, frames: usize, duration: f32) -> Self {
        self.animations
            .insert(first, TileAnimation::new(frames, duration));
        self
    }

    /// Like [`TileSet::with_animation`], with every animation setting.
    pub fn with_tile_animation(mut self, first: AtlasCoords, animation: TileAnimation) -> Self {
        self.animations.insert(first, animation);
        self
    }

    pub fn tile_animation(&self, atlas: AtlasCoords) -> Option<&TileAnimation> {
        self.animations.get(&atlas)
    }

    pub fn tile_animation_mut(&mut self, atlas: AtlasCoords) -> Option<&mut TileAnimation> {
        self.animations.get_mut(&atlas)
    }

    /// Declares a custom data layer (Godot's `add_custom_data_layer`) and the
    /// value tiles that don't set it return.
    pub fn with_custom_data_layer(mut self, name: &str, default: impl Into<Variant>) -> Self {
        self.add_custom_data_layer(name, default);
        self
    }

    pub fn add_custom_data_layer(&mut self, name: &str, default: impl Into<Variant>) {
        let default = default.into();
        match self.custom_data_layers.iter_mut().find(|(n, _)| n == name) {
            Some(layer) => layer.1 = default,
            None => self.custom_data_layers.push((name.to_owned(), default)),
        }
    }

    /// Sets custom data `name` on an atlas tile (Godot's `TileData.set_custom_data`).
    pub fn with_custom_data(
        mut self,
        atlas: AtlasCoords,
        name: &str,
        value: impl Into<Variant>,
    ) -> Self {
        self.set_custom_data(atlas, name, value);
        self
    }

    pub fn set_custom_data(&mut self, atlas: AtlasCoords, name: &str, value: impl Into<Variant>) {
        self.custom_data
            .entry(atlas)
            .or_default()
            .insert(name.to_owned(), value.into());
    }

    /// Custom data `name` of an atlas tile: its own value, else the layer's
    /// default, else `None` (no such layer and nothing set).
    pub fn get_custom_data(&self, atlas: AtlasCoords, name: &str) -> Option<&Variant> {
        self.custom_data
            .get(&atlas)
            .and_then(|d| d.get(name))
            .or_else(|| {
                self.custom_data_layers
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, v)| v)
            })
    }

    /// Marks an atlas tile as solid or one-way.
    pub fn with_collision(mut self, atlas: AtlasCoords, collision: TileCollision) -> Self {
        self.collisions.insert(atlas, collision);
        self
    }

    /// Adds a 16-tile terrain whose 4x4 block starts at `origin`.
    pub fn with_terrain(
        mut self,
        name: &str,
        origin: AtlasCoords,
        collision: TileCollision,
    ) -> Self {
        self.terrains.push(Terrain {
            name: name.to_owned(),
            origin,
            collision,
            occluder: false,
        });
        self
    }

    /// Makes the tiles of terrain `name` block light (whole tiles).
    pub fn with_terrain_occluder(mut self, name: &str) -> Self {
        if let Some(t) = self.terrains.iter_mut().find(|t| t.name == name) {
            t.occluder = true;
        }
        self
    }

    /// Makes an atlas tile block light (Godot's occlusion layer polygons).
    pub fn with_occluder(mut self, atlas: AtlasCoords, occluder: TileOccluder) -> Self {
        self.occluders.insert(atlas, occluder);
        self
    }

    /// How an atlas tile blocks light, including terrain tiles.
    pub fn occluder_of(&self, atlas: AtlasCoords) -> Option<&TileOccluder> {
        if let Some(o) = self.occluders.get(&atlas) {
            return Some(o);
        }
        self.terrains
            .iter()
            .any(|t| t.occluder && t.contains(atlas))
            .then_some(&TileOccluder::Full)
    }

    pub fn terrain_index(&self, name: &str) -> Option<usize> {
        self.terrains.iter().position(|t| t.name == name)
    }

    /// Collision of an atlas tile, including tiles that belong to a terrain block.
    pub fn collision_of(&self, atlas: AtlasCoords) -> TileCollision {
        if let Some(c) = self.collisions.get(&atlas) {
            return *c;
        }
        self.terrains
            .iter()
            .find(|t| t.contains(atlas))
            .map_or(TileCollision::None, |t| t.collision)
    }

    /// Texture coordinates of an atlas tile, inset a hair to avoid bleeding.
    pub fn uv(&self, atlas: AtlasCoords) -> [f32; 4] {
        let (cols, rows) = (
            self.atlas_size.0.max(1) as f32,
            self.atlas_size.1.max(1) as f32,
        );
        let eps = 1e-4;
        [
            atlas.0 as f32 / cols + eps,
            atlas.1 as f32 / rows + eps,
            (atlas.0 as f32 + 1.0) / cols - eps,
            (atlas.1 as f32 + 1.0) / rows - eps,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CellData {
    atlas: AtlasCoords,
    terrain: Option<usize>,
}

/// A merged collision rectangle in the layer's local space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileCollider {
    pub min: Vec2,
    pub max: Vec2,
    pub one_way: bool,
}

/// What a character in [`TileMapLayer::fill_ascii`] maps to.
#[derive(Clone, Debug, PartialEq)]
pub enum TileChoice {
    Atlas(AtlasCoords),
    /// A terrain by name: the edge tile is chosen automatically.
    Terrain(String),
}

/// State of a [`crate::NodeKind::TileMapLayer`].
#[derive(Clone, Debug, PartialEq)]
pub struct TileMapLayer {
    pub tile_set: TileSet,
    pub collision_enabled: bool,
    pub collision_layer: u32,
    pub modulate: crate::Color,
    cells: HashMap<Cell, CellData>,
    colliders: OnceCell<Colliders>,
}

/// The rectangles of a layer, with boxes to find those that are near.
#[derive(Clone, PartialEq)]
struct Colliders {
    list: Vec<TileCollider>,
    /// In the order of the list, which goes through the map row by row.
    blocks: Blocks,
}

impl std::fmt::Debug for Colliders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.list.fmt(f)
    }
}

impl TileMapLayer {
    pub fn new(tile_set: TileSet) -> Self {
        Self {
            tile_set,
            collision_enabled: true,
            collision_layer: 1,
            modulate: crate::Color::WHITE,
            cells: HashMap::new(),
            colliders: OnceCell::new(),
        }
    }

    fn changed(&mut self) {
        self.colliders = OnceCell::new();
    }

    pub fn tile_size(&self) -> Vec2 {
        Vec2::new(
            self.tile_set.tile_size.0 as f32,
            self.tile_set.tile_size.1 as f32,
        )
    }

    // ----- cells -----

    pub fn set_cell(&mut self, cell: Cell, atlas: AtlasCoords) {
        self.cells.insert(
            cell,
            CellData {
                atlas,
                terrain: None,
            },
        );
        self.changed();
    }

    pub fn erase_cell(&mut self, cell: Cell) {
        let removed = self.cells.remove(&cell);
        if let Some(CellData {
            terrain: Some(_), ..
        }) = removed
        {
            self.update_terrain_around(&[cell]);
        }
        self.changed();
    }

    /// Sets a cell's tile and remembers that it belongs to `terrain`, without
    /// recomputing edges (used when loading saved maps).
    pub fn set_cell_with_terrain(
        &mut self,
        cell: Cell,
        atlas: AtlasCoords,
        terrain: Option<usize>,
    ) {
        self.cells.insert(cell, CellData { atlas, terrain });
        self.changed();
    }

    /// Atlas coordinates of the tile at `cell`.
    pub fn get_cell(&self, cell: Cell) -> Option<AtlasCoords> {
        self.cells.get(&cell).map(|c| c.atlas)
    }

    /// Terrain name at `cell`, if it was painted with one.
    /// Custom data `name` of the tile in `cell` (Godot's
    /// `get_cell_tile_data(cell).get_custom_data(name)`); `None` for an empty cell.
    pub fn get_cell_custom_data(&self, cell: Cell, name: &str) -> Option<&Variant> {
        self.tile_set.get_custom_data(self.get_cell(cell)?, name)
    }

    /// The atlas tile `cell` shows at `time` seconds: its current animation
    /// frame, or the tile itself. `seed` varies random start times between layers.
    pub fn cell_frame_atlas(&self, cell: Cell, time: f64, seed: u64) -> Option<AtlasCoords> {
        let atlas = self.get_cell(cell)?;
        let Some(anim) = self.tile_set.animations.get(&atlas) else {
            return Some(atlas);
        };
        let offset = match anim.mode {
            TileAnimationMode::Default => 0.0,
            TileAnimationMode::RandomStartTimes => random_offset(cell, seed),
        };
        Some(anim.frame_atlas(atlas, anim.frame_at(time, offset)))
    }

    /// Light-blocking edges in the layer's local space: whole-tile occluders
    /// give only the sides not shared with another whole-tile occluder.
    pub fn occluder_edges(&self) -> Vec<(Vec2, Vec2)> {
        let size = self.tile_size();
        let full = |c: Cell| {
            self.get_cell(c)
                .and_then(|a| self.tile_set.occluder_of(a))
                .is_some_and(|o| *o == TileOccluder::Full)
        };
        let mut edges = Vec::new();
        let mut cells = self.used_cells();
        cells.sort_unstable_by_key(|&(x, y)| (y, x));
        for (x, y) in cells {
            let Some(o) = self
                .get_cell((x, y))
                .and_then(|a| self.tile_set.occluder_of(a))
            else {
                continue;
            };
            let corner = Vec2::new(x as f32, y as f32) * size;
            match o {
                TileOccluder::Full => {
                    let [tl, tr, br, bl] = [
                        corner,
                        corner + Vec2::new(size.x, 0.0),
                        corner + size,
                        corner + Vec2::new(0.0, size.y),
                    ];
                    // Clockwise on screen, each side checked against its neighbor.
                    for (a, b, n) in [
                        (tl, tr, (x, y - 1)),
                        (tr, br, (x + 1, y)),
                        (br, bl, (x, y + 1)),
                        (bl, tl, (x - 1, y)),
                    ] {
                        if !full(n) {
                            edges.push((a, b));
                        }
                    }
                }
                TileOccluder::Polygon(points) if points.len() >= 2 => {
                    let n = points.len();
                    let count = if n == 2 { 1 } else { n };
                    for i in 0..count {
                        edges.push((corner + points[i], corner + points[(i + 1) % n]));
                    }
                }
                TileOccluder::Polygon(_) => {}
            }
        }
        edges
    }

    pub fn get_cell_terrain(&self, cell: Cell) -> Option<&str> {
        let t = self.cells.get(&cell)?.terrain?;
        self.tile_set.terrains.get(t).map(|t| t.name.as_str())
    }

    pub fn clear(&mut self) {
        self.cells.clear();
        self.changed();
    }

    pub fn cell_count(&self) -> usize {
        self.cells.len()
    }

    /// All non-empty cells, sorted row by row.
    pub fn used_cells(&self) -> Vec<Cell> {
        let mut v: Vec<Cell> = self.cells.keys().copied().collect();
        v.sort_by_key(|&(x, y)| (y, x));
        v
    }

    /// A path-finding grid over `region` (`(min, max_exclusive)` cells, or
    /// the used cells' rectangle): cells holding a solid tile are solid, and
    /// point positions are cell centers in the layer's local space. Like
    /// Godot's usual `AStarGrid2D` setup for a `TileMapLayer`.
    pub fn astar_grid(&self, region: Option<(Cell, Cell)>) -> crate::AStarGrid2D {
        use glam::IVec2;
        let mut grid = crate::AStarGrid2D::new();
        let ((x0, y0), (x1, y1)) = region
            .or_else(|| self.used_rect())
            .unwrap_or(((0, 0), (0, 0)));
        grid.region = (IVec2::new(x0, y0), IVec2::new(x1 - x0, y1 - y0));
        grid.cell_size = self.tile_size();
        grid.offset = self.tile_size() * 0.5;
        grid.update();
        for (&(x, y), cell) in &self.cells {
            if self.tile_set.collision_of(cell.atlas) == TileCollision::Solid {
                grid.set_point_solid(IVec2::new(x, y), true);
            }
        }
        grid
    }

    /// Smallest cell rectangle containing every used cell: `(min, max_exclusive)`.
    pub fn used_rect(&self) -> Option<(Cell, Cell)> {
        let mut it = self.cells.keys();
        let &(x, y) = it.next()?;
        let (mut min, mut max) = ((x, y), (x.saturating_add(1), y.saturating_add(1)));
        for &(x, y) in it {
            min = (min.0.min(x), min.1.min(y));
            max = (
                max.0.max(x.saturating_add(1)),
                max.1.max(y.saturating_add(1)),
            );
        }
        Some((min, max))
    }

    /// The cell containing a local position.
    pub fn local_to_map(&self, local: Vec2) -> Cell {
        let t = self.tile_size();
        (
            (local.x / t.x).floor() as i32,
            (local.y / t.y).floor() as i32,
        )
    }

    /// Local position of the center of a cell.
    pub fn map_to_local(&self, cell: Cell) -> Vec2 {
        let t = self.tile_size();
        Vec2::new((cell.0 as f32 + 0.5) * t.x, (cell.1 as f32 + 0.5) * t.y)
    }

    // ----- terrains -----

    /// Paints `cells` with a terrain and updates them and their neighbours so the
    /// edges connect (like Godot's `set_cells_terrain_connect`).
    pub fn set_cells_terrain(&mut self, cells: &[Cell], terrain: usize) {
        if terrain >= self.tile_set.terrains.len() {
            log::warn!("set_cells_terrain: no terrain #{terrain}");
            return;
        }
        for &c in cells {
            self.cells.insert(
                c,
                CellData {
                    atlas: (0, 0),
                    terrain: Some(terrain),
                },
            );
        }
        self.update_terrain_around(cells);
        self.changed();
    }

    fn update_terrain_around(&mut self, cells: &[Cell]) {
        let mut todo: HashSet<Cell> = HashSet::new();
        for &(x, y) in cells {
            for c in [(x, y), (x, y - 1), (x + 1, y), (x, y + 1), (x - 1, y)] {
                todo.insert(c);
            }
        }
        for c in todo {
            let Some(CellData {
                terrain: Some(t), ..
            }) = self.cells.get(&c).copied()
            else {
                continue;
            };
            let same = |cell: Cell| self.cells.get(&cell).and_then(|d| d.terrain) == Some(t);
            let (x, y) = c;
            let mask = same((x, y - 1)) as u32
                | (same((x + 1, y)) as u32) << 1
                | (same((x, y + 1)) as u32) << 2
                | (same((x - 1, y)) as u32) << 3;
            let origin = self.tile_set.terrains[t].origin;
            let atlas = (
                origin.0.saturating_add(mask % 4),
                origin.1.saturating_add(mask / 4),
            );
            if let Some(d) = self.cells.get_mut(&c) {
                d.atlas = atlas;
            }
        }
    }

    /// Fills cells from text rows: each character is looked up in `legend`,
    /// spaces and unknown characters are left empty. Row 0 is at `origin.1`.
    pub fn fill_ascii(&mut self, rows: &[&str], origin: Cell, legend: &[(char, TileChoice)]) {
        let mut by_terrain: HashMap<usize, Vec<Cell>> = HashMap::new();
        for (r, row) in rows.iter().enumerate() {
            for (c, ch) in row.chars().enumerate() {
                let cell = (
                    origin.0.saturating_add(c as i32),
                    origin.1.saturating_add(r as i32),
                );
                match legend.iter().find(|(k, _)| *k == ch).map(|(_, v)| v) {
                    Some(TileChoice::Atlas(a)) => self.set_cell(cell, *a),
                    Some(TileChoice::Terrain(name)) => match self.tile_set.terrain_index(name) {
                        Some(t) => by_terrain.entry(t).or_default().push(cell),
                        None => log::warn!("fill_ascii: unknown terrain '{name}'"),
                    },
                    None => {}
                }
            }
        }
        for (t, cells) in by_terrain {
            self.set_cells_terrain(&cells, t);
        }
    }

    // ----- collision -----

    /// Merged collision rectangles in local space (cached until the map changes).
    pub fn colliders(&self) -> &[TileCollider] {
        &self.colliders_and_blocks().list
    }

    /// The boxes of the [`colliders`](Self::colliders), where the map has them.
    pub(crate) fn blocks(&self) -> &Blocks {
        &self.colliders_and_blocks().blocks
    }

    #[cfg(test)]
    pub(crate) fn has_built_colliders(&self) -> bool {
        self.colliders.get().is_some()
    }

    fn colliders_and_blocks(&self) -> &Colliders {
        self.colliders.get_or_init(|| {
            let list = self.build_colliders();
            let boxes = list.iter().map(|c| Bounds::new(c.min, c.max)).collect();
            let blocks = Blocks::new(boxes);
            Colliders { list, blocks }
        })
    }

    fn build_colliders(&self) -> Vec<TileCollider> {
        let mut solid = HashSet::new();
        let mut one_way = HashSet::new();
        for (&cell, d) in &self.cells {
            match self.tile_set.collision_of(d.atlas) {
                TileCollision::Solid => {
                    solid.insert(cell);
                }
                TileCollision::OneWay => {
                    one_way.insert(cell);
                }
                TileCollision::None => {}
            }
        }
        let t = self.tile_size();
        let to_rect = |(x0, y0): Cell, (x1, y1): Cell, one_way: bool| TileCollider {
            min: Vec2::new(x0 as f32 * t.x, y0 as f32 * t.y),
            max: Vec2::new(x1 as f32 * t.x, y1 as f32 * t.y),
            one_way,
        };
        let mut out: Vec<TileCollider> = merge_rects(&solid, true)
            .into_iter()
            .map(|(a, b)| to_rect(a, b, false))
            .collect();
        // One-way rows stay separate so stacked ledges remain individual platforms.
        out.extend(
            merge_rects(&one_way, false)
                .into_iter()
                .map(|(a, b)| to_rect(a, b, true)),
        );
        out
    }
}

/// Greedy rectangle merge: grow right as far as possible, then down while the
/// whole row segment is filled. Returns `(min, max_exclusive)` cell rectangles.
fn merge_rects(cells: &HashSet<Cell>, grow_down: bool) -> Vec<(Cell, Cell)> {
    let mut sorted: Vec<Cell> = cells.iter().copied().collect();
    sorted.sort_by_key(|&(x, y)| (y, x));
    let mut used: HashSet<Cell> = HashSet::new();
    let mut rects = Vec::new();
    for (x, y) in sorted {
        if used.contains(&(x, y)) {
            continue;
        }
        let mut w = 1;
        while cells.contains(&(x + w, y)) && !used.contains(&(x + w, y)) {
            w += 1;
        }
        let mut h = 1;
        if grow_down {
            while (0..w).all(|i| cells.contains(&(x + i, y + h)) && !used.contains(&(x + i, y + h)))
            {
                h += 1;
            }
        }
        for dy in 0..h {
            for dx in 0..w {
                used.insert((x + dx, y + dy));
            }
        }
        rects.push(((x, y), (x + w, y + h)));
    }
    rects
}

/// A stable pseudo-random number in `[0, 1)` for a cell (SplitMix64).
fn random_offset(cell: Cell, seed: u64) -> f32 {
    let mut z = (cell.0 as u32 as u64) | ((cell.1 as u32 as u64) << 32);
    z ^= seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer() -> TileMapLayer {
        TileMapLayer::new(
            TileSet::new(TextureId::WHITE, (16, 16), (8, 5))
                .with_terrain("grass", (0, 0), TileCollision::Solid)
                .with_collision((0, 4), TileCollision::OneWay),
        )
    }

    #[test]
    fn coordinates() {
        let l = layer();
        assert_eq!(l.local_to_map(Vec2::new(17.0, -1.0)), (1, -1));
        assert_eq!(l.map_to_local((1, -1)), Vec2::new(24.0, -8.0));
    }

    #[test]
    fn terrain_picks_tiles_from_neighbours() {
        let mut l = layer();
        // A horizontal strip of 3: ends have one neighbour, the middle two.
        l.set_cells_terrain(&[(0, 0), (1, 0), (2, 0)], 0);
        assert_eq!(
            l.get_cell((0, 0)),
            Some((2, 0)),
            "east neighbour only: mask 2"
        );
        assert_eq!(l.get_cell((1, 0)), Some((2, 2)), "east+west: mask 10");
        assert_eq!(l.get_cell((2, 0)), Some((0, 2)), "west only: mask 8");
        // Adding a cell below the middle updates it to east+south+west (mask 14).
        l.set_cells_terrain(&[(1, 1)], 0);
        assert_eq!(l.get_cell((1, 0)), Some((2, 3)));
        assert_eq!(l.get_cell((1, 1)), Some((1, 0)), "north only: mask 1");
        // Erasing reverts the neighbour.
        l.erase_cell((1, 1));
        assert_eq!(l.get_cell((1, 0)), Some((2, 2)));
    }

    #[test]
    fn collision_merges_into_few_rectangles() {
        let mut l = layer();
        let mut block = Vec::new();
        for y in 0..3 {
            for x in 0..10 {
                block.push((x, y));
            }
        }
        l.set_cells_terrain(&block, 0);
        // A 10x3 block of solid tiles becomes one rectangle.
        assert_eq!(
            l.colliders(),
            &[TileCollider {
                min: Vec2::ZERO,
                max: Vec2::new(160.0, 48.0),
                one_way: false
            }]
        );
        // Two stacked one-way rows stay separate.
        for x in 0..4 {
            l.set_cell((x, -5), (0, 4));
            l.set_cell((x, -6), (0, 4));
        }
        let one_way: Vec<_> = l.colliders().iter().filter(|c| c.one_way).collect();
        assert_eq!(one_way.len(), 2);
        assert_eq!(one_way[0].max.x - one_way[0].min.x, 64.0);
    }

    #[test]
    fn ascii_maps() {
        let mut l = layer();
        l.fill_ascii(
            &["  =", "###", "# #"],
            (10, 20),
            &[
                ('#', TileChoice::Terrain("grass".into())),
                ('=', TileChoice::Atlas((0, 4))),
            ],
        );
        assert_eq!(l.cell_count(), 6);
        assert_eq!(l.get_cell((12, 20)), Some((0, 4)));
        assert_eq!(l.get_cell_terrain((10, 21)), Some("grass"));
        assert_eq!(l.used_rect(), Some(((10, 20), (13, 23))));
    }
}

//! Grid-based maps, modelled on Godot 4's `TileMapLayer` + `TileSet`.
//!
//! * Cells are addressed by integer map coordinates `(x, y)`.
//! * Each cell shows one tile from an atlas texture, picked by atlas coordinates.
//! * Tiles can be solid or one-way. Their collision is **merged into as few
//!   rectangles as possible**, which avoids "ghost collisions" where a body
//!   catches on the seams between neighbouring tiles.
//! * Terrains pick the right edge/corner tile automatically from the
//!   neighbours (Godot's "match sides" mode with a 4x4 block of 16 tiles).

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use glam::Vec2;

use crate::TextureId;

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
}

impl TileSet {
    pub fn new(texture: TextureId, tile_size: (u32, u32), atlas_size: (u32, u32)) -> Self {
        Self {
            texture,
            tile_size,
            atlas_size,
            collisions: BTreeMap::new(),
            terrains: Vec::new(),
        }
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
        });
        self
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
            .find(|t| {
                (t.origin.0..t.origin.0 + 4).contains(&atlas.0)
                    && (t.origin.1..t.origin.1 + 4).contains(&atlas.1)
            })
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
            (atlas.0 + 1) as f32 / cols - eps,
            (atlas.1 + 1) as f32 / rows - eps,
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
    colliders: OnceCell<Vec<TileCollider>>,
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

    /// Smallest cell rectangle containing every used cell: `(min, max_exclusive)`.
    pub fn used_rect(&self) -> Option<(Cell, Cell)> {
        let mut it = self.cells.keys();
        let &(x, y) = it.next()?;
        let (mut min, mut max) = ((x, y), (x + 1, y + 1));
        for &(x, y) in it {
            min = (min.0.min(x), min.1.min(y));
            max = (max.0.max(x + 1), max.1.max(y + 1));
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
            let atlas = (origin.0 + mask % 4, origin.1 + mask / 4);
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
                let cell = (origin.0 + c as i32, origin.1 + r as i32);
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
        self.colliders.get_or_init(|| self.build_colliders())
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

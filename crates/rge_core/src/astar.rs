//! Path finding: Godot's `AStarGrid2D` (a grid of cells) and `AStar2D` (a
//! graph of points you connect yourself), with Godot's options and results.
//!
//! ```
//! use rge_core::{AStarGrid2D, DiagonalMode};
//! use glam::{IVec2, Vec2};
//!
//! let mut grid = AStarGrid2D::new();
//! grid.region = (IVec2::ZERO, IVec2::new(32, 32));
//! grid.cell_size = Vec2::splat(16.0);
//! grid.update();
//! grid.set_point_solid(IVec2::new(1, 1), true);
//! grid.diagonal_mode = DiagonalMode::Never;
//! let path = grid.get_id_path(IVec2::new(0, 0), IVec2::new(3, 4), false);
//! assert_eq!(path.len(), 8); // 7 steps without diagonals
//! ```

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use glam::{IVec2, Vec2};

/// How the cost between two cells is measured (Godot's `AStarGrid2D.Heuristic`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum Heuristic {
    /// Straight-line distance.
    #[default]
    Euclidean,
    /// Steps along x plus steps along y.
    Manhattan,
    /// Diagonal steps cost √2, straight ones 1.
    Octile,
    /// The larger of the x and y distances.
    Chebyshev,
}

impl Heuristic {
    pub fn cost(self, from: IVec2, to: IVec2) -> f32 {
        let d = (to - from).abs().as_vec2();
        match self {
            Heuristic::Euclidean => d.length(),
            Heuristic::Manhattan => d.x + d.y,
            Heuristic::Octile => {
                let f = std::f32::consts::SQRT_2 - 1.0;
                if d.x < d.y {
                    f * d.x + d.y
                } else {
                    f * d.y + d.x
                }
            }
            Heuristic::Chebyshev => d.x.max(d.y),
        }
    }
}

/// When paths may step diagonally (Godot's `AStarGrid2D.DiagonalMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum DiagonalMode {
    /// Always, even squeezing between two solid corners.
    #[default]
    Always,
    Never,
    /// When at least one of the two cells beside the step is free.
    AtLeastOneWalkable,
    /// Only when both cells beside the step are free (no corner cutting).
    OnlyIfNoObstacles,
}

/// How cells are placed in space (Godot's `AStarGrid2D.CellShape`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum CellShape {
    #[default]
    Square,
    IsometricRight,
    IsometricDown,
}

#[derive(Clone, Debug)]
struct Cell {
    pos: Vec2,
    weight_scale: f32,
    solid: bool,
}

/// Search state of one cell (reset by `pass`).
#[derive(Clone, Copy, Debug, Default)]
struct Search {
    g: f32,
    f: f32,
    prev: usize,
    open_pass: u32,
    closed_pass: u32,
}

/// An entry of the open list: lower `f` first, then higher `g` (further from
/// the start), as Godot's `SortPoints`.
#[derive(Clone, Copy, Debug)]
struct Open {
    f: f32,
    g: f32,
    index: usize,
}

impl PartialEq for Open {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        // BinaryHeap pops the greatest: the best entry must compare greatest.
        other
            .f
            .total_cmp(&self.f)
            .then(self.g.total_cmp(&other.g))
            .then(other.index.cmp(&self.index))
    }
}

/// A grid for path finding (Godot's `AStarGrid2D`). Set `region` (or
/// `size`), `cell_size` and the options, call [`AStarGrid2D::update`], then
/// mark solid cells and ask for paths.
#[derive(Clone, Debug)]
pub struct AStarGrid2D {
    /// Cells covered: (position, size) in cell coordinates.
    pub region: (IVec2, IVec2),
    /// Position of cell (0, 0) (Godot's `offset`): use half a cell to get cell centers.
    pub offset: Vec2,
    pub cell_size: Vec2,
    pub cell_shape: CellShape,
    pub diagonal_mode: DiagonalMode,
    /// Jump point search: much faster on open grids; paths list only the
    /// turning points, and weights are ignored (as in Godot).
    pub jumping_enabled: bool,
    pub default_compute_heuristic: Heuristic,
    pub default_estimate_heuristic: Heuristic,
    cells: Vec<Cell>,
    built: (IVec2, IVec2, Vec2, Vec2, CellShape),
    dirty: bool,
    search: Vec<Search>,
    pass: u32,
    end: usize,
}

impl Default for AStarGrid2D {
    fn default() -> Self {
        Self::new()
    }
}

impl AStarGrid2D {
    pub fn new() -> Self {
        Self {
            region: (IVec2::ZERO, IVec2::ZERO),
            offset: Vec2::ZERO,
            cell_size: Vec2::ONE,
            cell_shape: CellShape::Square,
            diagonal_mode: DiagonalMode::Always,
            jumping_enabled: false,
            default_compute_heuristic: Heuristic::Euclidean,
            default_estimate_heuristic: Heuristic::Euclidean,
            cells: Vec::new(),
            built: (
                IVec2::ZERO,
                IVec2::ZERO,
                Vec2::ZERO,
                Vec2::ZERO,
                CellShape::Square,
            ),
            dirty: true,
            search: Vec::new(),
            pass: 0,
            end: 0,
        }
    }

    /// Sets the region to start at (0, 0) with `size` cells (Godot's `size`).
    pub fn set_size(&mut self, size: IVec2) {
        self.region = (IVec2::ZERO, size);
    }

    /// Whether `update` must be called after a change to the region, offset,
    /// cell size or cell shape.
    pub fn is_dirty(&self) -> bool {
        self.dirty
            || self.built
                != (
                    self.region.0,
                    self.region.1,
                    self.offset,
                    self.cell_size,
                    self.cell_shape,
                )
    }

    /// Builds the grid. Like Godot, every cell becomes walkable again with a
    /// weight of 1.
    pub fn update(&mut self) {
        if !self.is_dirty() {
            return;
        }
        let (start, size) = self.region;
        let size = size.max(IVec2::ZERO);
        let half = self.cell_size / 2.0;
        self.cells.clear();
        for y in start.y..start.y + size.y {
            for x in start.x..start.x + size.x {
                let v = Vec2::new(x as f32, y as f32);
                let pos = self.offset
                    + match self.cell_shape {
                        CellShape::Square => v * self.cell_size,
                        CellShape::IsometricRight => half + Vec2::new(v.x + v.y, v.y - v.x) * half,
                        CellShape::IsometricDown => half + Vec2::new(v.x - v.y, v.x + v.y) * half,
                    };
                self.cells.push(Cell {
                    pos,
                    weight_scale: 1.0,
                    solid: false,
                });
            }
        }
        self.search = vec![Search::default(); self.cells.len()];
        self.pass = 0;
        self.built = (
            self.region.0,
            self.region.1,
            self.offset,
            self.cell_size,
            self.cell_shape,
        );
        self.dirty = false;
    }

    pub fn is_in_bounds(&self, x: i32, y: i32) -> bool {
        let (p, s) = self.region;
        x >= p.x && y >= p.y && x < p.x + s.x && y < p.y + s.y
    }

    pub fn is_in_boundsv(&self, id: IVec2) -> bool {
        self.is_in_bounds(id.x, id.y)
    }

    /// Index of a cell of the grid as last built.
    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let (p, s) = (self.built.0, self.built.1);
        let inside = x >= p.x && y >= p.y && x < p.x + s.x && y < p.y + s.y;
        (inside && !self.cells.is_empty()).then(|| ((y - p.y) * s.x + (x - p.x)) as usize)
    }

    fn id_of(&self, index: usize) -> IVec2 {
        let (p, s) = (self.built.0, self.built.1);
        IVec2::new(p.x + index as i32 % s.x, p.y + index as i32 / s.x)
    }

    fn walkable(&self, x: i32, y: i32) -> bool {
        self.index(x, y).is_some_and(|i| !self.cells[i].solid)
    }

    pub fn set_point_solid(&mut self, id: IVec2, solid: bool) {
        if let Some(i) = self.index(id.x, id.y) {
            self.cells[i].solid = solid;
        }
    }

    pub fn is_point_solid(&self, id: IVec2) -> bool {
        self.index(id.x, id.y).is_none_or(|i| self.cells[i].solid)
    }

    /// Makes stepping onto a cell cost more (or less): Godot's `weight_scale`.
    pub fn set_point_weight_scale(&mut self, id: IVec2, weight_scale: f32) {
        if let Some(i) = self.index(id.x, id.y) {
            self.cells[i].weight_scale = weight_scale.max(0.0);
        }
    }

    pub fn get_point_weight_scale(&self, id: IVec2) -> f32 {
        self.index(id.x, id.y)
            .map_or(0.0, |i| self.cells[i].weight_scale)
    }

    /// Marks every cell in `(position, size)` solid or walkable.
    pub fn fill_solid_region(&mut self, region: (IVec2, IVec2), solid: bool) {
        for y in region.0.y..region.0.y + region.1.y {
            for x in region.0.x..region.0.x + region.1.x {
                self.set_point_solid(IVec2::new(x, y), solid);
            }
        }
    }

    pub fn fill_weight_scale_region(&mut self, region: (IVec2, IVec2), weight_scale: f32) {
        for y in region.0.y..region.0.y + region.1.y {
            for x in region.0.x..region.0.x + region.1.x {
                self.set_point_weight_scale(IVec2::new(x, y), weight_scale);
            }
        }
    }

    /// Where a cell is in space.
    pub fn get_point_position(&self, id: IVec2) -> Option<Vec2> {
        self.index(id.x, id.y).map(|i| self.cells[i].pos)
    }

    /// Empties the grid (Godot's `clear`).
    pub fn clear(&mut self) {
        self.cells.clear();
        self.search.clear();
        self.region = (IVec2::ZERO, IVec2::ZERO);
        self.dirty = true;
    }

    /// The cells of the path from `from` to `to`, both included; empty if
    /// there is none. With `allow_partial_path`, a path to the reachable cell
    /// closest to `to` instead.
    pub fn get_id_path(&mut self, from: IVec2, to: IVec2, allow_partial_path: bool) -> Vec<IVec2> {
        self.path(from, to, allow_partial_path)
            .into_iter()
            .map(|i| self.id_of(i))
            .collect()
    }

    /// Like [`AStarGrid2D::get_id_path`], as positions in space.
    pub fn get_point_path(
        &mut self,
        from: IVec2,
        to: IVec2,
        allow_partial_path: bool,
    ) -> Vec<Vec2> {
        self.path(from, to, allow_partial_path)
            .into_iter()
            .map(|i| self.cells[i].pos)
            .collect()
    }

    fn path(&mut self, from: IVec2, to: IVec2, partial: bool) -> Vec<usize> {
        if self.is_dirty() {
            log::warn!("AStarGrid2D: call update() after changing the region or cell size");
            return Vec::new();
        }
        let (Some(begin), Some(end)) = (self.index(from.x, from.y), self.index(to.x, to.y)) else {
            return Vec::new();
        };
        let (found, closest) = self.solve(begin, end, partial);
        let last = match (found, closest) {
            (true, _) => end,
            (false, Some(c)) if partial => c,
            _ => return Vec::new(),
        };
        let mut out = vec![last];
        let mut p = last;
        while p != begin {
            p = self.search[p].prev;
            out.push(p);
        }
        out.reverse();
        out
    }

    fn neighbors(&self, index: usize, out: &mut Vec<usize>) {
        let id = self.id_of(index);
        let free = |dx: i32, dy: i32| self.walkable(id.x + dx, id.y + dy);
        let at = |dx: i32, dy: i32| self.index(id.x + dx, id.y + dy).expect("checked walkable");
        // Godot's order: top, right, bottom, left, then the diagonals.
        let (t, r, b, l) = (free(0, -1), free(1, 0), free(0, 1), free(-1, 0));
        for (ok, dx, dy) in [(t, 0, -1), (r, 1, 0), (b, 0, 1), (l, -1, 0)] {
            if ok {
                out.push(at(dx, dy));
            }
        }
        let (d0, d1, d2, d3) = match self.diagonal_mode {
            DiagonalMode::Always => (true, true, true, true),
            DiagonalMode::Never => (false, false, false, false),
            DiagonalMode::AtLeastOneWalkable => (l || t, t || r, r || b, b || l),
            DiagonalMode::OnlyIfNoObstacles => (l && t, t && r, r && b, b && l),
        };
        for (ok, dx, dy) in [(d0, -1, -1), (d1, 1, -1), (d2, 1, 1), (d3, -1, 1)] {
            if ok && free(dx, dy) {
                out.push(at(dx, dy));
            }
        }
    }

    fn solve(&mut self, begin: usize, end: usize, partial: bool) -> (bool, Option<usize>) {
        self.pass = self.pass.wrapping_add(1);
        if self.pass == 0 {
            // Wrapped around: forget old passes.
            self.search.iter_mut().for_each(|s| *s = Search::default());
            self.pass = 1;
        }
        let pass = self.pass;
        if self.cells[begin].solid {
            return (false, None);
        }
        if begin == end {
            return (true, Some(begin));
        }
        if self.cells[end].solid && !partial {
            return (false, None);
        }
        self.end = end;
        let end_id = self.id_of(end);
        let estimate = |g: &Self, i: usize| g.default_estimate_heuristic.cost(g.id_of(i), end_id);
        let h0 = estimate(self, begin);
        self.search[begin] = Search {
            g: 0.0,
            f: h0,
            prev: begin,
            open_pass: pass,
            closed_pass: 0,
        };
        let mut open = BinaryHeap::new();
        open.push(Open {
            f: h0,
            g: 0.0,
            index: begin,
        });
        // The point closest to the end (by estimate, then nearer the start).
        let mut closest: Option<(f32, f32, usize)> = None;
        let mut nbors = Vec::with_capacity(8);
        while let Some(Open { index: p, g, .. }) = open.pop() {
            let s = self.search[p];
            if s.closed_pass == pass || g > s.g {
                continue; // a stale entry
            }
            let h = s.f - s.g;
            if closest.is_none_or(|(ch, cg, _)| ch > h || (ch >= h && cg > s.g)) {
                closest = Some((h, s.g, p));
            }
            if p == end {
                return (true, Some(end));
            }
            self.search[p].closed_pass = pass;
            nbors.clear();
            self.neighbors(p, &mut nbors);
            for &n in &nbors {
                let (e, weight) = if self.jumping_enabled {
                    match self.jump(p, n) {
                        Some(e) if self.search[e].closed_pass != pass => (e, 1.0),
                        _ => continue,
                    }
                } else {
                    if self.cells[n].solid || self.search[n].closed_pass == pass {
                        continue;
                    }
                    (n, self.cells[n].weight_scale)
                };
                let cost = self
                    .default_compute_heuristic
                    .cost(self.id_of(p), self.id_of(e));
                let tentative = s.g + cost * weight;
                let se = &mut self.search[e];
                if se.open_pass == pass && tentative >= se.g {
                    continue;
                }
                se.open_pass = pass;
                se.prev = p;
                se.g = tentative;
                let f = tentative + estimate(self, e);
                self.search[e].f = f;
                open.push(Open {
                    f,
                    g: tentative,
                    index: e,
                });
            }
        }
        (false, closest.map(|c| c.2))
    }

    // ----- jump point search (Godot's `_jump` and `_forced_successor`) -----

    fn jump(&self, from: usize, to: usize) -> Option<usize> {
        let f = self.id_of(from);
        let t = self.id_of(to);
        let (mut tx, mut ty) = (t.x, t.y);
        let (dx, dy) = (t.x - f.x, t.y - f.y);
        let w = |x: i32, y: i32| self.walkable(x, y);
        let end = self.id_of(self.end);
        let at = |x: i32, y: i32| self.index(x, y);
        match self.diagonal_mode {
            DiagonalMode::Always | DiagonalMode::AtLeastOneWalkable => {
                if dx == 0 || dy == 0 {
                    return self.forced_successor(tx, ty, dx, dy, false);
                }
                while w(tx, ty)
                    && (self.diagonal_mode == DiagonalMode::Always
                        || w(tx, ty - dy)
                        || w(tx - dx, ty))
                {
                    if end.x == tx && end.y == ty {
                        return Some(self.end);
                    }
                    if (w(tx - dx, ty + dy) && !w(tx - dx, ty))
                        || (w(tx + dx, ty - dy) && !w(tx, ty - dy))
                    {
                        return at(tx, ty);
                    }
                    if self.forced_successor(tx + dx, ty, dx, 0, false).is_some()
                        || self.forced_successor(tx, ty + dy, 0, dy, false).is_some()
                    {
                        return at(tx, ty);
                    }
                    tx += dx;
                    ty += dy;
                }
            }
            DiagonalMode::OnlyIfNoObstacles => {
                if dx == 0 || dy == 0 {
                    return self.forced_successor(f.x, f.y, dx, dy, true);
                }
                while w(tx, ty) && w(tx, ty - dy) && w(tx - dx, ty) {
                    if end.x == tx && end.y == ty {
                        return Some(self.end);
                    }
                    if (w(tx + dx, ty + dy) && !w(tx, ty + dy)) || !w(tx + dx, ty) {
                        return at(tx, ty);
                    }
                    if self.forced_successor(tx, ty, dx, 0, false).is_some()
                        || self.forced_successor(tx, ty, 0, dy, false).is_some()
                    {
                        return at(tx, ty);
                    }
                    tx += dx;
                    ty += dy;
                }
            }
            DiagonalMode::Never => {
                if dy == 0 {
                    return self.forced_successor(f.x, f.y, dx, 0, true);
                }
                while w(tx, ty) {
                    if end.x == tx && end.y == ty {
                        return Some(self.end);
                    }
                    if (w(tx - 1, ty) && !w(tx - 1, ty - dy))
                        || (w(tx + 1, ty) && !w(tx + 1, ty - dy))
                    {
                        return at(tx, ty);
                    }
                    if self.forced_successor(tx, ty, 1, 0, true).is_some()
                        || self.forced_successor(tx, ty, -1, 0, true).is_some()
                    {
                        return at(tx, ty);
                    }
                    ty += dy;
                }
            }
        }
        None
    }

    fn forced_successor(&self, x: i32, y: i32, dx: i32, dy: i32, inclusive: bool) -> Option<usize> {
        let w = |x: i32, y: i32| self.walkable(x, y);
        let end = self.id_of(self.end);
        let (mut l, mut r) = (false, false);
        let (mut ox, mut oy) = (x, y);
        if inclusive {
            ox += dx;
            oy += dy;
        }
        let (mut lx, mut ly) = (x - dy, y - dx);
        let (mut rx, mut ry) = (x + dy, y + dx);
        while w(ox, oy) {
            if end.x == ox && end.y == oy {
                return Some(self.end);
            }
            let l_prev = l || w(lx, ly);
            let r_prev = r || w(rx, ry);
            lx += dx;
            ly += dy;
            rx += dx;
            ry += dy;
            l = w(lx, ly);
            r = w(rx, ry);
            if (l && !l_prev) || (r && !r_prev) {
                return self.index(ox, oy);
            }
            ox += dx;
            oy += dy;
        }
        None
    }
}

// ----------------------------------------------------------------------
// AStar2D
// ----------------------------------------------------------------------

#[derive(Clone, Debug)]
struct GraphPoint {
    pos: Vec2,
    weight_scale: f32,
    enabled: bool,
    /// Points this one leads to.
    out: Vec<i64>,
}

/// A graph of points you add and connect (Godot's `AStar2D`): waypoints, a
/// navigation network, rooms and doors.
#[derive(Clone, Debug, Default)]
pub struct AStar2D {
    points: HashMap<i64, GraphPoint>,
}

impl AStar2D {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds (or moves) a point. `weight_scale` (at least 0) multiplies the
    /// cost of moving onto it.
    pub fn add_point(&mut self, id: i64, position: Vec2, weight_scale: f32) {
        let p = self.points.entry(id).or_insert(GraphPoint {
            pos: position,
            weight_scale: 1.0,
            enabled: true,
            out: Vec::new(),
        });
        p.pos = position;
        p.weight_scale = weight_scale.max(0.0);
    }

    pub fn has_point(&self, id: i64) -> bool {
        self.points.contains_key(&id)
    }

    /// Removes a point and its connections.
    pub fn remove_point(&mut self, id: i64) {
        if self.points.remove(&id).is_some() {
            for p in self.points.values_mut() {
                p.out.retain(|&o| o != id);
            }
        }
    }

    pub fn get_point_count(&self) -> usize {
        self.points.len()
    }

    /// A free id (Godot's `get_available_point_id`).
    pub fn get_available_point_id(&self) -> i64 {
        (0..)
            .find(|i| !self.points.contains_key(i))
            .expect("ids run out")
    }

    pub fn get_point_ids(&self) -> Vec<i64> {
        let mut ids: Vec<i64> = self.points.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    pub fn get_point_position(&self, id: i64) -> Option<Vec2> {
        self.points.get(&id).map(|p| p.pos)
    }

    pub fn set_point_position(&mut self, id: i64, position: Vec2) {
        if let Some(p) = self.points.get_mut(&id) {
            p.pos = position;
        }
    }

    pub fn set_point_weight_scale(&mut self, id: i64, weight_scale: f32) {
        if let Some(p) = self.points.get_mut(&id) {
            p.weight_scale = weight_scale.max(0.0);
        }
    }

    /// A disabled point is skipped by paths (Godot's `set_point_disabled`).
    pub fn set_point_disabled(&mut self, id: i64, disabled: bool) {
        if let Some(p) = self.points.get_mut(&id) {
            p.enabled = !disabled;
        }
    }

    pub fn is_point_disabled(&self, id: i64) -> bool {
        self.points.get(&id).is_none_or(|p| !p.enabled)
    }

    /// Connects two points; with `bidirectional`, both ways.
    pub fn connect_points(&mut self, a: i64, b: i64, bidirectional: bool) {
        if a == b || !self.points.contains_key(&a) || !self.points.contains_key(&b) {
            return;
        }
        let mut link = |from: i64, to: i64| {
            let p = self.points.get_mut(&from).expect("checked");
            if !p.out.contains(&to) {
                p.out.push(to);
            }
        };
        link(a, b);
        if bidirectional {
            link(b, a);
        }
    }

    pub fn disconnect_points(&mut self, a: i64, b: i64, bidirectional: bool) {
        if let Some(p) = self.points.get_mut(&a) {
            p.out.retain(|&o| o != b);
        }
        if bidirectional && let Some(p) = self.points.get_mut(&b) {
            p.out.retain(|&o| o != a);
        }
    }

    /// Whether `a` leads to `b` (or, without `bidirectional`, either way).
    pub fn are_points_connected(&self, a: i64, b: i64, bidirectional: bool) -> bool {
        let leads = |x: i64, y: i64| self.points.get(&x).is_some_and(|p| p.out.contains(&y));
        if bidirectional {
            leads(a, b) && leads(b, a)
        } else {
            leads(a, b) || leads(b, a)
        }
    }

    /// Points `id` leads to.
    pub fn get_point_connections(&self, id: i64) -> Vec<i64> {
        self.points
            .get(&id)
            .map(|p| p.out.clone())
            .unwrap_or_default()
    }

    /// The enabled point closest to `to` (lowest id on ties); with
    /// `include_disabled`, any point.
    pub fn get_closest_point(&self, to: Vec2, include_disabled: bool) -> Option<i64> {
        self.points
            .iter()
            .filter(|(_, p)| include_disabled || p.enabled)
            .min_by(|(ia, a), (ib, b)| {
                a.pos
                    .distance_squared(to)
                    .total_cmp(&b.pos.distance_squared(to))
                    .then(ia.cmp(ib))
            })
            .map(|(&id, _)| id)
    }

    /// The closest position to `to` on any connection between two points.
    pub fn get_closest_position_in_segment(&self, to: Vec2) -> Option<Vec2> {
        let mut best: Option<(f32, Vec2)> = None;
        for p in self.points.values() {
            for o in &p.out {
                let Some(q) = self.points.get(o) else {
                    continue;
                };
                let ab = q.pos - p.pos;
                let t =
                    ((to - p.pos).dot(ab) / ab.length_squared().max(f32::EPSILON)).clamp(0.0, 1.0);
                let c = p.pos + ab * t;
                let d = c.distance_squared(to);
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, c));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// The ids of the path from `from` to `to`, empty if there is none (or a
    /// path to the reachable point closest to `to`, with `allow_partial_path`).
    pub fn get_id_path(&self, from: i64, to: i64, allow_partial_path: bool) -> Vec<i64> {
        let (Some(a), Some(b)) = (self.points.get(&from), self.points.get(&to)) else {
            return Vec::new();
        };
        if !a.enabled {
            return Vec::new();
        }
        if from == to {
            return vec![from];
        }
        if !b.enabled && !allow_partial_path {
            return Vec::new();
        }
        let end = b.pos;
        // id -> (g, prev, closed)
        let mut state: HashMap<i64, (f32, i64, bool)> = HashMap::new();
        state.insert(from, (0.0, from, false));
        let ids: Vec<i64> = self.get_point_ids();
        let index: HashMap<i64, usize> = ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
        let mut open = BinaryHeap::new();
        open.push(Open {
            f: a.pos.distance(end),
            g: 0.0,
            index: index[&from],
        });
        let mut closest: Option<(f32, f32, i64)> = None;
        let mut found = false;
        while let Some(Open { g, index: i, .. }) = open.pop() {
            let id = ids[i];
            let (sg, _, closed) = state[&id];
            if closed || g > sg {
                continue;
            }
            let p = &self.points[&id];
            let h = p.pos.distance(end);
            if closest.is_none_or(|(ch, cg, _)| ch > h || (ch >= h && cg > sg)) {
                closest = Some((h, sg, id));
            }
            if id == to {
                found = true;
                break;
            }
            state.get_mut(&id).expect("in state").2 = true;
            for &n in &p.out {
                let q = &self.points[&n];
                if !q.enabled || state.get(&n).is_some_and(|s| s.2) {
                    continue;
                }
                let tentative = sg + p.pos.distance(q.pos) * q.weight_scale;
                if state.get(&n).is_some_and(|s| tentative >= s.0) {
                    continue;
                }
                state.insert(n, (tentative, id, false));
                open.push(Open {
                    f: tentative + q.pos.distance(end),
                    g: tentative,
                    index: index[&n],
                });
            }
        }
        let last = match (found, closest) {
            (true, _) => to,
            (false, Some(c)) if allow_partial_path => c.2,
            _ => return Vec::new(),
        };
        let mut out = vec![last];
        let mut p = last;
        while p != from {
            p = state[&p].1;
            out.push(p);
        }
        out.reverse();
        out
    }

    /// Like [`AStar2D::get_id_path`], as positions.
    pub fn get_point_path(&self, from: i64, to: i64, allow_partial_path: bool) -> Vec<Vec2> {
        self.get_id_path(from, to, allow_partial_path)
            .into_iter()
            .map(|id| self.points[&id].pos)
            .collect()
    }
}

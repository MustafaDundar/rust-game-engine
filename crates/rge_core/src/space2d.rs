//! Where the shapes of bodies, areas and `CollisionPolygon2D`s are, so that
//! only what is near has to be compared.
//!
//! The boxes in here only choose candidates. Shapes, places, layers and flags
//! are read from the nodes by those who ask, so a box that is too large costs
//! time and nothing else. One that is too small would lose a collision.
//!
//! Tile maps are not in here: each has the boxes of its own rectangles.

use std::cell::Cell;

use crate::boxes::{Blocks, Bounds, Segment, rank};
use crate::lists::Tag;
use crate::physics::WorldShape;
use crate::rigid::placed;
use crate::touched::{MOVED, SPACE};
use crate::transforms::Areas;
use crate::{
    Affine2, NodeData, NodeId, NodeKind, SceneTree, Shape2D, TileCollider, TileMapLayer, Vec2,
};

const NONE: u32 = u32::MAX;

/// A box and what it is for.
struct Proxy {
    slot: u32,
    /// The convex piece of a `CollisionPolygon2D`.
    piece: u32,
    /// The next one of the same node.
    next: u32,
    /// Around the shape as it is, with some slack.
    exact: Bounds,
    /// The box that is looked at. It has some room, so that what moves a little
    /// does not have to be sorted in again.
    fat: Bounds,
    at: Place,
}

/// The list a proxy is in, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Packed(u32),
    Loose(u32),
    Everywhere(u32),
}

#[derive(Default)]
pub(crate) struct Space2D {
    /// By slot: its first proxy, or `NONE`.
    first: Vec<u32>,
    proxies: Vec<Proxy>,
    free: Vec<u32>,
    /// Most boxes, and whose they are: `NONE` for those that left since.
    packed: Blocks,
    packed_ids: Vec<u32>,
    gone: usize,
    /// Boxes that are new or have moved since the others were packed.
    loose: Vec<(Bounds, u32)>,
    /// How many boxes were looked at since then because they are not packed, or
    /// were and left.
    wasted: Cell<usize>,
    /// Those that no box can hold.
    everywhere: Vec<u32>,
    /// The slots with `SPACE`: their nodes may have changed since.
    noted: Vec<u32>,
    /// What nodes were placed in when they were looked at.
    areas: Areas,
    /// Finds every shape, to see that the boxes left out none.
    #[cfg(test)]
    pub everything: bool,
    /// Compares the boxes with the tree after each change, and each answer with
    /// what a search through everything finds. That takes long.
    #[cfg(test)]
    pub is_checked: bool,
}

/// A shape that may be near.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Found {
    /// The body or area.
    pub collider: NodeId,
    /// Its child that has the shape, if it is not the collider's own.
    pub polygon: Option<NodeId>,
    pub piece: u32,
}

/// The order that shapes are compared in: colliders in tree order, the own
/// shape of each first. Tiles come in the order of `TileMapLayer::colliders`.
pub(crate) type Rank = (u64, u64, u32);

impl Space2D {
    /// The node in this slot is new or may change. It is not in `noted` yet.
    pub fn note(&mut self, slot: u32) {
        self.noted.push(slot);
    }

    /// Takes a node out: it is about to be freed, or to move, after which it
    /// must be noted.
    pub fn forget(&mut self, slot: u32) {
        self.set(slot, std::iter::empty());
    }

    fn first(&self, slot: u32) -> u32 {
        self.first.get(slot as usize).copied().unwrap_or(NONE)
    }

    /// Gives a node these boxes, one for each piece.
    fn set(&mut self, slot: u32, boxes: impl Iterator<Item = Bounds>) {
        let mut last = NONE;
        let mut at = self.first(slot);
        for (piece, exact) in boxes.enumerate() {
            if at == NONE {
                at = self.add(slot, piece as u32, exact);
                self.link(slot, last, at);
            } else {
                self.update(at, exact);
            }
            last = at;
            at = self.proxies[at as usize].next;
        }
        if at != NONE {
            self.link(slot, last, NONE);
        }
        while at != NONE {
            self.leave(at);
            self.free.push(at);
            at = self.proxies[at as usize].next;
        }
    }

    /// Makes `next` the one after `last` among those of a slot.
    fn link(&mut self, slot: u32, last: u32, next: u32) {
        if last != NONE {
            self.proxies[last as usize].next = next;
            return;
        }
        let i = slot as usize;
        if self.first.len() <= i {
            self.first.resize(i + 1, NONE);
        }
        self.first[i] = next;
    }

    fn add(&mut self, slot: u32, piece: u32, exact: Bounds) -> u32 {
        let proxy = Proxy {
            slot,
            piece,
            next: NONE,
            exact,
            fat: exact,
            at: Place::Loose(NONE),
        };
        let i = match self.free.pop() {
            Some(i) => {
                self.proxies[i as usize] = proxy;
                i
            }
            None => {
                self.proxies.push(proxy);
                self.proxies.len() as u32 - 1
            }
        };
        self.join(i);
        i
    }

    fn update(&mut self, i: u32, exact: Bounds) {
        let proxy = &mut self.proxies[i as usize];
        let old = std::mem::replace(&mut proxy.exact, exact);
        let room = 4.0 * exact.longer_side() + 64.0;
        if old == exact || proxy.fat.contains(&exact) && proxy.fat.longer_side() <= room {
            return;
        }
        proxy.fat = exact.grow((exact.longer_side() / 8.0).clamp(1.0, 16.0));
        self.leave(i);
        self.join(i);
    }

    /// Puts a proxy in the list where it belongs until the next packing.
    fn join(&mut self, i: u32) {
        let proxy = &mut self.proxies[i as usize];
        if proxy.fat == Bounds::EVERYWHERE {
            proxy.at = Place::Everywhere(self.everywhere.len() as u32);
            self.everywhere.push(i);
        } else {
            proxy.at = Place::Loose(self.loose.len() as u32);
            self.loose.push((proxy.fat, i));
        }
    }

    fn leave(&mut self, i: u32) {
        match self.proxies[i as usize].at {
            Place::Packed(at) => {
                self.packed_ids[at as usize] = NONE;
                self.gone += 1;
            }
            Place::Loose(at) => {
                self.loose.swap_remove(at as usize);
                if let Some(&(_, moved)) = self.loose.get(at as usize) {
                    self.proxies[moved as usize].at = Place::Loose(at);
                }
            }
            Place::Everywhere(at) => {
                self.everywhere.swap_remove(at as usize);
                if let Some(&moved) = self.everywhere.get(at as usize) {
                    self.proxies[moved as usize].at = Place::Everywhere(at);
                }
            }
        }
    }

    /// Packs all boxes anew when that takes less time than was lost by looking at
    /// those that are loose or left. So few questions among many boxes that move
    /// do not pack them each time, and many questions do.
    fn tidy(&mut self) {
        if self.loose.len() <= 64 && self.gone <= 64 {
            return;
        }
        let live = self.packed_ids.len() - self.gone + self.loose.len();
        let is_mostly_new = live > 2 * self.packed_ids.len();
        if !is_mostly_new && self.wasted.get() <= 64 * live {
            return;
        }
        self.wasted.set(0);
        let packed = self.packed_ids.iter().copied().filter(|&i| i != NONE);
        let ids: Vec<u32> = packed.chain(self.loose.iter().map(|&(_, i)| i)).collect();
        let boxes: Vec<Bounds> = ids.iter().map(|&i| self.proxies[i as usize].fat).collect();
        let order = rank(&boxes);
        self.packed = Blocks::new(order.iter().map(|&i| boxes[i as usize]).collect());
        self.packed_ids = order.iter().map(|&i| ids[i as usize]).collect();
        for (at, &i) in self.packed_ids.iter().enumerate() {
            self.proxies[i as usize].at = Place::Packed(at as u32);
        }
        self.gone = 0;
        self.loose.clear();
    }

    /// Looks again at every node that was noted, and at what is below those that
    /// may be elsewhere.
    fn catch_up(&mut self, tree: &SceneTree) {
        let areas = tree.areas();
        let mut look_at_all = areas != self.areas;
        self.areas = areas;
        if self.noted.is_empty() && !look_at_all {
            return self.tidy();
        }
        let mut looked = self.noted.len();
        let mut branches = Vec::new();
        let mut noted = std::mem::take(&mut self.noted);
        for slot in noted.drain(..) {
            tree.touched.remove(slot, SPACE);
            let node = tree.node_at(slot);
            let Some((id, n)) = node.filter(|_| tree.order.is_in_tree(slot)) else {
                self.forget(slot);
                continue;
            };
            self.look_at(tree, id, n);
            // An update that places the node will not note it again, and before
            // that it may move back, so that nothing looks changed any more.
            let is_pending = tree.transforms.is_pending(slot, n);
            let has_moved = tree.touched.remove(slot, MOVED) || is_pending;
            if is_pending {
                tree.touched.put(slot, MOVED);
            }
            if has_moved && !n.children().is_empty() {
                branches.push(id);
            }
        }
        self.noted = noted;
        if look_at_all || !branches.is_empty() {
            let all = tree.nodes_of([
                Tag::Area2D,
                Tag::StaticBody2D,
                Tag::CharacterBody2D,
                Tag::RigidBody2D,
                Tag::CollisionPolygon2D,
            ]);
            look_at_all |= branches.len() > all.len();
            let key = |id: NodeId| tree.order.key(id.index);
            branches.sort_unstable_by_key(|&id| key(id));
            // Up to where in the tree this has looked already.
            let mut done = 0;
            let ranges = match (look_at_all, all.is_empty()) {
                (_, true) => &[][..],
                (true, _) => &[tree.root()],
                _ => &branches,
            };
            for &top in ranges {
                if key(top) < done {
                    continue;
                }
                done = key(tree.last_below(top)) + 1;
                let from = all.partition_point(|&id| key(id) < key(top));
                for &id in all[from..].iter().take_while(|&&id| key(id) < done) {
                    if let Some(n) = tree.node(id) {
                        self.look_at(tree, id, n);
                        looked += 1;
                    }
                }
            }
        }
        tree.totals.add_nodes(looked);
        self.tidy();
        #[cfg(test)]
        if self.is_checked {
            self.check(tree);
        }
    }

    fn look_at(&mut self, tree: &SceneTree, id: NodeId, node: &NodeData) {
        with_reaches(tree, id, node, |boxes| self.set(id.index, boxes));
    }

    /// Visits every proxy whose box `misses` does not leave out, in any order.
    /// Returns how many boxes it looked at.
    fn near(&self, misses: impl Fn(&Bounds) -> bool, mut visit: impl FnMut(&Proxy)) -> usize {
        let mut visit = |i: u32| visit(&self.proxies[i as usize]);
        self.everywhere.iter().for_each(|&i| visit(i));
        for &(_, i) in self.loose.iter().filter(|(b, _)| !misses(b)) {
            visit(i);
        }
        let mut wasted = self.loose.len();
        let looked = self.packed.near(misses, |at| match self.packed_ids[at] {
            NONE => wasted += 1,
            i => visit(i),
        });
        self.wasted.set(self.wasted.get() + wasted);
        looked + self.loose.len() + self.everywhere.len()
    }

    /// Looks at the whole tree and compares.
    #[cfg(test)]
    fn check(&self, tree: &SceneTree) {
        let live = self.proxies.len() - self.free.len();
        let before = tree.counters();
        let mut seen = 0;
        for id in tree.tree_order() {
            let node = tree.node(id).unwrap();
            let expected: Vec<Bounds> = with_reaches(tree, id, node, |boxes| boxes.collect());
            let mut at = self.first(id.index);
            for (piece, exact) in expected.iter().enumerate() {
                let path = || format!("{}, piece {piece}", tree.path_of(id));
                assert!(at != NONE, "{} is missing", path());
                let p = &self.proxies[at as usize];
                assert_eq!((p.slot, p.piece), (id.index, piece as u32), "{}", path());
                assert_eq!(p.exact, *exact, "{}", path());
                assert!(p.fat.contains(exact), "{}: too small", path());
                match p.at {
                    Place::Packed(i) => assert_eq!(self.packed_ids[i as usize], at),
                    Place::Loose(i) => assert_eq!(self.loose[i as usize], (p.fat, at)),
                    Place::Everywhere(i) => {
                        assert_eq!(self.everywhere[i as usize], at);
                        assert_eq!(p.fat, Bounds::EVERYWHERE);
                    }
                }
                seen += 1;
                at = p.next;
            }
            assert_eq!(at, NONE, "{} has too many boxes", tree.path_of(id));
        }
        assert_eq!(seen, live, "some boxes belong to no node");
        let packed = self.packed_ids.len() - self.gone;
        assert_eq!(packed + self.loose.len() + self.everywhere.len(), live);
        for (at, &i) in self
            .packed_ids
            .iter()
            .enumerate()
            .filter(|(_, i)| **i != NONE)
        {
            let is_there = self.proxies[i as usize].at == Place::Packed(at as u32);
            assert!(is_there, "a box that left is still packed");
        }
        assert_eq!(self.packed.len(), self.packed_ids.len());
        tree.totals.set(before);
    }
}

/// Calls `f` with the boxes of a node: one for a body or an area, even without
/// a shape, and one for each piece of a polygon.
fn with_reaches<R>(
    tree: &SceneTree,
    id: NodeId,
    node: &NodeData,
    f: impl FnOnce(&mut dyn Iterator<Item = Bounds>) -> R,
) -> R {
    let (shape, owner) = match &node.kind {
        NodeKind::Area2D { shape, .. } => (shape, Tag::Area2D),
        NodeKind::StaticBody2D { shape, .. } => (shape, Tag::StaticBody2D),
        NodeKind::RigidBody2D(b) => (&b.shape, Tag::RigidBody2D),
        NodeKind::CharacterBody2D(b) => (&b.shape, Tag::CharacterBody2D),
        NodeKind::CollisionPolygon2D(p) => {
            let g = tree.global_transform(id);
            let place = |&p: &Vec2| g.transform_point2(p);
            let mut reaches = p
                .pieces()
                .iter()
                .map(|piece| WorldShape::poly(piece.iter().map(place)).reach());
            return f(&mut reaches);
        }
        _ => return f(&mut std::iter::empty()),
    };
    let reach = reach_of(*shape, &tree.global_transform(id), owner);
    f(&mut std::iter::once(reach))
}

/// The box around both forms that the engine gives a shape: the one that rays
/// and `move_and_slide` use, and that of the solver, which computes it from the
/// scale and the angle and does not turn characters.
fn reach_of(shape: Shape2D, g: &Affine2, owner: Tag) -> Bounds {
    let world = WorldShape::new(shape, g);
    // Rays and slides pass over empty shapes, except those of rigid bodies. Many
    // levels have such bodies, whose children have the shapes.
    let world = match shape.is_empty() && owner != Tag::RigidBody2D {
        true => world.overlap_reach(),
        false => world.reach(),
    };
    let (x, y) = (g.matrix2.x_axis, g.matrix2.y_axis);
    let is_upright = x.y == 0.0 && y.x == 0.0 && x.x > 0.0 && y.y > 0.0;
    if is_upright || matches!(shape, Shape2D::Circle { .. }) {
        return world;
    }
    let solver = |is_upright| {
        let (min, max) = placed(shape, g, is_upright).aabb();
        let tight = Bounds::new(min, max);
        tight.grow(tight.slack())
    };
    let world = world.union(&solver(false));
    match owner {
        Tag::CharacterBody2D => world.union(&solver(true)),
        _ => world,
    }
}

impl WorldShape {
    /// The box around the shape itself.
    fn tight(&self) -> Bounds {
        match *self {
            WorldShape::Circle { center, radius } => {
                let r = radius.abs();
                Bounds::new(center - r, center + r)
            }
            WorldShape::Rect { min, max } => Bounds::around(&[min, max]),
            WorldShape::Poly { pts, n } => Bounds::around(&pts[..n as usize]),
        }
    }

    /// A box around all that `overlaps` may find. That compares polygons along
    /// both axes first, so even thin ones reach no farther than their corners.
    pub(crate) fn overlap_reach(&self) -> Bounds {
        let tight = self.tight();
        tight.grow(tight.slack())
    }

    /// A box around all points that a test of this shape may take for a hit.
    /// Those tests round, the more the larger the shape and the farther it is
    /// from the origin.
    pub(crate) fn reach(&self) -> Bounds {
        let tight = self.tight();
        let more = match self {
            WorldShape::Poly { pts, n } if !is_thick(&pts[..*n as usize], &tight) => {
                return Bounds::EVERYWHERE;
            }
            // Beyond a sharp corner, points and rays are off by much more than
            // what `slack` allows.
            WorldShape::Poly { .. } => 0.01 * tight.longer_side(),
            _ => 0.0,
        };
        tight.grow(tight.slack() + more)
    }
}

impl WorldShape {
    /// The box around all that `sweep` and `penetration` may find when this
    /// shape moves along `motion`.
    pub(crate) fn reach_along(&self, motion: Vec2) -> Bounds {
        let here = self.reach();
        let there = Bounds::new(here.min + motion, here.max + motion);
        let all = here.union(&there);
        all.grow(all.slack() + Segment::SLACK * (motion.length() + here.longer_side()))
    }
}

/// The box around the reach of all tiles in a box of the map that `g` places.
/// They round where they are in the map, too, which may be much farther from
/// its origin than they are from that of the world.
fn reach_in_map(b: &Bounds, g: &Affine2) -> Bounds {
    let far = b.min.abs().max(b.max.abs());
    let (x, y) = (g.matrix2.x_axis.abs(), g.matrix2.y_axis.abs());
    let farthest = (x * far.x + y * far.y + g.translation.abs()).max_element();
    let center = g.transform_point2(b.center());
    let half = (b.max - b.min) * 0.5;
    let half = x * half.x + y * half.y + 0.01 + 5e-6 * farthest;
    Bounds::new(center - half, center + half)
}

/// Whether a polygon is clearly convex, with its middle clearly inside. The
/// normals of others may point the wrong way, and then they contain points far
/// away. So may what is left of one when a sweep has joined the corners that are
/// nearer than 1e-5 px. Never true with a NaN in it, or with a side so short that
/// it has no normal.
fn is_thick(pts: &[Vec2], tight: &Bounds) -> bool {
    if pts.len() < 3 {
        return false;
    }
    let middle = pts.iter().copied().sum::<Vec2>() / pts.len() as f32;
    let least = 1e-3 + 1e-4 * tight.longer_side() + tight.slack() - 0.01;
    // How far the middle is on the left of each side.
    let left = |i: usize| {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        (a - middle).perp_dot(b - middle) / (b - a).length()
    };
    let first = left(0);
    (0..pts.len()).all(|i| {
        let inside = left(i) * first.signum();
        inside > least && inside.is_finite()
    })
}

impl SceneTree {
    /// Visits every shape of a body or area whose box `misses` does not leave
    /// out, in any order: where it is with all changes so far, whether or not it
    /// is ready, enabled or empty, on any layer. `misses` must be true only for
    /// what is surely not near.
    pub(crate) fn near(&self, misses: impl Fn(&Bounds) -> bool, mut visit: impl FnMut(Found)) {
        self.space.borrow_mut().catch_up(self);
        let space = self.space.borrow();
        #[cfg(test)]
        let misses = |b: &Bounds| !space.everything && misses(b);
        let looked = space.near(misses, |proxy| {
            let Some((id, n)) = self.node_at(proxy.slot) else {
                return;
            };
            let piece = proxy.piece;
            if !matches!(n.kind, NodeKind::CollisionPolygon2D(_)) {
                return visit(Found {
                    collider: id,
                    polygon: None,
                    piece,
                });
            }
            if let Some(collider) = n.parent()
                && let Some(p) = self.node(collider)
                && matches!(
                    p.kind,
                    NodeKind::StaticBody2D { .. } | NodeKind::Area2D { .. }
                )
            {
                visit(Found {
                    collider,
                    polygon: Some(id),
                    piece,
                });
            }
        });
        self.totals.add_boxes(looked);
    }

    /// Visits the rectangles of a tile map that is placed by `g`, but not those
    /// whose box `misses` leaves out, in order.
    pub(crate) fn tiles_near(
        &self,
        (id, map, g): (NodeId, &TileMapLayer, &Affine2),
        misses: impl Fn(&Bounds) -> bool,
        mut visit: impl FnMut(Found, &TileCollider, WorldShape),
    ) {
        #[cfg(test)]
        let is_everything = self.space.borrow().everything;
        #[cfg(test)]
        let misses = |b: &Bounds| !is_everything && misses(b);
        let tiles = map.colliders();
        let misses = |b: &Bounds| misses(&reach_in_map(b, g));
        let looked = map.blocks().near(misses, |i| {
            let c = &tiles[i];
            let (a, b) = (g.transform_point2(c.min), g.transform_point2(c.max));
            let (min, max) = (a.min(b), a.max(b));
            let found = Found {
                collider: id,
                polygon: None,
                piece: i as u32,
            };
            visit(found, c, WorldShape::Rect { min, max });
        });
        self.totals.add_boxes(looked);
    }

    /// Where a shape comes in the order of comparing, until the tree changes.
    pub(crate) fn rank_of(&self, found: &Found) -> Rank {
        let key = |id: NodeId| self.order.key(id.index);
        (
            key(found.collider),
            // Never that of the root, which has no parent.
            found.polygon.map_or(0, key),
            found.piece,
        )
    }

    /// Runs a check, if this tree wants them, without counting its work. In it,
    /// queries find everything.
    #[cfg(test)]
    pub(crate) fn check_answer(&self, check: impl FnOnce()) {
        if self.space.borrow().is_checked {
            let before = self.counters();
            let set = |is_on: bool| {
                let mut space = self.space.borrow_mut();
                (space.everything, space.is_checked) = (is_on, !is_on);
            };
            set(true);
            check();
            set(false);
            self.totals.set(before);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{RayTest, penetration, sweep};
    use crate::random_scenes::{Purpose, bodies};
    use crate::{Ctx, Node, RayQuery, Rect2, Script, vec2};

    /// `from..to` in this environment variable, for longer runs by hand.
    fn range(variable: &str, usual: std::ops::Range<u64>) -> std::ops::Range<u64> {
        let Ok(text) = std::env::var(variable) else {
            return usual;
        };
        let (from, to) = text.split_once("..").expect("from..to");
        from.parse().unwrap()..to.parse().unwrap()
    }

    /// Nothing may change when all shapes are compared with all others instead.
    #[test]
    fn boxes_leave_out_nothing_that_matters() {
        let seeds = range("RGE_SPACE_SCENES", 2000..2064);
        let is_by_hand = std::env::var_os("RGE_SPACE_SCENES").is_some();
        let compare = |seed: u64| {
            let [with_boxes, with_everything] = [false, true].map(|everything| {
                let tree = SceneTree::new();
                tree.space.borrow_mut().everything = everything;
                let is_checked = !everything && (is_by_hand || seed.is_multiple_of(8));
                tree.space.borrow_mut().is_checked = is_checked;
                let purpose = Purpose {
                    every_kind: true,
                    all_details: is_by_hand,
                };
                bodies::play(tree, seed, purpose)
            });
            for (frame, (a, b)) in with_boxes.iter().zip(&with_everything).enumerate() {
                for (a, b) in a.lines().zip(b.lines()) {
                    assert_eq!(a, b, "scene {seed}, frame {frame}");
                }
            }
            assert!(with_boxes == with_everything);
        };
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        std::thread::scope(|s| {
            for i in 0..threads {
                let seeds = seeds.clone();
                s.spawn(move || seeds.skip(i).step_by(threads).for_each(compare));
            }
        });
    }

    struct Random(u64);

    impl Random {
        /// From 0 up to 1.
        fn unit(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }

        fn below(&mut self, n: usize) -> usize {
            (self.unit() * n as f32) as usize
        }

        /// From `low` to `high`, each power of ten as often.
        fn scaled(&mut self, low: f32, high: f32) -> f32 {
            low * (high / low).powf(self.unit())
        }

        fn sign(&mut self) -> f32 {
            [-1.0, 1.0][self.below(2)]
        }

        fn direction(&mut self) -> Vec2 {
            match self.below(4) {
                0 => [Vec2::X, Vec2::Y, Vec2::NEG_X, Vec2::NEG_Y][self.below(4)],
                1 => {
                    // Almost along an axis.
                    let little = self.sign() * self.scaled(1e-8, 1e-2);
                    let d = vec2(self.sign(), little);
                    if self.below(2) == 0 {
                        d
                    } else {
                        vec2(d.y, d.x)
                    }
                }
                _ => Vec2::from_angle(self.unit() * 7.0),
            }
        }

        fn shape(&mut self) -> Shape2D {
            let size = self.scaled(1e-2, 1e5);
            let other = match self.below(3) {
                0 => size * self.scaled(1e-5, 1.0),
                _ => size * self.scaled(0.1, 1.0),
            };
            match self.below(4) {
                0 => Shape2D::Circle { radius: size * 0.5 },
                1 => Shape2D::Rect {
                    size: vec2(size, other),
                },
                2 => Shape2D::Rect {
                    size: vec2(other, size),
                },
                _ => {
                    let points: Vec<Vec2> = (0..3 + self.below(6))
                        .map(|_| vec2(self.unit() * size, self.unit() * other))
                        .collect();
                    Shape2D::convex(&points).unwrap_or(Shape2D::Circle { radius: size })
                }
            }
        }

        fn place(&mut self) -> Affine2 {
            let far = self.scaled(1.0, 1e6);
            let at = vec2(self.unit() - 0.5, self.unit() - 0.5) * 2.0 * far;
            let angle = match self.below(3) {
                0 => 0.0,
                1 => self.sign() * self.scaled(1e-7, 1e-2),
                _ => self.unit() * 7.0,
            };
            let scale = match self.below(3) {
                0 => vec2(self.scaled(0.1, 10.0), self.sign() * self.scaled(0.1, 10.0)),
                _ => Vec2::ONE,
            };
            Affine2::from_scale_angle_translation(scale, angle, at)
        }

        /// One in 8 is so large that products of lengths are endless.
        fn often_one(&mut self) -> f32 {
            match self.below(8) {
                0 => self.scaled(1.0, 1e25),
                _ => 1.0,
            }
        }

        /// Not turned.
        fn mover(&mut self, near: Vec2, size: f32) -> WorldShape {
            let size = match self.below(3) {
                0 => self.scaled(1e-2, 1e3),
                _ => size * self.scaled(1e-2, 1.0),
            };
            let shape = match self.below(2) {
                0 => Shape2D::Circle { radius: size * 0.5 },
                _ => Shape2D::Rect {
                    size: vec2(size, size * self.scaled(0.01, 1.0)),
                },
            };
            WorldShape::unrotated(shape, &Affine2::from_translation(near))
        }

        /// A point on the edge of a shape, often a corner.
        fn on(&mut self, shape: &WorldShape) -> Vec2 {
            let corners = shape.corners();
            if let WorldShape::Circle { center, radius } = *shape {
                return center + self.direction().normalize() * radius;
            }
            let i = self.below(corners.len());
            let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
            match self.below(3) {
                0 => a,
                _ => a.lerp(b, self.unit()),
            }
        }
    }

    fn checked_tree() -> SceneTree {
        let tree = SceneTree::new();
        tree.space.borrow_mut().is_checked = true;
        tree
    }

    /// What `intersect_ray` hits on the way down from 100 px above `at`.
    fn below(tree: &SceneTree, at: Vec2) -> Option<NodeId> {
        let ray = RayQuery::new(at - vec2(0.0, 100.0), at).with_areas(true);
        tree.intersect_ray(&ray).map(|hit| hit.collider)
    }

    /// Adds a node that queries can see.
    fn add(tree: &mut SceneTree, parent: NodeId, node: Node) -> NodeId {
        let id = tree.add_child(parent, node);
        tree.flush_ready();
        id
    }

    fn small(name: &str) -> Node {
        Node::static_body(name, Shape2D::Circle { radius: 5.0 })
    }

    fn move_to(tree: &mut SceneTree, id: NodeId, at: Vec2) {
        tree.node_mut(id).unwrap().transform.position = at;
    }

    const HERE: Vec2 = Vec2::new(300.0, 300.0);
    const THERE: Vec2 = Vec2::new(-300.0, 300.0);

    #[test]
    fn what_is_below_a_node_that_moves_moves() {
        let mut tree = checked_tree();
        let root = tree.root();
        let top = add(&mut tree, root, Node::node2d("Top"));
        let middle = add(&mut tree, top, Node::node2d("Middle"));
        let body = add(&mut tree, middle, small("Body"));
        let layer = add(&mut tree, root, Node::canvas_layer("Layer", 1));
        add(&mut tree, layer, small("Still"));
        tree.update_transforms();
        assert_eq!(below(&tree, Vec2::ZERO), Some(body));
        // With and without an update, a question, or both in between.
        for i in 0..64 {
            for (id, at) in [(top, HERE), (middle, HERE), (top, THERE), (middle, THERE)] {
                move_to(&mut tree, id, at);
                if i & 1 != 0 {
                    let on = tree.global_transform(body).translation;
                    assert_eq!(below(&tree, on), Some(body));
                }
                if i & 2 != 0 {
                    tree.update_transforms();
                }
                move_to(&mut tree, id, Vec2::ZERO);
                if i & 4 != 0 {
                    tree.update_transforms();
                }
                if i & 8 != 0 {
                    let on = tree.global_transform(body).translation;
                    assert_eq!(below(&tree, on), Some(body));
                }
                if i & 16 != 0 {
                    move_to(&mut tree, id, at);
                    move_to(&mut tree, if id == top { middle } else { top }, at);
                }
                if i & 32 != 0 {
                    tree.update_transforms();
                }
                let on = tree.global_transform(body).translation;
                assert_eq!(below(&tree, on), Some(body), "{i}");
            }
        }
    }

    #[test]
    fn a_node_that_moved_before_it_got_a_child() {
        for is_added in [true, false] {
            let mut tree = checked_tree();
            let root = tree.root();
            let parent = add(&mut tree, root, Node::node2d("Parent"));
            let mut body = add(&mut tree, root, small("Body"));
            tree.update_transforms();
            assert_eq!(below(&tree, Vec2::ZERO), Some(body));
            move_to(&mut tree, parent, HERE);
            assert_eq!(below(&tree, HERE), None);
            if is_added {
                body = add(&mut tree, parent, small("Child"));
            } else {
                tree.reparent(body, parent);
            }
            assert_eq!(below(&tree, HERE), Some(body));
            // Back to where the last update stored it.
            move_to(&mut tree, parent, THERE);
            assert_eq!(below(&tree, THERE), Some(body));
            move_to(&mut tree, parent, Vec2::ZERO);
            assert_eq!(below(&tree, HERE), None);
            let on = tree.intersect_point(Vec2::ZERO, 1);
            assert!(on.contains(&body), "{on:?}");
        }
    }

    /// Adds a body to its node, which is being freed.
    struct LeavesOne;

    impl Script for LeavesOne {
        fn exit_tree(&mut self, ctx: &mut Ctx) {
            ctx.add_child(small("Late"));
            // So that it gets a box, though no one can hit it yet.
            assert!(below(ctx.tree, HERE).is_none());
        }
    }

    #[test]
    fn nodes_that_are_gone_leave_nothing_behind() {
        let mut tree = checked_tree();
        let root = tree.root();
        let node = Node::node2d("Dying").with_position(HERE);
        let dying = add(&mut tree, root, node.with_script(LeavesOne));
        tree.update_transforms();
        tree.queue_free(dying);
        tree.flush_free();
        assert_eq!(below(&tree, HERE), None);
        // The slot of a body is used again, by a node that is none, and by a
        // polygon, whose slot a body gets.
        let square = [(0.0, 0.0), (9.0, 0.0), (9.0, 9.0), (0.0, 9.0)].map(Vec2::from);
        for other in [
            Node::node2d("Other"),
            Node::collision_polygon("Other", square.to_vec()),
        ] {
            let body = add(&mut tree, root, small("Body").with_position(HERE));
            assert_eq!(below(&tree, HERE), Some(body));
            tree.queue_free(body);
            tree.flush_free();
            let area = add(&mut tree, root, Node::area("Area", Shape2D::EMPTY));
            let id = add(&mut tree, area, other);
            assert!(area.index == body.index || id.index == body.index);
            assert_eq!(below(&tree, HERE), None);
            // An old handle notes the new node, before that one moves.
            tree.node_mut(body);
            move_to(&mut tree, area, HERE);
            let is_polygon = matches!(tree.node(id).unwrap().kind, NodeKind::CollisionPolygon2D(_));
            let expected = is_polygon.then_some(area);
            assert_eq!(below(&tree, HERE + vec2(4.0, 4.0)), expected);
            tree.queue_free(area);
            tree.flush_free();
        }
    }

    #[test]
    fn a_change_of_the_window_moves_what_is_anchored() {
        let mut tree = checked_tree();
        tree.set_window_size(vec2(400.0, 400.0), 1.0);
        let root = tree.root();
        let layer = Node::canvas_layer("Layer", 1).with_follow_safe_area(true);
        let layer = add(&mut tree, root, layer);
        let inner = add(&mut tree, layer, Node::canvas_layer("Inner", 2));
        let body = |name| small(name).with_anchor(Vec2::ONE);
        let bodies = [root, layer, inner].map(|p| add(&mut tree, p, body("Body")));
        for body in bodies {
            assert!(tree.intersect_point(vec2(400.0, 400.0), 1).contains(&body));
        }
        let corner = vec2(300.0, 350.0);
        tree.set_window_safe_area(Some(Rect2::new(Vec2::ZERO, corner)));
        let at = |tree: &SceneTree, p| tree.intersect_point(p, 1);
        assert_eq!(at(&tree, corner), [bodies[1]]);
        tree.set_window_size(vec2(1000.0, 1000.0), 1.0);
        for body in bodies {
            let on = tree.global_transform(body).translation;
            assert!(at(&tree, on).contains(&body));
        }
    }

    #[test]
    fn many_shapes_are_packed_and_found_again() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let place = |i: usize| vec2((i % 50) as f32, (i / 50) as f32) * 20.0;
        let mut ids: Vec<NodeId> = (0..2500)
            .map(|i| add(&mut tree, root, small("Body").with_position(place(i))))
            .collect();
        for round in 0..6 {
            for (i, &id) in ids.iter().enumerate() {
                let by = match round {
                    0 => Vec2::ZERO,
                    // Within the room of its box, or far beyond it.
                    1 | 2 => vec2(0.5, 0.0),
                    _ if i % 3 == 0 => vec2(4000.0, 0.0),
                    _ => Vec2::ZERO,
                };
                tree.node_mut(id).unwrap().transform.position += by;
            }
            // Some questions look at those that moved one by one, before that has
            // cost as much as packing them all.
            for _ in 0..100 {
                assert!(below(&tree, vec2(0.0, -10.0)).is_none());
            }
            for &id in ids.iter().step_by(97) {
                let on = tree.global_transform(id).translation;
                let before = tree.counters();
                assert_eq!(tree.intersect_point(on, 1), [id]);
                let looked = tree.counters().since(before).boxes_tested;
                assert!(looked < 600, "round {round}: looked at {looked} boxes");
            }
            tree.space.borrow().check(&tree);
            // Those that go must not come back.
            for id in ids.split_off(ids.len() * 3 / 4) {
                let on = tree.global_transform(id).translation;
                tree.queue_free(id);
                tree.flush_free();
                assert_eq!(tree.intersect_point(on, 1), []);
            }
            tree.space.borrow().check(&tree);
        }
    }

    #[test]
    fn the_first_of_equal_hits_is_the_first_in_the_tree() {
        let mut tree = checked_tree();
        let root = tree.root();
        let size = vec2(100.0, 10.0);
        let floor = |name| Node::static_body(name, Shape2D::Rect { size }).with_position(HERE);
        let [a, b, c] = ["A", "B", "C"].map(|name| add(&mut tree, root, floor(name)));
        assert_eq!(below(&tree, HERE), Some(a));
        assert_eq!(tree.intersect_point(HERE, 1), [a, b, c]);
        tree.move_child(a, 2);
        assert_eq!(below(&tree, HERE), Some(b));
        assert_eq!(tree.intersect_point(HERE, 1), [b, c, a]);
        // Keys change, and not every node was noted.
        tree.make_room();
        tree.move_child(b, 1);
        assert_eq!(below(&tree, HERE), Some(c));
        assert_eq!(tree.intersect_point(HERE, 1), [c, b, a]);
        // The own shape comes before the pieces, which come in order.
        let outline = [(-50.0, -5.0), (50.0, -5.0), (50.0, 5.0), (-50.0, 5.0)].map(Vec2::from);
        let polygon = || Node::collision_polygon("Piece", outline.to_vec());
        tree.reparent(a, c);
        add(&mut tree, c, polygon());
        let body = add(&mut tree, a, polygon());
        tree.move_child(body, 0);
        tree.make_room();
        assert_eq!(below(&tree, HERE), Some(c));
        assert_eq!(tree.intersect_point(HERE, 1), [c, b]);
    }

    /// Whatever the exact tests take for a hit, the boxes must let through.
    #[test]
    fn boxes_have_room_for_rounding() {
        // How often a test hit, so that this does not test nothing.
        let mut hits = [0u64; 6];
        for seed in range("RGE_ROUNDING_CASES", 0..100_000) {
            let r = &mut Random((seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let (shape, mut g) = (r.shape(), r.place());
            let far = r.often_one();
            match r.below(2) {
                0 => g.translation *= far,
                _ => g = Affine2::from_scale(Vec2::splat(far)) * g,
            }
            let world = WorldShape::new(shape, &g);
            let reach = reach_of(shape, &g, Tag::RigidBody2D);
            let target = r.on(&world);
            let size = match world {
                WorldShape::Circle { radius, .. } => radius * 2.0,
                _ => Bounds::around(&world.corners()).longer_side(),
            };
            // Nearly on the edge: often a little less or more than touching.
            let coarse = size + target.abs().max_element();
            let off = match r.below(7) {
                // Thin polygons may hold points far away.
                6 => size * r.scaled(1e-2, 10.0),
                i => coarse * [0.0, 1e-7, 1e-6, 1e-5, 1e-4, 1e-3][i],
            };
            let outward = (target - world.center()).normalize_or(Vec2::X);
            let off = off
                * match r.below(3) {
                    0 => outward,
                    _ => r.direction(),
                };
            let about = || format!("case {seed}: {shape:?} at {g}, {off} off {target}");

            // A ray that grazes the edge there, or ends there.
            let dir = r.direction() * r.scaled(1e-2, 1e5) * r.often_one();
            let from = target + off - dir * r.unit();
            let to = match r.below(3) {
                0 => target + off,
                _ => from + dir,
            };
            let line = Segment::new(from, to);
            if world.ray(from, to - from) != RayTest::Miss {
                hits[0] += 1;
                assert!(!line.misses(&reach), "{}: ray {from} {to}", about());
            }

            let point = target + off;
            let near = Bounds::around(&[point]);
            if world.contains(point) {
                hits[1] += 1;
                let near = near.grow(near.slack());
                assert!(!near.is_apart(&reach), "{}: point", about());
            }

            // A mover that just reaches the edge.
            let mover = r.mover(target + off, size);
            let toward = r.on(&mover) - mover.center();
            let motion = match r.below(4) {
                0 => r.direction() * r.scaled(1e-3, 1e4),
                _ => toward * r.scaled(1e-3, 1e2),
            } * r.often_one();
            let back = toward + motion * [0.0, 0.5, 1.0][r.below(3)];
            let shift = |s: WorldShape, by: Vec2| match s {
                WorldShape::Circle { center, radius } => WorldShape::Circle {
                    center: center + by,
                    radius,
                },
                WorldShape::Rect { min, max } => WorldShape::Rect {
                    min: min + by,
                    max: max + by,
                },
                other => other,
            };
            let mover = shift(mover, -back);
            if let Some(hit) = sweep(&mover, motion, &world) {
                hits[2] += 1;
                let near = mover.reach_along(motion);
                assert!(
                    !near.is_apart(&reach),
                    "{}: {mover:?} along {motion}: {hit:?}",
                    about()
                );
            }
            let near = mover.reach_along(Vec2::ZERO);
            if penetration(&mover, &world).is_some() {
                hits[3] += 1;
                assert!(!near.is_apart(&reach), "{}: {mover:?} inside", about());
            }

            // Another shape that touches there.
            let (other, mut h) = (r.shape(), r.place());
            let on_other = r.on(&WorldShape::new(other, &h));
            h.translation += target + off - on_other;
            let other_world = WorldShape::new(other, &h);
            let other_reach = reach_of(other, &h, Tag::RigidBody2D);
            if world.overlaps(&other_world) || other_world.overlaps(&world) {
                hits[4] += 1;
                assert!(!reach.is_apart(&other_reach), "{}: {other:?} {h}", about());
                let (a, b) = (world.overlap_reach(), other_world.overlap_reach());
                assert!(!a.is_apart(&b), "{}: {other:?} {h}", about());
            }
            let boxes = |s, g| {
                [false, true].map(|is_upright| {
                    let (min, max) = placed(s, g, is_upright).aabb();
                    Bounds { min, max }
                })
            };
            let [reach, other_reach] =
                [(shape, &g), (other, &h)].map(|(s, g)| reach_of(s, g, Tag::CharacterBody2D));
            for a in boxes(shape, &g) {
                for b in boxes(other, &h) {
                    if !a.is_apart(&b) {
                        hits[5] += 1;
                        assert!(!reach.is_apart(&other_reach), "{}: {other:?} {h}", about());
                    }
                }
            }
        }
        println!("{hits:?} hits");
        assert!(hits.iter().all(|&n| n > 1000), "{hits:?} hits");
    }

    /// Points beyond the tip of a thin polygon, and rays that pass it, are taken
    /// for hits much farther away than those at other shapes.
    #[test]
    fn boxes_have_room_beyond_sharp_corners() {
        let mut far_hits = [0; 2];
        for seed in range("RGE_ROUNDING_CASES", 0..100_000) {
            let r = &mut Random((seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let size = r.scaled(1.0, 1e6);
            let tip = (vec2(r.unit(), r.unit()) * 2.0 - 1.0) * r.scaled(1.0, 1e6);
            let (out, angle) = (r.direction().normalize(), r.scaled(2e-4, 1e-2));
            let side = |angle| tip - Vec2::from_angle(angle).rotate(out) * size;
            let shape = WorldShape::poly([tip, side(-0.5 * angle), side(0.5 * angle)]);
            let (reach, small) = (shape.reach(), shape.overlap_reach());
            let point = tip + out * size * r.scaled(1e-6, 1e-2);
            let about = || format!("case {seed}: {shape:?}, {point}");
            if shape.contains(point) {
                let near = Bounds::around(&[point]);
                let near = near.grow(near.slack());
                assert!(!near.is_apart(&reach), "{}", about());
                far_hits[0] += usize::from(near.is_apart(&small));
            }
            let way = r.direction() * size * r.scaled(1e-3, 1.0);
            let line = Segment::new(point - way, point + way);
            if shape.ray(point - way, way * 2.0) != RayTest::Miss {
                assert!(!line.misses(&reach), "{}, ray along {way}", about());
                far_hits[1] += usize::from(line.misses(&small));
            }
        }
        // Without the room for polygons these would be lost.
        println!("{far_hits:?} far hits");
        assert!(far_hits.iter().all(|&n| n > 10), "{far_hits:?}");
    }

    /// In all of these the tests round away corners or sides, and what is left is
    /// hit anywhere.
    #[test]
    fn tiny_polygons_are_hit_as_without_boxes() {
        let octagon: Vec<Vec2> = (0..8)
            .map(|i| Vec2::from_angle(i as f32 * std::f32::consts::FRAC_PI_4) * 10.0)
            .collect();
        let octagon = Shape2D::convex(&octagon).unwrap();
        let splinter = [
            (-0.35311037, 0.41002792),
            (0.39264376, -3.1190568),
            (0.394_151_1, -3.1191364),
            (0.40137282, -3.1152316),
        ];
        let splinter = Shape2D::convex(&splinter.map(Vec2::from)).unwrap();
        let mut hits = [0; 2];
        for i in 0..400 {
            let scale = 1e-26 * 10f32.powf(i as f32 * 0.02);
            let turn = [0.0, 0.3, 0.785][i % 3];
            let [with_boxes, with_everything] = [false, true].map(|everything| {
                let mut tree = SceneTree::new();
                tree.space.borrow_mut().everything = everything;
                let root = tree.root();
                let node = Node::static_body("Octagon", octagon).with_rotation(turn);
                add(&mut tree, root, node.with_scale(Vec2::splat(scale)));
                tree.intersect_point(vec2(500.0, 300.0), 1).len()
            });
            assert_eq!(
                with_boxes, with_everything,
                "scale {scale}, turned by {turn}"
            );
            hits[0] += with_everything;
        }
        let beside = (vec2(-32.41965, 153.41612), vec2(1.68e-5, 0.0));
        let falling = (vec2(15.0, -0.1), vec2(0.0, 0.2));
        for (is_splinter, size, (at, velocity)) in [
            (true, vec2(8.8e-8, 2.4e-6), beside),
            (true, Vec2::splat(2e-7), beside),
            (true, Vec2::ZERO, beside),
            (false, vec2(1.4e-5, 2e-7), falling),
        ] {
            let [with_boxes, with_everything] = [false, true].map(|everything| {
                let mut tree = SceneTree::new();
                tree.space.borrow_mut().everything = everything;
                let root = tree.root();
                let node = match is_splinter {
                    true => {
                        let node = Node::static_body("Splinter", splinter);
                        node.with_scale(Vec2::splat(1e-3))
                    }
                    false => Node::rigid_body("Point", Shape2D::EMPTY).with_rotation(0.3),
                };
                add(&mut tree, root, node);
                let body = Node::character_body("Body", Shape2D::Rect { size });
                let body = add(&mut tree, root, body.with_position(at));
                tree.body_mut(body).unwrap().velocity = velocity;
                usize::from(tree.move_and_slide(body, 1.0))
            });
            assert_eq!(with_boxes, with_everything, "{size}");
            hits[1] += with_everything;
        }
        assert!(hits[0] > 100 && hits[1] == 4, "{hits:?}");
    }

    /// Bodies whose children have the shapes, as levels are made.
    #[test]
    fn turned_bodies_without_a_shape_are_not_everywhere() {
        let outline = [(-20.0, -10.0), (20.0, -10.0), (20.0, 10.0), (-20.0, 10.0)];
        let outline: Vec<Vec2> = outline.map(Vec2::from).to_vec();
        let count = 400;
        let place = |i: usize| vec2((i % 20) as f32, (i / 20) as f32) * 60.0;
        let mut tree = checked_tree();
        let root = tree.root();
        for i in 0..count {
            let piece = Node::collision_polygon("Piece", outline.clone());
            let kind = match i % 4 {
                0 => Node::area("Level", Shape2D::EMPTY),
                _ => Node::static_body("Level", Shape2D::EMPTY),
            };
            let node = kind.with_rotation(0.3).with_position(place(i));
            tree.add_child(root, node.with_child(piece));
        }
        tree.physics_step(0.1);
        for i in (0..count).step_by(37) {
            let before = tree.counters();
            assert!(below(&tree, place(i)).is_some());
            let work = tree.counters().since(before);
            assert!(work.boxes_tested < 150, "{work:?}");
        }
        let before = tree.counters();
        tree.physics_step(0.1);
        // Each area asks for its own shape and for the piece.
        let each = tree.counters().since(before).boxes_tested / (count as u64 / 4);
        assert!(each < 200, "{each} boxes for each area");
    }

    /// Only `overlaps` asks for them, if they are turned.
    #[test]
    fn empty_shapes_touch_only_what_is_near() {
        let mut hits = 0;
        for seed in 0..100_000 {
            let r = &mut Random((seed + 1_u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let long = r.scaled(1e-2, 1e3);
            let size = [Vec2::ZERO, vec2(0.0, long), vec2(-long, long)][r.below(3)];
            let (empty, mut g) = (Shape2D::Rect { size }, r.place());
            let (shape, h) = (r.shape(), r.place());
            let world = WorldShape::new(shape, &h);
            let on = world.center().lerp(r.on(&world), r.scaled(0.1, 1.1));
            g.translation = on;
            assert!(empty.is_empty());
            if WorldShape::new(empty, &g).overlaps(&world) {
                hits += 1;
                let reach = reach_of(empty, &g, Tag::StaticBody2D);
                let is_apart = reach.is_apart(&world.overlap_reach());
                assert!(!is_apart, "case {seed}: {empty:?} at {g}, {shape:?} at {h}");
            }
        }
        assert!(hits > 1000, "{hits} hits");
    }

    #[test]
    fn boxes_of_tiles_have_room_for_rounding() {
        for seed in range("RGE_ROUNDING_CASES", 0..100_000) {
            let r = &mut Random((seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let far = r.scaled(1.0, 1e8);
            let min = (vec2(r.unit(), r.unit()) * 2.0 - 1.0) * far;
            let tile = Bounds::new(min, min + vec2(r.scaled(1.0, 1e4), r.scaled(1.0, 1e3)));
            let mut g = r.place();
            g.matrix2 *= r.often_one();
            if r.below(2) == 0 {
                // Back to near the origin of the world.
                g.translation = r.place().translation - g.transform_vector2(min);
            }
            let (a, b) = (g.transform_point2(tile.min), g.transform_point2(tile.max));
            let (min, max) = (a.min(b), a.max(b));
            let reach = WorldShape::Rect { min, max }.reach();
            let near = reach_in_map(&tile, &g);
            assert!(
                near.contains(&reach),
                "case {seed}: {reach:?} not in {near:?}"
            );
        }
    }

    #[test]
    fn tiles_are_found_wherever_the_map_is() {
        use crate::{TextureId, TileCollision, TileMapLayer, TileSet};
        let tiles = TileSet::new(TextureId::WHITE, (16, 16), (1, 1))
            .with_collision((0, 0), TileCollision::Solid);
        // Far from the origin of the map; the node brings it back, smaller.
        let corner = 100_000;
        let mut map = TileMapLayer::new(tiles);
        for i in 0..200 {
            map.set_cell((corner + i % 20 * 2, corner + i / 20 * 2), (0, 0));
        }
        let scale = 0.25;
        let origin = Vec2::splat(-(corner as f32) * 16.0 * scale);
        let node = |map: &TileMapLayer| {
            let node = Node::tilemap("Map", map.clone()).with_position(origin);
            node.with_scale(Vec2::splat(scale))
        };
        let mut tree = checked_tree();
        let root = tree.root();
        let id = add(&mut tree, root, node(&map));
        for (x, y) in [(0, 0), (19, 0), (7, 5), (19, 9)] {
            let on = vec2(x as f32, y as f32) * 8.0 + 2.0;
            let before = tree.counters();
            assert_eq!(tree.intersect_point(on, 1), [id]);
            assert_eq!(tree.intersect_point(on + 4.0, 1), []);
            let work = tree.counters().since(before);
            assert!(work.boxes_tested < 100, "{work:?}");
            assert!(work.pairs_tested < 20, "{work:?}");
        }
        // No one builds the rectangles of a map that collides with nothing.
        map.collision_enabled = false;
        map.set_cell((0, 0), (0, 0));
        tree.queue_free(id);
        tree.flush_free();
        let id = add(&mut tree, root, node(&map));
        add(&mut tree, root, Node::rigid_body("Rigid", Shape2D::EMPTY));
        add(&mut tree, root, Node::area("Area", Shape2D::EMPTY));
        tree.physics_step(0.1);
        assert_eq!(tree.intersect_point(Vec2::splat(2.0), 1), []);
        let kind = &tree.node(id).unwrap().kind;
        assert!(matches!(kind, NodeKind::TileMapLayer(t) if !t.has_built_colliders()));
    }
}

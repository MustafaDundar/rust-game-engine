//! Ray queries and the `RayCast2D` node, mirroring Godot's
//! `PhysicsDirectSpaceState2D.intersect_ray` / `intersect_point` and `RayCast2D`.

use glam::Vec2;

use crate::boxes::{Bounds, Segment};
use crate::lists::Tag;
use crate::physics::{RayTest, WorldShape};
use crate::space2d::Found;
use crate::{NodeData, NodeId, NodeKind, SceneTree};

/// Parameters of [`SceneTree::intersect_ray`] (Godot's `PhysicsRayQueryParameters2D`).
#[derive(Clone, Debug, PartialEq)]
pub struct RayQuery {
    /// Start of the ray, in global coordinates.
    pub from: Vec2,
    /// End of the ray, in global coordinates.
    pub to: Vec2,
    /// Layers the ray can hit. Godot's default is every layer.
    pub collision_mask: u32,
    /// Nodes the ray ignores.
    pub exclude: Vec<NodeId>,
    pub collide_with_bodies: bool,
    pub collide_with_areas: bool,
    /// Report shapes the ray starts inside of (with a zero normal at `from`).
    pub hit_from_inside: bool,
}

impl RayQuery {
    /// A ray from `from` to `to` hitting bodies on every layer.
    pub fn new(from: Vec2, to: Vec2) -> Self {
        Self {
            from,
            to,
            collision_mask: u32::MAX,
            exclude: Vec::new(),
            collide_with_bodies: true,
            collide_with_areas: false,
            hit_from_inside: false,
        }
    }

    pub fn with_mask(mut self, mask: u32) -> Self {
        self.collision_mask = mask;
        self
    }

    pub fn with_exclude(mut self, exclude: impl IntoIterator<Item = NodeId>) -> Self {
        self.exclude.extend(exclude);
        self
    }

    pub fn with_areas(mut self, collide_with_areas: bool) -> Self {
        self.collide_with_areas = collide_with_areas;
        self
    }

    pub fn with_bodies(mut self, collide_with_bodies: bool) -> Self {
        self.collide_with_bodies = collide_with_bodies;
        self
    }

    pub fn with_hit_from_inside(mut self, hit_from_inside: bool) -> Self {
        self.hit_from_inside = hit_from_inside;
        self
    }
}

/// The first thing a ray hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// The body, area or tile map that was hit.
    pub collider: NodeId,
    /// Where the ray entered it, in global coordinates.
    pub position: Vec2,
    /// Surface normal there; zero if the ray started inside.
    pub normal: Vec2,
}

/// State of a `RayCast2D` node. It casts from the node's origin to
/// `target_position` (in the node's own space) every physics frame, before
/// `physics_process`, like Godot.
#[derive(Clone, Debug, PartialEq)]
pub struct RayCast {
    pub enabled: bool,
    /// End of the ray relative to the node. Godot's default points 50 px down.
    pub target_position: Vec2,
    pub collision_mask: u32,
    /// Ignore the parent node (so a ray on a player does not hit the player).
    pub exclude_parent: bool,
    pub hit_from_inside: bool,
    pub collide_with_areas: bool,
    pub collide_with_bodies: bool,
    exceptions: Vec<NodeId>,
    pub(crate) result: Option<RayHit>,
}

impl Default for RayCast {
    fn default() -> Self {
        Self {
            enabled: true,
            target_position: Vec2::new(0.0, 50.0),
            collision_mask: 1,
            exclude_parent: true,
            hit_from_inside: false,
            collide_with_areas: false,
            collide_with_bodies: true,
            exceptions: Vec::new(),
            result: None,
        }
    }
}

impl RayCast {
    pub fn new(target_position: Vec2) -> Self {
        Self {
            target_position,
            ..Self::default()
        }
    }

    /// True if the ray hit something in the last update.
    pub fn is_colliding(&self) -> bool {
        self.result.is_some()
    }

    /// The full result of the last update.
    pub fn hit(&self) -> Option<RayHit> {
        self.result
    }

    pub fn collider(&self) -> Option<NodeId> {
        self.result.map(|h| h.collider)
    }

    /// Where the ray hit, in global coordinates (zero if it hit nothing).
    pub fn collision_point(&self) -> Vec2 {
        self.result.map_or(Vec2::ZERO, |h| h.position)
    }

    /// Surface normal at the hit (zero if it hit nothing or started inside).
    pub fn collision_normal(&self) -> Vec2 {
        self.result.map_or(Vec2::ZERO, |h| h.normal)
    }

    pub fn add_exception(&mut self, id: NodeId) {
        if !self.exceptions.contains(&id) {
            self.exceptions.push(id);
        }
    }

    pub fn remove_exception(&mut self, id: NodeId) {
        self.exceptions.retain(|&e| e != id);
    }

    pub fn clear_exceptions(&mut self) {
        self.exceptions.clear();
    }

    pub fn exceptions(&self) -> &[NodeId] {
        &self.exceptions
    }
}

impl SceneTree {
    /// Every shape a query can see, in any order, but not those whose box
    /// `misses` leaves out.
    fn query_shapes(
        &self,
        (mask, bodies, areas): (u32, bool, bool),
        misses: impl Fn(&Bounds) -> bool,
        mut visit: impl FnMut(Found, WorldShape),
    ) {
        let is_active = |n: &NodeData| n.is_ready && !n.queued_for_free;
        let maps = bodies.then(|| self.nodes_of(Tag::TileMapLayer));
        for &id in maps.iter().flat_map(|ids| ids.iter()) {
            if let Some(n) = self.node(id).filter(|n| is_active(n))
                && let NodeKind::TileMapLayer(t) = &n.kind
                && t.collision_enabled
                && t.collision_layer & mask != 0
            {
                let g = self.global_transform(id);
                self.tiles_near((id, t, &g), &misses, |found, _, shape| visit(found, shape));
            }
        }
        self.near(&misses, |found| {
            let Some(n) = self.node(found.collider).filter(|n| is_active(n)) else {
                return;
            };
            let (shape, layer) = match &n.kind {
                NodeKind::StaticBody2D {
                    shape,
                    collision_layer,
                    ..
                } if bodies => (*shape, *collision_layer),
                NodeKind::CharacterBody2D(b) if bodies => (b.shape, b.collision_layer),
                NodeKind::RigidBody2D(b) if bodies => (b.shape, b.collision_layer),
                NodeKind::Area2D {
                    shape,
                    collision_layer,
                    ..
                } if areas => (*shape, *collision_layer),
                _ => return,
            };
            if layer & mask == 0 {
                return;
            }
            let shape = match found.polygon {
                Some(polygon) => self.polygon_piece(polygon, found.piece),
                None if shape.is_empty() => None,
                None => {
                    let g = self.global_transform(found.collider);
                    Some(WorldShape::new(shape, &g))
                }
            };
            if let Some(shape) = shape {
                visit(found, shape);
            }
        });
    }

    /// The first body (or area, if asked) along a ray, like Godot's
    /// `PhysicsDirectSpaceState2D.intersect_ray`. Works any time, also outside
    /// `physics_process`; it sees nodes where they are right now.
    ///
    /// ```
    /// # use rge_core::*;
    /// let mut tree = SceneTree::new();
    /// let root = tree.root();
    /// tree.add_child(root, Node::static_body("Floor", Shape2D::Rect { size: vec2(200.0, 20.0) })
    ///     .with_position(vec2(0.0, 100.0)));
    /// tree.physics_step(1.0 / 60.0);
    /// let hit = tree.intersect_ray(&RayQuery::new(Vec2::ZERO, vec2(0.0, 500.0))).unwrap();
    /// assert_eq!(hit.position, vec2(0.0, 90.0));
    /// assert_eq!(hit.normal, vec2(0.0, -1.0));
    /// ```
    pub fn intersect_ray(&self, query: &RayQuery) -> Option<RayHit> {
        let line = Segment::new(query.from, query.to);
        let hit = self.first_hit(query, |b| line.misses(b));
        #[cfg(test)]
        self.check_answer(|| {
            let all = self.first_hit(query, |_| false);
            assert_eq!(format!("{hit:?}"), format!("{all:?}"));
        });
        hit
    }

    fn first_hit(&self, query: &RayQuery, misses: impl Fn(&Bounds) -> bool) -> Option<RayHit> {
        let dir = query.to - query.from;
        let mut best: Option<(f32, Vec2, Found)> = None;
        let mut tested = 0;
        let wanted = (
            query.collision_mask,
            query.collide_with_bodies,
            query.collide_with_areas,
        );
        self.query_shapes(wanted, misses, |found, shape| {
            if query.exclude.contains(&found.collider) {
                return;
            }
            tested += 1;
            let (t, normal) = match shape.ray(query.from, dir) {
                RayTest::Miss => return,
                RayTest::Inside if !query.hit_from_inside => return,
                RayTest::Inside => (0.0, Vec2::ZERO),
                RayTest::Hit(t, n) => (t, n),
            };
            // Of equal ones, the first in the tree.
            let is_first = best.as_ref().is_none_or(|(best_t, _, best)| {
                t < *best_t || t == *best_t && self.rank_of(&found) < self.rank_of(best)
            });
            if is_first {
                best = Some((t, normal, found));
            }
        });
        self.totals.add_pairs(tested);
        best.map(|(t, normal, found)| RayHit {
            collider: found.collider,
            position: query.from + dir * t,
            normal,
        })
    }

    /// Bodies whose shapes contain `point` (Godot's `intersect_point`), in tree order.
    pub fn intersect_point(&self, point: Vec2, collision_mask: u32) -> Vec<NodeId> {
        // The slack is a reserve: that of the shapes was always enough.
        let near = Bounds::around(&[point]);
        let near = near.grow(near.slack());
        let found = self.all_at(point, collision_mask, |b| near.is_apart(b));
        #[cfg(test)]
        self.check_answer(|| assert_eq!(found, self.all_at(point, collision_mask, |_| false)));
        found
    }

    fn all_at(&self, point: Vec2, mask: u32, misses: impl Fn(&Bounds) -> bool) -> Vec<NodeId> {
        let mut all = Vec::new();
        let mut tested = 0;
        self.query_shapes((mask, true, false), misses, |found, shape| {
            tested += 1;
            if shape.contains(point) {
                all.push((self.rank_of(&found), found.collider));
            }
        });
        self.totals.add_pairs(tested);
        all.sort_unstable_by_key(|&(rank, _)| rank);
        let mut ids: Vec<NodeId> = all.into_iter().map(|(_, id)| id).collect();
        ids.dedup();
        ids
    }

    pub fn raycast(&self, id: NodeId) -> Option<&RayCast> {
        match &self.node(id)?.kind {
            NodeKind::RayCast2D(r) => Some(r),
            _ => None,
        }
    }

    pub fn raycast_mut(&mut self, id: NodeId) -> Option<&mut RayCast> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::RayCast2D(r) => Some(r),
            _ => None,
        }
    }

    /// Updates a `RayCast2D` now instead of waiting for the next physics frame,
    /// for example after moving it (Godot's `force_raycast_update`).
    pub fn force_raycast_update(&mut self, id: NodeId) {
        self.update_transforms();
        self.update_raycast(id);
    }

    pub(crate) fn update_raycasts(&mut self) {
        for &id in self.nodes_of(Tag::RayCast2D).iter() {
            self.update_raycast(id);
        }
    }

    fn update_raycast(&mut self, id: NodeId) {
        let Some(n) = self.node(id) else { return };
        let NodeKind::RayCast2D(r) = &n.kind else {
            return;
        };
        let result = if r.enabled {
            let g = self.global_transform(id);
            let mut exclude = r.exceptions.clone();
            if r.exclude_parent
                && let Some(parent) = n.parent()
            {
                exclude.push(parent);
            }
            self.intersect_ray(&RayQuery {
                from: g.translation,
                to: g.transform_point2(r.target_position),
                collision_mask: r.collision_mask,
                exclude,
                collide_with_bodies: r.collide_with_bodies,
                collide_with_areas: r.collide_with_areas,
                hit_from_inside: r.hit_from_inside,
            })
        } else {
            None
        };
        if let Some(NodeKind::RayCast2D(r)) = self.node_mut(id).map(|n| &mut n.kind) {
            r.result = result;
        }
    }
}

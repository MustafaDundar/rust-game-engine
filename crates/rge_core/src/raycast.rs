//! Ray queries and the `RayCast2D` node, mirroring Godot's
//! `PhysicsDirectSpaceState2D.intersect_ray` / `intersect_point` and `RayCast2D`.

use glam::Vec2;

use crate::lists::{Kinds, Tag};
use crate::physics::{RayTest, WorldShape};
use crate::{NodeId, NodeKind, SceneTree};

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
    /// Every shape a query can see, with its node.
    fn query_shapes(&self, mask: u32, bodies: bool, areas: bool) -> Vec<(NodeId, WorldShape)> {
        let mut out = Vec::new();
        let mut kinds = Kinds::default();
        if bodies {
            kinds = kinds.with([
                Tag::StaticBody2D,
                Tag::CharacterBody2D,
                Tag::RigidBody2D,
                Tag::TileMapLayer,
            ]);
        }
        if areas {
            kinds = kinds.with(Tag::Area2D);
        }
        for &id in self.nodes_of(kinds).iter() {
            let Some(n) = self.node(id) else { continue };
            if !n.is_ready || n.queued_for_free {
                continue;
            }
            let g = self.global_transform(id);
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
                NodeKind::TileMapLayer(t)
                    if bodies && t.collision_enabled && t.collision_layer & mask != 0 =>
                {
                    for c in t.colliders() {
                        let (a, b) = (g.transform_point2(c.min), g.transform_point2(c.max));
                        out.push((
                            id,
                            WorldShape::Rect {
                                min: a.min(b),
                                max: a.max(b),
                            },
                        ));
                    }
                    continue;
                }
                _ => continue,
            };
            if layer & mask != 0 {
                if !shape.is_empty() {
                    out.push((id, WorldShape::new(shape, &g)));
                }
                // CollisionPolygon2D children of static bodies and areas.
                if matches!(
                    n.kind,
                    NodeKind::StaticBody2D { .. } | NodeKind::Area2D { .. }
                ) {
                    out.extend(self.polygon_pieces(id).into_iter().map(|s| (id, s)));
                }
            }
        }
        out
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
        let dir = query.to - query.from;
        let mut best: Option<(f32, RayHit)> = None;
        let shapes = self.query_shapes(
            query.collision_mask,
            query.collide_with_bodies,
            query.collide_with_areas,
        );
        self.totals.add_pairs(shapes.len());
        for (id, shape) in shapes {
            if query.exclude.contains(&id) {
                continue;
            }
            let (t, normal) = match shape.ray(query.from, dir) {
                RayTest::Miss => continue,
                RayTest::Inside if !query.hit_from_inside => continue,
                RayTest::Inside => (0.0, Vec2::ZERO),
                RayTest::Hit(t, n) => (t, n),
            };
            if best.is_none_or(|(bt, _)| t < bt) {
                best = Some((
                    t,
                    RayHit {
                        collider: id,
                        position: query.from + dir * t,
                        normal,
                    },
                ));
            }
        }
        best.map(|(_, hit)| hit)
    }

    /// Bodies whose shapes contain `point` (Godot's `intersect_point`), in tree order.
    pub fn intersect_point(&self, point: Vec2, collision_mask: u32) -> Vec<NodeId> {
        let mut out: Vec<NodeId> = Vec::new();
        let shapes = self.query_shapes(collision_mask, true, false);
        self.totals.add_pairs(shapes.len());
        for (id, shape) in shapes {
            if shape.contains(point) && !out.contains(&id) {
                out.push(id);
            }
        }
        out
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

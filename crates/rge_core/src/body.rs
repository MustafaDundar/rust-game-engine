//! Kinematic character movement, modelled on Godot's `CharacterBody2D`.

use glam::{Affine2, Vec2};

use crate::lists::Tag;
use crate::physics::{WorldShape, penetration, sweep};
use crate::{NodeId, NodeKind, SceneTree, Shape2D};

/// How `move_and_slide` interprets collisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MotionMode {
    /// Side-scroller style: surfaces are floors, walls or ceilings relative to `up_direction`.
    #[default]
    Grounded,
    /// Top-down style: every surface is a wall.
    Floating,
}

/// One collision from the last `move_and_slide` call.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlideCollision {
    pub collider: NodeId,
    /// Surface normal, pointing away from the collider.
    pub normal: Vec2,
}

/// State of a [`NodeKind::CharacterBody2D`]. Defaults match Godot.
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterBody {
    pub shape: Shape2D,
    /// Pixels per second. Read and modified by `move_and_slide`.
    pub velocity: Vec2,
    pub up_direction: Vec2,
    pub motion_mode: MotionMode,
    /// Steepest slope (radians) still counted as floor. Default 45°.
    pub floor_max_angle: f32,
    /// Keeps the body glued to the floor when walking down steps or slopes.
    pub floor_snap_length: f32,
    /// If false, hitting a ceiling stops upward motion instead of sliding along it.
    /// Standing on a slope with only gravity pulling does not slide down it
    /// (Godot's `floor_stop_on_slope`, on by default).
    pub floor_stop_on_slope: bool,
    /// While on the floor, walls (and slopes too steep to be floors) block
    /// instead of letting the body slide up them (Godot's `floor_block_on_wall`).
    pub floor_block_on_wall: bool,
    pub slide_on_ceiling: bool,
    pub max_slides: u32,
    /// Gap kept between the body and what it touches.
    pub safe_margin: f32,
    /// Layers this body is on (bit mask).
    pub collision_layer: u32,
    /// Layers this body collides with (bit mask).
    pub collision_mask: u32,
    pub(crate) on_floor: bool,
    pub(crate) on_wall: bool,
    pub(crate) on_ceiling: bool,
    pub(crate) floor_normal: Vec2,
    pub(crate) wall_normal: Vec2,
    pub(crate) real_velocity: Vec2,
    pub(crate) collisions: Vec<SlideCollision>,
    /// What happens to the platform's velocity when jumping or walking off it.
    pub platform_on_leave: PlatformOnLeave,
    /// The moving body stood on, and its velocity.
    pub(crate) platform: Option<(NodeId, Vec2)>,
}

/// Godot's `PlatformOnLeave`: what a character keeps of a moving platform's
/// velocity when it leaves it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlatformOnLeave {
    /// Keep all of it (Godot's default).
    #[default]
    AddVelocity,
    /// Keep it, but not if the platform was going down.
    AddUpwardVelocity,
    DoNothing,
}

impl CharacterBody {
    pub fn new(shape: Shape2D) -> Self {
        Self {
            shape,
            velocity: Vec2::ZERO,
            up_direction: Vec2::NEG_Y,
            motion_mode: MotionMode::Grounded,
            floor_max_angle: std::f32::consts::FRAC_PI_4,
            floor_snap_length: 1.0,
            floor_stop_on_slope: true,
            floor_block_on_wall: true,
            slide_on_ceiling: true,
            max_slides: 4,
            safe_margin: 0.08,
            collision_layer: 1,
            collision_mask: 1,
            on_floor: false,
            on_wall: false,
            on_ceiling: false,
            floor_normal: Vec2::ZERO,
            wall_normal: Vec2::ZERO,
            real_velocity: Vec2::ZERO,
            collisions: Vec::new(),
            platform_on_leave: PlatformOnLeave::AddVelocity,
            platform: None,
        }
    }

    /// Velocity of the moving floor stood on (zero on still ground), like
    /// Godot's `get_platform_velocity`.
    pub fn platform_velocity(&self) -> Vec2 {
        self.platform.map_or(Vec2::ZERO, |p| p.1)
    }

    /// Touched a floor during the last `move_and_slide`.
    pub fn is_on_floor(&self) -> bool {
        self.on_floor
    }

    pub fn is_on_wall(&self) -> bool {
        self.on_wall
    }

    pub fn is_on_ceiling(&self) -> bool {
        self.on_ceiling
    }

    /// Normal of the floor touched last (zero when not on the floor).
    pub fn floor_normal(&self) -> Vec2 {
        self.floor_normal
    }

    pub fn wall_normal(&self) -> Vec2 {
        self.wall_normal
    }

    /// The velocity the body actually moved with, after collisions.
    pub fn real_velocity(&self) -> Vec2 {
        self.real_velocity
    }

    pub fn slide_collisions(&self) -> &[SlideCollision] {
        &self.collisions
    }

    fn up(&self) -> Vec2 {
        self.up_direction.try_normalize().unwrap_or(Vec2::NEG_Y)
    }

    fn classify(&self, normal: Vec2) -> Surface {
        if self.motion_mode == MotionMode::Floating {
            return Surface::Wall;
        }
        let angle = normal.dot(self.up()).clamp(-1.0, 1.0).acos();
        if angle <= self.floor_max_angle + 0.01 {
            Surface::Floor
        } else if angle >= std::f32::consts::PI - self.floor_max_angle - 0.01 {
            Surface::Ceiling
        } else {
            Surface::Wall
        }
    }
}

/// How far into a one-way platform a body may sink and still be pushed onto it (Godot's default).
const ONE_WAY_MARGIN: f32 = 1.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Floor,
    Wall,
    Ceiling,
}

impl SceneTree {
    /// Solid shapes a body with `mask` can hit, excluding `except`, with their one-way flag.
    fn solids(&self, mask: u32, except: NodeId) -> Vec<(NodeId, WorldShape, bool)> {
        let kinds = [
            Tag::TileMapLayer,
            Tag::StaticBody2D,
            Tag::CharacterBody2D,
            Tag::RigidBody2D,
        ];
        self.nodes_of(kinds)
            .iter()
            .copied()
            .filter(|&id| id != except)
            .filter_map(|id| {
                let n = self.node(id)?;
                if !n.is_ready || n.queued_for_free {
                    return None;
                }
                if let NodeKind::TileMapLayer(t) = &n.kind {
                    if !t.collision_enabled || t.collision_layer & mask == 0 {
                        return None;
                    }
                    let g = self.global_transform(id);
                    return Some(
                        t.colliders()
                            .iter()
                            .map(|c| {
                                let (a, b) = (g.transform_point2(c.min), g.transform_point2(c.max));
                                (
                                    id,
                                    WorldShape::Rect {
                                        min: a.min(b),
                                        max: a.max(b),
                                    },
                                    c.one_way,
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
                }
                let (shape, layer, one_way) = match &n.kind {
                    NodeKind::StaticBody2D {
                        shape,
                        collision_layer,
                        one_way,
                    } => (*shape, *collision_layer, *one_way),
                    NodeKind::CharacterBody2D(b) => (b.shape, b.collision_layer, false),
                    // Characters can stand on and bump into rigid bodies.
                    NodeKind::RigidBody2D(b) => {
                        return (b.collision_layer & mask != 0).then(|| {
                            vec![(
                                id,
                                WorldShape::new(b.shape, &self.global_transform(id)),
                                false,
                            )]
                        });
                    }
                    _ => return None,
                };
                (layer & mask != 0).then(|| {
                    let mut v = Vec::new();
                    if !shape.is_empty() {
                        v.push((
                            id,
                            WorldShape::new(shape, &self.global_transform(id)),
                            one_way,
                        ));
                    }
                    if matches!(n.kind, NodeKind::StaticBody2D { .. }) {
                        v.extend(
                            self.polygon_pieces(id)
                                .into_iter()
                                .map(|s| (id, s, one_way)),
                        );
                    }
                    v
                })
            })
            .flatten()
            .collect()
    }

    /// Moves a `CharacterBody2D` by its `velocity * delta`, sliding along what it
    /// hits, like Godot's `move_and_slide`. Call it from `physics_process`.
    /// Returns true if the body collided.
    pub fn move_and_slide(&mut self, id: NodeId, delta: f32) -> bool {
        let Some(NodeKind::CharacterBody2D(body)) = self.node(id).map(|n| &n.kind) else {
            log::warn!("move_and_slide called on a node that is not a CharacterBody2D");
            return false;
        };
        let mut body = (**body).clone();
        let global = self.global_transform(id);
        let solids = self.solids(body.collision_mask, id);
        let shape = body.shape;
        let shape_at = |pos: Vec2| {
            WorldShape::unrotated(
                shape,
                &Affine2 {
                    matrix2: global.matrix2,
                    translation: pos,
                },
            )
        };

        let up = body.up();
        let was_on_floor = body.on_floor;
        body.on_floor = false;
        body.on_wall = false;
        body.on_ceiling = false;
        body.floor_normal = Vec2::ZERO;
        body.wall_normal = Vec2::ZERO;
        body.collisions.clear();

        let start = global.translation;
        let mut pos = start;
        // 0. Ride a moving platform: move with it first (it moved since the last step).
        let left_platform = body.platform.take();
        if was_on_floor && let Some((platform, _)) = left_platform {
            let v = self.body_velocity(platform);
            pos += v * delta;
        }

        // A one-way platform only counts when we touch its top surface.
        let one_way_ok = |n: Vec2| n.dot(up) > 0.7;

        // 1. Get out of anything we already overlap (e.g. a platform moved into us).
        //    One-way platforms only push up, and only if we are barely inside them;
        //    deeper means we are jumping through from below.
        for _ in 0..4 {
            let mut pushed = false;
            self.totals.add_pairs(solids.len());
            for (_, solid, one_way) in &solids {
                if let Some((n, depth)) = penetration(&shape_at(pos), solid) {
                    if *one_way && !(one_way_ok(n) && depth <= ONE_WAY_MARGIN + body.safe_margin) {
                        continue;
                    }
                    pos += n * (depth + 0.001);
                    pushed = true;
                }
            }
            if !pushed {
                break;
            }
        }

        // 2. Move, sliding along each surface we hit.
        let mut motion = body.velocity * delta;
        for _ in 0..body.max_slides.max(1) {
            if motion.length_squared() < 1e-10 {
                break;
            }
            let me = shape_at(pos);
            self.totals.add_pairs(solids.len());
            let first = solids
                .iter()
                .filter_map(|(sid, solid, one_way)| {
                    sweep(&me, motion, solid)
                        .filter(|h| !one_way || one_way_ok(h.normal))
                        .map(|h| (*sid, h))
                })
                .min_by(|a, b| a.1.toi.total_cmp(&b.1.toi));
            let Some((collider, hit)) = first else {
                pos += motion;
                break;
            };
            // Stop at the contact point, keeping `safe_margin` of clearance.
            pos += motion * hit.toi + hit.normal * body.safe_margin;
            let n = hit.normal;
            match body.classify(n) {
                Surface::Floor => {
                    body.on_floor = true;
                    body.floor_normal = n;
                }
                Surface::Wall => {
                    body.on_wall = true;
                    body.wall_normal = n;
                }
                Surface::Ceiling => body.on_ceiling = true,
            }
            body.collisions.push(SlideCollision {
                collider,
                normal: n,
            });

            // Only gravity pulls us (velocity straight down) and we hit a floor:
            // stay put instead of sliding down a slope, like Godot.
            if body.floor_stop_on_slope
                && body.motion_mode == MotionMode::Grounded
                && body.classify(n) == Surface::Floor
                && (body.velocity.normalize_or_zero() + up).length() < 0.01
            {
                // Keep the clearance straight up rather than along the slope's
                // normal, which would creep sideways a little every frame.
                pos -= n * body.safe_margin;
                pos += up * (body.safe_margin / n.dot(up).max(0.1));
                body.velocity = Vec2::ZERO;
                break;
            }
            let mut remaining = motion * (1.0 - hit.toi);
            if body.classify(n) == Surface::Ceiling && !body.slide_on_ceiling {
                // Bonk: drop all motion along `up`, keep falling straight.
                remaining -= up * remaining.dot(up).max(0.0);
                body.velocity -= up * body.velocity.dot(up).max(0.0);
            }
            // Remove the part of the motion and velocity that pushes into the surface.
            if body.floor_block_on_wall
                && body.motion_mode == MotionMode::Grounded
                && (was_on_floor || body.on_floor)
                && body.classify(n) == Surface::Wall
            {
                // Treat the wall as vertical: stop against it, never climb it.
                let flat = (n - up * n.dot(up)).normalize_or_zero();
                remaining -= flat * remaining.dot(flat).min(0.0);
                remaining -= up * remaining.dot(up).max(0.0);
                body.velocity -= flat * body.velocity.dot(flat).min(0.0);
                remaining -= n * remaining.dot(n).min(0.0);
            } else {
                remaining -= n * remaining.dot(n).min(0.0);
            }
            body.velocity -= n * body.velocity.dot(n).min(0.0);
            motion = remaining;
        }

        // 3. Floor snap: stay on the ground when walking off a small step or down a slope.
        let mut snapped_to = None;
        if body.motion_mode == MotionMode::Grounded
            && was_on_floor
            && !body.on_floor
            && body.velocity.dot(up) <= 0.0
            && body.floor_snap_length > 0.0
        {
            let snap = -up * (body.floor_snap_length + body.safe_margin);
            let me = shape_at(pos);
            self.totals.add_pairs(solids.len());
            let first = solids
                .iter()
                .filter_map(|(sid, solid, one_way)| {
                    sweep(&me, snap, solid)
                        .filter(|h| !one_way || one_way_ok(h.normal))
                        .map(|h| (*sid, h))
                })
                .min_by(|a, b| a.1.toi.total_cmp(&b.1.toi));
            if let Some((sid, hit)) = first
                && body.classify(hit.normal) == Surface::Floor
            {
                snapped_to = Some(sid);
                pos += snap * hit.toi + hit.normal * body.safe_margin;
                body.on_floor = true;
                body.floor_normal = hit.normal;
            }
        }

        // Remember the floor's motion, or hand it over when leaving it.
        let floor_collider = body
            .collisions
            .iter()
            .rev()
            .find(|c| body.classify(c.normal) == Surface::Floor)
            .map(|c| c.collider)
            .or(snapped_to);
        if body.on_floor {
            body.platform = floor_collider
                .or(left_platform.map(|p| p.0))
                .map(|id| (id, self.body_velocity(id)));
        } else if let Some((platform, _)) = left_platform {
            let v = self.body_velocity(platform);
            let keep = match body.platform_on_leave {
                PlatformOnLeave::AddVelocity => v,
                PlatformOnLeave::AddUpwardVelocity => {
                    if v.dot(up) < 0.0 {
                        v - up * v.dot(up)
                    } else {
                        v
                    }
                }
                PlatformOnLeave::DoNothing => Vec2::ZERO,
            };
            body.velocity += keep;
        }
        if delta > 0.0 {
            body.real_velocity = (pos - start) / delta;
        }
        let collided = !body.collisions.is_empty();

        // Write the new global position back as a local one.
        let area = self.anchor_area(id);
        let node = self.node_mut(id).expect("checked above");
        let parent_global = global * node.local_affine(area).inverse();
        let anchor_offset = node.anchor_offset(area);
        node.transform.position = parent_global.inverse().transform_point2(pos) - anchor_offset;
        node.kind = NodeKind::CharacterBody2D(Box::new(body));
        self.refresh_globals(id);
        collided
    }

    /// How fast a body moves: static bodies and tile maps by how far they moved
    /// since the last physics step (like Godot's AnimatableBody2D), rigid
    /// bodies by their velocity, characters by their real velocity.
    pub fn body_velocity(&self, id: NodeId) -> Vec2 {
        match self.node(id).map(|n| &n.kind) {
            Some(NodeKind::RigidBody2D(b)) => b.linear_velocity,
            Some(NodeKind::CharacterBody2D(b)) => b.real_velocity,
            _ => self.body_motion.get(&id).map_or(Vec2::ZERO, |m| m.1),
        }
    }

    /// Measures how far static bodies and tile maps moved since the last
    /// physics step (start of every physics step).
    pub(crate) fn measure_body_motion(&mut self, delta: f32) {
        let mut bodies = self
            .nodes_of([Tag::StaticBody2D, Tag::TileMapLayer])
            .to_vec();
        bodies.retain(|&id| {
            matches!(
                self.node(id).map(|n| &n.kind),
                Some(NodeKind::StaticBody2D { .. } | NodeKind::TileMapLayer(_))
            )
        });
        for &id in &bodies {
            let Some(n) = self.node(id) else { continue };
            let pos = n.global.translation;
            let v = match self.body_motion.get(&id) {
                Some(&(last, _)) if delta > 0.0 => (pos - last) / delta,
                _ => Vec2::ZERO,
            };
            self.body_motion.insert(id, (pos, v));
        }
        if self.body_motion.len() > bodies.len() {
            let seen: std::collections::HashSet<_> = bodies.iter().collect();
            self.body_motion.retain(|id, _| seen.contains(id));
        }
    }

    /// Borrows a `CharacterBody2D`'s state.
    pub fn body_mut(&mut self, id: NodeId) -> Option<&mut CharacterBody> {
        match self.node_mut(id).map(|n| &mut n.kind) {
            Some(NodeKind::CharacterBody2D(b)) => Some(b),
            _ => None,
        }
    }
}

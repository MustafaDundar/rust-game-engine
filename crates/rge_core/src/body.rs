//! Kinematic character movement, modelled on Godot's `CharacterBody2D`.

use glam::{Affine2, Vec2};

use crate::boxes::Bounds;
use crate::lists::Tag;
use crate::physics::{WorldShape, penetration, sweep};
use crate::space2d::Rank;
use crate::{NodeData, NodeId, NodeKind, SceneTree, Shape2D};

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

/// The solid shapes around a moving body.
struct Near {
    /// In the order they are compared in: of equal hits, the first one counts.
    /// The last value tells one-way platforms.
    solids: Vec<(Rank, NodeId, WorldShape, bool)>,
    /// Where none is missing.
    region: Bounds,
}

impl SceneTree {
    /// The solid shapes in `region` that a body with `mask` can hit, excluding
    /// `except`.
    fn solids_near(&self, mask: u32, except: NodeId, region: Bounds) -> Near {
        #[cfg(test)]
        let region = match self.space.borrow().everything {
            true => Bounds::EVERYWHERE,
            false => region,
        };
        let mut solids = Vec::new();
        let misses = |b: &Bounds| region.is_apart(b);
        let is_active = |n: &NodeData| n.is_ready && !n.queued_for_free;
        for &id in self.nodes_of(Tag::TileMapLayer).iter() {
            if let Some(n) = self.node(id).filter(|n| is_active(n) && id != except)
                && let NodeKind::TileMapLayer(t) = &n.kind
                && t.collision_enabled
                && t.collision_layer & mask != 0
            {
                let g = self.global_transform(id);
                self.tiles_near((id, t, &g), misses, |found, c, shape| {
                    solids.push((self.rank_of(&found), id, shape, c.one_way));
                });
            }
        }
        self.near(misses, |found| {
            let id = found.collider;
            let Some(n) = self.node(id).filter(|n| is_active(n) && id != except) else {
                return;
            };
            let (shape, layer, one_way) = match &n.kind {
                NodeKind::StaticBody2D {
                    shape,
                    collision_layer,
                    one_way,
                } => (*shape, *collision_layer, *one_way),
                NodeKind::CharacterBody2D(b) => (b.shape, b.collision_layer, false),
                // Characters can stand on and bump into rigid bodies.
                NodeKind::RigidBody2D(b) => (b.shape, b.collision_layer, false),
                _ => return,
            };
            if layer & mask == 0 {
                return;
            }
            let may_be_empty = matches!(n.kind, NodeKind::RigidBody2D(_));
            let shape = match found.polygon {
                Some(polygon) => self.polygon_piece(polygon, found.piece),
                None if shape.is_empty() && !may_be_empty => None,
                None => Some(WorldShape::new(shape, &self.global_transform(id))),
            };
            if let Some(shape) = shape {
                solids.push((self.rank_of(&found), id, shape, one_way));
            }
        });
        solids.sort_unstable_by_key(|&(rank, ..)| rank);
        Near { solids, region }
    }

    /// Checks that nothing that is not in the list would be hit.
    #[cfg(test)]
    fn check_left_out(&self, near: &Near, body: (u32, NodeId), hits: impl Fn(&WorldShape) -> bool) {
        self.check_answer(|| {
            let all = self.solids_near(body.0, body.1, Bounds::EVERYWHERE);
            for (rank, id, solid, _) in all.solids {
                let is_known = near.solids.iter().any(|s| s.0 == rank);
                assert!(is_known || !hits(&solid), "{} left out", self.path_of(id));
            }
        });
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
        let mask = body.collision_mask;
        let mut motion = body.velocity * delta;
        // With room for all of the motion, so that this is mostly asked once.
        let room = 1.01 * motion.length() + body.floor_snap_length + body.safe_margin + 8.0;
        let mut room = room.max(8.0);
        let mut near_to = |needed: Bounds| {
            let near = self.solids_near(mask, id, needed.grow(room));
            // Many overlaps may push to and fro: soon there is room for all of that.
            room *= 2.0;
            near
        };
        let mut me = shape_at(pos);
        let mut near = near_to(me.reach_along(Vec2::ZERO));
        for _ in 0..4 {
            let mut pushed = false;
            let (mut next, mut tested) = (0, 0);
            #[cfg(test)]
            self.check_left_out(&near, (mask, id), |s| penetration(&me, s).is_some());
            while let Some(&(rank, _, solid, one_way)) = near.solids.get(next) {
                next += 1;
                tested += 1;
                let Some((n, depth)) = penetration(&me, &solid) else {
                    continue;
                };
                if one_way && !(one_way_ok(n) && depth <= ONE_WAY_MARGIN + body.safe_margin) {
                    continue;
                }
                pos += n * (depth + 0.001);
                pushed = true;
                me = shape_at(pos);
                let needed = me.reach_along(Vec2::ZERO);
                if !near.region.contains(&needed) {
                    // Go on with the first one after this.
                    near = near_to(needed);
                    next = near.solids.partition_point(|s| s.0 <= rank);
                }
                #[cfg(test)]
                self.check_left_out(&near, (mask, id), |s| penetration(&me, s).is_some());
            }
            self.totals.add_pairs(tested);
            if !pushed {
                break;
            }
        }

        // The first solid that the body hits on its way from `pos`.
        let mut first_hit = |pos: Vec2, motion: Vec2| {
            let me = shape_at(pos);
            let needed = me.reach_along(motion);
            if !near.region.contains(&needed) {
                near = near_to(needed);
            }
            #[cfg(test)]
            self.check_left_out(&near, (mask, id), |s| sweep(&me, motion, s).is_some());
            self.totals.add_pairs(near.solids.len());
            near.solids
                .iter()
                .filter_map(|(_, sid, solid, one_way)| {
                    sweep(&me, motion, solid)
                        .filter(|h| !one_way || one_way_ok(h.normal))
                        .map(|h| (*sid, h))
                })
                .min_by(|a, b| a.1.toi.total_cmp(&b.1.toi))
        };

        // 2. Move, sliding along each surface we hit.
        for _ in 0..body.max_slides.max(1) {
            if motion.length_squared() < 1e-10 {
                break;
            }
            let Some((collider, hit)) = first_hit(pos, motion) else {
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
            if let Some((sid, hit)) = first_hit(pos, snap)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Counters, Node, vec2};

    /// A rectangle: its size, and where it is.
    type Block = (Vec2, Vec2);

    /// Slides a square of 10 px from the origin, once with boxes and once
    /// without, which must give the same.
    fn slide(blocks: &[Block], velocity: Vec2) -> (Vec2, Vec<String>, Counters) {
        let [with_boxes, with_everything] = [false, true].map(|everything| {
            let mut tree = SceneTree::new();
            tree.space.borrow_mut().everything = everything;
            tree.space.borrow_mut().is_checked = !everything;
            let root = tree.root();
            for (i, &(size, at)) in blocks.iter().enumerate() {
                let block = Node::static_body(i.to_string(), Shape2D::Rect { size });
                tree.add_child(root, block.with_position(at));
            }
            let size = Vec2::splat(10.0);
            let mut body = CharacterBody::new(Shape2D::Rect { size });
            body.velocity = velocity;
            let kind = NodeKind::CharacterBody2D(Box::new(body));
            let id = tree.add_child(root, Node::new("Body", kind));
            tree.flush_ready();
            let before = tree.counters();
            tree.move_and_slide(id, 1.0);
            let work = tree.counters().since(before);
            let hits = tree.body_mut(id).unwrap().collisions.clone();
            let hits = hits
                .iter()
                .map(|c| tree.node(c.collider).unwrap().name.clone());
            (tree.global_transform(id).translation, hits.collect(), work)
        });
        let short = |(at, hits, _): &(Vec2, Vec<String>, Counters)| format!("{at:?} {hits:?}");
        assert_eq!(short(&with_boxes), short(&with_everything));
        with_boxes
    }

    fn far_away(count: usize) -> Vec<Block> {
        let at = |i: usize| vec2(5000.0 + 50.0 * (i % 20) as f32, 50.0 * (i / 20) as f32);
        (0..count).map(|i| (Vec2::splat(20.0), at(i))).collect()
    }

    /// Each overlap pushes by up to the size of the body, so that a heap pushes
    /// it far beyond where it asked first, which is 8 px more than the motion.
    #[test]
    fn a_body_pushed_out_of_a_heap_meets_what_is_there() {
        let mut seed = 1u32;
        let mut below = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) % n) as f32
        };
        let mut far = 0;
        for _ in 0..1000 {
            let mut block = |_| {
                let at = vec2(below(100) - 50.0, below(100) - 50.0);
                (vec2(4.0 + below(40), 4.0 + below(40)), at)
            };
            let blocks: Vec<Block> = (0..30).map(&mut block).collect();
            let velocity = vec2(below(60), below(60));
            let (at, ..) = slide(&blocks, velocity);
            far += usize::from(at.distance(velocity) > 30.0);
        }
        assert!(far > 20, "{far} went far");
    }

    /// Asking for all of the heap again after each push would take a time that
    /// grows with the square of its size.
    #[test]
    fn a_body_pushed_to_and_fro_asks_seldom() {
        for count in [10, 100, 1000] {
            let at = |i: usize| vec2(if i.is_multiple_of(2) { -20.0 } else { 20.0 }, 0.0);
            let walls: Vec<Block> = (0..count).map(|i| (vec2(60.0, 400.0), at(i))).collect();
            let (.., work) = slide(&walls, vec2(0.0, 1.0));
            // Each time it looks at the walls and at the blocks around them.
            let most = 5 * (count as u64 * 8 / 7 + 8);
            assert!(work.boxes_tested < most, "{count} walls: {work:?}");
        }
    }

    #[test]
    fn a_fast_body_stops_at_the_first_wall() {
        let mut blocks = far_away(1000);
        blocks.push((vec2(1.0, 100.0), vec2(3000.0, 0.0)));
        let (at, hits, _) = slide(&blocks, vec2(1e6, 0.0));
        assert_eq!(hits, ["1000"]);
        assert!((at.x - 2994.5).abs() < 1.0, "{at}");
    }

    #[test]
    fn velocities_that_are_no_numbers_ask_for_everything_once() {
        let blocks = far_away(1000);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for velocity in [vec2(bad, 1.0), vec2(1.0, bad), Vec2::splat(bad)] {
                let (.., work) = slide(&blocks, velocity);
                // Going through all boxes and their blocks looks at 1145.
                assert!(work.boxes_tested < 1500, "{velocity}: {work:?}");
            }
        }
    }
}

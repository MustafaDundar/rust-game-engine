//! `CharacterBody3D`: a body that a script moves, and that slides along what it
//! hits, like Godot's.

use glam::{Affine3A, Mat3, Quat, Vec3};

use crate::lists::Tag;
use crate::shapes_3d::WorldShape3D;
use crate::space_3d::Solid3D;
use crate::sweep_3d::{Hit3D, penetration, sweep};
use crate::transform_3d::unit;
use crate::{
    MotionMode, NodeId, NodeKind, PlatformOnLeave, SceneTree, Shape3D, ShapeKind3D, Transform3D,
};

/// One collision of the last [`SceneTree::move_and_slide_3d`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlideCollision3D {
    pub collider: NodeId,
    /// Where it was hit.
    pub position: Vec3,
    /// Length 1, away from the collider.
    pub normal: Vec3,
}

/// Settings and state of a [`NodeKind::CharacterBody3D`]. Defaults match Godot.
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterBody3D {
    /// Not a [`ShapeKind3D::WorldBoundary`](crate::ShapeKind3D): that one does
    /// not move.
    pub shape: Shape3D,
    /// In m/s. Read and changed by `move_and_slide_3d`.
    pub velocity: Vec3,
    pub up_direction: Vec3,
    pub motion_mode: MotionMode,
    /// The steepest slope in radians that is a floor.
    pub floor_max_angle: f32,
    /// Stays on the floor over steps and slopes that go down up to this far.
    pub floor_snap_length: f32,
    /// Does not slide down a slope while it stands on it.
    pub floor_stop_on_slope: bool,
    /// Walls, and slopes too steep to be floors, block the way of a body on the
    /// floor. Else it slides up on them.
    pub floor_block_on_wall: bool,
    /// Walks as fast on slopes as on flat ground.
    pub floor_constant_speed: bool,
    /// A ceiling only stops the way up. Else it stops the body.
    pub slide_on_ceiling: bool,
    /// The smallest angle in radians to a wall at which a
    /// [`MotionMode::Floating`] body slides along it.
    pub wall_min_slide_angle: f32,
    pub max_slides: u32,
    /// Meters that are left between the body and what it touches.
    pub safe_margin: f32,
    /// What it keeps of the velocity of a moving floor when it leaves it.
    pub platform_on_leave: PlatformOnLeave,
    /// Layers this body is on (bit mask).
    pub collision_layer: u32,
    /// Layers of the bodies that stop this one (bit mask).
    pub collision_mask: u32,
    pub(crate) on_floor: bool,
    pub(crate) on_wall: bool,
    pub(crate) on_ceiling: bool,
    pub(crate) floor_normal: Vec3,
    pub(crate) wall_normal: Vec3,
    pub(crate) real_velocity: Vec3,
    pub(crate) collisions: Vec<SlideCollision3D>,
    /// The body it stands on, its velocity at the feet, and its last resolved pose.
    pub(crate) platform: Option<Platform3D>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Platform3D {
    pub id: NodeId,
    pub velocity: Vec3,
    pub position: Vec3,
    pub rotation: Quat,
}

/// Angle leeway matching Godot's `FLOOR_ANGLE_THRESHOLD`.
const FLOOR_ANGLE_THRESHOLD: f32 = 0.01;

/// Beyond this distance, bounds expand to everywhere so `f32` math stays safe.
const FARTHEST: f32 = 1e7;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surface {
    Floor,
    Wall,
    Ceiling,
}

impl CharacterBody3D {
    pub fn new(shape: Shape3D) -> Self {
        Self {
            shape,
            velocity: Vec3::ZERO,
            up_direction: Vec3::Y,
            motion_mode: MotionMode::Grounded,
            floor_max_angle: std::f32::consts::FRAC_PI_4,
            floor_snap_length: 0.1,
            floor_stop_on_slope: true,
            floor_block_on_wall: true,
            floor_constant_speed: false,
            slide_on_ceiling: true,
            wall_min_slide_angle: std::f32::consts::PI / 12.0,
            max_slides: 6,
            safe_margin: 0.001,
            platform_on_leave: PlatformOnLeave::AddVelocity,
            collision_layer: 1,
            collision_mask: 1,
            on_floor: false,
            on_wall: false,
            on_ceiling: false,
            floor_normal: Vec3::ZERO,
            wall_normal: Vec3::ZERO,
            real_velocity: Vec3::ZERO,
            collisions: Vec::new(),
            platform: None,
        }
    }

    /// Touched a floor during the last `move_and_slide_3d`.
    pub fn is_on_floor(&self) -> bool {
        self.on_floor
    }

    pub fn is_on_wall(&self) -> bool {
        self.on_wall
    }

    pub fn is_on_ceiling(&self) -> bool {
        self.on_ceiling
    }

    /// Of the floor touched last (zero when not on the floor).
    pub fn floor_normal(&self) -> Vec3 {
        self.floor_normal
    }

    pub fn wall_normal(&self) -> Vec3 {
        self.wall_normal
    }

    /// How fast it really moved, after collisions.
    pub fn real_velocity(&self) -> Vec3 {
        self.real_velocity
    }

    /// How fast the floor moves that it stands on.
    pub fn platform_velocity(&self) -> Vec3 {
        self.platform.map_or(Vec3::ZERO, |p| p.velocity)
    }

    pub fn slide_collisions(&self) -> &[SlideCollision3D] {
        &self.collisions
    }

    fn up(&self) -> Vec3 {
        self.up_direction.try_normalize().unwrap_or(Vec3::Y)
    }

    fn classify(&self, normal: Vec3, up: Vec3) -> Surface {
        if self.motion_mode == MotionMode::Floating {
            return Surface::Wall;
        }
        let max_angle = finite_non_neg(self.floor_max_angle);
        let angle = normal.dot(up).clamp(-1.0, 1.0).acos();
        if angle <= max_angle + FLOOR_ANGLE_THRESHOLD {
            Surface::Floor
        } else if angle >= std::f32::consts::PI - max_angle - FLOOR_ANGLE_THRESHOLD {
            Surface::Ceiling
        } else {
            Surface::Wall
        }
    }

    fn record_contact(&mut self, collider: NodeId, position: Vec3, normal: Vec3, up: Vec3) {
        match self.classify(normal, up) {
            Surface::Floor => {
                self.on_floor = true;
                self.floor_normal = normal;
            }
            Surface::Wall => {
                self.on_wall = true;
                self.wall_normal = normal;
            }
            Surface::Ceiling => self.on_ceiling = true,
        }
        self.collisions.push(SlideCollision3D {
            collider,
            position,
            normal,
        });
    }
}

impl Default for CharacterBody3D {
    /// A capsule, half a meter thick to each side and two meters high.
    fn default() -> Self {
        Self::new(Shape3D::capsule(0.5, 2.0))
    }
}

#[derive(Clone, Copy, Debug)]
struct StaticMotion3D {
    id: NodeId,
    global: Affine3A,
    position: Vec3,
    rotation: Quat,
    linear: Vec3,
    angular: Vec3,
}

#[derive(Clone, Copy)]
struct NearSolid3D {
    solid: Solid3D,
    min: Vec3,
    max: Vec3,
    dynamic_rigid: bool,
}

/// How static bodies moved since the step before.
#[derive(Default)]
pub(crate) struct Motions3D {
    entries: Vec<Option<StaticMotion3D>>,
    count: usize,
    scratch: Vec<NearSolid3D>,
}

impl Motions3D {
    fn get(&self, id: NodeId) -> Option<StaticMotion3D> {
        self.entries
            .get(id.index as usize)
            .and_then(|e| *e)
            .filter(|e| e.id == id)
    }
}

fn finite_or_zero(v: Vec3) -> Vec3 {
    if v.is_finite() { v } else { Vec3::ZERO }
}

fn finite_non_neg(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// Shortest-arc quaternion rotation from `from` to `to` (`w >= 0`).
fn delta_quat(to: Quat, from: Quat) -> Quat {
    let mut dq = to * from.inverse();
    if dq.w < 0.0 {
        dq = -dq;
    }
    dq
}

/// Small stack-backed list of slide/velocity constraint planes.
struct PlaneBuf {
    inline: [Vec3; 16],
    len: usize,
    extra: Vec<Vec3>,
}

impl PlaneBuf {
    fn new() -> Self {
        Self {
            inline: [Vec3::ZERO; 16],
            len: 0,
            extra: Vec::new(),
        }
    }

    fn push(&mut self, n: Vec3) {
        if !self.extra.is_empty() {
            self.extra.push(n);
        } else if self.len < self.inline.len() {
            self.inline[self.len] = n;
            self.len += 1;
        } else {
            self.extra.reserve(self.len + 4);
            self.extra.extend_from_slice(&self.inline);
            self.extra.push(n);
        }
    }

    fn as_slice(&self) -> &[Vec3] {
        if self.extra.is_empty() {
            &self.inline[..self.len]
        } else {
            &self.extra
        }
    }
}

/// Furthest point of `shape` along `dir`.
fn support_point(shape: &WorldShape3D, dir: Vec3) -> Vec3 {
    match *shape {
        WorldShape3D::Sphere { center, radius } => center + dir * radius,
        WorldShape3D::Capsule { a, b, radius } => {
            let end = if a.dot(dir) >= b.dot(dir) { a } else { b };
            end + dir * radius
        }
        WorldShape3D::Box { center, axes, half } => {
            let mut p = center;
            for (col, h) in [
                (axes.x_axis, half.x),
                (axes.y_axis, half.y),
                (axes.z_axis, half.z),
            ] {
                let d = col.dot(dir);
                if d.abs() > 1e-4 {
                    p += col * (d.signum() * h);
                }
            }
            p
        }
        WorldShape3D::HalfSpace { normal, offset } => normal * offset,
    }
}

/// Lowest point of `shape` along `-up` (the feet, for sampling a platform).
fn feet_of(shape: &WorldShape3D, up: Vec3) -> Vec3 {
    match *shape {
        WorldShape3D::Sphere { center, radius } => center - up * radius,
        WorldShape3D::Capsule { a, b, radius } => {
            let low = if a.dot(up) <= b.dot(up) { a } else { b };
            low - up * radius
        }
        WorldShape3D::Box { center, axes, half } => {
            let reach = axes.x_axis.dot(up).abs() * half.x
                + axes.y_axis.dot(up).abs() * half.y
                + axes.z_axis.dot(up).abs() * half.z;
            center - up * reach
        }
        WorldShape3D::HalfSpace { normal, offset } => normal * offset,
    }
}

/// Rigid transform of a shape from `(cur_pos, cur_rot)` to `(target_pos, dq * cur_rot)`.
fn shift_world_shape(
    shape: WorldShape3D,
    cur_pos: Vec3,
    target_pos: Vec3,
    dq: Quat,
) -> WorldShape3D {
    if dq == Quat::IDENTITY {
        return shape.moved(target_pos - cur_pos);
    }
    let rot = Mat3::from_quat(dq);
    match shape {
        WorldShape3D::Box { center, axes, half } => WorldShape3D::Box {
            center: target_pos + dq * (center - cur_pos),
            axes: rot * axes,
            half,
        },
        WorldShape3D::Sphere { center, radius } => WorldShape3D::Sphere {
            center: target_pos + dq * (center - cur_pos),
            radius,
        },
        WorldShape3D::Capsule { a, b, radius } => WorldShape3D::Capsule {
            a: target_pos + dq * (a - cur_pos),
            b: target_pos + dq * (b - cur_pos),
            radius,
        },
        hs @ WorldShape3D::HalfSpace { .. } => hs,
    }
}

/// Swept AABB of `shape` moving by `motion`.
fn swept_bounds(shape: &WorldShape3D, motion: Vec3) -> (Vec3, Vec3) {
    let (a, b) = shape.bounds();
    let (a2, b2) = (a + motion, b + motion);
    let min = a.min(a2);
    let max = b.max(b2);
    if min.is_finite()
        && max.is_finite()
        && min.abs().max_element() <= FARTHEST
        && max.abs().max_element() <= FARTHEST
    {
        (min, max)
    } else {
        (Vec3::NEG_INFINITY, Vec3::INFINITY)
    }
}

fn grow_bounds(min: Vec3, max: Vec3, pad: f32) -> (Vec3, Vec3) {
    if !pad.is_finite() || !min.is_finite() || !max.is_finite() {
        return (Vec3::NEG_INFINITY, Vec3::INFINITY);
    }
    let lo = min - Vec3::splat(pad);
    let hi = max + Vec3::splat(pad);
    if lo.abs().max_element() <= FARTHEST && hi.abs().max_element() <= FARTHEST {
        (lo, hi)
    } else {
        (Vec3::NEG_INFINITY, Vec3::INFINITY)
    }
}

fn bounds_overlap_tol(a_min: Vec3, a_max: Vec3, b_min: Vec3, b_max: Vec3) -> bool {
    if !b_min.is_finite() || !b_max.is_finite() || !a_min.is_finite() || !a_max.is_finite() {
        return true;
    }
    let coord = a_min
        .abs()
        .max(a_max.abs())
        .max(b_min.abs())
        .max(b_max.abs())
        .max_element();
    let eps = (coord * 1e-6).max(1e-7);
    a_min.x <= b_max.x + eps
        && a_max.x >= b_min.x - eps
        && a_min.y <= b_max.y + eps
        && a_max.y >= b_min.y - eps
        && a_min.z <= b_max.z + eps
        && a_max.z >= b_min.z - eps
}

#[derive(Clone, Copy)]
struct PlatformShift {
    id: NodeId,
    cur_pos: Vec3,
    target_pos: Vec3,
    dq: Quat,
    query_pad: f32,
}

struct Near3D {
    solids: Vec<NearSolid3D>,
    min: Vec3,
    max: Vec3,
    room: f32,
    mask: u32,
    except: NodeId,
    shift: Option<PlatformShift>,
    base_shape: WorldShape3D,
    start: Vec3,
    safe_margin: f32,
}

impl Near3D {
    fn shape_at(&self, pos: Vec3) -> WorldShape3D {
        self.base_shape.moved(pos - self.start)
    }

    fn contains(&self, min: Vec3, max: Vec3) -> bool {
        self.min.cmple(min).all() && self.max.cmpge(max).all()
    }

    fn ensure(&mut self, tree: &SceneTree, need_min: Vec3, need_max: Vec3) -> bool {
        if self.contains(need_min, need_max) {
            return false;
        }
        let (lo, hi) = grow_bounds(need_min, need_max, self.room);
        self.room *= 2.0;
        tree.fill_near_3d(self.mask, self.except, lo, hi, self.shift, &mut self.solids);
        self.min = lo;
        self.max = hi;
        true
    }

    fn scan_hit(
        &self,
        shape: &WorldShape3D,
        m: Vec3,
        exclude: Option<NodeId>,
        skip_dynamic: bool,
        block_overlap: bool,
    ) -> Option<(NodeId, Hit3D, bool)> {
        let m_len = m.length();
        if m_len <= 1e-9 {
            return None;
        }
        let (nmin, nmax) = swept_bounds(shape, m);
        let mut best: Option<(NodeId, Hit3D, bool)> = None;
        for ns in &self.solids {
            if (skip_dynamic && ns.dynamic_rigid)
                || Some(ns.solid.id) == exclude
                || !bounds_overlap_tol(nmin, nmax, ns.min, ns.max)
            {
                continue;
            }
            if let Some(h) = sweep(shape, m, &ns.solid.shape) {
                if best.is_none_or(|(_, bh, _)| h.fraction < bh.fraction) {
                    best = Some((ns.solid.id, h, false));
                }
            } else if block_overlap
                && best.is_none_or(|(_, bh, _)| bh.fraction > 0.0)
                && let Some((n, depth)) = penetration(shape, &ns.solid.shape)
                && m.dot(n) < -1e-6 * m_len
            {
                // Block moving further into any overlapping solid.
                best = Some((
                    ns.solid.id,
                    Hit3D {
                        fraction: 0.0,
                        point: support_point(shape, -n) + n * depth,
                        normal: n,
                    },
                    true,
                ));
            }
        }
        best
    }

    fn first_hit(
        &mut self,
        tree: &SceneTree,
        p: Vec3,
        m: Vec3,
        exclude: Option<NodeId>,
    ) -> Option<(NodeId, Hit3D, bool)> {
        let cur = self.shape_at(p);
        let (nmin, nmax) = swept_bounds(&cur, m);
        self.ensure(tree, nmin, nmax);
        tree.totals.add_pairs(self.solids.len());
        self.scan_hit(&cur, m, exclude, false, true)
    }

    /// Restores `safe_margin` clearance when a sweep starts closer than
    /// `safe_margin` to `collider`, stopping before any other obstacle.
    /// On non-floor surfaces the target is capped so large margins do not
    /// bounce a slowly pushing body back and forth.
    fn restore_margin(
        &mut self,
        tree: &SceneTree,
        pos: &mut Vec3,
        motion: Vec3,
        hit: (NodeId, Hit3D),
        push_dir: Vec3,
        is_floor: bool,
    ) {
        let (collider, hit) = hit;
        let approach = -motion.dot(hit.normal);
        if self.safe_margin <= 0.0 || approach <= 1e-9 {
            return;
        }
        let target = if is_floor {
            self.safe_margin
        } else {
            self.safe_margin.min(0.001).min(approach * 0.5)
        };
        let dist_now = hit.fraction * approach;
        if dist_now + 1e-6 >= target {
            return;
        }
        let align = push_dir.dot(hit.normal);
        if align <= 0.1 {
            return;
        }
        let push = push_dir * ((target - dist_now) / align);
        if let Some((_, blocker, _)) = self.first_hit(tree, *pos, push, Some(collider)) {
            let t = safe_advance(push, blocker, self.safe_margin);
            *pos += push * t;
        } else {
            *pos += push;
        }
    }
}

/// Fraction of `motion` that stops `safe_margin` in front of `hit` along the
/// already collision-free sweep segment.
fn safe_advance(motion: Vec3, hit: Hit3D, safe_margin: f32) -> f32 {
    let approach = -motion.dot(hit.normal);
    if approach > 1e-9 && safe_margin > 0.0 {
        (hit.fraction - safe_margin / approach).clamp(0.0, hit.fraction)
    } else {
        hit.fraction
    }
}

/// Projects `vec` so it does not push into any of `planes` (handles two-wall
/// creases and three-plane corners without ping-ponging).
fn clip_to_planes(vec: Vec3, planes: &[Vec3], initial_dir: Vec3) -> Vec3 {
    let Some(&last) = planes.last() else {
        return vec;
    };
    let v = vec - last * vec.dot(last).min(0.0);
    let onward = initial_dir.length_squared() > 0.0;
    let fits = |w: Vec3| {
        planes.iter().all(|&p| w.dot(p) >= -1e-5) && !(onward && w.dot(initial_dir) <= 0.0)
    };
    if fits(v) {
        return v;
    }
    planes[..planes.len() - 1]
        .iter()
        .filter_map(|&other| {
            let d = other.cross(last);
            (d.length_squared() > 1e-8).then(|| d.normalize())
        })
        .map(|d| d * vec.dot(d))
        .find(|&w| fits(w))
        .unwrap_or(Vec3::ZERO)
}

/// Direction along the floor plane with normal `n` that stays in the vertical
/// plane of horizontal vector `horiz` (zero sideways drift on diagonal slopes).
fn along_floor_dir(horiz: Vec3, n: Vec3, up: Vec3) -> Vec3 {
    (horiz * n.dot(up) - up * horiz.dot(n)).normalize_or_zero()
}

/// Sums distinct wall normals to detect trough floor support (matching Godot's
/// `_set_collision_direction`, which includes vertical walls).
struct WallSum {
    distinct: [Vec3; 8],
    count: usize,
    sum: Vec3,
}

impl WallSum {
    fn new() -> Self {
        Self {
            distinct: [Vec3::ZERO; 8],
            count: 0,
            sum: Vec3::ZERO,
        }
    }

    fn add(&mut self, normal: Vec3) {
        let len = self.count.min(self.distinct.len());
        if !self.distinct[..len]
            .iter()
            .any(|&prev| prev.distance_squared(normal) < 1e-4)
        {
            if self.count < self.distinct.len() {
                self.distinct[self.count] = normal;
            }
            self.count += 1;
            self.sum += normal;
        }
    }

    fn floor_normal(&self, body: &CharacterBody3D, up: Vec3) -> Option<Vec3> {
        (self.count >= 2)
            .then(|| self.sum.try_normalize())
            .flatten()
            .filter(|&combined| body.classify(combined, up) == Surface::Floor)
    }
}

/// Combines distinct wall normals to detect trough floor support,
/// matching Godot's `_set_collision_direction`.
fn apply_trough_support(body: &mut CharacterBody3D, up: Vec3) {
    if body.motion_mode != MotionMode::Grounded || body.on_floor {
        return;
    }
    let mut walls = WallSum::new();
    let mut non_support_wall: Option<Vec3> = None;
    for c in &body.collisions {
        if body.classify(c.normal, up) != Surface::Wall {
            continue;
        }
        if c.normal.dot(up) <= 1e-4 {
            non_support_wall = Some(c.normal);
        }
        walls.add(c.normal);
    }
    if let Some(combined) = walls.floor_normal(body, up) {
        body.on_floor = true;
        body.floor_normal = combined;
        match non_support_wall {
            Some(wn) => {
                body.on_wall = true;
                body.wall_normal = wn;
            }
            None => {
                body.on_wall = false;
                body.wall_normal = Vec3::ZERO;
            }
        }
    }
}

struct PlatformPlan {
    ride_disp: Vec3,
    velocity: Vec3,
    exclude: Option<NodeId>,
    shift: Option<PlatformShift>,
}

impl PlatformPlan {
    const NONE: Self = Self {
        ride_disp: Vec3::ZERO,
        velocity: Vec3::ZERO,
        exclude: None,
        shift: None,
    };
}

impl SceneTree {
    pub fn character_body_3d(&self, id: NodeId) -> Option<&CharacterBody3D> {
        match &self.node(id)?.kind {
            NodeKind::CharacterBody3D(b) => Some(b),
            _ => None,
        }
    }

    pub fn character_body_3d_mut(&mut self, id: NodeId) -> Option<&mut CharacterBody3D> {
        self.note_space_3d(id);
        match &mut self.untouched_mut(id)?.kind {
            NodeKind::CharacterBody3D(b) => Some(b),
            _ => None,
        }
    }

    fn is_dynamic_rigid_3d(&self, id: NodeId) -> bool {
        let Some(NodeKind::RigidBody3D(rb)) = self.node(id).map(|n| &n.kind) else {
            return false;
        };
        !rb.freeze
            && rb.mass > 0.0
            && rb.mass.is_finite()
            && rb.mass.recip().is_finite()
            && !matches!(rb.shape.kind, ShapeKind3D::WorldBoundary)
    }

    fn fill_near_3d(
        &self,
        mask: u32,
        except: NodeId,
        min: Vec3,
        max: Vec3,
        shift: Option<PlatformShift>,
        solids: &mut Vec<NearSolid3D>,
    ) {
        solids.clear();
        let (qmin, qmax) = if let Some(sh) = shift {
            let delta = sh.target_pos - sh.cur_pos;
            let lo = min.min(min - delta) - Vec3::splat(sh.query_pad);
            let hi = max.max(max - delta) + Vec3::splat(sh.query_pad);
            if lo.is_finite() && hi.is_finite() {
                (lo, hi)
            } else {
                (Vec3::NEG_INFINITY, Vec3::INFINITY)
            }
        } else {
            (min, max)
        };
        self.solids_near_3d(qmin, qmax, |mut solid| {
            if solid.id != except && solid.layer & mask != 0 {
                if let Some(sh) = shift
                    && solid.id == sh.id
                {
                    solid.shape = shift_world_shape(solid.shape, sh.cur_pos, sh.target_pos, sh.dq);
                }
                let (smin, smax) = solid.shape.bounds();
                let dynamic_rigid = self.is_dynamic_rigid_3d(solid.id);
                solids.push(NearSolid3D {
                    solid,
                    min: smin,
                    max: smax,
                    dynamic_rigid,
                });
            }
        });
    }

    fn body_pose_3d(&self, id: NodeId) -> (Vec3, Quat) {
        let g = self.global_3d(id);
        if let Some(m) = self.motions_3d.get(id)
            && m.global == g
        {
            return (m.position, m.rotation);
        }
        let place = Transform3D::from_affine(&g.into());
        (finite_or_zero(place.position), unit(place.rotation))
    }

    /// Computes platform displacement, surface velocity, and moving-frame shift
    /// for a character standing on `plat`.
    fn plan_platform_ride_3d(
        &self,
        plat: Platform3D,
        feet: Vec3,
        prev_floor_normal: Vec3,
        delta: f32,
    ) -> PlatformPlan {
        if !feet.is_finite() || !delta.is_finite() || delta <= 0.0 {
            return PlatformPlan::NONE;
        }
        let Some(node) = self
            .node(plat.id)
            .filter(|n| n.is_ready && !n.queued_for_free)
        else {
            return PlatformPlan::NONE;
        };
        let (cur_pos, cur_rot) = self.body_pose_3d(plat.id);
        match &node.kind {
            NodeKind::StaticBody3D(_) | NodeKind::CharacterBody3D(_) => {
                if cur_pos == plat.position && cur_rot == plat.rotation {
                    let velocity = if matches!(node.kind, NodeKind::StaticBody3D(_)) {
                        Vec3::ZERO
                    } else {
                        self.body_velocity_3d(plat.id, feet)
                    };
                    return PlatformPlan {
                        ride_disp: Vec3::ZERO,
                        velocity,
                        exclude: Some(plat.id),
                        shift: None,
                    };
                }
                let dq = delta_quat(cur_rot, plat.rotation);
                let new_feet = cur_pos + dq * (feet - plat.position);
                let ride_disp = finite_or_zero(new_feet - feet);
                let lin = finite_or_zero((cur_pos - plat.position) / delta);
                let ang = if dq.w < 1.0 - 1e-9 {
                    finite_or_zero(dq.to_scaled_axis() / delta)
                } else {
                    Vec3::ZERO
                };
                let mut velocity = finite_or_zero(lin + ang.cross(new_feet - cur_pos));
                if velocity == Vec3::ZERO {
                    velocity = self.body_velocity_3d(plat.id, new_feet);
                }
                PlatformPlan {
                    ride_disp,
                    velocity,
                    exclude: Some(plat.id),
                    shift: None,
                }
            }
            NodeKind::RigidBody3D(rb) => {
                let awake_dynamic = self.is_dynamic_rigid_3d(plat.id) && !rb.sleeping;
                let (target_pos, pred_dq, query_pad) = if awake_dynamic {
                    let damp_l = (1.0
                        - delta * (self.physics_3d.default_linear_damp + rb.linear_damp))
                        .clamp(0.0, 1.0);
                    let lin = finite_or_zero(rb.linear_velocity) * damp_l;
                    let ang = if rb.lock_rotation {
                        Vec3::ZERO
                    } else {
                        let damp_a = (1.0
                            - delta * (self.physics_3d.default_angular_damp + rb.angular_damp))
                            .clamp(0.0, 1.0);
                        finite_or_zero(rb.angular_velocity) * damp_a
                    };
                    // Never pre-move the rider into the rigid body's pre-step volume:
                    // step_rigid_bodies_3d runs after move_and_slide_3d and would push
                    // the rigid body away with penetration bias.
                    let has_n = prev_floor_normal.length_squared() > 0.5;
                    let pred_lin = if has_n {
                        lin - prev_floor_normal * lin.dot(prev_floor_normal).min(0.0)
                    } else {
                        lin
                    };
                    let pred_ang =
                        if has_n && ang.cross(feet - cur_pos).dot(prev_floor_normal) < -1e-4 {
                            Vec3::ZERO
                        } else {
                            ang
                        };
                    let tpos = finite_or_zero(cur_pos + pred_lin * delta);
                    let pdq = if pred_ang.length_squared() > 1e-10 {
                        unit(Quat::from_scaled_axis(pred_ang * delta))
                    } else {
                        Quat::IDENTITY
                    };
                    let rot_pad = if pdq != Quat::IDENTITY {
                        (feet - cur_pos).length() * (pred_ang.length() * delta)
                    } else {
                        0.0
                    };
                    (tpos, pdq, rot_pad)
                } else {
                    (cur_pos, Quat::IDENTITY, 0.0)
                };

                // Follow only the part of last step's platform shift explained by
                // physical velocity, not the rigid solver's overlap correction bias.
                let max_back = rb.linear_velocity.length().max(plat.velocity.length()) * delta;
                let back = (cur_pos - plat.position).clamp_length_max(max_back);
                let back_dq = delta_quat(cur_rot, plat.rotation);
                let back_angle = 2.0 * back_dq.w.clamp(-1.0, 1.0).acos();
                let dq = if back_angle > rb.angular_velocity.length() * delta + 1e-3 {
                    pred_dq
                } else {
                    let mut q = pred_dq * back_dq;
                    if q.w < 0.0 {
                        q = -q;
                    }
                    q
                };
                let new_feet = target_pos + dq * (feet - (cur_pos - back));
                let ride_disp = finite_or_zero(new_feet - feet);
                let velocity = self.body_velocity_3d(plat.id, new_feet);
                let shift =
                    (target_pos != cur_pos || pred_dq != Quat::IDENTITY).then_some(PlatformShift {
                        id: plat.id,
                        cur_pos,
                        target_pos,
                        dq: pred_dq,
                        query_pad,
                    });
                PlatformPlan {
                    ride_disp,
                    velocity,
                    exclude: Some(plat.id),
                    shift,
                }
            }
            _ => PlatformPlan::NONE,
        }
    }

    /// Moves a `CharacterBody3D` by `velocity * delta`, and slides along what
    /// it hits. Call it in `physics_process`. Returns whether it hit something.
    pub fn move_and_slide_3d(&mut self, id: NodeId, delta: f32) -> bool {
        if !delta.is_finite() || delta <= 0.0 {
            if !matches!(
                self.node(id).map(|n| &n.kind),
                Some(NodeKind::CharacterBody3D(_))
            ) {
                log::warn!("move_and_slide_3d called on a node that is not a CharacterBody3D");
            }
            return false;
        }
        let mut body = {
            let Some(NodeKind::CharacterBody3D(b)) = self.untouched_mut(id).map(|n| &mut n.kind)
            else {
                log::warn!("move_and_slide_3d called on a node that is not a CharacterBody3D");
                return false;
            };
            let collisions = std::mem::take(&mut b.collisions);
            CharacterBody3D { collisions, ..**b }
        };
        let global = self.global_transform_3d(id);
        let Some(base_shape) = WorldShape3D::new(&body.shape, &global) else {
            if let Some(NodeKind::CharacterBody3D(b)) = self.untouched_mut(id).map(|n| &mut n.kind)
            {
                b.collisions = body.collisions;
            }
            return false;
        };
        if matches!(base_shape, WorldShape3D::HalfSpace { .. }) {
            if let Some(NodeKind::CharacterBody3D(b)) = self.untouched_mut(id).map(|n| &mut n.kind)
            {
                b.collisions = body.collisions;
            }
            return false;
        }

        let up = body.up();
        let safe_margin = finite_non_neg(body.safe_margin);
        let floor_snap_length = finite_non_neg(body.floor_snap_length);
        let wall_min_slide_angle = finite_non_neg(body.wall_min_slide_angle);
        body.velocity = finite_or_zero(body.velocity);

        let was_on_floor = body.on_floor;
        let prev_floor_normal = finite_or_zero(body.floor_normal);
        let left_platform = body.platform.take();

        body.on_floor = false;
        body.on_wall = false;
        body.on_ceiling = false;
        body.floor_normal = Vec3::ZERO;
        body.wall_normal = Vec3::ZERO;
        body.collisions.clear();

        let start = global.translation;
        let mut pos = start;
        let shape_at = |p: Vec3| base_shape.moved(p - start);

        // Compute moving/turning platform displacement and moving-frame shift before moving.
        let plan = if was_on_floor && let Some(plat) = left_platform {
            let feet = feet_of(&base_shape, up);
            self.plan_platform_ride_3d(plat, feet, prev_floor_normal, delta)
        } else {
            PlatformPlan::NONE
        };
        let ride_disp = plan.ride_disp;
        let left_platform_vel = plan.velocity;
        let ride_exclude = plan.exclude;
        let plat_shift = plan.shift;

        let mask = body.collision_mask;
        let initial_vel = body.velocity;
        let initial_motion = finite_or_zero(initial_vel * delta);

        // Reuse the scratch vector and keep the spatial index locked for this move.
        let mut scratch = std::mem::take(&mut self.motions_3d.scratch);
        let mut snapped_to: Option<(NodeId, Vec3)> = None;
        let scratch_back = {
            let _space = self.space_for_step();

            // Query solids_near_3d once with enough room for riding, sliding and snapping.
            let room = (floor_snap_length + safe_margin + 0.05).max(0.05);
            let (lo, hi) = {
                let (m0, m1) = swept_bounds(&base_shape, ride_disp);
                let (s0, s1) = swept_bounds(&base_shape.moved(ride_disp), initial_motion);
                grow_bounds(m0.min(s0), m1.max(s1), room)
            };
            self.fill_near_3d(mask, id, lo, hi, plat_shift, &mut scratch);
            let mut near = Near3D {
                solids: scratch,
                min: lo,
                max: hi,
                room: room * 2.0,
                mask,
                except: id,
                shift: plat_shift,
                base_shape,
                start,
                safe_margin,
            };

            // 0. Ride a moving or turning platform, sweeping so walls still stop us.
            if ride_disp.length_squared() > 1e-12 {
                match near.first_hit(self, pos, ride_disp, ride_exclude) {
                    Some((collider, h, _)) => {
                        let t = safe_advance(ride_disp, h, safe_margin);
                        pos += ride_disp * t;
                        body.record_contact(collider, h.point, h.normal, up);
                    }
                    None => pos += ride_disp,
                }
            }

            // 1. Get out of non-dynamic overlaps (static bodies, frozen rigids, characters).
            // Incoming dynamic rigid-body penetration is left to step_rigid_bodies_3d.
            let depen_pad = if safe_margin > 0.0 {
                safe_margin.min(0.001)
            } else {
                1e-5
            };
            let blocker_margin = safe_margin.min(0.001);
            let mut me = shape_at(pos);
            for _ in 0..4 {
                let mut pushed = false;
                let (mut next, mut tested) = (0usize, 0usize);
                let (mut nmin, mut nmax) = swept_bounds(&me, Vec3::ZERO);
                near.ensure(self, nmin, nmax);
                while let Some(&ns) = near.solids.get(next) {
                    next += 1;
                    tested += 1;
                    if ns.dynamic_rigid {
                        continue;
                    }
                    if !(nmin.cmple(ns.max).all() && nmax.cmpge(ns.min).all()) {
                        continue;
                    }
                    let Some((n, depth)) = penetration(&me, &ns.solid.shape) else {
                        continue;
                    };
                    let contact_pt = support_point(&me, -n) + n * depth;
                    body.record_contact(ns.solid.id, contact_pt, n, up);

                    let key = self.order.key(ns.solid.id.index);
                    let push = n * (depth + depen_pad);
                    let (pmin, pmax) = swept_bounds(&me, push);
                    if near.ensure(self, pmin, pmax) {
                        next = near
                            .solids
                            .partition_point(|s| self.order.key(s.solid.id.index) <= key);
                    }
                    // Stop before pushing into another non-dynamic solid; if blocked
                    // (e.g. an overhanging face pushing down into the floor), slide the
                    // remaining push sideways along the blocker's surface.
                    let blocker = near
                        .scan_hit(&me, push, Some(ns.solid.id), true, false)
                        .map(|(_, h, _)| h);
                    let t = blocker.map_or(1.0, |h| safe_advance(push, h, blocker_margin));
                    let mut actual_push = push * t;
                    if let Some(b) = blocker {
                        let rest = push - actual_push;
                        let rest_sq = rest.length_squared();
                        if rest_sq > 1e-12 {
                            let side_proj = rest - b.normal * rest.dot(b.normal);
                            let denom = side_proj.dot(rest);
                            if denom > 0.20 * rest_sq {
                                let side = side_proj * (rest_sq / denom);
                                let me_after = shape_at(pos + actual_push);
                                let (smin, smax) = swept_bounds(&me_after, side);
                                if near.ensure(self, smin, smax) {
                                    next = near.solids.partition_point(|s| {
                                        self.order.key(s.solid.id.index) <= key
                                    });
                                }
                                let b2 = near
                                    .scan_hit(&me_after, side, Some(ns.solid.id), true, false)
                                    .map(|(_, h, _)| h);
                                let t2 = b2.map_or(1.0, |h| safe_advance(side, h, blocker_margin));
                                actual_push += side * t2;
                            }
                        }
                    }
                    if actual_push.length_squared() > 1e-12 {
                        pos += actual_push;
                        pushed = true;
                        me = shape_at(pos);
                        (nmin, nmax) = swept_bounds(&me, Vec3::ZERO);
                        if near.ensure(self, nmin, nmax) {
                            next = near
                                .solids
                                .partition_point(|s| self.order.key(s.solid.id.index) <= key);
                        }
                    }
                }
                self.totals.add_pairs(tested);
                if !pushed {
                    break;
                }
            }
            apply_trough_support(&mut body, up);

            // 2. Slide along surfaces we hit.
            let vel_dir_facing_up = initial_vel.dot(up) > 0.0;
            let max_slides = body.max_slides.max(1);
            let mut motion = initial_motion;
            let mut planes = PlaneBuf::new();

            if body.motion_mode == MotionMode::Floating {
                let vel_dir = initial_vel.normalize_or_zero();
                let mut first_slide = true;
                for _ in 0..max_slides {
                    if motion.length_squared() < 1e-12 {
                        break;
                    }
                    let Some((collider, hit, from_overlap)) =
                        near.first_hit(self, pos, motion, None)
                    else {
                        pos += motion;
                        break;
                    };
                    let t_safe = safe_advance(motion, hit, safe_margin);
                    pos += motion * t_safe;
                    if !from_overlap {
                        near.restore_margin(
                            self,
                            &mut pos,
                            motion,
                            (collider, hit),
                            hit.normal,
                            false,
                        );
                    }
                    let n = hit.normal;
                    body.on_wall = true;
                    body.wall_normal = n;
                    body.collisions.push(SlideCollision3D {
                        collider,
                        position: hit.point,
                        normal: n,
                    });

                    let angle = n.dot(-vel_dir).clamp(-1.0, 1.0).acos();
                    if wall_min_slide_angle > 0.0
                        && angle < wall_min_slide_angle + FLOOR_ANGLE_THRESHOLD
                    {
                        break;
                    }

                    planes.push(n);
                    let remaining = motion * (1.0 - t_safe);
                    let rem_len = remaining.length();
                    if first_slide {
                        let slid = clip_to_planes(remaining, planes.as_slice(), initial_motion);
                        let dir = slid.normalize_or_zero();
                        motion = dir * rem_len;
                    } else {
                        motion = clip_to_planes(remaining, planes.as_slice(), initial_motion);
                    }
                    first_slide = false;
                }
            } else {
                let initial_horiz = initial_motion - up * initial_motion.dot(up);
                let horiz_len = initial_horiz.length();
                let mut total_travel = Vec3::ZERO;
                let mut first_slide = true;
                let mut applied_constant_speed = false;
                let mut vel_planes = PlaneBuf::new();
                let mut last_floor_pos: Option<Vec3> = None;

                for _ in 0..max_slides {
                    if motion.length_squared() < 1e-12 {
                        break;
                    }
                    let Some((collider, hit, from_overlap)) =
                        near.first_hit(self, pos, motion, None)
                    else {
                        // Walking downhill with floor_constant_speed: keep speed constant
                        // along the previous slope if floor snap would still keep us grounded.
                        if body.floor_constant_speed
                            && first_slide
                            && !applied_constant_speed
                            && was_on_floor
                            && !vel_dir_facing_up
                            && floor_snap_length > 0.0
                            && horiz_len > 1e-7
                            && prev_floor_normal.length_squared() > 0.5
                        {
                            let snap = -up * (floor_snap_length + safe_margin + 1e-5);
                            if let Some((_, snap_hit, _)) =
                                near.first_hit(self, pos + motion, snap, None)
                                && body.classify(snap_hit.normal, up) == Surface::Floor
                            {
                                let dir = along_floor_dir(initial_horiz, prev_floor_normal, up);
                                if dir != Vec3::ZERO {
                                    motion = dir * horiz_len;
                                    applied_constant_speed = true;
                                    first_slide = false;
                                    continue;
                                }
                            }
                        }
                        pos += motion;
                        break;
                    };

                    let t_safe = safe_advance(motion, hit, safe_margin);
                    let travel = motion * t_safe;
                    pos += travel;
                    total_travel += travel;

                    let n = hit.normal;
                    let surface = body.classify(n, up);
                    let stopping_on_slope = body.floor_stop_on_slope
                        && surface == Surface::Floor
                        && (initial_vel.normalize_or_zero() + up).length() < 0.01;
                    let push_dir = if stopping_on_slope { up } else { n };
                    if !from_overlap {
                        near.restore_margin(
                            self,
                            &mut pos,
                            motion,
                            (collider, hit),
                            push_dir,
                            surface == Surface::Floor,
                        );
                    }

                    body.record_contact(collider, hit.point, n, up);
                    if surface == Surface::Floor {
                        last_floor_pos = Some(pos);
                    }
                    apply_trough_support(&mut body, up);

                    // Only gravity pulls straight down on a floor: stay put on slopes.
                    if stopping_on_slope {
                        body.velocity = Vec3::ZERO;
                        break;
                    }

                    let mut remaining = motion * (1.0 - t_safe);
                    planes.push(n);

                    let grounded_walk =
                        (was_on_floor || body.on_floor) && horiz_len > 1e-7 && !vel_dir_facing_up;
                    let progress_dir = if grounded_walk {
                        initial_horiz
                    } else {
                        initial_motion
                    };
                    let vel_progress_dir = if grounded_walk {
                        initial_horiz
                    } else {
                        initial_vel
                    };

                    let rem_horiz = remaining - up * remaining.dot(up);
                    let flat_wall = (n - up * n.dot(up)).normalize_or_zero();
                    let presses_wall = surface == Surface::Wall
                        && flat_wall != Vec3::ZERO
                        && rem_horiz.dot(flat_wall) < -1e-6 * rem_horiz.length();
                    let faces_wall = presses_wall && body.floor_block_on_wall;
                    let block_on_wall = faces_wall && (was_on_floor || body.on_floor);

                    if surface == Surface::Ceiling && !body.slide_on_ceiling {
                        // Stop upward motion instead of sliding up along a sloped ceiling.
                        remaining -= up * remaining.dot(up).max(0.0);
                        body.velocity -= up * body.velocity.dot(up).max(0.0);
                        remaining = clip_to_planes(remaining, planes.as_slice(), progress_dir);
                        // Never regain upward motion after a ceiling bonk.
                        remaining -= up * remaining.dot(up).max(0.0);
                    } else if block_on_wall {
                        // Treat the wall as vertical so grounded bodies never climb steep slopes.
                        planes.push(flat_wall);
                        vel_planes.push(flat_wall);
                        body.velocity =
                            clip_to_planes(body.velocity, vel_planes.as_slice(), vel_progress_dir);
                        remaining = clip_to_planes(remaining, planes.as_slice(), progress_dir);
                        if !vel_dir_facing_up {
                            remaining -= up * remaining.dot(up).max(0.0);
                        }
                    } else if faces_wall {
                        // In the air it does not turn the way ahead into a way up.
                        body.velocity -= flat_wall * body.velocity.dot(flat_wall).min(0.0);
                        remaining -= flat_wall * remaining.dot(flat_wall).min(0.0);
                        remaining = clip_to_planes(remaining, planes.as_slice(), progress_dir);
                    } else if surface == Surface::Floor && !body.on_wall && horiz_len > 1e-7 {
                        let dir = along_floor_dir(rem_horiz, n, up);
                        if dir != Vec3::ZERO {
                            let len = if body.floor_constant_speed
                                && was_on_floor
                                && !applied_constant_speed
                            {
                                applied_constant_speed = true;
                                let travel_horiz = total_travel - up * total_travel.dot(up);
                                (horiz_len - travel_horiz.length()).max(0.0)
                            } else {
                                (remaining - n * remaining.dot(n).min(0.0)).length()
                            };
                            remaining = clip_to_planes(dir * len, planes.as_slice(), initial_horiz);
                        } else {
                            remaining = clip_to_planes(remaining, planes.as_slice(), progress_dir);
                        }
                    } else {
                        remaining = clip_to_planes(remaining, planes.as_slice(), progress_dir);
                    }

                    // Update velocity for walls, ceilings, and non-stopping slopes.
                    match surface {
                        Surface::Floor => {
                            if !body.floor_stop_on_slope {
                                vel_planes.push(n);
                                body.velocity = clip_to_planes(
                                    body.velocity,
                                    vel_planes.as_slice(),
                                    vel_progress_dir,
                                );
                                if !vel_dir_facing_up && body.velocity.dot(up) > 0.0 {
                                    body.velocity -= up * body.velocity.dot(up);
                                }
                            }
                        }
                        Surface::Wall => {
                            if !faces_wall {
                                let rise = body.velocity.dot(up);
                                vel_planes.push(n);
                                body.velocity = clip_to_planes(
                                    body.velocity,
                                    vel_planes.as_slice(),
                                    vel_progress_dir,
                                );
                                if presses_wall && !was_on_floor && !body.on_floor {
                                    // In the air the way may lead up, but it gives no speed.
                                    let gain = body.velocity.dot(up) - rise;
                                    body.velocity -= up * gain.max(0.0);
                                }
                            }
                        }
                        Surface::Ceiling => {
                            if body.slide_on_ceiling {
                                vel_planes.push(n);
                                body.velocity = clip_to_planes(
                                    body.velocity,
                                    vel_planes.as_slice(),
                                    vel_progress_dir,
                                );
                            }
                        }
                    }

                    motion = remaining;
                    first_slide = false;
                }

                // Recheck final support after sliding up a slope so cresting onto a flat
                // deck does not hop above the new surface.
                if body.on_floor
                    && !vel_dir_facing_up
                    && floor_snap_length > 0.0
                    && body.floor_normal.dot(up) < 0.9999
                    && last_floor_pos.is_some_and(|fp| (pos - fp).dot(up) > 1e-5)
                {
                    let snap = -up * (floor_snap_length + safe_margin + 1e-5);
                    if let Some((sid, hit, from_overlap)) = near.first_hit(self, pos, snap, None)
                        && body.classify(hit.normal, up) == Surface::Floor
                    {
                        let t_safe = safe_advance(snap, hit, safe_margin);
                        if t_safe > 0.0 {
                            pos += snap * t_safe;
                            if !from_overlap {
                                near.restore_margin(self, &mut pos, snap, (sid, hit), up, true);
                            }
                            body.floor_normal = hit.normal;
                            snapped_to = Some((sid, hit.point));
                        }
                    }
                }

                // 3. Floor snap and margin support check: stay grounded over small steps,
                // downward slopes, troughs, and high frame rates even when snap is zero.
                if was_on_floor && !body.on_floor && !vel_dir_facing_up {
                    let probe_len = floor_snap_length + safe_margin + 1e-5;
                    let snap = -up * probe_len;
                    let mut found = near.first_hit(self, pos, snap, None);
                    // A leaning wall can be in the way of the floor just below: go down along it.
                    if let Some((_, wall, _)) = found
                        && floor_snap_length > 0.0
                        && body.classify(wall.normal, up) == Surface::Wall
                        && wall.normal.dot(up) > 1e-4
                    {
                        let down = snap * safe_advance(snap, wall, safe_margin);
                        let rest = snap - down;
                        let along = rest - wall.normal * rest.dot(wall.normal);
                        if let Some((sid, floor, over)) =
                            near.first_hit(self, pos + down, along, None)
                            && body.classify(floor.normal, up) == Surface::Floor
                        {
                            pos += down + along * safe_advance(along, floor, safe_margin);
                            found = Some((
                                sid,
                                Hit3D {
                                    fraction: 0.0,
                                    ..floor
                                },
                                over,
                            ));
                        }
                    }
                    if let Some((sid, hit, from_overlap)) = found {
                        let surf = body.classify(hit.normal, up);
                        let floor_hit = if surf == Surface::Floor {
                            Some(hit.normal)
                        } else if surf == Surface::Wall && hit.normal.dot(up) > 1e-4 {
                            // Check whether another wall (steep or vertical) forms a trough.
                            let cur = shape_at(pos);
                            let mut walls = WallSum::new();
                            walls.add(hit.normal);
                            for c in &body.collisions {
                                if body.classify(c.normal, up) == Surface::Wall {
                                    walls.add(c.normal);
                                }
                            }
                            for ns in &near.solids {
                                if ns.solid.id == sid {
                                    continue;
                                }
                                if let Some(h2) = sweep(&cur, snap, &ns.solid.shape)
                                    && h2.fraction <= hit.fraction + 1e-3
                                    && body.classify(h2.normal, up) == Surface::Wall
                                {
                                    walls.add(h2.normal);
                                }
                            }
                            let down_horiz =
                                (hit.normal - up * hit.normal.dot(up)).normalize_or_zero();
                            if down_horiz != Vec3::ZERO {
                                let probe = down_horiz * (safe_margin + 2e-3);
                                let at_hit = pos + snap * hit.fraction;
                                if let Some((_, wh, _)) =
                                    near.first_hit(self, at_hit, probe, Some(sid))
                                    && body.classify(wh.normal, up) == Surface::Wall
                                {
                                    walls.add(wh.normal);
                                }
                            }
                            walls.floor_normal(&body, up)
                        } else {
                            None
                        };

                        if let Some(floor_normal) = floor_hit {
                            if floor_snap_length > 0.0 {
                                let t_safe = safe_advance(snap, hit, safe_margin);
                                pos += snap * t_safe;
                            }
                            if !from_overlap {
                                near.restore_margin(self, &mut pos, snap, (sid, hit), up, true);
                            }
                            body.on_floor = true;
                            body.floor_normal = floor_normal;
                            snapped_to = Some((sid, hit.point));
                        }
                    }
                }

                // Reset accumulated downward gravity when grounded (unless sliding freely
                // down a slope with floor_stop_on_slope disabled).
                if body.on_floor && !vel_dir_facing_up && body.floor_stop_on_slope {
                    body.velocity -= up * body.velocity.dot(up).min(0.0);
                }
            }

            near.solids
        };
        self.motions_3d.scratch = scratch_back;

        // 4. Track the floor platform, or hand over its velocity when leaving it.
        let floor_contact = snapped_to
            .or_else(|| {
                body.collisions
                    .iter()
                    .rev()
                    .find(|c| body.classify(c.normal, up) == Surface::Floor)
                    .map(|c| (c.collider, c.position))
            })
            .or_else(|| {
                // Trough support came from combined wall contacts.
                body.on_floor.then(|| {
                    body.collisions
                        .iter()
                        .rev()
                        .find(|c| {
                            body.classify(c.normal, up) == Surface::Wall && c.normal.dot(up) > 1e-4
                        })
                        .map(|c| (c.collider, c.position))
                })?
            });

        if body.on_floor {
            let pid_pt = floor_contact.or_else(|| {
                left_platform.map(|p| {
                    let feet = feet_of(&shape_at(pos), up);
                    (p.id, feet)
                })
            });
            body.platform = pid_pt.map(|(pid, pt)| {
                let (position, rotation) = if let Some(sh) = plat_shift
                    && sh.id == pid
                {
                    let (_, cur_rot) = self.body_pose_3d(pid);
                    (sh.target_pos, unit(sh.dq * cur_rot))
                } else {
                    self.body_pose_3d(pid)
                };
                let velocity = if let Some(prev) = left_platform
                    && prev.id == pid
                    && matches!(
                        self.node(pid).map(|n| &n.kind),
                        Some(NodeKind::StaticBody3D(_))
                    ) {
                    left_platform_vel
                } else {
                    self.body_velocity_3d(pid, pt)
                };
                Platform3D {
                    id: pid,
                    velocity,
                    position,
                    rotation,
                }
            });
        } else if was_on_floor && left_platform.is_some() {
            let keep = match body.platform_on_leave {
                PlatformOnLeave::AddVelocity => left_platform_vel,
                PlatformOnLeave::AddUpwardVelocity => {
                    if left_platform_vel.dot(up) < 0.0 {
                        left_platform_vel - up * left_platform_vel.dot(up)
                    } else {
                        left_platform_vel
                    }
                }
                PlatformOnLeave::DoNothing => Vec3::ZERO,
            };
            body.velocity += keep;
        }

        body.velocity = finite_or_zero(body.velocity);
        body.real_velocity = finite_or_zero((pos - start) / delta);
        let collided = !body.collisions.is_empty();

        if pos.is_finite() && pos != start {
            self.set_global_position_3d(id, pos);
        }
        if let Some(node) = self.untouched_mut(id) {
            node.kind = NodeKind::CharacterBody3D(Box::new(body));
        }
        collided
    }

    /// How fast a 3D body moves at `point` in the world: static bodies by how
    /// they moved and turned since the step before (like Godot's
    /// `AnimatableBody3D`), rigid ones by both of their velocities, characters by
    /// their real velocity.
    pub fn body_velocity_3d(&self, id: NodeId, point: Vec3) -> Vec3 {
        if !point.is_finite() {
            return Vec3::ZERO;
        }
        match self.node(id).map(|n| &n.kind) {
            // Freezing a body stops it, though its speed goes with the next step.
            Some(NodeKind::RigidBody3D(b)) if b.freeze => Vec3::ZERO,
            Some(NodeKind::RigidBody3D(b)) => {
                let center = self.global_position_3d(id);
                finite_or_zero(b.linear_velocity + b.angular_velocity.cross(point - center))
            }
            Some(NodeKind::CharacterBody3D(b)) => finite_or_zero(b.real_velocity),
            Some(NodeKind::StaticBody3D(_)) => self.motions_3d.get(id).map_or(Vec3::ZERO, |m| {
                finite_or_zero(m.linear + m.angular.cross(point - m.position))
            }),
            _ => Vec3::ZERO,
        }
    }

    /// Notes how far static bodies moved since the step before. Runs first in
    /// every step.
    pub(crate) fn measure_body_motion_3d(&mut self, delta: f32) {
        if self.transforms_3d.is_empty() && self.motions_3d.count == 0 {
            return;
        }
        let mut entries = std::mem::take(&mut self.motions_3d.entries);
        let valid_delta = delta.is_finite() && delta > 0.0;
        let mut seen = 0usize;
        {
            let bodies = self.nodes_of(Tag::StaticBody3D);
            if bodies.is_empty() {
                if self.motions_3d.count > 0 {
                    entries.fill(None);
                    self.motions_3d.count = 0;
                }
                self.motions_3d.entries = entries;
                return;
            }
            for &id in bodies.iter() {
                let Some(n) = self.node(id) else { continue };
                if !matches!(n.kind, NodeKind::StaticBody3D(_)) || n.queued_for_free {
                    continue;
                }
                seen += 1;
                let idx = id.index as usize;
                if entries.len() <= idx {
                    entries.resize(idx + 1, None);
                }
                let g = self.global_3d(id);
                if let Some(prev) = entries[idx].as_mut().filter(|e| e.id == id) {
                    if prev.global == g {
                        prev.linear = Vec3::ZERO;
                        prev.angular = Vec3::ZERO;
                        continue;
                    }
                    let place = Transform3D::from_affine(&g.into());
                    let position = finite_or_zero(place.position);
                    let rotation = unit(place.rotation);
                    let (linear, angular) = if valid_delta {
                        let linear = finite_or_zero((position - prev.position) / delta);
                        let dq = delta_quat(rotation, prev.rotation);
                        let angular = finite_or_zero(dq.to_scaled_axis() / delta);
                        (linear, angular)
                    } else {
                        (Vec3::ZERO, Vec3::ZERO)
                    };
                    *prev = StaticMotion3D {
                        id,
                        global: g,
                        position,
                        rotation,
                        linear,
                        angular,
                    };
                } else {
                    let place = Transform3D::from_affine(&g.into());
                    let position = finite_or_zero(place.position);
                    let rotation = unit(place.rotation);
                    entries[idx] = Some(StaticMotion3D {
                        id,
                        global: g,
                        position,
                        rotation,
                        linear: Vec3::ZERO,
                        angular: Vec3::ZERO,
                    });
                }
            }
        }
        if self.motions_3d.count > seen {
            for slot in &mut entries {
                if let Some(entry) = *slot
                    && !self.node(entry.id).is_some_and(|n| {
                        matches!(n.kind, NodeKind::StaticBody3D(_)) && !n.queued_for_free
                    })
                {
                    *slot = None;
                }
            }
        }
        self.motions_3d.count = seen;
        self.motions_3d.entries = entries;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Node, vec3};

    #[test]
    fn game_without_3d_bodies_does_zero_motion_work() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        for i in 0..200 {
            tree.add_child(root, Node::node2d(format!("N{i}")));
        }
        tree.flush_ready();
        let before = tree.counters();
        tree.measure_body_motion_3d(1.0 / 60.0);
        let work = tree.counters().since(before);
        assert_eq!(work.nodes_visited, 0);
        assert_eq!(work.pairs_tested, 0);
    }

    #[test]
    fn non_finite_and_zero_inputs_do_not_panic_or_spread_nan() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        tree.add_child(
            root,
            Node::static_body_3d("Floor", Shape3D::world_boundary()),
        );
        let id = tree.add_child(
            root,
            Node::character_body_3d("Hero", CharacterBody3D::default())
                .with_position_3d(vec3(0.0, 2.0, 0.0)),
        );
        tree.flush_ready();

        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let b = tree.character_body_3d_mut(id).unwrap();
            b.velocity = vec3(bad, 1.0, 0.0);
            b.safe_margin = bad;
            b.floor_snap_length = bad;
            b.up_direction = vec3(bad, 0.0, 0.0);
            tree.move_and_slide_3d(id, 1.0 / 60.0);
            assert!(tree.global_position_3d(id).is_finite());
            assert!(tree.character_body_3d(id).unwrap().velocity.is_finite());
            assert!(tree.body_velocity_3d(id, Vec3::ZERO).is_finite());
        }
        // Zero and non-finite delta.
        for dt in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(!tree.move_and_slide_3d(id, dt));
        }
        // Parent scaled to nothing.
        let flat = tree.add_child(
            root,
            Node::node3d("Flat").with_scale_3d(vec3(1.0, 0.0, 1.0)),
        );
        let child = tree.add_child(
            flat,
            Node::character_body_3d("Child", CharacterBody3D::new(Shape3D::new_box(Vec3::ONE))),
        );
        tree.flush_ready();
        tree.character_body_3d_mut(child).unwrap().velocity = vec3(1.0, -2.0, 0.0);
        assert!(!tree.move_and_slide_3d(child, 1.0 / 60.0));
        assert!(tree.global_position_3d(child).is_finite());
    }

    #[test]
    fn pushed_out_of_a_heap_requeries_when_needed() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        // Chain of overlapping boxes pushing the character beyond the initial room.
        for i in 0..8 {
            let x = i as f32 * 0.6;
            tree.add_child(
                root,
                Node::static_body_3d(format!("B{i}"), Shape3D::new_box(vec3(1.0, 2.0, 2.0)))
                    .with_position_3d(vec3(x, 0.0, 0.0)),
            );
        }
        let id = tree.add_child(
            root,
            Node::character_body_3d("P", CharacterBody3D::new(Shape3D::sphere(0.4)))
                .with_position_3d(vec3(0.05, 0.0, 0.0)),
        );
        tree.flush_ready();
        tree.move_and_slide_3d(id, 1.0 / 60.0);
        let me = tree.solid_3d(id).unwrap().shape;
        // Must not overlap any box it ended up next to.
        for i in 0..8 {
            let bid = tree.get_node(&format!("B{i}")).unwrap();
            let box_shape = tree.solid_3d(bid).unwrap().shape;
            assert!(
                penetration(&me, &box_shape).is_none(),
                "still overlapping B{i} at {}",
                tree.global_position_3d(id)
            );
        }
    }
}

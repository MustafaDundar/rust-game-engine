//! `RigidBody2D`: bodies moved by the physics simulation (boxes that tumble,
//! balls that roll and bounce), like Godot's RigidBody2D.
//!
//! The solver follows the approach of Godot's own 2D physics: sequential
//! impulses with accumulated, clamped impulses, warm starting from the
//! previous step, split impulses for penetration recovery (so pushing bodies
//! apart adds no energy), Coulomb friction and restitution. Shapes are circles
//! and rotated rectangles. Static bodies, tilemaps and character bodies act as
//! immovable colliders. Defaults match Godot's project settings: gravity 980
//! px/s², linear damp 0.1, angular damp 1.0, 16 solver iterations, sleeping
//! after 0.5 s below 2 px/s.

use std::collections::{HashMap, HashSet};

use glam::{Affine2, Mat2, Vec2};

use crate::boxes::Bounds;
use crate::lists::Tag;
use crate::physics::WorldShape;
use crate::space2d::{Found, Rank};
use crate::{NodeId, NodeKind, SceneTree, Shape2D, Variant};

/// Physics world settings (Godot's `physics/2d/*` project settings).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicsSettings {
    /// Acceleration applied to rigid bodies (times their `gravity_scale`).
    pub gravity: Vec2,
    /// Added to every body's own `linear_damp`.
    pub default_linear_damp: f32,
    /// Added to every body's own `angular_damp`.
    pub default_angular_damp: f32,
    pub solver_iterations: u32,
    /// How quickly overlaps are pushed apart (0..1).
    pub contact_bias: f32,
    /// Overlap that is tolerated without correction, in pixels.
    pub contact_max_allowed_penetration: f32,
    /// Speed (px/s) under which a body may fall asleep.
    pub sleep_threshold_linear: f32,
    /// Angular speed (rad/s) under which a body may fall asleep.
    pub sleep_threshold_angular: f32,
    /// Seconds a body must stay slow before it sleeps.
    pub time_before_sleep: f32,
}

impl Default for PhysicsSettings {
    fn default() -> Self {
        Self {
            gravity: Vec2::new(0.0, 980.0),
            default_linear_damp: 0.1,
            default_angular_damp: 1.0,
            solver_iterations: 16,
            contact_bias: 0.8,
            contact_max_allowed_penetration: 0.3,
            sleep_threshold_linear: 2.0,
            sleep_threshold_angular: 0.139_626_34,
            time_before_sleep: 0.5,
        }
    }
}

/// State of a [`NodeKind::RigidBody2D`]. The shape is centered on the node and
/// turns with it.
#[derive(Clone, Debug, PartialEq)]
pub struct RigidBody {
    pub shape: Shape2D,
    pub mass: f32,
    pub gravity_scale: f32,
    pub linear_velocity: Vec2,
    pub angular_velocity: f32,
    /// Added to [`PhysicsSettings::default_linear_damp`].
    pub linear_damp: f32,
    /// Added to [`PhysicsSettings::default_angular_damp`].
    pub angular_damp: f32,
    /// Combined with the other body's by taking the smaller one (like Godot).
    pub friction: f32,
    /// 0 = no bounce, 1 = perfectly elastic; combined by adding (clamped to 1).
    pub bounce: f32,
    pub lock_rotation: bool,
    /// A frozen body does not move and acts as a static obstacle.
    pub freeze: bool,
    pub can_sleep: bool,
    pub sleeping: bool,
    /// Emit `body_entered` / `body_exited` when touching other bodies.
    pub contact_monitor: bool,
    /// A force applied every step (e.g. a thruster).
    pub constant_force: Vec2,
    pub constant_torque: f32,
    pub collision_layer: u32,
    pub collision_mask: u32,
    pub(crate) force: Vec2,
    pub(crate) torque: f32,
    pub(crate) still_time: f32,
    pub(crate) touching: Vec<NodeId>,
}

impl RigidBody {
    pub fn new(shape: Shape2D) -> Self {
        Self {
            shape,
            mass: 1.0,
            gravity_scale: 1.0,
            linear_velocity: Vec2::ZERO,
            angular_velocity: 0.0,
            linear_damp: 0.0,
            angular_damp: 0.0,
            friction: 1.0,
            bounce: 0.0,
            lock_rotation: false,
            freeze: false,
            can_sleep: true,
            sleeping: false,
            contact_monitor: false,
            constant_force: Vec2::ZERO,
            constant_torque: 0.0,
            collision_layer: 1,
            collision_mask: 1,
            force: Vec2::ZERO,
            torque: 0.0,
            still_time: 0.0,
            touching: Vec::new(),
        }
    }

    /// Bodies touched during the last step (needs `contact_monitor`).
    pub fn colliding_bodies(&self) -> &[NodeId] {
        &self.touching
    }

    /// Moment of inertia of the shape for `mass` (before node scaling).
    fn inertia(&self, scale: Vec2) -> f32 {
        match self.shape {
            Shape2D::Circle { radius } => {
                let r = radius * scale.max_element();
                0.5 * self.mass * r * r
            }
            Shape2D::Rect { size } => {
                let s = size * scale;
                self.mass * (s.x * s.x + s.y * s.y) / 12.0
            }
            // About the node's origin, where the body turns (keep the
            // polygon centered on it for natural spinning).
            Shape2D::Convex(p) => {
                let pts: Vec<Vec2> = p.points().iter().map(|q| *q * scale).collect();
                let (area, centroid, i_c) = crate::geometry::area_centroid_inertia(&pts);
                if area <= 1e-6 {
                    return 0.0;
                }
                self.mass / area * (i_c + area * centroid.length_squared())
            }
        }
    }
}

// ----------------------------------------------------------------------
// Geometry and contacts
// ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Geom {
    Circle(f32),
    /// Half extents of a rectangle.
    Box(Vec2),
    /// A convex polygon, in the body's (unrotated, scaled) space.
    Poly([Vec2; crate::physics::MAX_POLY], u8),
}

/// A collision shape placed in the world.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placed {
    pub geom: Geom,
    pub pos: Vec2,
    pub rot: Mat2,
}

impl Placed {
    fn axes(&self) -> (Vec2, Vec2) {
        (self.rot.x_axis, self.rot.y_axis)
    }

    /// Corners in world space (a box gives its four corners).
    fn world_points(&self) -> Vec<Vec2> {
        let local: Vec<Vec2> = match self.geom {
            Geom::Poly(pts, n) => pts[..n as usize].to_vec(),
            Geom::Box(h) => vec![
                Vec2::new(-h.x, -h.y),
                Vec2::new(h.x, -h.y),
                Vec2::new(h.x, h.y),
                Vec2::new(-h.x, h.y),
            ],
            Geom::Circle(_) => Vec::new(),
        };
        local.into_iter().map(|p| self.pos + self.rot * p).collect()
    }

    pub(crate) fn aabb(&self) -> (Vec2, Vec2) {
        let ext = match self.geom {
            Geom::Circle(r) => Vec2::splat(r),
            Geom::Poly(..) => {
                let pts = self.world_points();
                let (lo, hi) = pts.iter().fold((Vec2::MAX, Vec2::MIN), |(lo, hi), p| {
                    (lo.min(*p), hi.max(*p))
                });
                return (lo, hi);
            }
            Geom::Box(h) => {
                let (u, v) = self.axes();
                Vec2::new(
                    h.x * u.x.abs() + h.y * v.x.abs(),
                    h.x * u.y.abs() + h.y * v.y.abs(),
                )
            }
        };
        (self.pos - ext, self.pos + ext)
    }
}

/// One contact point: `normal` points from shape A to shape B.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ContactPoint {
    pub point: Vec2,
    pub normal: Vec2,
    pub depth: f32,
    /// Identifies the point between steps (for warm starting).
    pub feature: u32,
}

fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

fn cross_sv(w: f32, r: Vec2) -> Vec2 {
    Vec2::new(-w * r.y, w * r.x)
}

pub(crate) fn collide(a: &Placed, b: &Placed) -> Vec<ContactPoint> {
    match (a.geom, b.geom) {
        (Geom::Circle(ra), Geom::Circle(rb)) => {
            let d = b.pos - a.pos;
            let dist2 = d.length_squared();
            if dist2 >= (ra + rb) * (ra + rb) {
                return vec![];
            }
            let dist = dist2.sqrt();
            let n = if dist > 1e-6 { d / dist } else { Vec2::Y };
            vec![ContactPoint {
                point: a.pos + n * (ra - (ra + rb - dist) * 0.5),
                normal: n,
                depth: ra + rb - dist,
                feature: 0,
            }]
        }
        (Geom::Box(h), Geom::Circle(r)) => circle_box(b.pos, r, a, h)
            .map(|mut c| {
                c.normal = -c.normal;
                vec![c]
            })
            .unwrap_or_default(),
        (Geom::Circle(r), Geom::Box(h)) => circle_box(a.pos, r, b, h).into_iter().collect(),
        (Geom::Box(ha), Geom::Box(hb)) => box_box(a, ha, b, hb),
        (Geom::Circle(r), _) => circle_poly(a.pos, r, &b.world_points())
            .into_iter()
            .collect(),
        (_, Geom::Circle(r)) => circle_poly(b.pos, r, &a.world_points())
            .map(|mut c| {
                c.normal = -c.normal;
                vec![c]
            })
            .unwrap_or_default(),
        _ => poly_poly(&a.world_points(), &b.world_points()),
    }
}

/// Outward unit normals of a convex polygon's edges, whatever its winding.
fn outward_normals(pts: &[Vec2]) -> Vec<Vec2> {
    let ccw = crate::geometry::signed_area2(pts) > 0.0;
    (0..pts.len())
        .map(|i| {
            let e = pts[(i + 1) % pts.len()] - pts[i];
            let n = if ccw {
                Vec2::new(e.y, -e.x)
            } else {
                Vec2::new(-e.y, e.x)
            };
            n.normalize_or_zero()
        })
        .collect()
}

/// The edge of `a` that `b` is furthest outside of: (separation, edge).
fn max_separation(a: &[Vec2], na: &[Vec2], b: &[Vec2]) -> (f32, usize) {
    let mut best = (f32::MIN, 0);
    for (i, n) in na.iter().enumerate() {
        let sep = b.iter().map(|v| n.dot(*v - a[i])).fold(f32::MAX, f32::min);
        if sep > best.0 {
            best = (sep, i);
        }
    }
    best
}

/// Convex polygon vs convex polygon (like Box2D's `b2CollidePolygons`): the
/// reference face with the least penetration, the incident edge clipped
/// against its sides. The normal points from A to B.
fn poly_poly(a: &[Vec2], b: &[Vec2]) -> Vec<ContactPoint> {
    if a.len() < 3 || b.len() < 3 {
        return vec![];
    }
    let (na, nb) = (outward_normals(a), outward_normals(b));
    let (sa, ea) = max_separation(a, &na, b);
    if sa > 0.0 {
        return vec![];
    }
    let (sb, eb) = max_separation(b, &nb, a);
    if sb > 0.0 {
        return vec![];
    }
    // Prefer A's faces unless B's are clearly better (stable features).
    let ref_is_a = sb <= 0.98 * sa + 0.001;
    let (rp, rn, re, ip, inn) = if ref_is_a {
        (a, &na, ea, b, &nb)
    } else {
        (b, &nb, eb, a, &na)
    };
    let (v1, v2) = (rp[re], rp[(re + 1) % rp.len()]);
    let n_ref = rn[re];
    let ie = (0..ip.len())
        .min_by(|&i, &j| inn[i].dot(n_ref).total_cmp(&inn[j].dot(n_ref)))
        .expect("at least three edges");
    let mut pts = [(ip[ie], 0u32), (ip[(ie + 1) % ip.len()], 1u32)];
    let t = (v2 - v1).normalize_or_zero();
    for (plane_n, offset) in [(-t, -t.dot(v1)), (t, t.dot(v2))] {
        let d0 = plane_n.dot(pts[0].0) - offset;
        let d1 = plane_n.dot(pts[1].0) - offset;
        if d0 > 0.0 && d1 > 0.0 {
            return vec![];
        }
        if d0 > 0.0 {
            let k = d0 / (d0 - d1);
            pts[0].0 = pts[0].0 + (pts[1].0 - pts[0].0) * k;
        } else if d1 > 0.0 {
            let k = d1 / (d1 - d0);
            pts[1].0 = pts[1].0 + (pts[0].0 - pts[1].0) * k;
        }
    }
    let normal = if ref_is_a { n_ref } else { -n_ref };
    pts.iter()
        .filter_map(|&(p, vertex)| {
            let sep = n_ref.dot(p - v1);
            (sep <= 0.0).then(|| ContactPoint {
                point: p - n_ref * (sep * 0.5),
                normal,
                depth: -sep,
                feature: u32::from(ref_is_a) << 12
                    | (re as u32) << 8
                    | (ie as u32) << 4
                    | vertex
                    | 1 << 15,
            })
        })
        .collect()
}

/// Circle vs convex polygon; the normal points from the circle to the polygon.
fn circle_poly(center: Vec2, r: f32, pts: &[Vec2]) -> Option<ContactPoint> {
    if pts.len() < 3 {
        return None;
    }
    let normals = outward_normals(pts);
    let (mut best_sep, mut best_edge) = (f32::MIN, 0);
    for (i, n) in normals.iter().enumerate() {
        let sep = n.dot(center - pts[i]);
        if sep > r {
            return None;
        }
        if sep > best_sep {
            best_sep = sep;
            best_edge = i;
        }
    }
    if best_sep <= 0.0 {
        // The center is inside: push out through the nearest face.
        let n = normals[best_edge];
        return Some(ContactPoint {
            point: center - n * r,
            normal: -n,
            depth: r - best_sep,
            feature: 1 << 15 | best_edge as u32,
        });
    }
    // Closest point on the boundary.
    let (mut best, mut best_d2, mut feature) = (center, f32::MAX, 0u32);
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        let e = b - a;
        let t = ((center - a).dot(e) / e.length_squared().max(1e-12)).clamp(0.0, 1.0);
        let q = a + e * t;
        let d2 = q.distance_squared(center);
        if d2 < best_d2 {
            (best, best_d2, feature) = (q, d2, i as u32);
        }
    }
    let dist = best_d2.sqrt();
    if dist >= r || dist < 1e-9 {
        return None;
    }
    let n = (best - center) / dist;
    Some(ContactPoint {
        point: center + n * (r - (r - dist) * 0.5),
        normal: n,
        depth: r - dist,
        feature: 1 << 15 | 1 << 14 | feature,
    })
}

/// Circle vs rotated box; the normal points from the circle to the box.
fn circle_box(center: Vec2, r: f32, b: &Placed, h: Vec2) -> Option<ContactPoint> {
    let local = b.rot.transpose() * (center - b.pos);
    let clamped = local.clamp(-h, h);
    let (normal_local, depth, closest) = if clamped != local {
        let diff = local - clamped;
        let dist = diff.length();
        if dist >= r {
            return None;
        }
        (diff / dist, r - dist, clamped)
    } else {
        // Center inside the box: push out through the nearest face.
        let dx = h.x - local.x.abs();
        let dy = h.y - local.y.abs();
        if dx < dy {
            let s = local.x.signum();
            (Vec2::new(s, 0.0), dx + r, Vec2::new(s * h.x, local.y))
        } else {
            let s = local.y.signum();
            (Vec2::new(0.0, s), dy + r, Vec2::new(local.x, s * h.y))
        }
    };
    // `normal_local` points from the box toward the circle.
    Some(ContactPoint {
        point: b.pos + b.rot * closest,
        normal: -(b.rot * normal_local),
        depth,
        feature: 0,
    })
}

/// Rotated box vs rotated box: separating axis test, then clipping the
/// incident edge against the reference face (up to two points).
fn box_box(a: &Placed, ha: Vec2, b: &Placed, hb: Vec2) -> Vec<ContactPoint> {
    let d = b.pos - a.pos;
    let (ua, va) = a.axes();
    let (ub, vb) = b.axes();
    let radius =
        |axis: Vec2, u: Vec2, v: Vec2, h: Vec2| h.x * u.dot(axis).abs() + h.y * v.dot(axis).abs();
    // (separation, axis, reference is A, face index on the reference box)
    let mut best: Option<(f32, Vec2, bool, u32)> = None;
    for (i, axis, is_a) in [
        (0u32, ua, true),
        (1, va, true),
        (0, ub, false),
        (1, vb, false),
    ] {
        let sep = d.dot(axis).abs() - radius(axis, ua, va, ha) - radius(axis, ub, vb, hb);
        if sep > 0.0 {
            return vec![];
        }
        // Prefer A's faces and the earlier axes unless clearly worse (stable features).
        let better = match best {
            None => true,
            Some((s, ..)) => sep > 0.95 * s + 0.01,
        };
        if better {
            best = Some((sep, axis, is_a, i));
        }
    }
    let Some((_, axis, ref_is_a, axis_index)) = best else {
        return vec![];
    };
    // Normal from A to B.
    let n = if d.dot(axis) >= 0.0 { axis } else { -axis };
    let (rf, rh, inc, ih, ref_n) = if ref_is_a {
        (a, ha, b, hb, n)
    } else {
        (b, hb, a, ha, -n)
    };
    let (ru, rv) = rf.axes();
    // Reference face: half extent along the normal and along the face.
    let (h_n, side, h_side) = if axis_index == 0 {
        (rh.x, rv, rh.y)
    } else {
        (rh.y, ru, rh.x)
    };
    let face_center = rf.pos + ref_n * h_n;
    // Incident face: the one facing most against the reference normal.
    let (iu, iv) = inc.axes();
    let candidates = [
        (iu, ih.x, iv, ih.y),
        (-iu, ih.x, iv, ih.y),
        (iv, ih.y, iu, ih.x),
        (-iv, ih.y, iu, ih.x),
    ];
    let (inc_face, (fn_, fh, ft, fth)) = candidates
        .into_iter()
        .enumerate()
        .min_by(|(_, x), (_, y)| x.0.dot(ref_n).total_cmp(&y.0.dot(ref_n)))
        .expect("four faces");
    let c = inc.pos + fn_ * fh;
    let mut pts = [(c - ft * fth, 0u32), (c + ft * fth, 1u32)];
    // Clip against the two side planes of the reference face.
    for sign in [1.0f32, -1.0] {
        let plane_n = side * sign;
        let offset = plane_n.dot(face_center) + h_side;
        let d0 = plane_n.dot(pts[0].0) - offset;
        let d1 = plane_n.dot(pts[1].0) - offset;
        if d0 > 0.0 && d1 > 0.0 {
            return vec![];
        }
        if d0 > 0.0 {
            let t = d0 / (d0 - d1);
            pts[0] = (pts[0].0 + (pts[1].0 - pts[0].0) * t, pts[0].1);
        } else if d1 > 0.0 {
            let t = d1 / (d1 - d0);
            pts[1] = (pts[1].0 + (pts[0].0 - pts[1].0) * t, pts[1].1);
        }
    }
    let ref_face =
        axis_index * 2 + u32::from(ref_n.dot(if axis_index == 0 { ru } else { rv }) < 0.0);
    pts.iter()
        .filter_map(|&(p, vertex)| {
            let sep = ref_n.dot(p - face_center);
            (sep <= 0.0).then(|| ContactPoint {
                // Halfway between the two surfaces.
                point: p - ref_n * (sep * 0.5),
                normal: n,
                depth: -sep,
                feature: u32::from(ref_is_a) << 8 | ref_face << 5 | (inc_face as u32) << 2 | vertex,
            })
        })
        .collect()
}

// ----------------------------------------------------------------------
// The solver
// ----------------------------------------------------------------------

/// Identifies a collider: a node plus an index (a tilemap has many).
type ColliderKey = (NodeId, u32);

struct SimBody {
    key: ColliderKey,
    /// Index into the rigid body list, or `None` for static/kinematic colliders.
    rigid: Option<usize>,
    placed: Placed,
    angle: f32,
    v: Vec2,
    w: f32,
    /// Speed at the start of the step (before gravity), used to wake others.
    speed: f32,
    inv_m: f32,
    inv_i: f32,
    friction: f32,
    bounce: f32,
    layer: u32,
    mask: u32,
    awake: bool,
    bias_v: Vec2,
}

struct Contact {
    a: usize,
    b: usize,
    normal: Vec2,
    ra: Vec2,
    rb: Vec2,
    depth: f32,
    feature: u32,
    mass_n: f32,
    mass_t: f32,
    bias: f32,
    bounce: f32,
    friction: f32,
    pn: f32,
    pt: f32,
    pb: f32,
}

fn rotation_of(m: &Affine2) -> f32 {
    m.matrix2.x_axis.y.atan2(m.matrix2.x_axis.x)
}

fn scale_of(m: &Affine2) -> Vec2 {
    Vec2::new(m.matrix2.x_axis.length(), m.matrix2.y_axis.length())
}

fn geom(shape: Shape2D, scale: Vec2) -> Geom {
    match shape {
        Shape2D::Circle { radius } => Geom::Circle(radius * scale.max_element()),
        Shape2D::Rect { size } => Geom::Box(size * scale * 0.5),
        Shape2D::Convex(p) => {
            let mut pts = [Vec2::ZERO; crate::physics::MAX_POLY];
            for (i, q) in p.points().iter().enumerate() {
                pts[i] = *q * scale;
            }
            Geom::Poly(pts, p.points().len() as u8)
        }
    }
}

/// A body's shape in the solver. Characters are not turned.
pub(crate) fn placed(shape: Shape2D, g: &Affine2, is_upright: bool) -> Placed {
    Placed {
        geom: geom(shape, scale_of(g)),
        pos: g.translation,
        rot: match is_upright {
            true => Mat2::IDENTITY,
            false => Mat2::from_angle(rotation_of(g)),
        },
    }
}

impl SceneTree {
    /// The physics settings (gravity, damping, solver).
    pub fn physics_settings(&self) -> &PhysicsSettings {
        &self.physics
    }

    pub fn physics_settings_mut(&mut self) -> &mut PhysicsSettings {
        &mut self.physics
    }

    pub fn rigid_body(&self, id: NodeId) -> Option<&RigidBody> {
        match &self.node(id)?.kind {
            NodeKind::RigidBody2D(b) => Some(b),
            _ => None,
        }
    }

    pub fn rigid_body_mut(&mut self, id: NodeId) -> Option<&mut RigidBody> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::RigidBody2D(b) => Some(b),
            _ => None,
        }
    }

    /// Changes velocity instantly, without turning the body (Godot's
    /// `apply_central_impulse`). Use it for one-time pushes, not every frame.
    pub fn apply_central_impulse(&mut self, id: NodeId, impulse: Vec2) {
        if let Some(b) = self.rigid_body_mut(id) {
            b.linear_velocity += impulse / b.mass.max(1e-6);
            b.sleeping = false;
            b.still_time = 0.0;
        }
    }

    /// An impulse at `offset` from the body's center (in global orientation),
    /// which also makes it spin.
    pub fn apply_impulse(&mut self, id: NodeId, impulse: Vec2, offset: Vec2) {
        let scale = scale_of(&self.global_transform(id));
        if let Some(b) = self.rigid_body_mut(id) {
            b.linear_velocity += impulse / b.mass.max(1e-6);
            if !b.lock_rotation {
                b.angular_velocity += cross(offset, impulse) / b.inertia(scale).max(1e-6);
            }
            b.sleeping = false;
            b.still_time = 0.0;
        }
    }

    pub fn apply_torque_impulse(&mut self, id: NodeId, torque: f32) {
        let scale = scale_of(&self.global_transform(id));
        if let Some(b) = self.rigid_body_mut(id)
            && !b.lock_rotation
        {
            b.angular_velocity += torque / b.inertia(scale).max(1e-6);
            b.sleeping = false;
            b.still_time = 0.0;
        }
    }

    /// A force for the next physics step only (call it every step for a steady push).
    pub fn apply_central_force(&mut self, id: NodeId, force: Vec2) {
        if let Some(b) = self.rigid_body_mut(id) {
            b.force += force;
            b.sleeping = false;
        }
    }

    pub fn apply_torque(&mut self, id: NodeId, torque: f32) {
        if let Some(b) = self.rigid_body_mut(id) {
            b.torque += torque;
            b.sleeping = false;
        }
    }

    /// Simulates every `RigidBody2D` for one physics step.
    pub(crate) fn step_rigid_bodies(&mut self, dt: f32) {
        let settings = self.physics;
        let rigid_ids: Vec<NodeId> = self
            .nodes_of(Tag::RigidBody2D)
            .iter()
            .copied()
            .filter(|&id| {
                self.node(id).is_some_and(|n| {
                    n.is_ready && !n.queued_for_free && matches!(n.kind, NodeKind::RigidBody2D(_))
                })
            })
            .collect();
        if rigid_ids.is_empty() {
            self.rigid_cache.clear();
            return;
        }

        // ---- gather bodies ----
        let mut bodies: Vec<SimBody> = Vec::new();
        for (i, &id) in rigid_ids.iter().enumerate() {
            let g = self.global_transform(id);
            let n = self.node(id).expect("filtered");
            let NodeKind::RigidBody2D(rb) = &n.kind else {
                continue;
            };
            let scale = scale_of(&g);
            let angle = rotation_of(&g);
            let dynamic = !rb.freeze && rb.mass > 0.0;
            bodies.push(SimBody {
                key: (id, 0),
                rigid: Some(i),
                placed: placed(rb.shape, &g, false),
                angle,
                v: if dynamic {
                    rb.linear_velocity
                } else {
                    Vec2::ZERO
                },
                speed: if dynamic && !rb.sleeping {
                    rb.linear_velocity.length()
                } else {
                    0.0
                },
                w: if dynamic { rb.angular_velocity } else { 0.0 },
                inv_m: if dynamic { 1.0 / rb.mass } else { 0.0 },
                inv_i: if dynamic && !rb.lock_rotation {
                    1.0 / rb.inertia(scale).max(1e-6)
                } else {
                    0.0
                },
                friction: rb.friction,
                bounce: rb.bounce,
                layer: rb.collision_layer,
                mask: rb.collision_mask,
                awake: dynamic && !rb.sleeping,
                bias_v: Vec2::ZERO,
            });
        }
        let rigid_count = bodies.len();
        // The joints add bodies that need not be near.
        let joint_ids = self.configure_joints();
        let (solids, mut pairs) = self.find_pairs(&bodies, &joint_ids);
        #[cfg(test)]
        self.check_answer(|| {
            let keys = |solids: &[SimBody], pairs: &[(usize, usize)]| -> Vec<_> {
                let key = |i: usize| match i.checked_sub(bodies.len()) {
                    None => bodies[i].key,
                    Some(j) => solids[j].key,
                };
                pairs.iter().map(|&(i, j)| (key(i), key(j))).collect()
            };
            let (all_solids, all_pairs) = self.find_pairs(&bodies, &joint_ids);
            assert_eq!(keys(&solids, &pairs), keys(&all_solids, &all_pairs));
        });
        bodies.extend(solids);

        // ---- integrate forces ----
        for b in bodies.iter_mut().take(rigid_count) {
            if !b.awake {
                continue;
            }
            let Some(NodeKind::RigidBody2D(rb)) = self.node(b.key.0).map(|n| &n.kind) else {
                continue;
            };
            let accel =
                settings.gravity * rb.gravity_scale + (rb.force + rb.constant_force) * b.inv_m;
            b.v += accel * dt;
            b.w += (rb.torque + rb.constant_torque) * b.inv_i * dt;
            b.v *= (1.0 - dt * (settings.default_linear_damp + rb.linear_damp)).max(0.0);
            b.w *= (1.0 - dt * (settings.default_angular_damp + rb.angular_damp)).max(0.0);
        }

        // ---- joints: set up anchors, wake jointed bodies ----
        let mut index: HashMap<NodeId, usize> = HashMap::new();
        if !joint_ids.is_empty() {
            let own = bodies.iter().enumerate().filter(|(_, b)| b.key.1 == 0);
            index.extend(own.map(|(i, b)| (b.key.0, i)));
        }
        let mut no_collide: HashSet<(usize, usize)> = HashSet::new();
        for &jid in &joint_ids {
            let Some((joint, s)) = self.joint_with_setup(jid) else {
                continue;
            };
            let (ia, ib) = (
                index.get(&s.a).copied(),
                s.b.and_then(|b| index.get(&b).copied()),
            );
            if let (Some(x), Some(y)) = (ia, ib) {
                if joint.disable_collision {
                    no_collide.insert((x.min(y), x.max(y)));
                }
                // A joint keeps its bodies awake together.
                for (p, q) in [(x, y), (y, x)] {
                    if bodies[p].awake
                        && !bodies[q].awake
                        && let Some(r) = bodies[q].rigid
                        && let Some(rb) = self.rigid_body_mut(rigid_ids[r])
                        && !rb.freeze
                    {
                        rb.sleeping = false;
                        rb.still_time = 0.0;
                        bodies[q].awake = true;
                    }
                }
            }
        }

        // ---- find contacts ----
        if !no_collide.is_empty() {
            pairs.retain(|pair| !no_collide.contains(pair));
        }
        let mut contacts: Vec<Contact> = Vec::new();
        let mut touching: Vec<(usize, usize)> = Vec::new();
        let wake_speed = settings.sleep_threshold_linear * 4.0;
        // Pairs where nothing is awake wait; when a moving body hits a
        // sleeping one, that one wakes up and its own contacts are found in
        // the next pass (so it never falls through what it was resting on).
        loop {
            let first_new = touching.len();
            pairs.retain(|&(i, j)| {
                let (a, b) = (&bodies[i], &bodies[j]);
                if !a.awake && !b.awake {
                    return true;
                }
                let points = collide(&a.placed, &b.placed);
                if !points.is_empty() {
                    touching.push((i, j));
                }
                for p in points {
                    contacts.push(Contact {
                        a: i,
                        b: j,
                        normal: p.normal,
                        ra: p.point - a.placed.pos,
                        rb: p.point - b.placed.pos,
                        depth: p.depth,
                        feature: p.feature,
                        mass_n: 0.0,
                        mass_t: 0.0,
                        bias: 0.0,
                        bounce: 0.0,
                        friction: a.friction.min(b.friction).abs(),
                        pn: 0.0,
                        pt: 0.0,
                        pb: 0.0,
                    });
                }
                false
            });
            // Wake sleeping bodies hit by moving ones.
            let mut woke = false;
            let new_pairs: Vec<(usize, usize)> = touching[first_new..].to_vec();
            for (i, j) in new_pairs {
                for (x, y) in [(i, j), (j, i)] {
                    if bodies[x].speed > wake_speed
                        && !bodies[y].awake
                        && let Some(r) = bodies[y].rigid
                        && let Some(rb) = self.rigid_body_mut(rigid_ids[r])
                        && !rb.freeze
                    {
                        rb.sleeping = false;
                        rb.still_time = 0.0;
                        bodies[y].awake = true;
                        woke = true;
                    }
                }
            }
            if !woke {
                break;
            }
        }
        // Sleeping bodies take part as immovable objects.
        let inv = |b: &SimBody| {
            if b.awake {
                (b.inv_m, b.inv_i)
            } else {
                (0.0, 0.0)
            }
        };

        // ---- prepare contacts (warm start from the last step) ----
        let inv_dt = 1.0 / dt;
        let mut new_cache = HashMap::new();
        for c in &mut contacts {
            let (a, b) = (&bodies[c.a], &bodies[c.b]);
            let (ima, iia) = inv(a);
            let (imb, iib) = inv(b);
            let n = c.normal;
            let t = Vec2::new(-n.y, n.x);
            let rna = cross(c.ra, n);
            let rnb = cross(c.rb, n);
            c.mass_n = 1.0 / (ima + imb + iia * rna * rna + iib * rnb * rnb).max(1e-9);
            let rta = cross(c.ra, t);
            let rtb = cross(c.rb, t);
            c.mass_t = 1.0 / (ima + imb + iia * rta * rta + iib * rtb * rtb).max(1e-9);
            c.bias = settings.contact_bias
                * inv_dt
                * (c.depth - settings.contact_max_allowed_penetration).max(0.0);
            let dv = b.v + cross_sv(b.w, c.rb) - a.v - cross_sv(a.w, c.ra);
            let vn = dv.dot(n);
            let e = (a.bounce + b.bounce).clamp(0.0, 1.0);
            // Only bounce off real impacts, not resting contact.
            c.bounce = if vn < -40.0 { e * vn } else { 0.0 };
            let key = (bodies[c.a].key, bodies[c.b].key, c.feature);
            if let Some(&(pn, pt)) = self.rigid_cache.get(&key) {
                c.pn = pn;
                c.pt = pt;
            }
        }
        for c in &contacts {
            let p = c.normal * c.pn + Vec2::new(-c.normal.y, c.normal.x) * c.pt;
            apply(&mut bodies, c.a, c.b, c.ra, c.rb, p, &inv);
        }

        // ---- set up joints (warm started) ----
        // Ends that are not in the simulation (the world, or a body without
        // a shape) become fixed helper bodies at the end of the list.
        let mut solving = Vec::new();
        for &jid in &joint_ids {
            let Some((joint, s)) = self.joint_with_setup(jid) else {
                continue;
            };
            let mut end = |node: Option<NodeId>| -> usize {
                if let Some(i) = node.and_then(|n| index.get(&n).copied()) {
                    return i;
                }
                let g = node.map_or(Affine2::IDENTITY, |n| self.global_transform(n));
                bodies.push(SimBody {
                    key: (node.unwrap_or(jid), u32::MAX),
                    rigid: None,
                    placed: Placed {
                        geom: Geom::Circle(0.0),
                        pos: g.translation,
                        rot: Mat2::from_angle(rotation_of(&g)),
                    },
                    angle: rotation_of(&g),
                    v: Vec2::ZERO,
                    w: 0.0,
                    speed: 0.0,
                    inv_m: 0.0,
                    inv_i: 0.0,
                    friction: 0.0,
                    bounce: 0.0,
                    layer: 0,
                    mask: 0,
                    awake: false,
                    bias_v: Vec2::ZERO,
                });
                bodies.len() - 1
            };
            let ends = crate::joints::Ends {
                a: end(Some(s.a)),
                b: end(s.b),
            };
            if !bodies[ends.a].awake && !bodies[ends.b].awake {
                continue;
            }
            let j = crate::joints::setup(&joint, &s, &mut bodies, &ends, dt);
            solving.push((jid, ends, j));
        }

        // ---- solve velocities ----
        // Contacts of the same pair are next to each other.
        let mut groups: Vec<(usize, usize)> = Vec::new();
        for (k, c) in contacts.iter().enumerate() {
            match groups.last_mut() {
                Some((s, len)) if contacts[*s].a == c.a && contacts[*s].b == c.b => *len += 1,
                _ => groups.push((k, 1)),
            }
            let _ = k;
        }
        for _ in 0..settings.solver_iterations {
            for (_, ends, j) in &mut solving {
                crate::joints::solve(j, &mut bodies, ends);
            }
            for &(first, len) in &groups {
                for c in &mut contacts[first..first + len] {
                    solve_bias(&mut bodies, c, &inv);
                    solve_friction(&mut bodies, c, &inv);
                }
                if len == 2 {
                    let (c1, c2) = contacts.split_at_mut(first + 1);
                    solve_normal_pair(&mut bodies, &mut c1[first], &mut c2[0], &inv);
                } else {
                    for c in &mut contacts[first..first + len] {
                        solve_normal(&mut bodies, c, &inv);
                    }
                }
            }
        }
        for c in &contacts {
            new_cache.insert((bodies[c.a].key, bodies[c.b].key, c.feature), (c.pn, c.pt));
        }
        self.rigid_cache = new_cache;
        for (jid, _, j) in &solving {
            let (p, j_acc) = crate::joints::carried(j);
            if let Some(NodeKind::Joint2D(joint)) = self.node_mut(*jid).map(|n| &mut n.kind)
                && let Some(s) = &mut joint.setup
            {
                s.p = p;
                s.j_acc = j_acc;
            }
        }

        // ---- sleeping: bodies joined by joints sleep together ----
        let mut island: Vec<usize> = (0..bodies.len()).collect();
        fn root(island: &mut [usize], mut i: usize) -> usize {
            while island[i] != i {
                island[i] = island[island[i]];
                i = island[i];
            }
            i
        }
        for (_, ends, _) in &solving {
            if ends.a < rigid_count && ends.b < rigid_count {
                let (x, y) = (root(&mut island, ends.a), root(&mut island, ends.b));
                island[x] = y;
            }
        }
        let mut restless: HashSet<usize> = HashSet::new();
        for (i, b) in bodies.iter().enumerate().take(rigid_count) {
            let slow = b.v.length() < settings.sleep_threshold_linear
                && b.w.abs() < settings.sleep_threshold_angular;
            if b.awake && !slow {
                restless.insert(root(&mut island, i));
            }
        }
        let island_slow: Vec<bool> = (0..rigid_count)
            .map(|i| !restless.contains(&root(&mut island, i)))
            .collect();

        // ---- integrate positions and write back ----
        let mut touching_by: HashMap<usize, Vec<NodeId>> = HashMap::new();
        for &(i, j) in &touching {
            touching_by.entry(i).or_default().push(bodies[j].key.0);
            if j < rigid_count {
                touching_by.entry(j).or_default().push(bodies[i].key.0);
            }
        }
        for (i, b) in bodies.iter().enumerate().take(rigid_count) {
            let id = rigid_ids[b.rigid.expect("rigid")];
            let mut new_global = None;
            if b.awake {
                let pos = b.placed.pos + (b.v + b.bias_v) * dt;
                let angle = b.angle + b.w * dt;
                new_global = Some((pos, angle));
            }
            let mut list = touching_by.remove(&i).unwrap_or_default();
            list.sort();
            list.dedup();
            let Some(rb) = self.rigid_body_mut(id) else {
                continue;
            };
            rb.force = Vec2::ZERO;
            rb.torque = 0.0;
            if b.awake {
                rb.linear_velocity = b.v;
                rb.angular_velocity = b.w;
                if rb.can_sleep && island_slow[i] {
                    rb.still_time += dt;
                    if rb.still_time > settings.time_before_sleep {
                        rb.sleeping = true;
                        rb.linear_velocity = Vec2::ZERO;
                        rb.angular_velocity = 0.0;
                    }
                } else {
                    rb.still_time = 0.0;
                }
            }
            if !b.awake {
                // Asleep: keep the contacts it had (nothing changes while it sleeps).
                continue;
            }
            let monitor = rb.contact_monitor;
            let before = std::mem::take(&mut rb.touching);
            rb.touching = list.clone();
            if monitor {
                let old: HashSet<NodeId> = before.iter().copied().collect();
                let new: HashSet<NodeId> = list.iter().copied().collect();
                for other in &list {
                    if !old.contains(other) {
                        self.emit_signal(id, "body_entered", [Variant::Node(*other)]);
                    }
                }
                for other in &before {
                    if !new.contains(other) {
                        self.emit_signal(id, "body_exited", [Variant::Node(*other)]);
                    }
                }
            }
            if let Some((pos, angle)) = new_global {
                self.set_global_pose(id, pos, angle);
            }
        }
    }

    /// The static, tile map and character colliders that `rigid` may touch or
    /// that joints hold, in tree order, and the pairs whose layers fit and whose
    /// boxes touch, in order. These count the rigid bodies first.
    fn find_pairs(
        &self,
        rigid: &[SimBody],
        joint_ids: &[NodeId],
    ) -> (Vec<SimBody>, Vec<(usize, usize)>) {
        let key = |id: NodeId| self.order.key(id.index);
        let tile_maps = self.nodes_of(Tag::TileMapLayer);
        let maps: Vec<_> = tile_maps
            .iter()
            .filter_map(|&id| match self.active(id)? {
                NodeKind::TileMapLayer(t) if t.collision_enabled => {
                    Some((id, t, self.global_transform(id)))
                }
                _ => None,
            })
            .collect();
        // As they are, with every NaN, so that the pairs are the exact ones.
        let bounds = |b: &SimBody| {
            let (min, max) = b.placed.aabb();
            Bounds { min, max }
        };
        let aabbs: Vec<Bounds> = rigid.iter().map(bounds).collect();
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        let mut near: Vec<(Rank, Found, usize)> = Vec::new();
        let mut tested = 0;
        for (i, a) in rigid.iter().enumerate() {
            let misses = |b: &Bounds| aabbs[i].is_apart(b);
            for (id, map, g) in &maps {
                if a.mask & map.collision_layer != 0 {
                    self.tiles_near((*id, map, g), misses, |found, tile, _| {
                        if !tile.one_way {
                            near.push((self.rank_of(&found), found, i));
                        }
                    });
                }
            }
            self.near(misses, |found| {
                let layer = match self.active(found.collider) {
                    Some(NodeKind::RigidBody2D(_)) => {
                        let order = key(found.collider);
                        let j = rigid.binary_search_by_key(&order, |b| key(b.key.0));
                        let Some(j) = j.ok().filter(|&j| j > i) else {
                            return;
                        };
                        let b = &rigid[j];
                        if a.mask & b.layer != 0 || b.mask & a.layer != 0 {
                            tested += 1;
                            if !aabbs[i].is_apart(&aabbs[j]) {
                                pairs.push((i, j));
                            }
                        }
                        return;
                    }
                    Some(NodeKind::StaticBody2D {
                        collision_layer,
                        one_way: false,
                        ..
                    }) => *collision_layer,
                    Some(NodeKind::CharacterBody2D(c)) => c.collision_layer,
                    _ => return,
                };
                if a.mask & layer != 0 {
                    near.push((self.rank_of(&found), found, i));
                }
            });
        }

        let mut wanted: Vec<(Rank, Found)> = near.iter().map(|n| (n.0, n.1)).collect();
        for &jid in joint_ids {
            let ends = self.joint_with_setup(jid).map(|(_, s)| [Some(s.a), s.b]);
            for collider in ends.into_iter().flatten().flatten() {
                // It may be gone since the joint found it, and its slot used by
                // another node, whose rank it would have.
                if self.node(collider).is_none() || !self.order.is_in_tree(collider.index) {
                    continue;
                }
                let found = Found {
                    collider,
                    polygon: None,
                    piece: 0,
                };
                wanted.push((self.rank_of(&found), found));
            }
        }
        wanted.sort_unstable_by_key(|w| w.0);
        wanted.dedup_by_key(|w| w.0);
        let mut first_pieces = HashMap::new();
        let mut ranks = Vec::with_capacity(wanted.len());
        let mut solids = Vec::with_capacity(wanted.len());
        for (rank, found) in &wanted {
            if let Some(solid) = self.solid(found, &mut first_pieces) {
                ranks.push(*rank);
                solids.push(solid);
            }
        }
        for (rank, _, i) in &near {
            if let Ok(j) = ranks.binary_search(rank) {
                tested += 1;
                if !aabbs[*i].is_apart(&bounds(&solids[j])) {
                    pairs.push((*i, rigid.len() + j));
                }
            }
        }
        self.totals.add_pairs(tested);
        pairs.sort_unstable();
        (solids, pairs)
    }

    /// What a node is, if it takes part in the physics.
    pub(crate) fn active(&self, id: NodeId) -> Option<&NodeKind> {
        let n = self.node(id)?;
        (n.is_ready && !n.queued_for_free).then_some(&n.kind)
    }

    /// A collider that no rigid body can move, if there is one at `found`.
    /// `first_pieces` tells the number of each polygon's first piece among all
    /// pieces of its body; this fills it in.
    fn solid(&self, found: &Found, first_pieces: &mut HashMap<NodeId, u32>) -> Option<SimBody> {
        let id = found.collider;
        // A moving static body (a platform on a path) carries what lies on it.
        let mut v = self.body_velocity(id);
        let mut number = found.piece;
        let (placed, layer) = match self.active(id)? {
            NodeKind::StaticBody2D {
                shape,
                collision_layer,
                one_way: false,
            } => {
                let placed = if let Some(polygon) = found.polygon {
                    // CollisionPolygon2D children, already in world space.
                    let WorldShape::Poly { pts, n } = self.polygon_piece(polygon, found.piece)?
                    else {
                        return None;
                    };
                    if !first_pieces.contains_key(&polygon) {
                        let mut first = 1;
                        for &c in self.node(id)?.children() {
                            if let Some(p) = self.enabled_polygon(c) {
                                first_pieces.insert(c, first);
                                first += p.pieces().len() as u32;
                            }
                        }
                    }
                    number += first_pieces[&polygon];
                    Placed {
                        geom: Geom::Poly(pts, n),
                        pos: Vec2::ZERO,
                        rot: Mat2::IDENTITY,
                    }
                } else if shape.is_empty() {
                    return None;
                } else {
                    placed(*shape, &self.global_transform(id), false)
                };
                (placed, *collision_layer)
            }
            NodeKind::CharacterBody2D(c) => {
                v = c.velocity;
                let placed = placed(c.shape, &self.global_transform(id), true);
                (placed, c.collision_layer)
            }
            NodeKind::TileMapLayer(t) if t.collision_enabled => {
                let c = t.colliders().get(found.piece as usize)?;
                if c.one_way {
                    return None;
                }
                let g = self.global_transform(id);
                let (p0, p1) = (g.transform_point2(c.min), g.transform_point2(c.max));
                let (min, max) = (p0.min(p1), p0.max(p1));
                let placed = Placed {
                    geom: Geom::Box((max - min) * 0.5),
                    pos: (min + max) * 0.5,
                    rot: Mat2::IDENTITY,
                };
                (placed, t.collision_layer)
            }
            _ => return None,
        };
        Some(SimBody {
            key: (id, number),
            rigid: None,
            placed,
            angle: 0.0,
            v,
            w: 0.0,
            speed: v.length(),
            inv_m: 0.0,
            inv_i: 0.0,
            friction: 1.0,
            bounce: 0.0,
            layer,
            mask: 0,
            // Moving colliders wake the sleeping bodies they touch.
            awake: v != Vec2::ZERO,
            bias_v: Vec2::ZERO,
        })
    }

    /// Moves a node so that its global position and rotation become the given ones.
    fn set_global_pose(&mut self, id: NodeId, pos: Vec2, angle: f32) {
        let parent = self.node(id).and_then(|n| n.parent);
        let pg = parent.map_or(Affine2::IDENTITY, |p| self.global_transform(p));
        let local_pos = pg.inverse().transform_point2(pos);
        let local_angle = angle - rotation_of(&pg);
        if let Some(n) = self.node_mut(id) {
            n.transform.position = local_pos;
            n.transform.rotation = local_angle;
        }
    }
}

fn rel_velocity(bodies: &[SimBody], c: &Contact) -> Vec2 {
    let (a, b) = (&bodies[c.a], &bodies[c.b]);
    b.v + cross_sv(b.w, c.rb) - a.v - cross_sv(a.w, c.ra)
}

/// Split impulse: pushes overlapping bodies apart through "bias" velocities
/// that only move positions, so no energy is added. The correction moves the
/// centers only: turning bodies here would slide stacked boxes sideways a
/// little every step (resting contacts are kept level by the block solver).
fn solve_bias(bodies: &mut [SimBody], c: &mut Contact, inv: &impl Fn(&SimBody) -> (f32, f32)) {
    let n = c.normal;
    let (a, b) = (&bodies[c.a], &bodies[c.b]);
    let rel = (b.bias_v - a.bias_v).dot(n);
    let (ima, _) = inv(a);
    let (imb, _) = inv(b);
    if ima + imb <= 0.0 {
        return;
    }
    let old = c.pb;
    c.pb = (old + (c.bias - rel) / (ima + imb)).max(0.0);
    let p = n * (c.pb - old);
    bodies[c.a].bias_v -= p * ima;
    bodies[c.b].bias_v += p * imb;
}

fn solve_friction(bodies: &mut [SimBody], c: &mut Contact, inv: &impl Fn(&SimBody) -> (f32, f32)) {
    let t = Vec2::new(-c.normal.y, c.normal.x);
    let jt = -rel_velocity(bodies, c).dot(t) * c.mass_t;
    let max_t = c.friction * c.pn;
    let old = c.pt;
    c.pt = (old + jt).clamp(-max_t, max_t);
    apply(bodies, c.a, c.b, c.ra, c.rb, t * (c.pt - old), inv);
}

fn solve_normal(bodies: &mut [SimBody], c: &mut Contact, inv: &impl Fn(&SimBody) -> (f32, f32)) {
    let jn = -(c.bounce + rel_velocity(bodies, c).dot(c.normal)) * c.mass_n;
    let old = c.pn;
    c.pn = (old + jn).max(0.0);
    apply(bodies, c.a, c.b, c.ra, c.rb, c.normal * (c.pn - old), inv);
}

/// Solves the two points of a face contact together (Box2D's block solver),
/// so neither corner is favoured and resting boxes do not start to turn.
fn solve_normal_pair(
    bodies: &mut [SimBody],
    c1: &mut Contact,
    c2: &mut Contact,
    inv: &impl Fn(&SimBody) -> (f32, f32),
) {
    let n = c1.normal;
    let (ima, iia) = inv(&bodies[c1.a]);
    let (imb, iib) = inv(&bodies[c1.b]);
    let (rn1a, rn1b) = (cross(c1.ra, n), cross(c1.rb, n));
    let (rn2a, rn2b) = (cross(c2.ra, n), cross(c2.rb, n));
    let k11 = ima + imb + iia * rn1a * rn1a + iib * rn1b * rn1b;
    let k22 = ima + imb + iia * rn2a * rn2a + iib * rn2b * rn2b;
    let k12 = ima + imb + iia * rn1a * rn2a + iib * rn1b * rn2b;
    let det = k11 * k22 - k12 * k12;
    if k11 * k11 >= 1000.0 * det || det.abs() < 1e-12 {
        // Badly conditioned (points almost on top of each other): one at a time.
        solve_normal(bodies, c1, inv);
        solve_normal(bodies, c2, inv);
        return;
    }
    let a = Vec2::new(c1.pn, c2.pn);
    let vn = Vec2::new(
        rel_velocity(bodies, c1).dot(n) + c1.bounce,
        rel_velocity(bodies, c2).dot(n) + c2.bounce,
    );
    // b = vn - K * a
    let b = vn - Vec2::new(k11 * a.x + k12 * a.y, k12 * a.x + k22 * a.y);
    let solve = |x: Vec2| {
        // Velocities after applying x: K * x + b
        Vec2::new(k11 * x.x + k12 * x.y + b.x, k12 * x.x + k22 * x.y + b.y)
    };
    let candidates = [
        // Both points pushing.
        Vec2::new(
            -(k22 * b.x - k12 * b.y) / det,
            -(-k12 * b.x + k11 * b.y) / det,
        ),
        // Only the first.
        Vec2::new(-b.x / k11, 0.0),
        // Only the second.
        Vec2::new(0.0, -b.y / k22),
        // Neither.
        Vec2::ZERO,
    ];
    let x = candidates.into_iter().find(|&x| {
        let v = solve(x);
        x.x >= 0.0 && x.y >= 0.0 && (x.x > 0.0 || v.x >= -1e-4) && (x.y > 0.0 || v.y >= -1e-4)
    });
    let Some(x) = x else {
        solve_normal(bodies, c1, inv);
        solve_normal(bodies, c2, inv);
        return;
    };
    let d = x - a;
    let (p1, p2) = (n * d.x, n * d.y);
    bodies[c1.a].v -= (p1 + p2) * ima;
    bodies[c1.a].w -= (cross(c1.ra, p1) + cross(c2.ra, p2)) * iia;
    bodies[c1.b].v += (p1 + p2) * imb;
    bodies[c1.b].w += (cross(c1.rb, p1) + cross(c2.rb, p2)) * iib;
    c1.pn = x.x;
    c2.pn = x.y;
}

impl crate::joints::JointBody for SimBody {
    fn pos(&self) -> Vec2 {
        self.placed.pos
    }
    fn rot(&self) -> Mat2 {
        self.placed.rot
    }
    fn vel(&self) -> (Vec2, f32) {
        (self.v, self.w)
    }
    /// Sleeping and fixed bodies don't move.
    fn inv(&self) -> (f32, f32) {
        if self.awake {
            (self.inv_m, self.inv_i)
        } else {
            (0.0, 0.0)
        }
    }
    fn add(&mut self, dv: Vec2, dw: f32) {
        self.v += dv;
        self.w += dw;
    }
}

impl SceneTree {
    /// Finds every joint and fixes its anchors the first time it can.
    fn configure_joints(&mut self) -> Vec<NodeId> {
        let ids: Vec<NodeId> = self
            .nodes_of(Tag::Joint2D)
            .iter()
            .copied()
            .filter(|&id| {
                self.node(id).is_some_and(|n| {
                    n.is_ready && !n.queued_for_free && matches!(n.kind, NodeKind::Joint2D(_))
                })
            })
            .collect();
        for &id in &ids {
            let Some(NodeKind::Joint2D(joint)) = self.node(id).map(|n| &n.kind) else {
                continue;
            };
            let find = |path: &str| {
                (!path.is_empty())
                    .then(|| self.get_node_from(id, path))
                    .flatten()
                    .filter(|&n| {
                        matches!(
                            self.node(n).map(|n| &n.kind),
                            Some(
                                NodeKind::RigidBody2D(_)
                                    | NodeKind::StaticBody2D { .. }
                                    | NodeKind::CharacterBody2D(_)
                            )
                        )
                    })
            };
            let (mut a, mut b) = (find(&joint.node_a), find(&joint.node_b));
            if a.is_none() {
                std::mem::swap(&mut a, &mut b);
            }
            let Some(a) = a else {
                continue;
            };
            // Set up once, or again if the bodies changed.
            if joint.setup.as_ref().is_some_and(|s| s.a == a && s.b == b) {
                continue;
            }
            let kind = joint.kind;
            let g = self.global_transform(id);
            let pose = |n: NodeId| {
                let t = self.global_transform(n);
                (t.translation, rotation_of(&t))
            };
            let local = |n: Option<NodeId>, world: Vec2| match n {
                Some(n) => {
                    let (p, angle) = pose(n);
                    Mat2::from_angle(-angle) * (world - p)
                }
                None => world,
            };
            let origin = g.translation;
            let (anchor_a, anchor_b, groove, rest_length) = match kind {
                crate::JointKind::Pin { .. } => (
                    local(Some(a), origin),
                    local(b, origin),
                    (Vec2::ZERO, Vec2::ZERO),
                    0.0,
                ),
                crate::JointKind::DampedSpring {
                    length,
                    rest_length,
                    ..
                } => {
                    let end = g.transform_point2(Vec2::new(0.0, length));
                    let rest = if rest_length != 0.0 {
                        rest_length
                    } else {
                        origin.distance(end)
                    };
                    (
                        local(Some(a), origin),
                        local(b, end),
                        (Vec2::ZERO, Vec2::ZERO),
                        rest,
                    )
                }
                crate::JointKind::Groove {
                    length,
                    initial_offset,
                } => {
                    let g2 = g.transform_point2(Vec2::new(0.0, length));
                    let anchor = g.transform_point2(Vec2::new(0.0, initial_offset));
                    (
                        Vec2::ZERO,
                        local(b, anchor),
                        (local(Some(a), origin), local(Some(a), g2)),
                        0.0,
                    )
                }
            };
            let initial_angle = b.map_or(0.0, |b| {
                let d = pose(b).0 - pose(a).0;
                d.y.atan2(d.x)
            });
            let setup = crate::joints::JointSetup {
                a,
                b,
                anchor_a,
                anchor_b,
                groove,
                rest_length,
                initial_angle,
                p: Vec2::ZERO,
                j_acc: 0.0,
            };
            if let Some(NodeKind::Joint2D(joint)) = self.node_mut(id).map(|n| &mut n.kind) {
                joint.setup = Some(setup);
            }
        }
        ids
    }

    fn joint_with_setup(&self, id: NodeId) -> Option<(crate::Joint, crate::joints::JointSetup)> {
        match self.node(id).map(|n| &n.kind) {
            Some(NodeKind::Joint2D(j)) => Some(((**j).clone(), j.setup.clone()?)),
            _ => None,
        }
    }

    pub fn joint(&self, id: NodeId) -> Option<&crate::Joint> {
        match &self.node(id)?.kind {
            NodeKind::Joint2D(j) => Some(j),
            _ => None,
        }
    }

    pub fn joint_mut(&mut self, id: NodeId) -> Option<&mut crate::Joint> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::Joint2D(j) => Some(j),
            _ => None,
        }
    }
}

fn apply(
    bodies: &mut [SimBody],
    a: usize,
    b: usize,
    ra: Vec2,
    rb: Vec2,
    p: Vec2,
    inv: &impl Fn(&SimBody) -> (f32, f32),
) {
    let (ima, iia) = inv(&bodies[a]);
    let (imb, iib) = inv(&bodies[b]);
    bodies[a].v -= p * ima;
    bodies[a].w -= cross(ra, p) * iia;
    bodies[b].v += p * imb;
    bodies[b].w += cross(rb, p) * iib;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(pos: Vec2, half: Vec2, angle: f32) -> Placed {
        Placed {
            geom: Geom::Box(half),
            pos,
            rot: Mat2::from_angle(angle),
        }
    }

    #[test]
    fn box_resting_on_box_has_two_contacts() {
        let ground = boxed(Vec2::new(0.0, 100.0), Vec2::new(200.0, 10.0), 0.0);
        let crate_ = boxed(Vec2::new(30.0, 81.0), Vec2::new(10.0, 10.0), 0.0); // 1 px into the ground
        let cs = collide(&ground, &crate_);
        assert_eq!(cs.len(), 2, "{cs:?}");
        for c in &cs {
            assert!(
                (c.normal - Vec2::new(0.0, -1.0)).length() < 1e-5,
                "ground -> crate is up"
            );
            assert!((c.depth - 1.0).abs() < 1e-4);
            assert!((c.point.y - 90.5).abs() < 1e-4, "{c:?}");
        }
        let xs: Vec<f32> = cs.iter().map(|c| c.point.x).collect();
        assert!(xs.contains(&20.0) && xs.contains(&40.0), "{xs:?}");
        // Swapping the order flips the normal.
        let cs = collide(&crate_, &ground);
        assert!(cs.iter().all(|c| c.normal.y > 0.99));
    }

    #[test]
    fn tilted_box_touches_with_one_corner() {
        let ground = boxed(Vec2::new(0.0, 100.0), Vec2::new(200.0, 10.0), 0.0);
        let half = Vec2::splat(10.0);
        let corner = half.length(); // 45 degrees: the corner points down
        let tilted = boxed(
            Vec2::new(0.0, 90.0 - corner + 2.0),
            half,
            std::f32::consts::FRAC_PI_4,
        );
        let cs = collide(&ground, &tilted);
        assert_eq!(cs.len(), 1, "{cs:?}");
        assert!((cs[0].depth - 2.0).abs() < 1e-3);
        assert!(cs[0].point.x.abs() < 1e-3);
        let apart = boxed(
            Vec2::new(0.0, 90.0 - corner - 2.0),
            half,
            std::f32::consts::FRAC_PI_4,
        );
        assert!(collide(&ground, &apart).is_empty());
    }

    #[test]
    fn circles_against_circles_and_boxes() {
        let a = Placed {
            geom: Geom::Circle(10.0),
            pos: Vec2::ZERO,
            rot: Mat2::IDENTITY,
        };
        let b = Placed {
            pos: Vec2::new(15.0, 0.0),
            ..a
        };
        let c = collide(&a, &b);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].normal, Vec2::X);
        assert!((c[0].depth - 5.0).abs() < 1e-5);
        // A ball sitting on a rotated ramp is pushed along the ramp's normal.
        let ramp = boxed(Vec2::ZERO, Vec2::new(100.0, 5.0), 0.3);
        let up = Mat2::from_angle(0.3) * Vec2::new(0.0, -1.0);
        let ball = Placed {
            geom: Geom::Circle(10.0),
            pos: up * 14.0,
            rot: Mat2::IDENTITY,
        };
        let c = collide(&ramp, &ball);
        assert_eq!(c.len(), 1);
        assert!((c[0].normal - up).length() < 1e-4);
        assert!((c[0].depth - 1.0).abs() < 1e-3);
        let c = collide(&ball, &ramp);
        assert!((c[0].normal + up).length() < 1e-4);
    }

    /// The solver finds what it knew of a contact in the last step by the number
    /// of its piece.
    #[test]
    fn pieces_are_numbered_over_the_polygons_that_count() {
        use crate::Node;
        // A bowl: not convex, so it is made of several pieces.
        let bowl = [
            (-60, 0),
            (-60, 40),
            (60, 40),
            (60, 0),
            (40, 0),
            (40, 20),
            (-40, 20),
            (-40, 0),
        ];
        let bowl = |x: f32| {
            bowl.map(|(px, y)| Vec2::new(px as f32 + x, y as f32))
                .to_vec()
        };
        let polygon = |x: f32| Node::collision_polygon("Polygon", bowl(x));
        let mut off = polygon(0.0);
        if let NodeKind::CollisionPolygon2D(p) = &mut off.kind {
            p.disabled = true;
        }
        let NodeKind::CollisionPolygon2D(p) = polygon(0.0).kind else {
            unreachable!()
        };
        let count = p.pieces().len() as u32;
        assert!(count > 1);
        let mut tree = SceneTree::new();
        let root = tree.root();
        let mut ground = Node::static_body("Ground", Shape2D::EMPTY);
        for child in [off, polygon(-200.0), Node::node2d("Other"), polygon(200.0)] {
            ground = ground.with_child(child);
        }
        let ground = tree.add_child(root, ground);
        for x in [-200.0, 200.0] {
            let ball = Node::rigid_body("Ball", Shape2D::Circle { radius: 8.0 });
            tree.add_child(root, ball.with_position(Vec2::new(x, 13.0)));
        }
        tree.physics_step(1.0 / 60.0);
        let mut numbers: Vec<u32> = tree
            .rigid_cache
            .keys()
            .map(|k| k.1)
            .map(|(id, n)| {
                assert_eq!(id, ground);
                n
            })
            .collect();
        numbers.sort_unstable();
        // The ball lies on the same piece of both.
        let [first, second] = numbers[..] else {
            panic!("{numbers:?}")
        };
        assert!((1..=count).contains(&first), "{numbers:?}");
        assert_eq!(second, first + count, "{numbers:?}");
    }
}

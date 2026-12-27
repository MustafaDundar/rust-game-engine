//! `RigidBody3D`: bodies that fall, tumble, roll and push each other, like
//! Godot's.

use std::collections::HashMap;

use glam::{Affine3, Mat3, Quat, Vec3};

use crate::collide_3d::{Contact3D, contacts};
use crate::lists::Tag;
use crate::shapes_3d::WorldShape3D;
use crate::space_3d::Solid3D;
use crate::{NodeId, NodeKind, SceneTree, Shape3D, Transform3D, Variant};

/// Settings for all 3D bodies (Godot's `physics/3d/*` project settings).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysicsSettings3D {
    /// In m/s², times the `gravity_scale` of a body.
    pub gravity: Vec3,
    /// Added to every body's own `linear_damp`.
    pub default_linear_damp: f32,
    /// Added to every body's own `angular_damp`.
    pub default_angular_damp: f32,
    pub solver_iterations: u32,
    /// How quickly overlaps are pushed apart (0..1).
    pub contact_bias: f32,
    /// Overlap in meters that stays.
    pub contact_max_allowed_penetration: f32,
    /// Speed (m/s) under which a body may fall asleep.
    pub sleep_threshold_linear: f32,
    /// Turning speed (rad/s) under which a body may fall asleep.
    pub sleep_threshold_angular: f32,
    /// Seconds a body must stay slow before it sleeps.
    pub time_before_sleep: f32,
}

impl Default for PhysicsSettings3D {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.8, 0.0),
            default_linear_damp: 0.1,
            default_angular_damp: 0.1,
            solver_iterations: 16,
            contact_bias: 0.8,
            contact_max_allowed_penetration: 0.01,
            sleep_threshold_linear: 0.1,
            sleep_threshold_angular: 0.139_626_34,
            time_before_sleep: 0.5,
        }
    }
}

/// Settings of a [`NodeKind::StaticBody3D`]: a floor, a wall. One that a script
/// or an animation moves carries characters along and pushes what is in its way.
#[derive(Clone, Debug, PartialEq)]
pub struct StaticBody3D {
    pub shape: Shape3D,
    /// Of two bodies that touch, the smaller one counts.
    pub friction: f32,
    /// 0: no bounce, 1: as high as before. Of two bodies the sum counts, up to 1.
    pub bounce: f32,
    /// Layers this body is on (bit mask).
    pub collision_layer: u32,
    /// Layers of the bodies that this one touches (bit mask).
    pub collision_mask: u32,
}

impl StaticBody3D {
    pub fn new(shape: Shape3D) -> Self {
        Self {
            shape,
            friction: 1.0,
            bounce: 0.0,
            collision_layer: 1,
            collision_mask: 1,
        }
    }
}

impl Default for StaticBody3D {
    fn default() -> Self {
        Self::new(Shape3D::default())
    }
}

/// Settings and state of a [`NodeKind::RigidBody3D`].
///
/// Physics moves and turns the node. Push it with
/// [`SceneTree::apply_central_impulse_3d`] and its relatives in place of moving
/// it.
#[derive(Clone, Debug, PartialEq)]
pub struct RigidBody3D {
    /// One that is a [`ShapeKind3D::WorldBoundary`](crate::ShapeKind3D) does not
    /// move.
    pub shape: Shape3D,
    /// In kg. A body without mass does not move.
    pub mass: f32,
    pub gravity_scale: f32,
    /// In m/s.
    pub linear_velocity: Vec3,
    /// The axis it turns around, times rad/s.
    pub angular_velocity: Vec3,
    /// Added to [`PhysicsSettings3D::default_linear_damp`].
    pub linear_damp: f32,
    /// Added to [`PhysicsSettings3D::default_angular_damp`].
    pub angular_damp: f32,
    /// Of two bodies that touch, the smaller one counts.
    pub friction: f32,
    /// 0: no bounce, 1: as high as before. Of two bodies the sum counts, up to 1.
    pub bounce: f32,
    pub lock_rotation: bool,
    /// Does not move, like a static body.
    pub freeze: bool,
    pub can_sleep: bool,
    /// Lies still until something touches or pushes it.
    pub sleeping: bool,
    /// Emit `body_entered` and `body_exited` when touching other bodies.
    pub contact_monitor: bool,
    /// A force on it in every step, such as that of an engine.
    pub constant_force: Vec3,
    pub constant_torque: Vec3,
    /// Layers this body is on (bit mask).
    pub collision_layer: u32,
    /// Layers of the bodies that this one touches (bit mask).
    pub collision_mask: u32,
    /// For the next step only.
    pub(crate) force: Vec3,
    pub(crate) torque: Vec3,
    pub(crate) still_time: f32,
    pub(crate) touching: Vec<NodeId>,
    /// Whether the signals know about `touching`.
    pub(crate) monitored: bool,
}

impl RigidBody3D {
    pub fn new(shape: Shape3D) -> Self {
        Self {
            shape,
            mass: 1.0,
            gravity_scale: 1.0,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            linear_damp: 0.0,
            angular_damp: 0.0,
            friction: 1.0,
            bounce: 0.0,
            lock_rotation: false,
            freeze: false,
            can_sleep: true,
            sleeping: false,
            contact_monitor: false,
            constant_force: Vec3::ZERO,
            constant_torque: Vec3::ZERO,
            collision_layer: 1,
            collision_mask: 1,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
            still_time: 0.0,
            touching: Vec::new(),
            monitored: false,
        }
    }

    /// Bodies touched during the last step (needs `contact_monitor`).
    pub fn colliding_bodies(&self) -> &[NodeId] {
        &self.touching
    }
}

impl Default for RigidBody3D {
    fn default() -> Self {
        Self::new(Shape3D::default())
    }
}

/// What is kept from one step to the next.
#[derive(Default)]
pub(crate) struct Kept3D {
    impulses: HashMap<(NodeId, NodeId, u32), Impulse>,
    // Sleeping bodies and their supports, to notice changes made by scripts.
    resting: HashMap<NodeId, Rest>,
    // Index revision of a step in which every rigid body stayed asleep.
    asleep_at: Option<u64>,
}

impl SceneTree {
    /// Gravity and more for all 3D bodies.
    pub fn physics_settings_3d(&self) -> &PhysicsSettings3D {
        &self.physics_3d
    }

    pub fn physics_settings_3d_mut(&mut self) -> &mut PhysicsSettings3D {
        &mut self.physics_3d
    }

    pub fn static_body_3d(&self, id: NodeId) -> Option<&StaticBody3D> {
        match &self.node(id)?.kind {
            NodeKind::StaticBody3D(b) => Some(b),
            _ => None,
        }
    }

    pub fn static_body_3d_mut(&mut self, id: NodeId) -> Option<&mut StaticBody3D> {
        self.note_space_3d(id);
        match &mut self.untouched_mut(id)?.kind {
            NodeKind::StaticBody3D(b) => Some(b),
            _ => None,
        }
    }

    pub fn rigid_body_3d(&self, id: NodeId) -> Option<&RigidBody3D> {
        match &self.node(id)?.kind {
            NodeKind::RigidBody3D(b) => Some(b),
            _ => None,
        }
    }

    pub fn rigid_body_3d_mut(&mut self, id: NodeId) -> Option<&mut RigidBody3D> {
        self.note_space_3d(id);
        self.rigid_state_3d_mut(id)
    }

    // Solver writes only velocity, forces, sleep and contacts.
    fn rigid_state_3d_mut(&mut self, id: NodeId) -> Option<&mut RigidBody3D> {
        match &mut self.untouched_mut(id)?.kind {
            NodeKind::RigidBody3D(b) => Some(b),
            _ => None,
        }
    }

    /// Changes the velocity of a `RigidBody3D` at once, without turning it: for
    /// a kick or a jump, not for every step.
    pub fn apply_central_impulse_3d(&mut self, id: NodeId, impulse: Vec3) {
        self.apply_impulse_3d(id, impulse, Vec3::ZERO);
    }

    /// An impulse at `offset` from the middle of the body, both in the
    /// directions of the world. It also makes the body turn.
    pub fn apply_impulse_3d(&mut self, id: NodeId, impulse: Vec3, offset: Vec3) {
        self.kick(id, impulse, offset.cross(impulse));
    }

    pub fn apply_torque_impulse_3d(&mut self, id: NodeId, impulse: Vec3) {
        self.kick(id, Vec3::ZERO, impulse);
    }

    fn kick(&mut self, id: NodeId, impulse: Vec3, turn: Vec3) {
        if !impulse.is_finite() || !turn.is_finite() {
            return;
        }
        let Some(rb) = self.rigid_body_3d(id) else {
            return;
        };
        let global = self.global_transform_3d(id);
        let Some(shape) = WorldShape3D::new(&rb.shape, &global) else {
            return;
        };
        let mass = Mass::new(rb, shape);
        if mass.linear == 0.0 {
            return;
        }
        if let Some(rb) = self.rigid_state_3d_mut(id) {
            rb.linear_velocity = finite(rb.linear_velocity + impulse * mass.linear);
            rb.angular_velocity = if rb.lock_rotation {
                Vec3::ZERO
            } else {
                finite(rb.angular_velocity + mass.angular * turn)
            };
            rb.wake();
        }
    }

    /// A force during the next physics step: call it in every
    /// `physics_process` for a steady push.
    pub fn apply_central_force_3d(&mut self, id: NodeId, force: Vec3) {
        self.apply_force_3d(id, force, Vec3::ZERO);
    }

    /// The same at `offset` from the middle of the body.
    pub fn apply_force_3d(&mut self, id: NodeId, force: Vec3, offset: Vec3) {
        let turn = offset.cross(force);
        if force.is_finite()
            && turn.is_finite()
            && let Some(rb) = self.rigid_state_3d_mut(id)
        {
            rb.force = finite(rb.force + force);
            rb.torque = finite(rb.torque + turn);
            rb.wake();
        }
    }

    pub fn apply_torque_3d(&mut self, id: NodeId, torque: Vec3) {
        if torque.is_finite()
            && let Some(rb) = self.rigid_state_3d_mut(id)
        {
            rb.torque = finite(rb.torque + torque);
            rb.wake();
        }
    }

    /// Moves all `RigidBody3D` for one physics step.
    pub(crate) fn step_rigid_bodies_3d(&mut self, dt: f32) {
        if self.transforms_3d.is_empty() || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let ids = self.nodes_of(Tag::RigidBody3D);
        if ids.is_empty() {
            if !self.kept_3d.resting.is_empty() || !self.kept_3d.impulses.is_empty() {
                self.kept_3d = Kept3D::default();
            }
            return;
        }
        let settings = self.physics_3d;
        let space = self.space_for_step();
        // When all bodies sleep, the index already checked the supports.
        // Only settings, forces and direct changes of velocity remain.
        if self.kept_3d.asleep_at == Some(space.revision)
            && ids.iter().all(|&id| {
                let Some(b) = self.rigid_body_3d(id) else {
                    return false;
                };
                b.sleeping
                    && b.can_sleep
                    && !b.freeze
                    && b.linear_velocity == Vec3::ZERO
                    && b.angular_velocity == Vec3::ZERO
                    && b.force == Vec3::ZERO
                    && b.torque == Vec3::ZERO
                    && self.kept_3d.resting.get(&id).is_some_and(|old| {
                        old.mass == reciprocal(b.mass)
                            && old.gravity == settings.gravity * b.gravity_scale
                            && old.force == b.constant_force
                            && old.torque == b.constant_torque
                    })
            })
        {
            return;
        }
        let revision = space.revision;
        let movers = space.movers(self, &ids);
        let mut bodies = Vec::with_capacity(movers.size_hint().1.unwrap_or(ids.len()) + 1);
        bodies.extend(movers.map(|s| Body::new(self, s, dt)));
        let moving_count = bodies.len();
        let mut by_id: HashMap<_, _> = bodies
            .iter()
            .enumerate()
            .map(|(i, b)| (b.solid.id, i))
            .collect();
        let mut constraints = vec![];
        let mut islands = Islands::new(bodies.len());
        let mut points = Vec::with_capacity(4);
        let mut tested = 0;
        let mut resting = vec![];
        for i in 0..moving_count {
            if !bodies[i].dynamic() {
                continue;
            }
            let a = bodies[i].solid;
            let (min, max) = a.shape.bounds();
            self.solids_near_3d(min - MARGIN, max + MARGIN, |b| {
                // Walls and platforms need solver state only near a moving body.
                let j = *by_id.entry(b.id).or_insert_with(|| {
                    let j = bodies.len();
                    bodies.push(Body::new(self, b, dt));
                    j
                });
                if j <= i {
                    return;
                }
                if a.mask & b.layer == 0 && !(bodies[j].rigid && b.mask & a.layer != 0) {
                    return;
                }
                points.clear();
                let (first, second) = pair(&mut bodies, i, j);
                let previous = self
                    .rigid_body_3d(a.id)
                    .expect("rigid")
                    .colliding_bodies()
                    .binary_search(&b.id)
                    .is_ok();
                if !first.awake && !second.awake && !second.changed && previous {
                    // An unchanged sleeping contact needs no geometry unless
                    // another body wakes its island.
                    resting.push((i, j));
                    first.touching.push(b.id);
                    second.touching.push(a.id);
                    if second.dynamic() {
                        islands.join(i, j);
                    }
                    return;
                }
                tested += 1;
                contacts(&a.shape, &b.shape, MARGIN, &mut points);
                if points.is_empty() {
                    return;
                }
                first.touching.push(b.id);
                second.touching.push(a.id);
                if second.dynamic() {
                    islands.join(i, j);
                }
                // An existing support can change without leaving the contact list.
                if previous && second.changed {
                    first.awake = true;
                }
                for &point in &points {
                    let platform = second.platform_velocity(self, point.point, dt);
                    if platform != Vec3::ZERO {
                        first.awake = true;
                        first.carried = true;
                    }
                    constraints.push(Constraint::new(
                        [i, j],
                        [first, second],
                        point,
                        platform,
                        &settings,
                        dt,
                    ));
                }
            });
        }
        self.totals.add_pairs(tested);
        drop(space);
        for (i, b) in bodies.iter_mut().enumerate() {
            b.touching.sort_unstable();
            if b.dynamic() {
                let rb = self.rigid_body_3d(b.solid.id).expect("rigid");
                let group = islands.group(i);
                // The first contacts of a sleeping body establish its supports.
                group.awake |= b.awake || (b.was_asleep && rb.touching != b.touching);
                group.time = group
                    .time
                    .min(if rb.sleeping { 0.0 } else { rb.still_time });
            }
        }
        for (i, b) in bodies.iter_mut().enumerate() {
            if b.dynamic() {
                b.awake = islands.group(i).awake;
            }
        }
        constraints.retain(|c| bodies[c.i].awake);
        // A hit or a lost support wakes the whole pile this step.
        for (i, j) in resting {
            let (a, b) = (&bodies[i], &bodies[j]);
            if !a.awake {
                continue;
            }
            points.clear();
            contacts(&a.solid.shape, &b.solid.shape, MARGIN, &mut points);
            self.totals.add_pairs(1);
            for &p in &points {
                let platform = b.platform_velocity(self, p.point, dt);
                constraints.push(Constraint::new([i, j], [a, b], p, platform, &settings, dt));
            }
        }
        let mut kept = std::mem::take(&mut self.kept_3d);
        for c in &mut constraints {
            if let Some(old) = kept.impulses.get(&c.key(&bodies)) {
                c.warm(&mut bodies, *old);
            }
        }
        for _ in 0..settings.solver_iterations.clamp(1, 256) {
            for c in &mut constraints {
                c.solve(&mut bodies);
            }
        }
        kept.asleep_at = (moving_count == ids.len()
            && bodies[..moving_count]
                .iter()
                .all(|b| b.was_asleep && !b.awake))
        .then_some(revision);
        kept.impulses.clear();
        for c in &constraints {
            kept.impulses.insert(c.key(&bodies), c.impulse);
        }
        kept.resting.clear();
        for (i, b) in bodies.iter().enumerate() {
            if b.awake {
                let rb = self.rigid_body_3d(b.solid.id).expect("rigid");
                let slow = b.speed.linear.length() < settings.sleep_threshold_linear
                    && b.speed.angular.length() < settings.sleep_threshold_angular;
                if !slow || !rb.can_sleep || b.carried {
                    islands.group(i).time = -dt;
                }
            }
        }
        for &id in ids.iter() {
            let Some(rb) = self.rigid_state_3d_mut(id) else {
                continue;
            };
            rb.force = Vec3::ZERO;
            rb.torque = Vec3::ZERO;
            if rb.freeze || rb.sleeping {
                rb.linear_velocity = Vec3::ZERO;
                rb.angular_velocity = Vec3::ZERO;
                rb.still_time = 0.0;
            }
            let Some(&i) = by_id.get(&id) else {
                self.notify_3d(id, vec![]);
                continue;
            };
            let b = &mut bodies[i];
            if b.awake {
                rb.still_time = (islands.group(i).time + dt).max(0.0);
                rb.sleeping = rb.can_sleep && rb.still_time > settings.time_before_sleep.max(0.0);
                if rb.sleeping {
                    rb.linear_velocity = Vec3::ZERO;
                    rb.angular_velocity = Vec3::ZERO;
                } else {
                    rb.linear_velocity = finite(b.speed.linear);
                    rb.angular_velocity = finite(b.speed.angular);
                }
            }
            if b.awake && !rb.sleeping {
                self.move_rigid_3d(b, dt);
            } else if b.dynamic() || !b.touching.is_empty() {
                kept.resting.insert(id, b.rest);
            }
            self.notify_3d(id, std::mem::take(&mut b.touching));
        }
        for b in &bodies[moving_count..] {
            if !b.rigid && !b.touching.is_empty() {
                kept.resting.insert(b.solid.id, b.rest);
            }
        }
        self.kept_3d = kept;
    }

    fn notify_3d(&mut self, id: NodeId, now: Vec<NodeId>) {
        let Some(rb) = self.rigid_state_3d_mut(id) else {
            return;
        };
        let mut before = std::mem::replace(&mut rb.touching, now);
        if !std::mem::replace(&mut rb.monitored, rb.contact_monitor) {
            before.clear();
        }
        if !rb.contact_monitor || before == rb.touching {
            return;
        }
        let now = rb.touching.clone();
        for (name, list, other) in [
            ("body_entered", &now, &before),
            ("body_exited", &before, &now),
        ] {
            for &body in list {
                if other.binary_search(&body).is_err() {
                    self.emit_signal(id, name, [Variant::Node(body)]);
                }
            }
        }
    }

    fn move_rigid_3d(&mut self, b: &Body, dt: f32) {
        let id = b.solid.id;
        let Some(mut local) = self.transform_3d(id) else {
            return;
        };
        let parent = self
            .node(id)
            .and_then(|n| n.parent)
            .filter(|&p| self.is_3d(p));
        let above = parent.map_or(Affine3::IDENTITY, |p| self.global_transform_3d(p));
        let m = above.matrix3;
        if m.x_axis
            .normalize_or_zero()
            .cross(m.y_axis.normalize_or_zero())
            .dot(m.z_axis.normalize_or_zero())
            .abs()
            <= 5e-6
        {
            return;
        }
        let inverse = above.inverse();
        let pos = b.center + (b.speed.linear + b.bias.linear) * dt;
        local.position = inverse.transform_point3(pos);
        if !local.position.is_finite() {
            return;
        }
        let turn = (b.speed.angular + b.bias.angular) * dt;
        if turn != Vec3::ZERO && turn.length_squared().is_finite() {
            let rotation = Quat::from_scaled_axis(turn) * b.rotation;
            // Transform the new axes back, with the signs left on the
            // original scale. Orthonormalize in the same order as from_affine.
            let signs = local.scale.signum();
            let axes = Mat3::from_quat(rotation.normalize())
                * Mat3::from_diagonal(signs * signs.element_product());
            let relative = Affine3::from_mat3(inverse.matrix3 * axes);
            if relative.is_finite() {
                local.rotation = Transform3D::from_affine(&relative).rotation.normalize();
            }
        }
        self.set_transform_3d(id, local);
    }
}

impl RigidBody3D {
    fn wake(&mut self) {
        self.sleeping = false;
        self.still_time = 0.0;
    }
}

// A small gap keeps a resting contact through rounding in the transforms.
const MARGIN: f32 = 0.001;

fn finite(v: Vec3) -> Vec3 {
    if v.is_finite() { v } else { Vec3::ZERO }
}

fn reciprocal(value: f32) -> f32 {
    if value > 0.0 && value.recip().is_finite() {
        value.recip()
    } else {
        0.0
    }
}

/// Inverse mass and inverse inertia in world space.
#[derive(Clone, Copy)]
struct Mass {
    linear: f32,
    angular: Mat3,
}

impl Mass {
    const FIXED: Self = Self {
        linear: 0.0,
        angular: Mat3::ZERO,
    };

    fn new(rb: &RigidBody3D, shape: WorldShape3D) -> Self {
        use WorldShape3D::*;
        let linear = reciprocal(rb.mass);
        if rb.freeze || linear == 0.0 || matches!(shape, HalfSpace { .. }) {
            return Self::FIXED;
        }
        let inv = |moment: f32| reciprocal(rb.mass * moment);
        let angular = if rb.lock_rotation {
            Mat3::ZERO
        } else {
            match shape {
                Box { half, axes, .. } => {
                    let s = half * half / 3.0;
                    let moments = Vec3::new(s.y + s.z, s.x + s.z, s.x + s.y);
                    axes * Mat3::from_diagonal(moments.map(inv)) * axes.transpose()
                }
                Sphere { radius: r, .. } => Mat3::IDENTITY * inv(0.4 * r * r),
                Capsule { a, b, radius: r } => {
                    // Uniform cylinder and two hemispheres. Each cap's center
                    // of mass lies 3r/8 beyond the end of the cylinder.
                    let h = a.distance(b);
                    let cylinder = h / (h + 4.0 * r / 3.0);
                    let caps = 1.0 - cylinder;
                    let along = inv((0.5 * cylinder + 0.4 * caps) * r * r);
                    let across = inv(cylinder * (r * r * 0.25 + h * h / 12.0)
                        + caps * (0.4 * r * r + 0.25 * h * h + 0.375 * h * r));
                    let u = (b - a).normalize_or_zero();
                    Mat3::IDENTITY * across
                        + Mat3::from_cols(u * u.x, u * u.y, u * u.z) * (along - across)
                }
                HalfSpace { .. } => unreachable!(),
            }
        };
        Self {
            linear,
            angular: if angular.is_finite() {
                angular
            } else {
                Mat3::ZERO
            },
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Speed {
    linear: Vec3,
    angular: Vec3,
}

impl Speed {
    fn at(self, r: Vec3) -> Vec3 {
        self.linear + self.angular.cross(r)
    }

    fn push(&mut self, mass: Mass, r: Vec3, p: Vec3) {
        self.linear += p * mass.linear;
        self.angular += mass.angular * r.cross(p);
    }
}

#[derive(PartialEq, Clone, Copy)]
struct Rest {
    solid: Solid3D,
    center: Vec3,
    rotation: Quat,
    mass: f32,
    gravity: Vec3,
    force: Vec3,
    torque: Vec3,
}

struct Body {
    solid: Solid3D,
    rigid: bool,
    center: Vec3,
    rotation: Quat,
    mass: Mass,
    before: Speed,
    speed: Speed,
    bias: Speed,
    was_asleep: bool,
    carried: bool,
    awake: bool,
    changed: bool,
    rest: Rest,
    touching: Vec<NodeId>,
}

impl Body {
    fn dynamic(&self) -> bool {
        self.mass.linear > 0.0
    }

    fn platform_velocity(&self, tree: &SceneTree, point: Vec3, dt: f32) -> Vec3 {
        let id = self.solid.id;
        if self.rigid || tree.static_body_3d(id).is_none() {
            return Vec3::ZERO;
        }
        let measured = tree.body_velocity_3d(id, point);
        if measured != Vec3::ZERO {
            return finite(measured);
        }
        // A script can start the platform after motion was measured.
        let Some(old) = tree.kept_3d.resting.get(&id) else {
            return Vec3::ZERO;
        };
        if old.center == self.center && old.rotation == self.rotation {
            return Vec3::ZERO;
        }
        let local = self.rotation.inverse() * (point - self.center);
        finite((point - (old.center + old.rotation * local)) / dt)
    }

    fn new(tree: &SceneTree, solid: Solid3D, dt: f32) -> Self {
        let settings = tree.physics_3d;
        let id = solid.id;
        let t = Transform3D::from_affine(&tree.global_transform_3d(id));
        let (center, rotation) = (t.position, t.rotation);
        let rb = tree.rigid_body_3d(id);
        let mass = rb.map_or(Mass::FIXED, |b| Mass::new(b, solid.shape));
        let mut rest = Rest {
            solid,
            center,
            rotation,
            mass: mass.linear,
            gravity: Vec3::ZERO,
            force: Vec3::ZERO,
            torque: Vec3::ZERO,
        };
        let mut awake = false;
        let old = tree.kept_3d.resting.get(&id);
        let was_asleep = old.is_some_and(|r| r.mass > 0.0);
        let mut before = Speed::default();
        let mut speed = Speed::default();
        if let Some(b) = rb.filter(|_| mass.linear > 0.0) {
            let damp = |d: f32| (1.0 - dt * d).clamp(0.0, 1.0);
            rest.gravity = finite(settings.gravity * b.gravity_scale);
            rest.force = finite(b.constant_force);
            rest.torque = finite(b.constant_torque);
            // Entering sleep discards motion. Assigning a velocity to a
            // body that already slept is a new push.
            if !b.sleeping || was_asleep {
                before.linear = finite(b.linear_velocity);
                if !b.lock_rotation {
                    before.angular = finite(b.angular_velocity);
                }
            }
            let accel = rest.gravity + (rest.force + b.force) * mass.linear;
            speed.linear = finite(
                before.linear * damp(settings.default_linear_damp + b.linear_damp) + accel * dt,
            );
            if !b.lock_rotation {
                speed.angular = finite(
                    before.angular * damp(settings.default_angular_damp + b.angular_damp)
                        + mass.angular * (rest.torque + b.torque) * dt,
                );
            }
            awake = !b.sleeping
                || !b.can_sleep
                || before.linear != Vec3::ZERO
                || before.angular != Vec3::ZERO;
        }
        let changed = old.is_some_and(|old| *old != rest);
        awake |= changed && mass.linear > 0.0;
        Self {
            solid,
            center,
            rotation,
            rigid: rb.is_some(),
            mass,
            before,
            was_asleep,
            carried: false,
            speed,
            bias: Speed::default(),
            awake,
            changed,
            rest,
            touching: vec![],
        }
    }
}

fn pair(bodies: &mut [Body], i: usize, j: usize) -> (&mut Body, &mut Body) {
    if i < j {
        let (left, right) = bodies.split_at_mut(j);
        (&mut left[i], &mut right[0])
    } else {
        let (left, right) = bodies.split_at_mut(i);
        (&mut right[0], &mut left[j])
    }
}

/// Only movable bodies connect islands. A common floor does not.
struct Islands {
    roots: Vec<usize>,
    groups: Vec<Group>,
}

#[derive(Clone)]
struct Group {
    awake: bool,
    time: f32,
}

impl Islands {
    fn new(count: usize) -> Self {
        Self {
            roots: (0..count).collect(),
            groups: vec![
                Group {
                    awake: false,
                    time: f32::INFINITY
                };
                count
            ],
        }
    }

    fn root(&mut self, mut i: usize) -> usize {
        while self.roots[i] != i {
            self.roots[i] = self.roots[self.roots[i]];
            i = self.roots[i];
        }
        i
    }

    fn join(&mut self, i: usize, j: usize) {
        let (a, b) = (self.root(i), self.root(j));
        self.roots[b] = a;
    }

    fn group(&mut self, i: usize) -> &mut Group {
        let root = self.root(i);
        &mut self.groups[root]
    }
}

#[derive(Clone, Copy, Default)]
struct Impulse {
    normal: f32,
    tangent: Vec3,
}

struct Constraint {
    i: usize,
    j: usize,
    feature: u32,
    ra: Vec3,
    rb: Vec3,
    n: Vec3,
    platform: Vec3,
    mass_n: f32,
    mass_t: f32,
    friction: f32,
    target: f32,
    bias: f32,
    impulse: Impulse,
    correction: f32,
}

impl Constraint {
    fn key(&self, bodies: &[Body]) -> (NodeId, NodeId, u32) {
        (
            bodies[self.i].solid.id,
            bodies[self.j].solid.id,
            self.feature,
        )
    }

    fn new(
        [i, j]: [usize; 2],
        [a, b]: [&Body; 2],
        p: Contact3D,
        platform: Vec3,
        settings: &PhysicsSettings3D,
        dt: f32,
    ) -> Self {
        let (ra, rb) = (p.point - a.center, p.point - b.center);
        let n = p.normal;
        let (u, v) = n.any_orthonormal_pair();
        let mass = |axis: Vec3| {
            let (x, y) = (ra.cross(axis), rb.cross(axis));
            reciprocal(
                a.mass.linear
                    + b.mass.linear
                    + x.dot(a.mass.angular * x)
                    + y.dot(b.mass.angular * y),
            )
        };
        // Bounce only from the motion that brought the surfaces together.
        let previous = b.before.at(rb) - a.before.at(ra);
        let closing = (previous + platform).dot(n);
        let bounce = (a.solid.bounce + b.solid.bounce).clamp(0.0, 1.0);
        let friction = a.solid.friction.min(b.solid.friction).max(0.0);
        // Ignore speeds that a single step of force or torque can explain.
        let change = (b.speed.at(rb) - a.speed.at(ra) - previous).dot(n);
        let threshold = 0.5f32.max(1.5 * change.abs());
        let target = if closing > threshold && bounce.is_finite() {
            closing * bounce
        } else {
            p.depth.min(0.0) / dt
        };
        let overlap = (p.depth - settings.contact_max_allowed_penetration.max(0.0)).max(0.0);
        // A bounce parts them already: more would be height for nothing.
        let bias = settings.contact_bias.clamp(0.0, 1.0) * overlap / dt - target.max(0.0);
        let bias = bias.max(0.0);
        Self {
            i,
            j,
            feature: p.feature,
            ra,
            rb,
            n,
            platform,
            mass_n: mass(n),
            mass_t: mass(u).min(mass(v)),
            friction,
            target,
            bias,
            impulse: Impulse::default(),
            correction: 0.0,
        }
    }

    fn warm(&mut self, bodies: &mut [Body], old: Impulse) {
        let (a, b) = pair(bodies, self.i, self.j);
        let tangent = old.tangent - self.n * self.n.dot(old.tangent);
        let p = self.n * old.normal + tangent;
        if p.is_finite() {
            self.impulse = Impulse {
                normal: old.normal,
                tangent,
            };
            a.speed.push(a.mass, self.ra, p);
            b.speed.push(b.mass, self.rb, -p);
        }
    }

    fn solve(&mut self, bodies: &mut [Body]) {
        let (a, b) = pair(bodies, self.i, self.j);
        let rel = |a: &Body, b: &Body| a.speed.at(self.ra) - b.speed.at(self.rb) - self.platform;
        let old = self.impulse.normal;
        self.impulse.normal = (old + (self.target - rel(a, b).dot(self.n)) * self.mass_n).max(0.0);
        let p = self.n * (self.impulse.normal - old);
        a.speed.push(a.mass, self.ra, p);
        b.speed.push(b.mass, self.rb, -p);

        // Project the accumulated tangential impulse onto a disk of
        // radius μ times the normal impulse, for all sliding directions.
        let slip = rel(a, b);
        let old = self.impulse.tangent;
        let mut tangent = old - (slip - self.n * slip.dot(self.n)) * self.mass_t;
        let limit = self.friction * self.impulse.normal;
        if tangent.length_squared() > limit * limit {
            tangent = tangent.normalize_or_zero() * limit;
        }
        self.impulse.tangent = tangent;
        a.speed.push(a.mass, self.ra, tangent - old);
        b.speed.push(b.mass, self.rb, old - tangent);

        // Correct penetration with separate velocities that never carry
        // energy into the next step.
        if self.bias > 0.0 || self.correction > 0.0 {
            let speed = (a.bias.at(self.ra) - b.bias.at(self.rb)).dot(self.n);
            let old = self.correction;
            self.correction = (old + (self.bias - speed) * self.mass_n).max(0.0);
            let p = self.n * (self.correction - old);
            a.bias.push(a.mass, self.ra, p);
            b.bias.push(b.mass, self.rb, -p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Node;

    #[test]
    fn only_contacts_keep_supports_in_the_solver() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        for i in 0..256 {
            tree.add_child(
                root,
                Node::static_body_3d(format!("B{i}"), Shape3D::default())
                    .with_position_3d(Vec3::X * (i as f32 * 2.0)),
            );
        }
        let b = RigidBody3D {
            sleeping: true,
            ..Default::default()
        };
        let id = tree.add_child(
            root,
            Node::rigid_body_3d("Box", b).with_position_3d(Vec3::Y),
        );
        for _ in 0..3 {
            tree.physics_step(1.0 / 60.0);
        }
        assert_eq!(
            tree.space_for_step()
                .movers(&tree, &tree.nodes_of(Tag::RigidBody3D))
                .count(),
            1
        );
        assert_eq!(tree.kept_3d.resting.len(), 2);
        let support = tree.rigid_body_3d(id).unwrap().touching[0];
        tree.static_body_3d_mut(support).unwrap().collision_layer = 2;
        // An intervening character query must not hide the change.
        tree.solids_near_3d(Vec3::ZERO, Vec3::ONE, |_| {});
        tree.physics_step(1.0 / 60.0);
        assert!(!tree.rigid_body_3d(id).unwrap().sleeping);
        assert!(tree.kept_3d.resting.is_empty());
    }
}

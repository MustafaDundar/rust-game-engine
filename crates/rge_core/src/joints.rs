//! Physics joints, following Godot's `PinJoint2D`, `DampedSpringJoint2D`
//! and `GrooveJoint2D` (whose solver, like Godot's, comes from Chipmunk2D).
//!
//! A joint node names two bodies with `node_a` / `node_b` (paths relative to
//! the joint). Anchors are taken from where everything is the first time
//! the joint is simulated. A missing `node_b` pins `node_a` to the world.

use glam::{Mat2, Vec2};

use crate::NodeId;

/// The constraint a [`Joint`] applies, with Godot's parameters and defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JointKind {
    /// Holds the two bodies together at the joint's position; they can still
    /// turn around it.
    Pin {
        /// How much the pin may flex (0: rigid).
        softness: f32,
        angular_limit_enabled: bool,
        /// Limits of the turn of B relative to A, in radians.
        angular_limit_lower: f32,
        angular_limit_upper: f32,
        motor_enabled: bool,
        /// Radians per second.
        motor_target_velocity: f32,
    },
    /// A spring from the joint's origin (on A) to `length` along the joint's
    /// local +Y (on B).
    DampedSpring {
        length: f32,
        /// The length the spring pulls toward; 0 means `length`.
        rest_length: f32,
        stiffness: f32,
        /// Damping ratio, 0 to 1.
        damping: f32,
    },
    /// B's anchor slides along a groove on A, from the joint's origin to
    /// `length` along its local +Y.
    Groove { length: f32, initial_offset: f32 },
}

impl JointKind {
    pub fn pin() -> Self {
        JointKind::Pin {
            softness: 0.0,
            angular_limit_enabled: false,
            angular_limit_lower: 0.0,
            angular_limit_upper: 0.0,
            motor_enabled: false,
            motor_target_velocity: 0.0,
        }
    }

    pub fn damped_spring(length: f32) -> Self {
        JointKind::DampedSpring {
            length,
            rest_length: 0.0,
            stiffness: 20.0,
            damping: 1.0,
        }
    }

    pub fn groove(length: f32, initial_offset: f32) -> Self {
        JointKind::Groove {
            length,
            initial_offset,
        }
    }

    pub fn class_name(&self) -> &'static str {
        match self {
            JointKind::Pin { .. } => "PinJoint2D",
            JointKind::DampedSpring { .. } => "DampedSpringJoint2D",
            JointKind::Groove { .. } => "GrooveJoint2D",
        }
    }
}

/// State of a joint node (Godot's `Joint2D`).
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    pub kind: JointKind,
    /// Path from the joint to the first body.
    pub node_a: String,
    /// Path from the joint to the second body (empty: the world).
    pub node_b: String,
    /// How fast drift is corrected; 0 uses the default of 0.2.
    pub bias: f32,
    /// The two bodies don't collide with each other (Godot's default).
    pub disable_collision: bool,
    pub(crate) setup: Option<JointSetup>,
}

/// Anchors fixed when the joint is first simulated, and the impulses it
/// carries from step to step.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct JointSetup {
    pub a: NodeId,
    pub b: Option<NodeId>,
    /// In A's space.
    pub anchor_a: Vec2,
    /// In B's space, or in the world without B.
    pub anchor_b: Vec2,
    /// Groove ends in A's space.
    pub groove: (Vec2, Vec2),
    pub rest_length: f32,
    pub initial_angle: f32,
    pub p: Vec2,
    pub j_acc: f32,
}

impl Joint {
    pub fn new(kind: JointKind, node_a: impl Into<String>, node_b: impl Into<String>) -> Self {
        Self {
            kind,
            node_a: node_a.into(),
            node_b: node_b.into(),
            bias: 0.0,
            disable_collision: true,
            setup: None,
        }
    }

    /// Takes the anchors again from where everything is now (after moving
    /// the joint or its bodies by hand, or changing `node_a` / `node_b`).
    pub fn reset(&mut self) {
        self.setup = None;
    }
}

/// One end of a joint during a step: a body index in the solver.
pub(crate) struct Ends {
    pub a: usize,
    pub b: usize,
}

/// What the solver needs about a body: position, rotation, velocity, inverse mass.
pub(crate) trait JointBody {
    fn pos(&self) -> Vec2;
    fn rot(&self) -> Mat2;
    fn vel(&self) -> (Vec2, f32);
    fn inv(&self) -> (f32, f32);
    fn add(&mut self, dv: Vec2, dw: f32);
}

fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

fn cross_sv(w: f32, r: Vec2) -> Vec2 {
    Vec2::new(-w * r.y, w * r.x)
}

fn impulse<B: JointBody>(bodies: &mut [B], e: &Ends, ra: Vec2, rb: Vec2, j: Vec2) {
    let (ima, iia) = bodies[e.a].inv();
    bodies[e.a].add(-j * ima, -cross(ra, j) * iia);
    let (imb, iib) = bodies[e.b].inv();
    bodies[e.b].add(j * imb, cross(rb, j) * iib);
}

fn rel_vel<B: JointBody>(bodies: &[B], e: &Ends, ra: Vec2, rb: Vec2) -> Vec2 {
    let (va, wa) = bodies[e.a].vel();
    let (vb, wb) = bodies[e.b].vel();
    vb + cross_sv(wb, rb) - va - cross_sv(wa, ra)
}

/// Per-step data of a joint being solved.
pub(crate) enum Solving {
    Pin {
        ra: Vec2,
        rb: Vec2,
        m: Mat2,
        bias: Vec2,
        softness: f32,
        p: Vec2,
        i_sum: f32,
        bias_velocity: f32,
        at_limit: bool,
        limits: bool,
        motor: Option<f32>,
        j_acc: f32,
    },
    Spring {
        ra: Vec2,
        rb: Vec2,
        n: Vec2,
        n_mass: f32,
        v_coef: f32,
        target_vrn: f32,
    },
    Groove {
        ra: Vec2,
        rb: Vec2,
        n: Vec2,
        clamp: f32,
        k: Mat2,
        gbias: Vec2,
        jn_acc: Vec2,
    },
}

/// Godot's default constraint bias (`physics/2d/solver/default_constraint_bias`).
pub(crate) const DEFAULT_BIAS: f32 = 0.2;

/// Prepares a joint for this step and applies its warm-start impulse.
pub(crate) fn setup<B: JointBody>(
    joint: &Joint,
    s: &JointSetup,
    bodies: &mut [B],
    e: &Ends,
    dt: f32,
) -> Solving {
    let beta = if joint.bias == 0.0 {
        DEFAULT_BIAS
    } else {
        joint.bias
    };
    let (pa, ra_rot) = (bodies[e.a].pos(), bodies[e.a].rot());
    let (pb, rb_rot) = (bodies[e.b].pos(), bodies[e.b].rot());
    let (ima, iia) = bodies[e.a].inv();
    let (imb, iib) = bodies[e.b].inv();
    match joint.kind {
        JointKind::Pin {
            softness,
            angular_limit_enabled,
            angular_limit_lower,
            angular_limit_upper,
            motor_enabled,
            motor_target_velocity,
        } => {
            let ra = ra_rot * s.anchor_a;
            let rb = if s.b.is_some() {
                rb_rot * s.anchor_b
            } else {
                s.anchor_b - pb
            };
            let k = |r: Vec2, ii: f32| {
                Mat2::from_cols(
                    Vec2::new(ii * r.y * r.y, -ii * r.x * r.y),
                    Vec2::new(-ii * r.x * r.y, ii * r.x * r.x),
                )
            };
            let mut km = Mat2::from_diagonal(Vec2::splat(ima + imb)) + k(ra, iia) + k(rb, iib);
            km.x_axis.x += softness;
            km.y_axis.y += softness;
            let m = if km.determinant().abs() > 1e-12 {
                km.inverse()
            } else {
                Mat2::ZERO
            };
            let delta = (pb + rb) - (pa + ra);
            let bias = delta * -beta / dt;
            // Warm start.
            impulse(bodies, e, ra, rb, s.p);
            let i_sum = 1.0 / (iia + iib).max(1e-12);
            let limits = angular_limit_enabled && s.b.is_some();
            let (mut bias_velocity, mut at_limit) = (0.0, false);
            if limits {
                let diff = Mat2::from_angle(-s.initial_angle) * (pb - pa);
                let dist = diff.y.atan2(diff.x);
                let pdist = if dist > angular_limit_upper {
                    dist - angular_limit_upper
                } else if dist < angular_limit_lower {
                    dist - angular_limit_lower
                } else {
                    0.0
                };
                // Chipmunk's bias: fix 15% of the error per 60 Hz step. (Godot's
                // port computes `-1 - error_bias^dt`, which overshoots by 185% a
                // step and keeps a bar bouncing off its limit forever.)
                let error_bias = (1.0f32 - 0.15).powf(60.0);
                bias_velocity = (1.0 - error_bias.powf(dt)) * pdist / dt;
                at_limit = bias_velocity.abs() > 1e-5;
            }
            Solving::Pin {
                ra,
                rb,
                m,
                bias,
                softness,
                p: s.p,
                i_sum,
                bias_velocity,
                at_limit,
                limits,
                motor: (motor_enabled && s.b.is_some()).then_some(motor_target_velocity),
                j_acc: if at_limit { s.j_acc } else { 0.0 },
            }
        }
        JointKind::DampedSpring {
            stiffness, damping, ..
        } => {
            let ra = ra_rot * s.anchor_a;
            let rb = if s.b.is_some() {
                rb_rot * s.anchor_b
            } else {
                s.anchor_b - pb
            };
            let delta = (pb + rb) - (pa + ra);
            let dist = delta.length();
            let n = if dist > 0.0 { delta / dist } else { Vec2::ZERO };
            let k = ima + imb + iia * cross(ra, n).powi(2) + iib * cross(rb, n).powi(2);
            let n_mass = if k > 0.0 { 1.0 / k } else { 0.0 };
            let v_coef = 1.0 - (-damping * dt * k).exp();
            let f_spring = (s.rest_length - dist) * stiffness;
            impulse(bodies, e, ra, rb, n * f_spring * dt);
            Solving::Spring {
                ra,
                rb,
                n,
                n_mass,
                v_coef,
                target_vrn: 0.0,
            }
        }
        JointKind::Groove { .. } => {
            let ta = pa + ra_rot * s.groove.0;
            let tb = pa + ra_rot * s.groove.1;
            let e_ = tb - ta;
            let n = Vec2::new(-e_.y, e_.x).normalize_or_zero();
            let d = ta.dot(n);
            let rb = if s.b.is_some() {
                rb_rot * s.anchor_b
            } else {
                s.anchor_b - pb
            };
            let td = cross(pb + rb, n);
            let (clamp, ra) = if td <= cross(ta, n) {
                (1.0, ta - pa)
            } else if td >= cross(tb, n) {
                (-1.0, tb - pa)
            } else {
                (0.0, Vec2::new(n.y * td, -n.x * td) + n * d - pa)
            };
            let k = |r: Vec2, ii: f32| {
                Mat2::from_cols(
                    Vec2::new(ii * r.y * r.y, -ii * r.x * r.y),
                    Vec2::new(-ii * r.x * r.y, ii * r.x * r.x),
                )
            };
            let km = Mat2::from_diagonal(Vec2::splat(ima + imb)) + k(ra, iia) + k(rb, iib);
            let kinv = if km.determinant().abs() > 1e-12 {
                km.inverse()
            } else {
                Mat2::ZERO
            };
            let delta = (pb + rb) - (pa + ra);
            let gbias = delta * -beta / dt;
            impulse(bodies, e, ra, rb, s.p);
            Solving::Groove {
                ra,
                rb,
                n,
                clamp,
                k: kinv,
                gbias,
                jn_acc: s.p,
            }
        }
    }
}

/// One velocity iteration of a joint.
pub(crate) fn solve<B: JointBody>(j: &mut Solving, bodies: &mut [B], e: &Ends) {
    match j {
        Solving::Pin {
            ra,
            rb,
            m,
            bias,
            softness,
            p,
            i_sum,
            bias_velocity,
            at_limit,
            limits,
            motor,
            j_acc,
        } => {
            // Like Chipmunk's rotary limit (where Godot's port would lock the
            // joint): inside the limits, without a motor, rotation is free.
            let free = *limits && !*at_limit && motor.is_none();
            if (*limits || motor.is_some()) && !free {
                let (_, wa) = bodies[e.a].vel();
                let (_, wb) = bodies[e.b].vel();
                let mut wr = wb - wa;
                if let Some(target) = motor {
                    wr -= *target;
                }
                let jj = -(*bias_velocity + wr) * *i_sum;
                let old = *j_acc;
                *j_acc = if *limits && *at_limit {
                    if *bias_velocity < 0.0 {
                        (old + jj).max(0.0)
                    } else {
                        (old + jj).min(0.0)
                    }
                } else {
                    old + jj
                };
                let d = *j_acc - old;
                let (_, iia) = bodies[e.a].inv();
                let (_, iib) = bodies[e.b].inv();
                bodies[e.a].add(Vec2::ZERO, -d * iia);
                bodies[e.b].add(Vec2::ZERO, d * iib);
            }
            let rv = rel_vel(bodies, e, *ra, *rb);
            let imp = *m * (*bias - rv - Vec2::splat(*softness) * *p);
            impulse(bodies, e, *ra, *rb, imp);
            *p += imp;
        }
        Solving::Spring {
            ra,
            rb,
            n,
            n_mass,
            v_coef,
            target_vrn,
        } => {
            let vrn = rel_vel(bodies, e, *ra, *rb).dot(*n) - *target_vrn;
            let v_damp = -vrn * *v_coef;
            *target_vrn = vrn + v_damp;
            impulse(bodies, e, *ra, *rb, *n * v_damp * *n_mass);
        }
        Solving::Groove {
            ra,
            rb,
            n,
            clamp,
            k,
            gbias,
            jn_acc,
        } => {
            let vr = rel_vel(bodies, e, *ra, *rb);
            let old = *jn_acc;
            let jv = *k * (*gbias - vr) + old;
            // Free to slide along the groove, except past its ends.
            *jn_acc = if *clamp * cross(jv, *n) > 0.0 {
                jv
            } else {
                *n * jv.dot(*n)
            };
            impulse(bodies, e, *ra, *rb, *jn_acc - old);
        }
    }
}

/// The impulse to keep for the next step (warm starting).
pub(crate) fn carried(j: &Solving) -> (Vec2, f32) {
    match j {
        Solving::Pin { p, j_acc, .. } => (*p, *j_acc),
        Solving::Groove { jn_acc, .. } => (*jn_acc, 0.0),
        Solving::Spring { .. } => (Vec2::ZERO, 0.0),
    }
}

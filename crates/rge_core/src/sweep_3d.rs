//! What a 3D shape hits on its way, and the way out of what it is in.

use glam::{DMat3, DVec3, Vec3};

use crate::shapes_3d::WorldShape3D;

/// See [`sweep`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hit3D {
    /// How much of the way is free, from 0 to 1.
    pub fraction: f32,
    /// Where they touch then.
    pub point: Vec3,
    /// Length 1, away from what was hit.
    pub normal: Vec3,
}

/// What stops `shape` on its way along `motion`. `None` if nothing does, also
/// for a motion that leads away or along the surface, and for shapes that
/// overlap at the start (see [`penetration`]).
pub(crate) fn sweep(shape: &WorldShape3D, motion: Vec3, solid: &WorldShape3D) -> Option<Hit3D> {
    if !motion.is_finite() {
        return None;
    }
    if motion.length_squared() == 0.0 {
        return None;
    }
    let (a0, a1) = shape.bounds();
    let (b_min, b_max) = solid.bounds();
    if b_min.is_finite() && b_max.is_finite() && a0.is_finite() && a1.is_finite() {
        let s_min = a0.min(a0 + motion);
        let s_max = a1.max(a1 + motion);
        let coord = a0
            .abs()
            .max(a1.abs())
            .max(b_min.abs())
            .max(b_max.abs())
            .max_element();
        let eps = (coord * 1e-6).max(1e-7);
        if s_min.x > b_max.x + eps
            || s_max.x < b_min.x - eps
            || s_min.y > b_max.y + eps
            || s_max.y < b_min.y - eps
            || s_min.z > b_max.z + eps
            || s_max.z < b_min.z - eps
        {
            return None;
        }
    }
    let m = motion.as_dvec3();
    let a = DShape::from_world(shape)?;
    let b = DShape::from_world(solid)?;
    let hit = sweep_d(&a, m, &b)?;
    let fraction = hit.fraction.clamp(0.0, 1.0) as f32;
    let normal = hit.normal.as_vec3().try_normalize()?;
    let point = hit.point.as_vec3();
    if !fraction.is_finite() || !point.is_finite() || !normal.is_finite() {
        return None;
    }
    if motion.dot(normal) >= 0.0 {
        return None;
    }
    Some(Hit3D {
        fraction,
        point,
        normal,
    })
}

/// The shortest way for `shape` out of `solid`: its direction and length.
/// `None` if they do not overlap.
pub(crate) fn penetration(shape: &WorldShape3D, solid: &WorldShape3D) -> Option<(Vec3, f32)> {
    let (a_min, a_max) = shape.bounds();
    let (b_min, b_max) = solid.bounds();
    if !(a_min.cmple(b_max).all() && a_max.cmpge(b_min).all()) {
        return None;
    }
    let a = DShape::from_world(shape)?;
    let b = DShape::from_world(solid)?;
    let (n, depth) = penetration_d(&a, &b)?;
    let normal = n.as_vec3().try_normalize()?;
    let depth = depth as f32;
    (depth > 0.0 && depth.is_finite()).then_some((normal, depth))
}

#[derive(Clone, Copy, Debug)]
enum DShape {
    Box {
        center: DVec3,
        axes: DMat3,
        half: DVec3,
    },
    Sphere {
        center: DVec3,
        radius: f64,
    },
    Capsule {
        a: DVec3,
        b: DVec3,
        radius: f64,
    },
    HalfSpace {
        normal: DVec3,
        offset: f64,
    },
}

struct DHit {
    fraction: f64,
    point: DVec3,
    normal: DVec3,
}

impl DShape {
    fn from_world(shape: &WorldShape3D) -> Option<Self> {
        let ok = |v: f64| v > 0.0 && v.is_finite();
        match *shape {
            WorldShape3D::Box { center, axes, half } => {
                if !center.is_finite() || !axes.is_finite() || !half.is_finite() {
                    return None;
                }
                let half = half.as_dvec3();
                if !(ok(half.x) && ok(half.y) && ok(half.z)) {
                    return None;
                }
                let x = axes.x_axis.as_dvec3().try_normalize()?;
                let y = axes.y_axis.as_dvec3();
                let y = (y - x * y.dot(x)).try_normalize()?;
                let z = x.cross(y).try_normalize()?;
                Some(Self::Box {
                    center: center.as_dvec3(),
                    axes: DMat3::from_cols(x, y, z),
                    half,
                })
            }
            WorldShape3D::Sphere { center, radius } => {
                let r = f64::from(radius);
                (center.is_finite() && ok(r)).then_some(Self::Sphere {
                    center: center.as_dvec3(),
                    radius: r,
                })
            }
            WorldShape3D::Capsule { a, b, radius } => {
                let r = f64::from(radius);
                (a.is_finite() && b.is_finite() && ok(r)).then_some(Self::Capsule {
                    a: a.as_dvec3(),
                    b: b.as_dvec3(),
                    radius: r,
                })
            }
            WorldShape3D::HalfSpace { normal, offset } => {
                if !normal.is_finite() || !offset.is_finite() {
                    return None;
                }
                let n = normal.as_dvec3().try_normalize()?;
                let len = normal.as_dvec3().length();
                Some(Self::HalfSpace {
                    normal: n,
                    offset: f64::from(offset) / len,
                })
            }
        }
    }

    fn bounds(&self) -> (DVec3, DVec3) {
        match *self {
            Self::Box { center, axes, half } => {
                let reach = axes.x_axis.abs() * half.x
                    + axes.y_axis.abs() * half.y
                    + axes.z_axis.abs() * half.z;
                (center - reach, center + reach)
            }
            Self::Sphere { center, radius } => (center - radius, center + radius),
            Self::Capsule { a, b, radius } => (a.min(b) - radius, a.max(b) + radius),
            Self::HalfSpace { .. } => (DVec3::NEG_INFINITY, DVec3::INFINITY),
        }
    }

    fn scale(&self) -> f64 {
        match *self {
            Self::Box { half, .. } => half.max_element(),
            Self::Sphere { radius, .. } => radius,
            Self::Capsule { a, b, radius } => radius.max(a.distance(b) * 0.5),
            Self::HalfSpace { .. } => 1.0,
        }
    }
}

/// Deterministic unit vector perpendicular to `v`.
fn any_perp(v: DVec3) -> DVec3 {
    let u = v.try_normalize().unwrap_or(DVec3::Y);
    let other = if u.y.abs() < 0.9 { DVec3::Y } else { DVec3::X };
    u.cross(other).normalize()
}

/// Closest point on segment `a..b` to `p`.
fn closest_point_on_segment(p: DVec3, a: DVec3, b: DVec3) -> DVec3 {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq <= 1e-30 {
        return a;
    }
    let t = (p - a).dot(ab) / len_sq;
    a + ab * t.clamp(0.0, 1.0)
}

/// Closest points `(p1, p2)` between segments `a1..b1` and `a2..b2`.
fn closest_points_segments(a1: DVec3, b1: DVec3, a2: DVec3, b2: DVec3) -> (DVec3, DVec3) {
    let d1 = b1 - a1;
    let d2 = b2 - a2;
    let r = a1 - a2;
    let a = d1.length_squared();
    let e = d2.length_squared();
    let f = d2.dot(r);

    let (s, t) = if a <= 1e-30 && e <= 1e-30 {
        (0.0, 0.0)
    } else if a <= 1e-30 {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = d1.dot(r);
        if e <= 1e-30 {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let mut s = if denom > 1e-30 * a * e {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                // Parallel segments: use the overlap midpoint for a stable contact point.
                let t0 = (-c / a).clamp(0.0, 1.0);
                let t1 = ((b - c) / a).clamp(0.0, 1.0);
                0.5 * (t0 + t1)
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    (a1 + d1 * s, a2 + d2 * t)
}

// ---------------------------------------------------------------------------
// Penetration
// ---------------------------------------------------------------------------

fn penetration_d(a: &DShape, b: &DShape) -> Option<(DVec3, f64)> {
    use DShape::*;
    match (*a, *b) {
        (HalfSpace { .. }, HalfSpace { .. }) => None,
        (_, HalfSpace { normal, offset }) => pen_vs_half_space(a, normal, offset),
        (HalfSpace { .. }, _) => penetration_d(b, a).map(|(n, d)| (-n, d)),
        (
            Sphere {
                center: ca,
                radius: ra,
            },
            Sphere {
                center: cb,
                radius: rb,
            },
        ) => {
            let diff = ca - cb;
            let r_sum = ra + rb;
            let dist_sq = diff.length_squared();
            if dist_sq >= r_sum * r_sum {
                return None;
            }
            let dist = dist_sq.sqrt();
            let depth = r_sum - dist;
            if depth <= 0.0 {
                return None;
            }
            let n = if dist > 1e-12 * r_sum {
                diff / dist
            } else {
                DVec3::Y
            };
            Some((n, depth))
        }
        (
            Sphere { center, radius },
            Capsule {
                a: ca,
                b: cb,
                radius: rc,
            },
        ) => pen_sphere_capsule(center, radius, ca, cb, rc),
        (Capsule { .. }, Sphere { .. }) => penetration_d(b, a).map(|(n, d)| (-n, d)),
        (
            Sphere { center, radius },
            Box {
                center: bc,
                axes,
                half,
            },
        ) => pen_sphere_box(center, radius, bc, axes, half),
        (Box { .. }, Sphere { .. }) => penetration_d(b, a).map(|(n, d)| (-n, d)),
        (
            Capsule {
                a: a1,
                b: b1,
                radius: r1,
            },
            Capsule {
                a: a2,
                b: b2,
                radius: r2,
            },
        ) => {
            let (p1, p2) = closest_points_segments(a1, b1, a2, b2);
            let diff = p1 - p2;
            let r_sum = r1 + r2;
            let dist_sq = diff.length_squared();
            if dist_sq >= r_sum * r_sum {
                return None;
            }
            let dist = dist_sq.sqrt();
            let depth = r_sum - dist;
            if depth <= 0.0 {
                return None;
            }
            let n = if dist > 1e-12 * r_sum {
                diff / dist
            } else {
                let d1 = b1 - a1;
                let d2 = b2 - a2;
                let mid_diff = 0.5 * (a1 + b1) - 0.5 * (a2 + b2);
                let cross = d1.cross(d2);
                let mut n = if cross.length_squared()
                    > 1e-24 * d1.length_squared().max(1.0) * d2.length_squared().max(1.0)
                {
                    cross.normalize()
                } else {
                    any_perp(if d1.length_squared() > d2.length_squared() {
                        d1
                    } else {
                        d2
                    })
                };
                if n.dot(mid_diff) < 0.0 {
                    n = -n;
                }
                n
            };
            Some((n, depth))
        }
        (
            Capsule {
                a: ca,
                b: cb,
                radius,
            },
            Box { center, axes, half },
        ) => pen_capsule_box(ca, cb, radius, center, axes, half),
        (Box { .. }, Capsule { .. }) => penetration_d(b, a).map(|(n, d)| (-n, d)),
        (
            Box {
                center: ca,
                axes: aa,
                half: ha,
            },
            Box {
                center: cb,
                axes: ab,
                half: hb,
            },
        ) => pen_box_box(ca, aa, ha, cb, ab, hb),
    }
}

fn pen_vs_half_space(shape: &DShape, normal: DVec3, offset: f64) -> Option<(DVec3, f64)> {
    let min_signed = match *shape {
        DShape::Sphere { center, radius } => normal.dot(center) - radius - offset,
        DShape::Capsule { a, b, radius } => normal.dot(a).min(normal.dot(b)) - radius - offset,
        DShape::Box { center, axes, half } => {
            let reach = normal.dot(axes.x_axis).abs() * half.x
                + normal.dot(axes.y_axis).abs() * half.y
                + normal.dot(axes.z_axis).abs() * half.z;
            normal.dot(center) - reach - offset
        }
        DShape::HalfSpace { .. } => return None,
    };
    (min_signed < 0.0).then_some((normal, -min_signed))
}

fn pen_sphere_capsule(center: DVec3, r: f64, a: DVec3, b: DVec3, rc: f64) -> Option<(DVec3, f64)> {
    let closest = closest_point_on_segment(center, a, b);
    let diff = center - closest;
    let r_sum = r + rc;
    let dist_sq = diff.length_squared();
    if dist_sq >= r_sum * r_sum {
        return None;
    }
    let dist = dist_sq.sqrt();
    let depth = r_sum - dist;
    if depth <= 0.0 {
        return None;
    }
    let n = if dist > 1e-12 * r_sum {
        diff / dist
    } else {
        any_perp(b - a)
    };
    Some((n, depth))
}

fn pen_sphere_box(
    center: DVec3,
    r: f64,
    box_center: DVec3,
    axes: DMat3,
    half: DVec3,
) -> Option<(DVec3, f64)> {
    let local = axes.transpose() * (center - box_center);
    let clamped = local.clamp(-half, half);
    let diff = local - clamped;
    let dist_sq = diff.length_squared();
    if dist_sq > 0.0 {
        if dist_sq >= r * r {
            return None;
        }
        let dist = dist_sq.sqrt();
        let depth = r - dist;
        return (depth > 0.0).then(|| (axes * (diff / dist), depth));
    }
    // Sphere center is inside (or on) the box: push out through the nearest face.
    let dx = half.x - local.x.abs();
    let dy = half.y - local.y.abs();
    let dz = half.z - local.z.abs();
    let (n_local, d) = if dx <= dy && dx <= dz {
        (
            DVec3::new(if local.x < 0.0 { -1.0 } else { 1.0 }, 0.0, 0.0),
            dx,
        )
    } else if dy <= dz {
        (
            DVec3::new(0.0, if local.y < 0.0 { -1.0 } else { 1.0 }, 0.0),
            dy,
        )
    } else {
        (
            DVec3::new(0.0, 0.0, if local.z < 0.0 { -1.0 } else { 1.0 }),
            dz,
        )
    };
    Some((axes * n_local, d + r))
}

fn pen_capsule_box(
    a: DVec3,
    b: DVec3,
    radius: f64,
    box_center: DVec3,
    axes: DMat3,
    half: DVec3,
) -> Option<(DVec3, f64)> {
    let inv = axes.transpose();
    let la = inv * (a - box_center);
    let lb = inv * (b - box_center);
    let scale = radius.max(half.max_element()).max(la.distance(lb) * 0.5);
    let (p_seg, p_box, dist) = gjk_distance_segment_aabb(la, lb, half);
    if dist > 1e-11 * scale {
        if dist >= radius {
            return None;
        }
        let n_local = (p_seg - p_box) / dist;
        let depth = radius - dist;
        return (depth > 0.0).then(|| (axes * n_local, depth));
    }
    // Segment intersects (or touches) the box: exact 6-axis SAT on segment vs AABB,
    // plus the capsule radius.
    let seg_dir = lb - la;
    let mut best_d = f64::INFINITY;
    let mut best_n = DVec3::Y;
    let candidates = [
        DVec3::X,
        DVec3::Y,
        DVec3::Z,
        seg_dir.cross(DVec3::X),
        seg_dir.cross(DVec3::Y),
        seg_dir.cross(DVec3::Z),
    ];
    for (idx, raw) in candidates.into_iter().enumerate() {
        let len_sq = raw.length_squared();
        if len_sq <= 1e-24 * seg_dir.length_squared().max(1.0) {
            continue;
        }
        let u = raw / len_sq.sqrt();
        let box_r = u.x.abs() * half.x + u.y.abs() * half.y + u.z.abs() * half.z;
        let pa = u.dot(la);
        let pb = u.dot(lb);
        let (s_min, s_max) = if pa < pb { (pa, pb) } else { (pb, pa) };
        let d_pos = box_r - s_min;
        let d_neg = s_max + box_r;
        let (n, d) = if d_pos <= d_neg {
            (u, d_pos)
        } else {
            (-u, d_neg)
        };
        // Prefer box faces over edge cross axes on near ties.
        let bias = if idx >= 3 { 1e-9 * scale } else { 0.0 };
        if d + bias < best_d {
            best_d = d;
            best_n = n;
        }
    }
    let depth = best_d.max(0.0) + radius;
    (depth > 0.0).then(|| (axes * best_n, depth))
}

fn pen_box_box(
    ca: DVec3,
    aa: DMat3,
    ha: DVec3,
    cb: DVec3,
    ab: DMat3,
    hb: DVec3,
) -> Option<(DVec3, f64)> {
    let scale = ha.max_element().max(hb.max_element());
    let mut best_d = f64::INFINITY;
    let mut best_n = DVec3::Y;
    let cols_a = [aa.x_axis, aa.y_axis, aa.z_axis];
    let cols_b = [ab.x_axis, ab.y_axis, ab.z_axis];
    let diff = ca - cb;

    let mut test_axis = |raw: DVec3, is_edge: bool| -> bool {
        let len_sq = raw.length_squared();
        if len_sq <= 1e-20 {
            return true;
        }
        let u = raw / len_sq.sqrt();
        let ra = aa.x_axis.dot(u).abs() * ha.x
            + aa.y_axis.dot(u).abs() * ha.y
            + aa.z_axis.dot(u).abs() * ha.z;
        let rb = ab.x_axis.dot(u).abs() * hb.x
            + ab.y_axis.dot(u).abs() * hb.y
            + ab.z_axis.dot(u).abs() * hb.z;
        let d = diff.dot(u);
        let d_pos = (rb + ra) - d;
        let d_neg = (rb + ra) + d;
        if d_pos <= 0.0 || d_neg <= 0.0 {
            return false;
        }
        let (n, depth) = if d_pos <= d_neg {
            (u, d_pos)
        } else {
            (-u, d_neg)
        };
        let bias = if is_edge { 1e-7 * scale } else { 0.0 };
        if depth + bias < best_d {
            best_d = depth;
            best_n = n;
        }
        true
    };

    for u in cols_a {
        if !test_axis(u, false) {
            return None;
        }
    }
    for u in cols_b {
        if !test_axis(u, false) {
            return None;
        }
    }
    for ua in cols_a {
        for ub in cols_b {
            if !test_axis(ua.cross(ub), true) {
                return None;
            }
        }
    }
    (best_d > 0.0 && best_d.is_finite()).then_some((best_n, best_d))
}

// ---------------------------------------------------------------------------
// Sweep
// ---------------------------------------------------------------------------

fn sweep_d(a: &DShape, motion: DVec3, b: &DShape) -> Option<DHit> {
    use DShape::*;
    match (*a, *b) {
        (HalfSpace { .. }, HalfSpace { .. }) => None,
        (_, HalfSpace { normal, offset }) => sweep_vs_half_space(a, motion, normal, offset),
        (HalfSpace { .. }, _) => sweep_symmetric(a, motion, b),
        (
            Sphere {
                center: ca,
                radius: ra,
            },
            Sphere {
                center: cb,
                radius: rb,
            },
        ) => sweep_sphere_sphere(ca, ra, motion, cb, rb),
        (
            Sphere { center, radius },
            Capsule {
                a: ca,
                b: cb,
                radius: rc,
            },
        ) => sweep_sphere_capsule(center, radius, motion, ca, cb, rc),
        (Capsule { .. }, Sphere { .. }) => sweep_symmetric(a, motion, b),
        (
            Sphere { center, radius },
            Box {
                center: bc,
                axes,
                half,
            },
        ) => sweep_sphere_box(center, radius, motion, bc, axes, half),
        (Box { .. }, Sphere { .. }) => sweep_symmetric(a, motion, b),
        (
            Box {
                center: ca,
                axes: aa,
                half: ha,
            },
            Box {
                center: cb,
                axes: ab,
                half: hb,
            },
        ) => sweep_box_box(ca, aa, ha, motion, cb, ab, hb),
        (
            Capsule {
                a: a1,
                b: b1,
                radius: r1,
            },
            Capsule {
                a: a2,
                b: b2,
                radius: r2,
            },
        ) => sweep_capsule_capsule(a1, b1, r1, motion, a2, b2, r2),
        (
            Capsule {
                a: ca,
                b: cb,
                radius,
            },
            Box { center, axes, half },
        ) => sweep_capsule_box(ca, cb, radius, motion, center, axes, half),
        (Box { .. }, Capsule { .. }) => sweep_symmetric(a, motion, b),
    }
}

fn sweep_symmetric(a: &DShape, motion: DVec3, b: &DShape) -> Option<DHit> {
    let hit = sweep_d(b, -motion, a)?;
    Some(DHit {
        fraction: hit.fraction,
        point: hit.point + motion * hit.fraction,
        normal: -hit.normal,
    })
}

fn sweep_vs_half_space(shape: &DShape, motion: DVec3, normal: DVec3, offset: f64) -> Option<DHit> {
    let approach = -motion.dot(normal);
    if approach <= 0.0 {
        return None;
    }
    let scale = shape.scale();
    let p0 = match *shape {
        DShape::Sphere { center, radius } => center - normal * radius,
        DShape::Capsule { a, b, radius } => {
            let da = normal.dot(a);
            let db = normal.dot(b);
            let seg = if (da - db).abs() <= 1e-9 * a.distance(b) {
                0.5 * (a + b)
            } else if da < db {
                a
            } else {
                b
            };
            seg - normal * radius
        }
        DShape::Box { center, axes, half } => {
            let mut p = center;
            for (col, h) in [
                (axes.x_axis, half.x),
                (axes.y_axis, half.y),
                (axes.z_axis, half.z),
            ] {
                let d = normal.dot(col);
                if d.abs() > 1e-9 {
                    p -= col * (d.signum() * h);
                }
            }
            p
        }
        DShape::HalfSpace { .. } => return None,
    };
    let dist = normal.dot(p0) - offset;
    if dist < -1e-11 * scale {
        return None;
    }
    let t = (dist / approach).max(0.0);
    if t > 1.0 {
        return None;
    }
    let raw_pt = p0 + motion * t;
    let point = raw_pt - normal * (normal.dot(raw_pt) - offset);
    Some(DHit {
        fraction: t,
        point,
        normal,
    })
}

/// Ray `(orig, dir)` against sphere `(center, r)`. Returns `(t, normal)` for
/// `0 <= t <= 1` when starting outside (or touching and moving inward) and
/// strictly entering the sphere.
fn ray_sphere_enter(orig: DVec3, dir: DVec3, center: DVec3, r: f64) -> Option<(f64, DVec3)> {
    let m = orig - center;
    let a = dir.length_squared();
    let b = m.dot(dir);
    let c = m.length_squared() - r * r;
    if a == 0.0 || b >= 0.0 {
        return None;
    }
    let eps = 1e-11 * r * r;
    if c < -eps {
        return None;
    }
    if c <= eps {
        let n = m.try_normalize()?;
        return (dir.dot(n) < 0.0).then_some((0.0, n));
    }
    let disc = b * b - a * c;
    if disc <= 0.0 {
        return None;
    }
    let t = (-b - disc.sqrt()) / a;
    if !(0.0..=1.0).contains(&t) {
        return None;
    }
    let n = (orig + dir * t - center).try_normalize()?;
    (dir.dot(n) < 0.0).then_some((t, n))
}

fn sweep_sphere_sphere(ca: DVec3, ra: f64, motion: DVec3, cb: DVec3, rb: f64) -> Option<DHit> {
    let (t, n) = ray_sphere_enter(ca, motion, cb, ra + rb)?;
    Some(DHit {
        fraction: t,
        point: cb + n * rb,
        normal: n,
    })
}

fn sweep_sphere_capsule(
    center: DVec3,
    r: f64,
    motion: DVec3,
    a: DVec3,
    b: DVec3,
    rc: f64,
) -> Option<DHit> {
    let r_sum = r + rc;
    let r_sum_sq = r_sum * r_sum;
    let closest = closest_point_on_segment(center, a, b);
    let diff0 = center - closest;
    let dist0_sq = diff0.length_squared();
    let eps = 1e-11 * r_sum_sq;
    if dist0_sq < r_sum_sq - eps {
        return None;
    }
    if dist0_sq <= r_sum_sq + eps {
        let n = diff0.try_normalize()?;
        return (motion.dot(n) < 0.0).then_some(DHit {
            fraction: 0.0,
            point: closest + n * rc,
            normal: n,
        });
    }

    let mut best: Option<DHit> = None;
    let mut consider = |hit: DHit| {
        if best.as_ref().is_none_or(|b| hit.fraction < b.fraction) {
            best = Some(hit);
        }
    };

    // Cylinder body.
    let ab = b - a;
    let ab_len_sq = ab.length_squared();
    if ab_len_sq > 1e-24 {
        let u = ab / ab_len_sq.sqrt();
        let m = center - a;
        let m_perp = m - u * m.dot(u);
        let d_perp = motion - u * motion.dot(u);
        let qa = d_perp.length_squared();
        let qb = m_perp.dot(d_perp);
        let qc = m_perp.length_squared() - r_sum_sq;
        if qa > 1e-24 && qb < 0.0 && qc >= -eps {
            let disc = qb * qb - qa * qc;
            if disc > 0.0 {
                let t = ((-qb - disc.sqrt()) / qa).max(0.0);
                if t <= 1.0 {
                    let p = center + motion * t;
                    let s = (p - a).dot(ab) / ab_len_sq;
                    if (0.0..=1.0).contains(&s) {
                        let axis_pt = a + ab * s;
                        if let Some(n) = (p - axis_pt).try_normalize()
                            && motion.dot(n) < 0.0
                        {
                            consider(DHit {
                                fraction: t,
                                point: axis_pt + n * rc,
                                normal: n,
                            });
                        }
                    }
                }
            }
        }
    }

    // Endpoint spheres.
    for end in [a, b] {
        if let Some((t, n)) = ray_sphere_enter(center, motion, end, r_sum) {
            consider(DHit {
                fraction: t,
                point: end + n * rc,
                normal: n,
            });
        }
    }
    best
}

/// Ray vs AABB `[min, max]`, returns `(t_enter, t_exit)` when the ray intersects
/// the open or closed interval in `[0, 1]`.
fn ray_aabb_interval(orig: DVec3, dir: DVec3, min: DVec3, max: DVec3) -> Option<(f64, f64)> {
    let mut t_enter = f64::NEG_INFINITY;
    let mut t_exit = f64::INFINITY;
    for i in 0..3 {
        if dir[i].abs() <= 1e-30 {
            if orig[i] < min[i] || orig[i] > max[i] {
                return None;
            }
        } else {
            let inv = 1.0 / dir[i];
            let mut t1 = (min[i] - orig[i]) * inv;
            let mut t2 = (max[i] - orig[i]) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            t_enter = t_enter.max(t1);
            t_exit = t_exit.min(t2);
            if t_enter > t_exit {
                return None;
            }
        }
    }
    (t_exit >= 0.0 && t_enter <= 1.0).then_some((t_enter, t_exit))
}

fn sweep_sphere_box(
    center: DVec3,
    r: f64,
    motion: DVec3,
    box_center: DVec3,
    axes: DMat3,
    half: DVec3,
) -> Option<DHit> {
    let inv = axes.transpose();
    let orig = inv * (center - box_center);
    let dir = inv * motion;

    let clamped0 = orig.clamp(-half, half);
    let diff0 = orig - clamped0;
    let dist0_sq = diff0.length_squared();
    let eps = 1e-11 * r * r;
    if dist0_sq < r * r - eps {
        return None;
    }
    if dist0_sq <= r * r + eps {
        let n_local = diff0.try_normalize()?;
        return (dir.dot(n_local) < 0.0).then(|| DHit {
            fraction: 0.0,
            point: box_center + axes * clamped0,
            normal: axes * n_local,
        });
    }

    // Quick bounding reject against the expanded box.
    let pad = DVec3::splat(r * (1.0 + 1e-7));
    ray_aabb_interval(orig, dir, -half - pad, half + pad)?;

    let mut best: Option<(f64, DVec3, DVec3)> = None;
    let mut consider = |t: f64, pt: DVec3, n: DVec3| {
        if dir.dot(n) < 0.0 && best.is_none_or(|(bt, _, _)| t < bt) {
            best = Some((t, pt, n));
        }
    };

    // 6 face rectangles.
    for i in 0..3 {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        for s in [-1.0_f64, 1.0] {
            if dir[i] * s >= 0.0 {
                continue;
            }
            let plane = s * (half[i] + r);
            let t = (plane - orig[i]) / dir[i];
            if !(0.0..=1.0).contains(&t) {
                continue;
            }
            let p = orig + dir * t;
            if p[j].abs() <= half[j] && p[k].abs() <= half[k] {
                let mut n = DVec3::ZERO;
                n[i] = s;
                let mut pt = p;
                pt[i] = s * half[i];
                consider(t, pt, n);
            }
        }
    }

    // 12 edge cylinders.
    for i in 0..3 {
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        let qa = dir[j] * dir[j] + dir[k] * dir[k];
        if qa <= 1e-24 {
            continue;
        }
        for sj in [-1.0_f64, 1.0] {
            for sk in [-1.0_f64, 1.0] {
                let mj = orig[j] - sj * half[j];
                let mk = orig[k] - sk * half[k];
                let qb = mj * dir[j] + mk * dir[k];
                let qc = mj * mj + mk * mk - r * r;
                if qb >= 0.0 || qc < -eps {
                    continue;
                }
                let disc = qb * qb - qa * qc;
                if disc <= 0.0 {
                    continue;
                }
                let t = ((-qb - disc.sqrt()) / qa).max(0.0);
                if t > 1.0 {
                    continue;
                }
                let p = orig + dir * t;
                if p[i].abs() <= half[i] {
                    let mut pt = p;
                    pt[j] = sj * half[j];
                    pt[k] = sk * half[k];
                    if let Some(n) = (p - pt).try_normalize() {
                        consider(t, pt, n);
                    }
                }
            }
        }
    }

    // 8 corner spheres.
    for sx in [-1.0_f64, 1.0] {
        for sy in [-1.0_f64, 1.0] {
            for sz in [-1.0_f64, 1.0] {
                let corner = DVec3::new(sx * half.x, sy * half.y, sz * half.z);
                if let Some((t, n)) = ray_sphere_enter(orig, dir, corner, r) {
                    consider(t, corner, n);
                }
            }
        }
    }

    let (t, pt_local, n_local) = best?;
    Some(DHit {
        fraction: t,
        point: box_center + axes * pt_local,
        normal: axes * n_local,
    })
}

fn sweep_box_box(
    ca: DVec3,
    aa: DMat3,
    ha: DVec3,
    motion: DVec3,
    cb: DVec3,
    ab: DMat3,
    hb: DVec3,
) -> Option<DHit> {
    let scale = ha.max_element().max(hb.max_element());
    let m_len = motion.length();
    let eps_pos = 1e-11 * scale;
    let eps_v = 1e-12 * m_len;
    // Time tie tolerance for choosing the shallowest-entering face at a seam corner.
    let t_tie = (1e-9 * scale / m_len).clamp(1e-12, 1e-6);

    let cols_a = [aa.x_axis, aa.y_axis, aa.z_axis];
    let cols_b = [ab.x_axis, ab.y_axis, ab.z_axis];
    let diff = ca - cb;

    let mut t_enter = f64::NEG_INFINITY;
    let mut t_exit = f64::INFINITY;
    let mut best_normal = DVec3::ZERO;
    let mut best_idx = usize::MAX;
    let mut best_approach = f64::INFINITY;

    let mut axes_list = [(DVec3::ZERO, 0usize); 15];
    let mut axis_count = 0;
    for (i, u) in cols_a.into_iter().enumerate() {
        axes_list[axis_count] = (u, i);
        axis_count += 1;
    }
    for (i, u) in cols_b.into_iter().enumerate() {
        axes_list[axis_count] = (u, 3 + i);
        axis_count += 1;
    }
    for (i, ua) in cols_a.into_iter().enumerate() {
        for (j, ub) in cols_b.into_iter().enumerate() {
            let c = ua.cross(ub);
            if c.length_squared() > 1e-20 {
                axes_list[axis_count] = (c.normalize(), 6 + i * 3 + j);
                axis_count += 1;
            }
        }
    }

    for &(u, idx) in &axes_list[..axis_count] {
        let ra = aa.x_axis.dot(u).abs() * ha.x
            + aa.y_axis.dot(u).abs() * ha.y
            + aa.z_axis.dot(u).abs() * ha.z;
        let rb = ab.x_axis.dot(u).abs() * hb.x
            + ab.y_axis.dot(u).abs() * hb.y
            + ab.z_axis.dot(u).abs() * hb.z;
        let r = ra + rb;
        let d = diff.dot(u);
        let v = motion.dot(u);

        if v.abs() <= eps_v {
            // Stationary along this axis: boundary contact never enters the interior.
            if d.abs() >= r - eps_pos {
                return None;
            }
            continue;
        }

        let (t1, t2, n) = if v > 0.0 {
            ((-r - d) / v, (r - d) / v, -u)
        } else {
            ((r - d) / v, (-r - d) / v, u)
        };
        let approach = v.abs();
        t_exit = t_exit.min(t2);

        if t1 > t_enter + t_tie {
            t_enter = t1;
            best_normal = n;
            best_idx = idx;
            best_approach = approach;
        } else if (t1 - t_enter).abs() <= t_tie {
            // Tie at an edge or corner: prefer face normals over edge-edge axes,
            // and among faces prefer the smallest penetration speed (so flat floor
            // seams produce the floor normal rather than a sideways wall normal).
            let is_face = idx < 6;
            let best_is_face = best_idx < 6;
            let better =
                (is_face && !best_is_face) || (is_face == best_is_face && approach < best_approach);
            if better {
                t_enter = t_enter.max(t1);
                best_normal = n;
                best_idx = idx;
                best_approach = approach;
            }
        }

        if t_enter >= t_exit - 1e-12 {
            return None;
        }
    }

    if best_idx == usize::MAX || t_enter >= t_exit - 1e-12 || t_exit <= 0.0 || t_enter > 1.0 {
        return None;
    }
    // Overlapping at t = 0.
    if t_enter < -t_tie {
        return None;
    }
    let t = t_enter.max(0.0);
    let ca_hit = ca + motion * t;
    let point = box_box_contact_point(
        DBox {
            center: ca_hit,
            axes: aa,
            half: ha,
        },
        DBox {
            center: cb,
            axes: ab,
            half: hb,
        },
        best_normal,
        best_idx,
    );
    Some(DHit {
        fraction: t,
        point,
        normal: best_normal,
    })
}

#[derive(Clone, Copy)]
struct DBox {
    center: DVec3,
    axes: DMat3,
    half: DVec3,
}

/// Contact point between touching OBBs `a` and `b` along `normal` (from `b` to `a`).
fn box_box_contact_point(a: DBox, b: DBox, normal: DVec3, axis_idx: usize) -> DVec3 {
    if axis_idx >= 6 {
        let edge_a = (axis_idx - 6) / 3;
        let edge_b = (axis_idx - 6) % 3;
        let (a0, a1) = box_support_edge(a.center, a.axes, a.half, -normal, edge_a);
        let (b0, b1) = box_support_edge(b.center, b.axes, b.half, normal, edge_b);
        let (pa, pb) = closest_points_segments(a0, a1, b0, b1);
        return 0.5 * (pa + pb);
    }
    if axis_idx < 3 {
        // Reference face is on A (pointing along -normal); clip B's incident face.
        let ref_axis = axis_idx;
        let ref_sign = if a.axes.col(ref_axis).dot(-normal) >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let inc = box_incident_face(b.center, b.axes, b.half, normal);
        clip_quad_to_box_face(a.center, a.axes, a.half, ref_axis, ref_sign, &inc)
    } else {
        // Reference face is on B (pointing along +normal); clip A's incident face.
        let ref_axis = axis_idx - 3;
        let ref_sign = if b.axes.col(ref_axis).dot(normal) >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let inc = box_incident_face(a.center, a.axes, a.half, -normal);
        clip_quad_to_box_face(b.center, b.axes, b.half, ref_axis, ref_sign, &inc)
    }
}

fn box_support_edge(
    center: DVec3,
    axes: DMat3,
    half: DVec3,
    dir: DVec3,
    edge_axis: usize,
) -> (DVec3, DVec3) {
    let mut mid = center;
    for i in 0..3 {
        if i != edge_axis {
            let col = axes.col(i);
            let s = if col.dot(dir) >= 0.0 { 1.0 } else { -1.0 };
            mid += col * (s * half[i]);
        }
    }
    let ext = axes.col(edge_axis) * half[edge_axis];
    (mid - ext, mid + ext)
}

fn box_incident_face(center: DVec3, axes: DMat3, half: DVec3, dir: DVec3) -> [DVec3; 4] {
    let mut best_i = 0;
    let mut best_dot = -1.0;
    for i in 0..3 {
        let d = axes.col(i).dot(dir).abs();
        if d > best_dot {
            best_dot = d;
            best_i = i;
        }
    }
    let s = if axes.col(best_i).dot(dir) >= 0.0 {
        1.0
    } else {
        -1.0
    };
    let j = (best_i + 1) % 3;
    let k = (best_i + 2) % 3;
    let fc = center + axes.col(best_i) * (s * half[best_i]);
    let ej = axes.col(j) * half[j];
    let ek = axes.col(k) * half[k];
    [fc - ej - ek, fc + ej - ek, fc + ej + ek, fc - ej + ek]
}

fn clip_quad_to_box_face(
    center: DVec3,
    axes: DMat3,
    half: DVec3,
    ref_axis: usize,
    ref_sign: f64,
    quad: &[DVec3; 4],
) -> DVec3 {
    let j = (ref_axis + 1) % 3;
    let k = (ref_axis + 2) % 3;
    let inv = axes.transpose();
    let mut poly = Vec::with_capacity(8);
    for &p in quad {
        poly.push(inv * (p - center));
    }
    for (axis, limit) in [(j, half[j]), (k, half[k])] {
        for side in [-1.0_f64, 1.0] {
            if poly.is_empty() {
                break;
            }
            let mut next = Vec::with_capacity(poly.len() + 1);
            let n = poly.len();
            for idx in 0..n {
                let a = poly[idx];
                let b = poly[(idx + 1) % n];
                let da = side * a[axis] - limit;
                let db = side * b[axis] - limit;
                if da <= 0.0 {
                    next.push(a);
                }
                if (da <= 0.0) != (db <= 0.0) {
                    let t = da / (da - db);
                    next.push(a + (b - a) * t);
                }
            }
            poly = next;
        }
    }
    let mut avg = if poly.is_empty() {
        let sum: DVec3 = quad.iter().map(|&p| inv * (p - center)).sum();
        (sum * 0.25).clamp(-half, half)
    } else {
        // Only keep vertices that actually touch the reference face plane
        // (for a tilted box hitting by a corner or edge, the other vertices
        // of the incident face are far off the plane).
        let signed_gap = |p: DVec3| ref_sign * p[ref_axis] - half[ref_axis];
        let min_gap = poly
            .iter()
            .map(|&p| signed_gap(p))
            .fold(f64::INFINITY, f64::min);
        let tol = 1e-4 * half.max_element().max(1e-6);
        let mut sum = DVec3::ZERO;
        let mut count = 0usize;
        for &p in &poly {
            if signed_gap(p) <= min_gap + tol {
                sum += p;
                count += 1;
            }
        }
        if count > 0 {
            sum / count as f64
        } else {
            poly[0]
        }
    };
    avg[ref_axis] = ref_sign * half[ref_axis];
    center + axes * avg
}

// ---------------------------------------------------------------------------
// Conservative advancement (Capsule vs Capsule, Capsule vs Box)
// ---------------------------------------------------------------------------

fn sweep_capsule_capsule(
    a1: DVec3,
    b1: DVec3,
    r1: f64,
    motion: DVec3,
    a2: DVec3,
    b2: DVec3,
    r2: f64,
) -> Option<DHit> {
    let r_sum = r1 + r2;
    let shape_a = DShape::Capsule {
        a: a1,
        b: b1,
        radius: r1,
    };
    let shape_b = DShape::Capsule {
        a: a2,
        b: b2,
        radius: r2,
    };
    let scale = shape_a.scale().max(shape_b.scale());
    conservative_advance(&shape_a, &shape_b, motion, r_sum, r2, scale, |t| {
        let off = motion * t;
        let (pa, pb) = closest_points_segments(a1 + off, b1 + off, a2, b2);
        (pa, pb, pa.distance(pb))
    })
}

fn sweep_capsule_box(
    a: DVec3,
    b: DVec3,
    radius: f64,
    motion: DVec3,
    box_center: DVec3,
    axes: DMat3,
    half: DVec3,
) -> Option<DHit> {
    let shape_a = DShape::Capsule { a, b, radius };
    let shape_b = DShape::Box {
        center: box_center,
        axes,
        half,
    };
    let scale = shape_a.scale().max(shape_b.scale());
    let inv = axes.transpose();
    let la = inv * (a - box_center);
    let lb = inv * (b - box_center);
    let lmotion = inv * motion;
    conservative_advance(&shape_a, &shape_b, motion, radius, 0.0, scale, |t| {
        let off = lmotion * t;
        let (pa_l, pb_l, dist) = gjk_distance_segment_aabb(la + off, lb + off, half);
        (box_center + axes * pa_l, box_center + axes * pb_l, dist)
    })
}

/// Conservative advancement between core polyhedra expanded by `r_sum`, where
/// `b` has radius `r_b` and `core_closest(t)` returns `(pa, pb, dist)`.
fn conservative_advance(
    shape_a: &DShape,
    shape_b: &DShape,
    motion: DVec3,
    r_sum: f64,
    r_b: f64,
    scale: f64,
    mut core_closest: impl FnMut(f64) -> (DVec3, DVec3, f64),
) -> Option<DHit> {
    let m_len = motion.length();
    let eps_dist = (1e-9 * scale).max(1e-12 * m_len);
    let eps_overlap = 1e-10 * scale;

    // Bounding-box sweep rejects misses and jumps straight to near contact for long motions.
    let (a_min, a_max) = shape_a.bounds();
    let (b_min, b_max) = shape_b.bounds();
    let a_center = 0.5 * (a_min + a_max);
    let a_half = 0.5 * (a_max - a_min);
    let pad = DVec3::splat(1e-7 * scale);
    let (t_aabb, _) =
        ray_aabb_interval(a_center, motion, b_min - a_half - pad, b_max + a_half + pad)?;

    // Only test initial overlap or exact touching when the AABBs already touch at t = 0.
    let mut t = if t_aabb <= 0.0 {
        let (pa0, pb0, dist0) = core_closest(0.0);
        let gap0 = dist0 - r_sum;
        if gap0 < -eps_overlap {
            return None;
        }
        if gap0 <= eps_dist {
            let n = (pa0 - pb0).try_normalize()?;
            return (motion.dot(n) < -1e-12 * m_len).then_some(DHit {
                fraction: 0.0,
                point: pb0 + n * r_b,
                normal: n,
            });
        }
        0.0
    } else {
        t_aabb
    };

    const MAX_ITERS: usize = 128;
    for _ in 0..MAX_ITERS {
        let (pa, pb, dist) = core_closest(t);
        let gap = dist - r_sum;
        let n = (pa - pb).try_normalize()?;
        let approach = -motion.dot(n);
        if approach <= 0.0 {
            return None;
        }
        if gap <= eps_dist {
            // Guard against a grazing pass along an edge or surface: confirm
            // the motion genuinely enters rather than skimming tangentially.
            if approach < 1e-2 * m_len {
                let dt_est = (gap.max(0.0) / approach).max(1e-11 * scale / m_len);
                let probe_dt = (2.5 * dt_est).min(1.0 - t);
                if probe_dt > 0.0 {
                    let (_, _, probe_dist) = core_closest(t + probe_dt);
                    if probe_dist >= r_sum - 1e-11 * scale {
                        t += probe_dt;
                        if t >= 1.0 {
                            return None;
                        }
                        continue;
                    }
                } else {
                    return None;
                }
            }
            return Some(DHit {
                fraction: t,
                point: pb + n * r_b,
                normal: n,
            });
        }
        let dt = gap / approach;
        let t_next = t + dt;
        if t_next > 1.0 {
            return None;
        }
        if t_next == t {
            return Some(DHit {
                fraction: t,
                point: pb + n * r_b,
                normal: n,
            });
        }
        t = t_next;
    }

    let (pa, pb, dist) = core_closest(t);
    let gap = dist - r_sum;
    let n = (pa - pb).try_normalize()?;
    let approach = -motion.dot(n);
    if gap <= 1e-5 * scale && approach > 1e-6 * m_len {
        Some(DHit {
            fraction: t,
            point: pb + n * r_b,
            normal: n,
        })
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// GJK distance: segment vs AABB [-half, half]
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct SupportPt {
    v: DVec3,
    a: DVec3,
    b: DVec3,
}

fn support_segment_aabb(a: DVec3, b: DVec3, half: DVec3, dir: DVec3) -> SupportPt {
    let pa = if dir.dot(a) >= dir.dot(b) { a } else { b };
    let pb = DVec3::new(
        if dir.x > 0.0 { -half.x } else { half.x },
        if dir.y > 0.0 { -half.y } else { half.y },
        if dir.z > 0.0 { -half.z } else { half.z },
    );
    SupportPt {
        v: pa - pb,
        a: pa,
        b: pb,
    }
}

/// Exact closest points `(p_seg, p_box, dist)` between segment `a..b` and AABB
/// `[-half, half]`. Returns `dist = 0.0` if they intersect.
fn gjk_distance_segment_aabb(a: DVec3, b: DVec3, half: DVec3) -> (DVec3, DVec3, f64) {
    let seg = b - a;
    let seg_len_sq = seg.length_squared();
    if seg_len_sq <= 1e-30 {
        let pb = a.clamp(-half, half);
        return (a, pb, a.distance(pb));
    }
    // Closed form when the segment is parallel to a box axis (e.g., an upright
    // capsule against a flat box).
    let tol = 1e-28 * seg_len_sq;
    let aligned = if seg.x * seg.x <= tol && seg.z * seg.z <= tol {
        Some(1usize)
    } else if seg.y * seg.y <= tol && seg.z * seg.z <= tol {
        Some(0usize)
    } else if seg.x * seg.x <= tol && seg.y * seg.y <= tol {
        Some(2usize)
    } else {
        None
    };
    if let Some(axis) = aligned {
        let mid = 0.5 * (a + b);
        let mut pa = mid;
        let mut pb = mid.clamp(-half, half);
        let (lo, hi) = if a[axis] <= b[axis] {
            (a[axis], b[axis])
        } else {
            (b[axis], a[axis])
        };
        let h = half[axis];
        if hi < -h {
            pa[axis] = hi;
            pb[axis] = -h;
        } else if lo > h {
            pa[axis] = lo;
            pb[axis] = h;
        } else {
            let m = 0.5 * (lo.max(-h) + hi.min(h));
            pa[axis] = m;
            pb[axis] = m;
        }
        return (pa, pb, pa.distance(pb));
    }

    let scale = half.max_element().max(seg_len_sq.sqrt()).max(1e-12);
    let scale_sq = scale * scale;

    // Start from the segment midpoint toward the box center.
    let mut dir = -(0.5 * (a + b));
    if dir.length_squared() <= 1e-30 * scale_sq {
        dir = DVec3::X;
    }
    let p0 = support_segment_aabb(a, b, half, dir);
    let mut simplex = [p0; 4];
    let mut count = 1usize;

    for _ in 0..64 {
        let (closest, new_count, new_simplex, pa, pb) = simplex_closest(&simplex[..count]);
        count = new_count;
        simplex[..count].copy_from_slice(&new_simplex[..count]);

        let dist_sq = closest.length_squared();
        if dist_sq <= 1e-24 * scale_sq {
            return (pa, pb, 0.0);
        }
        let search = -closest;
        let w = support_segment_aabb(a, b, half, search);
        // Duality gap: closest·(closest - w) == 0 at the exact optimum.
        let gap = dist_sq - closest.dot(w.v);
        if gap <= 1e-13 * dist_sq.max(1e-24 * scale_sq) {
            return (pa, pb, dist_sq.sqrt());
        }
        if simplex[..count]
            .iter()
            .any(|s| s.v.distance_squared(w.v) <= 1e-26 * scale_sq)
        {
            return (pa, pb, dist_sq.sqrt());
        }
        if count == 4 {
            return (pa, pb, dist_sq.sqrt());
        }
        simplex[count] = w;
        count += 1;
    }

    let (closest, _, _, pa, pb) = simplex_closest(&simplex[..count]);
    (pa, pb, closest.length())
}

fn simplex_closest(s: &[SupportPt]) -> (DVec3, usize, [SupportPt; 4], DVec3, DVec3) {
    let dummy = s[0];
    let mut out = [dummy; 4];
    match s.len() {
        1 => {
            out[0] = s[0];
            (s[0].v, 1, out, s[0].a, s[0].b)
        }
        2 => {
            let (a, b) = (s[0], s[1]);
            let ab = b.v - a.v;
            let len_sq = ab.length_squared();
            if len_sq <= 1e-30 {
                out[0] = a;
                return (a.v, 1, out, a.a, a.b);
            }
            let t = -a.v.dot(ab) / len_sq;
            if t <= 0.0 {
                out[0] = a;
                (a.v, 1, out, a.a, a.b)
            } else if t >= 1.0 {
                out[0] = b;
                (b.v, 1, out, b.a, b.b)
            } else {
                let u = 1.0 - t;
                out[0] = a;
                out[1] = b;
                (
                    a.v * u + b.v * t,
                    2,
                    out,
                    a.a * u + b.a * t,
                    a.b * u + b.b * t,
                )
            }
        }
        3 => triangle_closest(s[0], s[1], s[2]),
        _ => tetrahedron_closest(s[0], s[1], s[2], s[3]),
    }
}

/// Closest point to the origin on triangle `(a, b, c)`, returning the minimal
/// supporting sub-simplex and witness points.
fn triangle_closest(
    a: SupportPt,
    b: SupportPt,
    c: SupportPt,
) -> (DVec3, usize, [SupportPt; 4], DVec3, DVec3) {
    let mut out = [a; 4];
    let ab = b.v - a.v;
    let ac = c.v - a.v;
    let ap = -a.v;

    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        out[0] = a;
        return (a.v, 1, out, a.a, a.b);
    }

    let bp = -b.v;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        out[0] = b;
        return (b.v, 1, out, b.a, b.b);
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let u = 1.0 - v;
        out[0] = a;
        out[1] = b;
        return (
            a.v * u + b.v * v,
            2,
            out,
            a.a * u + b.a * v,
            a.b * u + b.b * v,
        );
    }

    let cp = -c.v;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        out[0] = c;
        return (c.v, 1, out, c.a, c.b);
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let u = 1.0 - w;
        out[0] = a;
        out[1] = c;
        return (
            a.v * u + c.v * w,
            2,
            out,
            a.a * u + c.a * w,
            a.b * u + c.b * w,
        );
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let v = 1.0 - w;
        out[0] = b;
        out[1] = c;
        return (
            b.v * v + c.v * w,
            2,
            out,
            b.a * v + c.a * w,
            b.b * v + c.b * w,
        );
    }

    let sum = va + vb + vc;
    if sum.abs() <= 1e-30 {
        out[0] = a;
        return (a.v, 1, out, a.a, a.b);
    }
    let denom = 1.0 / sum;
    let v = vb * denom;
    let w = vc * denom;
    let u = 1.0 - v - w;
    out[0] = a;
    out[1] = b;
    out[2] = c;
    (
        a.v * u + b.v * v + c.v * w,
        3,
        out,
        a.a * u + b.a * v + c.a * w,
        a.b * u + b.b * v + c.b * w,
    )
}

fn tetrahedron_closest(
    a: SupportPt,
    b: SupportPt,
    c: SupportPt,
    d: SupportPt,
) -> (DVec3, usize, [SupportPt; 4], DVec3, DVec3) {
    let faces = [(a, b, c, d), (a, c, d, b), (a, d, b, c), (b, d, c, a)];
    let mut best: Option<(f64, DVec3, usize, [SupportPt; 4], DVec3, DVec3)> = None;
    let mut outside_any = false;

    for (p, q, r, opp) in faces {
        let n = (q.v - p.v).cross(r.v - p.v);
        let sign_opp = (opp.v - p.v).dot(n);
        let sign_orig = (-p.v).dot(n);
        // Origin is on the outside of face (p, q, r) if opposite to `opp`.
        if sign_orig * sign_opp <= 0.0 {
            outside_any = true;
            let (pt, cnt, sub, pa, pb) = triangle_closest(p, q, r);
            let d2 = pt.length_squared();
            if best.is_none_or(|b| d2 < b.0) {
                best = Some((d2, pt, cnt, sub, pa, pb));
            }
        }
    }

    if !outside_any {
        // Origin is strictly inside the tetrahedron.
        let pa = 0.25 * (a.a + b.a + c.a + d.a);
        let pb = 0.25 * (a.b + b.b + c.b + d.b);
        return (DVec3::ZERO, 4, [a, b, c, d], pa, pb);
    }

    let (_, pt, cnt, sub, pa, pb) = best.expect("outside at least one face");
    (pt, cnt, sub, pa, pb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Shape3D;
    use glam::{Affine3, Mat3, Quat, vec3};

    fn box_at(center: Vec3, half: Vec3, rot: Quat) -> WorldShape3D {
        WorldShape3D::Box {
            center,
            axes: Mat3::from_quat(rot.normalize()),
            half,
        }
    }

    fn sphere_at(center: Vec3, radius: f32) -> WorldShape3D {
        WorldShape3D::Sphere { center, radius }
    }

    fn capsule_at(center: Vec3, radius: f32, half_seg: f32, rot: Quat) -> WorldShape3D {
        let up = rot.normalize() * Vec3::Y * half_seg;
        WorldShape3D::Capsule {
            a: center - up,
            b: center + up,
            radius,
        }
    }

    fn half_space(normal: Vec3, point: Vec3) -> WorldShape3D {
        let n = normal.normalize();
        WorldShape3D::HalfSpace {
            normal: n,
            offset: n.dot(point),
        }
    }

    /// Simple, slow support function for an independent GJK overlap oracle.
    fn support_world(shape: &WorldShape3D, dir: DVec3) -> DVec3 {
        let u = dir.try_normalize().unwrap_or(DVec3::X);
        match *shape {
            WorldShape3D::Sphere { center, radius } => center.as_dvec3() + u * f64::from(radius),
            WorldShape3D::Capsule { a, b, radius } => {
                let (a, b) = (a.as_dvec3(), b.as_dvec3());
                let end = if u.dot(a) >= u.dot(b) { a } else { b };
                end + u * f64::from(radius)
            }
            WorldShape3D::Box { center, axes, half } => {
                let (c, h) = (center.as_dvec3(), half.as_dvec3());
                let mut p = c;
                for (col, ext) in [
                    (axes.x_axis.as_dvec3(), h.x),
                    (axes.y_axis.as_dvec3(), h.y),
                    (axes.z_axis.as_dvec3(), h.z),
                ] {
                    p += col * if u.dot(col) >= 0.0 { ext } else { -ext };
                }
                p
            }
            WorldShape3D::HalfSpace { .. } => DVec3::ZERO,
        }
    }

    /// Independent slow overlap check using generic support GJK (no closed forms
    /// or SAT), plus exact half-space support check.
    fn slow_overlaps(a: &WorldShape3D, b: &WorldShape3D) -> bool {
        if let WorldShape3D::HalfSpace { normal, offset } = *b {
            let n = normal.as_dvec3().normalize();
            let deepest = support_world(a, -n);
            return n.dot(deepest) < f64::from(offset) - 1e-6;
        }
        if let WorldShape3D::HalfSpace { .. } = *a {
            return slow_overlaps(b, a);
        }
        let sup = |dir: DVec3| {
            let pa = support_world(a, dir);
            let pb = support_world(b, -dir);
            SupportPt {
                v: pa - pb,
                a: pa,
                b: pb,
            }
        };
        let mut simplex = [sup(DVec3::X); 4];
        let mut count = 1usize;
        for _ in 0..80 {
            let (closest, new_count, new_simplex, _, _) = simplex_closest(&simplex[..count]);
            count = new_count;
            simplex[..count].copy_from_slice(&new_simplex[..count]);
            let d2 = closest.length_squared();
            if d2 <= 1e-12 {
                return true;
            }
            let w = sup(-closest);
            if closest.dot(w.v) >= 0.0 && d2 - closest.dot(w.v) <= 1e-10 * d2.max(1.0) {
                return false;
            }
            if simplex[..count]
                .iter()
                .any(|s| s.v.distance_squared(w.v) <= 1e-14)
            {
                return false;
            }
            if count == 4 {
                return true;
            }
            simplex[count] = w;
            count += 1;
        }
        false
    }

    /// Independent point-in-shape check used to verify contact points lie on both
    /// surfaces and that shapes do not overlap before the reported hit fraction.
    fn signed_dist_point(shape: &WorldShape3D, p: Vec3) -> f32 {
        match *shape {
            WorldShape3D::Sphere { center, radius } => p.distance(center) - radius,
            WorldShape3D::Capsule { a, b, radius } => {
                let c =
                    closest_point_on_segment(p.as_dvec3(), a.as_dvec3(), b.as_dvec3()).as_vec3();
                p.distance(c) - radius
            }
            WorldShape3D::Box { center, axes, half } => {
                let local = axes.transpose() * (p - center);
                let q = local.abs() - half;
                q.max(Vec3::ZERO).length() + q.max_element().min(0.0)
            }
            WorldShape3D::HalfSpace { normal, offset } => normal.dot(p) - offset,
        }
    }

    /// Slow bisection oracle: finds the first `t in [0, 1]` where `a.moved(m * t)`
    /// overlaps `b` by sampling `N` steps and bisecting the first overlapping
    /// interval.
    fn slow_sweep_fraction(a: &WorldShape3D, motion: Vec3, b: &WorldShape3D) -> Option<f32> {
        if slow_overlaps(a, b) {
            return None;
        }
        let steps = 100;
        let mut prev_t = 0.0f32;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            if slow_overlaps(&a.moved(motion * t), b) {
                let (mut lo, mut hi) = (prev_t, t);
                for _ in 0..24 {
                    let mid = 0.5 * (lo + hi);
                    if slow_overlaps(&a.moved(motion * mid), b) {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                return Some(0.5 * (lo + hi));
            }
            prev_t = t;
        }
        None
    }

    struct Rng(u64);
    impl Rng {
        fn next_u32(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 32) as u32
        }
        fn f32(&mut self) -> f32 {
            self.next_u32() as f32 / u32::MAX as f32
        }
        fn range(&mut self, lo: f32, hi: f32) -> f32 {
            lo + (hi - lo) * self.f32()
        }
        fn vec3(&mut self, lo: f32, hi: f32) -> Vec3 {
            vec3(self.range(lo, hi), self.range(lo, hi), self.range(lo, hi))
        }
        fn quat(&mut self) -> Quat {
            let axis = self.vec3(-1.0, 1.0).try_normalize().unwrap_or(Vec3::Y);
            Quat::from_axis_angle(axis, self.range(0.0, std::f32::consts::TAU))
        }
        fn finite_shape(&mut self, center: Vec3) -> WorldShape3D {
            match self.next_u32() % 3 {
                0 => box_at(
                    center,
                    vec3(
                        self.range(0.2, 1.2),
                        self.range(0.2, 1.2),
                        self.range(0.2, 1.2),
                    ),
                    self.quat(),
                ),
                1 => sphere_at(center, self.range(0.2, 1.0)),
                _ => capsule_at(
                    center,
                    self.range(0.15, 0.7),
                    self.range(0.0, 1.0),
                    self.quat(),
                ),
            }
        }
    }

    #[test]
    fn random_shapes_match_slow_check_and_penetration_separates() {
        let mut rng = Rng(0x5EED_3D01);
        let mut hits = 0;
        let mut overlaps = 0;

        for case in 0..400 {
            let pos_a = rng.vec3(-2.5, 2.5);
            let a = rng.finite_shape(pos_a);
            let b = if case % 10 == 0 {
                let n = rng.vec3(-1.0, 1.0);
                let p = rng.vec3(-1.0, 1.0);
                half_space(n, p)
            } else {
                let pos_b = rng.vec3(-2.5, 2.5);
                rng.finite_shape(pos_b)
            };

            if let Some((n, depth)) = penetration(&a, &b) {
                overlaps += 1;
                assert!((n.length() - 1.0).abs() < 1e-4, "case {case}: {n}");
                assert!(depth > 0.0, "case {case}: {depth}");
                // Pushing out by `depth` plus a tiny epsilon must separate them.
                let out = a.moved(n * (depth + 1e-3));
                assert!(
                    penetration(&out, &b).is_none(),
                    "case {case}: still overlapping after pushout: a={a:?} b={b:?} n={n} depth={depth}"
                );
                // Pushing out by slightly less than `depth` must still overlap (shortest way).
                if depth > 5e-3 {
                    let almost = a.moved(n * (depth - 2e-3));
                    assert!(
                        penetration(&almost, &b).is_some(),
                        "case {case}: pushout was too large: a={a:?} b={b:?} n={n} depth={depth}"
                    );
                }
                // Symmetry of penetration.
                let (nb, db) = penetration(&b, &a).expect("symmetric overlap");
                assert!(
                    (db - depth).abs() < 1e-3,
                    "case {case}: asymmetric depth {depth} vs {db}"
                );
                assert!((nb.length() - 1.0).abs() < 1e-4);
                // Sweep must return None when already overlapping.
                assert!(sweep(&a, rng.vec3(-4.0, 4.0), &b).is_none());
                continue;
            }

            // Aim generally toward b so many cases actually collide.
            let target = match b {
                WorldShape3D::Box { center, .. } | WorldShape3D::Sphere { center, .. } => center,
                WorldShape3D::Capsule { a: ca, b: cb, .. } => 0.5 * (ca + cb),
                WorldShape3D::HalfSpace { normal, offset } => normal * offset,
            };
            let a_center = match a {
                WorldShape3D::Box { center, .. } | WorldShape3D::Sphere { center, .. } => center,
                WorldShape3D::Capsule { a: ca, b: cb, .. } => 0.5 * (ca + cb),
                WorldShape3D::HalfSpace { .. } => Vec3::ZERO,
            };
            let motion = (target - a_center) * rng.range(0.5, 2.0) + rng.vec3(-1.5, 1.5);
            let fast = sweep(&a, motion, &b);
            let slow = slow_sweep_fraction(&a, motion, &b);

            match (fast, slow) {
                (Some(h), Some(st)) => {
                    hits += 1;
                    assert!(
                        (h.fraction - st).abs() < 2e-3,
                        "case {case}: fraction {} vs slow {st}, a={a:?} b={b:?} m={motion:?}",
                        h.fraction
                    );
                    assert!((h.normal.length() - 1.0).abs() < 1e-4);
                    assert!(motion.dot(h.normal) < 0.0);
                    // Contact point lies on the surface of both shapes at impact.
                    let da = signed_dist_point(&a.moved(motion * h.fraction), h.point).abs();
                    let db = signed_dist_point(&b, h.point).abs();
                    assert!(
                        da < 2e-2 && db < 2e-2,
                        "case {case}: contact point off surface da={da} db={db} hit={h:?} a={a:?} b={b:?}"
                    );
                    // Symmetry of sweep (for finite b).
                    if !matches!(b, WorldShape3D::HalfSpace { .. }) {
                        let sym = sweep(&b, -motion, &a).expect("symmetric hit");
                        assert!(
                            (sym.fraction - h.fraction).abs() < 2e-3,
                            "case {case}: symmetric fraction {} vs {}",
                            sym.fraction,
                            h.fraction
                        );
                        assert!(
                            (sym.normal + h.normal).length() < 2e-2,
                            "case {case}: symmetric normal {} vs {}",
                            sym.normal,
                            h.normal
                        );
                    }
                }
                (None, None) => {}
                (Some(h), None) => {
                    // Acceptable only if the fast hit was a razor-thin graze thinner than
                    // one 1/200 sample step.
                    let after = a.moved(motion * (h.fraction + 1e-3).min(1.0));
                    let pen = penetration(&after, &b).map_or(0.0, |(_, d)| d);
                    assert!(
                        pen < 5e-3,
                        "case {case}: false positive hit {h:?}, pen={pen}, a={a:?} b={b:?} m={motion:?}"
                    );
                }
                (None, Some(st)) => {
                    panic!("case {case}: missed hit at {st}: a={a:?} b={b:?} m={motion:?}");
                }
            }
        }
        assert!(hits > 80, "expected many hits, got {hits}");
        assert!(overlaps > 25, "expected many overlaps, got {overlaps}");
    }

    #[test]
    fn flat_seam_between_two_boxes_never_gives_sideways_normal() {
        let floor1 = box_at(vec3(-5.0, -0.5, 0.0), vec3(5.0, 0.5, 5.0), Quat::IDENTITY);
        let floor2 = box_at(vec3(5.0, -0.5, 0.0), vec3(5.0, 0.5, 5.0), Quat::IDENTITY);

        // Test box, sphere, and capsule sliding horizontally across the seam at
        // exact contact (margin 0) and at safe_margin (0.001), both purely
        // horizontal and with gravity.
        let shapes = [
            box_at(vec3(-0.6, 1.0, 0.0), vec3(0.5, 1.0, 0.5), Quat::IDENTITY),
            box_at(
                vec3(-0.6, 1.0, 0.0),
                vec3(0.5, 1.0, 0.5),
                Quat::from_rotation_y(0.4),
            ),
            sphere_at(vec3(-0.1, 0.5, 0.0), 0.5),
            capsule_at(vec3(-0.1, 1.0, 0.0), 0.5, 0.5, Quat::IDENTITY),
            // Horizontal capsule lying along X.
            capsule_at(
                vec3(-0.6, 0.5, 0.0),
                0.5,
                0.5,
                Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            ),
        ];

        for (i, base) in shapes.into_iter().enumerate() {
            for margin in [0.0f32, 1e-5, 0.001] {
                let s = base.moved(vec3(0.0, margin, 0.0));
                // Purely horizontal motion must never hit floor2.
                let hit = sweep(&s, vec3(2.0, 0.0, 0.0), &floor2);
                assert!(
                    hit.is_none(),
                    "shape {i} margin {margin}: unexpected seam hit {hit:?}"
                );
                // Diagonal motion with gravity: earliest hit across both floors
                // must have upward normal (0, 1, 0).
                let motion = vec3(0.2, -0.005, 0.0);
                let h1 = sweep(&s, motion, &floor1);
                let h2 = sweep(&s, motion, &floor2);
                let first = [h1, h2]
                    .into_iter()
                    .flatten()
                    .min_by(|a, b| a.fraction.total_cmp(&b.fraction));
                if let Some(h) = first {
                    assert!(
                        h.normal.y > 0.99,
                        "shape {i} margin {margin}: sideways normal {h:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn degenerate_and_extreme_cases() {
        let b = box_at(Vec3::ZERO, Vec3::splat(1.0), Quat::IDENTITY);
        let s = sphere_at(vec3(2.0, 0.0, 0.0), 1.0);
        let c = capsule_at(vec3(2.0, 0.0, 0.0), 1.0, 0.5, Quat::IDENTITY);

        // Motion of 0 and non-finite motion.
        for bad in [
            Vec3::ZERO,
            Vec3::NAN,
            vec3(f32::INFINITY, 0.0, 0.0),
            vec3(0.0, f32::NEG_INFINITY, 0.0),
        ] {
            assert!(sweep(&s, bad, &b).is_none());
            assert!(sweep(&c, bad, &b).is_none());
            assert!(sweep(&b, bad, &b).is_none());
        }

        // Touching exactly: moving inward hits at fraction 0; moving away or along misses.
        for mover in [s, c, box_at(vec3(2.0, 0.0, 0.0), Vec3::ONE, Quat::IDENTITY)] {
            assert!(penetration(&mover, &b).is_none());
            let hit = sweep(&mover, vec3(-1.0, 0.0, 0.0), &b).expect("touching inward");
            assert!(hit.fraction < 1e-5, "{hit:?}");
            assert!((hit.normal - Vec3::X).length() < 1e-4, "{hit:?}");
            assert!(sweep(&mover, vec3(1.0, 0.0, 0.0), &b).is_none());
            assert!(sweep(&mover, vec3(0.0, 1.0, 0.0), &b).is_none());
        }

        // Very long motion hits a thin wall accurately.
        let thin = box_at(vec3(1000.0, 0.0, 0.0), vec3(0.05, 5.0, 5.0), Quat::IDENTITY);
        for mover in [
            sphere_at(Vec3::ZERO, 0.5),
            capsule_at(Vec3::ZERO, 0.5, 0.5, Quat::IDENTITY),
            box_at(Vec3::ZERO, Vec3::splat(0.5), Quat::IDENTITY),
        ] {
            let hit = sweep(&mover, vec3(1e6, 0.0, 0.0), &thin).expect("long motion hit");
            let expected = (1000.0 - 0.05 - 0.5) / 1e6;
            assert!(
                (hit.fraction - expected).abs() < 1e-6,
                "expected {expected}, got {hit:?}"
            );
            assert!((hit.normal - Vec3::NEG_X).length() < 1e-4);
        }

        // Very small and very large shapes.
        for scale in [1e-4_f32, 1e4_f32] {
            let wall = box_at(
                vec3(5.0 * scale, 0.0, 0.0),
                Vec3::splat(scale),
                Quat::IDENTITY,
            );
            for shape in [
                Shape3D::sphere(scale),
                Shape3D::capsule(scale, 3.0 * scale),
                Shape3D::new_box(Vec3::splat(2.0 * scale)),
            ] {
                let mover = WorldShape3D::new(&shape, &Affine3::IDENTITY).unwrap();
                let hit = sweep(&mover, vec3(10.0 * scale, 0.0, 0.0), &wall).expect("scaled hit");
                assert!((hit.fraction - 0.3).abs() < 1e-4, "scale {scale}: {hit:?}");
                assert!((hit.normal - Vec3::NEG_X).length() < 1e-4);
            }
        }

        // Deep overlap (completely contained inside a large box).
        let big = box_at(Vec3::ZERO, Vec3::splat(10.0), Quat::IDENTITY);
        for inner in [
            sphere_at(vec3(2.0, 0.0, 0.0), 0.5),
            capsule_at(vec3(2.0, 0.0, 0.0), 0.5, 1.0, Quat::IDENTITY),
            box_at(vec3(2.0, 0.0, 0.0), Vec3::splat(0.5), Quat::IDENTITY),
        ] {
            let (n, d) = penetration(&inner, &big).expect("deep overlap");
            assert!((n - Vec3::X).length() < 1e-4, "{n} {d}");
            assert!((d - 8.5).abs() < 1e-3, "{n} {d}");
            assert!(penetration(&inner.moved(n * (d + 1e-3)), &big).is_none());
        }
    }
}

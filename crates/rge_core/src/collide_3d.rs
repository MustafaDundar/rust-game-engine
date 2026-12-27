//! Where two 3D shapes touch, for bodies that rest on, push and hit each other.

use std::cmp::Ordering;

use glam::{Mat3, Vec3};

use crate::shapes_3d::WorldShape3D;

/// A point where two shapes touch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Contact3D {
    /// In the middle between both surfaces.
    pub point: Vec3,
    /// Length 1, away from `b`, toward `a`.
    pub normal: Vec3,
    /// How deep they are in each other. Below 0: how far apart they are.
    pub depth: f32,
    /// The same for the same corner, edge or side in the next step.
    pub feature: u32,
}

/// Adds the points, at most 4, where `a` and `b` touch or are nearer than
/// `margin`. Two half-spaces never touch.
pub(crate) fn contacts(
    a: &WorldShape3D,
    b: &WorldShape3D,
    margin: f32,
    found: &mut Vec<Contact3D>,
) {
    use WorldShape3D::*;
    // Always clip the same face, even when the caller swaps the bodies.
    let flip = compare(*a, *b).is_gt();
    let (a, b) = if flip { (*b, *a) } else { (*a, *b) };
    let start = found.len();
    let mut out = Manifold { margin, found };
    match (a, b) {
        (HalfSpace { .. }, HalfSpace { .. }) => {}
        (_, HalfSpace { normal, offset }) => {
            let mut add = |p: Vec3, feature| {
                out.add(p, normal, offset - normal.dot(p), feature);
            };
            if let Box { center, axes, half } = a {
                for (i, p) in (Cube { center, axes, half })
                    .face(-normal)
                    .into_iter()
                    .enumerate()
                {
                    add(p, i as u32);
                }
            } else {
                let (p, q, r) = rounded(a);
                let d = (q - p).dot(normal);
                let sideways = d.abs() < (q - p).length() * 0.999;
                if p != q && (d <= 0.0 || sideways) {
                    add(q - normal * r, 1);
                }
                if d >= 0.0 || sideways {
                    add(p - normal * r, 0);
                }
            }
        }
        (
            Box { center, axes, half },
            Box {
                center: c,
                axes: u,
                half: h,
            },
        ) => {
            boxes(
                Cube { center, axes, half },
                Cube {
                    center: c,
                    axes: u,
                    half: h,
                },
                &mut out,
            );
        }
        (_, Box { center, axes, half }) => {
            let (p, q, r) = rounded(a.moved(-center));
            let local = |p| axes.transpose() * p;
            round_box(local(p), local(q), r, half, &mut out);
            for c in &mut out.found[start..] {
                c.point = center + axes * c.point;
                c.normal = axes * c.normal;
            }
        }
        _ => round_pair(rounded(a), rounded(b), &mut out),
    }
    if flip {
        for c in &mut found[start..] {
            c.normal = -c.normal;
        }
    }
}

fn compare(a: WorldShape3D, b: WorldShape3D) -> Ordering {
    use WorldShape3D::*;
    let rank = |s| match s {
        Sphere { .. } => 0,
        Capsule { .. } => 1,
        Box { .. } => 2,
        HalfSpace { .. } => 3,
    };
    let cmp = |a: Vec3, b: Vec3| {
        a.y.total_cmp(&b.y)
            .then(a.x.total_cmp(&b.x))
            .then(a.z.total_cmp(&b.z))
    };
    match (a, b) {
        (
            Sphere {
                center: p,
                radius: r,
            },
            Sphere {
                center: q,
                radius: s,
            },
        ) => cmp(p, q).then(r.total_cmp(&s)),
        (
            Capsule {
                a: p,
                b: q,
                radius: r,
            },
            Capsule {
                a: x,
                b: y,
                radius: s,
            },
        ) => cmp(p, x).then(cmp(q, y)).then(r.total_cmp(&s)),
        (
            Box {
                center: p,
                axes: u,
                half: h,
            },
            Box {
                center: q,
                axes: v,
                half: k,
            },
        ) => cmp(p, q).then_with(|| {
            cmp(h, k)
                .then(cmp(u.x_axis, v.x_axis))
                .then(cmp(u.y_axis, v.y_axis))
                .then(cmp(u.z_axis, v.z_axis))
        }),
        _ => rank(a).cmp(&rank(b)),
    }
}

struct Manifold<'a> {
    margin: f32,
    found: &'a mut Vec<Contact3D>,
}

impl Manifold<'_> {
    // p is on a, p + normal * depth on b.
    fn add(&mut self, p: Vec3, normal: Vec3, depth: f32, feature: u32) {
        let point = p + normal * (depth * 0.5);
        if depth >= -self.margin && depth.is_finite() && point.is_finite() && normal.is_finite() {
            self.found.push(Contact3D {
                point,
                normal,
                depth,
                feature,
            });
        }
    }
}

type Round = (Vec3, Vec3, f32);

fn rounded(s: WorldShape3D) -> Round {
    match s {
        WorldShape3D::Sphere { center, radius } => (center, center, radius),
        WorldShape3D::Capsule { a, b, radius } => (a, b, radius),
        _ => unreachable!(),
    }
}

fn fraction(n: f32, d: f32) -> f32 {
    if d > 0.0 {
        (n / d).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Closest points of two segments. Clamp to the first segment, then if
/// the other runs out, project its nearer end back onto the first.
fn closest(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> (Vec3, Vec3) {
    let (u, v) = (b - a, d - c);
    let n = u.cross(v);
    let t = fraction((c - a).cross(v).dot(n), n.length_squared());
    let q = c + v * fraction((a + u * t - c).dot(v), v.length_squared());
    (a + u * fraction((q - a).dot(u), u.length_squared()), q)
}

// Within about three degrees a long support may touch at both ends.
// Each end must still pass the distance test independently.
const SIDE_SLOPE: f32 = 0.05;

fn round_pair((a, b, r): Round, (c, d, s): Round, out: &mut Manifold) {
    let (u, v) = (b - a, d - c);
    let mut add = |p: Vec3, q: Vec3, feature| {
        let count = out.found.len();
        let diff = p - q;
        let n = diff
            .try_normalize()
            .or_else(|| u.cross(v).try_normalize())
            .or_else(|| {
                (u + v)
                    .try_normalize()
                    .or_else(|| u.try_normalize())
                    .map(Vec3::any_orthonormal_vector)
            })
            .unwrap_or(Vec3::Y);
        out.add(p - n * r, n, r + s - diff.length(), feature);
        out.found.len() != count
    };
    // Parallel capsules can rest on each other along a line.
    if u.cross(v).length_squared()
        <= SIDE_SLOPE * SIDE_SLOPE * u.length_squared() * v.length_squared()
    {
        let t = |p: Vec3| fraction((p - a).dot(u), u.length_squared());
        let (lo, hi) = (t(c).min(t(d)), t(c).max(t(d)));
        if hi - lo > 1e-5 {
            let mut hit = false;
            for (feature, t) in [(0, lo), (1, hi)] {
                let p = a + u * t;
                hit |= add(
                    p,
                    c + v * fraction((p - c).dot(v), v.length_squared()),
                    feature,
                );
            }
            // Thin capsules can meet only in the middle.
            if hit {
                return;
            }
        }
    }
    let (p, q) = closest(a, b, c, d);
    add(
        p,
        q,
        u32::from(p.distance_squared(b) < p.distance_squared(a)),
    );
}

/// Clip a capsule's axis to the face it lies across, even when the
/// axis itself has gone into the box.
fn across_face((a, b, r): Round, h: Vec3, normal: Vec3, out: &mut Manifold) -> bool {
    let u = b - a;
    let i = normal.abs().max_position();
    if r == 0.0 || a == b || normal[i].abs() < 0.9998 || u[i].abs() > SIDE_SLOPE * u.length() {
        return false;
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for j in [(i + 1) % 3, (i + 2) % 3] {
        if u[j] == 0.0 {
            if a[j].abs() > h[j] {
                return false;
            }
        } else {
            let (x, y) = ((-h[j] - a[j]) / u[j], (h[j] - a[j]) / u[j]);
            lo = lo.max(x.min(y));
            hi = hi.min(x.max(y));
        }
    }
    if hi - lo <= 1e-5 {
        return false;
    }
    let n = Vec3::AXES[i] * normal[i].signum();
    let count = out.found.len();
    for (feature, t) in [(0, lo), (1, hi)] {
        let p = a + u * t;
        out.add(p - n * r, n, r + h[i] - p.dot(n), feature);
    }
    out.found.len() != count
}

/// In box space the squared distance to the box is quadratic between
/// successive crossings of the six face planes.
fn round_box(a: Vec3, b: Vec3, r: f32, h: Vec3, out: &mut Manifold) {
    let u = b - a;
    let mut cuts = [0.0; 8];
    cuts[1] = 1.0;
    let mut count = 2;
    for i in 0..3 {
        if u[i] != 0.0 {
            for plane in [-h[i], h[i]] {
                let t = (plane - a[i]) / u[i];
                if t > 0.0 && t < 1.0 {
                    cuts[count] = t;
                    count += 1;
                }
            }
        }
    }
    cuts[..count].sort_unstable_by(f32::total_cmp);
    let diff = |p: Vec3| p - p.clamp(-h, h);
    let mut best = (f32::INFINITY, a, a);
    for pair in cuts[..count].windows(2) {
        let (p, q) = (a + u * pair[0], a + u * pair[1]);
        let (x, y) = (diff(p), diff(q));
        let v = y - x;
        let near = p.lerp(q, fraction(-v.dot(x), v.length_squared()));
        let dist = diff(near).length_squared();
        if dist < best.0 {
            best = (dist, near, near);
        }
        if v.length_squared() <= 1e-8 * (q - p).length_squared() && dist <= best.0 + 1e-10 && p != q
        {
            best = (dist, p, q);
        }
    }
    let (dist, p, q) = best;
    if dist > 1e-12 {
        if across_face((a, b, r), h, diff(p).normalize_or_zero(), out) {
            return;
        }
        for (i, x) in [p, q].into_iter().enumerate() {
            if i == 1 && p == q {
                break;
            }
            let delta = diff(x);
            if let Some(n) = delta.try_normalize() {
                let feature = if p == q {
                    u32::from(x.distance_squared(b) < x.distance_squared(a))
                } else {
                    i as u32
                };
                out.add(x - n * r, n, r - delta.length(), feature);
            }
        }
        return;
    }
    // The axis pierces the box. Escape through a face or across an edge.
    let mut best = (f32::INFINITY, Vec3::Y, None);
    for (i, axis) in Vec3::AXES.into_iter().enumerate() {
        for (n, edge) in [(axis, None), (axis.cross(u).normalize_or_zero(), Some(i))] {
            if n == Vec3::ZERO {
                continue;
            }
            let n = n * (a + b).dot(n).signum();
            let depth = h.dot(n.abs()) - a.dot(n).min(b.dot(n));
            if depth < best.0 {
                best = (depth, n, edge);
            }
        }
    }
    let (depth, n, edge) = best;
    if across_face((a, b, r), h, n, out) {
        return;
    }
    let p = if let Some(i) = edge {
        let (x, y) = Cube {
            center: Vec3::ZERO,
            axes: Mat3::IDENTITY,
            half: h,
        }
        .edge(i, n);
        closest(a, b, x, y).0
    } else if a.dot(n) < b.dot(n) {
        a
    } else {
        b
    };
    out.add(
        p - n * r,
        n,
        r + depth,
        u32::from(p.distance_squared(b) < p.distance_squared(a)),
    );
}

#[derive(Clone, Copy)]
struct Cube {
    center: Vec3,
    axes: Mat3,
    half: Vec3,
}

impl Cube {
    fn reach(self, n: Vec3) -> f32 {
        (self.axes.transpose() * n).abs().dot(self.half)
    }

    fn face(self, n: Vec3) -> [Vec3; 4] {
        let local = self.axes.transpose() * n;
        let i = local.abs().max_position();
        let center = self.center + self.axes.col(i) * (local[i].signum() * self.half[i]);
        let extent = |j: usize| self.axes.col(j) * self.half[j];
        let (u, v) = (extent((i + 1) % 3), extent((i + 2) % 3));
        [
            center - u - v,
            center + u - v,
            center + u + v,
            center - u + v,
        ]
    }

    fn edge(self, i: usize, n: Vec3) -> (Vec3, Vec3) {
        let mut p = (self.axes.transpose() * n).signum() * self.half;
        p[i] = 0.0;
        let center = self.center + self.axes * p;
        let u = self.axes.col(i) * self.half[i];
        (center - u, center + u)
    }
}

/// Separating axes of two boxes. Prefer a face when edges are nearly
/// parallel and give much the same depth.
fn boxes(a: Cube, b: Cube, out: &mut Manifold) {
    let delta = a.center - b.center;
    // A face gives up to four points, an edge only one, on which a plank would
    // rock: take an edge only if it is clearly the shorter way out.
    let smallest = a.half.min_element().min(b.half.min_element());
    let edge_tolerance = (smallest * 0.1).clamp(1e-4, 5e-3);
    let mut best = (f32::INFINITY, Vec3::Y, 0);
    for i in 0..15 {
        let n = match i {
            0..3 => a.axes.col(i),
            3..6 => b.axes.col(i - 3),
            _ => {
                let cross = a.axes.col((i - 6) / 3).cross(b.axes.col(i % 3));
                if cross.length_squared() < 1e-12 {
                    continue;
                }
                cross.normalize()
            }
        };
        let d = delta.dot(n);
        let depth = a.reach(n) + b.reach(n) - d.abs();
        if depth < -out.margin {
            return;
        }
        let tolerance = if i < 6 { 1e-6 } else { edge_tolerance };
        if depth + tolerance < best.0 {
            best = (depth, n * d.signum(), i);
        }
    }
    let (depth, mut n, mut i) = best;
    if i >= 6 {
        // Overhanging ends can make a face look too deep. If both
        // faces support the edge normal, measure depth on the clipped patch.
        let x = a.axes.transpose() * n;
        let y = b.axes.transpose() * n;
        let (j, k) = (x.abs().max_position(), y.abs().max_position());
        if x[j].abs().min(y[k].abs()) > 0.998 {
            if x[j].abs() >= y[k].abs() {
                i = j;
                n = a.axes.col(j) * x[j].signum();
            } else {
                i = k + 3;
                n = b.axes.col(k) * y[k].signum();
            }
        }
    }
    if i >= 6 {
        let (p, q) = a.edge((i - 6) / 3, -n);
        let (x, y) = b.edge(i % 3, n);
        let (p, x) = closest(p, q, x, y);
        if depth >= 0.0 {
            out.add((p + x - n * depth) * 0.5, n, depth, i as u32 + 8);
        } else if let Some(direction) = (p - x).try_normalize() {
            out.add(p, direction, -p.distance(x), i as u32 + 8);
        }
        return;
    }
    let (reference, incident, axis) = if i < 3 { (a, b, -n) } else { (b, a, n) };
    let mut poly = [Vec3::ZERO; 12];
    poly[..4].copy_from_slice(&incident.face(-axis));
    let mut len = 4;
    for j in [(i + 1) % 3, (i + 2) % 3] {
        for sign in [-1.0, 1.0] {
            let side = reference.axes.col(j) * sign;
            let distance = |p| side.dot(p - reference.center) - reference.half[j];
            let old = poly;
            let mut p = old[len - 1];
            let mut dp = distance(p);
            let input = &old[..len];
            len = 0;
            for &q in input {
                let dq = distance(q);
                if dp > 0.0 && dq < 0.0 || dp < 0.0 && dq > 0.0 {
                    poly[len] = p.lerp(q, dp / (dp - dq));
                    len += 1;
                }
                if dq <= 0.0 {
                    poly[len] = q;
                    len += 1;
                }
                (p, dp) = (q, dq);
            }
            if len == 0 {
                if out.margin > 0.0 {
                    near_edges(a, b, out);
                }
                return;
            }
        }
    }
    let start = out.found.len();
    for &p in &poly[..len] {
        let d = reference.half[i % 3] - axis.dot(p - reference.center);
        let on_a = if i < 3 { p - n * d } else { p };
        out.add(on_a, n, d, 0);
    }
    if start == out.found.len() && out.margin > 0.0 {
        near_edges(a, b, out);
        return;
    }
    reduce(&mut out.found[start..], reference, i % 3);
    out.found.truncate(start + 4);
}

/// Separated on more than one axis, two boxes can still be within the
/// margin at a pair of corners or edges. Check the actual distance.
fn near_edges(a: Cube, b: Cube, out: &mut Manifold) {
    let mut best = None;
    let mut distance = out.margin;
    let start = out.found.len();
    for i in 0..3 {
        for j in 0..4 {
            let sign = |bit: u32| if j & bit == 0 { -1.0 } else { 1.0 };
            let dir = a.axes.col((i + 1) % 3) * sign(1) + a.axes.col((i + 2) % 3) * sign(2);
            let (p, q) = a.edge(i, dir);
            let local = |p| b.axes.transpose() * (p - b.center);
            round_box(local(p), local(q), 0.0, b.half, out);
            for mut c in out.found.drain(start..) {
                if -c.depth <= distance {
                    distance = -c.depth;
                    c.point = b.center + b.axes * c.point;
                    c.normal = b.axes * c.normal;
                    c.feature = 32 + 4 * i as u32 + j;
                    best = Some(c);
                }
            }
        }
    }
    out.found.extend(best);
}

/// Keep the deepest point, then those farthest from the ones kept.
/// Number corners around the center, so clipping a sliver off a corner
/// does not give the next one its number.
fn reduce(points: &mut [Contact3D], reference: Cube, i: usize) {
    if points.len() > 4 {
        for j in 0..4 {
            let (keep, rest) = points.split_at_mut(j);
            let score = |p: &Contact3D| {
                if j == 0 {
                    p.depth
                } else {
                    keep.iter()
                        .map(|q| p.point.distance_squared(q.point))
                        .fold(f32::INFINITY, f32::min)
                }
            };
            let mut best = 0;
            for k in 1..rest.len() {
                if score(&rest[k]) > score(&rest[best]) {
                    best = k;
                }
            }
            rest.swap(0, best);
        }
    }
    let len = points.len().min(4);
    if len == 0 {
        return;
    }
    let points = &mut points[..len];
    let center = points.iter().map(|p| p.point).sum::<Vec3>() / len as f32;
    let mut used = 0;
    for p in points.iter_mut() {
        let d = reference.axes.transpose() * (p.point - center);
        let mut key = u32::from(d[(i + 1) % 3] > 0.0) * 2 + u32::from(d[(i + 2) % 3] > 0.0);
        while used & (1 << key) != 0 {
            key += 4;
        }
        used |= 1 << key;
        p.feature = key;
    }
    points.sort_unstable_by_key(|p| p.feature);
}

#[cfg(test)]
mod tests {
    use super::*;
    use WorldShape3D::*;
    use glam::{Quat, vec3};

    fn check(a: WorldShape3D, b: WorldShape3D, margin: f32) -> Vec<Contact3D> {
        let mut points = vec![];
        contacts(&a, &b, margin, &mut points);
        assert!(points.len() <= 4);
        let mut reverse = vec![];
        contacts(&b, &a, margin, &mut reverse);
        for c in &mut reverse {
            c.normal = -c.normal;
        }
        assert_eq!(points, reverse);
        for (i, c) in points.iter().enumerate() {
            assert!((c.normal.length() - 1.0).abs() < 1e-5 && c.depth >= -margin);
            assert!(points[..i].iter().all(|q| q.feature != c.feature));
        }
        points
    }

    #[test]
    fn a_log_keeps_the_feature_of_the_end_that_still_touches() {
        let floor = Box {
            center: Vec3::NEG_Y * 0.5,
            axes: Mat3::IDENTITY,
            half: Vec3::splat(0.5),
        };
        let log = |dy| Capsule {
            a: vec3(-0.4, 0.1 - dy, 0.0),
            b: vec3(0.4, 0.1 + dy, 0.0),
            radius: 0.1,
        };
        let flat = check(log(0.0), floor, 0.001);
        assert_eq!(flat.len(), 2);
        for (dy, sign) in [(0.004, -1.0), (-0.004, 1.0)] {
            let end = check(log(dy), floor, 0.001);
            assert_eq!(end.len(), 1);
            assert_eq!(
                end[0].feature,
                flat.iter()
                    .find(|c| c.point.x * sign > 0.0)
                    .unwrap()
                    .feature
            );
            let both = check(log(dy).moved(Vec3::NEG_Y * 0.005), floor, 0.001);
            assert_eq!(both.len(), 2);
            assert!((both[0].depth - both[1].depth - 2.0 * dy).abs() < 1e-6);
        }
    }

    #[test]
    fn a_deep_log_contact_is_clipped_to_the_top_of_the_box() {
        let floor = Box {
            center: Vec3::NEG_Y * 0.5,
            axes: Mat3::IDENTITY,
            half: Vec3::splat(0.5),
        };
        let log = Capsule {
            a: vec3(-1.0, -0.02, 0.0),
            b: vec3(1.0, -0.02, 0.0),
            radius: 0.05,
        };
        let points = check(log, floor, 0.001);
        assert_eq!(points.len(), 2);
        for c in points {
            assert_eq!(c.point.x.abs(), 0.5);
            assert!((c.depth - 0.07).abs() < 1e-6);
        }
    }

    #[test]
    fn margin_is_a_distance_even_at_a_corner() {
        let a = Box {
            center: Vec3::ZERO,
            axes: Mat3::IDENTITY,
            half: Vec3::splat(0.5),
        };
        let b = a.moved(vec3(1.03, 1.04, 0.0));
        assert!(check(a, b, 0.049).is_empty());
        let points = check(a, b, 0.051);
        assert!(!points.is_empty());
        for c in points {
            assert!((c.depth + 0.05).abs() < 1e-5);
            assert!(c.normal.abs_diff_eq(vec3(-0.6, -0.8, 0.0), 1e-5));
        }
    }

    #[test]
    fn resting_features_follow_the_corners_and_ends() {
        let floor = HalfSpace {
            normal: Vec3::Y,
            offset: 0.0,
        };
        let base = Box {
            center: Vec3::NEG_Y * 0.5,
            axes: Mat3::IDENTITY,
            half: Vec3::splat(0.5),
        };
        let slab = Box {
            center: Vec3::NEG_Y * 0.5,
            axes: Mat3::IDENTITY,
            half: vec3(5.0, 0.5, 5.0),
        };
        let at = Vec3::Y * 0.5;
        for ground in [floor, base, slab] {
            let top = base.moved(Vec3::Y);
            let old = check(top, ground, 0.001);
            let new = check(top.moved(vec3(0.0002, 0.0001, -0.0002)), ground, 0.001);
            assert_eq!(old.len(), 4);
            assert_eq!(new.len(), 4);
            for (p, q) in old.iter().zip(new) {
                assert_eq!(p.feature, q.feature);
                assert!(p.point.distance(q.point) < 0.001 && p.normal == Vec3::Y);
            }
            for (axis, count) in [(Vec3::X, 2), (Vec3::Y, 1)] {
                let a = at + Vec3::Y * axis.y * 0.4;
                let capsule = Capsule {
                    a: a - 0.4 * axis,
                    b: a + 0.4 * axis,
                    radius: 0.5,
                };
                assert_eq!(check(capsule, ground, 0.001).len(), count);
            }
        }
    }

    fn vertices(center: Vec3, axes: Mat3, half: Vec3) -> [Vec3; 8] {
        std::array::from_fn(|i| {
            let sign = |bit: usize| if i & bit == 0 { -1.0 } else { 1.0 };
            center + axes * (vec3(sign(1), sign(2), sign(4)) * half)
        })
    }

    // Project all corners, or search along a capsule by successively
    // shrinking the part that can contain the nearest point.
    fn slow(a: WorldShape3D, b: WorldShape3D) -> bool {
        match (a, b) {
            (HalfSpace { .. }, HalfSpace { .. }) => false,
            (_, HalfSpace { normal, offset }) => {
                if let Box { center, axes, half } = a {
                    vertices(center, axes, half)
                        .iter()
                        .any(|&p| p.dot(normal) <= offset)
                } else {
                    let (x, y, r) = rounded(a);
                    x.dot(normal).min(y.dot(normal)) <= offset + r
                }
            }
            (
                Box {
                    center: x,
                    axes: u,
                    half: h,
                },
                Box {
                    center: y,
                    axes: v,
                    half: k,
                },
            ) => {
                let (p, q) = (vertices(x, u, h), vertices(y, v, k));
                let separated = |n: Vec3| {
                    let max = |points: [Vec3; 8], n: Vec3| {
                        points
                            .iter()
                            .map(|p| p.dot(n))
                            .fold(f32::NEG_INFINITY, f32::max)
                    };
                    max(p, n) < -max(q, -n) || max(q, n) < -max(p, -n)
                };
                (0..3).all(|i| {
                    !separated(u.col(i))
                        && !separated(v.col(i))
                        && (0..3).all(|j| !separated(u.col(i).cross(v.col(j))))
                })
            }
            _ => {
                let (mut lo, mut hi, r) = rounded(a);
                let distance = |p: Vec3| match b {
                    Box { center, axes, half } => ((axes.transpose() * (p - center)).abs() - half)
                        .max(Vec3::ZERO)
                        .length(),
                    _ => {
                        let (x, y, s) = rounded(b);
                        let dir = (y - x).normalize_or_zero();
                        p.distance(x + dir * ((p - x).dot(dir).clamp(0.0, x.distance(y)))) - s
                    }
                };
                for _ in 0..35 {
                    let (x, y) = (lo.lerp(hi, 1.0 / 3.0), hi.lerp(lo, 1.0 / 3.0));
                    if distance(x) < distance(y) {
                        hi = y;
                    } else {
                        lo = x;
                    }
                }
                distance(lo) <= r
            }
        }
    }

    #[test]
    fn random_turns_agree_with_the_slow_test() {
        let mut state = 179u32;
        let mut sample = || {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            state as f32 / u32::MAX as f32
        };
        let mut shape = |kind| {
            let center = vec3(sample(), sample(), sample()) * 3.0 - 1.5;
            let axes = Mat3::from_quat(Quat::from_scaled_axis(
                vec3(sample(), sample(), sample()) * 5.0,
            ));
            let half = vec3(sample(), sample(), sample()) + 0.05;
            match kind {
                0 => Sphere {
                    center,
                    radius: half.x,
                },
                1 => Capsule {
                    a: center - axes.y_axis * half.y,
                    b: center + axes.y_axis * half.y,
                    radius: half.x,
                },
                2 => Box { center, axes, half },
                _ => HalfSpace {
                    normal: axes.y_axis,
                    offset: center.y,
                },
            }
        };
        for i in 0..4 {
            for j in i..4 {
                for _ in 0..1500 {
                    let (a, b) = (shape(i), shape(j));
                    let cs = check(a, b, 0.0);
                    assert_eq!(!cs.is_empty(), slow(a, b), "{a:?} {b:?} {cs:?}");
                }
            }
        }
    }
}

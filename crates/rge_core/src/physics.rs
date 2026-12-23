use glam::{Affine2, Vec2};

use crate::Shape2D;

/// Most corners a [`WorldShape::Poly`] can have.
pub(crate) const MAX_POLY: usize = 8;

/// A shape placed in world space: circles, axis-aligned boxes and convex
/// polygons (a turned rectangle becomes a four-cornered polygon).
#[derive(Clone, Copy, Debug)]
pub(crate) enum WorldShape {
    Circle { center: Vec2, radius: f32 },
    Rect { min: Vec2, max: Vec2 },
    Poly { pts: [Vec2; MAX_POLY], n: u8 },
}

impl WorldShape {
    /// The shape as placed by `global`; turned rectangles become polygons.
    pub(crate) fn new(shape: Shape2D, global: &Affine2) -> Self {
        let turned = global.matrix2.x_axis.y.abs() > 1e-5 || global.matrix2.y_axis.x.abs() > 1e-5;
        match shape {
            Shape2D::Rect { size } if turned => {
                let h = size * 0.5;
                let mut pts = [Vec2::ZERO; MAX_POLY];
                for (i, c) in [
                    vec2(-h.x, -h.y),
                    vec2(h.x, -h.y),
                    vec2(h.x, h.y),
                    vec2(-h.x, h.y),
                ]
                .into_iter()
                .enumerate()
                {
                    pts[i] = global.transform_point2(c);
                }
                WorldShape::Poly { pts, n: 4 }
            }
            Shape2D::Convex(p) => {
                Self::poly(p.points().iter().map(|&q| global.transform_point2(q)))
            }
            _ => Self::unrotated(shape, global),
        }
    }

    /// A convex polygon from world-space points (at most [`MAX_POLY`]).
    pub(crate) fn poly(points: impl IntoIterator<Item = Vec2>) -> Self {
        let mut pts = [Vec2::ZERO; MAX_POLY];
        let mut n = 0;
        for p in points.into_iter().take(MAX_POLY) {
            pts[n] = p;
            n += 1;
        }
        WorldShape::Poly { pts, n: n as u8 }
    }

    /// The shape ignoring rotation (a character's own shape stays a box, like
    /// Godot's characters, which are usually kept upright).
    pub(crate) fn unrotated(shape: Shape2D, global: &Affine2) -> Self {
        let center = global.translation;
        let scale = Vec2::new(
            global.matrix2.x_axis.length(),
            global.matrix2.y_axis.length(),
        );
        match shape {
            Shape2D::Circle { radius } => WorldShape::Circle {
                center,
                radius: radius * scale.max_element(),
            },
            Shape2D::Rect { size } => {
                let half = size * scale * 0.5;
                WorldShape::Rect {
                    min: center - half,
                    max: center + half,
                }
            }
            // A character moving with a polygon uses its bounding box.
            Shape2D::Convex(_) => {
                let (size, offset) = shape.bounds();
                let half = size * scale * 0.5;
                let c = center + offset * scale;
                WorldShape::Rect {
                    min: c - half,
                    max: c + half,
                }
            }
        }
    }

    /// A zero-sized box (from [`Shape2D::EMPTY`]).
    pub(crate) fn is_empty(&self) -> bool {
        match *self {
            WorldShape::Rect { min, max } => max.x <= min.x || max.y <= min.y,
            WorldShape::Circle { radius, .. } => radius <= 0.0,
            WorldShape::Poly { n, .. } => n < 3,
        }
    }

    pub(crate) fn overlaps(&self, other: &WorldShape) -> bool {
        use WorldShape::*;
        match (*self, *other) {
            (Poly { .. }, _) | (_, Poly { .. }) => sat_overlap(self, other),
            (
                Circle {
                    center: a,
                    radius: ra,
                },
                Circle {
                    center: b,
                    radius: rb,
                },
            ) => a.distance_squared(b) < (ra + rb) * (ra + rb),
            (Rect { min: a0, max: a1 }, Rect { min: b0, max: b1 }) => {
                a0.x < b1.x && a1.x > b0.x && a0.y < b1.y && a1.y > b0.y
            }
            (Circle { center, radius }, Rect { min, max })
            | (Rect { min, max }, Circle { center, radius }) => {
                let closest = center.clamp(min, max);
                center.distance_squared(closest) < radius * radius
            }
        }
    }
}

impl WorldShape {
    pub(crate) fn center(&self) -> Vec2 {
        match *self {
            WorldShape::Circle { center, .. } => center,
            WorldShape::Rect { min, max } => (min + max) * 0.5,
            WorldShape::Poly { pts, n } => {
                pts[..n as usize].iter().copied().sum::<Vec2>() / n.max(1) as f32
            }
        }
    }

    /// Corners of a box or polygon (empty for circles).
    pub(crate) fn corners(&self) -> Vec<Vec2> {
        match *self {
            WorldShape::Circle { .. } => Vec::new(),
            WorldShape::Rect { min, max } => vec![min, vec2(max.x, min.y), max, vec2(min.x, max.y)],
            WorldShape::Poly { pts, n } => pts[..n as usize].to_vec(),
        }
    }
}

/// Outward unit normals of a convex polygon's edges (edge `i` goes from
/// corner `i` to corner `i + 1`), whatever the winding.
fn edge_normals(pts: &[Vec2]) -> Vec<Vec2> {
    let c = pts.iter().copied().sum::<Vec2>() / pts.len().max(1) as f32;
    (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let e = b - a;
            let n = Vec2::new(e.y, -e.x).normalize_or_zero();
            if n.dot(a - c) < 0.0 { -n } else { n }
        })
        .collect()
}

/// Projection of a shape onto an axis.
fn project(shape: &WorldShape, axis: Vec2) -> (f32, f32) {
    match *shape {
        WorldShape::Circle { center, radius } => {
            let c = center.dot(axis);
            (c - radius, c + radius)
        }
        _ => shape
            .corners()
            .iter()
            .map(|p| p.dot(axis))
            .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v))),
    }
}

/// Separating-axis penetration of two convex shapes (at least one polygon):
/// the normal points toward `a`.
fn sat_penetration(a: &WorldShape, b: &WorldShape) -> Option<(Vec2, f32)> {
    let mut axes = vec![Vec2::X, Vec2::Y];
    for s in [a, b] {
        if let WorldShape::Poly { pts, n } = *s {
            axes.extend(edge_normals(&pts[..n as usize]));
        }
    }
    // A circle against a polygon also needs the axis toward the nearest corner.
    for (circle, other) in [(a, b), (b, a)] {
        if let WorldShape::Circle { center, .. } = *circle
            && let Some(nearest) = other.corners().into_iter().min_by(|p, q| {
                p.distance_squared(center)
                    .total_cmp(&q.distance_squared(center))
            })
        {
            axes.push((center - nearest).normalize_or_zero());
        }
    }
    let d = a.center() - b.center();
    let mut best: Option<(Vec2, f32)> = None;
    for axis in axes {
        if axis == Vec2::ZERO {
            continue;
        }
        let (a0, a1) = project(a, axis);
        let (b0, b1) = project(b, axis);
        let overlap = a1.min(b1) - a0.max(b0);
        if overlap <= 0.0 {
            return None;
        }
        if best.is_none_or(|(_, o)| overlap < o) {
            let n = if d.dot(axis) < 0.0 { -axis } else { axis };
            best = Some((n, overlap));
        }
    }
    best
}

fn sat_overlap(a: &WorldShape, b: &WorldShape) -> bool {
    sat_penetration(a, b).is_some()
}

/// Ray against a convex polygon (Cyrus–Beck). Returns the entry time and the
/// entry edge's normal; `None` if the ray misses or starts inside.
fn ray_convex(origin: Vec2, dir: Vec2, pts: &[Vec2]) -> Option<(f32, Vec2)> {
    let normals = edge_normals(pts);
    let mut t_enter = f32::MIN;
    let mut t_exit = f32::MAX;
    let mut normal = Vec2::ZERO;
    for (i, n) in normals.iter().enumerate() {
        let dist = n.dot(origin - pts[i]);
        let denom = n.dot(dir);
        if denom.abs() < 1e-9 {
            if dist > 0.0 {
                return None;
            }
            continue;
        }
        let t = -dist / denom;
        if denom < 0.0 {
            if t > t_enter {
                t_enter = t;
                normal = *n;
            }
        } else {
            t_exit = t_exit.min(t);
        }
    }
    (t_enter <= t_exit && t_enter >= 0.0 && normal != Vec2::ZERO).then_some((t_enter, normal))
}

/// Convex hull (monotone chain); the polygon a box sweeps against.
fn convex_hull(mut pts: Vec<Vec2>) -> Vec<Vec2> {
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    pts.dedup_by(|a, b| a.distance_squared(*b) < 1e-10);
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a - o).perp_dot(b - o);
    let mut hull: Vec<Vec2> = Vec::with_capacity(pts.len() * 2);
    for pass in 0..2 {
        let start = hull.len();
        let iter: Box<dyn Iterator<Item = &Vec2>> = if pass == 0 {
            Box::new(pts.iter())
        } else {
            Box::new(pts.iter().rev())
        };
        for &p in iter {
            while hull.len() >= start + 2
                && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0
            {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

/// A circle (center, radius) moving along `dir` against a convex polygon.
fn ray_rounded_convex(origin: Vec2, dir: Vec2, pts: &[Vec2], r: f32) -> Option<(f32, Vec2)> {
    let normals = edge_normals(pts);
    let mut best: Option<(f32, Vec2)> = None;
    let mut consider = |t: f32, n: Vec2| {
        if t >= 0.0 && best.is_none_or(|(bt, _)| t < bt) {
            best = Some((t, n));
        }
    };
    for (i, n) in normals.iter().enumerate() {
        let (a, b) = (pts[i] + *n * r, pts[(i + 1) % pts.len()] + *n * r);
        let denom = n.dot(dir);
        if denom >= 0.0 {
            continue;
        }
        let t = -n.dot(origin - a) / denom;
        let q = origin + dir * t;
        let e = b - a;
        let along = (q - a).dot(e) / e.length_squared().max(1e-12);
        if (0.0..=1.0).contains(&along) {
            consider(t, *n);
        }
    }
    for &p in pts {
        if let Some((t, n)) = ray_circle(origin, dir, p, r) {
            consider(t, n);
        }
    }
    best
}

/// A concave or convex outline for a body or area, split into convex pieces
/// of at most 8 points (Godot's `CollisionPolygon2D` in `BUILD_SOLIDS` mode).
#[derive(Clone, Debug, PartialEq)]
pub struct CollisionPolygon {
    polygon: Vec<Vec2>,
    pieces: Vec<Vec<Vec2>>,
    /// Turns the polygon off without removing it.
    pub disabled: bool,
}

impl CollisionPolygon {
    pub fn new(polygon: Vec<Vec2>) -> Self {
        let pieces = crate::geometry::convex_decompose(&polygon, MAX_POLY);
        Self {
            polygon,
            pieces,
            disabled: false,
        }
    }

    pub fn polygon(&self) -> &[Vec2] {
        &self.polygon
    }

    pub fn set_polygon(&mut self, polygon: Vec<Vec2>) {
        *self = Self {
            disabled: self.disabled,
            ..Self::new(polygon)
        };
    }

    /// The convex pieces, in the node's space.
    pub fn pieces(&self) -> &[Vec<Vec2>] {
        &self.pieces
    }
}

impl crate::SceneTree {
    /// World-space pieces of the enabled `CollisionPolygon2D` children of `id`.
    pub(crate) fn polygon_pieces(&self, id: crate::NodeId) -> Vec<WorldShape> {
        let Some(n) = self.node(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for &c in n.children() {
            if let Some(cp) = self.enabled_polygon(c) {
                let g = self.global_transform(c);
                out.extend(cp.pieces().iter().map(|piece| world_piece(piece, &g)));
            }
        }
        out
    }

    /// One of the pieces of the `CollisionPolygon2D` `id`, if it is enabled.
    pub(crate) fn polygon_piece(&self, id: crate::NodeId, piece: u32) -> Option<WorldShape> {
        let piece = self.enabled_polygon(id)?.pieces().get(piece as usize)?;
        Some(world_piece(piece, &self.global_transform(id)))
    }

    pub(crate) fn enabled_polygon(&self, id: crate::NodeId) -> Option<&CollisionPolygon> {
        let n = self.node(id)?;
        match &n.kind {
            crate::NodeKind::CollisionPolygon2D(cp) if !cp.disabled && !n.queued_for_free => {
                Some(cp)
            }
            _ => None,
        }
    }
}

fn world_piece(piece: &[Vec2], g: &Affine2) -> WorldShape {
    WorldShape::poly(piece.iter().map(|&p| g.transform_point2(p)))
}

/// What a ray segment `from .. from + dir` does against one shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum RayTest {
    Miss,
    /// The ray starts inside the shape.
    Inside,
    /// Entry at fraction `t` of the segment, with the surface normal there.
    Hit(f32, Vec2),
}

impl WorldShape {
    /// True if `p` is inside or on the edge of the shape.
    pub(crate) fn contains(&self, p: Vec2) -> bool {
        match *self {
            WorldShape::Circle { center, radius } => p.distance_squared(center) <= radius * radius,
            WorldShape::Rect { min, max } => p.cmpge(min).all() && p.cmple(max).all(),
            WorldShape::Poly { .. } => {
                let pts = self.corners();
                edge_normals(&pts)
                    .iter()
                    .enumerate()
                    .all(|(i, n)| n.dot(p - pts[i]) <= 0.0)
            }
        }
    }

    /// Casts the segment `from .. from + dir` against the shape.
    pub(crate) fn ray(&self, from: Vec2, dir: Vec2) -> RayTest {
        if self.contains(from) {
            return RayTest::Inside;
        }
        if dir.length_squared() < 1e-12 {
            return RayTest::Miss;
        }
        let hit = match *self {
            WorldShape::Circle { center, radius } => ray_circle(from, dir, center, radius),
            WorldShape::Rect { min, max } => ray_aabb(from, dir, min, max)
                .filter(|&(t_in, _, _)| t_in >= 0.0)
                .map(|(t, _, n)| (t, n)),
            WorldShape::Poly { .. } => ray_convex(from, dir, &self.corners()),
        };
        match hit {
            Some((t, n)) if t <= 1.0 => RayTest::Hit(t, n),
            _ => RayTest::Miss,
        }
    }
}

/// First contact of a moving shape: fraction of the motion travelled (`0..=1`)
/// and the contact normal, pointing from the obstacle toward the mover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hit {
    pub toi: f32,
    pub normal: Vec2,
}

/// Ray vs axis-aligned box. Returns entry time, exit time and the normal of the entry face.
fn ray_aabb(origin: Vec2, dir: Vec2, min: Vec2, max: Vec2) -> Option<(f32, f32, Vec2)> {
    let mut t_enter = f32::NEG_INFINITY;
    let mut t_exit = f32::INFINITY;
    let mut normal = Vec2::ZERO;
    for axis in 0..2 {
        let unit = if axis == 0 { Vec2::X } else { Vec2::Y };
        if dir[axis].abs() < 1e-9 {
            if origin[axis] < min[axis] || origin[axis] > max[axis] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / dir[axis];
        let (mut t1, mut t2) = (
            (min[axis] - origin[axis]) * inv,
            (max[axis] - origin[axis]) * inv,
        );
        // Entering through the min face means the surface faces -axis.
        let mut n = -unit;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
            n = unit;
        }
        if t1 > t_enter {
            t_enter = t1;
            normal = n;
        }
        t_exit = t_exit.min(t2);
        if t_enter > t_exit {
            return None;
        }
    }
    Some((t_enter, t_exit, normal))
}

/// Ray vs circle, only when starting outside and moving toward it.
fn ray_circle(origin: Vec2, dir: Vec2, center: Vec2, radius: f32) -> Option<(f32, Vec2)> {
    let m = origin - center;
    let a = dir.length_squared();
    let b = m.dot(dir);
    let c = m.length_squared() - radius * radius;
    if a < 1e-12 || c <= 0.0 || b >= 0.0 {
        return None;
    }
    let disc = b * b - a * c;
    if disc < 0.0 {
        return None;
    }
    let t = (-b - disc.sqrt()) / a;
    Some((t, (origin + dir * t - center) / radius))
}

/// Ray vs a box grown by `r` with rounded corners (a circle swept against a box).
fn ray_rounded_box(origin: Vec2, dir: Vec2, min: Vec2, max: Vec2, r: f32) -> Option<(f32, Vec2)> {
    let (t, _, n) = ray_aabb(origin, dir, min - Vec2::splat(r), max + Vec2::splat(r))?;
    let p = origin + dir * t.max(0.0);
    let in_corner = (p.x < min.x || p.x > max.x) && (p.y < min.y || p.y > max.y);
    if t >= 0.0 && !in_corner {
        return Some((t, n));
    }
    // Either the hit is in a corner region or we start inside the grown box
    // but outside the rounded shape: test the corner circles.
    [min, vec2(max.x, min.y), vec2(min.x, max.y), max]
        .into_iter()
        .filter_map(|corner| ray_circle(origin, dir, corner, r))
        .filter(|&(t, n)| {
            let p = origin + dir * t - n * r;
            // Only count a corner if the contact point really is that corner.
            (p.x <= min.x + 1e-3 || p.x >= max.x - 1e-3)
                && (p.y <= min.y + 1e-3 || p.y >= max.y - 1e-3)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

fn vec2(x: f32, y: f32) -> Vec2 {
    Vec2::new(x, y)
}

/// Sweeps `mover` along `motion` against `obstacle`. Ignores shapes that already overlap.
pub(crate) fn sweep(mover: &WorldShape, motion: Vec2, obstacle: &WorldShape) -> Option<Hit> {
    use WorldShape::*;
    let hit = match (*mover, *obstacle) {
        (Rect { min: a0, max: a1 }, Rect { min: b0, max: b1 }) => {
            let half = (a1 - a0) * 0.5;
            let (t, _, n) = ray_aabb((a0 + a1) * 0.5, motion, b0 - half, b1 + half)?;
            (t >= 0.0).then_some((t, n))?
        }
        (Circle { center, radius }, Rect { min, max }) => {
            ray_rounded_box(center, motion, min, max, radius)?
        }
        (
            Circle {
                center: a,
                radius: ra,
            },
            Circle {
                center: b,
                radius: rb,
            },
        ) => ray_circle(a, motion, b, ra + rb)?,
        (Rect { min, max }, Circle { center, radius }) => {
            // Equivalent to the circle moving the other way against the box.
            let (t, n) = ray_rounded_box(center, -motion, min, max, radius)?;
            (t, -n)
        }
        (Rect { min: a0, max: a1 }, Poly { pts, n }) => {
            // The box's center against the polygon grown by the box.
            let half = (a1 - a0) * 0.5;
            let grown: Vec<Vec2> = pts[..n as usize]
                .iter()
                .flat_map(|p| {
                    [
                        *p + vec2(-half.x, -half.y),
                        *p + vec2(half.x, -half.y),
                        *p + vec2(half.x, half.y),
                        *p + vec2(-half.x, half.y),
                    ]
                })
                .collect();
            ray_convex((a0 + a1) * 0.5, motion, &convex_hull(grown))?
        }
        (Circle { center, radius }, Poly { pts, n }) => {
            if sat_overlap(mover, obstacle) {
                return None;
            }
            ray_rounded_convex(center, motion, &pts[..n as usize], radius)?
        }
        // Movers are boxes or circles.
        (Poly { .. }, _) => return None,
    };
    let (toi, normal) = hit;
    (toi <= 1.0 && motion.dot(normal) < 0.0).then_some(Hit { toi, normal })
}

/// Penetration of a circle into a box: normal from the box toward the circle, and depth.
fn circle_box_penetration(center: Vec2, r: f32, min: Vec2, max: Vec2) -> Option<(Vec2, f32)> {
    let closest = center.clamp(min, max);
    if closest != center {
        let diff = center - closest;
        let dist = diff.length();
        return (dist < r).then(|| (diff / dist, r - dist));
    }
    // Center inside the box: push out through the nearest face.
    let faces = [
        (center.x - min.x, -Vec2::X),
        (max.x - center.x, Vec2::X),
        (center.y - min.y, -Vec2::Y),
        (max.y - center.y, Vec2::Y),
    ];
    let (d, n) = faces.into_iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some((n, d + r))
}

/// How deep `mover` overlaps `obstacle`: normal pointing toward the mover and depth.
pub(crate) fn penetration(mover: &WorldShape, obstacle: &WorldShape) -> Option<(Vec2, f32)> {
    use WorldShape::*;
    match (*mover, *obstacle) {
        (Rect { min: a0, max: a1 }, Rect { min: b0, max: b1 }) => {
            let overlap = a1.min(b1) - a0.max(b0);
            if overlap.x <= 0.0 || overlap.y <= 0.0 {
                return None;
            }
            let d = mover.center() - obstacle.center();
            if overlap.x < overlap.y {
                Some((
                    Vec2::new(if d.x < 0.0 { -1.0 } else { 1.0 }, 0.0),
                    overlap.x,
                ))
            } else {
                Some((
                    Vec2::new(0.0, if d.y < 0.0 { -1.0 } else { 1.0 }),
                    overlap.y,
                ))
            }
        }
        (Circle { center, radius }, Rect { min, max }) => {
            circle_box_penetration(center, radius, min, max)
        }
        (
            Circle {
                center: a,
                radius: ra,
            },
            Circle {
                center: b,
                radius: rb,
            },
        ) => {
            let diff = a - b;
            let dist = diff.length();
            if dist >= ra + rb {
                return None;
            }
            let n = if dist > 1e-6 {
                diff / dist
            } else {
                Vec2::NEG_Y
            };
            Some((n, ra + rb - dist))
        }
        (Rect { min, max }, Circle { center, radius }) => {
            circle_box_penetration(center, radius, min, max).map(|(n, d)| (-n, d))
        }
        (Poly { .. }, _) | (_, Poly { .. }) => sat_penetration(mover, obstacle),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(cx: f32, cy: f32, w: f32, h: f32) -> WorldShape {
        WorldShape::Rect {
            min: Vec2::new(cx - w / 2.0, cy - h / 2.0),
            max: Vec2::new(cx + w / 2.0, cy + h / 2.0),
        }
    }

    fn circle(cx: f32, cy: f32, r: f32) -> WorldShape {
        WorldShape::Circle {
            center: Vec2::new(cx, cy),
            radius: r,
        }
    }

    fn turned_box(cx: f32, cy: f32, w: f32, h: f32, angle: f32) -> WorldShape {
        WorldShape::new(
            Shape2D::Rect {
                size: Vec2::new(w, h),
            },
            &Affine2::from_angle_translation(angle, Vec2::new(cx, cy)),
        )
    }

    #[test]
    fn boxes_and_circles_land_on_turned_boxes() {
        // A 45-degree "diamond" under a falling box: the box lands on its top corner.
        let diamond = turned_box(0.0, 100.0, 40.0, 40.0, std::f32::consts::FRAC_PI_4);
        assert!(matches!(diamond, WorldShape::Poly { n: 4, .. }));
        let top = 100.0 - 20.0 * 2f32.sqrt();
        let hit = sweep(&rect(0.0, 0.0, 20.0, 20.0), Vec2::new(0.0, 100.0), &diamond).unwrap();
        // The box bottom (y = 10) reaches the corner after (top - 10) px.
        assert!((hit.toi * 100.0 - (top - 10.0)).abs() < 1e-3, "{hit:?}");
        assert!(hit.normal.y < -0.7, "pushed up: {:?}", hit.normal);
        // A circle dropping onto a 30-degree slope hits along the slope's normal.
        let angle = 30f32.to_radians();
        let slope = turned_box(0.0, 100.0, 400.0, 20.0, angle);
        let up = Vec2::new(angle.sin(), -angle.cos());
        let hit = sweep(&circle(0.0, 0.0, 10.0), Vec2::new(0.0, 200.0), &slope).unwrap();
        assert!((hit.normal - up).length() < 1e-3, "{hit:?}");
        // Distance along y from the center to the slope surface, minus the radius.
        let surface = 100.0 - 10.0 / angle.cos();
        assert!(
            (hit.toi * 200.0 - (surface - 10.0 / angle.cos())).abs() < 0.05,
            "{hit:?}"
        );
        // Penetration and overlap work too.
        let (n, depth) =
            penetration(&circle(0.0, surface - 8.0 / angle.cos(), 10.0), &slope).unwrap();
        assert!(
            (n - up).length() < 1e-3 && (depth - 2.0).abs() < 0.05,
            "{n} {depth}"
        );
        assert!(slope.overlaps(&rect(0.0, 100.0, 4.0, 4.0)));
        assert!(!slope.overlaps(&rect(0.0, 40.0, 4.0, 4.0)));
    }

    #[test]
    fn box_falls_onto_box() {
        // 20px box at y=0 falling 100px onto a floor whose top is at y=50.
        let hit = sweep(
            &rect(0.0, 0.0, 20.0, 20.0),
            Vec2::new(0.0, 100.0),
            &rect(0.0, 100.0, 200.0, 100.0),
        )
        .unwrap();
        assert!((hit.toi - 0.4).abs() < 1e-5, "{hit:?}");
        assert_eq!(hit.normal, Vec2::NEG_Y);
        // Moving away never hits.
        assert!(
            sweep(
                &rect(0.0, 0.0, 20.0, 20.0),
                Vec2::new(0.0, -100.0),
                &rect(0.0, 100.0, 200.0, 100.0)
            )
            .is_none()
        );
        // Too short a motion does not reach it.
        assert!(
            sweep(
                &rect(0.0, 0.0, 20.0, 20.0),
                Vec2::new(0.0, 30.0),
                &rect(0.0, 100.0, 200.0, 100.0)
            )
            .is_none()
        );
    }

    #[test]
    fn circle_hits_box_face_and_corner() {
        let wall = rect(100.0, 0.0, 20.0, 100.0);
        let face = sweep(&circle(0.0, 0.0, 10.0), Vec2::new(200.0, 0.0), &wall).unwrap();
        assert!((face.toi - 0.4).abs() < 1e-5);
        assert_eq!(face.normal, Vec2::NEG_X);
        // Aim at the top-left corner (90, -50) diagonally: the normal is diagonal too.
        let corner = sweep(&circle(40.0, -100.0, 10.0), Vec2::new(100.0, 100.0), &wall).unwrap();
        assert!(
            corner.normal.x < -0.1 && corner.normal.y < -0.1,
            "{corner:?}"
        );
    }

    #[test]
    fn circles_and_box_vs_circle() {
        let hit = sweep(
            &circle(0.0, 0.0, 5.0),
            Vec2::new(100.0, 0.0),
            &circle(50.0, 0.0, 5.0),
        )
        .unwrap();
        assert!((hit.toi - 0.4).abs() < 1e-5);
        let hit = sweep(
            &rect(0.0, 0.0, 10.0, 10.0),
            Vec2::new(100.0, 0.0),
            &circle(50.0, 0.0, 5.0),
        )
        .unwrap();
        assert!((hit.toi - 0.4).abs() < 1e-5);
        assert_eq!(hit.normal, Vec2::NEG_X);
    }

    #[test]
    fn penetration_pushes_out_along_smallest_axis() {
        let (n, d) = penetration(
            &rect(0.0, 45.0, 20.0, 20.0),
            &rect(0.0, 100.0, 200.0, 100.0),
        )
        .unwrap();
        assert_eq!(n, Vec2::NEG_Y);
        assert!((d - 5.0).abs() < 1e-5);
        let (n, d) =
            penetration(&circle(0.0, 46.0, 10.0), &rect(0.0, 100.0, 200.0, 100.0)).unwrap();
        assert_eq!(n, Vec2::NEG_Y);
        assert!((d - 6.0).abs() < 1e-5);
        assert!(penetration(&circle(0.0, 30.0, 10.0), &rect(0.0, 100.0, 200.0, 100.0)).is_none());
    }

    fn at(x: f32, y: f32) -> Affine2 {
        Affine2::from_translation(Vec2::new(x, y))
    }

    #[test]
    fn circle_circle() {
        let a = WorldShape::new(Shape2D::Circle { radius: 10.0 }, &at(0.0, 0.0));
        let b = WorldShape::new(Shape2D::Circle { radius: 10.0 }, &at(19.0, 0.0));
        let c = WorldShape::new(Shape2D::Circle { radius: 10.0 }, &at(21.0, 0.0));
        assert!(a.overlaps(&b));
        assert!(!a.overlaps(&c));
    }

    #[test]
    fn circle_rect_and_scale() {
        let rect = WorldShape::new(
            Shape2D::Rect {
                size: Vec2::new(10.0, 10.0),
            },
            &Affine2::from_scale_angle_translation(Vec2::splat(2.0), 0.0, Vec2::ZERO),
        );
        // Scaled rect spans -10..10, so a small circle at x=12 with r=3 touches it.
        let circle = WorldShape::new(Shape2D::Circle { radius: 3.0 }, &at(12.0, 0.0));
        assert!(rect.overlaps(&circle));
        let far = WorldShape::new(Shape2D::Circle { radius: 1.0 }, &at(12.0, 0.0));
        assert!(!rect.overlaps(&far));
    }
}

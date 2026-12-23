//! Paths: Godot's `Curve2D` (Bézier points baked into evenly spaced samples),
//! the `Path2D` node that holds one, and `PathFollow2D`, which places its node
//! at a distance along its parent path.

use glam::Vec2;

use crate::{NodeId, NodeKind, SceneTree};

/// A point of a [`Curve2D`] with its Bézier handles (relative to `position`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CurvePoint {
    pub position: Vec2,
    /// Handle toward the previous point.
    pub in_handle: Vec2,
    /// Handle toward the next point.
    pub out_handle: Vec2,
}

/// A 2D Bézier curve (Godot's `Curve2D`). Points without handles make
/// straight lines. The curve is baked into points about `bake_interval`
/// apart, which is what followers move along.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve2D {
    points: Vec<CurvePoint>,
    /// Distance between baked points (Godot's default: 5 px).
    pub bake_interval: f32,
    baked: Option<Baked>,
}

/// A curve is baked into at most this many points; a longer one gets a wider
/// interval.
const MAX_BAKED_POINTS: usize = 100_000;

#[derive(Clone, Debug, PartialEq)]
struct Baked {
    interval: f32,
    points: Vec<Vec2>,
    dist: Vec<f32>,
}

impl Default for Curve2D {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            bake_interval: 5.0,
            baked: None,
        }
    }
}

fn bezier(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, t: f32) -> Vec2 {
    let u = 1.0 - t;
    p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t)
}

impl Curve2D {
    pub fn new() -> Self {
        Self::default()
    }

    /// A curve of straight lines through `points`.
    pub fn from_points(points: impl IntoIterator<Item = Vec2>) -> Self {
        let mut c = Self::new();
        for p in points {
            c.add_point(p, Vec2::ZERO, Vec2::ZERO);
        }
        c
    }

    pub fn add_point(&mut self, position: Vec2, in_handle: Vec2, out_handle: Vec2) {
        self.points.push(CurvePoint {
            position,
            in_handle,
            out_handle,
        });
        self.baked = None;
    }

    pub fn points(&self) -> &[CurvePoint] {
        &self.points
    }

    pub fn point_count(&self) -> usize {
        self.points.len()
    }

    pub fn set_point(&mut self, index: usize, point: CurvePoint) {
        if let Some(p) = self.points.get_mut(index) {
            *p = point;
            self.baked = None;
        }
    }

    pub fn remove_point(&mut self, index: usize) {
        if index < self.points.len() {
            self.points.remove(index);
            self.baked = None;
        }
    }

    pub fn clear_points(&mut self) {
        self.points.clear();
        self.baked = None;
    }

    /// The position on segment `i` (from point `i` to `i + 1`) at `t` in 0..1
    /// (Godot's `sample`).
    pub fn sample(&self, i: usize, t: f32) -> Vec2 {
        let Some(a) = self.points.get(i) else {
            return self.points.last().map_or(Vec2::ZERO, |p| p.position);
        };
        let Some(b) = self.points.get(i + 1) else {
            return a.position;
        };
        bezier(
            a.position,
            a.position + a.out_handle,
            b.position + b.in_handle,
            b.position,
            t.clamp(0.0, 1.0),
        )
    }

    fn bake(&self) -> Baked {
        let interval = self.bake_interval.max(0.01);
        // Points nothing can be measured to are left out.
        let usable = |p: &CurvePoint| {
            [p.position, p.in_handle, p.out_handle]
                .iter()
                .all(|v| v.abs().max_element() < 1e15 && !v.is_nan())
        };
        if !self.points.iter().all(usable) {
            let points = self.points.iter().copied().filter(usable).collect();
            return Self {
                points,
                bake_interval: self.bake_interval,
                baked: None,
            }
            .bake();
        }
        let n = self.points.len();
        if n < 2 {
            let points: Vec<Vec2> = self.points.iter().map(|p| p.position).collect();
            let dist = vec![0.0; points.len()];
            return Baked {
                interval,
                points,
                dist,
            };
        }
        // A fine polyline with arc lengths, then points every `interval`
        // along it (and every original point, so corners stay sharp).
        let segments: Vec<(Vec<Vec2>, f32)> = (0..n - 1)
            .map(|i| {
                let straight = self.points[i].out_handle == Vec2::ZERO
                    && self.points[i + 1].in_handle == Vec2::ZERO;
                let steps = if straight { 1 } else { 64 };
                let mut fine = vec![self.points[i].position];
                for k in 1..=steps {
                    fine.push(self.sample(i, k as f32 / steps as f32));
                }
                let len = fine.windows(2).map(|w| w[0].distance(w[1])).sum();
                (fine, len)
            })
            .collect();
        let length: f32 = segments.iter().map(|(_, len)| len).sum();
        let room = MAX_BAKED_POINTS.saturating_sub(n + 1).max(1);
        let spacing = interval.max(length / room as f32);
        let mut points = vec![self.points[0].position];
        let mut dist = vec![0.0];
        for (fine, seg_len) in segments {
            let count = (seg_len / spacing).round().max(1.0) as usize;
            let step = seg_len / count as f32;
            let start = *dist.last().expect("not empty");
            // Walk the fine polyline, emitting a point every `step`.
            let (mut walked, mut j) = (0.0f32, 0usize);
            for c in 1..=count {
                let target = step * c as f32;
                let point = if c == count {
                    fine[fine.len() - 1]
                } else {
                    loop {
                        let len = fine[j].distance(fine[j + 1]);
                        if walked + len >= target || j + 2 >= fine.len() {
                            let t = if len > 0.0 {
                                ((target - walked) / len).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            break fine[j].lerp(fine[j + 1], t);
                        }
                        walked += len;
                        j += 1;
                    }
                };
                let d = start + target.min(seg_len);
                points.push(point);
                dist.push(d);
            }
        }
        // Exact distances between the baked points (Godot recomputes them too).
        for k in 1..points.len() {
            dist[k] = dist[k - 1] + points[k - 1].distance(points[k]);
        }
        Baked {
            interval,
            points,
            dist,
        }
    }

    fn baked(&mut self) -> &Baked {
        let stale = self
            .baked
            .as_ref()
            .is_none_or(|b| b.interval != self.bake_interval.max(0.01));
        if stale {
            self.baked = Some(self.bake());
        }
        self.baked.as_ref().expect("just baked")
    }

    /// Baked points if the curve was baked already (for drawing without `&mut`).
    pub(crate) fn cached_points(&self) -> Option<&[Vec2]> {
        self.baked.as_ref().map(|b| b.points.as_slice())
    }

    /// The curve's length along its baked points (Godot's `get_baked_length`).
    pub fn baked_length(&mut self) -> f32 {
        self.baked().dist.last().copied().unwrap_or(0.0)
    }

    /// The evenly spaced points the curve is baked into.
    pub fn baked_points(&mut self) -> &[Vec2] {
        &self.baked().points
    }

    /// The baked segment containing `offset` and the fraction along it.
    fn locate(b: &Baked, offset: f32) -> (usize, f32) {
        let last = b.points.len() - 1;
        let offset = offset.clamp(0.0, b.dist[last]);
        let i = b
            .dist
            .partition_point(|&d| d <= offset)
            .saturating_sub(1)
            .min(last - 1);
        let span = b.dist[i + 1] - b.dist[i];
        let frac = if span > 0.0 {
            (offset - b.dist[i]) / span
        } else {
            0.0
        };
        (i, frac)
    }

    /// The point `offset` pixels along the curve (Godot's `sample_baked`),
    /// with a smooth (cubic) or straight (linear) blend between baked points.
    pub fn sample_baked(&mut self, offset: f32, cubic: bool) -> Vec2 {
        let b = self.baked();
        match b.points.len() {
            0 => return Vec2::ZERO,
            1 => return b.points[0],
            _ => {}
        }
        let (i, t) = Self::locate(b, offset);
        let (p1, p2) = (b.points[i], b.points[i + 1]);
        if !cubic {
            return p1.lerp(p2, t);
        }
        let p0 = if i > 0 { b.points[i - 1] } else { p1 };
        let p3 = b.points.get(i + 2).copied().unwrap_or(p2);
        // Catmull-Rom, like Godot's cubic_interpolate.
        0.5 * ((2.0 * p1)
            + (-p0 + p2) * t
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t
            + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t * t * t)
    }

    /// Position and heading (angle of the forward direction) at `offset`.
    pub fn sample_baked_with_rotation(&mut self, offset: f32, cubic: bool) -> (Vec2, f32) {
        let p = self.sample_baked(offset, cubic);
        let b = self.baked();
        if b.points.len() < 2 {
            return (p, 0.0);
        }
        let (i, t) = Self::locate(b, offset);
        // Blend the directions of the neighboring baked segments for smooth turns.
        let dir = |k: usize| (b.points[k + 1] - b.points[k]).normalize_or_zero();
        let here = dir(i);
        let forward = if t < 0.5 && i > 0 {
            dir(i - 1).lerp(here, t + 0.5)
        } else if t >= 0.5 && i + 2 < b.points.len() {
            here.lerp(dir(i + 1), t - 0.5)
        } else {
            here
        };
        (p, forward.y.atan2(forward.x))
    }

    /// The offset of the curve point closest to `to` (Godot's `get_closest_offset`).
    pub fn closest_offset(&mut self, to: Vec2) -> f32 {
        let b = self.baked();
        if b.points.len() < 2 {
            return 0.0;
        }
        let mut best = (f32::MAX, 0.0);
        for i in 0..b.points.len() - 1 {
            let (a, c) = (b.points[i], b.points[i + 1]);
            let e = c - a;
            let t = ((to - a).dot(e) / e.length_squared().max(1e-12)).clamp(0.0, 1.0);
            let d = (a + e * t).distance_squared(to);
            if d < best.0 {
                best = (d, b.dist[i] + (b.dist[i + 1] - b.dist[i]) * t);
            }
        }
        best.1
    }

    /// The point on the curve closest to `to`.
    pub fn closest_point(&mut self, to: Vec2) -> Vec2 {
        let offset = self.closest_offset(to);
        self.sample_baked(offset, false)
    }
}

/// State of a `PathFollow2D` node (Godot's defaults: loops, rotates, cubic).
#[derive(Clone, Debug, PartialEq)]
pub struct PathFollow {
    pub(crate) progress: f32,
    /// Set by `set_progress_ratio` before the path's length is known.
    pub(crate) pending_ratio: Option<f32>,
    pub(crate) length: f32,
    /// Offset along the path (in the turned frame when `rotates`).
    pub h_offset: f32,
    /// Offset across the path.
    pub v_offset: f32,
    /// Turn the node so +X points along the path.
    pub rotates: bool,
    pub cubic_interp: bool,
    /// Wrap progress past the ends (for closed paths).
    pub looping: bool,
}

impl Default for PathFollow {
    fn default() -> Self {
        Self {
            progress: 0.0,
            pending_ratio: None,
            length: 0.0,
            h_offset: 0.0,
            v_offset: 0.0,
            rotates: true,
            cubic_interp: true,
            looping: true,
        }
    }
}

impl PathFollow {
    /// Distance along the path in pixels.
    pub fn progress(&self) -> f32 {
        self.progress
    }

    /// Progress as a fraction of the path's length (0 to 1).
    pub fn progress_ratio(&self) -> f32 {
        if self.length > 0.0 {
            self.progress / self.length
        } else {
            self.pending_ratio.unwrap_or(0.0)
        }
    }

    /// Sets the progress (wrapped or clamped on the next update, as in Godot).
    pub fn set_progress(&mut self, progress: f32) {
        self.progress = progress;
        self.pending_ratio = None;
    }

    pub fn set_progress_ratio(&mut self, ratio: f32) {
        if self.length > 0.0 {
            self.set_progress(ratio * self.length);
        } else {
            self.pending_ratio = Some(ratio);
        }
    }

    /// Godot's `set_progress` rules: loops wrap with fposmod (keeping a
    /// non-zero multiple of the length at the end), otherwise clamp.
    fn wrap(&mut self, length: f32) {
        self.length = length;
        if let Some(r) = self.pending_ratio.take() {
            self.progress = r * length;
        }
        if length <= 0.0 {
            return;
        }
        let p = self.progress;
        if self.looping {
            let mut w = p.rem_euclid(length);
            if p.abs() > 1e-6 && w.abs() < 1e-6 {
                w = length;
            }
            self.progress = w;
        } else {
            self.progress = p.clamp(0.0, length);
        }
    }
}

impl SceneTree {
    pub fn curve(&self, path: NodeId) -> Option<&Curve2D> {
        match &self.node(path)?.kind {
            NodeKind::Path2D(c) => Some(c),
            _ => None,
        }
    }

    pub fn curve_mut(&mut self, path: NodeId) -> Option<&mut Curve2D> {
        match &mut self.node_mut(path)?.kind {
            NodeKind::Path2D(c) => Some(c),
            _ => None,
        }
    }

    pub fn path_follow(&self, id: NodeId) -> Option<&PathFollow> {
        match &self.node(id)?.kind {
            NodeKind::PathFollow2D(f) => Some(f),
            _ => None,
        }
    }

    pub fn path_follow_mut(&mut self, id: NodeId) -> Option<&mut PathFollow> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::PathFollow2D(f) => Some(f),
            _ => None,
        }
    }

    /// Sets a follower's progress and moves it there now (Godot's `progress`).
    pub fn set_path_progress(&mut self, id: NodeId, progress: f32) {
        if let Some(f) = self.path_follow_mut(id) {
            f.set_progress(progress);
            self.update_path_follow(id);
        }
    }

    /// Sets a follower's progress as a fraction of its path (`progress_ratio`).
    pub fn set_path_progress_ratio(&mut self, id: NodeId, ratio: f32) {
        if let Some(f) = self.path_follow_mut(id) {
            f.set_progress_ratio(ratio);
            self.update_path_follow(id);
        }
    }

    /// Places every `PathFollow2D` on its parent path (after tweens or
    /// animations changed `progress`).
    pub(crate) fn update_path_follows(&mut self) {
        let ids: Vec<NodeId> = self
            .tree_order()
            .into_iter()
            .filter(|&id| {
                matches!(
                    self.node(id).map(|n| &n.kind),
                    Some(NodeKind::PathFollow2D(_))
                )
            })
            .collect();
        for id in ids {
            self.update_path_follow(id);
        }
    }

    fn update_path_follow(&mut self, id: NodeId) {
        let Some(parent) = self.node(id).and_then(|n| n.parent) else {
            return;
        };
        let Some(NodeKind::Path2D(curve)) = self.node_mut(parent).map(|n| &mut n.kind) else {
            return;
        };
        let length = curve.baked_length();
        let Some(f) = self.path_follow_mut(id) else {
            return;
        };
        f.wrap(length);
        if length <= 0.0 {
            return;
        }
        let (progress, rotates, cubic, h, v) = (
            f.progress,
            f.rotates,
            f.cubic_interp,
            f.h_offset,
            f.v_offset,
        );
        let Some(NodeKind::Path2D(curve)) = self.node_mut(parent).map(|n| &mut n.kind) else {
            return;
        };
        let (pos, angle) = if rotates {
            let (p, a) = curve.sample_baked_with_rotation(progress, cubic);
            (p + Vec2::from_angle(a).rotate(Vec2::new(h, v)), Some(a))
        } else {
            (curve.sample_baked(progress, cubic) + Vec2::new(h, v), None)
        };
        if let Some(n) = self.node_mut(id) {
            n.transform.position = pos;
            if let Some(a) = angle {
                n.transform.rotation = a;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec2;

    #[test]
    fn straight_paths_bake_evenly() {
        let mut c = Curve2D::from_points([vec2(0.0, 0.0), vec2(100.0, 0.0), vec2(100.0, 50.0)]);
        assert_eq!(c.baked_length(), 150.0);
        assert_eq!(c.baked_points().len(), 31, "every 5 px, corners kept");
        assert_eq!(c.sample_baked(50.0, false), vec2(50.0, 0.0));
        assert_eq!(c.sample_baked(125.0, false), vec2(100.0, 25.0));
        assert_eq!(c.sample_baked(-10.0, true), vec2(0.0, 0.0));
        assert_eq!(c.sample_baked(1000.0, true), vec2(100.0, 50.0));
        let (_, a) = c.sample_baked_with_rotation(40.0, true);
        assert!(a.abs() < 1e-5);
        let (_, a) = c.sample_baked_with_rotation(130.0, true);
        assert!((a - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        assert_eq!(c.closest_offset(vec2(120.0, 30.0)), 130.0);
    }

    #[test]
    fn bezier_handles_make_curves() {
        // A quarter circle of radius 100 from Bézier handles (k ≈ 0.5523).
        let k = 55.23;
        let mut c = Curve2D::new();
        c.add_point(vec2(100.0, 0.0), Vec2::ZERO, vec2(0.0, k));
        c.add_point(vec2(0.0, 100.0), vec2(k, 0.0), Vec2::ZERO);
        let len = c.baked_length();
        let quarter = std::f32::consts::FRAC_PI_2 * 100.0;
        assert!((len - quarter).abs() < 0.5, "{len} vs {quarter}");
        for i in 0..=10 {
            let p = c.sample_baked(len * i as f32 / 10.0, true);
            assert!((p.length() - 100.0).abs() < 0.3, "{p} is on the circle");
        }
    }

    #[test]
    fn progress_wraps_like_godot() {
        let mut f = PathFollow::default();
        f.set_progress(250.0);
        f.wrap(100.0);
        assert_eq!(f.progress(), 50.0);
        f.set_progress(200.0);
        f.wrap(100.0);
        assert_eq!(f.progress(), 100.0, "an exact lap stays at the end");
        f.set_progress(-30.0);
        f.wrap(100.0);
        assert_eq!(f.progress(), 70.0);
        f.looping = false;
        f.set_progress(130.0);
        f.wrap(100.0);
        assert_eq!(f.progress(), 100.0);
        f.set_progress_ratio(0.25);
        assert_eq!(f.progress(), 25.0);
    }
}

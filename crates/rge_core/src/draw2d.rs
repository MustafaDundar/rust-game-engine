//! Vector drawing nodes: `Polygon2D` (a filled polygon) and `Line2D` (a
//! polyline with joints and caps), mirroring Godot's nodes of those names.

use glam::{Affine2, Vec2};

use crate::Color;
use crate::render_list::{DrawItem, DrawShape};

/// A filled polygon (Godot's `Polygon2D`), convex or concave.
#[derive(Clone, Debug, PartialEq)]
pub struct Polygon2D {
    /// Outline in the node's space, either winding.
    pub polygon: Vec<Vec2>,
    pub color: Color,
    /// Moves every point (Godot's `offset`).
    pub offset: Vec2,
    /// Triangulation of `polygon`, rebuilt when the points change.
    pub(crate) cache: Option<(Vec<Vec2>, Vec<[usize; 3]>)>,
}

impl Polygon2D {
    pub fn new(polygon: Vec<Vec2>, color: Color) -> Self {
        Self {
            polygon,
            color,
            offset: Vec2::ZERO,
            cache: None,
        }
    }

    /// Refreshes the cached triangles if the outline changed.
    pub(crate) fn triangles(&mut self) -> &[[usize; 3]] {
        if self
            .cache
            .as_ref()
            .is_none_or(|(pts, _)| *pts != self.polygon)
        {
            self.cache = Some((
                self.polygon.clone(),
                crate::geometry::triangulate(&self.polygon),
            ));
        }
        &self.cache.as_ref().expect("just set").1
    }
}

/// How a [`Line2D`] turns at its points (Godot's `LineJointMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum LineJoint {
    /// Pointed corners, beveled past `sharp_limit`.
    #[default]
    Sharp,
    Bevel,
    Round,
}

/// How a [`Line2D`] ends (Godot's `LineCapMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum LineCap {
    #[default]
    None,
    /// Extends the line by half its width.
    Box,
    Round,
}

/// A polyline (Godot's `Line2D`). Defaults match Godot: 10 px wide, white,
/// sharp joints with a sharp limit of 2, no caps.
#[derive(Clone, Debug, PartialEq)]
pub struct Line2D {
    pub points: Vec<Vec2>,
    pub width: f32,
    pub default_color: Color,
    /// Connects the last point back to the first.
    pub closed: bool,
    pub joint_mode: LineJoint,
    pub begin_cap_mode: LineCap,
    pub end_cap_mode: LineCap,
    /// Sharp corners longer than this many half-widths are beveled.
    pub sharp_limit: f32,
}

impl Default for Line2D {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            width: 10.0,
            default_color: Color::WHITE,
            closed: false,
            joint_mode: LineJoint::Sharp,
            begin_cap_mode: LineCap::None,
            end_cap_mode: LineCap::None,
            sharp_limit: 2.0,
        }
    }
}

impl Line2D {
    pub fn new(points: Vec<Vec2>, width: f32, color: Color) -> Self {
        Self {
            points,
            width,
            default_color: color,
            ..Self::default()
        }
    }

    pub fn add_point(&mut self, p: Vec2) {
        self.points.push(p);
    }

    /// The pieces of the line in its own space, as (transform, shape) pairs:
    /// rotated rectangles for segments, triangles and circles for joints and
    /// caps. Overlaps between pieces show with see-through colors.
    pub(crate) fn pieces(&self) -> Vec<(Affine2, DrawShape)> {
        let mut out = Vec::new();
        let mut pts: Vec<Vec2> = self.points.clone();
        pts.dedup_by(|a, b| a.distance_squared(*b) < 1e-8);
        if self.closed && pts.len() > 2 && pts[0].distance_squared(pts[pts.len() - 1]) < 1e-8 {
            pts.pop();
        }
        let h = self.width * 0.5;
        if pts.len() < 2 || h <= 0.0 {
            return out;
        }
        let closed = self.closed && pts.len() > 2;
        let n = pts.len();
        let segments = if closed { n } else { n - 1 };
        let dir = |i: usize| (pts[(i + 1) % n] - pts[i]).normalize_or_zero();
        let circle = |at: Vec2| {
            (
                Affine2::from_scale_angle_translation(
                    Vec2::splat(self.width),
                    0.0,
                    at - Vec2::splat(h),
                ),
                DrawShape::Circle,
            )
        };
        for i in 0..segments {
            let (mut a, mut b) = (pts[i], pts[(i + 1) % n]);
            let d = dir(i);
            if !closed && i == 0 && self.begin_cap_mode == LineCap::Box {
                a -= d * h;
            }
            if !closed && i == segments - 1 && self.end_cap_mode == LineCap::Box {
                b += d * h;
            }
            let e = b - a;
            out.push((
                Affine2::from_scale_angle_translation(
                    Vec2::new(e.length(), self.width),
                    e.y.atan2(e.x),
                    a - d.perp() * h,
                ),
                DrawShape::Rect,
            ));
        }
        // Joints at inner points (every point when closed).
        let joints: Vec<usize> = if closed {
            (0..n).collect()
        } else {
            (1..n - 1).collect()
        };
        for i in joints {
            let p = pts[i];
            let (d0, d1) = (dir((i + n - 1) % n), dir(i));
            let turn = d0.perp_dot(d1);
            if turn.abs() < 1e-6 && d0.dot(d1) > 0.0 {
                continue; // straight on
            }
            if self.joint_mode == LineJoint::Round {
                out.push(circle(p));
                continue;
            }
            // The outer side of the turn.
            let s = if turn > 0.0 { -1.0 } else { 1.0 };
            let o0 = p + d0.perp() * (h * s);
            let o1 = p + d1.perp() * (h * s);
            let tri = |a, b, c| (DrawItem::triangle_transform(a, b, c), DrawShape::Triangle);
            let ordered = |a: Vec2, b: Vec2, c: Vec2| {
                // The renderer does not care about winding; keep it consistent anyway.
                if (b - a).perp_dot(c - a) >= 0.0 {
                    tri(a, b, c)
                } else {
                    tri(a, c, b)
                }
            };
            let miter_dir = (d0.perp() + d1.perp()).normalize_or_zero() * s;
            let cos_half = miter_dir.dot(d0.perp() * s);
            let miter_len = if cos_half > 1e-4 {
                h / cos_half
            } else {
                f32::INFINITY
            };
            if self.joint_mode == LineJoint::Sharp && miter_len <= self.sharp_limit * h {
                let tip = p + miter_dir * miter_len;
                out.push(ordered(p, o0, tip));
                out.push(ordered(p, tip, o1));
            } else {
                out.push(ordered(p, o0, o1));
            }
        }
        if !closed {
            if self.begin_cap_mode == LineCap::Round {
                out.push(circle(pts[0]));
            }
            if self.end_cap_mode == LineCap::Round {
                out.push(circle(pts[n - 1]));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec2;

    #[test]
    fn line_pieces_for_joints_and_caps() {
        let mut line = Line2D::new(
            vec![vec2(0.0, 0.0), vec2(100.0, 0.0), vec2(100.0, 100.0)],
            10.0,
            Color::WHITE,
        );
        // Two segments + a right-angle miter (two triangles): 90° is within the limit of 2.
        let kinds: Vec<DrawShape> = line.pieces().iter().map(|p| p.1).collect();
        assert_eq!(
            kinds,
            [
                DrawShape::Rect,
                DrawShape::Rect,
                DrawShape::Triangle,
                DrawShape::Triangle
            ]
        );
        // The miter tip is at the outer corner (105, -5).
        let tips: Vec<Vec2> = line.pieces()[2..]
            .iter()
            .flat_map(|(t, _)| {
                [
                    t.transform_point2(vec2(1.0, 0.0)),
                    t.transform_point2(vec2(1.0, 1.0)),
                ]
            })
            .collect();
        assert!(
            tips.iter().any(|p| p.distance(vec2(105.0, -5.0)) < 1e-3),
            "{tips:?}"
        );

        line.joint_mode = LineJoint::Round;
        line.begin_cap_mode = LineCap::Round;
        line.end_cap_mode = LineCap::Box;
        let pieces = line.pieces();
        assert_eq!(
            pieces.iter().filter(|p| p.1 == DrawShape::Circle).count(),
            2
        );
        // The box cap extends the last segment to y = 105.
        let end = pieces[1].0.transform_point2(vec2(1.0, 0.5));
        assert!(end.distance(vec2(100.0, 105.0)) < 1e-3, "{end}");

        // A sharp hairpin is beveled (one triangle).
        let hairpin = Line2D::new(
            vec![vec2(0.0, 0.0), vec2(100.0, 0.0), vec2(0.0, 5.0)],
            10.0,
            Color::WHITE,
        );
        assert_eq!(
            hairpin
                .pieces()
                .iter()
                .filter(|p| p.1 == DrawShape::Triangle)
                .count(),
            1
        );

        // A closed square has four segments and four joints.
        let mut sq = Line2D::new(
            vec![
                vec2(0.0, 0.0),
                vec2(10.0, 0.0),
                vec2(10.0, 10.0),
                vec2(0.0, 10.0),
            ],
            2.0,
            Color::WHITE,
        );
        sq.closed = true;
        assert_eq!(sq.pieces().len(), 4 + 4 * 2);
    }

    #[test]
    fn triangle_transform_maps_the_corners() {
        let (a, b, c) = (vec2(3.0, 4.0), vec2(10.0, 4.0), vec2(5.0, 12.0));
        let t = DrawItem::triangle_transform(a, b, c);
        assert_eq!(t.transform_point2(vec2(0.0, 0.0)), a);
        assert_eq!(t.transform_point2(vec2(1.0, 0.0)), b);
        assert_eq!(t.transform_point2(vec2(1.0, 1.0)), c);
    }
}

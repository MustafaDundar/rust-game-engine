use glam::{Affine2, Vec2};

use crate::Shape2D;

/// A shape placed in world space. Rotation is ignored: rectangles are axis-aligned.
#[derive(Clone, Copy, Debug)]
pub(crate) enum WorldShape {
    Circle { center: Vec2, radius: f32 },
    Rect { min: Vec2, max: Vec2 },
}

impl WorldShape {
    pub(crate) fn new(shape: Shape2D, global: &Affine2) -> Self {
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
        }
    }

    /// Like [`Self::new`], but a turned rectangle becomes the axis-aligned box around it.
    pub(crate) fn rotated(shape: Shape2D, global: &Affine2) -> Self {
        match shape {
            Shape2D::Circle { .. } => Self::new(shape, global),
            Shape2D::Rect { size } => {
                let h = size * 0.5;
                let m = global.matrix2;
                let ext = Vec2::new(
                    (m.x_axis.x * h.x).abs() + (m.y_axis.x * h.y).abs(),
                    (m.x_axis.y * h.x).abs() + (m.y_axis.y * h.y).abs(),
                );
                WorldShape::Rect {
                    min: global.translation - ext,
                    max: global.translation + ext,
                }
            }
        }
    }

    pub(crate) fn overlaps(&self, other: &WorldShape) -> bool {
        use WorldShape::*;
        match (*self, *other) {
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

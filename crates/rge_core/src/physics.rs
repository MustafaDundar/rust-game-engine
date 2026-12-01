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

#[cfg(test)]
mod tests {
    use super::*;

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

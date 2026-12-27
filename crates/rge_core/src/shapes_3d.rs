//! The shapes of 3D bodies, by themselves and placed in the world.

use glam::{Affine3, Mat3, Vec3};

use crate::Transform3D;

/// What a [`Shape3D`] is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShapeKind3D {
    /// As large as `size` (Godot's `BoxShape3D`).
    #[default]
    Box,
    /// With `radius` (Godot's `SphereShape3D`).
    Sphere,
    /// Upright, with `radius`, and as high as `height` with both round ends
    /// (Godot's `CapsuleShape3D`).
    Capsule,
    /// An endless floor: everything below the node, where its -Y points, is
    /// solid (Godot's `WorldBoundaryShape3D`). For bodies that do not move.
    WorldBoundary,
}

/// The shape of a 3D body, with the node in its middle. It turns with the node
/// and grows with its scale.
///
/// All kinds keep all numbers, and each uses only its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape3D {
    pub kind: ShapeKind3D,
    /// Of a box, in meters.
    pub size: Vec3,
    /// Of a sphere or a capsule.
    pub radius: f32,
    /// Of a capsule, from end to end. At least twice the radius counts.
    pub height: f32,
}

impl Default for Shape3D {
    /// A box of one meter.
    fn default() -> Self {
        Self {
            kind: ShapeKind3D::Box,
            size: Vec3::ONE,
            radius: 0.5,
            height: 2.0,
        }
    }
}

impl Shape3D {
    pub fn new_box(size: Vec3) -> Self {
        Self {
            size,
            ..Self::default()
        }
    }

    pub fn sphere(radius: f32) -> Self {
        Self {
            kind: ShapeKind3D::Sphere,
            radius,
            ..Self::default()
        }
    }

    pub fn capsule(radius: f32, height: f32) -> Self {
        Self {
            kind: ShapeKind3D::Capsule,
            radius,
            height,
            ..Self::default()
        }
    }

    pub fn world_boundary() -> Self {
        Self {
            kind: ShapeKind3D::WorldBoundary,
            ..Self::default()
        }
    }
}

/// A [`Shape3D`] in the world. All numbers are finite and all sizes above 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WorldShape3D {
    Box {
        center: Vec3,
        /// The directions of its sides: a rotation.
        axes: Mat3,
        /// Half of its size along these.
        half: Vec3,
    },
    Sphere {
        center: Vec3,
        radius: f32,
    },
    /// All that is nearer to the line from `a` to `b` than `radius`.
    Capsule {
        a: Vec3,
        b: Vec3,
        radius: f32,
    },
    /// All points `p` with `normal.dot(p) <= offset`.
    HalfSpace {
        normal: Vec3,
        offset: f32,
    },
}

impl WorldShape3D {
    /// `None` for a shape without a size, or with numbers that are not finite.
    pub fn new(shape: &Shape3D, global: &Affine3) -> Option<Self> {
        if !global.is_finite() {
            return None;
        }
        let place = Transform3D::from_affine(global);
        let (center, scale) = (place.position, place.scale.abs());
        let axes = Mat3::from_quat(place.rotation);
        let is_size = |v: f32| v > 0.0 && v.is_finite();
        match shape.kind {
            ShapeKind3D::Box => {
                let half = shape.size * scale * 0.5;
                let has_size = half.to_array().into_iter().all(is_size);
                has_size.then_some(Self::Box { center, axes, half })
            }
            ShapeKind3D::Sphere => {
                let radius = shape.radius * scale.max_element();
                is_size(radius).then_some(Self::Sphere { center, radius })
            }
            ShapeKind3D::Capsule => {
                let radius = shape.radius * scale.x.max(scale.z);
                let middle = (shape.height * scale.y * 0.5 - radius).max(0.0);
                let up = axes.y_axis * middle;
                (is_size(radius) && middle.is_finite()).then_some(Self::Capsule {
                    a: center - up,
                    b: center + up,
                    radius,
                })
            }
            ShapeKind3D::WorldBoundary => {
                // A mirrored node has the sign in the scale.
                let normal = axes.y_axis * place.scale.y.signum();
                Some(Self::HalfSpace {
                    normal,
                    offset: normal.dot(center),
                })
            }
        }
    }

    /// The smallest and the largest corner of the box around it. That of a
    /// half-space is endless.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        match *self {
            Self::Box { center, axes, half } => {
                let reach = axes.x_axis.abs() * half.x
                    + axes.y_axis.abs() * half.y
                    + axes.z_axis.abs() * half.z;
                (center - reach, center + reach)
            }
            Self::Sphere { center, radius } => (center - radius, center + radius),
            Self::Capsule { a, b, radius } => (a.min(b) - radius, a.max(b) + radius),
            Self::HalfSpace { .. } => (Vec3::NEG_INFINITY, Vec3::INFINITY),
        }
    }

    pub fn moved(self, by: Vec3) -> Self {
        match self {
            Self::Box { center, axes, half } => Self::Box {
                center: center + by,
                axes,
                half,
            },
            Self::Sphere { center, radius } => Self::Sphere {
                center: center + by,
                radius,
            },
            Self::Capsule { a, b, radius } => Self::Capsule {
                a: a + by,
                b: b + by,
                radius,
            },
            Self::HalfSpace { normal, offset } => Self::HalfSpace {
                normal,
                offset: offset + normal.dot(by),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, vec3};

    #[test]
    fn shapes_grow_and_turn_with_the_node() {
        let turn = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let at = vec3(1.0, 2.0, 3.0);
        let global = Affine3::from_scale_rotation_translation(Vec3::splat(2.0), turn, at);
        let bounds = |shape| WorldShape3D::new(&shape, &global).unwrap().bounds();
        let near = |(a, b): (Vec3, Vec3), half: Vec3| {
            assert!(a.abs_diff_eq(at - half, 1e-5) && b.abs_diff_eq(at + half, 1e-5));
        };
        near(
            bounds(Shape3D::new_box(vec3(1.0, 2.0, 3.0))),
            vec3(2.0, 1.0, 3.0),
        );
        near(bounds(Shape3D::sphere(0.5)), Vec3::ONE);
        near(bounds(Shape3D::capsule(0.5, 2.0)), vec3(2.0, 1.0, 1.0));
        // A capsule lower than wide is a ball.
        near(bounds(Shape3D::capsule(0.5, 0.1)), Vec3::ONE);
        let floor = WorldShape3D::new(&Shape3D::world_boundary(), &global).unwrap();
        let WorldShape3D::HalfSpace { normal, offset } = floor else {
            panic!("{floor:?}");
        };
        assert!(normal.abs_diff_eq(Vec3::NEG_X, 1e-6) && (offset + 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_mirrored_floor_faces_where_the_node_points_up() {
        for scale in [
            vec3(-1.0, 1.0, 1.0),
            vec3(1.0, 1.0, -1.0),
            vec3(1.0, -1.0, 1.0),
            vec3(-1.0, -2.0, 1.0),
            Vec3::NEG_ONE,
        ] {
            let floor = WorldShape3D::new(&Shape3D::world_boundary(), &Affine3::from_scale(scale));
            let Some(WorldShape3D::HalfSpace { normal, .. }) = floor else {
                panic!("{floor:?}");
            };
            let up = Vec3::Y * scale.y.signum();
            assert!(normal.abs_diff_eq(up, 1e-6), "{scale}: {normal}");
        }
    }

    #[test]
    fn shapes_without_a_size_are_none() {
        let at = |scale| Affine3::from_scale(Vec3::splat(scale));
        for shape in [
            Shape3D::new_box(vec3(1.0, 0.0, 1.0)),
            Shape3D::new_box(vec3(1.0, f32::NAN, 1.0)),
            Shape3D::sphere(-1.0),
            Shape3D::sphere(f32::INFINITY),
            Shape3D::capsule(0.0, 2.0),
            Shape3D::capsule(0.5, f32::INFINITY),
        ] {
            assert_eq!(WorldShape3D::new(&shape, &at(1.0)), None, "{shape:?}");
        }
        assert_eq!(WorldShape3D::new(&Shape3D::sphere(1.0), &at(0.0)), None);
        assert_eq!(
            WorldShape3D::new(&Shape3D::sphere(1.0), &at(f32::NAN)),
            None
        );
    }
}

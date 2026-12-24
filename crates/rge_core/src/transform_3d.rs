//! `Transform3D`: where a 3D node is, how it is turned and how large it is.

use glam::{Affine3, Affine3A, EulerRot, Mat3, Quat, Vec3};

/// Position, rotation and scale in 3D (no skew).
///
/// Lengths are in metres. X points right, Y up and -Z forward, as in Godot.
///
/// ```
/// use rge_core::prelude::*;
/// // One metre up, turned a quarter to the left.
/// let t = Transform3D::from_euler(vec3(0.0, 1.0, 0.0), vec3(0.0, 90f32.to_radians(), 0.0));
/// assert!(t.forward().distance(vec3(-1.0, 0.0, 0.0)) < 1e-6);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform3D {
    pub position: Vec3,
    /// Its length should be 1. Else it is corrected where it is used, not here.
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Transform3D {
    pub const IDENTITY: Self = Self {
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub fn from_position(position: Vec3) -> Self {
        Self {
            position,
            ..Self::IDENTITY
        }
    }

    /// Turned by `radians.y` around Y (yaw), then by `x` around its own X
    /// (pitch), then by `z` around its own Z (roll): Godot's order, YXZ.
    pub fn from_euler(position: Vec3, radians: Vec3) -> Self {
        Self {
            position,
            rotation: Quat::from_euler(EulerRot::YXZ, radians.y, radians.x, radians.z),
            ..Self::IDENTITY
        }
    }

    /// Angles in radians that make this rotation, in the order of
    /// [`Self::from_euler`]. Others may make it too: the pitch is never beyond a
    /// quarter turn here.
    pub fn euler(&self) -> Vec3 {
        let q = unit(self.rotation);
        let (y, x, _) = q.to_euler(EulerRot::YXZ);
        // The roll is what these two leave. Almost straight up or down the yaw
        // is hardly known, and a roll worked out alone would not make up for it.
        let left = Quat::from_euler(EulerRot::YXZ, y, x, 0.0).inverse() * q;
        let left = if left.w < 0.0 { -left } else { left };
        Vec3::new(x, y, 2.0 * left.z.atan2(left.w))
    }

    /// Where -Z points, in the parent's space (length 1).
    pub fn forward(&self) -> Vec3 {
        // A negative scale turns the axis around.
        unit(self.rotation) * Vec3::NEG_Z * 1f32.copysign(self.scale.z)
    }

    pub fn to_affine(&self) -> Affine3 {
        self.matrix().into()
    }

    pub(crate) fn matrix(&self) -> Affine3A {
        let rotation = unit(self.rotation);
        Affine3A::from_scale_rotation_translation(self.scale, rotation, self.position)
    }

    /// The nearest thing to a matrix without skew: -Z points the same way, and Y
    /// as much the same way as it can. A mirrored matrix gets a negative scale
    /// on all three axes.
    pub fn from_affine(a: &Affine3) -> Self {
        let m = a.matrix3;
        let sign = if m.determinant() < 0.0 { -1.0 } else { 1.0 };
        let length = |v: Vec3| sign * v.length();
        Self {
            position: a.translation,
            rotation: Quat::from_mat3(&axes(m.x_axis * sign, m.y_axis * sign, m.z_axis * sign)),
            scale: Vec3::new(length(m.x_axis), length(m.y_axis), length(m.z_axis)),
        }
    }

    /// Whether both have the same bits: 0 and -0 differ, and NaN is itself.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        let bits = |v: Vec3| v.to_array().map(f32::to_bits);
        bits(self.position) == bits(other.position)
            && is_same_rotation(self.rotation, other.rotation)
            && bits(self.scale) == bits(other.scale)
    }
}

impl Default for Transform3D {
    fn default() -> Self {
        Self::IDENTITY
    }
}

pub(crate) fn is_same_rotation(a: Quat, b: Quat) -> bool {
    a.to_array().map(f32::to_bits) == b.to_array().map(f32::to_bits)
}

/// `q` with length 1, or no rotation if it is too short or not finite. One that
/// is as good as 1 already keeps its bits.
pub(crate) fn unit(q: Quat) -> Quat {
    let squared = q.length_squared();
    if (squared - 1.0).abs() <= 1e-5 {
        q
    } else if squared.is_finite() && squared > 1e-12 {
        q * squared.sqrt().recip()
    } else {
        Quat::IDENTITY
    }
}

/// The turn that leads from `a` to `b` the short way: its axis times its angle.
pub(crate) fn turn_between(a: Quat, b: Quat) -> Vec3 {
    let turn = unit(a).inverse() * unit(b);
    // The same rotation, but the long way.
    let turn = if turn.w < 0.0 { -turn } else { turn };
    turn.to_scaled_axis()
}

/// `q` with a turn made after it, around its own axes. Half of
/// [`turn_between`] leads half the way, and twice as much goes beyond.
pub(crate) fn turned(q: Quat, turn: Vec3) -> Quat {
    unit(unit(q) * Quat::from_scaled_axis(turn))
}

/// The axes of a rotation: `z` keeps its direction, `y` as much of it as is
/// left, and `x` is at right angles to both. Those that have no direction get
/// one that fits the others.
fn axes(x: Vec3, y: Vec3, z: Vec3) -> Mat3 {
    let direction = |v: Vec3| v.try_normalize();
    let (x, y) = (direction(x), direction(y));
    let across = |a: Option<Vec3>, b: Option<Vec3>| {
        let v = a?.cross(b?);
        // Else they are as good as parallel.
        (v.length_squared() > 1e-10).then(|| v.normalize())
    };
    let z = direction(z)
        .or_else(|| across(x, y))
        .or_else(|| (y.or(x)).map(Vec3::any_orthonormal_vector))
        .unwrap_or(Vec3::Z);
    // `y` without its part along `z` is what two turns to the side leave of it.
    let x = across(y, Some(z))
        .or_else(|| across(across(Some(z), x), Some(z)))
        .unwrap_or_else(|| z.any_orthonormal_vector());
    Mat3::from_cols(x, z.cross(x), z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::vec3;

    const TURN: Vec3 = vec3(0.3, -1.1, 0.7);

    fn is_near(a: &Affine3, b: &Affine3) -> bool {
        a.abs_diff_eq(*b, 1e-5)
    }

    fn turned(scale: Vec3) -> Transform3D {
        let t = Transform3D::from_euler(vec3(4.0, -5.0, 6.0), TURN);
        Transform3D { scale, ..t }
    }

    #[test]
    fn angles_turn_around_y_then_x_then_z() {
        let t = turned(Vec3::ONE);
        let one_by_one = Quat::from_rotation_y(TURN.y)
            * Quat::from_rotation_x(TURN.x)
            * Quat::from_rotation_z(TURN.z);
        assert!(t.rotation.abs_diff_eq(one_by_one, 1e-6));
        assert!(t.euler().abs_diff_eq(TURN, 1e-6));
        // Looking up turns nothing to the side.
        let up = Transform3D::from_euler(Vec3::ZERO, vec3(0.5, 0.0, 0.0)).forward();
        assert!(up.abs_diff_eq(vec3(0.0, 0.5f32.sin(), -0.5f32.cos()), 1e-6));
    }

    #[test]
    fn angles_almost_straight_up_make_the_same_rotation() {
        for i in 0..400 {
            let pitch = 90.0 - 0.3 * 0.97f32.powi(i);
            for (yaw, roll) in [(3.0, 0.0), (77.0, 11.0), (259.0, 77.0), (-120.0, 200.0)] {
                for pitch in [pitch, -pitch] {
                    let angles = vec3(pitch, yaw, roll).map(f32::to_radians);
                    let t = Transform3D::from_euler(Vec3::ZERO, angles);
                    let back = Transform3D::from_euler(Vec3::ZERO, t.euler());
                    for axis in Vec3::AXES {
                        let (a, b) = (t.rotation * axis, back.rotation * axis);
                        assert!(a.abs_diff_eq(b, 2e-5), "{pitch} {yaw} {roll}: {a} {b}");
                    }
                }
            }
        }
    }

    #[test]
    fn matrices_without_skew_come_back() {
        for scale in [
            vec3(1.0, 2.0, 0.5),
            vec3(-1.0, 1.0, 1.0),
            vec3(2.0, -3.0, 1.0),
            vec3(1.0, 1.0, -2.0),
            vec3(-1.0, -2.0, -3.0),
            vec3(-1.0, -2.0, 3.0),
        ] {
            let t = turned(scale);
            let a = t.to_affine();
            let back = Transform3D::from_affine(&a);
            assert!(is_near(&back.to_affine(), &a), "{scale}");
            let forward = a.transform_vector3(Vec3::NEG_Z).normalize();
            for t in [t, back] {
                assert!(t.forward().abs_diff_eq(forward, 1e-5), "{scale}");
            }
        }
    }

    #[test]
    fn a_skewed_matrix_keeps_its_direction() {
        for stretch in [vec3(3.0, 1.0, 1.0), vec3(-1.0, 1.0, 4.0)] {
            let a = Affine3::from_scale(stretch) * turned(Vec3::ONE).to_affine();
            let t = Transform3D::from_affine(&a);
            assert!(t.rotation.is_normalized());
            let forward = a.transform_vector3(Vec3::NEG_Z).normalize();
            assert!(t.forward().abs_diff_eq(forward, 1e-5), "{stretch}");
            // Y stays in the plane of the matrix's Y and Z.
            let side = a.matrix3.y_axis.cross(a.matrix3.z_axis).normalize();
            assert!(side.dot(t.rotation * Vec3::Y).abs() < 1e-5, "{stretch}");
            let lengths = [a.matrix3.x_axis, a.matrix3.y_axis, a.matrix3.z_axis];
            let lengths = Vec3::from_array(lengths.map(Vec3::length));
            assert!(t.scale.abs().abs_diff_eq(lengths, 1e-5), "{stretch}");
        }
    }

    #[test]
    fn flat_matrices_come_back_too() {
        for flat in 0..8 {
            let one = |axis: usize| if flat & 1 << axis == 0 { 2.0 } else { 0.0 };
            let a = turned(vec3(one(0), one(1), one(2))).to_affine();
            let t = Transform3D::from_affine(&a);
            assert!(t.rotation.is_normalized(), "{flat}");
            assert!(is_near(&t.to_affine(), &a), "{flat}");
        }
        // Two axes in one direction.
        let cols = |x, y, z| Affine3::from_cols(x, y, z, Vec3::ZERO);
        for a in [
            cols(Vec3::X, Vec3::Z, Vec3::Z),
            cols(Vec3::Z, Vec3::Z, Vec3::Z),
            cols(Vec3::X, Vec3::X, Vec3::ZERO),
        ] {
            let t = Transform3D::from_affine(&a);
            assert!(t.rotation.is_normalized(), "{a}");
        }
    }

    #[test]
    fn odd_rotations_are_corrected_where_they_are_used() {
        let nearly = Quat::from_xyzw(0.0, 0.0, 0.0, 1.000001);
        assert!(is_same_rotation(unit(nearly), nearly));
        let q = Quat::from_rotation_x(0.4);
        assert!(unit(q * 3.0).abs_diff_eq(q, 1e-6));
        let none = [
            Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
            Quat::from_xyzw(f32::NAN, 0.0, 0.0, 1.0),
            Quat::from_xyzw(f32::INFINITY, 0.0, 0.0, 1.0),
        ];
        for q in none {
            assert_eq!(unit(q), Quat::IDENTITY);
            let t = Transform3D {
                rotation: q,
                ..Transform3D::IDENTITY
            };
            assert_eq!(t.to_affine(), Affine3::IDENTITY);
            assert_eq!(t.forward(), Vec3::NEG_Z);
            assert_eq!(t.euler(), Vec3::ZERO);
            assert!(t.is_same(&t) && !t.is_same(&Transform3D::IDENTITY));
        }
        let t = Transform3D::from_affine(&Affine3::NAN);
        assert!(t.rotation.is_normalized() && t.scale.is_nan());
    }
}

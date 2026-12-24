use glam::{Quat, Vec2, Vec3};

use crate::{Color, Material3DId, MeshId, NodeId, TextureId};

/// A dynamically typed value, used for signal arguments (like Godot's `Variant`).
///
/// More types will come, so a `match` on it needs a `_` arm.
#[derive(Clone, Debug, PartialEq, Default)]
#[non_exhaustive]
pub enum Variant {
    #[default]
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Vec2(Vec2),
    Vec3(Vec3),
    /// A rotation in 3D.
    Quat(Quat),
    Color(Color),
    Node(NodeId),
    /// Of [`SceneTree::meshes`](crate::SceneTree::meshes).
    Mesh(MeshId),
    /// Of [`SceneTree::materials_3d`](crate::SceneTree::materials_3d).
    Material3D(Material3DId),
    Texture(TextureId),
    /// A list of values (e.g. high scores in a `ConfigFile`).
    Array(Vec<Variant>),
}

impl Variant {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Variant::Bool(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Variant::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the value as a float; integers are converted.
    pub fn as_float(&self) -> Option<f64> {
        match self {
            Variant::Float(v) => Some(*v),
            Variant::Int(v) => Some(*v as f64),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Variant::Str(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_vec2(&self) -> Option<Vec2> {
        match self {
            Variant::Vec2(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_vec3(&self) -> Option<Vec3> {
        match self {
            Variant::Vec3(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_quat(&self) -> Option<Quat> {
        match self {
            Variant::Quat(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_color(&self) -> Option<Color> {
        match self {
            Variant::Color(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Variant]> {
        match self {
            Variant::Array(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_node(&self) -> Option<NodeId> {
        match self {
            Variant::Node(v) => Some(*v),
            _ => None,
        }
    }
}

macro_rules! impl_from {
    ($($t:ty => $variant:ident $(as $cast:ty)?),* $(,)?) => {
        $(impl From<$t> for Variant {
            fn from(v: $t) -> Self { Variant::$variant(v $(as $cast)?) }
        })*
    };
}

impl_from!(
    bool => Bool,
    i32 => Int as i64,
    i64 => Int,
    u32 => Int as i64,
    f32 => Float as f64,
    f64 => Float,
    String => Str,
    Vec2 => Vec2,
    Vec3 => Vec3,
    Quat => Quat,
    Color => Color,
    NodeId => Node,
    MeshId => Mesh,
    Material3DId => Material3D,
    TextureId => Texture,
);

impl<T: Into<Variant>> From<Vec<T>> for Variant {
    fn from(v: Vec<T>) -> Self {
        Variant::Array(v.into_iter().map(Into::into).collect())
    }
}

impl From<&str> for Variant {
    fn from(v: &str) -> Self {
        Variant::Str(v.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_in_3d() {
        let at = Variant::from(Vec3::new(1.0, 2.0, 3.0));
        let turn = Variant::from(Quat::IDENTITY);
        assert_eq!(at.as_vec3(), Some(Vec3::new(1.0, 2.0, 3.0)));
        assert_eq!(turn.as_quat(), Some(Quat::IDENTITY));
        assert_eq!(
            (at.as_vec2(), at.as_quat(), turn.as_vec3()),
            (None, None, None)
        );
        let red = Variant::from(Color::RED);
        assert_eq!((red.as_color(), at.as_color()), (Some(Color::RED), None));
        assert!(size_of::<Variant>() <= 32);
    }
}

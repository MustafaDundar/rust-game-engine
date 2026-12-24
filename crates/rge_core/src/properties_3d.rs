//! The properties of 3D nodes by name, for scene files, the editor, tweens and
//! animations. A new type of 3D node needs one entry in `TYPES`.

use glam::{Quat, Vec3};

use crate::transforms_3d::Local3D;
use crate::{Camera3D, KeepAspect, NodeId, NodeKind, Projection, SceneTree, Variant};
#[cfg(feature = "scene")]
use crate::{Node, transforms_3d::turn};

/// A type of 3D node, as in a scene file's `type`.
#[derive(Debug)]
pub struct NodeType3D {
    pub name: &'static str,
    pub properties: &'static [Property3D],
    /// The first scene format that has it (see
    /// [`NodeDesc::format`](crate::scene_file::NodeDesc::format)).
    pub since: u32,
    /// The kind of a new node.
    #[cfg(feature = "scene")]
    new: fn() -> NodeKind,
}

impl NodeType3D {
    /// The property called `name`, if this type has it.
    pub fn property(&self, name: &str) -> Option<&'static Property3D> {
        self.properties.iter().find(|p| p.name == name)
    }
}

/// A property of a 3D node.
#[derive(Debug)]
pub struct Property3D {
    pub name: &'static str,
    /// Properties with the same one belong together.
    pub section: &'static str,
    pub kind: Property3DKind,
    /// The value of a new node, in RON.
    pub default: &'static str,
    /// Whether scene files have it. The others are another way to say the same.
    pub in_files: bool,
    /// The first scene format that has it.
    pub since: u32,
    access: Access,
}

/// The kind of value a [`Property3D`] has.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Property3DKind {
    Bool,
    Float {
        min: f32,
        max: f32,
        /// A sensible amount to change it by.
        step: f32,
    },
    /// `(x, y, z)`
    Vec3 {
        step: f32,
    },
    /// `(x, y, z, w)`
    Quat,
    /// One of these texts.
    Enum(&'static [&'static str]),
}

impl Property3DKind {
    /// The value in the form that a property of this kind is set with. The range
    /// does not matter: numbers are corrected where they are used.
    fn accept(self, value: &Variant) -> Option<Variant> {
        match (self, value) {
            (Self::Float { .. }, _) => value.as_float().map(Variant::Float),
            (Self::Bool, Variant::Bool(_))
            | (Self::Vec3 { .. }, Variant::Vec3(_))
            | (Self::Quat, Variant::Quat(_)) => Some(value.clone()),
            (Self::Enum(names), Variant::Str(s)) => {
                names.contains(&s.as_str()).then(|| value.clone())
            }
            _ => None,
        }
    }

    /// What it takes, for messages.
    fn expected(self) -> String {
        match self {
            Self::Bool => "true or false".into(),
            Self::Float { .. } => "a number".into(),
            Self::Vec3 { .. } => "three numbers".into(),
            Self::Quat => "a quaternion (x, y, z, w)".into(),
            Self::Enum(names) => format!("\"{}\"", names.join("\" or \"")),
        }
    }
}

/// How a property is read and written. The values are of the right kind.
#[derive(Clone, Copy, Debug)]
enum Access {
    Place {
        get: fn(&Local3D) -> Variant,
        set: fn(&mut Local3D, &Variant),
    },
    Camera {
        get: fn(&Camera3D) -> Variant,
        set: fn(&mut Camera3D, &Variant),
    },
}

/// Every type of 3D node.
pub fn node_types_3d() -> &'static [NodeType3D] {
    TYPES
}

/// The type of 3D node called `name`.
pub fn node_type_3d(name: &str) -> Option<&'static NodeType3D> {
    TYPES.iter().find(|t| t.name == name)
}

fn number(v: &Variant) -> f32 {
    v.as_float().unwrap_or_default() as f32
}

fn vec3(v: &Variant) -> Vec3 {
    v.as_vec3().unwrap_or_default()
}

const fn place(
    name: &'static str,
    kind: Property3DKind,
    default: &'static str,
    get: fn(&Local3D) -> Variant,
    set: fn(&mut Local3D, &Variant),
) -> Property3D {
    Property3D {
        name,
        section: "Transform",
        kind,
        default,
        in_files: true,
        since: 2,
        access: Access::Place { get, set },
    }
}

const fn camera(
    name: &'static str,
    kind: Property3DKind,
    default: &'static str,
    get: fn(&Camera3D) -> Variant,
    set: fn(&mut Camera3D, &Variant),
) -> Property3D {
    Property3D {
        name,
        section: "Camera",
        kind,
        default,
        in_files: true,
        since: 2,
        access: Access::Camera { get, set },
    }
}

const fn float(min: f32, max: f32, step: f32) -> Property3DKind {
    Property3DKind::Float { min, max, step }
}

const POSITION: Property3D = place(
    "position",
    Property3DKind::Vec3 { step: 0.1 },
    "(0, 0, 0)",
    |l| l.transform.position.into(),
    |l, v| l.transform.position = vec3(v),
);
const ROTATION_DEGREES: Property3D = place(
    "rotation_degrees",
    Property3DKind::Vec3 { step: 1.0 },
    "(0, 0, 0)",
    |l| l.rotation_degrees().into(),
    |l, v| l.set_rotation_degrees(vec3(v)),
);
/// The same in radians.
const ROTATION: Property3D = Property3D {
    in_files: false,
    ..place(
        "rotation",
        Property3DKind::Vec3 { step: 0.01 },
        "(0, 0, 0)",
        |l| l.rotation_degrees().map(f32::to_radians).into(),
        |l, v| l.set_rotation_degrees(vec3(v).map(f32::to_degrees)),
    )
};
const QUATERNION: Property3D = place(
    "quaternion",
    Property3DKind::Quat,
    "(0, 0, 0, 1)",
    |l| l.transform.rotation.into(),
    |l, v| l.transform.rotation = v.as_quat().unwrap_or(Quat::IDENTITY),
);
const SCALE: Property3D = place(
    "scale",
    Property3DKind::Vec3 { step: 0.1 },
    "(1, 1, 1)",
    |l| l.transform.scale.into(),
    |l, v| l.transform.scale = vec3(v),
);

/// The names of [`Projection`] and [`KeepAspect`], in the order of their values.
const PROJECTIONS: &[&str] = &["perspective", "orthogonal"];
const KEEP_ASPECTS: &[&str] = &["keep_height", "keep_width"];

const TYPES: &[NodeType3D] = &[
    NodeType3D {
        name: "Node3D",
        properties: &[POSITION, ROTATION_DEGREES, ROTATION, QUATERNION, SCALE],
        since: 2,
        #[cfg(feature = "scene")]
        new: || NodeKind::Node3D,
    },
    NodeType3D {
        name: "Camera3D",
        properties: &[
            POSITION,
            ROTATION_DEGREES,
            ROTATION,
            QUATERNION,
            SCALE,
            camera(
                "current",
                Property3DKind::Bool,
                "false",
                |c| c.current.into(),
                |c, v| c.current = v.as_bool().unwrap_or_default(),
            ),
            camera(
                "projection",
                Property3DKind::Enum(PROJECTIONS),
                "\"perspective\"",
                |c| {
                    let is_orthogonal = c.projection == Projection::Orthogonal;
                    PROJECTIONS[is_orthogonal as usize].into()
                },
                |c, v| {
                    let is_orthogonal = v.as_str() == Some(PROJECTIONS[1]);
                    c.projection = if is_orthogonal {
                        Projection::Orthogonal
                    } else {
                        Projection::Perspective
                    };
                },
            ),
            camera(
                "fov",
                float(1.0, 179.0, 1.0),
                "75",
                |c| c.fov.into(),
                |c, v| c.fov = number(v),
            ),
            camera(
                "size",
                float(0.001, 1e6, 0.1),
                "1",
                |c| c.size.into(),
                |c, v| c.size = number(v),
            ),
            camera(
                "near",
                float(0.001, 1e6, 0.01),
                "0.05",
                |c| c.near.into(),
                |c, v| c.near = number(v),
            ),
            camera(
                "far",
                float(0.01, 1e9, 10.0),
                "4000",
                |c| c.far.into(),
                |c, v| c.far = number(v),
            ),
            camera(
                "keep_aspect",
                Property3DKind::Enum(KEEP_ASPECTS),
                "\"keep_height\"",
                |c| KEEP_ASPECTS[(c.keep_aspect == KeepAspect::KeepWidth) as usize].into(),
                |c, v| {
                    c.keep_aspect = if v.as_str() == Some(KEEP_ASPECTS[1]) {
                        KeepAspect::KeepWidth
                    } else {
                        KeepAspect::KeepHeight
                    };
                },
            ),
        ],
        since: 2,
        #[cfg(feature = "scene")]
        new: || NodeKind::Camera3D(Camera3D::default()),
    },
];

/// The name of a property of 3D nodes, maybe of one number of it: `"fov"`,
/// `"position"`, `"position:z"`. Which types have it is not said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PropertyPath3D {
    name: &'static str,
    /// Of `(x, y, z)`.
    part: Option<u8>,
}

impl std::fmt::Display for PropertyPath3D {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let part = self.part.map_or("", |i| [":x", ":y", ":z"][i as usize]);
        write!(f, "{}{part}", self.name)
    }
}

impl PropertyPath3D {
    pub(crate) const fn new(name: &'static str, part: Option<u8>) -> Self {
        Self { name, part }
    }

    /// `None` if no type of 3D node has such a property.
    pub(crate) fn parse(path: &str) -> Option<Self> {
        let (name, part) = match path.split_once(':') {
            Some((name, part)) => {
                let part = ["x", "y", "z"].iter().position(|p| *p == part)?;
                (name, Some(part as u8))
            }
            None => (path, None),
        };
        let mut named = TYPES.iter().filter_map(|t| t.property(name));
        named
            .find(|p| part.is_none() || matches!(p.kind, Property3DKind::Vec3 { .. }))
            .map(|p| Self { name: p.name, part })
    }

    /// Whether tweens and animations can change it: numbers and rotations.
    pub(crate) fn is_animatable(self) -> bool {
        use Property3DKind::{Float, Quat, Vec3};
        let mut named = TYPES.iter().filter_map(|t| t.property(self.name));
        named.any(|p| matches!(p.kind, Float { .. } | Vec3 { .. } | Quat))
    }

    /// The property of a node of this kind.
    pub(crate) fn of(self, kind: &NodeKind) -> Result<&'static Property3D, String> {
        let type_name = kind.class_name();
        let property = node_type_3d(type_name).and_then(|t| t.property(self.name));
        property
            .filter(|p| self.part.is_none() || matches!(p.kind, Property3DKind::Vec3 { .. }))
            .ok_or_else(|| format!("a {type_name} has no property '{self}'"))
    }
}

impl Property3D {
    fn get(&self, place: &Local3D, kind: &NodeKind) -> Variant {
        match (self.access, kind) {
            (Access::Place { get, .. }, _) => get(place),
            (Access::Camera { get, .. }, NodeKind::Camera3D(c)) => get(c),
            // Only cameras have these.
            (Access::Camera { .. }, _) => Variant::Nil,
        }
    }

    fn accept(&self, value: &Variant) -> Result<Variant, String> {
        self.kind.accept(value).ok_or_else(|| {
            let hint = match (self.name, value) {
                ("rotation" | "rotation_degrees", Variant::Quat(_)) => {
                    "; the property for a quaternion is 'quaternion'"
                }
                _ => "",
            };
            let expected = self.kind.expected();
            format!("'{}' takes {expected}, not {value:?}{hint}", self.name)
        })
    }
}

/// Sets a property as a scene file has it, of a node that is not in a tree yet.
#[cfg(feature = "scene")]
pub(crate) fn set_from_file(node: &mut Node, name: &str, value: &Variant) -> Result<(), String> {
    let type_name = node.kind.class_name();
    let property = node_type_3d(type_name).and_then(|t| t.property(name));
    let property = property.filter(|p| p.in_files);
    let property = property.ok_or_else(|| format!("a {type_name} has no property '{name}'"))?;
    let value = property.accept(value)?;
    match (property.access, &mut node.kind) {
        (Access::Place { set, .. }, _) => {
            set(node.transform_3d.get_or_insert_default(), &value);
        }
        (Access::Camera { set, .. }, NodeKind::Camera3D(c)) => set(c, &value),
        (Access::Camera { .. }, _) => {}
    }
    Ok(())
}

/// The properties of a node that a scene file has: those that a new node of its
/// type does not have already.
#[cfg(feature = "scene")]
pub(crate) fn properties_for_file(
    place: &Local3D,
    kind: &NodeKind,
) -> Vec<(&'static str, Variant)> {
    let Some(node_type) = node_type_3d(kind.class_name()) else {
        return Vec::new();
    };
    // One of them is enough to say how it is turned: the angles if they can.
    let again = turn(place.rotation_degrees());
    let left_out = if is_near(again, place.transform.rotation) {
        "quaternion"
    } else {
        "rotation_degrees"
    };
    let (new_place, new_kind) = (Local3D::default(), (node_type.new)());
    let in_files = |p: &&Property3D| p.in_files && p.name != left_out;
    let values = node_type.properties.iter().filter(in_files).map(|p| {
        let value = p.get(place, kind);
        (value != p.get(&new_place, &new_kind)).then_some((p.name, value))
    });
    values.flatten().collect()
}

/// Whether two quaternions turn the same way. Each does so with either sign.
#[cfg(feature = "scene")]
fn is_near(a: Quat, b: Quat) -> bool {
    a.abs_diff_eq(b, 1e-6) || a.abs_diff_eq(-b, 1e-6)
}

impl SceneTree {
    /// A property of a 3D node by the name it has in scene files, such as
    /// `"position"`, `"rotation_degrees"` or `"fov"` (see [`node_types_3d`]).
    /// `:x`, `:y` and `:z` give one number of three: `"position:y"`. `None` if
    /// the node has no such property.
    pub fn property_3d(&self, id: NodeId, name: &str) -> Option<Variant> {
        self.read_3d(id, PropertyPath3D::parse(name)?).ok()
    }

    /// Sets a property of a 3D node (see [`Self::property_3d`]). Returns false,
    /// with a warning, if it has no such property or if the value does not fit.
    ///
    /// ```
    /// use rge_core::prelude::*;
    /// let mut tree = SceneTree::new();
    /// let camera = Node::camera_3d("Camera", Camera3D::default());
    /// let camera = tree.add_child(tree.root(), camera);
    /// assert!(tree.set_property_3d(camera, "fov", 60));
    /// assert!(tree.set_property_3d(camera, "position:y", 1.5));
    /// assert_eq!(tree.property_3d(camera, "position"), Some(vec3(0.0, 1.5, 0.0).into()));
    /// ```
    pub fn set_property_3d(&mut self, id: NodeId, name: &str, value: impl Into<Variant>) -> bool {
        let path = PropertyPath3D::parse(name);
        let path = path.ok_or_else(|| format!("no 3D node has a property '{name}'"));
        let result = path.and_then(|path| self.write_3d(id, path, &value.into()));
        if let Err(e) = &result {
            log::warn!("set_property_3d: '{}': {e}", self.path_of(id));
        }
        result.is_ok()
    }

    pub(crate) fn read_3d(&self, id: NodeId, path: PropertyPath3D) -> Result<Variant, String> {
        let node = self.node(id).ok_or("the node was freed")?;
        let value = path
            .of(&node.kind)?
            .get(&self.local_3d(id).unwrap_or_default(), &node.kind);
        Ok(match (path.part, value.as_vec3()) {
            (Some(i), Some(v)) => v[i as usize].into(),
            _ => value,
        })
    }

    /// Whether [`Self::write_3d`] would accept the value.
    pub(crate) fn check_3d(
        &self,
        id: NodeId,
        path: PropertyPath3D,
        value: &Variant,
    ) -> Result<(), String> {
        let node = self.node(id).ok_or("the node was freed")?;
        let property = path.of(&node.kind)?;
        match path.part {
            None => property.accept(value).map(|_| ()),
            Some(_) if value.as_float().is_some() => Ok(()),
            Some(_) => Err(format!("'{path}' takes a number, not {value:?}")),
        }
    }

    pub(crate) fn write_3d(
        &mut self,
        id: NodeId,
        path: PropertyPath3D,
        value: &Variant,
    ) -> Result<(), String> {
        self.check_3d(id, path, value)?;
        let mut value = value.clone();
        if let Some(i) = path.part {
            let whole = PropertyPath3D { part: None, ..path };
            let mut v = vec3(&self.read_3d(id, whole)?);
            v[i as usize] = number(&value);
            value = v.into();
        }
        let node = self.node(id).ok_or("the node was freed")?;
        match path.of(&node.kind)?.access {
            Access::Place { set, .. } => {
                let mut local = self.local_3d(id).unwrap_or_default();
                set(&mut local, &value);
                self.set_local_3d(id, local);
            }
            Access::Camera { set, .. } => {
                if let Some(c) = self.camera_3d_mut(id) {
                    set(c, &value);
                }
            }
        }
        Ok(())
    }
}

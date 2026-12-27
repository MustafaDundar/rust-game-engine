//! The properties of 3D nodes, and of the meshes and materials they use, by
//! name: for scene files, the editor, tweens and animations. A new type of 3D
//! node needs one entry in `TYPES`, one of a mesh or material in `RESOURCES`.

use glam::{Quat, Vec2, Vec3};

use crate::transforms_3d::Local3D;
use crate::{
    AmbientLightSource, BackgroundMode, Camera3D, CharacterBody3D, Color, CullMode3D,
    DirectionalLight3D, DirectionalShadowMode, EmissionOperator, Environment, KeepAspect,
    Material3DId, Mesh, MeshId, MeshInstance3D, MotionMode, NodeId, NodeKind, OmniLight3D,
    PlaneOrientation, PlatformOnLeave, Projection, RigidBody3D, SceneTree, ShadingMode,
    ShadowCasting, ShapeKind3D, SpotLight3D, StandardMaterial3D, StaticBody3D, TextureChannel,
    TextureFilter3D, TextureId, ToneMapper, Transparency, Variant,
};
#[cfg(feature = "scene")]
use crate::{Node, transforms_3d::turn};

/// A type of 3D node, as in a scene file's `type`. `WorldEnvironment` is one,
/// although it has no place in 3D.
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

/// What a [`Property3DKind::Resource`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ResourceKind3D {
    /// In [`SceneTree::meshes`].
    Mesh,
    /// In [`SceneTree::materials_3d`].
    Material,
}

impl ResourceKind3D {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Mesh => "mesh",
            Self::Material => "material",
        }
    }
}

/// A type of mesh or 3D material that scene files can have, by the name in its
/// `"type"`.
#[derive(Debug)]
pub struct ResourceType3D {
    pub name: &'static str,
    pub of: ResourceKind3D,
    pub properties: &'static [Property3D],
    /// The first scene format that has it.
    pub since: u32,
    #[cfg(feature = "scene")]
    new: fn() -> Resource3D,
}

impl ResourceType3D {
    /// The property called `name`, if this type has it.
    pub fn property(&self, name: &str) -> Option<&'static Property3D> {
        self.properties.iter().find(|p| p.name == name)
    }
}

/// A mesh or a material that is in no registry.
#[cfg(feature = "scene")]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Resource3D {
    Mesh(Mesh),
    Material(StandardMaterial3D),
}

/// A property of a 3D node, or of a mesh or material.
#[derive(Debug)]
pub struct Property3D {
    pub name: &'static str,
    /// Properties with the same one belong together.
    pub section: &'static str,
    pub kind: Property3DKind,
    /// The value that a new one has, in RON. Empty for no texture, mesh or
    /// material: files say so by leaving it out.
    pub default: &'static str,
    /// Whether scene files have it. The others are another way to say the same.
    pub in_files: bool,
    /// The first scene format that has it.
    pub since: u32,
    access: Access,
}

/// The kind of value a [`Property3D`] has. More will come, so a `match` on it
/// needs a `_` arm.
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
    /// `"#rrggbb"`, `"#rrggbbaa"`, `(r, g, b)` or `(r, g, b, a)`
    Color,
    Int {
        min: i64,
        max: i64,
    },
    /// `(x, y)`
    Vec2 {
        step: f32,
    },
    /// In a file the path of a picture, else a [`Variant::Texture`].
    Texture,
    /// In a file a map with a `"type"` of [`resource_types_3d`], or `"#name"`;
    /// else a [`Variant::Mesh`] or [`Variant::Material3D`].
    Resource(ResourceKind3D),
}

impl Property3DKind {
    /// The value in the form that a property of this kind is set with. The range
    /// does not matter: numbers are corrected where they are used.
    fn accept(self, value: &Variant) -> Option<Variant> {
        match (self, value) {
            (Self::Float { .. }, _) => value.as_float().map(Variant::Float),
            (Self::Bool, Variant::Bool(_))
            | (Self::Int { .. }, Variant::Int(_))
            | (Self::Vec2 { .. }, Variant::Vec2(_))
            | (Self::Vec3 { .. }, Variant::Vec3(_))
            | (Self::Quat, Variant::Quat(_))
            | (Self::Color, Variant::Color(_))
            | (Self::Texture, Variant::Texture(_))
            | (Self::Resource(ResourceKind3D::Mesh), Variant::Mesh(_))
            | (Self::Resource(ResourceKind3D::Material), Variant::Material3D(_)) => {
                Some(value.clone())
            }
            // As files have them.
            (Self::Color, Variant::Str(s)) => Color::from_text(s).map(Variant::Color),
            (Self::Color, Variant::Vec3(v)) => Some(Color::rgb(v.x, v.y, v.z).into()),
            (Self::Color, Variant::Quat(q)) => Some(Color::rgba(q.x, q.y, q.z, q.w).into()),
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
            Self::Color => "a color such as \"#ff8800\" or (1, 0.5, 0)".into(),
            Self::Int { .. } => "a whole number".into(),
            Self::Vec2 { .. } => "two numbers".into(),
            Self::Texture => "a texture".into(),
            Self::Resource(of) => format!("a {}", of.name()),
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
    MeshInstance {
        get: fn(&MeshInstance3D) -> Variant,
        set: fn(&mut MeshInstance3D, &Variant),
    },
    Light {
        get: fn(&DirectionalLight3D) -> Variant,
        set: fn(&mut DirectionalLight3D, &Variant),
    },
    OmniLight {
        get: fn(&OmniLight3D) -> Variant,
        set: fn(&mut OmniLight3D, &Variant),
    },
    SpotLight {
        get: fn(&SpotLight3D) -> Variant,
        set: fn(&mut SpotLight3D, &Variant),
    },
    StaticBody {
        get: fn(&StaticBody3D) -> Variant,
        set: fn(&mut StaticBody3D, &Variant),
    },
    RigidBody {
        get: fn(&RigidBody3D) -> Variant,
        set: fn(&mut RigidBody3D, &Variant),
    },
    CharacterBody {
        get: fn(&CharacterBody3D) -> Variant,
        set: fn(&mut CharacterBody3D, &Variant),
    },
    Environment {
        get: fn(&Environment) -> Variant,
        set: fn(&mut Environment, &Variant),
    },
    /// Of a mesh in place of a node.
    #[cfg_attr(not(feature = "scene"), allow(dead_code))]
    Mesh {
        get: fn(&Mesh) -> Variant,
        set: fn(&mut Mesh, &Variant),
    },
    /// Of a material in place of a node.
    #[cfg_attr(not(feature = "scene"), allow(dead_code))]
    Material {
        get: fn(&StandardMaterial3D) -> Variant,
        set: fn(&mut StandardMaterial3D, &Variant),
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

/// Every type of mesh and 3D material that scene files can have.
pub fn resource_types_3d() -> &'static [ResourceType3D] {
    RESOURCES
}

/// The type of mesh or 3D material called `name`.
pub fn resource_type_3d(name: &str) -> Option<&'static ResourceType3D> {
    RESOURCES.iter().find(|t| t.name == name)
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

/// A field of a mesh, a material or the settings of a node, as a [`Variant`].
trait Field: Sized {
    fn to_variant(&self) -> Variant;
    fn from_variant(value: &Variant) -> Option<Self>;
}

macro_rules! fields {
    ($($type:ident: $variant:ident($value:ident) => $from:expr;)*) => {
        $(impl Field for $type {
            fn to_variant(&self) -> Variant {
                (*self).into()
            }
            fn from_variant(value: &Variant) -> Option<Self> {
                match value {
                    Variant::$variant($value) => Some($from),
                    _ => None,
                }
            }
        })*
    };
}

fields! {
    bool: Bool(v) => *v;
    f32: Float(v) => *v as f32;
    u32: Int(v) => (*v).clamp(0, u32::MAX as i64) as u32;
    Vec2: Vec2(v) => *v;
    Vec3: Vec3(v) => *v;
    Color: Color(v) => *v;
    TextureId: Texture(v) => *v;
    MeshId: Mesh(v) => *v;
    Material3DId: Material3D(v) => *v;
}

/// The texts that stand for the values of an enum.
macro_rules! names {
    ($($type:ident $names:ident { $($variant:ident $name:literal)* })*) => {
        $(const $names: Property3DKind = Property3DKind::Enum(&[$($name),*]);
        impl Field for $type {
            fn to_variant(&self) -> Variant {
                match self {
                    $(Self::$variant => $name.into(),)*
                }
            }
            fn from_variant(value: &Variant) -> Option<Self> {
                match value.as_str()? {
                    $($name => Some(Self::$variant),)*
                    _ => None,
                }
            }
        })*
    };
}

names! {
    TextureChannel TEXTURE_CHANNEL {
        Red "red" Green "green" Blue "blue" Alpha "alpha" Grayscale "grayscale"
    }
    EmissionOperator EMISSION_OPERATOR { Add "add" Multiply "multiply" }
    BackgroundMode BACKGROUND_MODE { ClearColor "clear_color" Color "color" }
    AmbientLightSource AMBIENT_LIGHT_SOURCE {
        Background "background" Disabled "disabled" Color "color"
    }
    ToneMapper TONEMAP_MODE {
        Linear "linear" Reinhardt "reinhardt" Filmic "filmic" Aces "aces" Agx "agx"
    }
    PlaneOrientation ORIENTATION { FaceX "face_x" FaceY "face_y" FaceZ "face_z" }
    ShadingMode SHADING_MODE { Unshaded "unshaded" PerPixel "per_pixel" }
    Transparency TRANSPARENCY { Disabled "disabled" Alpha "alpha" AlphaScissor "alpha_scissor" }
    CullMode3D CULL_MODE { Back "back" Front "front" Disabled "disabled" }
    TextureFilter3D TEXTURE_FILTER {
        Nearest "nearest"
        Linear "linear"
        NearestWithMipmaps "nearest_with_mipmaps"
        LinearWithMipmaps "linear_with_mipmaps"
    }
    ShadowCasting SHADOW_CASTING {
        Off "off"
        On "on"
        DoubleSided "double_sided"
        ShadowsOnly "shadows_only"
    }
    ShapeKind3D SHAPE_KIND {
        Box "box"
        Sphere "sphere"
        Capsule "capsule"
        WorldBoundary "world_boundary"
    }
    MotionMode MOTION_MODE { Grounded "grounded" Floating "floating" }
    PlatformOnLeave PLATFORM_ON_LEAVE {
        AddVelocity "add_velocity"
        AddUpwardVelocity "add_upward_velocity"
        DoNothing "do_nothing"
    }
    DirectionalShadowMode DIRECTIONAL_SHADOW_MODE {
        Orthogonal "orthogonal"
        Parallel2Splits "parallel_2_splits"
        Parallel4Splits "parallel_4_splits"
    }
}

/// A property that is a field of the same name.
macro_rules! field {
    (@ $since:literal, $section:literal, $access:ident, $field:ident, $kind:expr, $default:literal,
     $of:ident => $settings:expr) => {
        Property3D {
            name: stringify!($field),
            section: $section,
            kind: $kind,
            default: $default,
            in_files: true,
            since: $since,
            access: Access::$access {
                get: |$of| $settings.map_or(Variant::Nil, |s| s.$field.to_variant()),
                set: |$of, value| {
                    if let (Some(s), Some(value)) = ($settings, Field::from_variant(value)) {
                        s.$field = value;
                    }
                },
            },
        }
    };
    // Of one type of mesh.
    ($type:ident, $field:ident, $kind:expr, $default:literal) => {
        field!(@ 3, "Mesh", Mesh, $field, $kind, $default, mesh => match mesh {
            Mesh::$type(m) => Some(m),
            _ => None,
        })
    };
    ($access:ident $section:literal, $field:ident, $kind:expr, $default:literal) => {
        field!(@ 3, $section, $access, $field, $kind, $default, settings => Some(settings))
    };
    (since $since:literal, $access:ident $section:literal, $field:ident, $kind:expr, $default:literal) => {
        field!(@ $since, $section, $access, $field, $kind, $default, settings => Some(settings))
    };
}

/// A property of a body that is a number of its shape.
macro_rules! shape {
    ($access:ident, $name:literal, $field:ident, $kind:expr, $default:literal) => {
        Property3D {
            name: $name,
            section: "Collision",
            kind: $kind,
            default: $default,
            in_files: true,
            since: 8,
            access: Access::$access {
                get: |b| b.shape.$field.to_variant(),
                set: |b, value| {
                    if let Some(value) = Field::from_variant(value) {
                        b.shape.$field = value;
                    }
                },
            },
        }
    };
}

const VEC3: Property3DKind = Property3DKind::Vec3 { step: 0.1 };
const LENGTH: Property3DKind = float(0.0, 1e6, 0.1);
const ENERGY: Property3DKind = float(0.0, 1000.0, 0.1);
const UNIT: Property3DKind = float(0.0, 1.0, 0.01);
const SPECULAR: Property3DKind = float(0.0, 1e4, 0.01);
const ATTENUATION: Property3DKind = float(-10.0, 10.0, 0.01);
const SPOT_ANGLE: Property3DKind = float(0.1, 180.0, 0.1);
const SPOT_ANGLE_ATTENUATION: Property3DKind = float(0.001, 1000.0, 0.01);
const SHADOW_BIAS: Property3DKind = float(0.0, 10.0, 0.001);
const SHADOW_SPLIT: Property3DKind = float(0.0, 1.0, 0.001);
const NORMAL_SCALE: Property3DKind = float(-16.0, 16.0, 0.01);
const DAMP: Property3DKind = float(0.0, 100.0, 0.01);
const FACTOR: Property3DKind = float(-100.0, 100.0, 0.1);
const ANGLE: Property3DKind = float(0.0, std::f32::consts::PI, 0.01);
const LAYERS: Property3DKind = Property3DKind::Int {
    min: 0,
    max: u32::MAX as i64,
};
const MESH: Property3DKind = Property3DKind::Resource(ResourceKind3D::Mesh);
const MATERIAL: Property3DKind = Property3DKind::Resource(ResourceKind3D::Material);

/// How often something is cut, at most 1024 times.
const fn count(min: i64) -> Property3DKind {
    Property3DKind::Int { min, max: 1024 }
}

const RESOURCES: &[ResourceType3D] = &[
    ResourceType3D {
        name: "BoxMesh",
        of: ResourceKind3D::Mesh,
        properties: &[
            field!(Box, size, VEC3, "(1, 1, 1)"),
            field!(Box, subdivide_width, count(0), "0"),
            field!(Box, subdivide_height, count(0), "0"),
            field!(Box, subdivide_depth, count(0), "0"),
            field!(Box, material, MATERIAL, ""),
        ],
        since: 3,
        #[cfg(feature = "scene")]
        new: || Resource3D::Mesh(crate::BoxMesh::default().into()),
    },
    ResourceType3D {
        name: "SphereMesh",
        of: ResourceKind3D::Mesh,
        properties: &[
            field!(Sphere, radius, LENGTH, "0.5"),
            field!(Sphere, height, LENGTH, "1"),
            field!(Sphere, radial_segments, count(4), "64"),
            field!(Sphere, rings, count(1), "32"),
            field!(Sphere, is_hemisphere, Property3DKind::Bool, "false"),
            field!(Sphere, material, MATERIAL, ""),
        ],
        since: 3,
        #[cfg(feature = "scene")]
        new: || Resource3D::Mesh(crate::SphereMesh::default().into()),
    },
    ResourceType3D {
        name: "PlaneMesh",
        of: ResourceKind3D::Mesh,
        properties: &[
            field!(Plane, size, Property3DKind::Vec2 { step: 0.1 }, "(2, 2)"),
            field!(Plane, subdivide_width, count(0), "0"),
            field!(Plane, subdivide_depth, count(0), "0"),
            field!(Plane, center_offset, VEC3, "(0, 0, 0)"),
            field!(Plane, orientation, ORIENTATION, "\"face_y\""),
            field!(Plane, material, MATERIAL, ""),
        ],
        since: 3,
        #[cfg(feature = "scene")]
        new: || Resource3D::Mesh(crate::PlaneMesh::default().into()),
    },
    ResourceType3D {
        name: "CylinderMesh",
        of: ResourceKind3D::Mesh,
        properties: &[
            field!(Cylinder, top_radius, LENGTH, "0.5"),
            field!(Cylinder, bottom_radius, LENGTH, "0.5"),
            field!(Cylinder, height, LENGTH, "2"),
            field!(Cylinder, radial_segments, count(4), "64"),
            field!(Cylinder, rings, count(0), "4"),
            field!(Cylinder, cap_top, Property3DKind::Bool, "true"),
            field!(Cylinder, cap_bottom, Property3DKind::Bool, "true"),
            field!(Cylinder, material, MATERIAL, ""),
        ],
        since: 3,
        #[cfg(feature = "scene")]
        new: || Resource3D::Mesh(crate::CylinderMesh::default().into()),
    },
    ResourceType3D {
        name: "CapsuleMesh",
        of: ResourceKind3D::Mesh,
        properties: &[
            field!(Capsule, radius, LENGTH, "0.5"),
            field!(Capsule, height, LENGTH, "2"),
            field!(Capsule, radial_segments, count(4), "64"),
            field!(Capsule, rings, count(0), "8"),
            field!(Capsule, material, MATERIAL, ""),
        ],
        since: 3,
        #[cfg(feature = "scene")]
        new: || Resource3D::Mesh(crate::CapsuleMesh::default().into()),
    },
    ResourceType3D {
        name: "StandardMaterial3D",
        of: ResourceKind3D::Material,
        properties: &[
            field!(Material "Albedo", albedo_color, Property3DKind::Color, "\"#ffffff\""),
            field!(Material "Albedo", albedo_texture, Property3DKind::Texture, ""),
            field!(since 4, Material "Metallic", metallic, UNIT, "0"),
            field!(since 4, Material "Metallic", metallic_specular, UNIT, "0.5"),
            field!(since 7, Material "Metallic", metallic_texture, Property3DKind::Texture, ""),
            field!(since 7, Material "Metallic", metallic_texture_channel, TEXTURE_CHANNEL, "\"red\""),
            field!(since 4, Material "Roughness", roughness, UNIT, "1"),
            field!(since 7, Material "Roughness", roughness_texture, Property3DKind::Texture, ""),
            field!(since 7, Material "Roughness", roughness_texture_channel, TEXTURE_CHANNEL, "\"red\""),
            field!(since 4, Material "Emission", emission_enabled, Property3DKind::Bool, "false"),
            field!(since 4, Material "Emission", emission, Property3DKind::Color, "\"#000000\""),
            field!(since 4, Material "Emission", emission_energy_multiplier, ENERGY, "1"),
            field!(since 7, Material "Emission", emission_operator, EMISSION_OPERATOR, "\"add\""),
            field!(since 7, Material "Emission", emission_texture, Property3DKind::Texture, ""),
            field!(since 6, Material "Normal Map", normal_enabled, Property3DKind::Bool, "false"),
            field!(since 6, Material "Normal Map", normal_scale, NORMAL_SCALE, "1"),
            field!(since 6, Material "Normal Map", normal_texture, Property3DKind::Texture, ""),
            field!(Material "Shading", shading_mode, SHADING_MODE, "\"per_pixel\""),
            field!(Material "Transparency", transparency, TRANSPARENCY, "\"disabled\""),
            field!(since 7, Material "Transparency", alpha_scissor_threshold, UNIT, "0.5"),
            field!(Material "Transparency", cull_mode, CULL_MODE, "\"back\""),
            field!(Material "Sampling", texture_filter, TEXTURE_FILTER, "\"linear_with_mipmaps\""),
            field!(Material "UV1", uv1_scale, VEC3, "(1, 1, 1)"),
            field!(Material "UV1", uv1_offset, VEC3, "(0, 0, 0)"),
            field!(Material "Vertex Color", vertex_color_use_as_albedo, Property3DKind::Bool, "false"),
        ],
        since: 3,
        #[cfg(feature = "scene")]
        new: || Resource3D::Material(StandardMaterial3D::default()),
    },
];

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
    NodeType3D {
        name: "MeshInstance3D",
        properties: &[
            POSITION,
            ROTATION_DEGREES,
            ROTATION,
            QUATERNION,
            SCALE,
            field!(MeshInstance "Mesh", mesh, MESH, ""),
            field!(MeshInstance "Mesh", material_override, MATERIAL, ""),
            field!(since 5, MeshInstance "Mesh", cast_shadow, SHADOW_CASTING, "\"on\""),
        ],
        since: 3,
        #[cfg(feature = "scene")]
        new: || NodeKind::MeshInstance3D(MeshInstance3D::default()),
    },
    NodeType3D {
        name: "DirectionalLight3D",
        properties: &[
            POSITION,
            ROTATION_DEGREES,
            ROTATION,
            QUATERNION,
            SCALE,
            field!(Light "Light", light_color, Property3DKind::Color, "\"#ffffff\""),
            field!(Light "Light", light_energy, ENERGY, "1"),
            field!(since 4, Light "Light", light_specular, SPECULAR, "1"),
            field!(since 5, Light "Shadow", shadow_enabled, Property3DKind::Bool, "false"),
            field!(since 5, Light "Shadow", shadow_bias, SHADOW_BIAS, "0.1"),
            field!(since 5, Light "Shadow", shadow_normal_bias, SHADOW_BIAS, "2"),
            field!(since 5, Light "Shadow", shadow_opacity, UNIT, "1"),
            field!(since 5, Light "Shadow", shadow_blur, SHADOW_BIAS, "1"),
            field!(
                since 5, Light "Directional Shadow", directional_shadow_mode, DIRECTIONAL_SHADOW_MODE,
                "\"parallel_4_splits\""
            ),
            field!(since 5, Light "Directional Shadow", directional_shadow_split_1, SHADOW_SPLIT, "0.1"),
            field!(since 5, Light "Directional Shadow", directional_shadow_split_2, SHADOW_SPLIT, "0.2"),
            field!(since 5, Light "Directional Shadow", directional_shadow_split_3, SHADOW_SPLIT, "0.5"),
            field!(since 5, Light "Directional Shadow", directional_shadow_fade_start, SHADOW_SPLIT, "0.8"),
            field!(since 5, Light "Directional Shadow", directional_shadow_max_distance, LENGTH, "100"),
        ],
        since: 3,
        #[cfg(feature = "scene")]
        new: || NodeKind::DirectionalLight3D(DirectionalLight3D::default()),
    },
    NodeType3D {
        name: "OmniLight3D",
        properties: &[
            POSITION,
            ROTATION_DEGREES,
            ROTATION,
            QUATERNION,
            SCALE,
            field!(since 4, OmniLight "Light", light_color, Property3DKind::Color, "\"#ffffff\""),
            field!(since 4, OmniLight "Light", light_energy, ENERGY, "1"),
            field!(since 4, OmniLight "Light", light_specular, SPECULAR, "0.5"),
            field!(since 5, OmniLight "Shadow", shadow_enabled, Property3DKind::Bool, "false"),
            field!(since 5, OmniLight "Shadow", shadow_bias, SHADOW_BIAS, "0.1"),
            field!(since 5, OmniLight "Shadow", shadow_normal_bias, SHADOW_BIAS, "1"),
            field!(since 5, OmniLight "Shadow", shadow_opacity, UNIT, "1"),
            field!(since 5, OmniLight "Shadow", shadow_blur, SHADOW_BIAS, "1"),
            field!(since 4, OmniLight "Omni", omni_range, LENGTH, "5"),
            field!(since 4, OmniLight "Omni", omni_attenuation, ATTENUATION, "1"),
        ],
        since: 4,
        #[cfg(feature = "scene")]
        new: || NodeKind::OmniLight3D(OmniLight3D::default()),
    },
    NodeType3D {
        name: "SpotLight3D",
        properties: &[
            POSITION,
            ROTATION_DEGREES,
            ROTATION,
            QUATERNION,
            SCALE,
            field!(since 4, SpotLight "Light", light_color, Property3DKind::Color, "\"#ffffff\""),
            field!(since 4, SpotLight "Light", light_energy, ENERGY, "1"),
            field!(since 4, SpotLight "Light", light_specular, SPECULAR, "0.5"),
            field!(since 5, SpotLight "Shadow", shadow_enabled, Property3DKind::Bool, "false"),
            field!(since 5, SpotLight "Shadow", shadow_bias, SHADOW_BIAS, "0.03"),
            field!(since 5, SpotLight "Shadow", shadow_normal_bias, SHADOW_BIAS, "1"),
            field!(since 5, SpotLight "Shadow", shadow_opacity, UNIT, "1"),
            field!(since 5, SpotLight "Shadow", shadow_blur, SHADOW_BIAS, "1"),
            field!(since 4, SpotLight "Spot", spot_range, LENGTH, "5"),
            field!(since 4, SpotLight "Spot", spot_attenuation, ATTENUATION, "1"),
            field!(since 4, SpotLight "Spot", spot_angle, SPOT_ANGLE, "45"),
            field!(since 4, SpotLight "Spot", spot_angle_attenuation, SPOT_ANGLE_ATTENUATION, "1"),
        ],
        since: 4,
        #[cfg(feature = "scene")]
        new: || NodeKind::SpotLight3D(SpotLight3D::default()),
    },
    NodeType3D {
        name: "StaticBody3D",
        properties: &[
            POSITION,
            ROTATION_DEGREES,
            ROTATION,
            QUATERNION,
            SCALE,
            shape!(StaticBody, "shape", kind, SHAPE_KIND, "\"box\""),
            shape!(StaticBody, "shape_size", size, VEC3, "(1, 1, 1)"),
            shape!(StaticBody, "shape_radius", radius, LENGTH, "0.5"),
            shape!(StaticBody, "shape_height", height, LENGTH, "2"),
            field!(since 8, StaticBody "Collision", collision_layer, LAYERS, "1"),
            field!(since 8, StaticBody "Collision", collision_mask, LAYERS, "1"),
            field!(since 8, StaticBody "Surface", friction, UNIT, "1"),
            field!(since 8, StaticBody "Surface", bounce, UNIT, "0"),
        ],
        since: 8,
        #[cfg(feature = "scene")]
        new: || NodeKind::StaticBody3D(Box::default()),
    },
    NodeType3D {
        name: "RigidBody3D",
        properties: &[
            POSITION,
            ROTATION_DEGREES,
            ROTATION,
            QUATERNION,
            SCALE,
            shape!(RigidBody, "shape", kind, SHAPE_KIND, "\"box\""),
            shape!(RigidBody, "shape_size", size, VEC3, "(1, 1, 1)"),
            shape!(RigidBody, "shape_radius", radius, LENGTH, "0.5"),
            shape!(RigidBody, "shape_height", height, LENGTH, "2"),
            field!(since 8, RigidBody "Collision", collision_layer, LAYERS, "1"),
            field!(since 8, RigidBody "Collision", collision_mask, LAYERS, "1"),
            field!(since 8, RigidBody "Surface", friction, UNIT, "1"),
            field!(since 8, RigidBody "Surface", bounce, UNIT, "0"),
            field!(since 8, RigidBody "Body", mass, float(0.0, 1e6, 0.1), "1"),
            field!(since 8, RigidBody "Body", gravity_scale, FACTOR, "1"),
            field!(since 8, RigidBody "Body", lock_rotation, Property3DKind::Bool, "false"),
            field!(since 8, RigidBody "Body", freeze, Property3DKind::Bool, "false"),
            field!(since 8, RigidBody "Body", can_sleep, Property3DKind::Bool, "true"),
            field!(since 8, RigidBody "Body", sleeping, Property3DKind::Bool, "false"),
            field!(since 8, RigidBody "Body", contact_monitor, Property3DKind::Bool, "false"),
            field!(since 8, RigidBody "Motion", linear_velocity, VEC3, "(0, 0, 0)"),
            field!(since 8, RigidBody "Motion", angular_velocity, VEC3, "(0, 0, 0)"),
            field!(since 8, RigidBody "Motion", linear_damp, DAMP, "0"),
            field!(since 8, RigidBody "Motion", angular_damp, DAMP, "0"),
            field!(since 8, RigidBody "Motion", constant_force, VEC3, "(0, 0, 0)"),
            field!(since 8, RigidBody "Motion", constant_torque, VEC3, "(0, 0, 0)"),
        ],
        since: 8,
        #[cfg(feature = "scene")]
        new: || NodeKind::RigidBody3D(Box::default()),
    },
    NodeType3D {
        name: "CharacterBody3D",
        properties: &[
            POSITION,
            ROTATION_DEGREES,
            ROTATION,
            QUATERNION,
            SCALE,
            shape!(CharacterBody, "shape", kind, SHAPE_KIND, "\"capsule\""),
            shape!(CharacterBody, "shape_size", size, VEC3, "(1, 1, 1)"),
            shape!(CharacterBody, "shape_radius", radius, LENGTH, "0.5"),
            shape!(CharacterBody, "shape_height", height, LENGTH, "2"),
            field!(since 8, CharacterBody "Collision", collision_layer, LAYERS, "1"),
            field!(since 8, CharacterBody "Collision", collision_mask, LAYERS, "1"),
            field!(since 8, CharacterBody "Movement", velocity, VEC3, "(0, 0, 0)"),
            field!(since 8, CharacterBody "Movement", up_direction, VEC3, "(0, 1, 0)"),
            field!(since 8, CharacterBody "Movement", motion_mode, MOTION_MODE, "\"grounded\""),
            field!(since 8, CharacterBody "Movement", max_slides, count(1), "6"),
            field!(since 8, CharacterBody "Movement", slide_on_ceiling, Property3DKind::Bool, "true"),
            field!(since 8, CharacterBody "Movement", wall_min_slide_angle, ANGLE, "0.2617994"),
            field!(since 8, CharacterBody "Movement", safe_margin, float(0.0, 1.0, 0.001), "0.001"),
            field!(since 8, CharacterBody "Floor", floor_max_angle, ANGLE, "0.7853982"),
            field!(since 8, CharacterBody "Floor", floor_snap_length, LENGTH, "0.1"),
            field!(since 8, CharacterBody "Floor", floor_stop_on_slope, Property3DKind::Bool, "true"),
            field!(since 8, CharacterBody "Floor", floor_block_on_wall, Property3DKind::Bool, "true"),
            field!(since 8, CharacterBody "Floor", floor_constant_speed, Property3DKind::Bool, "false"),
            field!(since 8, CharacterBody "Floor", platform_on_leave, PLATFORM_ON_LEAVE, "\"add_velocity\""),
        ],
        since: 8,
        #[cfg(feature = "scene")]
        new: || NodeKind::CharacterBody3D(Box::default()),
    },
    NodeType3D {
        name: "WorldEnvironment",
        properties: &[
            field!(Environment "Background", background_mode, BACKGROUND_MODE, "\"clear_color\""),
            field!(Environment "Background", background_color, Property3DKind::Color, "\"#000000\""),
            field!(
                Environment "Ambient Light", ambient_light_source, AMBIENT_LIGHT_SOURCE,
                "\"background\""
            ),
            field!(
                Environment "Ambient Light", ambient_light_color, Property3DKind::Color,
                "\"#000000\""
            ),
            field!(Environment "Ambient Light", ambient_light_energy, ENERGY, "1"),
            field!(Environment "Tonemap", tonemap_mode, TONEMAP_MODE, "\"linear\""),
            field!(Environment "Tonemap", tonemap_exposure, float(0.0, 1000.0, 0.01), "1"),
            field!(Environment "Tonemap", tonemap_white, float(1.0, 1000.0, 0.01), "1"),
            field!(Environment "Tonemap", tonemap_agx_white, float(2.0, 1000.0, 0.01), "16.29"),
            field!(Environment "Tonemap", tonemap_agx_contrast, float(0.1, 10.0, 0.01), "1.25"),
        ],
        since: 3,
        #[cfg(feature = "scene")]
        new: || NodeKind::WorldEnvironment(Box::default()),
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

    /// Whether tweens and animations can change it: numbers, rotations and
    /// colors.
    pub(crate) fn is_animatable(self) -> bool {
        use Property3DKind::{Color, Float, Quat, Vec3};
        let mut named = TYPES.iter().filter_map(|t| t.property(self.name));
        named.any(|p| matches!(p.kind, Float { .. } | Vec3 { .. } | Quat | Color))
    }

    /// Whether three and four numbers in a file are a color.
    #[cfg(feature = "scene")]
    pub(crate) fn is_color(self) -> bool {
        let mut named = TYPES.iter().filter_map(|t| t.property(self.name));
        named.any(|p| p.kind == Property3DKind::Color)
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
            (Access::MeshInstance { get, .. }, NodeKind::MeshInstance3D(m)) => get(m),
            (Access::Light { get, .. }, NodeKind::DirectionalLight3D(l)) => get(l),
            (Access::OmniLight { get, .. }, NodeKind::OmniLight3D(l)) => get(l),
            (Access::SpotLight { get, .. }, NodeKind::SpotLight3D(l)) => get(l),
            (Access::StaticBody { get, .. }, NodeKind::StaticBody3D(b)) => get(b),
            (Access::RigidBody { get, .. }, NodeKind::RigidBody3D(b)) => get(b),
            (Access::CharacterBody { get, .. }, NodeKind::CharacterBody3D(b)) => get(b),
            (Access::Environment { get, .. }, NodeKind::WorldEnvironment(e)) => get(e),
            // Only one type of node has these, or none.
            _ => Variant::Nil,
        }
    }

    pub(crate) fn accept(&self, value: &Variant) -> Result<Variant, String> {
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
        (Access::MeshInstance { set, .. }, NodeKind::MeshInstance3D(m)) => set(m, &value),
        (Access::Light { set, .. }, NodeKind::DirectionalLight3D(l)) => set(l, &value),
        (Access::OmniLight { set, .. }, NodeKind::OmniLight3D(l)) => set(l, &value),
        (Access::SpotLight { set, .. }, NodeKind::SpotLight3D(l)) => set(l, &value),
        (Access::StaticBody { set, .. }, NodeKind::StaticBody3D(b)) => set(b, &value),
        (Access::RigidBody { set, .. }, NodeKind::RigidBody3D(b)) => set(b, &value),
        (Access::CharacterBody { set, .. }, NodeKind::CharacterBody3D(b)) => set(b, &value),
        (Access::Environment { set, .. }, NodeKind::WorldEnvironment(e)) => set(e, &value),
        _ => {}
    }
    Ok(())
}

#[cfg(feature = "scene")]
impl ResourceType3D {
    /// A new one with these values, which are of the right kind.
    pub(crate) fn build(&self, values: &[(&'static Property3D, Variant)]) -> Resource3D {
        let mut new = (self.new)();
        for (property, value) in values {
            match (property.access, &mut new) {
                (Access::Mesh { set, .. }, Resource3D::Mesh(m)) => set(m, value),
                (Access::Material { set, .. }, Resource3D::Material(m)) => set(m, value),
                _ => {}
            }
        }
        new
    }
}

#[cfg(feature = "scene")]
impl Resource3D {
    /// `None` for one that no scene file can have.
    pub(crate) fn resource_type(&self) -> Option<&'static ResourceType3D> {
        resource_type_3d(match self {
            Self::Mesh(Mesh::Box(_)) => "BoxMesh",
            Self::Mesh(Mesh::Sphere(_)) => "SphereMesh",
            Self::Mesh(Mesh::Plane(_)) => "PlaneMesh",
            Self::Mesh(Mesh::Cylinder(_)) => "CylinderMesh",
            Self::Mesh(Mesh::Capsule(_)) => "CapsuleMesh",
            Self::Mesh(Mesh::Array(_)) => return None,
            Self::Material(_) => "StandardMaterial3D",
        })
    }

    fn get(&self, property: &Property3D) -> Variant {
        match (property.access, self) {
            (Access::Mesh { get, .. }, Self::Mesh(m)) => get(m),
            (Access::Material { get, .. }, Self::Material(m)) => get(m),
            _ => Variant::Nil,
        }
    }

    /// The values that a scene file has: those that a new one of its type does
    /// not have already.
    pub(crate) fn values_for_file(&self) -> Vec<(&'static str, Variant)> {
        let Some(resource_type) = self.resource_type() else {
            return Vec::new();
        };
        let new = (resource_type.new)();
        let values = resource_type.properties.iter().map(|p| {
            let value = self.get(p);
            (value != new.get(p)).then_some((p.name, value))
        });
        values.flatten().collect()
    }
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
    /// the node has no such property. Those of its mesh and its materials are in
    /// [`Self::meshes`] and [`Self::materials_3d`].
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

    /// The value as [`Self::write_3d`] would write it, or why it does not fit.
    pub(crate) fn check_3d(
        &self,
        id: NodeId,
        path: PropertyPath3D,
        value: &Variant,
    ) -> Result<Variant, String> {
        let node = self.node(id).ok_or("the node was freed")?;
        let property = path.of(&node.kind)?;
        match path.part {
            None => property.accept(value),
            Some(_) if value.as_float().is_some() => Ok(value.clone()),
            Some(_) => Err(format!("'{path}' takes a number, not {value:?}")),
        }
    }

    pub(crate) fn write_3d(
        &mut self,
        id: NodeId,
        path: PropertyPath3D,
        value: &Variant,
    ) -> Result<(), String> {
        let mut value = self.check_3d(id, path, value)?;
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
            Access::MeshInstance { set, .. } => {
                if let Some(m) = self.mesh_instance_3d_mut(id) {
                    set(m, &value);
                }
            }
            Access::Light { set, .. } => {
                if let Some(l) = self.directional_light_3d_mut(id) {
                    set(l, &value);
                }
            }
            Access::OmniLight { set, .. } => {
                if let Some(l) = self.omni_light_3d_mut(id) {
                    set(l, &value);
                }
            }
            Access::SpotLight { set, .. } => {
                if let Some(l) = self.spot_light_3d_mut(id) {
                    set(l, &value);
                }
            }
            Access::StaticBody { set, .. } => {
                if let Some(b) = self.static_body_3d_mut(id) {
                    set(b, &value);
                }
            }
            Access::RigidBody { set, .. } => {
                if let Some(b) = self.rigid_body_3d_mut(id) {
                    set(b, &value);
                }
            }
            Access::CharacterBody { set, .. } => {
                if let Some(b) = self.character_body_3d_mut(id) {
                    set(b, &value);
                }
            }
            Access::Environment { set, .. } => {
                if let Some(e) = self.environment_mut(id) {
                    set(e, &value);
                }
            }
            // No node has these.
            Access::Mesh { .. } | Access::Material { .. } => {}
        }
        Ok(())
    }
}

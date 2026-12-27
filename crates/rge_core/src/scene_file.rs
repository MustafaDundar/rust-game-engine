//! Scene files: describe a node tree in a [RON](https://github.com/ron-rs/ron)
//! file, load it, instance it (also inside other scenes) and save live trees
//! back to disk. This is RGE's equivalent of Godot's `.tscn` + `PackedScene`.
//!
//! ```ron
//! (
//!     name: "Level",
//!     type: "Node2D",
//!     children: [
//!         (name: "Floor", type: "StaticBody2D", position: (400, 560), shape: Rect(size: (800, 40)),
//!          children: [(name: "Fill", type: "ColorRect", size: (800, 40), position: (-400, -20), color: "#6a994e")]),
//!         (name: "Player", type: "CharacterBody2D", script: "Player", shape: Rect(size: (30, 30)),
//!          groups: ["player"], meta: {"speed": 280.0}),
//!         (name: "Coin1", instance: "coin.ron", position: (300, 400)),
//!     ],
//! )
//! ```
//!
//! Field names follow Godot's property names. Paths (`texture`, `stream`,
//! `font`, `instance`) are relative to the file. Scripts are looked up by name
//! in [`SceneTree::scripts`].
//!
//! 3D nodes have their own transform and settings in `properties`, by the names
//! in [`node_types_3d`]. A scene with 3D nodes starts with
//! the version of the format that it needs:
//!
//! ```ron
//! (
//!     format: 2,
//!     name: "World",
//!     type: "Node3D",
//!     children: [
//!         (name: "Eyes", type: "Camera3D", properties: {"fov": 60, "position": (0, 1.6, 4)}),
//!         (name: "Crate", instance: "crate.ron", properties: {"rotation_degrees": (0, 45, 0)}),
//!     ],
//! )
//! ```
//!
//! Meshes and materials are maps with a `"type"` of [`resource_types_3d`], and
//! of their properties those that are not the default. What several nodes use
//! has a name in the `resources` of the root, and `"#name"` stands for it:
//!
//! ```
//! # let text = r##"
//! (
//!     format: 3,
//!     name: "Room",
//!     type: "Node3D",
//!     resources: {
//!         "wood": {"type": "StandardMaterial3D", "albedo_color": "#aa7744"},
//!         "crate": {"type": "BoxMesh", "size": (1, 1, 1), "material": "#wood"},
//!     },
//!     children: [
//!         (name: "Crate", type: "MeshInstance3D", properties: {"mesh": "#crate"}),
//!         (name: "Floor", type: "MeshInstance3D", properties: {
//!             "mesh": {"type": "PlaneMesh", "size": (20, 20)},
//!             "material_override": {"type": "StandardMaterial3D", "albedo_color": "#667755"},
//!         }),
//!         (name: "Sun", type: "DirectionalLight3D", properties: {"rotation_degrees": (-50, 30, 0)}),
//!     ],
//! )
//! # "##;
//! # use rge_core::prelude::*;
//! # let scene = rge_core::PackedScene::parse(text, "").unwrap();
//! # let mut tree = SceneTree::new();
//! # tree.instantiate_scene(tree.root(), &scene).unwrap();
//! # let floor = tree.get_node("Room/Floor").unwrap();
//! # assert!(tree.meshes.get(tree.mesh_instance_3d(floor).unwrap().mesh).is_some());
//! ```
//!
//! As in Godot, all instances of a file share its meshes and materials: a script
//! that changes the mesh of one with [`Meshes::get_mut`](crate::Meshes::get_mut)
//! changes all. To change one alone, give it a copy first
//! ([`Meshes::duplicate`](crate::Meshes::duplicate),
//! [`Materials3D::duplicate`](crate::Materials3D::duplicate)). What was changed
//! stays so for new instances as long as a node shows it. After a change of
//! level, [`SceneTree::remove_unused_resources_3d`] frees what is left over.
//! Meshes that code made ([`ArrayMesh`](crate::ArrayMesh)) and the meshes of 3D
//! models cannot be saved by [`PackedScene::pack`]; add models to a scene file
//! as an `instance`.

use std::collections::BTreeMap;
#[cfg(feature = "gltf")]
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::properties_3d::{properties_for_file, set_from_file};
use crate::resources_of_files::{FileState, Reader, ResourceDesc, Writer, check_name};
use crate::{
    AnimatedSprite, Button, CharacterBody, Color, EmissionShape, FontId, HAlign, Node, NodeId,
    NodeKind, NodeType3D, Particles, Property3D, Property3DKind, ResourceType3D, SceneTree,
    Shape2D, TextureId, TileChoice, TileCollision, TileMapLayer, TileSet, Variant, node_type_3d,
    node_types_3d, resource_type_3d, resource_types_3d,
};

#[doc(hidden)]
pub use crate::resources_of_files::SceneOrigin;

/// Everything that can go wrong loading or saving a scene.
#[derive(Debug)]
pub enum SceneError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Parse {
        path: PathBuf,
        message: String,
    },
    Serialize(String),
    UnknownType {
        node: String,
        type_name: String,
    },
    UnknownScript {
        node: String,
        script: String,
    },
    MissingField {
        node: String,
        field: &'static str,
    },
    Asset {
        path: PathBuf,
        message: String,
    },
    Recursive(PathBuf),
}

impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SceneError::Io { path, source } => write!(f, "{}: {source}", path.display()),
            SceneError::Parse { path, message } => write!(f, "{}: {message}", path.display()),
            SceneError::Serialize(m) => write!(f, "could not write scene: {m}"),
            SceneError::UnknownType { node, type_name } => {
                write!(f, "node '{node}': unknown type '{type_name}'")
            }
            SceneError::UnknownScript { node, script } => write!(
                f,
                "node '{node}': script '{script}' is not registered (call tree.scripts.register)"
            ),
            SceneError::MissingField { node, field } => {
                write!(f, "node '{node}': missing field '{field}'")
            }
            SceneError::Asset { path, message } => write!(f, "{}: {message}", path.display()),
            SceneError::Recursive(path) => write!(f, "{}: scene instances itself", path.display()),
        }
    }
}

impl std::error::Error for SceneError {}

// ---------------------------------------------------------------------------
// File format
// ---------------------------------------------------------------------------

/// A color written as `"#rrggbb"`, `"#rrggbbaa"`, `(r, g, b)` or `(r, g, b, a)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ColorValue {
    Hex(String),
    Rgba(f32, f32, f32, f32),
    Rgb(f32, f32, f32),
}

impl ColorValue {
    /// The color, or `None` if the text is not one.
    pub fn color(&self) -> Option<Color> {
        self.to_color("").ok()
    }

    fn to_color(&self, node: &str) -> Result<Color, SceneError> {
        match self {
            ColorValue::Rgb(r, g, b) => Ok(Color::rgb(*r, *g, *b)),
            ColorValue::Rgba(r, g, b, a) => Ok(Color::rgba(*r, *g, *b, *a)),
            ColorValue::Hex(s) => Color::from_text(s).ok_or_else(|| SceneError::Parse {
                path: PathBuf::from(node),
                message: format!("invalid color '{s}'"),
            }),
        }
    }

    /// `"#rrggbb"` or `"#rrggbbaa"` where that is exact, otherwise numbers.
    pub fn from_color(c: Color) -> Self {
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let close = |v: f32| ((b(v) as f32 / 255.0) - v).abs() < 1e-4;
        if [c.r, c.g, c.b, c.a].into_iter().all(close) {
            if c.a >= 1.0 {
                ColorValue::Hex(format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b)))
            } else {
                ColorValue::Hex(format!(
                    "#{:02x}{:02x}{:02x}{:02x}",
                    b(c.r),
                    b(c.g),
                    b(c.b),
                    b(c.a)
                ))
            }
        } else {
            ColorValue::Rgba(c.r, c.g, c.b, c.a)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ShapeDesc {
    Circle {
        radius: f32,
    },
    Rect {
        size: (f32, f32),
    },
    /// A convex polygon of 3 to 8 points (Godot's `ConvexPolygonShape2D`).
    Convex {
        points: Vec<(f32, f32)>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum EmissionDesc {
    Point,
    Circle { radius: f32 },
    Rect { extents: (f32, f32) },
    Ring { inner: f32, outer: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimationDesc {
    pub name: String,
    pub frames: Vec<u32>,
    pub fps: f32,
    #[serde(default = "yes")]
    pub looping: bool,
}

/// `autoplay: true` for sounds, or `autoplay: "idle"` for an `AnimationPlayer`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AutoplayDesc {
    Flag(bool),
    Name(String),
}

/// A keyframe value: `0.5`, `(x, y)`, a color (`"#ff0000"`, `(r, g, b)`, `(r, g, b, a)`),
/// or for a property of a 3D node `(x, y, z)` or a quaternion `(x, y, z, w)`.
///
/// The property says what three and four numbers are, so reading a file gives
/// `Color` for all of them.
///
/// More will come, so a `match` on it needs a `_` arm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum KeyValueDesc {
    Float(f32),
    Vec2(f32, f32),
    Color(ColorValue),
    Vec3(f32, f32, f32),
    Quat(f32, f32, f32, f32),
}

impl KeyValueDesc {
    /// The value for a key of a track that animates `property`.
    fn to_value(&self, node: &str, property: &str) -> Result<crate::TweenValue, SceneError> {
        let is_color = match crate::TweenProperty::parse(property) {
            Some(crate::TweenProperty::Modulate) => true,
            Some(crate::TweenProperty::In3D(path)) => path.is_color(),
            _ => false,
        };
        Ok(match self {
            Self::Float(f) => (*f).into(),
            Self::Vec2(x, y) => Vec2::new(*x, *y).into(),
            Self::Color(ColorValue::Rgb(x, y, z)) if !is_color => Vec3::new(*x, *y, *z).into(),
            Self::Color(ColorValue::Rgba(x, y, z, w)) if !is_color => {
                Quat::from_xyzw(*x, *y, *z, *w).into()
            }
            Self::Color(c) => c.to_color(node)?.into(),
            Self::Vec3(x, y, z) => Vec3::new(*x, *y, *z).into(),
            Self::Quat(x, y, z, w) => Quat::from_xyzw(*x, *y, *z, *w).into(),
        })
    }

    fn from_value(value: crate::TweenValue) -> Self {
        use crate::TweenValue;
        match value {
            TweenValue::Float(f) => Self::Float(f),
            TweenValue::Vec2(v) => Self::Vec2(v.x, v.y),
            TweenValue::Color(c) => Self::Color(ColorValue::from_color(c)),
            TweenValue::Vec3(v) => Self::Vec3(v.x, v.y, v.z),
            TweenValue::Quat(q) => Self::Quat(q.x, q.y, q.z, q.w),
        }
    }
}

/// A number, or a `(min, max)` range.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NumOrRange {
    One(f32),
    Range(f32, f32),
}

impl NumOrRange {
    fn range(self) -> (f32, f32) {
        match self {
            NumOrRange::One(v) => (v, v),
            NumOrRange::Range(a, b) => (a, b),
        }
    }

    fn one(self) -> f32 {
        match self {
            NumOrRange::One(v) => v,
            NumOrRange::Range(a, _) => a,
        }
    }
}

/// A `Path2D` point: `(x, y)` or `(position: (x, y), in: (x, y), out: (x, y))`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CurvePointDesc {
    Plain(f32, f32),
    Handles {
        position: (f32, f32),
        #[serde(default, rename = "in")]
        in_handle: (f32, f32),
        #[serde(default)]
        out: (f32, f32),
    },
}

/// A key: `(time, value)` or `(time, value, transition)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum KeyDesc {
    Plain(f32, KeyValueDesc),
    Eased(f32, KeyValueDesc, f32),
}

/// One track of a keyframe animation. `path` is `"Node:property"` for a value
/// track with `keys`, or a node path for a method track with `calls`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrackDesc {
    pub path: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KeyDesc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<(f32, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpolation: Option<crate::Interpolation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<crate::UpdateMode>,
}

/// A keyframe animation in an `AnimationPlayer`'s `library`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyframeAnimationDesc {
    pub length: f32,
    #[serde(default, skip_serializing_if = "is_no_loop")]
    pub loop_mode: crate::LoopMode,
    #[serde(default)]
    pub tracks: Vec<TrackDesc>,
}

fn is_no_loop(l: &crate::LoopMode) -> bool {
    *l == crate::LoopMode::None
}

/// What can be animated, for messages.
const ANIMATED_2D: &str = "position, position:x, position:y, rotation, scale, modulate, \
                           modulate:a, progress or progress_ratio";

impl KeyframeAnimationDesc {
    fn to_animation(&self, node: &str) -> Result<crate::Animation, SceneError> {
        let mut anim = crate::Animation::new(self.length).with_loop(self.loop_mode);
        for t in &self.tracks {
            if !t.calls.is_empty() {
                anim =
                    anim.method_track(&t.path, t.calls.iter().map(|(time, m)| (*time, m.as_str())));
                continue;
            }
            let mut keys = Vec::new();
            for k in &t.keys {
                let (time, v, transition) = match k {
                    KeyDesc::Plain(time, v) => (*time, v, 1.0),
                    KeyDesc::Eased(time, v, e) => (*time, v, *e),
                };
                let property = crate::animation::split_path(&t.path).1;
                let value = v.to_value(node, property)?;
                keys.push(crate::Keyframe::new(time, value).with_transition(transition));
            }
            let before = anim.tracks.len();
            anim = anim.value_track_keys(&t.path, keys);
            if anim.tracks.len() == before {
                return Err(SceneError::Parse {
                    path: PathBuf::from(node),
                    message: format!(
                        "track '{}': not an animatable property (use {ANIMATED_2D}, or a \
                         number, rotation or color of a 3D node such as position:z, \
                         rotation_degrees, quaternion, fov or light_color)",
                        t.path
                    ),
                });
            }
            if let Some(i) = t.interpolation {
                anim = anim.with_interpolation(i);
            }
            if let Some(u) = t.update {
                anim = anim.with_update(u);
            }
        }
        Ok(anim)
    }

    fn from_animation(a: &crate::Animation) -> Self {
        let tracks = a
            .tracks
            .iter()
            .map(|t| match &t.kind {
                crate::TrackKind::Method { calls } => TrackDesc {
                    path: t.node_path.clone(),
                    keys: Vec::new(),
                    calls: calls
                        .iter()
                        .map(|(time, m, _)| (*time, m.clone()))
                        .collect(),
                    interpolation: None,
                    update: None,
                },
                crate::TrackKind::Value {
                    keys,
                    interpolation,
                    update,
                    ..
                } => TrackDesc {
                    path: format!("{}:{}", t.node_path, t.property_path),
                    keys: keys
                        .iter()
                        .map(|k| {
                            let v = KeyValueDesc::from_value(k.value);
                            if k.transition == 1.0 {
                                KeyDesc::Plain(k.time, v)
                            } else {
                                KeyDesc::Eased(k.time, v, k.transition)
                            }
                        })
                        .collect(),
                    calls: Vec::new(),
                    interpolation: (*interpolation != crate::Interpolation::Linear)
                        .then_some(*interpolation),
                    update: (*update != crate::UpdateMode::Continuous).then_some(*update),
                },
            })
            .collect();
        Self {
            length: a.length,
            loop_mode: a.loop_mode,
            tracks,
        }
    }
}

fn yes() -> bool {
    true
}

/// Collision of a tile or terrain: `Solid`, `OneWay` or `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum CollisionDesc {
    #[default]
    None,
    Solid,
    OneWay,
}

impl From<CollisionDesc> for TileCollision {
    fn from(c: CollisionDesc) -> Self {
        match c {
            CollisionDesc::None => TileCollision::None,
            CollisionDesc::Solid => TileCollision::Solid,
            CollisionDesc::OneWay => TileCollision::OneWay,
        }
    }
}

impl From<TileCollision> for CollisionDesc {
    fn from(c: TileCollision) -> Self {
        match c {
            TileCollision::None => CollisionDesc::None,
            TileCollision::Solid => CollisionDesc::Solid,
            TileCollision::OneWay => CollisionDesc::OneWay,
        }
    }
}

/// Settings of one atlas tile: collision, animation and custom data.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileDesc {
    pub atlas: (u32, u32),
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collision: Option<CollisionDesc>,
    /// Durations of the animation frames in seconds; frames follow the tile in the atlas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animation_frames: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation_columns: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation_separation: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation_speed: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation_mode: Option<crate::TileAnimationMode>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub custom_data: BTreeMap<String, MetaValue>,
    /// The whole tile blocks light.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub occluder: bool,
    /// Or an outline that blocks light, in pixels from the tile's top-left corner.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub occluder_polygon: Vec<(f32, f32)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerrainDesc {
    pub name: String,
    /// Top-left tile of the 4x4 block of 16 terrain tiles.
    pub origin: (u32, u32),
    #[serde(default)]
    pub collision: CollisionDesc,
    /// Its tiles block light (whole tiles).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub occluder: bool,
}

/// The tiles a `TileMapLayer` uses.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileSetDesc {
    /// The atlas; `""` for none yet.
    pub texture: String,
    pub tile_size: (u32, u32),
    /// Atlas size in tiles; defaults to the texture size divided by `tile_size`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub atlas_size: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiles: Vec<TileDesc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub terrains: Vec<TerrainDesc>,
    /// Custom data layers and the value of tiles that don't set them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub custom_data_layers: BTreeMap<String, MetaValue>,
    /// Lights (by `shadow_item_cull_mask`) the tiles' occluders block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion_light_mask: Option<u32>,
    /// Which edges of the tiles' occluders cast shadows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion_cull_mode: Option<crate::CullMode>,
}

/// A material: Godot's `CanvasItemMaterial` settings, or a `.wgsl` shader
/// (see [`crate::Materials`]) with parameters, e.g.
/// `material: (shader: "flash.wgsl", params: {"flash": [0.5]}, blend_mode: Add)`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialDesc {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shader: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_mode: Option<crate::BlendMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light_mode: Option<crate::LightMode>,
    /// Shader parameters: 1 to 4 numbers each.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Vec<f32>>,
}

/// A legend entry: atlas coordinates `(x, y)` or a terrain name `"grass"`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LegendValue {
    Atlas(u32, u32),
    Terrain(String),
}

/// `signal` of the node at `from` (relative to this node) calls `method` here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConnectionDesc {
    #[serde(default = "dot")]
    pub from: String,
    pub signal: String,
    pub method: String,
}

fn dot() -> String {
    ".".into()
}

/// A theme file (`.ron`), loaded with [`SceneTree::load_theme`] or a node's
/// `theme: "ui/theme.ron"`:
///
/// ```ron
/// (
///     default_font_size: 18,
///     variations: {"DangerButton": "Button"},
///     types: {
///         "Button": (
///             colors: {"font_color": "#e9c46a"},
///             styleboxes: {
///                 "normal": (bg_color: "#264653", corner_radius: 10, border_width: 2, border_color: "#2a9d8f"),
///                 "hover": (bg_color: "#2a9d8f"),
///             },
///         ),
///         "PanelContainer": (styleboxes: {"panel": (bg_color: "#1d3557ee", corner_radius: 14, content_margins: (16, 16, 16, 16))}),
///     },
/// )
/// ```
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeDesc {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_font: Option<String>,
    /// Draws this theme's fonts (`default_font`, or the built-in one, and
    /// `fonts`) with distance fields, like a node's `msdf`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msdf: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_font_size: Option<f32>,
    /// Variation → base type.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub variations: BTreeMap<String, String>,
    pub types: BTreeMap<String, ThemeTypeDesc>,
}

/// The items of one control type in a theme file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeTypeDesc {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, ColorValue>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub constants: BTreeMap<String, f32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub font_sizes: BTreeMap<String, f32>,
    /// Font files, relative to the theme file.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub fonts: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub styleboxes: BTreeMap<String, StyleBoxDesc>,
}

/// A [`crate::StyleBox`]: `(bg_color: "#264653", corner_radius: 8, border_width: 2,
/// border_color: "#ffffff", shadow_size: 6, shadow_offset: (0, 3), shadow_color: "#00000080",
/// content_margins: (8, 8, 8, 8), draw_center: true)`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StyleBoxDesc {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draw_center: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_offset: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_margins: Option<(f32, f32, f32, f32)>,
}

impl StyleBoxDesc {
    fn to_stylebox(&self, node: &str) -> Result<crate::StyleBox, SceneError> {
        let mut b = crate::StyleBox::flat(Color::hex(0x3a3f5c));
        if let Some(c) = &self.bg_color {
            b.bg_color = c.to_color(node)?;
        }
        if let Some(d) = self.draw_center {
            b.draw_center = d;
        }
        if let Some(w) = self.border_width {
            b.border_width = w.max(0.0);
        }
        if let Some(c) = &self.border_color {
            b.border_color = c.to_color(node)?;
        }
        if let Some(r) = self.corner_radius {
            b.corner_radius = r.max(0.0);
        }
        if let Some(c) = &self.shadow_color {
            b.shadow_color = c.to_color(node)?;
        }
        if let Some(s) = self.shadow_size {
            b.shadow_size = s.max(0.0);
        }
        if let Some(o) = self.shadow_offset {
            b.shadow_offset = v2(o);
        }
        if let Some((l, t, r, bo)) = self.content_margins {
            b.content_margins = Some([l, t, r, bo]);
        }
        Ok(b)
    }

    fn from_stylebox(b: &crate::StyleBox) -> Self {
        let d = crate::StyleBox::flat(Color::hex(0x3a3f5c));
        let col = |c: Color, def: Color| (c != def).then(|| ColorValue::from_color(c));
        Self {
            bg_color: Some(ColorValue::from_color(b.bg_color)),
            draw_center: (!b.draw_center).then_some(false),
            border_width: (b.border_width != 0.0).then_some(b.border_width),
            border_color: col(b.border_color, d.border_color),
            corner_radius: (b.corner_radius != 0.0).then_some(b.corner_radius),
            shadow_color: col(b.shadow_color, d.shadow_color),
            shadow_size: (b.shadow_size != 0.0).then_some(b.shadow_size),
            shadow_offset: (b.shadow_offset != Vec2::ZERO).then(|| t2(b.shadow_offset)),
            content_margins: b.content_margins.map(|m| (m[0], m[1], m[2], m[3])),
        }
    }
}

/// A node's theme override: a number (`font_size`-like names are font
/// sizes, others constants), a color, or a style box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ThemeItemDesc {
    Number(f32),
    Color(ColorValue),
    StyleBox(StyleBoxDesc),
}

impl ThemeItemDesc {
    fn to_value(&self, name: &str, node: &str) -> Result<crate::ThemeValue, SceneError> {
        Ok(match self {
            Self::Number(n) if name.contains("font_size") => crate::ThemeValue::FontSize(*n),
            Self::Number(n) => crate::ThemeValue::Constant(*n),
            Self::Color(c) => crate::ThemeValue::Color(c.to_color(node)?),
            Self::StyleBox(s) => crate::ThemeValue::StyleBox(s.to_stylebox(node)?),
        })
    }

    fn from_value(v: &crate::ThemeValue) -> Option<Self> {
        Some(match v {
            crate::ThemeValue::Color(c) => Self::Color(ColorValue::from_color(*c)),
            crate::ThemeValue::Constant(n) | crate::ThemeValue::FontSize(n) => Self::Number(*n),
            crate::ThemeValue::StyleBox(b) => Self::StyleBox(StyleBoxDesc::from_stylebox(b)),
            crate::ThemeValue::Font(_) => return None,
        })
    }
}

impl ThemeDesc {
    fn to_theme(
        &self,
        tree: &mut SceneTree,
        base: &Path,
        file: &str,
    ) -> Result<crate::Theme, SceneError> {
        let mut theme = crate::Theme::new();
        if self.default_font.is_some() || self.msdf == Some(true) {
            theme.set_default_font(Some(load_font(tree, base, &self.default_font, self.msdf)?));
        }
        if let Some(s) = self.default_font_size {
            theme.set_default_font_size(s);
        }
        for (v, b) in &self.variations {
            theme.set_type_variation(v, b);
        }
        for (ty, items) in &self.types {
            for (name, c) in &items.colors {
                theme.set_color(name, ty, c.to_color(file)?);
            }
            for (name, c) in &items.constants {
                theme.set_constant(name, ty, *c);
            }
            for (name, s) in &items.font_sizes {
                theme.set_font_size(name, ty, *s);
            }
            for (name, f) in &items.fonts {
                theme.set_font(
                    name,
                    ty,
                    load_font(tree, base, &Some(f.clone()), self.msdf)?,
                );
            }
            for (name, b) in &items.styleboxes {
                theme.set_stylebox(name, ty, b.to_stylebox(file)?);
            }
        }
        Ok(theme)
    }
}

/// A metadata value: `true`, `3`, `2.5`, `"text"`, `(x, y)`, `(x, y, z)` or a
/// quaternion `(x, y, z, w)`.
///
/// More will come, so a `match` on it needs a `_` arm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum MetaValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Vec2(f32, f32),
    Vec3(f32, f32, f32),
    Quat(f32, f32, f32, f32),
}

impl From<&MetaValue> for Variant {
    fn from(v: &MetaValue) -> Self {
        match v {
            MetaValue::Bool(b) => Variant::Bool(*b),
            MetaValue::Int(i) => Variant::Int(*i),
            MetaValue::Float(f) => Variant::Float(*f),
            MetaValue::Str(s) => Variant::Str(s.clone()),
            MetaValue::Vec2(x, y) => Variant::Vec2(Vec2::new(*x, *y)),
            MetaValue::Vec3(x, y, z) => Variant::Vec3(Vec3::new(*x, *y, *z)),
            MetaValue::Quat(x, y, z, w) => Variant::Quat(Quat::from_xyzw(*x, *y, *z, *w)),
        }
    }
}

impl MetaValue {
    fn from_variant(v: &Variant) -> Option<Self> {
        Some(match v {
            Variant::Bool(b) => MetaValue::Bool(*b),
            Variant::Int(i) => MetaValue::Int(*i),
            Variant::Float(f) => MetaValue::Float(*f),
            Variant::Str(s) => MetaValue::Str(s.clone()),
            Variant::Vec2(v) => MetaValue::Vec2(v.x, v.y),
            Variant::Vec3(v) => MetaValue::Vec3(v.x, v.y, v.z),
            Variant::Quat(q) => MetaValue::Quat(q.x, q.y, q.z, q.w),
            _ => return None,
        })
    }
}

/// A value in a node's `properties`: `true`, `3`, `2.5`, `"text"`, `(x, y)`,
/// `(x, y, z)`, a quaternion `(x, y, z, w)` or a map, for a mesh or a material.
///
/// More will come, so a `match` on it needs a `_` arm.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum PropertyValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Vec2((f32, f32)),
    Vec3((f32, f32, f32)),
    Quat((f32, f32, f32, f32)),
    Map(BTreeMap<String, PropertyValue>),
}

/// `Nil` for a map.
impl From<&PropertyValue> for Variant {
    fn from(v: &PropertyValue) -> Self {
        match v {
            PropertyValue::Bool(b) => Variant::Bool(*b),
            PropertyValue::Int(i) => Variant::Int(*i),
            PropertyValue::Float(f) => Variant::Float(*f),
            PropertyValue::Str(s) => Variant::Str(s.clone()),
            PropertyValue::Vec2(v) => Variant::Vec2(v2(*v)),
            PropertyValue::Vec3((x, y, z)) => Variant::Vec3(Vec3::new(*x, *y, *z)),
            PropertyValue::Quat((x, y, z, w)) => Variant::Quat(Quat::from_xyzw(*x, *y, *z, *w)),
            PropertyValue::Map(_) => Variant::Nil,
        }
    }
}

impl PropertyValue {
    pub(crate) fn from_variant(v: &Variant) -> Option<Self> {
        Some(match v {
            Variant::Bool(b) => Self::Bool(*b),
            Variant::Int(i) => Self::Int(*i),
            // Properties are `f32`: 0.05, not 0.05000000074505806.
            Variant::Float(f) => Self::Float((*f as f32).to_string().parse().unwrap_or(*f)),
            Variant::Str(s) => Self::Str(s.clone()),
            Variant::Vec2(v) => Self::Vec2(t2(*v)),
            Variant::Vec3(v) => Self::Vec3((*v).into()),
            Variant::Quat(q) => Self::Quat((*q).into()),
            Variant::Color(c) => match ColorValue::from_color(*c) {
                ColorValue::Hex(text) => Self::Str(text),
                ColorValue::Rgb(r, g, b) => Self::Vec3((r, g, b)),
                ColorValue::Rgba(r, g, b, a) => Self::Quat((r, g, b, a)),
            },
            _ => return None,
        })
    }
}

/// `select_mode` of an `ItemList` (`Single`, `Multi` or `Toggle`) or a `Tree`
/// (`Single`, `Row` or `Multi`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SelectModeDesc {
    Single,
    Multi,
    Toggle,
    Row,
}

/// A column of a `Tree`: `(title: "Count", expand: false, custom_minimum_width: 60)`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TreeColumnDesc {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// `"left"`, `"center"` (unless set) or `"right"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_alignment: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expand: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expand_ratio: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_minimum_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_content: Option<bool>,
}

/// An item of a `Tree` with the items below it:
/// `(text: ["Sword", "12"], children: [...])`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TreeItemDesc {
    /// The text of each column; missing ones are empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collapsed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disable_folding: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_minimum_height: Option<f32>,
    /// The selected columns (`[0]` for a row).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub selected: Vec<usize>,
    /// Other settings of the cells, by column: `{1: (editable: true)}`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub cells: BTreeMap<usize, TreeCellDesc>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<TreeItemDesc>,
}

/// Settings of a cell of a `Tree` item, apart from its text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TreeCellDesc {
    /// `String` (unless set), `Check` or `Icon`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::TreeCellMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indeterminate: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selectable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    /// An image file, relative to the scene.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The part of the image to show: `(u0, v0, u1, v1)`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_region: Option<(f32, f32, f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_max_width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_modulate: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<MetaValue>,
}

impl TreeItemDesc {
    /// Fills in `item` of `t` and creates the items below it. `texture` loads
    /// an icon.
    fn build(
        &self,
        node: &str,
        t: &mut crate::Tree,
        item: crate::TreeItemId,
        texture: &mut dyn FnMut(&str) -> Result<TextureId, SceneError>,
    ) -> Result<(), SceneError> {
        let columns = self
            .cells
            .keys()
            .chain(&self.selected)
            .map(|c| c + 1)
            .chain([self.text.len()]);
        if columns.max() > Some(t.columns()) {
            return Err(SceneError::Parse {
                path: PathBuf::from(node),
                message: format!(
                    "a tree item uses more columns than the {} in tree_columns",
                    t.columns()
                ),
            });
        }
        for (column, text) in self.text.iter().enumerate() {
            t.set_text(item, column, text);
        }
        for (&column, c) in &self.cells {
            let color = |c: &Option<ColorValue>| c.as_ref().map(|c| c.to_color(node)).transpose();
            t.set_cell_mode(item, column, c.mode.unwrap_or_default());
            t.set_checked(item, column, c.checked.unwrap_or(false));
            if c.indeterminate == Some(true) {
                t.set_indeterminate(item, column, true);
            }
            t.set_editable(item, column, c.editable.unwrap_or(false));
            t.set_selectable(item, column, c.selectable.unwrap_or(true));
            t.set_custom_color(item, column, color(&c.color)?);
            t.set_custom_bg_color(item, column, color(&c.bg_color)?);
            t.set_text_alignment(item, column, parse_align(c.align.as_deref()));
            if let Some(file) = &c.icon {
                t.set_icon(item, column, Some(texture(file)?));
            }
            if let Some((u0, v0, u1, v1)) = c.icon_region {
                t.set_icon_region(item, column, [u0, v0, u1, v1]);
            }
            t.set_icon_max_width(item, column, c.icon_max_width.unwrap_or(0.0));
            if let Some(m) = color(&c.icon_modulate)? {
                t.set_icon_modulate(item, column, m);
            }
            if let Some(m) = &c.metadata {
                t.set_metadata(item, column, Variant::from(m));
            }
        }
        for child in &self.children {
            let id = t.create_item(Some(item), None);
            child.build(node, t, id, texture)?;
        }
        t.set_item_visible(item, self.visible.unwrap_or(true));
        t.set_disable_folding(item, self.disable_folding.unwrap_or(false));
        t.set_custom_minimum_height(item, self.custom_minimum_height.unwrap_or(0.0));
        for &column in &self.selected {
            t.select(item, column);
        }
        // Last: folding moves a selection inside to the item.
        t.set_collapsed_quietly(item, self.collapsed.unwrap_or(false));
        Ok(())
    }

    /// An item as a scene file has it, without the items below it.
    fn describe_item(
        t: &crate::Tree,
        item: crate::TreeItemId,
        texture: &dyn Fn(TextureId) -> Option<String>,
    ) -> Self {
        let mut d = Self {
            text: (0..t.columns())
                .map(|c| t.text(item, c).to_owned())
                .collect(),
            collapsed: t.is_collapsed(item).then_some(true),
            visible: (!t.is_item_visible(item)).then_some(false),
            disable_folding: t.is_folding_disabled(item).then_some(true),
            custom_minimum_height: Some(t.custom_minimum_height(item)).filter(|h| *h > 0.0),
            ..Self::default()
        };
        while d.text.last().is_some_and(|t| t.is_empty()) {
            d.text.pop();
        }
        d.selected = (0..t.columns())
            .filter(|&c| t.is_selected(item, c))
            .collect();
        if t.select_mode == crate::TreeSelectMode::Row {
            d.selected.truncate(1);
        }
        for column in 0..t.columns() {
            let mode = t.cell_mode(item, column);
            let region = t.icon_region(item, column);
            let modulate = t.icon_modulate(item, column);
            let cell = TreeCellDesc {
                mode: (mode != crate::TreeCellMode::String).then_some(mode),
                checked: t.is_checked(item, column).then_some(true),
                indeterminate: t.is_indeterminate(item, column).then_some(true),
                editable: t.is_editable(item, column).then_some(true),
                selectable: (!t.is_selectable(item, column)).then_some(false),
                color: t.custom_color(item, column).map(ColorValue::from_color),
                bg_color: t.custom_bg_color(item, column).map(ColorValue::from_color),
                align: align_name(t.text_alignment(item, column)),
                icon: t.icon(item, column).and_then(texture),
                icon_region: (region != [0.0, 0.0, 1.0, 1.0])
                    .then_some((region[0], region[1], region[2], region[3])),
                icon_max_width: Some(t.icon_max_width(item, column)).filter(|w| *w > 0.0),
                icon_modulate: (modulate != Color::WHITE).then(|| ColorValue::from_color(modulate)),
                metadata: MetaValue::from_variant(t.metadata(item, column)),
            };
            if cell != TreeCellDesc::default() {
                d.cells.insert(column, cell);
            }
        }
        d
    }

    fn describe(
        t: &crate::Tree,
        item: crate::TreeItemId,
        texture: &dyn Fn(TextureId) -> Option<String>,
    ) -> Self {
        let children = t.children(item);
        Self {
            children: children
                .into_iter()
                .map(|c| Self::describe(t, c, texture))
                .collect(),
            ..Self::describe_item(t, item, texture)
        }
    }
}

/// `None` for left, which files leave out.
fn align_name(align: HAlign) -> Option<String> {
    match align {
        HAlign::Left => None,
        HAlign::Center => Some("center".into()),
        HAlign::Right => Some("right".into()),
    }
}

/// One node in a scene file. Every field except `name` is optional.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NodeDesc {
    /// In the root node: the version of the file format that the scene needs.
    /// `None` is 1. Scenes with 3D nodes need 2 or more, and get it when they
    /// are written. Other nodes may have it too, where it means nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<u32>,
    /// In the root node: meshes and 3D materials that several nodes use, by the
    /// names they have in `properties` as `"#name"`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub resources: BTreeMap<String, BTreeMap<String, PropertyValue>>,
    #[doc(hidden)]
    #[serde(skip)]
    pub origin: SceneOrigin,
    pub name: String,
    /// Node type such as `"Node2D"`, `"Sprite2D"`, `"CharacterBody2D"`. Defaults to `Node2D`.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    /// Another scene file, or a 3D model (`.glb`, `.gltf`), to instance here. Fields set on this node override it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    /// Name of a script registered in `SceneTree::scripts`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// The transform and the settings of a 3D node, or of an instanced scene
    /// whose root is one: see [`node_types_3d`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, PropertyValue>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_degrees: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub z_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible: Option<bool>,
    /// How it is drawn: blend and light modes, or a shader with parameters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialDesc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_parent_material: Option<bool>,
    /// A theme file for this node and everything below it (see [`ThemeDesc`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Godot's `theme_type_variation`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_type_variation: Option<String>,
    /// Godot's `theme_override_*`: `{"font_color": "#ff0000", "font_size": 24,
    /// "normal": (bg_color: "#222222", corner_radius: 6)}`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub theme_overrides: BTreeMap<String, ThemeItemDesc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub meta: BTreeMap<String, MetaValue>,

    // Drawing
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// Sprite2D / AnimatedSprite2D: a normal map for the texture (Godot's
    /// `CanvasTexture.normal_texture`), shaded by 2D lights.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal_map: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pixelated: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub centered: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uv_rect: Option<(f32, f32, f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hframes: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vframes: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub animations: Vec<AnimationDesc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flip_h: Option<bool>,

    // Text and buttons
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// Draws the font (or the default one) with distance fields, sharp at any
    /// zoom: Godot's `multichannel_signed_distance_field` import option.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msdf: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    /// `"left"`, `"center"` or `"right"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hover_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressed_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,

    // RigidBody2D
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mass: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gravity_scale: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub friction: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounce: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linear_velocity: Option<(f32, f32)>,
    /// RigidBody2D `angular_velocity` in radians per second (the name
    /// `angular_velocity` is taken by particles' min/max range).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angular_speed: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linear_damp: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angular_damp: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_rotation: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freeze: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_sleep: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contact_monitor: Option<bool>,

    // Polygon2D, Line2D, CollisionPolygon2D
    /// `polygon` of a Polygon2D / CollisionPolygon2D, `points` of a Line2D.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joint_mode: Option<crate::LineJoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub begin_cap_mode: Option<crate::LineCap>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_cap_mode: Option<crate::LineCap>,

    // PointLight2D, DirectionalLight2D (with `max_distance`)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy: Option<f32>,
    /// Light height for normal maps: pixels for PointLight2D, 0 to 1 for
    /// DirectionalLight2D.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture_scale: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_item_cull_mask: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_filter: Option<crate::ShadowFilter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_filter_smooth: Option<f32>,

    // LightOccluder2D (its polygon is `points`)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cull_mode: Option<crate::CullMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occluder_light_mask: Option<u32>,

    // OptionButton
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_reselect: Option<bool>,

    // ItemList (`items`, `allow_reselect` and `size` too)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select_mode: Option<SelectModeDesc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_columns: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_height: Option<bool>,

    // Tree (`select_mode`, `allow_reselect` and `size` too)
    /// The root with the items below it, or the top-level items of a tree with
    /// `hide_root` (several items imply it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tree_items: Vec<TreeItemDesc>,
    /// Settings of the hidden root (its children are `tree_items`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tree_root_item: Option<TreeItemDesc>,
    /// The columns; one without a title if there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tree_columns: Vec<TreeColumnDesc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column_titles_visible: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide_root: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide_folding: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_recursive_folding: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_rmb_select: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_horizontal_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_vertical_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draw_guides: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draw_relationship_lines: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_font: Option<String>,
    /// `msdf` for the column titles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_msdf: Option<bool>,
    /// The rest of the tree's own look, by the names of its theme items:
    /// `{"item_margin": 24, "selected": (bg_color: "#264653")}`. Unlike
    /// `theme_overrides`, themes go over these.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tree_style: BTreeMap<String, ThemeItemDesc>,

    // RichTextLabel (`text`, `size`, `font_size`, `color`, `align` too)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bbcode_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit_content: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autowrap: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_characters: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_separation: Option<f32>,

    // TabContainer
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_tab: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tabs_visible: Option<bool>,
    /// Tab titles by index, replacing the page names.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tab_titles: BTreeMap<usize, String>,

    // ScrollContainer
    #[serde(skip_serializing_if = "Option::is_none")]
    pub horizontal_scroll_mode: Option<crate::ScrollMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertical_scroll_mode: Option<crate::ScrollMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow_focus: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_deadzone: Option<f32>,

    // Joints
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_a: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_b: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bias: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disable_collision: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub softness: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angular_limit_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angular_limit_lower: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angular_limit_upper: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motor_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motor_target_velocity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest_length: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stiffness: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_offset: Option<f32>,

    // Path2D / PathFollow2D
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<CurvePointDesc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bake_interval: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_ratio: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h_offset: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub v_offset: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotates: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cubic_interp: Option<bool>,
    // (PathFollow2D's `loop` is the shared `looping` field.)

    // Toggle buttons
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toggle_mode: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button_pressed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button_group: Option<String>,

    // LineEdit
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secret: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editable: Option<bool>,

    // TextEdit (`text`, `placeholder_text`, `editable`, `size` and `font` too)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrap_mode: Option<crate::LineWrappingMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll_past_end_of_file: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight_current_line: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draw_line_numbers: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_spacing: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub empty_selection_clipboard_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readonly_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_text_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caret_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_line_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_number_color: Option<ColorValue>,

    // ProgressBar
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_percentage: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill_mode: Option<crate::FillMode>,

    // AnimationPlayer
    /// Keyframe animations by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub library: BTreeMap<String, KeyframeAnimationDesc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root_node: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_scale: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_callback: Option<crate::AnimationProcess>,

    // AnimationTree (also uses `library`, `root_node` and `process_callback`)
    /// The tree's root node: `StateMachine((states: {...}, transitions: [...]))`,
    /// `BlendSpace1D(...)`, `BlendSpace2D(...)` or `Animation((animation: "idle"))`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tree_root: Option<crate::AnimationNode>,
    /// Path to the `AnimationPlayer` whose library the tree uses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anim_player: Option<String>,
    /// Initial parameters: `{"conditions/on_floor": true, "Move/blend_position": 0.0}`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parameters: BTreeMap<String, MetaValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deterministic: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,

    // Navigation
    /// Walkable outlines of a NavigationRegion2D (inner outlines are holes).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outlines: Vec<Vec<(f32, f32)>>,
    /// Distance kept from walls when baking (region) or the agent's size for
    /// avoidance (agent); an obstacle uses `radius`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_radius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub navigation_layers: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enter_cost: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub travel_cost: Option<f32>,
    /// Bakes the region from the scene (minus static bodies and obstacles).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bake_on_ready: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avoidance_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_speed: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_desired_distance: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_desired_distance: Option<f32>,
    /// A NavigationObstacle2D's `points` are cut from baked navigation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub affect_navigation_mesh: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carve_navigation_mesh: Option<bool>,

    // RayCast2D
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_position: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_parent: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_from_inside: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collide_with_areas: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collide_with_bodies: Option<bool>,

    // UI containers and sliders
    /// Box containers: space between children (default 4).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub separation: Option<f32>,
    /// Box containers: `"begin"` (default), `"center"` or `"end"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alignment: Option<String>,
    /// Margin/Panel containers: (left, top, right, bottom).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margins: Option<(f32, f32, f32, f32)>,
    /// Containers: which point sits at `position`, `(0.5, 0.5)` = centered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pivot: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,

    // Touch controls
    /// TouchScreenButton: the input action held while pressed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// TouchJoystick: actions for left, right, up, down.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<(String, String, String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passby_press: Option<bool>,
    /// `"always"` (default) or `"touchscreen_only"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visibility_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub knob_radius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub knob_color: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadzone: Option<f32>,

    // Camera and layers
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<bool>,
    /// Camera view offset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<(f32, f32)>,
    /// Camera limits: (left, top, right, bottom).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<(f32, f32, f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_smoothed: Option<bool>,
    /// Enables camera smoothing at this speed (Godot's default is 5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_smoothing_speed: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drag_horizontal_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drag_vertical_enabled: Option<bool>,
    /// (left, top, right, bottom) as fractions of half the screen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drag_margins: Option<(f32, f32, f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<i32>,
    /// CanvasLayer: anchor to the display's safe area.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follow_safe_area: Option<bool>,

    // Physics and areas
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<ShapeDesc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collision_layer: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collision_mask: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub one_way: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitoring: Option<bool>,

    // Timer (and particles' one_shot)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_time: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub one_shot: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autostart: Option<bool>,

    // Audio
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_db: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pitch_scale: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autoplay: Option<AutoplayDesc>,
    /// AudioStreamPlayer2D: silent beyond this distance (default 2000).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_distance: Option<f32>,
    /// AudioStreamPlayer2D: the fade curve exponent (default 1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attenuation: Option<f32>,
    /// AudioStreamPlayer2D: panning strength (default 1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panning_strength: Option<f32>,
    /// AudioListener2D: whether it is the current listener.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_listener: Option<bool>,
    /// AudioStreamPlayer bus name (default `"Master"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
    /// Loop the stream (music).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub looping: Option<bool>,

    // CPUParticles2D
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emitting: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lifetime: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explosiveness: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lifetime_randomness: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emission: Option<EmissionDesc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spread: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gravity: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_velocity: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angular_velocity: Option<(f32, f32)>,
    /// A `(min, max)` range for particles, a single ratio for spring joints.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub damping: Option<NumOrRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale_amount: Option<(f32, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale_end: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_end: Option<ColorValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub particle_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_coords: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u32>,

    // TileMapLayer
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_set: Option<TileSetDesc>,
    /// Rows of characters, looked up in `legend`. Spaces are empty cells.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub map: Vec<String>,
    /// Map coordinates of the first character of `map`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_origin: Option<(i32, i32)>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub legend: BTreeMap<String, LegendValue>,
    /// Explicit cells `(x, y, atlas_x, atlas_y)`, as written by `PackedScene::pack`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<(i32, i32, u32, u32)>,
    /// Which explicit cells belong to which terrain, so editing keeps edges connected.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cell_terrains: Vec<(i32, i32, String)>,

    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub connections: Vec<ConnectionDesc>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<NodeDesc>,
}

impl NodeDesc {
    /// The version of the file format that this node and those below it need, if
    /// that is not the first one: the newest of their 3D types and properties,
    /// and of their `resources`.
    pub fn needed_format(&self) -> Option<u32> {
        let types = node_types_3d();
        let own = types
            .iter()
            .filter(|t| Some(t.name) == self.type_name.as_deref())
            .map(|t| t.since);
        let properties = self.properties.keys().map(|name| {
            // Of an instance, the type is not known here.
            let of_type = |t: &&NodeType3D| match self.type_name.as_deref() {
                Some(name) if self.instance.is_none() => t.name == name,
                _ => true,
            };
            let known = types.iter().filter(of_type);
            let since = known.filter_map(|t| t.property(name)).map(|p| p.since);
            since.min().unwrap_or(2)
        });
        let is_resource = |name: &str| {
            let mut known = types.iter().filter_map(|t| t.property(name));
            known.any(|p| matches!(p.kind, crate::Property3DKind::Resource(_)))
        };
        let inline = self.properties.iter().filter_map(|(name, v)| match v {
            PropertyValue::Map(desc) if is_resource(name) => Some(resource_format(desc)),
            _ => None,
        });
        // Older versions read animations of what they know in any format.
        let tracks = self.library.values().flat_map(|a| &a.tracks);
        let animated = tracks.filter_map(|t| {
            let path = crate::animation::split_path(&t.path).1;
            let name = path.split(':').next()?;
            let known = types.iter().filter_map(|t| t.property(name));
            known.map(|p| p.since).min().filter(|since| *since > 3)
        });
        let resources = self.resources.values().map(resource_format);
        let below = self.children.iter().filter_map(Self::needed_format);
        let model = self
            .instance
            .iter()
            .filter(|file| is_model(Path::new(file)));
        own.chain(properties)
            .chain(inline)
            .chain(animated)
            .chain(resources)
            .chain(model.map(|_| 7))
            .chain(below)
            .max()
    }
}

/// The version of the file format that a mesh or material map (and any resource
/// inside it) needs.
fn resource_format(desc: &BTreeMap<String, PropertyValue>) -> u32 {
    let of_type = |t: &&ResourceType3D| matches!(desc.get("type"), Some(PropertyValue::Str(name)) if t.name == name);
    let own = resource_types_3d().iter().find(of_type).map_or(3, |t| {
        let properties = desc.keys().filter_map(|name| t.property(name));
        properties.map(|p| p.since).fold(t.since, u32::max)
    });
    let inner = desc.values().filter_map(|v| match v {
        PropertyValue::Map(m) => Some(resource_format(m)),
        _ => None,
    });
    // A newer value of an older property.
    let scissor = |v: &PropertyValue| matches!(v, PropertyValue::Str(s) if s == "alpha_scissor");
    let own = match desc.get("transparency").is_some_and(scissor) {
        true => own.max(7),
        false => own,
    };
    inner.fold(own, u32::max)
}

/// The newest version of the file format that can be read.
fn newest_format() -> u32 {
    let newest = |since: u32, properties: &[Property3D]| {
        let properties = properties.iter().map(|p| p.since);
        properties.fold(since, u32::max)
    };
    let nodes = node_types_3d().iter();
    let nodes = nodes.map(|t| newest(t.since, t.properties));
    let resources = resource_types_3d().iter();
    let resources = resources.map(|t| newest(t.since, t.properties));
    nodes.chain(resources).max().unwrap_or(1)
}

/// An error if a scene is of a newer format than can be read.
fn check_format(format: Option<u32>, path: &Path) -> Result<(), SceneError> {
    let newest = newest_format();
    match format {
        Some(format) if format > newest => Err(SceneError::Parse {
            path: path.to_path_buf(),
            message: format!(
                "this scene has format {format}; this version of RGE reads up to {newest}"
            ),
        }),
        _ => Ok(()),
    }
}

fn v2(t: (f32, f32)) -> Vec2 {
    Vec2::new(t.0, t.1)
}

fn t2(v: Vec2) -> (f32, f32) {
    (v.x, v.y)
}

pub(crate) fn ron_options() -> ron::Options {
    ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
}

/// How deep the brackets of a text go (ones in strings count too: it is only
/// used to skip a check). Each costs the reader at most three of RON's 128
/// levels.
fn nesting(text: &str) -> usize {
    let (mut depth, mut max) = (0usize, 0);
    for b in text.bytes() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        max = max.max(depth);
    }
    max
}

// ---------------------------------------------------------------------------
// PackedScene
// ---------------------------------------------------------------------------

/// A scene loaded from (or ready to be saved to) a RON file.
#[derive(Clone, Debug, PartialEq)]
pub struct PackedScene {
    pub root: NodeDesc,
    /// Directory that relative asset paths are resolved against.
    pub base_dir: PathBuf,
}

impl PackedScene {
    /// Reads and parses a scene file (or an embedded one, see [`crate::fs`]).
    pub fn load(path: impl AsRef<Path>) -> Result<Self, SceneError> {
        let path = path.as_ref();
        if is_model(path) {
            return Err(SceneError::Asset {
                path: path.to_path_buf(),
                message: "a 3D model is no scene file: use it as the 'instance' of a node, \
                          or call `load_gltf`"
                    .into(),
            });
        }
        let text = crate::fs::read_to_string(path).map_err(|source| SceneError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut scene = Self::parse(&text, path.parent().unwrap_or(Path::new(".")))?;
        scene.base_dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        // Whoever loads the file shares its meshes and materials.
        scene.root.origin = SceneOrigin::file(path);
        Ok(scene)
    }

    /// Parses scene text. Relative paths in it resolve against `base_dir`.
    ///
    /// Keep the scene and instance it often: its instances share their meshes and
    /// materials, while the same text, parsed again, makes new ones.
    pub fn parse(text: &str, base_dir: impl Into<PathBuf>) -> Result<Self, SceneError> {
        /// What a newer format has cannot be known, but this stays.
        #[derive(Default, Deserialize)]
        #[serde(default, rename = "NodeDesc")]
        struct OnlyFormat {
            format: Option<u32>,
        }
        let base_dir = base_dir.into();
        let mut root = match ron_options().from_str::<NodeDesc>(text) {
            Ok(root) => root,
            Err(e) => {
                let only: OnlyFormat = ron_options().from_str(text).unwrap_or_default();
                check_format(only.format, &base_dir)?;
                return Err(SceneError::Parse {
                    path: base_dir,
                    message: e.to_string(),
                });
            }
        };
        check_format(root.format, &base_dir)?;
        root.origin = SceneOrigin::new();
        Ok(Self { root, base_dir })
    }

    /// Serializes to pretty RON. An error if nodes or `Tree` items are nested
    /// too deeply for the file to be read again (about 30 levels).
    ///
    /// The root gets the version of the format that the scene needs, unless it
    /// has a higher one (see [`NodeDesc::format`]).
    pub fn to_ron(&self) -> Result<String, SceneError> {
        let needed = self.root.needed_format();
        let mut root = std::borrow::Cow::Borrowed(&self.root);
        if needed > root.format {
            root.to_mut().format = needed;
        }
        let pretty = ron::ser::PrettyConfig::new()
            .indentor("    ")
            .struct_names(false)
            .compact_arrays(true);
        let text = ron_options()
            .to_string_pretty(&*root, pretty)
            .map_err(|e| SceneError::Serialize(e.to_string()))?;
        // Reading hits RON's recursion limit long before writing does. Raising
        // it could overflow the stack instead, so a deep scene is tried here.
        if nesting(&text) > 40
            && let Err(e) = ron_options().from_str::<NodeDesc>(&text)
            && e.code == ron::Error::ExceededRecursionLimit
        {
            return Err(SceneError::Serialize(
                "nodes or tree items are nested too deeply to be loaded again".into(),
            ));
        }
        Ok(text)
    }

    /// Writes the scene to `path`.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), SceneError> {
        let path = path.as_ref();
        crate::fs::write(path, self.to_ron()? + "\n").map_err(|source| SceneError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Every file this scene reads: instanced scenes (recursively) and assets.
    /// Useful for hot reloading with [`crate::FileWatcher`].
    pub fn dependencies(&self) -> Vec<PathBuf> {
        fn walk(
            d: &NodeDesc,
            base: &Path,
            out: &mut Vec<PathBuf>,
            scenes: &mut Vec<PathBuf>,
            depth: usize,
        ) {
            let mut add = |p: &Option<String>| {
                if let Some(p) = p {
                    out.push(base.join(p));
                }
            };
            add(&d.texture);
            add(&d.normal_map);
            add(&d.font);
            add(&d.title_font);
            let mut items: Vec<&TreeItemDesc> = d.tree_items.iter().collect();
            items.extend(&d.tree_root_item);
            while let Some(item) = items.pop() {
                item.cells.values().for_each(|c| add(&c.icon));
                items.extend(&item.children);
            }
            add(&d.stream);
            let tiles = d.tile_set.as_ref().map(|t| t.texture.clone());
            add(&tiles.filter(|t| !t.is_empty()));
            add(&d.material.as_ref().and_then(|m| m.shader.clone()));
            add(&d.theme);
            for value in d.properties.values() {
                textures_in(value, &mut |file| out.push(base.join(file)));
            }
            for desc in d.resources.values() {
                textures_in_resource(desc, &mut |file| out.push(base.join(file)));
            }
            if let Some(inst) = &d.instance {
                let path = base.join(inst);
                // Each file once, whatever way leads to it.
                let file = crate::fs::normalize(&path);
                if !scenes.contains(&file) {
                    scenes.push(file);
                    if is_model(&path) {
                        #[cfg(feature = "gltf")]
                        out.extend(crate::gltf::file_dependencies(&path));
                    } else if depth < MAX_INSTANCE_DEPTH
                        && let Ok(sub) = PackedScene::load(&path)
                    {
                        walk(&sub.root, &sub.base_dir, out, scenes, depth + 1);
                    }
                    out.push(path);
                }
            }
            for c in &d.children {
                walk(c, base, out, scenes, depth);
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &self.base_dir, &mut out, &mut Vec::new(), 0);
        out.sort();
        out.dedup();
        out
    }

    /// Builds a [`Node`] tree ready for `SceneTree::add_child`, loading assets and creating scripts.
    pub fn instantiate(&self, tree: &mut SceneTree) -> Result<Node, SceneError> {
        let mut state = Building {
            file: FileState::new(&self.root),
            ..Building::default()
        };
        let node = build(&self.root, &self.root, tree, &self.base_dir, &mut state)?;
        check_tracks(&self.root, &node, &mut state)?;
        Ok(node)
    }

    /// Like [`Self::instantiate`], but builds what it can and returns the
    /// problems beside it, for tools that show unfinished scenes. A node whose
    /// type is unknown or whose files are missing keeps its name, transform and
    /// children (as a `Node2D` if nothing else is possible, or as a `Node3D` if
    /// it has `properties`).
    pub fn instantiate_lenient(&self, tree: &mut SceneTree) -> (Node, Vec<SceneProblem>) {
        let mut state = Building {
            problems: Some(Vec::new()),
            file: FileState::new(&self.root),
            ..Building::default()
        };
        let node = build(&self.root, &self.root, tree, &self.base_dir, &mut state)
            .expect("problems are noted, not returned");
        check_tracks(&self.root, &node, &mut state).expect("problems are noted, not returned");
        (node, state.problems.unwrap_or_default())
    }

    /// Captures the live subtree at `id` as a scene. Asset paths are written relative to `base_dir`.
    pub fn pack(tree: &SceneTree, id: NodeId, base_dir: impl Into<PathBuf>) -> Option<Self> {
        let base_dir = base_dir.into();
        let mut nodes = Vec::new();
        collect(tree, id, &mut nodes);
        let writer = Writer::new(tree, &nodes, &base_dir);
        let mut root = describe(tree, id, id, &base_dir, &writer)?;
        root.resources = writer.resources();
        root.format = root.needed_format();
        root.origin = SceneOrigin::new();
        Some(Self { root, base_dir })
    }
}

impl SceneTree {
    /// Loads a theme file (see [`ThemeDesc`]). Loading the same file again
    /// reads it again and updates the theme in place, so nodes using it change.
    pub fn load_theme(&mut self, path: impl AsRef<Path>) -> Result<crate::ThemeId, SceneError> {
        let path = path.as_ref();
        let text = crate::fs::read_to_string(path).map_err(|e| SceneError::Asset {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        let desc: ThemeDesc = ron_options()
            .from_str(&text)
            .map_err(|e| SceneError::Parse {
                path: path.to_path_buf(),
                message: e.to_string(),
            })?;
        let base = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let theme = desc.to_theme(self, &base, &path.to_string_lossy())?;
        Ok(self.themes.set_file_theme(path, theme))
    }

    /// Loads a scene file and adds it under `parent`.
    pub fn load_scene(
        &mut self,
        parent: NodeId,
        path: impl AsRef<Path>,
    ) -> Result<NodeId, SceneError> {
        let scene = PackedScene::load(path)?;
        self.instantiate_scene(parent, &scene)
    }

    /// Instances a scene under `parent` (it can be instanced many times).
    pub fn instantiate_scene(
        &mut self,
        parent: NodeId,
        scene: &PackedScene,
    ) -> Result<NodeId, SceneError> {
        let node = scene.instantiate(self)?;
        Ok(self.add_child(parent, node))
    }
}

// ---------------------------------------------------------------------------
// File -> Node
// ---------------------------------------------------------------------------

/// What went wrong with one node of a scene
/// (see [`PackedScene::instantiate_lenient`]).
#[derive(Debug)]
pub struct SceneProblem {
    /// Child indexes leading from the scene's root to the node, in the scene
    /// file. For a node inside an instanced scene, those of the instance.
    pub path: Vec<usize>,
    pub error: SceneError,
}

/// The state of building one scene.
#[derive(Default)]
pub(crate) struct Building {
    /// The instanced files being built, to notice a scene inside itself.
    files: Vec<PathBuf>,
    /// Problems so far. `None`: the first one ends the building.
    problems: Option<Vec<SceneProblem>>,
    /// Child indexes of the node being built.
    path: Vec<usize>,
    /// The file that the node being built is in.
    pub(crate) file: FileState,
    /// Whether an animation has a track that only a 3D node can have.
    has_3d_tracks: bool,
    /// The paths of nodes that stand in for others, as in [`SceneProblem`].
    stand_ins: Vec<Vec<usize>>,
    /// 3D models already loaded during this instantiate, by normalized path.
    #[cfg(feature = "gltf")]
    models: HashMap<PathBuf, crate::Gltf>,
}

impl Building {
    /// Notes the problem, or returns it if problems are not accepted.
    pub(crate) fn report(&mut self, error: SceneError) -> Result<(), SceneError> {
        let Some(problems) = &mut self.problems else {
            return Err(error);
        };
        problems.push(SceneProblem {
            path: self.path.clone(),
            error,
        });
        Ok(())
    }
}

/// `root` is that of the file that `desc` is in.
fn build(
    desc: &NodeDesc,
    root: &NodeDesc,
    tree: &mut SceneTree,
    base: &Path,
    state: &mut Building,
) -> Result<Node, SceneError> {
    let name = if desc.name.is_empty() {
        "Node"
    } else {
        &desc.name
    };
    // Whether it is in place of one that cannot be built.
    let mut is_stand_in = false;
    let mut node = match &desc.instance {
        Some(file) => match instance(base.join(file), tree, state) {
            Ok(mut inner) => {
                if !desc.name.is_empty() {
                    inner.name = desc.name.clone();
                }
                inner
            }
            Err(e) => {
                state.report(e)?;
                is_stand_in = true;
                Node::new(name, stand_in(desc))
            }
        },
        None => own_node(name, desc, tree, base, state, &mut is_stand_in)?,
    };
    if is_stand_in {
        state.stand_ins.push(state.path.clone());
    }
    let is_3d = node.kind.has_properties_3d();
    if is_3d || !desc.properties.is_empty() {
        apply_properties(desc, root, &mut node, tree, base, state, is_stand_in)?;
    }
    if !desc.resources.is_empty() {
        check_resources(desc, state)?;
    }

    if let Some(p) = desc.position {
        node.transform.position = v2(p);
    }
    if let Some(r) = desc.rotation_degrees {
        node.transform.rotation = r.to_radians();
    }
    if let Some(s) = desc.scale {
        node.transform.scale = v2(s);
    }
    if let Some(z) = desc.z_index {
        node.z_index = z;
    }
    if let Some(v) = desc.visible {
        node.visible = v;
    }
    if let Some(m) = &desc.material {
        let mut material = crate::Material::canvas_item(
            m.blend_mode.unwrap_or_default(),
            m.light_mode.unwrap_or_default(),
        );
        if let Some(file) = &m.shader {
            let path = base.join(file);
            match tree.materials.load_shader(&path) {
                Ok(id) => material.shader = Some(id),
                Err(message) => state.report(SceneError::Asset { path, message })?,
            }
        }
        for (k, v) in &m.params {
            let mut value = [0.0; 4];
            for (slot, x) in value.iter_mut().zip(v) {
                *slot = *x;
            }
            material.params.insert(k.clone(), value);
        }
        node.material = tree.materials.add(material);
    }
    if let Some(u) = desc.use_parent_material {
        node.use_parent_material = u;
    }
    if let Some(file) = &desc.theme {
        match tree.load_theme(base.join(file)) {
            Ok(id) => node = node.with_theme(id),
            Err(e) => state.report(e)?,
        }
    }
    if let Some(v) = &desc.theme_type_variation {
        node = node.with_theme_type_variation(v);
    }
    for (name, item) in &desc.theme_overrides {
        match item.to_value(name, &desc.name) {
            Ok(value) => node = node.with_theme_override(name, value),
            Err(e) => state.report(e)?,
        }
    }
    if let Some(a) = desc.anchor.filter(|_| !is_3d) {
        node.anchor = Some(v2(a));
    }
    node.groups.extend(desc.groups.iter().cloned());
    for (k, v) in &desc.meta {
        node.meta.insert(k.clone(), v.into());
    }
    if let Some(script) = &desc.script {
        match tree.scripts.create(script) {
            Some(s) => node.script = Some(s),
            None => state.report(SceneError::UnknownScript {
                node: name.to_owned(),
                script: script.clone(),
            })?,
        }
    }
    for c in &desc.connections {
        node.connections
            .push((c.from.clone(), c.signal.clone(), c.method.clone()));
    }
    // Problems inside an instance are reported as the instance's.
    let inside = !state.files.is_empty();
    for (i, child) in desc.children.iter().enumerate() {
        if !inside {
            state.path.push(i);
        }
        state.file.place.push(i);
        node.children.push(build(child, root, tree, base, state)?);
        state.file.place.pop();
        if !inside {
            state.path.pop();
        }
    }
    Ok(node)
}

/// What a node becomes when nothing else is possible.
fn stand_in(desc: &NodeDesc) -> NodeKind {
    match desc.properties.is_empty() {
        true => NodeKind::Node2D,
        false => NodeKind::Node3D,
    }
}

/// A node of the type that `desc` names, with nothing but its kind.
///
/// This is not in [`build`] because what is there takes room on the stack for
/// each scene inside of a scene.
fn own_node(
    name: &str,
    desc: &NodeDesc,
    tree: &mut SceneTree,
    base: &Path,
    state: &mut Building,
    is_stand_in: &mut bool,
) -> Result<Node, SceneError> {
    let e = match kind(desc, tree, base) {
        Ok(kind) => {
            state.has_3d_tracks |= tracks_in_3d(&kind).next().is_some();
            return Ok(Node::new(name, kind));
        }
        Err(e) => e,
    };
    state.report(match e {
        SceneError::UnknownType { type_name, .. } if state.file.has_format => SceneError::Parse {
            path: PathBuf::from(name),
            message: format!("unknown type '{type_name}'{NEWER}"),
        },
        e => e,
    })?;
    let kind = kind(&without_files(desc), tree, base);
    *is_stand_in = kind.is_err();
    Ok(Node::new(name, kind.unwrap_or_else(|_| stand_in(desc))))
}

/// What else can be wrong if a file with a `format` has something unknown.
pub(crate) const NEWER: &str = ", or the scene was made with a newer RGE";

/// Gives a 3D node its `properties`, and says what is wrong with them.
fn apply_properties(
    desc: &NodeDesc,
    root: &NodeDesc,
    node: &mut Node,
    tree: &mut SceneTree,
    base: &Path,
    state: &mut Building,
    is_stand_in: bool,
) -> Result<(), SceneError> {
    let type_name = node.kind.class_name();
    let bad = |message: String| SceneError::Parse {
        path: PathBuf::from(&desc.name),
        message,
    };
    if !node.kind.has_properties_3d() {
        return state.report(bad(format!(
            "'properties' are for 3D nodes, and this is a {type_name}: write its fields without \
             them"
        )));
    }
    let has = |name: &str| desc.properties.contains_key(name);
    if has("quaternion") && has("rotation_degrees") {
        state.report(bad(
            "it has both 'quaternion' and 'rotation_degrees': one of them is enough".to_owned(),
        ))?;
    }
    for (name, value) in &desc.properties {
        let property = node_type_3d(type_name).and_then(|t| t.property(name));
        let mut value = Variant::from(value);
        if let Some(property) = property.filter(|p| p.in_files) {
            let mut reader = Reader {
                tree,
                base,
                resources: &root.resources,
                state,
                node: &desc.name,
            };
            match reader.value(property, &desc.properties[name])? {
                Some(read) => value = read,
                None => continue,
            }
        }
        let Err(mut message) = set_from_file(node, name, &value) else {
            continue;
        };
        if state.file.has_format && property.is_none() {
            message.push_str(NEWER);
        }
        // Of what is only a stand-in, the properties are not known.
        if !is_stand_in {
            state.report(bad(message))?;
        }
    }
    let of_2d = [
        ("position", desc.position.is_some()),
        ("rotation_degrees", desc.rotation_degrees.is_some()),
        ("scale", desc.scale.is_some()),
        ("anchor", desc.anchor.is_some()),
    ];
    for (field, _) in of_2d.into_iter().filter(|(_, is_set)| *is_set) {
        let instead = match field {
            _ if !node.kind.is_3d() => "it has no place".to_owned(),
            "anchor" => "a 3D node has none".to_owned(),
            _ => format!("write it into its 'properties': {{\"{field}\": ...}}"),
        };
        state.report(bad(format!(
            "a {type_name} cannot use '{field}': {instead}"
        )))?;
    }
    Ok(())
}

/// Says what is wrong with the `resources` of a node. Those that nobody uses are
/// not looked into.
fn check_resources(desc: &NodeDesc, state: &mut Building) -> Result<(), SceneError> {
    let bad = |message: String| SceneError::Parse {
        path: PathBuf::from(&desc.name),
        message,
    };
    if !state.file.place.is_empty() {
        let message = "'resources' belong into the root of the file: \"#name\" finds them there";
        return state.report(bad(message.to_owned()));
    }
    for name in desc.resources.keys() {
        if let Err(e) = check_name(name) {
            state.report(bad(e))?;
        }
    }
    Ok(())
}

/// Calls `found` with the path of each picture that a mesh or material names.
fn textures_in_resource(desc: &ResourceDesc, found: &mut impl FnMut(&str)) {
    let resource_type = match desc.get("type") {
        Some(PropertyValue::Str(name)) => resource_type_3d(name),
        _ => None,
    };
    for (name, value) in desc {
        let property = resource_type.and_then(|t| t.property(name));
        match (property.map(|p| p.kind), value) {
            (Some(Property3DKind::Texture), PropertyValue::Str(file)) => found(file),
            _ => textures_in(value, found),
        }
    }
}

/// The same for the value of a property.
fn textures_in(value: &PropertyValue, found: &mut impl FnMut(&str)) {
    if let PropertyValue::Map(desc) = value {
        textures_in_resource(desc, found);
    }
}

/// The tracks of a node with animations that only a 3D node can have.
fn tracks_in_3d(kind: &NodeKind) -> impl Iterator<Item = (&crate::Track, crate::TweenProperty)> {
    let animations = match kind {
        NodeKind::AnimationPlayer(p) => Some(&p.animations),
        NodeKind::AnimationTree(t) => Some(&t.animations),
        _ => None,
    };
    let animations = animations.into_iter().flat_map(|a| a.values());
    let tracks = animations.flat_map(|a| &a.tracks);
    tracks.filter_map(|t| match t.kind {
        crate::TrackKind::Value { property, .. } => {
            matches!(property, crate::TweenProperty::In3D(_)).then_some((t, property))
        }
        _ => None,
    })
}

/// Says which tracks lead to a node that does not have what they animate. When
/// a track is read, its node is not known yet. One that is not in the scene is
/// for the game to know.
fn check_tracks(desc: &NodeDesc, root: &Node, state: &mut Building) -> Result<(), SceneError> {
    if !state.has_3d_tracks {
        return Ok(());
    }
    /// A node with its parent and its first child, as places in the list.
    struct Listed<'a> {
        node: &'a Node,
        parent: Option<usize>,
        children: usize,
    }
    let listed = |node, parent| Listed {
        node,
        parent,
        children: 0,
    };
    // One level after the other, so that children follow each other.
    let mut all = vec![listed(root, None)];
    let mut i = 0;
    while i < all.len() {
        all[i].children = all.len();
        let node = all[i].node;
        all.extend(node.children.iter().map(|c| listed(c, Some(i))));
        i += 1;
    }
    let find = |from: usize, path: &str| {
        let mut at = from;
        for part in path.split('/') {
            let children = &all[at].node.children;
            at = match part {
                "" | "." => at,
                ".." => all[at].parent?,
                name => all[at].children + children.iter().position(|c| c.name == name)?,
            };
        }
        (!path.starts_with('/')).then_some(at)
    };
    // Where a node is in the file; for one inside an instance, that of the
    // instance.
    let place = |i: usize| {
        let parents = std::iter::successors(Some(i), |&i| all[i].parent);
        let mut way: Vec<usize> = parents.collect();
        let mut at = way.pop();
        let (mut desc, mut path) = (desc, Vec::new());
        while let (Some(parent), Some(child)) = (at, way.pop()) {
            // Those of the instance come first.
            let inner = all[parent].node.children.len() - desc.children.len();
            let Some(i) = (child - all[parent].children).checked_sub(inner) else {
                break;
            };
            path.push(i);
            desc = &desc.children[i];
            at = Some(child);
        }
        path
    };
    for (i, listed) in all.iter().enumerate() {
        let root = match &listed.node.kind {
            NodeKind::AnimationPlayer(p) => &p.root_node,
            NodeKind::AnimationTree(t) => &t.root_node,
            _ => continue,
        };
        let Some(root) = find(i, root) else { continue };
        for (track, property) in tracks_in_3d(&listed.node.kind) {
            let crate::TweenProperty::In3D(path) = property else {
                continue;
            };
            let Some(target) = find(root, &track.node_path) else {
                continue;
            };
            let kind = &all[target].node.kind;
            let Err(e) = path.of(kind) else { continue };
            // Of what is only a stand-in, the properties are not known.
            if state.stand_ins.contains(&place(target)) {
                continue;
            }
            let instead = match kind.has_properties_3d() {
                true => String::new(),
                false => format!(" to animate (use {ANIMATED_2D})"),
            };
            state.path = place(i);
            state.report(SceneError::Parse {
                path: PathBuf::from(&listed.node.name),
                message: format!("track '{}:{path}': {e}{instead}", track.node_path),
            })?;
        }
    }
    Ok(())
}

/// Scenes inside of scenes go no deeper than this.
const MAX_INSTANCE_DEPTH: usize = 48;

/// Whether the name of a file is that of a 3D model, which a node can have as
/// its `instance` too.
#[doc(hidden)]
pub fn is_model(path: &Path) -> bool {
    let ending = path.extension().and_then(|e| e.to_str());
    ending.is_some_and(|e| e.eq_ignore_ascii_case("glb") || e.eq_ignore_ascii_case("gltf"))
}

/// The nodes of a 3D model.
fn model(
    path: PathBuf,
    normalized: PathBuf,
    tree: &mut SceneTree,
    state: &mut Building,
) -> Result<Node, SceneError> {
    #[cfg(feature = "gltf")]
    {
        if let Some(loaded) = state.models.get(&normalized) {
            return Ok(loaded.instantiate(tree));
        }
        let loaded = tree
            .load_gltf_cached(&path, &normalized)
            .map_err(|e| SceneError::Asset {
                path: e.path,
                message: e.message,
            })?;
        let node = loaded.instantiate(tree);
        state.models.insert(normalized, loaded);
        Ok(node)
    }
    #[cfg(not(feature = "gltf"))]
    {
        let _ = (normalized, tree, state);
        Err(SceneError::Asset {
            path,
            message: "3D models need the feature `gltf` of rge_core".into(),
        })
    }
}

/// Builds the root of an instanced scene file.
fn instance(path: PathBuf, tree: &mut SceneTree, state: &mut Building) -> Result<Node, SceneError> {
    // `../b/b.ron` and `../a/a.ron` make the path longer each time around, and
    // links can hide that a file is the same.
    let file = crate::fs::normalize(&path);
    if state.files.contains(&file) || state.files.len() >= MAX_INSTANCE_DEPTH {
        return Err(SceneError::Recursive(path));
    }
    if is_model(&path) {
        return model(path, file, tree, state);
    }
    let sub = PackedScene::load(&path)?;
    state.files.push(file);
    let file = std::mem::replace(&mut state.file, FileState::new(&sub.root));
    let inner = build(&sub.root, &sub.root, tree, &sub.base_dir, state);
    state.file = file;
    state.files.pop();
    inner
}

/// The node alone, reading no textures, fonts or sounds.
fn without_files(desc: &NodeDesc) -> NodeDesc {
    fn no_icons(item: &mut TreeItemDesc) {
        item.cells.values_mut().for_each(|c| c.icon = None);
        item.children.iter_mut().for_each(no_icons);
    }
    let mut desc = NodeDesc {
        children: Vec::new(),
        texture: None,
        normal_map: None,
        font: None,
        title_font: None,
        stream: None,
        ..desc.clone()
    };
    desc.tree_items.iter_mut().for_each(no_icons);
    if let Some(item) = &mut desc.tree_root_item {
        no_icons(item);
    }
    desc
}

fn parse_visibility(node: &str, v: Option<&str>) -> Result<crate::TouchVisibility, SceneError> {
    match v {
        None | Some("always") => Ok(crate::TouchVisibility::Always),
        Some("touchscreen_only") => Ok(crate::TouchVisibility::TouchscreenOnly),
        Some(other) => Err(SceneError::Parse {
            path: PathBuf::from(node),
            message: format!(
                "visibility_mode must be \"always\" or \"touchscreen_only\", not \"{other}\""
            ),
        }),
    }
}

fn visibility_name(v: crate::TouchVisibility) -> Option<String> {
    match v {
        crate::TouchVisibility::Always => None,
        crate::TouchVisibility::TouchscreenOnly => Some("touchscreen_only".into()),
    }
}

fn kind(d: &NodeDesc, tree: &mut SceneTree, base: &Path) -> Result<NodeKind, SceneError> {
    let node = d.name.as_str();
    let color = |c: &Option<ColorValue>, default: Color| {
        c.as_ref().map_or(Ok(default), |c| c.to_color(node))
    };
    let bad = |message: &str| SceneError::Parse {
        path: PathBuf::from(node),
        message: message.to_owned(),
    };
    let need_shape = || -> Result<Shape2D, SceneError> {
        let s = d.shape.as_ref().ok_or(SceneError::MissingField {
            node: node.to_owned(),
            field: "shape",
        })?;
        Ok(match s {
            ShapeDesc::Circle { radius } => Shape2D::Circle { radius: *radius },
            ShapeDesc::Rect { size } => Shape2D::Rect { size: v2(*size) },
            ShapeDesc::Convex { points } => {
                let pts: Vec<Vec2> = points.iter().map(|p| v2(*p)).collect();
                Shape2D::convex(&pts).ok_or_else(|| SceneError::Parse {
                    path: PathBuf::from(node),
                    message: "Convex shapes need 3 to 8 points forming a convex outline \
                              (use a CollisionPolygon2D child for other outlines)"
                        .to_owned(),
                })?
            }
        })
    };
    let optional_shape = || match d.shape {
        None => Ok(Shape2D::EMPTY),
        Some(_) => need_shape(),
    };
    let points = || -> Vec<Vec2> { d.points.iter().map(|p| v2(*p)).collect() };
    let mut texture = |path: &Option<String>| -> Result<Option<TextureId>, SceneError> {
        let Some(p) = path else { return Ok(None) };
        let full = base.join(p);
        load_texture(tree, &full, d.pixelated.unwrap_or(true)).map(Some)
    };

    let type_name = d.type_name.as_deref().unwrap_or("Node2D");
    Ok(match type_name {
        "Node" => NodeKind::Node,
        "Node2D" => NodeKind::Node2D,
        // Their settings are in `properties`.
        "Node3D" => NodeKind::Node3D,
        "Camera3D" => NodeKind::Camera3D(crate::Camera3D::default()),
        "MeshInstance3D" => NodeKind::MeshInstance3D(crate::MeshInstance3D::default()),
        "DirectionalLight3D" => NodeKind::DirectionalLight3D(crate::DirectionalLight3D::default()),
        "OmniLight3D" => NodeKind::OmniLight3D(crate::OmniLight3D::default()),
        "SpotLight3D" => NodeKind::SpotLight3D(crate::SpotLight3D::default()),
        "StaticBody3D" => NodeKind::StaticBody3D(Box::default()),
        "RigidBody3D" => NodeKind::RigidBody3D(Box::default()),
        "CharacterBody3D" => NodeKind::CharacterBody3D(Box::default()),
        "WorldEnvironment" => NodeKind::WorldEnvironment(Box::default()),
        "Sprite2D" => {
            let tex = texture(&d.texture)?.unwrap_or(TextureId::WHITE);
            if let Some(normal) = texture(&d.normal_map)? {
                tree.textures.set_normal_map(tex, Some(normal));
            }
            let size = d
                .size
                .map(v2)
                .or_else(|| {
                    tree.textures
                        .size(tex)
                        .map(|(w, h)| Vec2::new(w as f32, h as f32))
                })
                .unwrap_or(Vec2::splat(32.0));
            NodeKind::Sprite2D {
                texture: tex,
                size,
                modulate: color(&d.color, Color::WHITE)?,
                centered: d.centered.unwrap_or(true),
                uv_rect: d
                    .uv_rect
                    .map_or([0.0, 0.0, 1.0, 1.0], |(a, b, c, e)| [a, b, c, e]),
            }
        }
        "AnimatedSprite2D" => {
            let tex = texture(&d.texture)?.unwrap_or(TextureId::WHITE);
            if let Some(normal) = texture(&d.normal_map)? {
                tree.textures.set_normal_map(tex, Some(normal));
            }
            let (h, v) = (d.hframes.unwrap_or(1), d.vframes.unwrap_or(1));
            let size = d.size.map(v2).unwrap_or_else(|| {
                tree.textures
                    .size(tex)
                    .map_or(Vec2::splat(32.0), |(w, hh)| {
                        Vec2::new(w as f32 / h as f32, hh as f32 / v as f32)
                    })
            });
            let first = d
                .animations
                .first()
                .map(|a| a.name.clone())
                .unwrap_or_default();
            NodeKind::AnimatedSprite2D(Box::new(AnimatedSprite {
                texture: tex,
                size,
                modulate: color(&d.color, Color::WHITE)?,
                centered: d.centered.unwrap_or(true),
                flip_h: d.flip_h.unwrap_or(false),
                hframes: h,
                vframes: v,
                animations: d
                    .animations
                    .iter()
                    .map(|a| {
                        (
                            a.name.clone(),
                            crate::SpriteAnimation {
                                frames: a.frames.clone(),
                                fps: a.fps,
                                looping: a.looping,
                            },
                        )
                    })
                    .collect(),
                playing: !first.is_empty(),
                animation: first,
                frame: 0,
                elapsed: 0.0,
            }))
        }
        "ColorRect" => NodeKind::ColorRect {
            size: d.size.map(v2).unwrap_or(Vec2::splat(32.0)),
            color: color(&d.color, Color::WHITE)?,
        },
        "Circle2D" => NodeKind::Circle2D {
            radius: d.radius.unwrap_or(16.0),
            color: color(&d.color, Color::WHITE)?,
        },
        "Label" => NodeKind::Label {
            text: d.text.clone().unwrap_or_default(),
            font: load_font(tree, base, &d.font, d.msdf)?,
            font_size: d.font_size.unwrap_or(16.0),
            color: color(&d.color, Color::WHITE)?,
            align: parse_align(d.align.as_deref()),
        },
        "RichTextLabel" => {
            let mut l =
                crate::RichTextLabel::new("", d.size.map(v2).unwrap_or(Vec2::new(300.0, 100.0)));
            // Godot's default: BBCode off.
            l.bbcode_enabled = d.bbcode_enabled.unwrap_or(false);
            l.set_text(d.text.as_deref().unwrap_or(""));
            l.fit_content = d.fit_content.unwrap_or(false);
            l.autowrap = d.autowrap.unwrap_or(true);
            l.font = load_font(tree, base, &d.font, d.msdf)?;
            l.font_size = d.font_size.unwrap_or(16.0);
            l.default_color = color(&d.color, Color::WHITE)?;
            l.horizontal_alignment = parse_align(d.align.as_deref());
            l.line_separation = d.line_separation.unwrap_or(0.0);
            l.set_visible_characters(d.visible_characters.unwrap_or(-1));
            NodeKind::RichTextLabel(Box::new(l))
        }
        "Button" | "CheckBox" | "CheckButton" => {
            let size = d.size.map(v2).unwrap_or(Vec2::new(120.0, 40.0));
            let style = match type_name {
                "CheckBox" => crate::ButtonStyle::CheckBox,
                "CheckButton" => crate::ButtonStyle::CheckButton,
                _ => crate::ButtonStyle::Normal,
            };
            let mut proto = Node::button(node, "", size).with_style(style);
            if let Some(g) = &d.button_group {
                proto = proto.with_button_group(g.clone());
            }
            let Node {
                kind: NodeKind::Button(mut b),
                ..
            } = proto
            else {
                unreachable!("Node::button builds a Button")
            };
            b.text = d.text.clone().unwrap_or_default();
            b.font = load_font(tree, base, &d.font, d.msdf)?;
            b.font_size = d.font_size.unwrap_or(b.font_size);
            b.color = color(&d.color, b.color)?;
            b.text_color = color(&d.text_color, b.text_color)?;
            b.hover_color = color(&d.hover_color, b.hover_color)?;
            b.pressed_color = color(&d.pressed_color, b.pressed_color)?;
            b.disabled = d.disabled.unwrap_or(false);
            b.toggle_mode = d.toggle_mode.unwrap_or(b.toggle_mode);
            b.button_pressed = d.button_pressed.unwrap_or(false);
            NodeKind::Button(b)
        }
        "VBoxContainer" | "HBoxContainer" | "MarginContainer" | "CenterContainer"
        | "PanelContainer" | "ScrollContainer" | "TabContainer" => {
            use crate::ContainerKind as K;
            let k = match type_name {
                "TabContainer" => K::Tabs,
                "VBoxContainer" => K::VBox,
                "HBoxContainer" => K::HBox,
                "MarginContainer" => K::Margin,
                "CenterContainer" => K::Center,
                "ScrollContainer" => K::Scroll,
                _ => K::Panel,
            };
            let mut c = crate::Container::new(k);
            if k == K::Panel {
                c.margins = [16.0; 4];
            }
            if let Some((l, t, r, b)) = d.margins {
                c.margins = [l, t, r, b];
            }
            c.separation = d.separation.unwrap_or(c.separation);
            c.alignment = match d.alignment.as_deref() {
                None | Some("begin") => crate::BoxAlignment::Begin,
                Some("center") => crate::BoxAlignment::Center,
                Some("end") => crate::BoxAlignment::End,
                Some(other) => {
                    return Err(SceneError::Parse {
                        path: PathBuf::from(node),
                        message: format!(
                            "alignment must be \"begin\", \"center\" or \"end\", not \"{other}\""
                        ),
                    });
                }
            };
            c.min_size = d.size.map(v2).unwrap_or(Vec2::ZERO);
            c.pivot = d.pivot.map(v2).unwrap_or(Vec2::ZERO);
            if let Some(col) = &d.color {
                c.color = Some(col.to_color(node)?);
            }
            c.horizontal_scroll_mode = d.horizontal_scroll_mode.unwrap_or_default();
            c.vertical_scroll_mode = d.vertical_scroll_mode.unwrap_or_default();
            c.follow_focus = d.follow_focus.unwrap_or(false);
            c.scroll_deadzone = d.scroll_deadzone.unwrap_or(0.0);
            c.current_tab = d.current_tab.unwrap_or(-1);
            c.tabs_visible = d.tabs_visible.unwrap_or(true);
            c.tab_titles = d.tab_titles.clone();
            c.tab_font = load_font(tree, base, &d.font, d.msdf)?;
            c.tab_font_size = d.font_size.unwrap_or(c.tab_font_size);
            NodeKind::Container(Box::new(c))
        }
        "HSlider" => {
            let min = d.min_value.unwrap_or(0.0);
            let max = d.max_value.unwrap_or(100.0);
            let width = d.size.map_or(200.0, |s| s.0);
            let mut s = crate::Slider::new(min, max, min, width);
            if let Some((w, h)) = d.size {
                s.size = Vec2::new(w, h);
            }
            s.step = d.step.unwrap_or(1.0);
            s.value = s.snap(d.value.unwrap_or(min));
            s.fill_color = color(&d.color, s.fill_color)?;
            NodeKind::Slider(Box::new(s))
        }
        "PinJoint2D" | "DampedSpringJoint2D" | "GrooveJoint2D" => {
            let kind = match type_name {
                "PinJoint2D" => crate::JointKind::Pin {
                    softness: d.softness.unwrap_or(0.0),
                    angular_limit_enabled: d.angular_limit_enabled.unwrap_or(false),
                    angular_limit_lower: d.angular_limit_lower.unwrap_or(0.0),
                    angular_limit_upper: d.angular_limit_upper.unwrap_or(0.0),
                    motor_enabled: d.motor_enabled.unwrap_or(false),
                    motor_target_velocity: d.motor_target_velocity.unwrap_or(0.0),
                },
                "DampedSpringJoint2D" => crate::JointKind::DampedSpring {
                    length: d.length.unwrap_or(50.0),
                    rest_length: d.rest_length.unwrap_or(0.0),
                    stiffness: d.stiffness.unwrap_or(20.0),
                    damping: d.damping.map_or(1.0, NumOrRange::one),
                },
                _ => crate::JointKind::Groove {
                    length: d.length.unwrap_or(50.0),
                    initial_offset: d.initial_offset.unwrap_or(25.0),
                },
            };
            let mut j = crate::Joint::new(
                kind,
                d.node_a.clone().unwrap_or_default(),
                d.node_b.clone().unwrap_or_default(),
            );
            j.bias = d.bias.unwrap_or(0.0);
            j.disable_collision = d.disable_collision.unwrap_or(true);
            NodeKind::Joint2D(Box::new(j))
        }
        "Path2D" => {
            let mut c = crate::Curve2D::new();
            for p in &d.curve {
                match p {
                    CurvePointDesc::Plain(x, y) => {
                        c.add_point(Vec2::new(*x, *y), Vec2::ZERO, Vec2::ZERO)
                    }
                    CurvePointDesc::Handles {
                        position,
                        in_handle,
                        out,
                    } => c.add_point(v2(*position), v2(*in_handle), v2(*out)),
                }
            }
            c.bake_interval = d.bake_interval.unwrap_or(5.0);
            NodeKind::Path2D(Box::new(c))
        }
        "PathFollow2D" => {
            let mut f = crate::PathFollow::default();
            f.set_progress(d.progress.unwrap_or(0.0));
            if let Some(r) = d.progress_ratio {
                f.set_progress_ratio(r);
            }
            f.h_offset = d.h_offset.unwrap_or(0.0);
            f.v_offset = d.v_offset.unwrap_or(0.0);
            f.rotates = d.rotates.unwrap_or(true);
            f.cubic_interp = d.cubic_interp.unwrap_or(true);
            f.looping = d.looping.unwrap_or(true);
            NodeKind::PathFollow2D(Box::new(f))
        }
        "Polygon2D" => NodeKind::Polygon2D(Box::new(crate::Polygon2D::new(
            points(),
            color(&d.color, Color::WHITE)?,
        ))),
        "Line2D" => {
            let mut l = crate::Line2D::new(
                points(),
                d.width.unwrap_or(10.0),
                color(&d.color, Color::WHITE)?,
            );
            l.closed = d.closed.unwrap_or(false);
            l.joint_mode = d.joint_mode.unwrap_or_default();
            l.begin_cap_mode = d.begin_cap_mode.unwrap_or_default();
            l.end_cap_mode = d.end_cap_mode.unwrap_or_default();
            NodeKind::Line2D(Box::new(l))
        }
        "NavigationRegion2D" => {
            // Baking has no answer to more than this.
            let sane = |v: f32| v.abs() <= 1e6;
            if !d.outlines.iter().flatten().all(|p| sane(p.0) && sane(p.1))
                || !d.agent_radius.is_none_or(sane)
            {
                return Err(bad(
                    "outlines and agent_radius must be numbers from -1000000 to 1000000",
                ));
            }
            let mut nav =
                crate::NavigationPolygon::new().with_agent_radius(d.agent_radius.unwrap_or(10.0));
            for o in &d.outlines {
                nav.add_outline(o.iter().map(|p| v2(*p)).collect());
            }
            nav.bake();
            let mut r = crate::NavigationRegion::new(nav);
            r.enabled = d.enabled.unwrap_or(true);
            r.navigation_layers = d.navigation_layers.unwrap_or(1);
            r.enter_cost = d.enter_cost.unwrap_or(0.0);
            r.travel_cost = d.travel_cost.unwrap_or(1.0);
            r.bake_on_ready = d.bake_on_ready.unwrap_or(false);
            NodeKind::NavigationRegion2D(Box::new(r))
        }
        "NavigationAgent2D" => {
            let mut a = crate::NavigationAgent::new();
            a.avoidance_enabled = d.avoidance_enabled.unwrap_or(false);
            a.radius = d.agent_radius.unwrap_or(a.radius);
            a.max_speed = d.max_speed.unwrap_or(a.max_speed);
            a.path_desired_distance = d.path_desired_distance.unwrap_or(a.path_desired_distance);
            a.target_desired_distance = d
                .target_desired_distance
                .unwrap_or(a.target_desired_distance);
            a.navigation_layers = d.navigation_layers.unwrap_or(1);
            NodeKind::NavigationAgent2D(Box::new(a))
        }
        "NavigationObstacle2D" => {
            let mut o = crate::NavigationObstacle {
                radius: d.radius.unwrap_or(0.0),
                vertices: points(),
                ..Default::default()
            };
            o.avoidance_enabled = d.avoidance_enabled.unwrap_or(true);
            o.affect_navigation_mesh = d.affect_navigation_mesh.unwrap_or(!o.vertices.is_empty());
            o.carve_navigation_mesh = d.carve_navigation_mesh.unwrap_or(false);
            NodeKind::NavigationObstacle2D(Box::new(o))
        }
        "CollisionPolygon2D" => {
            let mut c = crate::CollisionPolygon::new(points());
            c.disabled = d.disabled.unwrap_or(false);
            NodeKind::CollisionPolygon2D(Box::new(c))
        }
        "CanvasModulate" => NodeKind::CanvasModulate {
            color: color(&d.color, Color::WHITE)?,
        },
        "PointLight2D" => {
            let mut l = crate::PointLight {
                enabled: d.enabled.unwrap_or(true),
                color: color(&d.color, Color::WHITE)?,
                energy: d.energy.unwrap_or(1.0),
                texture: texture(&d.texture)?,
                texture_scale: d.texture_scale.unwrap_or(1.0),
                ..Default::default()
            };
            l.radius = d.radius.unwrap_or(l.radius);
            l.offset = d.offset.map(v2).unwrap_or(Vec2::ZERO);
            l.height = d.height.unwrap_or(0.0);
            l.shadow_enabled = d.shadow_enabled.unwrap_or(false);
            l.shadow_color = color(&d.shadow_color, Color::TRANSPARENT)?;
            l.shadow_item_cull_mask = d.shadow_item_cull_mask.unwrap_or(1);
            l.shadow_filter = d.shadow_filter.unwrap_or_default();
            l.shadow_filter_smooth = d.shadow_filter_smooth.unwrap_or(0.0);
            NodeKind::PointLight2D(Box::new(l))
        }
        "DirectionalLight2D" => NodeKind::DirectionalLight2D(Box::new(crate::DirectionalLight {
            enabled: d.enabled.unwrap_or(true),
            color: color(&d.color, Color::WHITE)?,
            energy: d.energy.unwrap_or(1.0),
            height: d.height.unwrap_or(0.0),
            max_distance: d.max_distance.unwrap_or(10000.0),
            shadow_enabled: d.shadow_enabled.unwrap_or(false),
            shadow_color: color(&d.shadow_color, Color::TRANSPARENT)?,
            shadow_item_cull_mask: d.shadow_item_cull_mask.unwrap_or(1),
            shadow_filter: d.shadow_filter.unwrap_or_default(),
            shadow_filter_smooth: d.shadow_filter_smooth.unwrap_or(0.0),
        })),
        "LightOccluder2D" => {
            let mut o = crate::LightOccluder::new(points());
            o.closed = d.closed.unwrap_or(true);
            o.cull_mode = d.cull_mode.unwrap_or_default();
            o.occluder_light_mask = d.occluder_light_mask.unwrap_or(1);
            NodeKind::LightOccluder2D(Box::new(o))
        }
        "OptionButton" => {
            let mut o = crate::OptionButton::new(
                d.items.clone(),
                d.size.map(v2).unwrap_or(Vec2::new(200.0, 36.0)),
            );
            if let Some(sel) = d.selected {
                o.selected = if (0..o.items.len() as i32).contains(&sel) {
                    sel
                } else {
                    -1
                };
            }
            o.allow_reselect = d.allow_reselect.unwrap_or(false);
            o.disabled = d.disabled.unwrap_or(false);
            o.font = load_font(tree, base, &d.font, d.msdf)?;
            o.font_size = d.font_size.unwrap_or(o.font_size);
            o.color = color(&d.color, o.color)?;
            o.text_color = color(&d.text_color, o.text_color)?;
            NodeKind::OptionButton(Box::new(o))
        }
        "ItemList" => {
            let mut l = crate::ItemList::new(
                d.items.clone(),
                d.size.map(v2).unwrap_or(Vec2::new(240.0, 160.0)),
            );
            l.select_mode = match d.select_mode {
                None | Some(SelectModeDesc::Single) => crate::SelectMode::Single,
                Some(SelectModeDesc::Multi) => crate::SelectMode::Multi,
                Some(SelectModeDesc::Toggle) => crate::SelectMode::Toggle,
                Some(SelectModeDesc::Row) => {
                    return Err(bad("select_mode of an ItemList can't be Row"));
                }
            };
            l.allow_reselect = d.allow_reselect.unwrap_or(false);
            l.max_columns = d.max_columns.unwrap_or(1);
            l.auto_height = d.auto_height.unwrap_or(false);
            l.font = load_font(tree, base, &d.font, d.msdf)?;
            l.font_size = d.font_size.unwrap_or(l.font_size);
            l.color = color(&d.color, l.color)?;
            l.text_color = color(&d.text_color, l.text_color)?;
            if let Some(sel) = d.selected
                && sel >= 0
            {
                l.select(sel as usize, true);
            }
            NodeKind::ItemList(Box::new(l))
        }
        "Tree" => {
            let mut t = crate::Tree::new(d.size.map(v2).unwrap_or(Vec2::new(240.0, 160.0)));
            t.select_mode = match d.select_mode {
                None | Some(SelectModeDesc::Single) => crate::TreeSelectMode::Single,
                Some(SelectModeDesc::Multi) => crate::TreeSelectMode::Multi,
                Some(SelectModeDesc::Row) => crate::TreeSelectMode::Row,
                Some(SelectModeDesc::Toggle) => {
                    return Err(bad("select_mode of a Tree can't be Toggle"));
                }
            };
            t.allow_reselect = d.allow_reselect.unwrap_or(t.allow_reselect);
            t.allow_rmb_select = d.allow_rmb_select.unwrap_or(t.allow_rmb_select);
            t.hide_root = d.hide_root.unwrap_or(d.tree_items.len() > 1);
            t.hide_folding = d.hide_folding.unwrap_or(t.hide_folding);
            t.enable_recursive_folding = d
                .enable_recursive_folding
                .unwrap_or(t.enable_recursive_folding);
            t.column_titles_visible = d.column_titles_visible.unwrap_or(t.column_titles_visible);
            t.scroll_horizontal_enabled = d
                .scroll_horizontal_enabled
                .unwrap_or(t.scroll_horizontal_enabled);
            t.scroll_vertical_enabled = d
                .scroll_vertical_enabled
                .unwrap_or(t.scroll_vertical_enabled);
            t.draw_guides = d.draw_guides.unwrap_or(t.draw_guides);
            t.draw_relationship_lines = d
                .draw_relationship_lines
                .unwrap_or(t.draw_relationship_lines);
            t.font = load_font(tree, base, &d.font, d.msdf)?;
            t.font_size = d.font_size.unwrap_or(t.font_size);
            t.color = color(&d.color, t.color)?;
            if d.text_color.is_some() {
                t.text_color = color(&d.text_color, t.text_color)?;
                (t.hovered_text_color, t.selected_text_color) = (t.text_color, t.text_color);
            }
            t.title_font = load_font(tree, base, &d.title_font, d.title_msdf)?;
            for (name, item) in &d.tree_style {
                use crate::ThemeValue as V;
                use crate::tree_view::StyleField;
                let value = item.to_value(name, node)?;
                let mut fields = t.style_items();
                let Some((_, field)) = fields.iter_mut().find(|(n, _)| n == name) else {
                    return Err(bad(&format!("tree_style has no \"{name}\"")));
                };
                match (field, value) {
                    (StyleField::Color(f), V::Color(c)) => **f = c,
                    (StyleField::Number(f), V::Constant(n) | V::FontSize(n)) => **f = n,
                    (StyleField::Box(f), V::StyleBox(b)) => **f = b,
                    _ => return Err(bad(&format!("wrong kind of value for \"{name}\""))),
                }
            }
            if d.tree_style.contains_key("panel") && d.color.is_none() {
                t.color = t.stylebox.bg_color;
            }
            t.set_columns(d.tree_columns.len());
            for (i, c) in d.tree_columns.iter().enumerate() {
                t.set_column_title(i, &c.title);
                if let Some(a) = &c.title_alignment {
                    t.set_column_title_alignment(i, parse_align(Some(a)));
                }
                t.set_column_expand(i, c.expand.unwrap_or(true));
                t.set_column_expand_ratio(i, c.expand_ratio.unwrap_or(1));
                t.set_column_custom_minimum_width(i, c.custom_minimum_width.unwrap_or(0.0));
                t.set_column_clip_content(i, c.clip_content.unwrap_or(false));
            }
            if !t.hide_root && d.tree_items.len() > 1 {
                return Err(bad(
                    "tree_items has several top-level items, which needs hide_root: true",
                ));
            }
            if let Some(root) = &d.tree_root_item {
                if !t.hide_root {
                    return Err(bad("tree_root_item needs hide_root: true"));
                }
                if !root.children.is_empty() {
                    return Err(bad(
                        "the children of tree_root_item go in tree_items instead",
                    ));
                }
            }
            let mut icon =
                |file: &str| load_texture(tree, &base.join(file), d.pixelated.unwrap_or(true));
            if t.hide_root && (d.tree_root_item.is_some() || !d.tree_items.is_empty()) {
                let root = t.create_item(None, None);
                let mut desc = d.tree_root_item.clone().unwrap_or_default();
                desc.children = d.tree_items.clone();
                desc.build(node, &mut t, root, &mut icon)?;
            } else if let Some(desc) = d.tree_items.first() {
                let root = t.create_item(None, None);
                desc.build(node, &mut t, root, &mut icon)?;
            }
            NodeKind::Tree(Box::new(t))
        }
        "LineEdit" => {
            let mut e = crate::LineEdit::new(d.size.map(v2).unwrap_or(Vec2::new(200.0, 36.0)));
            e.text = d.text.clone().unwrap_or_default();
            e.caret = e.text.chars().count();
            e.placeholder = d.placeholder_text.clone().unwrap_or_default();
            e.max_length = d.max_length.unwrap_or(0);
            e.secret = d.secret.unwrap_or(false);
            e.editable = d.editable.unwrap_or(true);
            e.font = load_font(tree, base, &d.font, d.msdf)?;
            e.font_size = d.font_size.unwrap_or(e.font_size);
            e.color = color(&d.color, e.color)?;
            e.text_color = color(&d.text_color, e.text_color)?;
            NodeKind::LineEdit(Box::new(e))
        }
        "TextEdit" => {
            let mut e = crate::TextEdit::new(d.size.map(v2).unwrap_or(Vec2::new(320.0, 200.0)));
            e.init_text(d.text.as_deref().unwrap_or_default());
            e.placeholder = d.placeholder_text.clone().unwrap_or_default();
            e.editable = d.editable.unwrap_or(true);
            e.wrap_mode = d.wrap_mode.unwrap_or_default();
            e.scroll_past_end_of_file = d.scroll_past_end_of_file.unwrap_or(false);
            e.highlight_current_line = d.highlight_current_line.unwrap_or(false);
            e.draw_line_numbers = d.draw_line_numbers.unwrap_or(false);
            e.tab_size = d.tab_size.unwrap_or(e.tab_size);
            e.line_spacing = d.line_spacing.unwrap_or(e.line_spacing);
            e.empty_selection_clipboard_enabled =
                d.empty_selection_clipboard_enabled.unwrap_or(true);
            e.font = load_font(tree, base, &d.font, d.msdf)?;
            e.font_size = d.font_size.unwrap_or(e.font_size);
            e.color = color(&d.color, e.color)?;
            e.text_color = color(&d.text_color, e.text_color)?;
            e.readonly_color = color(&d.readonly_color, e.readonly_color)?;
            e.placeholder_color = color(&d.placeholder_color, e.placeholder_color)?;
            e.selected_text_color = color(&d.selected_text_color, e.selected_text_color)?;
            e.caret_color = color(&d.caret_color, e.caret_color)?;
            e.selection_color = color(&d.selection_color, e.selection_color)?;
            e.current_line_color = color(&d.current_line_color, e.current_line_color)?;
            e.line_number_color = color(&d.line_number_color, e.line_number_color)?;
            NodeKind::TextEdit(Box::new(e))
        }
        "ProgressBar" => {
            let min = d.min_value.unwrap_or(0.0);
            let max = d.max_value.unwrap_or(100.0);
            let size = d.size.map(v2).unwrap_or(Vec2::new(200.0, 27.0));
            let mut p = crate::ProgressBar::new(min, max, min, size);
            p.step = d.step.unwrap_or(0.01);
            p.value = p.snap(d.value.unwrap_or(min));
            p.show_percentage = d.show_percentage.unwrap_or(true);
            p.fill_mode = d.fill_mode.unwrap_or_default();
            p.fill_color = color(&d.color, p.fill_color)?;
            p.font = load_font(tree, base, &d.font, d.msdf)?;
            NodeKind::ProgressBar(Box::new(p))
        }
        "TouchScreenButton" => {
            let mut b = crate::touch::touch_button(need_shape()?, d.action.clone());
            b.passby_press = d.passby_press.unwrap_or(false);
            b.visibility = parse_visibility(node, d.visibility_mode.as_deref())?;
            b.texture = texture(&d.texture)?;
            b.color = color(&d.color, b.color)?;
            b.pressed_color = color(&d.pressed_color, b.pressed_color)?;
            b.text = d.text.clone().unwrap_or_default();
            b.font = load_font(tree, base, &d.font, d.msdf)?;
            b.font_size = d.font_size.unwrap_or(b.font_size);
            b.text_color = color(&d.text_color, b.text_color)?;
            NodeKind::TouchScreenButton(Box::new(b))
        }
        "TouchJoystick" => {
            let mut j = crate::touch::joystick(d.radius.unwrap_or(64.0));
            if let Some(k) = d.knob_radius {
                j.knob_radius = k;
            }
            if let Some((l, r, u, dn)) = &d.actions {
                j.actions = Some([l.clone(), r.clone(), u.clone(), dn.clone()]);
            }
            j.deadzone = d.deadzone.unwrap_or(j.deadzone);
            j.visibility = parse_visibility(node, d.visibility_mode.as_deref())?;
            j.base_color = color(&d.color, j.base_color)?;
            j.knob_color = color(&d.knob_color, j.knob_color)?;
            NodeKind::TouchJoystick(Box::new(j))
        }
        "Camera2D" => {
            let mut c = crate::Camera {
                zoom: d.zoom.map(v2).unwrap_or(Vec2::ONE),
                current: d.current.unwrap_or(true),
                offset: d.offset.map(v2).unwrap_or(Vec2::ZERO),
                limit_smoothed: d.limit_smoothed.unwrap_or(false),
                drag_horizontal_enabled: d.drag_horizontal_enabled.unwrap_or(false),
                drag_vertical_enabled: d.drag_vertical_enabled.unwrap_or(false),
                ..Default::default()
            };
            if let Some((l, t, r, b)) = d.limit {
                c.set_limits(l, t, r, b);
            }
            if let Some(speed) = d.position_smoothing_speed {
                c.position_smoothing_enabled = true;
                c.position_smoothing_speed = speed;
            }
            if let Some((l, t, r, b)) = d.drag_margins {
                c.drag_margins = [l, t, r, b];
            }
            NodeKind::Camera2D(Box::new(c))
        }
        "CanvasLayer" => NodeKind::CanvasLayer {
            layer: d.layer.unwrap_or(1),
            follow_safe_area: d.follow_safe_area.unwrap_or(false),
        },
        // Collision can come from CollisionPolygon2D children alone.
        "Area2D" => NodeKind::Area2D {
            shape: optional_shape()?,
            monitoring: d.monitoring.unwrap_or(true),
            collision_layer: d.collision_layer.unwrap_or(1),
            collision_mask: d.collision_mask.unwrap_or(1),
        },
        "StaticBody2D" => NodeKind::StaticBody2D {
            shape: optional_shape()?,
            collision_layer: d.collision_layer.unwrap_or(1),
            one_way: d.one_way.unwrap_or(false),
        },
        "CharacterBody2D" => {
            let mut body = CharacterBody::new(need_shape()?);
            body.collision_layer = d.collision_layer.unwrap_or(1);
            body.collision_mask = d.collision_mask.unwrap_or(1);
            NodeKind::CharacterBody2D(Box::new(body))
        }
        "RigidBody2D" => {
            let mut b = crate::RigidBody::new(need_shape()?);
            b.collision_layer = d.collision_layer.unwrap_or(1);
            b.collision_mask = d.collision_mask.unwrap_or(1);
            b.mass = d.mass.unwrap_or(b.mass);
            b.gravity_scale = d.gravity_scale.unwrap_or(b.gravity_scale);
            b.friction = d.friction.unwrap_or(b.friction);
            b.bounce = d.bounce.unwrap_or(b.bounce);
            b.linear_velocity = d.linear_velocity.map(v2).unwrap_or(Vec2::ZERO);
            b.angular_velocity = d.angular_speed.unwrap_or(0.0);
            b.linear_damp = d.linear_damp.unwrap_or(0.0);
            b.angular_damp = d.angular_damp.unwrap_or(0.0);
            b.lock_rotation = d.lock_rotation.unwrap_or(false);
            b.freeze = d.freeze.unwrap_or(false);
            b.can_sleep = d.can_sleep.unwrap_or(true);
            b.contact_monitor = d.contact_monitor.unwrap_or(false);
            NodeKind::RigidBody2D(Box::new(b))
        }
        "AnimationPlayer" => {
            let mut p = crate::AnimationPlayer::new();
            for (name, a) in &d.library {
                p.add_animation(name, a.to_animation(&d.name)?);
            }
            p.autoplay = match &d.autoplay {
                Some(AutoplayDesc::Name(n)) => Some(n.clone()),
                _ => None,
            };
            if let Some(r) = &d.root_node {
                p.root_node = r.clone();
            }
            p.speed_scale = d.speed_scale.unwrap_or(1.0);
            p.process_callback = d.process_callback.unwrap_or_default();
            NodeKind::AnimationPlayer(Box::new(p))
        }
        "AnimationTree" => {
            let mut t = crate::AnimationTree::new(d.tree_root.clone().unwrap_or_default());
            for (name, a) in &d.library {
                t.add_animation(name, a.to_animation(&d.name)?);
            }
            t.anim_player = d.anim_player.clone();
            if let Some(r) = &d.root_node {
                t.root_node = r.clone();
            }
            for (k, v) in &d.parameters {
                t.set(k, Variant::from(v));
            }
            t.deterministic = d.deterministic.unwrap_or(true);
            t.active = d.active.unwrap_or(true);
            t.process_callback = d.process_callback.unwrap_or_default();
            NodeKind::AnimationTree(Box::new(t))
        }
        "RayCast2D" => {
            let mut r = crate::RayCast::default();
            r.target_position = d.target_position.map(v2).unwrap_or(r.target_position);
            r.collision_mask = d.collision_mask.unwrap_or(1);
            r.enabled = d.enabled.unwrap_or(true);
            r.exclude_parent = d.exclude_parent.unwrap_or(true);
            r.hit_from_inside = d.hit_from_inside.unwrap_or(false);
            r.collide_with_areas = d.collide_with_areas.unwrap_or(false);
            r.collide_with_bodies = d.collide_with_bodies.unwrap_or(true);
            NodeKind::RayCast2D(Box::new(r))
        }
        "AudioListener2D" => NodeKind::AudioListener2D {
            current: d.current_listener.unwrap_or(true),
        },
        "Timer" => NodeKind::Timer {
            wait_time: d.wait_time.unwrap_or(1.0),
            one_shot: d.one_shot.unwrap_or(false),
            autostart: d.autostart.unwrap_or(false),
            time_left: 0.0,
            running: false,
        },
        "AudioStreamPlayer" | "AudioStreamPlayer2D" => {
            let stream = d
                .stream
                .as_ref()
                .map(|s| tree.audio.load_file(base.join(s)));
            if let (Some(s), Some(looping)) = (stream, d.looping) {
                tree.audio.set_looping(s, looping);
            }
            NodeKind::AudioStreamPlayer {
                stream,
                volume_db: d.volume_db.unwrap_or(0.0),
                pitch_scale: d.pitch_scale.unwrap_or(1.0),
                autoplay: matches!(d.autoplay, Some(AutoplayDesc::Flag(true))),
                playing: false,
                spatial: (type_name == "AudioStreamPlayer2D").then(|| {
                    let def = crate::Spatial2D::default();
                    Box::new(crate::Spatial2D {
                        max_distance: d.max_distance.unwrap_or(def.max_distance),
                        attenuation: d.attenuation.unwrap_or(def.attenuation),
                        panning_strength: d.panning_strength.unwrap_or(def.panning_strength),
                    })
                }),
                bus: d
                    .bus
                    .clone()
                    .unwrap_or_else(|| crate::audio::MASTER_BUS.into()),
            }
        }
        "CPUParticles2D" => {
            let defaults = Particles::default();
            let p = Particles {
                emitting: d.emitting.unwrap_or(defaults.emitting),
                amount: d.amount.unwrap_or(defaults.amount),
                lifetime: d.lifetime.unwrap_or(defaults.lifetime),
                one_shot: d.one_shot.unwrap_or(defaults.one_shot),
                explosiveness: d.explosiveness.unwrap_or(defaults.explosiveness),
                lifetime_randomness: d
                    .lifetime_randomness
                    .unwrap_or(defaults.lifetime_randomness),
                emission_shape: match d.emission {
                    None | Some(EmissionDesc::Point) => EmissionShape::Point,
                    Some(EmissionDesc::Circle { radius }) => EmissionShape::Circle { radius },
                    Some(EmissionDesc::Rect { extents }) => EmissionShape::Rect {
                        extents: v2(extents),
                    },
                    Some(EmissionDesc::Ring { inner, outer }) => {
                        EmissionShape::Ring { inner, outer }
                    }
                },
                direction: d.direction.map(v2).unwrap_or(defaults.direction),
                spread: d.spread.unwrap_or(defaults.spread),
                gravity: d.gravity.map(v2).unwrap_or(defaults.gravity),
                initial_velocity: d.initial_velocity.unwrap_or(defaults.initial_velocity),
                angular_velocity: d.angular_velocity.unwrap_or(defaults.angular_velocity),
                damping: d.damping.map_or(defaults.damping, NumOrRange::range),
                scale_amount: d.scale_amount.unwrap_or(defaults.scale_amount),
                scale_end: d.scale_end.unwrap_or(defaults.scale_end),
                color: color(&d.color, defaults.color)?,
                color_end: d.color_end.as_ref().map(|c| c.to_color(node)).transpose()?,
                texture: texture(&d.texture)?,
                size: d.particle_size.unwrap_or(defaults.size),
                local_coords: d.local_coords.unwrap_or(defaults.local_coords),
                seed: d.seed.unwrap_or(defaults.seed),
                ..defaults
            };
            NodeKind::CpuParticles2D(Box::new(p))
        }
        "TileMapLayer" => {
            let ts = d.tile_set.as_ref().ok_or(SceneError::MissingField {
                node: node.to_owned(),
                field: "tile_set",
            })?;
            if ts.tile_size.0 == 0 || ts.tile_size.1 == 0 {
                return Err(bad("tile_size must be at least (1, 1)"));
            }
            let tex = match ts.texture.as_str() {
                // Not chosen yet, or (in a packed scene) not from a file.
                "" => TextureId::WHITE,
                file => load_texture(tree, &base.join(file), d.pixelated.unwrap_or(true))?,
            };
            let atlas_size = ts.atlas_size.unwrap_or_else(|| {
                let (w, h) = tree
                    .textures
                    .size(tex)
                    .unwrap_or((ts.tile_size.0, ts.tile_size.1));
                (w / ts.tile_size.0.max(1), h / ts.tile_size.1.max(1))
            });
            let mut set = TileSet::new(tex, ts.tile_size, atlas_size);
            for (name, default) in &ts.custom_data_layers {
                set.add_custom_data_layer(name, Variant::from(default));
            }
            for t in &ts.tiles {
                if let Some(c) = t.collision {
                    set = set.with_collision(t.atlas, c.into());
                }
                if !t.animation_frames.is_empty() {
                    let mut a = crate::TileAnimation::new(1, 1.0);
                    a.frame_durations = t.animation_frames.clone();
                    a.columns = t.animation_columns.unwrap_or(0);
                    a.separation = t.animation_separation.unwrap_or((0, 0));
                    a.speed = t.animation_speed.unwrap_or(1.0);
                    a.mode = t.animation_mode.unwrap_or_default();
                    set = set.with_tile_animation(t.atlas, a);
                }
                for (name, value) in &t.custom_data {
                    set.set_custom_data(t.atlas, name, Variant::from(value));
                }
                if t.occluder {
                    set = set.with_occluder(t.atlas, crate::TileOccluder::Full);
                } else if !t.occluder_polygon.is_empty() {
                    let points = t.occluder_polygon.iter().map(|&(x, y)| Vec2::new(x, y));
                    set =
                        set.with_occluder(t.atlas, crate::TileOccluder::Polygon(points.collect()));
                }
            }
            for t in &ts.terrains {
                set = set.with_terrain(&t.name, t.origin, t.collision.into());
                if t.occluder {
                    set = set.with_terrain_occluder(&t.name);
                }
            }
            set.occlusion_light_mask = ts.occlusion_light_mask.unwrap_or(1);
            set.occlusion_cull_mode = ts.occlusion_cull_mode.unwrap_or_default();
            let mut layer = TileMapLayer::new(set);
            layer.collision_layer = d.collision_layer.unwrap_or(1);
            layer.modulate = color(&d.color, Color::WHITE)?;
            for &(x, y, ax, ay) in &d.cells {
                layer.set_cell((x, y), (ax, ay));
            }
            for (x, y, name) in &d.cell_terrains {
                let t = layer.tile_set.terrain_index(name);
                if let Some(atlas) = layer.get_cell((*x, *y)) {
                    layer.set_cell_with_terrain((*x, *y), atlas, t);
                }
            }
            if !d.map.is_empty() {
                let mut legend = Vec::new();
                for (k, v) in &d.legend {
                    let mut chars = k.chars();
                    let (Some(ch), None) = (chars.next(), chars.next()) else {
                        return Err(SceneError::Parse {
                            path: base.to_path_buf(),
                            message: format!(
                                "node '{node}': legend keys must be one character, got '{k}'"
                            ),
                        });
                    };
                    legend.push((
                        ch,
                        match v {
                            LegendValue::Atlas(x, y) => TileChoice::Atlas((*x, *y)),
                            LegendValue::Terrain(t) => TileChoice::Terrain(t.clone()),
                        },
                    ));
                }
                let rows: Vec<&str> = d.map.iter().map(String::as_str).collect();
                layer.fill_ascii(&rows, d.map_origin.unwrap_or((0, 0)), &legend);
            }
            NodeKind::TileMapLayer(Box::new(layer))
        }
        other => {
            return Err(SceneError::UnknownType {
                node: node.to_owned(),
                type_name: other.to_owned(),
            });
        }
    })
}

#[cfg(feature = "image")]
pub(crate) fn load_texture(
    tree: &mut SceneTree,
    path: &Path,
    pixelated: bool,
) -> Result<TextureId, SceneError> {
    tree.textures
        .load_cached(path, pixelated)
        .map_err(|e| SceneError::Asset {
            path: path.to_path_buf(),
            message: e.to_string(),
        })
}

#[cfg(not(feature = "image"))]
pub(crate) fn load_texture(
    _tree: &mut SceneTree,
    path: &Path,
    _pixelated: bool,
) -> Result<TextureId, SceneError> {
    Err(SceneError::Asset {
        path: path.to_path_buf(),
        message: "image loading needs the `image` feature".into(),
    })
}

fn load_font(
    tree: &mut SceneTree,
    base: &Path,
    font: &Option<String>,
    msdf: Option<bool>,
) -> Result<FontId, SceneError> {
    let id = match font {
        None => FontId::DEFAULT,
        Some(f) => {
            let path = base.join(f);
            tree.fonts
                .load_file(&path)
                .map_err(|message| SceneError::Asset { path, message })?
        }
    };
    Ok(match msdf {
        Some(true) => tree.fonts.msdf(id),
        _ => id,
    })
}

fn parse_align(s: Option<&str>) -> HAlign {
    match s.map(str::to_ascii_lowercase).as_deref() {
        Some("center") => HAlign::Center,
        Some("right") => HAlign::Right,
        _ => HAlign::Left,
    }
}

// ---------------------------------------------------------------------------
// Live tree -> file
// ---------------------------------------------------------------------------

pub(crate) fn relative_asset(path: Option<&Path>, base: &Path) -> Option<String> {
    let path = path?;
    let rel = path.strip_prefix(base).unwrap_or(path);
    Some(rel.to_string_lossy().replace('\\', "/"))
}

/// Path from `from` to `to` using `..` segments, if `to` is inside the packed subtree.
fn relative_path(tree: &SceneTree, root: NodeId, from: NodeId, to: NodeId) -> Option<String> {
    if from == to {
        return Some(".".into());
    }
    let chain = |mut n: NodeId| {
        let mut v = vec![n];
        while n != root {
            n = tree.node(n)?.parent()?;
            v.push(n);
        }
        Some(v)
    };
    let (a, b) = (chain(from)?, chain(to)?);
    // Find the closest common ancestor.
    let common = a.iter().position(|n| b.contains(n))?;
    let up = common;
    let down_index = b.iter().position(|n| *n == a[common])?;
    let mut parts: Vec<String> = vec!["..".into(); up];
    for n in b[..down_index].iter().rev() {
        parts.push(tree.node(*n)?.name.clone());
    }
    Some(parts.join("/"))
}

fn describe(
    tree: &SceneTree,
    root: NodeId,
    id: NodeId,
    base: &Path,
    writer: &Writer,
) -> Option<NodeDesc> {
    let n = tree.node(id)?;
    // A 3D node may have a 2D transform left, which means nothing.
    let is_3d = n.kind.has_properties_3d();
    let t = match is_3d {
        true => &crate::Transform2D::IDENTITY,
        false => &n.transform,
    };
    let properties = is_3d.then(|| {
        let place = tree.local_3d(id).unwrap_or_default();
        writer.values(properties_for_file(&place, &n.kind))
    });
    let mut d = NodeDesc {
        name: n.name.clone(),
        type_name: Some(n.kind.class_name().to_owned()),
        script: tree
            .script(id)
            .and_then(|s| tree.scripts.name_of(s))
            .map(str::to_owned),
        properties: properties.unwrap_or_default(),
        position: (t.position != Vec2::ZERO).then(|| t2(t.position)),
        rotation_degrees: (t.rotation != 0.0).then(|| t.rotation.to_degrees()),
        scale: (t.scale != Vec2::ONE).then(|| t2(t.scale)),
        z_index: (n.z_index != 0).then_some(n.z_index),
        visible: (!n.visible).then_some(false),
        material: tree.materials.get(n.material).map(|m| {
            let shader = m.shader.and_then(|s| tree.materials.shader(s));
            MaterialDesc {
                shader: shader.and_then(|s| relative_asset(s.path.as_deref(), base)),
                blend_mode: (m.blend_mode != crate::BlendMode::Mix).then_some(m.blend_mode),
                light_mode: (m.light_mode != crate::LightMode::Normal).then_some(m.light_mode),
                params: m
                    .params
                    .iter()
                    .map(|(k, v)| {
                        // As many numbers as the uniform has.
                        let n = shader
                            .and_then(|s| s.uniforms.iter().find(|u| &u.name == k))
                            .map_or(4, |u| match u.ty {
                                crate::UniformType::F32 => 1,
                                crate::UniformType::Vec2 => 2,
                                crate::UniformType::Vec3 => 3,
                                crate::UniformType::Vec4 => 4,
                            });
                        (k.clone(), v[..n].to_vec())
                    })
                    .collect(),
            }
        }),
        use_parent_material: n.use_parent_material.then_some(true),
        theme: n
            .theme
            .as_ref()
            .and_then(|t| t.theme)
            .and_then(|t| relative_asset(tree.themes.path_of(t), base)),
        theme_type_variation: n
            .theme
            .as_ref()
            .map(|t| t.type_variation.clone())
            .filter(|v| !v.is_empty()),
        theme_overrides: n
            .theme
            .as_ref()
            .map(|t| {
                t.overrides
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), ThemeItemDesc::from_value(v)?)))
                    .collect()
            })
            .unwrap_or_default(),
        anchor: n.anchor.filter(|_| !is_3d).map(t2),
        groups: n.groups.clone(),
        meta: n
            .meta
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), MetaValue::from_variant(v)?)))
            .collect(),
        ..Default::default()
    };
    if tree.script(id).is_some() && d.script.is_none() {
        log::warn!(
            "pack: script on '{}' is not registered and will not be saved",
            n.name
        );
    }
    let tex = |id: TextureId| {
        if id == TextureId::WHITE {
            None
        } else {
            let p = relative_asset(tree.textures.path_of(id), base);
            if p.is_none() {
                log::warn!("pack: a texture was not loaded from a file and will not be saved");
            }
            p
        }
    };
    let shape = |s: Shape2D| match s {
        Shape2D::Circle { radius } => ShapeDesc::Circle { radius },
        Shape2D::Rect { size } => ShapeDesc::Rect { size: t2(size) },
        Shape2D::Convex(p) => ShapeDesc::Convex {
            points: p.points().iter().map(|q| t2(*q)).collect(),
        },
    };
    let col = |c: Color| Some(ColorValue::from_color(c));
    // As the node was before themes: they are applied again after loading.
    match &*crate::theme::unthemed(n) {
        NodeKind::Node | NodeKind::Node2D => {}
        // What they have is in `properties`.
        NodeKind::Node3D
        | NodeKind::Camera3D(_)
        | NodeKind::MeshInstance3D(_)
        | NodeKind::DirectionalLight3D(_)
        | NodeKind::OmniLight3D(_)
        | NodeKind::SpotLight3D(_)
        | NodeKind::StaticBody3D(_)
        | NodeKind::RigidBody3D(_)
        | NodeKind::CharacterBody3D(_)
        | NodeKind::WorldEnvironment(_) => {}
        NodeKind::Sprite2D {
            texture,
            size,
            modulate,
            centered,
            uv_rect,
        } => {
            d.texture = tex(*texture);
            d.normal_map = tree.textures.normal_map(*texture).and_then(tex);
            d.size = Some(t2(*size));
            d.color = (*modulate != Color::WHITE).then(|| ColorValue::from_color(*modulate));
            d.centered = (!centered).then_some(false);
            d.uv_rect = (*uv_rect != [0.0, 0.0, 1.0, 1.0])
                .then_some((uv_rect[0], uv_rect[1], uv_rect[2], uv_rect[3]));
        }
        NodeKind::AnimatedSprite2D(s) => {
            d.texture = tex(s.texture);
            d.normal_map = tree.textures.normal_map(s.texture).and_then(tex);
            d.size = Some(t2(s.size));
            d.hframes = Some(s.hframes);
            d.vframes = Some(s.vframes);
            d.color = (s.modulate != Color::WHITE).then(|| ColorValue::from_color(s.modulate));
            d.centered = (!s.centered).then_some(false);
            d.flip_h = s.flip_h.then_some(true);
            d.animations = s
                .animations
                .iter()
                .map(|(name, a)| AnimationDesc {
                    name: name.clone(),
                    frames: a.frames.clone(),
                    fps: a.fps,
                    looping: a.looping,
                })
                .collect();
        }
        NodeKind::ColorRect { size, color } => {
            d.size = Some(t2(*size));
            d.color = col(*color);
        }
        NodeKind::Circle2D { radius, color } => {
            d.radius = Some(*radius);
            d.color = col(*color);
        }
        NodeKind::Label {
            text,
            font,
            font_size,
            color,
            align,
        } => {
            d.text = Some(text.clone());
            d.font = relative_asset(tree.fonts.path_of(*font), base);
            d.msdf = tree.fonts.is_msdf(*font).then_some(true);
            d.font_size = Some(*font_size);
            d.color = col(*color);
            d.align = match align {
                HAlign::Left => None,
                HAlign::Center => Some("center".into()),
                HAlign::Right => Some("right".into()),
            };
        }
        NodeKind::RichTextLabel(l) => {
            d.text = Some(l.text().to_owned());
            d.size = Some(t2(l.size));
            d.bbcode_enabled = l.bbcode_enabled.then_some(true);
            d.fit_content = l.fit_content.then_some(true);
            d.autowrap = (!l.autowrap).then_some(false);
            d.font = relative_asset(tree.fonts.path_of(l.font), base);
            d.msdf = tree.fonts.is_msdf(l.font).then_some(true);
            d.font_size = (l.font_size != 16.0).then_some(l.font_size);
            d.color =
                (l.default_color != Color::WHITE).then(|| ColorValue::from_color(l.default_color));
            d.align = match l.horizontal_alignment {
                HAlign::Left => None,
                HAlign::Center => Some("center".into()),
                HAlign::Right => Some("right".into()),
            };
            d.line_separation = (l.line_separation != 0.0).then_some(l.line_separation);
            d.visible_characters = (l.visible_characters() >= 0).then_some(l.visible_characters());
        }
        NodeKind::Button(b) => {
            let Button {
                text,
                size,
                font,
                font_size,
                text_color,
                color,
                hover_color,
                pressed_color,
                disabled,
                ..
            } = &**b;
            d.text = Some(text.clone());
            d.size = Some(t2(*size));
            d.font = relative_asset(tree.fonts.path_of(*font), base);
            d.msdf = tree.fonts.is_msdf(*font).then_some(true);
            d.font_size = Some(*font_size);
            d.text_color = col(*text_color);
            d.color = col(*color);
            d.hover_color = col(*hover_color);
            d.pressed_color = col(*pressed_color);
            d.disabled = disabled.then_some(true);
            let default_toggle = b.style != crate::ButtonStyle::Normal || b.button_group.is_some();
            d.toggle_mode = (b.toggle_mode != default_toggle).then_some(b.toggle_mode);
            d.button_pressed = b.button_pressed.then_some(true);
            d.button_group = b.button_group.clone();
        }
        NodeKind::Joint2D(j) => {
            d.node_a = (!j.node_a.is_empty()).then(|| j.node_a.clone());
            d.node_b = (!j.node_b.is_empty()).then(|| j.node_b.clone());
            d.bias = (j.bias != 0.0).then_some(j.bias);
            d.disable_collision = (!j.disable_collision).then_some(false);
            let nz = |v: f32| (v != 0.0).then_some(v);
            match j.kind {
                crate::JointKind::Pin {
                    softness,
                    angular_limit_enabled,
                    angular_limit_lower,
                    angular_limit_upper,
                    motor_enabled,
                    motor_target_velocity,
                } => {
                    d.softness = nz(softness);
                    d.angular_limit_enabled = angular_limit_enabled.then_some(true);
                    d.angular_limit_lower = nz(angular_limit_lower);
                    d.angular_limit_upper = nz(angular_limit_upper);
                    d.motor_enabled = motor_enabled.then_some(true);
                    d.motor_target_velocity = nz(motor_target_velocity);
                }
                crate::JointKind::DampedSpring {
                    length,
                    rest_length,
                    stiffness,
                    damping,
                } => {
                    d.length = Some(length);
                    d.rest_length = nz(rest_length);
                    d.stiffness = (stiffness != 20.0).then_some(stiffness);
                    d.damping = (damping != 1.0).then_some(NumOrRange::One(damping));
                }
                crate::JointKind::Groove {
                    length,
                    initial_offset,
                } => {
                    d.length = Some(length);
                    d.initial_offset = Some(initial_offset);
                }
            }
        }
        NodeKind::Path2D(c) => {
            d.curve = c
                .points()
                .iter()
                .map(|p| {
                    if p.in_handle == Vec2::ZERO && p.out_handle == Vec2::ZERO {
                        CurvePointDesc::Plain(p.position.x, p.position.y)
                    } else {
                        CurvePointDesc::Handles {
                            position: t2(p.position),
                            in_handle: t2(p.in_handle),
                            out: t2(p.out_handle),
                        }
                    }
                })
                .collect();
            d.bake_interval = (c.bake_interval != 5.0).then_some(c.bake_interval);
        }
        NodeKind::PathFollow2D(f) => {
            d.progress = (f.progress() != 0.0).then_some(f.progress());
            d.h_offset = (f.h_offset != 0.0).then_some(f.h_offset);
            d.v_offset = (f.v_offset != 0.0).then_some(f.v_offset);
            d.rotates = (!f.rotates).then_some(false);
            d.cubic_interp = (!f.cubic_interp).then_some(false);
            d.looping = (!f.looping).then_some(false);
        }
        NodeKind::Polygon2D(p) => {
            d.points = p.polygon.iter().map(|q| t2(*q)).collect();
            d.color = col(p.color);
        }
        NodeKind::Line2D(l) => {
            d.points = l.points.iter().map(|q| t2(*q)).collect();
            d.width = Some(l.width);
            d.color = col(l.default_color);
            d.closed = l.closed.then_some(true);
            d.joint_mode = (l.joint_mode != crate::LineJoint::Sharp).then_some(l.joint_mode);
            d.begin_cap_mode =
                (l.begin_cap_mode != crate::LineCap::None).then_some(l.begin_cap_mode);
            d.end_cap_mode = (l.end_cap_mode != crate::LineCap::None).then_some(l.end_cap_mode);
        }
        NodeKind::NavigationRegion2D(r) => {
            let nav = &r.navigation_polygon;
            d.outlines = nav
                .outlines()
                .iter()
                .map(|o| o.iter().map(|p| t2(*p)).collect())
                .collect();
            d.agent_radius = Some(nav.agent_radius);
            d.enabled = (!r.enabled).then_some(false);
            d.navigation_layers = (r.navigation_layers != 1).then_some(r.navigation_layers);
            d.enter_cost = (r.enter_cost != 0.0).then_some(r.enter_cost);
            d.travel_cost = (r.travel_cost != 1.0).then_some(r.travel_cost);
            d.bake_on_ready = r.bake_on_ready.then_some(true);
        }
        NodeKind::NavigationAgent2D(a) => {
            let def = crate::NavigationAgent::new();
            d.avoidance_enabled = a.avoidance_enabled.then_some(true);
            d.agent_radius = (a.radius != def.radius).then_some(a.radius);
            d.max_speed = (a.max_speed != def.max_speed).then_some(a.max_speed);
            d.path_desired_distance = (a.path_desired_distance != def.path_desired_distance)
                .then_some(a.path_desired_distance);
            d.target_desired_distance = (a.target_desired_distance != def.target_desired_distance)
                .then_some(a.target_desired_distance);
            d.navigation_layers = (a.navigation_layers != 1).then_some(a.navigation_layers);
        }
        NodeKind::NavigationObstacle2D(o) => {
            d.radius = (o.radius != 0.0).then_some(o.radius);
            d.points = o.vertices.iter().map(|p| t2(*p)).collect();
            d.avoidance_enabled = (!o.avoidance_enabled).then_some(false);
            d.affect_navigation_mesh = Some(o.affect_navigation_mesh);
            d.carve_navigation_mesh = o.carve_navigation_mesh.then_some(true);
        }
        NodeKind::CollisionPolygon2D(c) => {
            d.points = c.polygon().iter().map(|q| t2(*q)).collect();
            d.disabled = c.disabled.then_some(true);
        }
        NodeKind::CanvasModulate { color } => d.color = col(*color),
        NodeKind::PointLight2D(l) => {
            let def = crate::PointLight::default();
            d.enabled = (!l.enabled).then_some(false);
            d.color = (l.color != def.color).then(|| ColorValue::from_color(l.color));
            d.energy = (l.energy != def.energy).then_some(l.energy);
            d.texture = l.texture.and_then(tex);
            d.texture_scale = (l.texture_scale != def.texture_scale).then_some(l.texture_scale);
            d.radius = (l.radius != def.radius).then_some(l.radius);
            d.offset = (l.offset != Vec2::ZERO).then(|| t2(l.offset));
            d.height = (l.height != 0.0).then_some(l.height);
            d.shadow_enabled = l.shadow_enabled.then_some(true);
            d.shadow_color = (l.shadow_color != def.shadow_color)
                .then(|| ColorValue::from_color(l.shadow_color));
            d.shadow_item_cull_mask =
                (l.shadow_item_cull_mask != 1).then_some(l.shadow_item_cull_mask);
            d.shadow_filter =
                (l.shadow_filter != crate::ShadowFilter::None).then_some(l.shadow_filter);
            d.shadow_filter_smooth =
                (l.shadow_filter_smooth != 0.0).then_some(l.shadow_filter_smooth);
        }
        NodeKind::DirectionalLight2D(l) => {
            let def = crate::DirectionalLight::default();
            d.enabled = (!l.enabled).then_some(false);
            d.color = (l.color != def.color).then(|| ColorValue::from_color(l.color));
            d.energy = (l.energy != def.energy).then_some(l.energy);
            d.height = (l.height != def.height).then_some(l.height);
            d.max_distance = (l.max_distance != def.max_distance).then_some(l.max_distance);
            d.shadow_enabled = l.shadow_enabled.then_some(true);
            d.shadow_color = (l.shadow_color != def.shadow_color)
                .then(|| ColorValue::from_color(l.shadow_color));
            d.shadow_item_cull_mask =
                (l.shadow_item_cull_mask != 1).then_some(l.shadow_item_cull_mask);
            d.shadow_filter =
                (l.shadow_filter != crate::ShadowFilter::None).then_some(l.shadow_filter);
            d.shadow_filter_smooth =
                (l.shadow_filter_smooth != 0.0).then_some(l.shadow_filter_smooth);
        }
        NodeKind::LightOccluder2D(o) => {
            d.points = o.polygon.iter().map(|q| t2(*q)).collect();
            d.closed = (!o.closed).then_some(false);
            d.cull_mode = (o.cull_mode != crate::CullMode::Disabled).then_some(o.cull_mode);
            d.occluder_light_mask = (o.occluder_light_mask != 1).then_some(o.occluder_light_mask);
        }
        NodeKind::OptionButton(o) => {
            let def = crate::OptionButton::new(o.items.clone(), o.size);
            d.items = o.items.clone();
            d.size = Some(t2(o.size));
            d.selected = (o.selected != def.selected).then_some(o.selected);
            d.allow_reselect = o.allow_reselect.then_some(true);
            d.disabled = o.disabled.then_some(true);
            d.font = relative_asset(tree.fonts.path_of(o.font), base);
            d.msdf = tree.fonts.is_msdf(o.font).then_some(true);
            d.font_size = (o.font_size != def.font_size).then_some(o.font_size);
            d.color = (o.color != def.color).then(|| ColorValue::from_color(o.color));
            d.text_color =
                (o.text_color != def.text_color).then(|| ColorValue::from_color(o.text_color));
        }
        NodeKind::LineEdit(e) => {
            let def = crate::LineEdit::new(e.size);
            d.size = Some(t2(e.size));
            d.text = (!e.text.is_empty()).then(|| e.text.clone());
            d.placeholder_text = (!e.placeholder.is_empty()).then(|| e.placeholder.clone());
            d.max_length = (e.max_length > 0).then_some(e.max_length);
            d.secret = e.secret.then_some(true);
            d.editable = (!e.editable).then_some(false);
            d.font = relative_asset(tree.fonts.path_of(e.font), base);
            d.msdf = tree.fonts.is_msdf(e.font).then_some(true);
            d.font_size = (e.font_size != def.font_size).then_some(e.font_size);
            d.color = (e.color != def.color).then(|| ColorValue::from_color(e.color));
            d.text_color =
                (e.text_color != def.text_color).then(|| ColorValue::from_color(e.text_color));
        }
        NodeKind::TextEdit(e) => {
            let def = crate::TextEdit::new(e.size);
            d.size = Some(t2(e.size));
            d.text = (!e.is_empty()).then(|| e.text());
            d.placeholder_text = (!e.placeholder.is_empty()).then(|| e.placeholder.clone());
            d.editable = (!e.editable).then_some(false);
            d.wrap_mode = (e.wrap_mode != def.wrap_mode).then_some(e.wrap_mode);
            d.scroll_past_end_of_file = e.scroll_past_end_of_file.then_some(true);
            d.highlight_current_line = e.highlight_current_line.then_some(true);
            d.draw_line_numbers = e.draw_line_numbers.then_some(true);
            d.tab_size = (e.tab_size != def.tab_size).then_some(e.tab_size);
            d.line_spacing = (e.line_spacing != def.line_spacing).then_some(e.line_spacing);
            d.empty_selection_clipboard_enabled =
                (!e.empty_selection_clipboard_enabled).then_some(false);
            d.font = relative_asset(tree.fonts.path_of(e.font), base);
            d.msdf = tree.fonts.is_msdf(e.font).then_some(true);
            d.font_size = (e.font_size != def.font_size).then_some(e.font_size);
            let changed =
                |c: Color, default: Color| (c != default).then(|| ColorValue::from_color(c));
            d.color = changed(e.color, def.color);
            d.text_color = changed(e.text_color, def.text_color);
            d.readonly_color = changed(e.readonly_color, def.readonly_color);
            d.placeholder_color = changed(e.placeholder_color, def.placeholder_color);
            d.selected_text_color = changed(e.selected_text_color, def.selected_text_color);
            d.caret_color = changed(e.caret_color, def.caret_color);
            d.selection_color = changed(e.selection_color, def.selection_color);
            d.current_line_color = changed(e.current_line_color, def.current_line_color);
            d.line_number_color = changed(e.line_number_color, def.line_number_color);
        }
        NodeKind::ProgressBar(p) => {
            let def = crate::ProgressBar::new(p.min_value, p.max_value, p.value, p.size);
            d.min_value = Some(p.min_value);
            d.max_value = Some(p.max_value);
            d.step = (p.step != 0.01).then_some(p.step);
            d.value = Some(p.value);
            d.size = Some(t2(p.size));
            d.show_percentage = (!p.show_percentage).then_some(false);
            d.fill_mode = (p.fill_mode != crate::FillMode::BeginToEnd).then_some(p.fill_mode);
            d.font = relative_asset(tree.fonts.path_of(p.font), base);
            d.msdf = tree.fonts.is_msdf(p.font).then_some(true);
            d.color =
                (p.fill_color != def.fill_color).then(|| ColorValue::from_color(p.fill_color));
        }
        NodeKind::Container(c) => {
            let def = crate::Container::new(c.kind);
            let def_margins = if c.kind == crate::ContainerKind::Panel {
                [16.0; 4]
            } else {
                def.margins
            };
            d.separation = (c.separation != def.separation).then_some(c.separation);
            d.alignment = match c.alignment {
                crate::BoxAlignment::Begin => None,
                crate::BoxAlignment::Center => Some("center".into()),
                crate::BoxAlignment::End => Some("end".into()),
            };
            d.margins = (c.margins != def_margins)
                .then(|| (c.margins[0], c.margins[1], c.margins[2], c.margins[3]));
            d.size = (c.min_size != Vec2::ZERO).then(|| t2(c.min_size));
            d.pivot = (c.pivot != Vec2::ZERO).then(|| t2(c.pivot));
            let auto = crate::ScrollMode::Auto;
            d.horizontal_scroll_mode =
                (c.horizontal_scroll_mode != auto).then_some(c.horizontal_scroll_mode);
            d.vertical_scroll_mode =
                (c.vertical_scroll_mode != auto).then_some(c.vertical_scroll_mode);
            d.follow_focus = c.follow_focus.then_some(true);
            d.scroll_deadzone = (c.scroll_deadzone != 0.0).then_some(c.scroll_deadzone);
            d.color = (c.color != def.color)
                .then(|| c.color.map(ColorValue::from_color))
                .flatten();
            if c.kind == crate::ContainerKind::Tabs {
                d.current_tab = (c.current_tab > 0).then_some(c.current_tab);
                d.tabs_visible = (!c.tabs_visible).then_some(false);
                d.tab_titles = c.tab_titles.clone();
                d.font = relative_asset(tree.fonts.path_of(c.tab_font), base);
                d.msdf = tree.fonts.is_msdf(c.tab_font).then_some(true);
                d.font_size = (c.tab_font_size != def.tab_font_size).then_some(c.tab_font_size);
            }
        }
        NodeKind::ItemList(l) => {
            let def = crate::ItemList::new(Vec::<String>::new(), l.size);
            d.items = l.items.iter().map(|i| i.text.clone()).collect();
            d.size = Some(t2(l.size));
            d.select_mode = match l.select_mode {
                crate::SelectMode::Single => None,
                crate::SelectMode::Multi => Some(SelectModeDesc::Multi),
                crate::SelectMode::Toggle => Some(SelectModeDesc::Toggle),
            };
            d.allow_reselect = l.allow_reselect.then_some(true);
            d.max_columns = (l.max_columns != 1).then_some(l.max_columns);
            d.auto_height = l.auto_height.then_some(true);
            d.font = relative_asset(tree.fonts.path_of(l.font), base);
            d.msdf = tree.fonts.is_msdf(l.font).then_some(true);
            d.font_size = (l.font_size != def.font_size).then_some(l.font_size);
            d.color = (l.color != def.color).then(|| ColorValue::from_color(l.color));
            d.text_color =
                (l.text_color != def.text_color).then(|| ColorValue::from_color(l.text_color));
            d.selected = l.selected_items().first().map(|&i| i as i32);
        }
        NodeKind::Tree(t) => {
            let mut def = crate::Tree::new(t.size);
            // What a theme set is not the tree's own.
            let mut look = match n.theme_base.as_deref() {
                Some(NodeKind::Tree(base)) => base.look(),
                _ => t.look(),
            };
            d.size = Some(t2(t.size));
            d.select_mode = match t.select_mode {
                crate::TreeSelectMode::Single => None,
                crate::TreeSelectMode::Row => Some(SelectModeDesc::Row),
                crate::TreeSelectMode::Multi => Some(SelectModeDesc::Multi),
            };
            let changed = |v: bool, def: bool| (v != def).then_some(v);
            d.allow_reselect = changed(t.allow_reselect, def.allow_reselect);
            d.allow_rmb_select = changed(t.allow_rmb_select, def.allow_rmb_select);
            d.hide_root = changed(t.hide_root, def.hide_root);
            d.hide_folding = changed(t.hide_folding, def.hide_folding);
            d.enable_recursive_folding =
                changed(t.enable_recursive_folding, def.enable_recursive_folding);
            d.column_titles_visible = changed(t.column_titles_visible, def.column_titles_visible);
            d.scroll_horizontal_enabled =
                changed(t.scroll_horizontal_enabled, def.scroll_horizontal_enabled);
            d.scroll_vertical_enabled =
                changed(t.scroll_vertical_enabled, def.scroll_vertical_enabled);
            d.draw_guides = changed(look.draw_guides, def.draw_guides);
            d.draw_relationship_lines =
                changed(look.draw_relationship_lines, def.draw_relationship_lines);
            d.font = relative_asset(tree.fonts.path_of(look.font), base);
            d.title_font = relative_asset(tree.fonts.path_of(look.title_font), base);
            d.msdf = tree.fonts.is_msdf(look.font).then_some(true);
            d.title_msdf = tree.fonts.is_msdf(look.title_font).then_some(true);
            d.font_size = (look.font_size != def.font_size).then_some(look.font_size);
            d.color = (look.color != def.color).then(|| ColorValue::from_color(look.color));
            if look.text_color != def.text_color {
                d.text_color = Some(ColorValue::from_color(look.text_color));
                // Loading it sets these too.
                def.hovered_text_color = look.text_color;
                def.selected_text_color = look.text_color;
            }
            // The fill is `color`.
            look.stylebox = look.stylebox.filled(look.color);
            def.stylebox = def.stylebox.filled(look.color);
            for ((name, own), (_, def)) in look.style_items().into_iter().zip(def.style_items()) {
                use crate::ThemeValue as V;
                use crate::tree_view::StyleField::{Box, Color, Number};
                let value = match (own, def) {
                    (Color(a), Color(b)) if a != b => V::Color(*a),
                    (Number(a), Number(b)) if a != b => V::Constant(*a),
                    (Box(a), Box(b)) if a != b => V::StyleBox(*a),
                    _ => continue,
                };
                if let Some(item) = ThemeItemDesc::from_value(&value) {
                    d.tree_style.insert(name.to_owned(), item);
                }
            }
            d.tree_columns = (0..t.columns())
                .map(|c| TreeColumnDesc {
                    title: t.column_title(c).to_owned(),
                    title_alignment: match t.column_title_alignment(c) {
                        HAlign::Left => Some("left".into()),
                        HAlign::Center => None,
                        HAlign::Right => Some("right".into()),
                    },
                    expand: (!t.is_column_expanding(c)).then_some(false),
                    expand_ratio: Some(t.column_expand_ratio(c)).filter(|r| *r != 1),
                    custom_minimum_width: Some(t.column_custom_minimum_width(c))
                        .filter(|w| *w > 0.0),
                    clip_content: t.is_column_clipping_content(c).then_some(true),
                })
                .collect();
            if d.tree_columns == [TreeColumnDesc::default()] {
                d.tree_columns.clear();
            }
            if let Some(root) = t.root() {
                let desc = TreeItemDesc::describe(t, root, &tex);
                if t.hide_root {
                    let mut root = desc;
                    d.tree_items = std::mem::take(&mut root.children);
                    d.tree_root_item = (root != TreeItemDesc::default() || d.tree_items.is_empty())
                        .then_some(root);
                } else {
                    d.tree_items = vec![desc];
                }
            }
        }
        NodeKind::Slider(s) => {
            d.min_value = Some(s.min_value);
            d.max_value = Some(s.max_value);
            d.step = (s.step != 1.0).then_some(s.step);
            d.value = Some(s.value);
            d.size = Some(t2(s.size));
            let def = crate::Slider::new(0.0, 1.0, 0.0, 1.0).fill_color;
            d.color = (s.fill_color != def).then(|| ColorValue::from_color(s.fill_color));
        }
        NodeKind::TouchScreenButton(b) => {
            let def = crate::touch::touch_button(b.shape, None);
            d.shape = Some(shape(b.shape));
            d.action = b.action.clone();
            d.passby_press = b.passby_press.then_some(true);
            d.visibility_mode = visibility_name(b.visibility);
            d.texture = b.texture.and_then(tex);
            d.color = (b.color != def.color).then(|| ColorValue::from_color(b.color));
            d.pressed_color = (b.pressed_color != def.pressed_color)
                .then(|| ColorValue::from_color(b.pressed_color));
            d.text = (!b.text.is_empty()).then(|| b.text.clone());
            d.font = relative_asset(tree.fonts.path_of(b.font), base);
            d.msdf = tree.fonts.is_msdf(b.font).then_some(true);
            d.font_size = (b.font_size != def.font_size).then_some(b.font_size);
            d.text_color =
                (b.text_color != def.text_color).then(|| ColorValue::from_color(b.text_color));
        }
        NodeKind::TouchJoystick(j) => {
            let def = crate::touch::joystick(j.radius);
            d.radius = Some(j.radius);
            d.knob_radius = (j.knob_radius != def.knob_radius).then_some(j.knob_radius);
            d.actions = (j.actions != def.actions)
                .then(|| j.actions.clone())
                .flatten()
                .map(|[l, r, u, dn]| (l, r, u, dn));
            d.deadzone = (j.deadzone != def.deadzone).then_some(j.deadzone);
            d.visibility_mode = visibility_name(j.visibility);
            d.color =
                (j.base_color != def.base_color).then(|| ColorValue::from_color(j.base_color));
            d.knob_color =
                (j.knob_color != def.knob_color).then(|| ColorValue::from_color(j.knob_color));
        }
        NodeKind::Camera2D(c) => {
            let def = crate::Camera::default();
            d.zoom = (c.zoom != Vec2::ONE).then(|| t2(c.zoom));
            d.current = (!c.current).then_some(false);
            d.offset = (c.offset != Vec2::ZERO).then(|| t2(c.offset));
            let limits = (c.limit_left, c.limit_top, c.limit_right, c.limit_bottom);
            d.limit = (limits
                != (
                    def.limit_left,
                    def.limit_top,
                    def.limit_right,
                    def.limit_bottom,
                ))
                .then_some(limits);
            d.limit_smoothed = c.limit_smoothed.then_some(true);
            d.position_smoothing_speed = c
                .position_smoothing_enabled
                .then_some(c.position_smoothing_speed);
            d.drag_horizontal_enabled = c.drag_horizontal_enabled.then_some(true);
            d.drag_vertical_enabled = c.drag_vertical_enabled.then_some(true);
            d.drag_margins = (c.drag_margins != def.drag_margins).then_some((
                c.drag_margins[0],
                c.drag_margins[1],
                c.drag_margins[2],
                c.drag_margins[3],
            ));
        }
        NodeKind::CanvasLayer {
            layer,
            follow_safe_area,
        } => {
            d.layer = Some(*layer);
            d.follow_safe_area = follow_safe_area.then_some(true);
        }
        NodeKind::Area2D {
            shape: s,
            monitoring,
            collision_layer,
            collision_mask,
        } => {
            d.shape = (!s.is_empty()).then(|| shape(*s));
            d.monitoring = (!monitoring).then_some(false);
            d.collision_layer = (*collision_layer != 1).then_some(*collision_layer);
            d.collision_mask = (*collision_mask != 1).then_some(*collision_mask);
        }
        NodeKind::StaticBody2D {
            shape: s,
            collision_layer,
            one_way,
        } => {
            d.shape = (!s.is_empty()).then(|| shape(*s));
            d.collision_layer = (*collision_layer != 1).then_some(*collision_layer);
            d.one_way = one_way.then_some(true);
        }
        NodeKind::CharacterBody2D(b) => {
            d.shape = Some(shape(b.shape));
            d.collision_layer = (b.collision_layer != 1).then_some(b.collision_layer);
            d.collision_mask = (b.collision_mask != 1).then_some(b.collision_mask);
        }
        NodeKind::RigidBody2D(b) => {
            let def = crate::RigidBody::new(b.shape);
            d.shape = Some(shape(b.shape));
            d.collision_layer = (b.collision_layer != 1).then_some(b.collision_layer);
            d.collision_mask = (b.collision_mask != 1).then_some(b.collision_mask);
            d.mass = (b.mass != def.mass).then_some(b.mass);
            d.gravity_scale = (b.gravity_scale != def.gravity_scale).then_some(b.gravity_scale);
            d.friction = (b.friction != def.friction).then_some(b.friction);
            d.bounce = (b.bounce != def.bounce).then_some(b.bounce);
            d.linear_velocity = (b.linear_velocity != Vec2::ZERO).then(|| t2(b.linear_velocity));
            d.angular_speed = (b.angular_velocity != 0.0).then_some(b.angular_velocity);
            d.linear_damp = (b.linear_damp != 0.0).then_some(b.linear_damp);
            d.angular_damp = (b.angular_damp != 0.0).then_some(b.angular_damp);
            d.lock_rotation = b.lock_rotation.then_some(true);
            d.freeze = b.freeze.then_some(true);
            d.can_sleep = (!b.can_sleep).then_some(false);
            d.contact_monitor = b.contact_monitor.then_some(true);
        }
        NodeKind::AnimationTree(t) => {
            d.tree_root = Some(t.tree_root.clone());
            d.library = t
                .animation_names()
                .filter_map(|n| {
                    t.animation(n)
                        .map(|a| (n.to_owned(), KeyframeAnimationDesc::from_animation(a)))
                })
                .collect();
            d.anim_player = t.anim_player.clone();
            d.root_node = (t.root_node != "..").then(|| t.root_node.clone());
            d.parameters = t
                .parameters()
                .filter_map(|(k, v)| MetaValue::from_variant(v).map(|m| (k.to_owned(), m)))
                .collect();
            d.deterministic = (!t.deterministic).then_some(false);
            d.active = (!t.active).then_some(false);
            d.process_callback =
                (t.process_callback != crate::AnimationProcess::Idle).then_some(t.process_callback);
        }
        NodeKind::AnimationPlayer(p) => {
            d.library = p
                .animation_names()
                .filter_map(|n| {
                    p.animation(n)
                        .map(|a| (n.to_owned(), KeyframeAnimationDesc::from_animation(a)))
                })
                .collect();
            d.autoplay = p.autoplay.clone().map(AutoplayDesc::Name);
            d.root_node = (p.root_node != "..").then(|| p.root_node.clone());
            d.speed_scale = (p.speed_scale != 1.0).then_some(p.speed_scale);
            d.process_callback =
                (p.process_callback != crate::AnimationProcess::Idle).then_some(p.process_callback);
        }
        NodeKind::RayCast2D(r) => {
            let def = crate::RayCast::default();
            d.target_position =
                (r.target_position != def.target_position).then(|| t2(r.target_position));
            d.collision_mask = (r.collision_mask != 1).then_some(r.collision_mask);
            d.enabled = (!r.enabled).then_some(false);
            d.exclude_parent = (!r.exclude_parent).then_some(false);
            d.hit_from_inside = r.hit_from_inside.then_some(true);
            d.collide_with_areas = r.collide_with_areas.then_some(true);
            d.collide_with_bodies = (!r.collide_with_bodies).then_some(false);
        }
        NodeKind::AudioListener2D { current } => {
            d.current_listener = (!current).then_some(false);
        }
        NodeKind::Timer {
            wait_time,
            one_shot,
            autostart,
            ..
        } => {
            d.wait_time = Some(*wait_time);
            d.one_shot = one_shot.then_some(true);
            d.autostart = autostart.then_some(true);
        }
        NodeKind::AudioStreamPlayer {
            stream,
            volume_db,
            pitch_scale,
            autoplay,
            bus,
            spatial,
            ..
        } => {
            if let Some(sp) = spatial {
                let def = crate::Spatial2D::default();
                d.max_distance = (sp.max_distance != def.max_distance).then_some(sp.max_distance);
                d.attenuation = (sp.attenuation != def.attenuation).then_some(sp.attenuation);
                d.panning_strength =
                    (sp.panning_strength != def.panning_strength).then_some(sp.panning_strength);
            }
            d.stream = stream.and_then(|s| relative_asset(tree.audio.path_of(s), base));
            d.bus = (bus != crate::audio::MASTER_BUS).then(|| bus.clone());
            d.looping = stream.and_then(|s| tree.audio.loop_start(s)).map(|_| true);
            d.volume_db = (*volume_db != 0.0).then_some(*volume_db);
            d.pitch_scale = (*pitch_scale != 1.0).then_some(*pitch_scale);
            d.autoplay = autoplay.then_some(AutoplayDesc::Flag(true));
        }
        NodeKind::TileMapLayer(t) => {
            let ts = &t.tile_set;
            d.tile_set = Some(TileSetDesc {
                texture: relative_asset(tree.textures.path_of(ts.texture), base)
                    .unwrap_or_default(),
                tile_size: ts.tile_size,
                atlas_size: Some(ts.atlas_size),
                tiles: {
                    let mut tiles: BTreeMap<crate::AtlasCoords, TileDesc> = BTreeMap::new();
                    fn tile(
                        tiles: &mut BTreeMap<crate::AtlasCoords, TileDesc>,
                        atlas: crate::AtlasCoords,
                    ) -> &mut TileDesc {
                        tiles.entry(atlas).or_insert_with(|| TileDesc {
                            atlas,
                            ..Default::default()
                        })
                    }
                    for (atlas, c) in &ts.collisions {
                        tile(&mut tiles, *atlas).collision = Some((*c).into());
                    }
                    for (atlas, a) in &ts.animations {
                        let d = tile(&mut tiles, *atlas);
                        d.animation_frames = a.frame_durations.clone();
                        d.animation_columns = (a.columns != 0).then_some(a.columns);
                        d.animation_separation = (a.separation != (0, 0)).then_some(a.separation);
                        d.animation_speed = (a.speed != 1.0).then_some(a.speed);
                        d.animation_mode =
                            (a.mode != crate::TileAnimationMode::Default).then_some(a.mode);
                    }
                    for (atlas, o) in &ts.occluders {
                        let d = tile(&mut tiles, *atlas);
                        match o {
                            crate::TileOccluder::Full => d.occluder = true,
                            crate::TileOccluder::Polygon(p) => {
                                d.occluder_polygon = p.iter().map(|v| (v.x, v.y)).collect();
                            }
                        }
                    }
                    for (atlas, data) in &ts.custom_data {
                        tile(&mut tiles, *atlas).custom_data = data
                            .iter()
                            .filter_map(|(k, v)| Some((k.clone(), MetaValue::from_variant(v)?)))
                            .collect();
                    }
                    tiles.into_values().collect()
                },
                occlusion_light_mask: (ts.occlusion_light_mask != 1)
                    .then_some(ts.occlusion_light_mask),
                occlusion_cull_mode: (ts.occlusion_cull_mode != crate::CullMode::Disabled)
                    .then_some(ts.occlusion_cull_mode),
                custom_data_layers: ts
                    .custom_data_layers
                    .iter()
                    .filter_map(|(k, v)| Some((k.clone(), MetaValue::from_variant(v)?)))
                    .collect(),
                terrains: ts
                    .terrains
                    .iter()
                    .map(|t| TerrainDesc {
                        name: t.name.clone(),
                        origin: t.origin,
                        collision: t.collision.into(),
                        occluder: t.occluder,
                    })
                    .collect(),
            });
            for (x, y) in t.used_cells() {
                let (ax, ay) = t.get_cell((x, y)).expect("used cell");
                d.cells.push((x, y, ax, ay));
                if let Some(name) = t.get_cell_terrain((x, y)) {
                    d.cell_terrains.push((x, y, name.to_owned()));
                }
            }
            d.collision_layer = (t.collision_layer != 1).then_some(t.collision_layer);
            d.color = (t.modulate != Color::WHITE).then(|| ColorValue::from_color(t.modulate));
        }
        NodeKind::CpuParticles2D(p) => {
            d.emitting = Some(p.emitting);
            d.amount = Some(p.amount);
            d.lifetime = Some(p.lifetime);
            d.one_shot = p.one_shot.then_some(true);
            d.explosiveness = Some(p.explosiveness);
            d.lifetime_randomness = Some(p.lifetime_randomness);
            d.emission = Some(match p.emission_shape {
                EmissionShape::Point => EmissionDesc::Point,
                EmissionShape::Circle { radius } => EmissionDesc::Circle { radius },
                EmissionShape::Rect { extents } => EmissionDesc::Rect {
                    extents: t2(extents),
                },
                EmissionShape::Ring { inner, outer } => EmissionDesc::Ring { inner, outer },
            });
            d.direction = Some(t2(p.direction));
            d.spread = Some(p.spread);
            d.gravity = Some(t2(p.gravity));
            d.initial_velocity = Some(p.initial_velocity);
            d.angular_velocity = Some(p.angular_velocity);
            d.damping = Some(NumOrRange::Range(p.damping.0, p.damping.1));
            d.scale_amount = Some(p.scale_amount);
            d.scale_end = Some(p.scale_end);
            d.color = col(p.color);
            d.color_end = p.color_end.map(ColorValue::from_color);
            d.texture = p.texture.and_then(tex);
            d.particle_size = Some(p.size);
            d.local_coords = p.local_coords.then_some(true);
            d.seed = (p.seed != 0).then_some(p.seed);
        }
    }

    // Connections into this node from nodes inside the packed subtree.
    let mut subtree = Vec::new();
    collect(tree, root, &mut subtree);
    for &src in &subtree {
        for (signal, target, method) in tree.connections_from(src) {
            if target == id
                && let Some(from) = relative_path(tree, root, id, src)
            {
                d.connections.push(ConnectionDesc {
                    from,
                    signal,
                    method,
                });
            }
        }
    }

    for &c in n.children() {
        d.children.push(describe(tree, root, c, base, writer)?);
    }
    Some(d)
}

fn collect(tree: &SceneTree, id: NodeId, out: &mut Vec<NodeId>) {
    out.push(id);
    if let Some(n) = tree.node(id) {
        for &c in n.children() {
            collect(tree, c, out);
        }
    }
}

//! # rge_core
//!
//! The renderer-independent heart of RGE, a small game engine inspired by Godot.
//!
//! * [`SceneTree`] owns every node. Nodes form a tree, are addressed by
//!   [`NodeId`] or by path (`"Player/Sprite"`, `"../Score"`), and can be
//!   added or freed while the game runs.
//! * Built-in behaviour lives in [`NodeKind`] (Node2D, Sprite2D, Area2D,
//!   Timer, Camera2D, ...). Game logic is attached with a [`Script`], which
//!   receives Godot-style callbacks: `ready`, `process`, `physics_process`,
//!   `on_signal` and `exit_tree`.
//! * Nodes talk through **signals**: `emit_signal` on one node, `connect` a
//!   method name on another.
//! * [`Input`] provides an action map (`is_action_pressed("jump")`).
//! * Text ([`Fonts`], `Label`), screen-space UI (`CanvasLayer`), sprite-sheet
//!   animation (`AnimatedSprite2D`) and sound ([`Audio`], `AudioStreamPlayer`).
//! * In 3D, a [`Camera3D`] sees what `MeshInstance3D` nodes show, in the light
//!   of a [`DirectionalLight3D`] and an [`Environment`], behind all that is 2D.
//!   Places are [`Transform3D`]s; [`CameraView3D`] leads from the screen into the
//!   world and back.
//!
//! This crate has no windowing or GPU dependencies, so the whole game logic
//! can be unit-tested headlessly.

mod animation;
mod animation_tree;
mod astar;
mod audio;
mod body;
mod boxes;
mod camera;
mod camera_3d;
mod character_3d;
mod collide_3d;
mod config;
mod connections;
mod counters;
mod curve;
mod debug;
mod draw2d;
mod environment;
pub mod fs;
mod geometry;
#[cfg(feature = "gltf")]
mod gltf;
mod input;
mod item_list;
mod item_rect;
mod joints;
mod lights;
mod lists;
mod material;
mod material_3d;
mod math;
mod mesh;
mod msdf;
mod names;
mod navigation;
mod node;
#[cfg(feature = "scene")]
mod node_types;
mod order;
mod particles;
mod pass;
mod physics;
mod primitives;
mod properties_3d;
mod raycast;
mod render_3d;
mod render_list;
mod resources_3d;
#[cfg(feature = "scene")]
mod resources_of_files;
mod rich_text;
pub mod rigid;
mod rigid_3d;
mod scene;
#[cfg(feature = "scene")]
pub mod scene_file;
mod script;
mod shapes_3d;
mod space2d;
mod space_3d;
mod stretch;
mod sweep_3d;
mod text;
mod text_edit;
mod texture;
mod theme;
mod tilemap;
pub mod touch;
mod touched;
mod transform_3d;
mod transforms;
mod transforms_3d;
mod tree_view;
mod tween;
pub mod ui;
mod variant;
mod watch;

// Scenes for the tests in here and in `tests`.
#[cfg(test)]
extern crate self as rge_core;
#[cfg(test)]
#[path = "../tests/random_scenes/mixed_3d.rs"]
mod mixed_3d;
#[cfg(test)]
#[path = "../tests/random_scenes/mod.rs"]
mod random_scenes;
#[cfg(test)]
use random_scenes::reference;

pub use animation::{
    Animation, AnimationPlayer, AnimationProcess, Interpolation, Keyframe, LoopMode, Track,
    TrackKind, UpdateMode,
};
pub use animation_tree::{
    AdvanceMode, AnimationNode, AnimationNodeAnimation, AnimationNodeTransition, AnimationTree,
    BlendPoint1D, BlendPoint2D, BlendSpace1D, BlendSpace2D, BlendSpaceMode, BlendTree,
    BlendTreeNode, Filters, MixNode, OneShot, OneShotMixMode, OneShotRequest, PlayMode, State,
    StateMachine, StateMachinePlayback, StateMachineTransition, SwitchMode, SyncMode, Transition,
    TransitionInput,
};
pub use astar::{AStar2D, AStarGrid2D, CellShape, DiagonalMode, Heuristic};
pub use audio::{
    Audio, AudioBus, AudioCommand, MASTER_BUS, SILENT_DB, SoundId, SoundSource, Spatial2D,
    db_to_linear, linear_to_db, synth,
};
pub use body::{CharacterBody, MotionMode, PlatformOnLeave, SlideCollision};
pub use camera::{Camera, CameraState};
pub use camera_3d::{Camera3D, CameraView3D, KeepAspect, Projection};
pub use character_3d::{CharacterBody3D, SlideCollision3D};
pub use config::{ConfigError, ConfigFile};
pub use counters::Counters;
pub use curve::{Curve2D, CurvePoint, PathFollow};
pub use debug::DebugOverlay;
pub use draw2d::{Line2D, LineCap, LineJoint, Polygon2D};
pub use environment::{
    AmbientLightSource, BackgroundMode, DirectionalLight3D, DirectionalShadowMode, Environment,
    OmniLight3D, SpotLight3D, ToneMapper,
};
pub use geometry::{area_centroid_inertia, convex_decompose, is_convex, signed_area2, triangulate};
pub use glam::{
    Affine2, Affine3, Affine3A, EulerRot, IVec2, Mat4, Quat, Vec2, Vec3, Vec4, ivec2, vec2, vec3,
    vec4,
};
#[cfg(feature = "gltf")]
pub use gltf::{Gltf, GltfError};
pub use input::{
    AxisDirection, GamepadAxis, GamepadButton, Input, InputEvent, Key, MouseButton, TextEvent,
};
pub use item_list::{ItemList, ListItem, SelectMode};
pub use joints::{Joint, JointKind};
pub use lights::{CullMode, DirectionalLight, LightOccluder, PointLight, ShadowFilter};
pub use material::{
    BlendMode, LightMode, Material, MaterialId, Materials, RenderMaterials, Shader, ShaderId,
    ShaderUniform, ShaderValue, UniformType,
};
pub use material_3d::{
    CullMode3D, EmissionOperator, Material3DId, Materials3D, ShadingMode, StandardMaterial3D,
    TextureChannel, TextureFilter3D, Transparency,
};
pub use math::{Color, Rect2, Transform2D};
pub use mesh::{
    Aabb, ArrayMesh, BoxMesh, CapsuleMesh, CylinderMesh, Mesh, MeshData, MeshId, MeshInstance3D,
    MeshSurface, Meshes, PlaneMesh, PlaneOrientation, ShadowCasting, SphereMesh, SurfaceData,
};
pub use msdf::{MSDF_PIXEL_RANGE, MSDF_SIZE};
pub use navigation::{
    NavigationAgent, NavigationObstacle, NavigationPolygon, NavigationRegion, NavigationServer,
    NavigationSourceGeometry, NavigationSourceMode, PathPostProcessing,
};
pub use node::{
    AnimatedSprite, Button, ButtonStyle, Node, NodeData, NodeKind, Shape2D, SpriteAnimation,
};
#[cfg(feature = "scene")]
pub use node_types::{
    INSTANCE_OVERRIDES, NodeTypeInfo, PropertyInfo, PropertyKind, PropertySection, node_type,
    node_types,
};
pub use particles::{EmissionShape, Particles};
pub use physics::CollisionPolygon;
pub use properties_3d::{
    NodeType3D, Property3D, Property3DKind, PropertyPath3D, ResourceKind3D, ResourceType3D,
    node_type_3d, node_types_3d, resource_type_3d, resource_types_3d,
};
pub use raycast::{RayCast, RayHit, RayQuery};
pub use render_3d::{
    Batch3D, Batches3D, Frustum3D, MAX_LIGHTS_3D, MAX_SHADOW_VIEWS_3D, Msaa, RenderCone3D,
    RenderInstance3D, RenderLight3D, RenderMesh3D, RenderScene3D, RenderShadow3D,
    RenderShadowView3D, RenderSun3D, RenderTonemap, RenderWorld3D,
};
pub use render_list::{
    CanvasView, DrawItem, DrawList, DrawShape, LightNormal, LightShadow, Lighting, SceneTexture,
};
pub use rich_text::{RichText, RichTextLabel, TextFx, TextStyle};
pub use rigid::{PhysicsSettings, RigidBody};
pub use rigid_3d::{PhysicsSettings3D, RigidBody3D, StaticBody3D};
pub use scene::{NodeId, SceneTree};
#[cfg(feature = "scene")]
pub use scene_file::{PackedScene, SceneError, SceneProblem};
pub use script::{Ctx, Script, ScriptRegistry};
pub use shapes_3d::{Shape3D, ShapeKind3D};
pub use stretch::{ContentScale, ScaleMode, Stretch, StretchAspect, StretchMode};
pub use text::{FontId, Fonts, HAlign, PlacedGlyph};
pub use text_edit::{LineWrappingMode, TextEdit};
pub use texture::{Image, TextureId, TextureUpload, Textures};
pub use theme::{NodeTheme, StyleBox, Theme, ThemeDataType, ThemeId, ThemeValue, Themes};
pub use tilemap::{
    AtlasCoords, Cell, Terrain, TileAnimation, TileAnimationMode, TileChoice, TileCollider,
    TileCollision, TileMapLayer, TileOccluder, TileSet,
};
pub use touch::{TouchJoystick, TouchPhase, TouchPoint, TouchScreenButton, TouchVisibility};
pub use transform_3d::Transform3D;
pub use tree_view::{Tree, TreeCellMode, TreeItemId, TreeSelectMode};
pub use tween::{Ease, Trans, TweenBuilder, TweenId, TweenProperty, TweenValue, ease};
pub use ui::{
    BoxAlignment, Container, ContainerKind, FillMode, LineEdit, OptionButton, ProgressBar,
    ScrollMode, Slider,
};
pub use variant::Variant;
pub use watch::FileWatcher;

/// Everything a game usually needs, in one import.
pub mod prelude {
    pub use crate::{
        Affine3, AmbientLightSource, Animation, AnimationNode, AnimationPlayer, AnimationTree,
        ArrayMesh, BackgroundMode, BlendSpace1D, BlendSpace2D, BlendTree, BoxMesh, Camera,
        Camera3D, CameraView3D, CapsuleMesh, CharacterBody3D, Color, ConfigFile, ContentScale, Ctx,
        CullMode, CullMode3D, Curve2D, CylinderMesh, DirectionalLight3D, DirectionalShadowMode,
        Ease, EmissionOperator, Environment, EulerRot, FontId, GamepadAxis, GamepadButton, HAlign,
        IVec2, Input, KeepAspect, Key, LineCap, LineJoint, LoopMode, Mat4, Material3DId, Mesh,
        MeshId, MeshInstance3D, MeshSurface, MouseButton, Msaa, Node, NodeId, NodeKind,
        OmniLight3D, OneShot, OneShotRequest, PlaneMesh, PlaneOrientation, Projection, Quat,
        RayHit, RayQuery, Rect2, RigidBody3D, ScaleMode, SceneTree, Script, ShadingMode,
        ShadowCasting, Shape2D, Shape3D, ShapeKind3D, SoundId, SphereMesh, SpotLight3D,
        StandardMaterial3D, StateMachine, StateMachineTransition, StaticBody3D, StretchAspect,
        StretchMode, TextureChannel, TextureFilter3D, TextureId, ToneMapper, TouchPhase,
        TouchVisibility, Trans, Transform2D, Transform3D, Transparency, Variant, Vec2, Vec3, Vec4,
        ivec2, synth, vec2, vec3, vec4,
    };
    #[cfg(feature = "gltf")]
    pub use crate::{Gltf, GltfError};
}

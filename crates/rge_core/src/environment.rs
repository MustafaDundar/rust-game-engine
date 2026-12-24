//! What lights a 3D scene and what is behind it: `DirectionalLight3D`, and the
//! `Environment` of a `WorldEnvironment`.

use crate::{Color, NodeId, NodeKind, SceneTree};

/// Settings of a [`NodeKind::DirectionalLight3D`], a sun: it shines along its
/// -Z, everywhere the same. Where it stands does not matter. Defaults match
/// Godot.
///
/// ```
/// use rge_core::prelude::*;
/// let mut tree = SceneTree::new();
/// let light = DirectionalLight3D {
///     light_energy: 0.8,
///     ..Default::default()
/// };
/// // From above, and a bit from the side.
/// let sun = Node::directional_light_3d("Sun", light)
///     .with_rotation_degrees_3d(vec3(-50.0, 30.0, 0.0));
/// let sun = tree.add_child(tree.root(), sun);
/// assert!(tree.global_forward_3d(sun).y < 0.0);
/// ```
///
/// The first visible one in tree order counts, without shadows yet. Later
/// versions add fields: end with `..Default::default()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirectionalLight3D {
    pub light_color: Color,
    /// With 1, a white surface that faces the light has the color of the light.
    pub light_energy: f32,
}

impl Default for DirectionalLight3D {
    fn default() -> Self {
        Self {
            light_color: Color::WHITE,
            light_energy: 1.0,
        }
    }
}

/// What is seen where there is nothing in 3D.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BackgroundMode {
    /// [`SceneTree::clear_color`].
    #[default]
    ClearColor,
    /// The `background_color` of the [`Environment`].
    Color,
}

/// Where the light comes from that is the same on all sides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AmbientLightSource {
    /// It has the color of the background.
    #[default]
    Background,
    /// There is none.
    Disabled,
    /// The `ambient_light_color` of the [`Environment`], times its energy.
    Color,
}

/// Settings of a [`NodeKind::WorldEnvironment`]. Defaults match Godot.
///
/// ```
/// use rge_core::prelude::*;
/// use rge_core::AmbientLightSource;
/// let mut tree = SceneTree::new();
/// let environment = Environment {
///     ambient_light_source: AmbientLightSource::Color,
///     ambient_light_color: Color::hex(0x404850),
///     ..Default::default()
/// };
/// tree.add_child(tree.root(), Node::world_environment("World", environment));
/// ```
///
/// Later versions add fields: end with `..Default::default()`.
#[derive(Clone, Debug, PartialEq)]
pub struct Environment {
    pub background_mode: BackgroundMode,
    /// For [`BackgroundMode::Color`].
    pub background_color: Color,
    pub ambient_light_source: AmbientLightSource,
    /// For [`AmbientLightSource::Color`], like the energy.
    pub ambient_light_color: Color,
    pub ambient_light_energy: f32,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            background_mode: BackgroundMode::ClearColor,
            background_color: Color::BLACK,
            ambient_light_source: AmbientLightSource::Background,
            ambient_light_color: Color::BLACK,
            ambient_light_energy: 1.0,
        }
    }
}

impl SceneTree {
    /// The settings of a `DirectionalLight3D`.
    pub fn directional_light_3d(&self, id: NodeId) -> Option<&DirectionalLight3D> {
        match &self.node(id)?.kind {
            NodeKind::DirectionalLight3D(l) => Some(l),
            _ => None,
        }
    }

    /// Like [`Self::directional_light_3d`], to change them.
    pub fn directional_light_3d_mut(&mut self, id: NodeId) -> Option<&mut DirectionalLight3D> {
        match &mut self.untouched_mut(id)?.kind {
            NodeKind::DirectionalLight3D(l) => Some(l),
            _ => None,
        }
    }

    /// The settings of a `WorldEnvironment`.
    pub fn environment(&self, id: NodeId) -> Option<&Environment> {
        match &self.node(id)?.kind {
            NodeKind::WorldEnvironment(e) => Some(e),
            _ => None,
        }
    }

    /// Like [`Self::environment`], to change them.
    pub fn environment_mut(&mut self, id: NodeId) -> Option<&mut Environment> {
        match &mut self.untouched_mut(id)?.kind {
            NodeKind::WorldEnvironment(e) => Some(e),
            _ => None,
        }
    }
}

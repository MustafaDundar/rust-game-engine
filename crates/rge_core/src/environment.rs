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
/// The first visible one in tree order counts. Later
/// versions add fields: end with `..Default::default()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DirectionalLight3D {
    pub light_color: Color,
    /// With 1, a white surface that faces the light has the color of the light.
    pub light_energy: f32,
    /// How strong its reflection on shiny surfaces is, 0 for none.
    pub light_specular: f32,
    /// Things in the way of the light throw shadows. Off by default, as in
    /// Godot: all that throws one is drawn again for each light.
    pub shadow_enabled: bool,
    /// Keeps surfaces from shadowing themselves, which shows as stripes. With too
    /// much, shadows come off the things that throw them.
    pub shadow_bias: f32,
    /// The same, moved along the normal of the surface instead.
    pub shadow_normal_bias: f32,
    /// 1 for shadows without any of this light, 0 for none.
    pub shadow_opacity: f32,
    /// How soft the edges are.
    pub shadow_blur: f32,
    pub directional_shadow_mode: DirectionalShadowMode,
    /// Where the first part ends, as a share of `directional_shadow_max_distance`.
    pub directional_shadow_split_1: f32,
    pub directional_shadow_split_2: f32,
    pub directional_shadow_split_3: f32,
    /// Where shadows begin to fade out, as a share of the same.
    pub directional_shadow_fade_start: f32,
    /// In meters from the camera. What is farther away has no shadow. Less makes
    /// all nearer ones sharper.
    pub directional_shadow_max_distance: f32,
}

/// How the shadows of a [`DirectionalLight3D`] share their picture, from the
/// camera into the distance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DirectionalShadowMode {
    /// One part for all. The fastest, for small scenes and views from above.
    Orthogonal,
    /// A sharp part nearby and one for the rest.
    Parallel2Splits,
    /// Four parts, each coarser than the one before.
    #[default]
    Parallel4Splits,
}

impl Default for DirectionalLight3D {
    fn default() -> Self {
        Self {
            light_color: Color::WHITE,
            light_energy: 1.0,
            light_specular: 1.0,
            shadow_enabled: false,
            shadow_bias: 0.1,
            shadow_normal_bias: 2.0,
            shadow_opacity: 1.0,
            shadow_blur: 1.0,
            directional_shadow_mode: DirectionalShadowMode::default(),
            directional_shadow_split_1: 0.1,
            directional_shadow_split_2: 0.2,
            directional_shadow_split_3: 0.5,
            directional_shadow_fade_start: 0.8,
            directional_shadow_max_distance: 100.0,
        }
    }
}

/// Settings of a [`NodeKind::OmniLight3D`], a lamp that shines to all sides from
/// where it stands. Defaults match Godot. Only its place counts, not its scale.
///
/// Later versions add fields: end with `..Default::default()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OmniLight3D {
    pub light_color: Color,
    pub light_energy: f32,
    /// How strong its reflection on shiny surfaces is, 0 for none.
    pub light_specular: f32,
    /// In meters. Nothing farther away gets light.
    pub omni_range: f32,
    /// How fast the light gets weaker on its way: the power of the distance. 2 is
    /// as in nature, 0 stays bright until shortly before the end.
    pub omni_attenuation: f32,
    /// Things in the way of the light throw shadows. Off by default, as in
    /// Godot: all that throws one is drawn again for each light.
    pub shadow_enabled: bool,
    /// Keeps surfaces from shadowing themselves, which shows as stripes. With too
    /// much, shadows come off the things that throw them.
    pub shadow_bias: f32,
    /// The same, moved along the normal of the surface instead.
    pub shadow_normal_bias: f32,
    /// 1 for shadows without any of this light, 0 for none.
    pub shadow_opacity: f32,
    /// How soft the edges are.
    pub shadow_blur: f32,
}

impl Default for OmniLight3D {
    fn default() -> Self {
        Self {
            light_color: Color::WHITE,
            light_energy: 1.0,
            light_specular: 0.5,
            omni_range: 5.0,
            omni_attenuation: 1.0,
            shadow_enabled: false,
            shadow_bias: 0.1,
            shadow_normal_bias: 1.0,
            shadow_opacity: 1.0,
            shadow_blur: 1.0,
        }
    }
}

/// Settings of a [`NodeKind::SpotLight3D`], a lamp that shines in a cone along
/// its -Z. Defaults match Godot. Its scale does not count.
///
/// Later versions add fields: end with `..Default::default()`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpotLight3D {
    pub light_color: Color,
    pub light_energy: f32,
    /// How strong its reflection on shiny surfaces is, 0 for none.
    pub light_specular: f32,
    /// In meters. Nothing farther away gets light.
    pub spot_range: f32,
    /// As [`OmniLight3D::omni_attenuation`].
    pub spot_attenuation: f32,
    /// From the middle of the cone to its side, in degrees.
    pub spot_angle: f32,
    /// How soft the side of the cone is: more is harder.
    pub spot_angle_attenuation: f32,
    /// Things in the way of the light throw shadows. Off by default, as in
    /// Godot: all that throws one is drawn again for each light.
    pub shadow_enabled: bool,
    /// Keeps surfaces from shadowing themselves, which shows as stripes. With too
    /// much, shadows come off the things that throw them.
    pub shadow_bias: f32,
    /// The same, moved along the normal of the surface instead.
    pub shadow_normal_bias: f32,
    /// 1 for shadows without any of this light, 0 for none.
    pub shadow_opacity: f32,
    /// How soft the edges are.
    pub shadow_blur: f32,
}

impl Default for SpotLight3D {
    fn default() -> Self {
        Self {
            light_color: Color::WHITE,
            light_energy: 1.0,
            light_specular: 0.5,
            spot_range: 5.0,
            spot_attenuation: 1.0,
            spot_angle: 45.0,
            spot_angle_attenuation: 1.0,
            shadow_enabled: false,
            shadow_bias: 0.03,
            shadow_normal_bias: 1.0,
            shadow_opacity: 1.0,
            shadow_blur: 1.0,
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

/// How light becomes the colors of the screen, which can show none that is
/// brighter than white (Godot's `Environment.ToneMapper`). For everything 3D,
/// also the background, never for 2D.
///
/// For `Reinhardt`, `Filmic` and `Aces` the `tonemap_white` of the
/// [`Environment`] is the light that becomes white. With its default of 1 they
/// still cut highlights off: **use 6 or more for soft ones**. It does nothing for
/// `Linear` and `Agx`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ToneMapper {
    /// Colors stay as they are, and all that is brighter than white is cut off.
    #[default]
    Linear,
    /// A simple curve that makes everything a bit darker. With a white of 1 the
    /// same as `Linear`.
    Reinhardt,
    /// Like film: more contrast in the shadows, soft highlights.
    Filmic,
    /// More contrast and stronger colors, which turn white where they are
    /// bright.
    Aces,
    /// Soft highlights that keep their color for long, a bit darker and paler
    /// than the others. It has a white of its own, `tonemap_agx_white`.
    Agx,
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
    pub tonemap_mode: ToneMapper,
    /// The light is multiplied by this before anything else, 0 to 1000.
    pub tonemap_exposure: f32,
    /// How much light is white, 1 to 1000. Not for [`ToneMapper::Linear`], nor
    /// for [`ToneMapper::Agx`]. With 1, `Reinhardt` is the same picture as
    /// `Linear`, and `Filmic` and `Aces` still cut at 1: use 6 or more for soft
    /// highlights.
    pub tonemap_white: f32,
    /// The same for [`ToneMapper::Agx`], 2 to 1000.
    pub tonemap_agx_white: f32,
    /// For [`ToneMapper::Agx`], 0.1 to 10.
    pub tonemap_agx_contrast: f32,
}

impl Default for Environment {
    fn default() -> Self {
        Self {
            background_mode: BackgroundMode::ClearColor,
            background_color: Color::BLACK,
            ambient_light_source: AmbientLightSource::Background,
            ambient_light_color: Color::BLACK,
            ambient_light_energy: 1.0,
            tonemap_mode: ToneMapper::Linear,
            tonemap_exposure: 1.0,
            tonemap_white: 1.0,
            tonemap_agx_white: 16.29,
            tonemap_agx_contrast: 1.25,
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

    /// The settings of an `OmniLight3D`.
    pub fn omni_light_3d(&self, id: NodeId) -> Option<&OmniLight3D> {
        match &self.node(id)?.kind {
            NodeKind::OmniLight3D(l) => Some(l),
            _ => None,
        }
    }

    /// Like [`Self::omni_light_3d`], to change them.
    pub fn omni_light_3d_mut(&mut self, id: NodeId) -> Option<&mut OmniLight3D> {
        match &mut self.untouched_mut(id)?.kind {
            NodeKind::OmniLight3D(l) => Some(l),
            _ => None,
        }
    }

    /// The settings of a `SpotLight3D`.
    pub fn spot_light_3d(&self, id: NodeId) -> Option<&SpotLight3D> {
        match &self.node(id)?.kind {
            NodeKind::SpotLight3D(l) => Some(l),
            _ => None,
        }
    }

    /// Like [`Self::spot_light_3d`], to change them.
    pub fn spot_light_3d_mut(&mut self, id: NodeId) -> Option<&mut SpotLight3D> {
        match &mut self.untouched_mut(id)?.kind {
            NodeKind::SpotLight3D(l) => Some(l),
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

use glam::{Affine2, Vec2};

use crate::{Color, TextureId};

/// How a quad is filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawShape {
    Rect,
    Circle,
    /// The triangle with corners at the unit square's (0,0), (1,0) and (1,1);
    /// see [`DrawItem::triangle_transform`].
    Triangle,
    /// A soft round light: brightest in the middle, fading to nothing at the
    /// edge (a `PointLight2D` without a texture).
    Light,
    /// A rectangle with rounded corners (a [`crate::StyleBox`]). `uv` holds
    /// `[half width, half height, corner radius, feather]` in the item's own
    /// pixels; a feather blurs the edge (shadows).
    RoundRect,
    /// The outline of a rounded rectangle: `uv` is `[half width, half height,
    /// corner radius, border width]`.
    RoundRing,
    /// A glyph of an MSDF font (see [`crate::Fonts::msdf`]): the texture holds
    /// distances to its outline.
    Msdf,
    /// The same glyph made thicker, drawn below it as an outline (Godot's
    /// `draw_msdf_texture_rect_region` with an outline).
    MsdfOutline {
        /// Width of the distance range of the texture, in texels.
        range: u8,
        /// How much thicker on each side, in hundredths of a texel.
        grow: u16,
    },
}

impl DrawShape {
    /// The shader's number for this shape.
    pub fn id(self) -> u32 {
        match self {
            Self::Rect => 0,
            Self::Circle => 1,
            Self::Triangle => 2,
            Self::Light => 3,
            // 4 to 6 are the renderer's own (shadowed lights).
            Self::RoundRect => 7,
            Self::RoundRing => 8,
            Self::Msdf => 9,
            Self::MsdfOutline { .. } => 10,
        }
    }

    /// What else the shader needs to know: for glyphs of MSDF fonts the
    /// distance range in texels, and how much of it an outline adds.
    pub fn params(self) -> [f32; 4] {
        match self {
            Self::Msdf => [crate::MSDF_PIXEL_RANGE, 0.0, 0.0, 0.0],
            Self::MsdfOutline { range, grow } => {
                let range = f32::from(range).max(1.0);
                [range, f32::from(grow) * 0.01 / range, 0.0, 0.0]
            }
            _ => [0.0; 4],
        }
    }
}

/// One quad to draw. `transform` maps the unit square `(0,0)..(1,1)` into world space.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawItem {
    pub transform: Affine2,
    pub color: Color,
    pub texture: TextureId,
    pub shape: DrawShape,
    /// Texture coordinates `[u0, v0, u1, v1]`.
    pub uv: [f32; 4],
    pub z: i32,
    /// Canvas layer (0 = world). Items are sorted by layer, then z.
    pub layer: i32,
    /// Drawn in window coordinates, ignoring the camera (inside a `CanvasLayer`).
    pub screen_space: bool,
    /// Only the part inside this rectangle is drawn: `[min x, min y, max x,
    /// max y]` in viewport coordinates (a `ScrollContainer` clips its content).
    pub clip: Option<[f32; 4]>,
    /// Blend mode, light mode or shader ([`crate::MaterialId::NONE`] for none).
    pub material: crate::MaterialId,
}

impl DrawItem {
    /// The transform that makes a [`DrawShape::Triangle`] item cover `a b c`.
    pub fn triangle_transform(a: Vec2, b: Vec2, c: Vec2) -> Affine2 {
        Affine2::from_cols(b - a, c - b, a)
    }
}

/// Everything the renderer needs for one frame, produced by [`crate::SceneTree::draw_list`].
#[derive(Clone, Debug)]
pub struct DrawList {
    pub clear_color: Color,
    /// World position shown at the center of the window.
    pub camera_center: Vec2,
    pub camera_zoom: Vec2,
    /// Size of the game's viewport (see [`crate::ContentScale`]).
    pub viewport: Vec2,
    /// Where the viewport is drawn inside the window.
    pub stretch: crate::Stretch,
    /// Items in back-to-front order.
    pub items: Vec<DrawItem>,
    /// 2D lighting of the world (not of `CanvasLayer`s), when the scene has a
    /// `CanvasModulate` or lights.
    pub lighting: Option<Lighting>,
    /// The materials items refer to, and their shaders.
    pub materials: crate::RenderMaterials,
    /// Seconds since the game started (shaders' `time`).
    pub time: f32,
    /// Other scenes, to draw into textures before this one (see
    /// [`crate::SceneTree::draw_scene`]).
    pub scene_textures: Vec<SceneTexture>,
    /// What is drawn behind the items, in place of `clear_color`: the 3D world.
    /// `None` without a `Camera3D`.
    pub scene_3d: Option<crate::RenderScene3D>,
}

/// A picture of another scene tree, for a texture of this one.
#[derive(Clone, Debug)]
pub struct SceneTexture {
    pub texture: TextureId,
    /// Size of the picture in pixels.
    pub size: (u32, u32),
    /// Which scene tree `list` and `uploads` come from: their ids of textures
    /// and materials belong to it.
    pub source: u64,
    pub list: DrawList,
    pub uploads: Vec<crate::TextureUpload>,
}

/// The part of a scene to draw, instead of what its `Camera2D` shows.
///
/// Positions are those of the canvas: the world and, moved along with it, what
/// is in `CanvasLayer`s, which covers the game's window from the origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasView {
    /// Size of the picture, in units of the scene that shows it.
    pub size: Vec2,
    /// Pixels for each of those units (the window's scale factor).
    pub scale: f32,
    /// The canvas position shown in the middle.
    pub center: Vec2,
    pub zoom: f32,
}

impl CanvasView {
    /// Maps canvas positions to positions in the picture.
    pub fn transform(&self) -> Affine2 {
        Affine2::from_scale_angle_translation(
            Vec2::splat(self.zoom),
            0.0,
            self.size * 0.5 - self.center * self.zoom,
        )
    }
}

/// What lights the world: each world pixel is its color times
/// `ambient + the lights`, as in Godot's 2D renderer.
#[derive(Clone, Debug, PartialEq)]
pub struct Lighting {
    /// The `CanvasModulate` color (white without one).
    pub ambient: Color,
    /// Lights as world-space items; alpha holds half the energy.
    pub lights: Vec<DrawItem>,
    /// For each light, how it shades normal-mapped items.
    pub light_normals: Vec<LightNormal>,
    /// Textures that have a normal map, with it.
    pub normal_maps: Vec<(crate::TextureId, crate::TextureId)>,
    /// Shadows of the lights that cast them.
    pub shadows: Vec<LightShadow>,
}

/// Where a light comes from, for normal maps (Godot's light vector).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LightNormal {
    /// A light at `position` (world space), `height` pixels above the canvas.
    Point { position: Vec2, height: f32 },
    /// Light coming from `toward` (a unit vector pointing at the light),
    /// raised toward the viewer by `height` (0 to 1).
    Directional { toward: Vec2, height: f32 },
}

/// Where a shadow-casting light (`lights[light]`) doesn't reach: the
/// triangles behind every `LightOccluder2D` edge facing it.
#[derive(Clone, Debug, PartialEq)]
pub struct LightShadow {
    pub light: usize,
    /// The light's `shadow_color`: what shadowed areas get instead.
    pub color: Color,
    pub triangles: Vec<DrawItem>,
    /// Where the shadows come from (the light's position), in world space.
    pub origin: Vec2,
    pub filter: crate::ShadowFilter,
    pub filter_smooth: f32,
}

impl DrawList {
    /// Visible world rectangle as `(min, max)`.
    pub fn view_bounds(&self) -> (Vec2, Vec2) {
        let half = self.viewport * 0.5 / self.camera_zoom;
        (self.camera_center - half, self.camera_center + half)
    }
}

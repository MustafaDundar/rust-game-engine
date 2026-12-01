use glam::{Affine2, Vec2};

use crate::{Color, TextureId};

/// How a quad is filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawShape {
    Rect = 0,
    Circle = 1,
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
}

impl DrawList {
    /// Visible world rectangle as `(min, max)`.
    pub fn view_bounds(&self) -> (Vec2, Vec2) {
        let half = self.viewport * 0.5 / self.camera_zoom;
        (self.camera_center - half, self.camera_center + half)
    }
}

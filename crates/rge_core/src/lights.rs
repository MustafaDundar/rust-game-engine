//! 2D lighting nodes: Godot's `CanvasModulate` (the color everything in the
//! world is tinted by) and `PointLight2D` (light added on top of that).

use glam::{Affine2, Vec2};

use crate::render_list::{DrawItem, DrawShape, Lighting};
use crate::{Color, NodeKind, SceneTree, TextureId};

/// State of a `PointLight2D`. Defaults follow Godot's (white, energy 1).
/// Without a texture it is a soft round light of `radius` pixels; with one,
/// the texture (scaled by `texture_scale`) is the light's shape, as in Godot.
#[derive(Clone, Debug, PartialEq)]
pub struct PointLight {
    pub enabled: bool,
    pub color: Color,
    /// Brightness; up to 2 is shown (lights can make things brighter than
    /// their own colors).
    pub energy: f32,
    pub texture: Option<TextureId>,
    pub texture_scale: f32,
    /// Size of the built-in soft light (without a texture).
    pub radius: f32,
    /// Moves the light from the node's position.
    pub offset: Vec2,
}

impl Default for PointLight {
    fn default() -> Self {
        Self {
            enabled: true,
            color: Color::WHITE,
            energy: 1.0,
            texture: None,
            texture_scale: 1.0,
            radius: 128.0,
            offset: Vec2::ZERO,
        }
    }
}

impl SceneTree {
    /// The world's lighting this frame: the first visible `CanvasModulate`
    /// outside canvas layers (white without one) and every enabled light.
    /// `None` when the scene has neither, so nothing changes.
    pub(crate) fn lighting(&self) -> Option<Lighting> {
        let mut ambient = None;
        let mut lights = Vec::new();
        for id in self.tree_order() {
            let Some(n) = self.node(id) else { continue };
            match &n.kind {
                NodeKind::CanvasModulate { color } => {
                    if ambient.is_none()
                        && self.is_visible_in_tree(id)
                        && !self.is_in_canvas_layer(id)
                    {
                        ambient = Some(*color);
                    }
                }
                NodeKind::PointLight2D(l) => {
                    if !l.enabled || !self.is_visible_in_tree(id) || self.is_in_canvas_layer(id) {
                        continue;
                    }
                    let (size, texture, shape) = match l
                        .texture
                        .and_then(|t| self.textures.size(t).map(|s| (t, s)))
                    {
                        Some((t, (w, h))) => (
                            Vec2::new(w as f32, h as f32) * l.texture_scale,
                            t,
                            DrawShape::Rect,
                        ),
                        None => (
                            Vec2::splat(l.radius * 2.0 * l.texture_scale),
                            TextureId::WHITE,
                            DrawShape::Light,
                        ),
                    };
                    // Energy rides in alpha, halved: the light map is stored at half strength.
                    let mut color = l.color;
                    color.a = (l.energy * 0.5).clamp(0.0, 1.0);
                    lights.push(DrawItem {
                        transform: n.global
                            * Affine2::from_scale_angle_translation(
                                size,
                                0.0,
                                l.offset - size * 0.5,
                            ),
                        color,
                        texture,
                        shape,
                        uv: [0.0, 0.0, 1.0, 1.0],
                        z: 0,
                        layer: 0,
                        screen_space: false,
                        clip: None,
                    });
                }
                _ => {}
            }
        }
        if ambient.is_none() && lights.is_empty() {
            return None;
        }
        Some(Lighting {
            ambient: ambient.unwrap_or(Color::WHITE),
            lights,
        })
    }

    pub fn point_light(&self, id: crate::NodeId) -> Option<&PointLight> {
        match &self.node(id)?.kind {
            NodeKind::PointLight2D(l) => Some(l),
            _ => None,
        }
    }

    pub fn point_light_mut(&mut self, id: crate::NodeId) -> Option<&mut PointLight> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::PointLight2D(l) => Some(l),
            _ => None,
        }
    }
}

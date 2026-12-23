//! 2D lighting nodes: Godot's `CanvasModulate` (the color everything in the
//! world is tinted by), `PointLight2D` and `DirectionalLight2D` (light added
//! on top of that) and `LightOccluder2D` (an outline that casts shadows from
//! lights). Textures with a normal map ([`crate::Textures::set_normal_map`])
//! are shaded by where each light comes from.

use glam::{Affine2, Vec2};

use crate::lists::Tag;
use crate::render_list::{DrawItem, DrawShape, LightNormal, LightShadow, Lighting};
use crate::{Color, NodeKind, SceneTree, TextureId};

/// Which edges of an occluder cast shadows, by their winding as seen from
/// the light (Godot's `OccluderPolygon2D.CullMode`).
///
/// For an outline listed clockwise on screen (y down), `Clockwise` keeps the
/// edges facing the light, so the occluder's own area is in shadow, and
/// `CounterClockwise` keeps the far edges: the occluder stays lit and its
/// shadow starts behind it. Listed the other way round, the two swap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum CullMode {
    /// Every edge casts a shadow (the occluder's own area is shaded too).
    #[default]
    Disabled,
    /// Edges that run clockwise around the light don't cast.
    Clockwise,
    /// Edges that run counter-clockwise around the light don't cast.
    CounterClockwise,
}

/// State of a `LightOccluder2D` (with its `OccluderPolygon2D` folded in).
/// Lights with `shadow_enabled` don't shine past its outline.
#[derive(Clone, Debug, PartialEq)]
pub struct LightOccluder {
    /// Outline in the node's local space.
    pub polygon: Vec<Vec2>,
    /// A loop (the last point joins the first) or an open line.
    pub closed: bool,
    pub cull_mode: CullMode,
    /// Lights whose `shadow_item_cull_mask` shares a bit with this cast shadows from it.
    pub occluder_light_mask: u32,
}

impl Default for LightOccluder {
    fn default() -> Self {
        Self {
            polygon: Vec::new(),
            closed: true,
            cull_mode: CullMode::Disabled,
            occluder_light_mask: 1,
        }
    }
}

impl LightOccluder {
    pub fn new(polygon: impl Into<Vec<Vec2>>) -> Self {
        Self {
            polygon: polygon.into(),
            ..Self::default()
        }
    }

    /// The edges of the outline, as point index pairs.
    fn edges(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let n = self.polygon.len();
        let count = match n {
            0 | 1 => 0,
            2 => 1,
            _ if self.closed => n,
            _ => n - 1,
        };
        (0..count).map(move |i| (i, (i + 1) % n))
    }
}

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
    /// How far above the canvas the light is, in pixels, for normal maps
    /// (Godot's `height`): at 0 light only grazes bumps from the side.
    pub height: f32,
    /// Cast shadows from `LightOccluder2D`s (off by default, as in Godot).
    pub shadow_enabled: bool,
    /// What shadowed areas get instead of the light: transparent black
    /// (Godot's default) means none of it; its alpha is the strength.
    pub shadow_color: Color,
    /// Occluders whose `occluder_light_mask` shares a bit with this cast shadows.
    pub shadow_item_cull_mask: u32,
    /// Soft shadow edges (Godot's PCF filters).
    pub shadow_filter: ShadowFilter,
    /// Widens the soft edges of a PCF filter (0 and up, as in Godot).
    pub shadow_filter_smooth: f32,
}

/// How shadow edges are filtered (Godot's `Light2D.ShadowFilter`). As in
/// Godot, the soft edge is an angle around the light, so it widens with
/// distance from it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum ShadowFilter {
    /// Hard edges.
    #[default]
    None,
    /// 5 samples.
    Pcf5,
    /// 13 samples: softer.
    Pcf13,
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
            height: 0.0,
            shadow_enabled: false,
            shadow_color: Color::TRANSPARENT,
            shadow_item_cull_mask: 1,
            shadow_filter: ShadowFilter::None,
            shadow_filter_smooth: 0.0,
        }
    }
}

/// State of a `DirectionalLight2D`: light from one direction over the whole
/// world, like the sun or the moon. It shines along the node's +y axis (down
/// when unrotated), and its shadows stretch away from it.
#[derive(Clone, Debug, PartialEq)]
pub struct DirectionalLight {
    pub enabled: bool,
    pub color: Color,
    /// Brightness, as for point lights.
    pub energy: f32,
    /// For normal maps: 0 lights bumps from the side, 1 straight from the
    /// front (Godot's `height`).
    pub height: f32,
    /// How long shadows get, in pixels (Godot's `max_distance`).
    pub max_distance: f32,
    pub shadow_enabled: bool,
    pub shadow_color: Color,
    pub shadow_item_cull_mask: u32,
    pub shadow_filter: ShadowFilter,
    pub shadow_filter_smooth: f32,
}

impl Default for DirectionalLight {
    fn default() -> Self {
        Self {
            enabled: true,
            color: Color::WHITE,
            energy: 1.0,
            height: 0.0,
            max_distance: 10000.0,
            shadow_enabled: false,
            shadow_color: Color::TRANSPARENT,
            shadow_item_cull_mask: 1,
            shadow_filter: ShadowFilter::None,
            shadow_filter_smooth: 0.0,
        }
    }
}

/// A light that casts shadows, before its shadows are built.
struct ShadowCaster {
    light: usize,
    /// Where shadows come from: a point, or a direction (shadows run along it).
    source: ShadowSource,
    color: Color,
    mask: u32,
    filter: ShadowFilter,
    filter_smooth: f32,
}

enum ShadowSource {
    Point { at: Vec2, reach: f32 },
    Directional { dir: Vec2, length: f32 },
}

impl SceneTree {
    /// The world's lighting this frame: the first visible `CanvasModulate`
    /// outside canvas layers (white without one) and every enabled light.
    /// `None` when the scene has neither, so nothing changes. `view` is the
    /// visible world rectangle, which directional lights cover.
    pub(crate) fn lighting(&self, view: (Vec2, Vec2)) -> Option<Lighting> {
        let mut ambient = None;
        let mut lights = Vec::new();
        let mut light_normals = Vec::new();
        let mut shadows = Vec::new();
        let mut shadow_casters: Vec<ShadowCaster> = Vec::new();
        let kinds = [
            Tag::CanvasModulate,
            Tag::PointLight2D,
            Tag::DirectionalLight2D,
        ];
        for &id in self.nodes_of(kinds).iter() {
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
                    let transform = n.global
                        * Affine2::from_scale_angle_translation(size, 0.0, l.offset - size * 0.5);
                    if l.shadow_enabled {
                        // Shadows reach as far as the light's farthest corner.
                        let at = n.global.translation;
                        let reach = [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE]
                            .map(|c| transform.transform_point2(c).distance(at))
                            .into_iter()
                            .fold(0.0, f32::max);
                        shadow_casters.push(ShadowCaster {
                            light: lights.len(),
                            source: ShadowSource::Point { at, reach },
                            color: l.shadow_color,
                            mask: l.shadow_item_cull_mask,
                            filter: l.shadow_filter,
                            filter_smooth: l.shadow_filter_smooth,
                        });
                    }
                    light_normals.push(LightNormal::Point {
                        position: n.global.transform_point2(l.offset),
                        height: l.height,
                    });
                    lights.push(DrawItem {
                        transform,
                        color,
                        texture,
                        shape,
                        uv: [0.0, 0.0, 1.0, 1.0],
                        z: 0,
                        layer: 0,
                        screen_space: false,
                        clip: None,
                        material: crate::MaterialId::NONE,
                    });
                }
                NodeKind::DirectionalLight2D(l) => {
                    if !l.enabled || !self.is_visible_in_tree(id) || self.is_in_canvas_layer(id) {
                        continue;
                    }
                    let dir = n.global.matrix2.y_axis.normalize_or(Vec2::Y);
                    // A quad well past the view (the camera may rotate).
                    let (min, max) = view;
                    let pad = (max - min).max_element();
                    let (min, max) = (min - Vec2::splat(pad), max + Vec2::splat(pad));
                    let mut color = l.color;
                    color.a = (l.energy * 0.5).clamp(0.0, 1.0);
                    if l.shadow_enabled {
                        shadow_casters.push(ShadowCaster {
                            light: lights.len(),
                            source: ShadowSource::Directional {
                                dir,
                                length: l.max_distance.max(0.0),
                            },
                            color: l.shadow_color,
                            mask: l.shadow_item_cull_mask,
                            filter: l.shadow_filter,
                            filter_smooth: l.shadow_filter_smooth,
                        });
                    }
                    light_normals.push(LightNormal::Directional {
                        toward: -dir,
                        height: l.height.clamp(0.0, 1.0),
                    });
                    lights.push(DrawItem {
                        transform: Affine2::from_scale_angle_translation(max - min, 0.0, min),
                        color,
                        texture: TextureId::WHITE,
                        shape: DrawShape::Rect,
                        uv: [0.0, 0.0, 1.0, 1.0],
                        z: 0,
                        layer: 0,
                        screen_space: false,
                        clip: None,
                        material: crate::MaterialId::NONE,
                    });
                }
                _ => {}
            }
        }
        if ambient.is_none() && lights.is_empty() {
            return None;
        }
        if !shadow_casters.is_empty() {
            // Every light-blocking edge in world space: (a, b, cull, light mask).
            let mut edges: Vec<(Vec2, Vec2, CullMode, u32)> = Vec::new();
            for &id in self
                .nodes_of([Tag::LightOccluder2D, Tag::TileMapLayer])
                .iter()
            {
                if !self.is_visible_in_tree(id) || self.is_in_canvas_layer(id) {
                    continue;
                }
                let Some(n) = self.node(id) else { continue };
                let g = n.global;
                match &n.kind {
                    NodeKind::LightOccluder2D(o) => {
                        let points: Vec<Vec2> =
                            o.polygon.iter().map(|&p| g.transform_point2(p)).collect();
                        for (i, j) in o.edges() {
                            edges.push((points[i], points[j], o.cull_mode, o.occluder_light_mask));
                        }
                    }
                    NodeKind::TileMapLayer(t)
                        if !t.tile_set.occluders.is_empty()
                            || t.tile_set.terrains.iter().any(|t| t.occluder) =>
                    {
                        let mask = t.tile_set.occlusion_light_mask;
                        let cull = t.tile_set.occlusion_cull_mode;
                        for (a, b) in t.occluder_edges() {
                            let (a, b) = (g.transform_point2(a), g.transform_point2(b));
                            edges.push((a, b, cull, mask));
                        }
                    }
                    _ => {}
                }
            }
            let center = (view.0 + view.1) * 0.5;
            for c in shadow_casters {
                let mut triangles = Vec::new();
                for &(a, b, cull, mask) in &edges {
                    if mask & c.mask == 0 {
                        continue;
                    }
                    match c.source {
                        ShadowSource::Point { at, reach } => {
                            shadow_triangles(at, reach, a, b, cull, &mut triangles)
                        }
                        ShadowSource::Directional { dir, length } => {
                            directional_shadow(dir, length, a, b, cull, &mut triangles)
                        }
                    }
                }
                // Soft edges spread around the shadows' origin; a directional
                // light's is far away against its direction.
                let origin = match c.source {
                    ShadowSource::Point { at, .. } => at,
                    ShadowSource::Directional { dir, .. } => center - dir * 4096.0,
                };
                shadows.push(LightShadow {
                    light: c.light,
                    color: c.color,
                    triangles,
                    origin,
                    filter: c.filter,
                    filter_smooth: c.filter_smooth,
                });
            }
        }
        let normal_maps = if self.textures.normal_maps().next().is_some() {
            self.textures.normal_maps().collect()
        } else {
            Vec::new()
        };
        Some(Lighting {
            ambient: ambient.unwrap_or(Color::WHITE),
            lights,
            light_normals,
            normal_maps,
            shadows,
        })
    }

    pub fn light_occluder(&self, id: crate::NodeId) -> Option<&LightOccluder> {
        match &self.node(id)?.kind {
            NodeKind::LightOccluder2D(o) => Some(o),
            _ => None,
        }
    }

    pub fn light_occluder_mut(&mut self, id: crate::NodeId) -> Option<&mut LightOccluder> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::LightOccluder2D(o) => Some(o),
            _ => None,
        }
    }

    pub fn directional_light(&self, id: crate::NodeId) -> Option<&DirectionalLight> {
        match &self.node(id)?.kind {
            NodeKind::DirectionalLight2D(l) => Some(l),
            _ => None,
        }
    }

    pub fn directional_light_mut(&mut self, id: crate::NodeId) -> Option<&mut DirectionalLight> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::DirectionalLight2D(l) => Some(l),
            _ => None,
        }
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

/// The shadow of edge `a`-`b` for a light at `at` reaching `reach` pixels: the
/// region behind the edge, as triangles. It is closed off well beyond the
/// light's reach, with a middle point so wide edges stay covered too.
fn shadow_triangles(
    at: Vec2,
    reach: f32,
    a: Vec2,
    b: Vec2,
    cull: CullMode,
    out: &mut Vec<DrawItem>,
) {
    let (da, db) = (a - at, b - at);
    let cross = da.perp_dot(db);
    // The light is on the edge's line: no area to shade.
    if cross.abs() <= 1e-4 * da.length() * db.length() {
        return;
    }
    match cull {
        CullMode::Clockwise if cross > 0.0 => return,
        CullMode::CounterClockwise if cross < 0.0 => return,
        _ => {}
    }
    // Skip edges beyond the light's reach.
    let ab = b - a;
    let t = ((at - a).dot(ab) / ab.length_squared().max(f32::EPSILON)).clamp(0.0, 1.0);
    if (a + ab * t).distance(at) > reach {
        return;
    }
    let (ua, ub) = (da.normalize(), db.normalize());
    let far = reach * 3.0 + 1.0;
    let a2 = a + ua * far;
    let b2 = b + ub * far;
    let m2 = at + (ua + ub).normalize() * (da.length().max(db.length()) + far);
    for (p, q, r) in [(a, b, b2), (a, b2, m2), (a, m2, a2)] {
        out.push(DrawItem {
            transform: DrawItem::triangle_transform(p, q, r),
            color: Color::WHITE,
            texture: TextureId::WHITE,
            shape: DrawShape::Triangle,
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0,
            layer: 0,
            screen_space: false,
            clip: None,
            material: crate::MaterialId::NONE,
        });
    }
}

/// The shadow of edge `a`-`b` under a directional light shining along `dir`:
/// the edge swept `length` pixels along the light.
fn directional_shadow(
    dir: Vec2,
    length: f32,
    a: Vec2,
    b: Vec2,
    cull: CullMode,
    out: &mut Vec<DrawItem>,
) {
    // The same winding test as for a point light far away against `dir`.
    let cross = dir.perp_dot(b - a);
    if cross.abs() <= 1e-6 * (b - a).length() {
        return;
    }
    match cull {
        CullMode::Clockwise if cross > 0.0 => return,
        CullMode::CounterClockwise if cross < 0.0 => return,
        _ => {}
    }
    let (a2, b2) = (a + dir * length, b + dir * length);
    for (p, q, r) in [(a, b, b2), (a, b2, a2)] {
        out.push(DrawItem {
            transform: DrawItem::triangle_transform(p, q, r),
            color: Color::WHITE,
            texture: TextureId::WHITE,
            shape: DrawShape::Triangle,
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0,
            layer: 0,
            screen_space: false,
            clip: None,
            material: crate::MaterialId::NONE,
        });
    }
}

//! Debug overlay: performance stats (F3, bottom-left) and visible collision shapes (F4),
//! like Godot's "Visible Collision Shapes" debug option.

use glam::{Affine2, Vec2};

use crate::lists::Tag;
use crate::physics::WorldShape;
use crate::{Color, DrawItem, DrawShape, HAlign, Key, NodeId, NodeKind, SceneTree, TextureId};

/// Debug drawing settings. Lives in [`SceneTree::debug`].
#[derive(Clone, Debug)]
pub struct DebugOverlay {
    /// Show FPS and engine counters in the top-left corner.
    pub show_stats: bool,
    /// Draw physics bodies, areas and tile colliders.
    pub show_collision: bool,
    /// Draw 2D without its lights and `CanvasModulate`, and all of 3D as if its
    /// materials were unshaded, like the "Display Unshaded" view of Godot's
    /// editor.
    pub unshaded: bool,
    /// Toggle the two options above with F3 and F4.
    pub hotkeys: bool,
    fps: f32,
    frame_ms: f32,
    draw_calls: u32,
    pub(crate) last_draw_count: usize,
}

impl Default for DebugOverlay {
    fn default() -> Self {
        Self {
            show_stats: false,
            show_collision: false,
            unshaded: false,
            hotkeys: true,
            fps: 0.0,
            frame_ms: 0.0,
            draw_calls: 0,
            last_draw_count: 0,
        }
    }
}

impl DebugOverlay {
    /// Frames per second, smoothed.
    pub fn fps(&self) -> f32 {
        self.fps
    }

    /// How many draw calls the last frame took, in 2D and 3D.
    pub fn draw_calls(&self) -> u32 {
        self.draw_calls
    }

    /// For whoever draws the tree: `rge::run` calls it after each frame.
    pub fn set_draw_calls(&mut self, count: u32) {
        self.draw_calls = count;
    }

    pub(crate) fn record_frame(&mut self, delta: f32) {
        if delta <= 0.0 {
            return;
        }
        let ms = delta * 1000.0;
        // Exponential moving average keeps the number readable.
        if self.fps == 0.0 {
            self.frame_ms = ms;
        } else {
            self.frame_ms += (ms - self.frame_ms) * 0.1;
        }
        self.fps = 1000.0 / self.frame_ms.max(1e-3);
    }
}

const BODY: Color = Color::rgba(0.25, 0.55, 1.0, 0.35);
const CHARACTER: Color = Color::rgba(0.3, 1.0, 0.45, 0.4);
const AREA: Color = Color::rgba(1.0, 0.85, 0.2, 0.3);
const ONE_WAY: Color = Color::rgba(1.0, 0.55, 0.15, 0.5);
/// Whether a transform has a rotation (axis-aligned shapes are drawn as boxes).
fn is_turned(m: &Affine2) -> bool {
    m.matrix2.x_axis.y.abs() > 1e-4
}

const RIGID: Color = Color::rgba(0.75, 0.4, 1.0, 0.45);
/// Rays: light when clear, red when they hit something.
const RAY: Color = Color::rgba(0.7, 0.9, 1.0, 0.9);
const RAY_HIT: Color = Color::rgba(1.0, 0.3, 0.25, 0.95);
/// Paths (Godot's "Visible Paths" debug color is a light blue too).
const PATH: Color = Color::rgba(0.45, 0.8, 1.0, 0.85);
/// Joints: a dot at each anchor and a line between them.
const JOINT: Color = Color::rgba(1.0, 0.75, 0.3, 0.9);
const RIGID_SLEEPING: Color = Color::rgba(0.55, 0.5, 0.65, 0.35);

impl SceneTree {
    pub(crate) fn handle_debug_hotkeys(&mut self) {
        if !self.debug.hotkeys {
            return;
        }
        if self.input.is_key_just_pressed(Key::F3) {
            self.debug.show_stats = !self.debug.show_stats;
        }
        if self.input.is_key_just_pressed(Key::F4) {
            self.debug.show_collision = !self.debug.show_collision;
        }
    }

    /// World shapes of every collider, colored by kind.
    fn debug_shapes(&self) -> Vec<(WorldShape, Color, bool)> {
        let mut out = Vec::new();
        let kinds = [
            Tag::StaticBody2D,
            Tag::CharacterBody2D,
            Tag::Area2D,
            Tag::CollisionPolygon2D,
            Tag::TileMapLayer,
        ];
        for &id in self.nodes_of(kinds).iter() {
            let Some(n) = self.node(id) else { continue };
            if !self.is_visible_in_tree(id) || n.queued_for_free {
                continue;
            }
            match &n.kind {
                // Turned static bodies are drawn with their rotation (below).
                NodeKind::StaticBody2D { .. } if is_turned(&n.global) => {}
                NodeKind::StaticBody2D { shape, .. } if shape.is_empty() => {}
                NodeKind::Area2D { shape, .. } if shape.is_empty() => {}
                NodeKind::StaticBody2D { shape, one_way, .. } => {
                    out.push((
                        WorldShape::new(*shape, &n.global),
                        if *one_way { ONE_WAY } else { BODY },
                        *one_way,
                    ));
                }
                NodeKind::CharacterBody2D(b) => {
                    out.push((WorldShape::new(b.shape, &n.global), CHARACTER, false))
                }
                NodeKind::Area2D { shape, .. } => {
                    out.push((WorldShape::new(*shape, &n.global), AREA, false))
                }
                NodeKind::CollisionPolygon2D(c) if !c.disabled => {
                    let in_area = n
                        .parent
                        .and_then(|p| self.node(p))
                        .is_some_and(|p| matches!(p.kind, NodeKind::Area2D { .. }));
                    for piece in c.pieces() {
                        out.push((
                            WorldShape::poly(piece.iter().map(|&q| n.global.transform_point2(q))),
                            if in_area { AREA } else { BODY },
                            false,
                        ));
                    }
                }
                NodeKind::TileMapLayer(t) if t.collision_enabled => {
                    for c in t.colliders() {
                        let (a, b) = (
                            n.global.transform_point2(c.min),
                            n.global.transform_point2(c.max),
                        );
                        out.push((
                            WorldShape::Rect {
                                min: a.min(b),
                                max: a.max(b),
                            },
                            if c.one_way { ONE_WAY } else { BODY },
                            c.one_way,
                        ));
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Extra draw items for the overlay, drawn above everything else.
    pub(crate) fn debug_items(&mut self, zoom: Vec2) -> Vec<DrawItem> {
        let mut items = Vec::new();
        let world = |transform, color, shape, screen_space| DrawItem {
            transform,
            color,
            texture: TextureId::WHITE,
            shape,
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0,
            layer: i32::MAX - 1,
            screen_space,
            clip: None,
            material: crate::MaterialId::NONE,
        };
        if self.debug.show_collision {
            // Outlines stay ~1.5 screen pixels thick at any zoom.
            let px = 1.5 / zoom.x.max(1e-4);
            // Rigid bodies turn, so they are drawn with their own transform.
            for &id in self.nodes_of([Tag::RigidBody2D, Tag::StaticBody2D]).iter() {
                let Some(n) = self.node(id) else { continue };
                let (body_shape, color) = match &n.kind {
                    NodeKind::RigidBody2D(b) => {
                        (b.shape, if b.sleeping { RIGID_SLEEPING } else { RIGID })
                    }
                    NodeKind::StaticBody2D { shape, .. } if is_turned(&n.global) => (*shape, BODY),
                    _ => continue,
                };
                if !self.is_visible_in_tree(id) {
                    continue;
                }
                let (size, shape) = match body_shape {
                    crate::Shape2D::Rect { size } => (size, DrawShape::Rect),
                    crate::Shape2D::Circle { radius } => {
                        (Vec2::splat(radius * 2.0), DrawShape::Circle)
                    }
                    crate::Shape2D::Convex(p) => {
                        // A fan of triangles from the first corner.
                        let pts: Vec<Vec2> = p
                            .points()
                            .iter()
                            .map(|q| n.global.transform_point2(*q))
                            .collect();
                        for i in 1..pts.len().saturating_sub(1) {
                            items.push(world(
                                crate::DrawItem::triangle_transform(pts[0], pts[i], pts[i + 1]),
                                color,
                                DrawShape::Triangle,
                                false,
                            ));
                        }
                        (body_shape.bounds().0, DrawShape::Triangle)
                    }
                };
                if shape != DrawShape::Triangle {
                    items.push(world(
                        n.global * Affine2::from_scale_angle_translation(size, 0.0, -size * 0.5),
                        color,
                        shape,
                        false,
                    ));
                }
                // A spoke shows how the body is turned.
                let spoke = Vec2::new(size.x * 0.5, px * 2.0);
                items.push(world(
                    n.global
                        * Affine2::from_scale_angle_translation(spoke, 0.0, Vec2::new(0.0, -px)),
                    color.with_alpha(0.95),
                    DrawShape::Rect,
                    false,
                ));
            }
            for &id in self.nodes_of(Tag::Joint2D).iter() {
                let Some(n) = self.node(id) else { continue };
                let NodeKind::Joint2D(j) = &n.kind else {
                    continue;
                };
                let Some(s) = &j.setup else { continue };
                let anchor_at = |node: Option<NodeId>, local: Vec2| match node {
                    Some(b) => {
                        let g = self.global_transform(b);
                        let angle = g.matrix2.x_axis.y.atan2(g.matrix2.x_axis.x);
                        g.translation + Vec2::from_angle(angle).rotate(local)
                    }
                    None => local,
                };
                let (from, to) = match j.kind {
                    crate::JointKind::Groove { .. } => (
                        anchor_at(Some(s.a), s.groove.0),
                        anchor_at(Some(s.a), s.groove.1),
                    ),
                    _ => (anchor_at(Some(s.a), s.anchor_a), anchor_at(s.b, s.anchor_b)),
                };
                let e = to - from;
                let t = px * 2.0;
                if e.length() > 0.5 {
                    items.push(world(
                        Affine2::from_scale_angle_translation(
                            Vec2::new(e.length(), t),
                            e.y.atan2(e.x),
                            from - e.perp().normalize_or_zero() * t * 0.5,
                        ),
                        JOINT,
                        DrawShape::Rect,
                        false,
                    ));
                }
                let mut dots = vec![from, to];
                if let crate::JointKind::Groove { .. } = j.kind {
                    dots.push(anchor_at(s.b, s.anchor_b));
                }
                for p in dots {
                    let size = Vec2::splat(px * 7.0);
                    items.push(world(
                        Affine2::from_scale_angle_translation(size, 0.0, p - size * 0.5),
                        JOINT,
                        DrawShape::Circle,
                        false,
                    ));
                }
            }
            for &id in self.nodes_of(Tag::Path2D).iter() {
                let Some(n) = self.node(id) else { continue };
                let NodeKind::Path2D(c) = &n.kind else {
                    continue;
                };
                let Some(pts) = c.cached_points() else {
                    continue;
                };
                if !self.is_visible_in_tree(id) {
                    continue;
                }
                for w in pts.windows(2) {
                    let (a, b) = (
                        n.global.transform_point2(w[0]),
                        n.global.transform_point2(w[1]),
                    );
                    let e = b - a;
                    let t = px * 2.0;
                    items.push(world(
                        Affine2::from_scale_angle_translation(
                            Vec2::new(e.length() + t, t),
                            e.y.atan2(e.x),
                            a - e.perp().normalize_or_zero() * t * 0.5
                                - e.normalize_or_zero() * t * 0.5,
                        ),
                        PATH,
                        DrawShape::Rect,
                        false,
                    ));
                }
                for p in c.points() {
                    let at = n.global.transform_point2(p.position);
                    let s = Vec2::splat(px * 8.0);
                    items.push(world(
                        Affine2::from_scale_angle_translation(s, 0.0, at - s * 0.5),
                        PATH,
                        DrawShape::Circle,
                        false,
                    ));
                }
            }
            for &id in self.nodes_of(Tag::RayCast2D).iter() {
                let Some(n) = self.node(id) else { continue };
                let NodeKind::RayCast2D(r) = &n.kind else {
                    continue;
                };
                if !r.enabled || !self.is_visible_in_tree(id) {
                    continue;
                }
                let from = n.global.translation;
                let to = n.global.transform_point2(r.target_position);
                let mut segment = |a: Vec2, b: Vec2, color: Color, thick: f32| {
                    let e = b - a;
                    items.push(world(
                        Affine2::from_scale_angle_translation(
                            Vec2::new(e.length(), thick),
                            e.y.atan2(e.x),
                            a - e.perp().normalize_or_zero() * thick * 0.5,
                        ),
                        color,
                        DrawShape::Rect,
                        false,
                    ));
                };
                match r.hit() {
                    Some(hit) => {
                        segment(from, hit.position, RAY_HIT, px * 2.0);
                        segment(hit.position, to, RAY.with_alpha(0.35), px);
                        // A short tick shows the surface normal.
                        segment(
                            hit.position,
                            hit.position + hit.normal * px * 8.0,
                            RAY_HIT,
                            px * 2.0,
                        );
                    }
                    None => segment(from, to, RAY, px * 2.0),
                }
            }
            for (shape, color, one_way) in self.debug_shapes() {
                match shape {
                    WorldShape::Poly { .. } => {
                        // Outline: one thin turned rect per edge.
                        let pts = shape.corners();
                        for i in 0..pts.len() {
                            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                            let e = b - a;
                            items.push(world(
                                Affine2::from_scale_angle_translation(
                                    Vec2::new(e.length(), px * 2.0),
                                    e.y.atan2(e.x),
                                    a,
                                ),
                                color.with_alpha(0.95),
                                DrawShape::Rect,
                                false,
                            ));
                        }
                    }
                    WorldShape::Circle { center, radius } => {
                        let d = Vec2::splat(radius * 2.0);
                        items.push(world(
                            Affine2::from_scale_angle_translation(d, 0.0, center - d * 0.5),
                            color,
                            DrawShape::Circle,
                            false,
                        ));
                    }
                    WorldShape::Rect { min, max } => {
                        let size = max - min;
                        if !one_way {
                            items.push(world(
                                Affine2::from_scale_angle_translation(size, 0.0, min),
                                color,
                                DrawShape::Rect,
                                false,
                            ));
                        }
                        let edge = color.with_alpha(0.95);
                        let mut line = |pos: Vec2, s: Vec2| {
                            items.push(world(
                                Affine2::from_scale_angle_translation(s, 0.0, pos),
                                edge,
                                DrawShape::Rect,
                                false,
                            ));
                        };
                        // One-way platforms only block from the top: draw a thick top edge.
                        line(min, Vec2::new(size.x, if one_way { px * 3.0 } else { px }));
                        if !one_way {
                            line(Vec2::new(min.x, max.y - px), Vec2::new(size.x, px));
                            line(min, Vec2::new(px, size.y));
                            line(Vec2::new(max.x - px, min.y), Vec2::new(px, size.y));
                        }
                    }
                }
            }
        }

        if self.debug.show_stats {
            let mut nodes = 0;
            let (mut bodies, mut areas, mut particles) = (0, 0, 0);
            for id in self.tree_order() {
                nodes += 1;
                match self.node(id).map(|n| &n.kind) {
                    Some(
                        NodeKind::StaticBody2D { .. }
                        | NodeKind::CharacterBody2D(_)
                        | NodeKind::RigidBody2D(_)
                        | NodeKind::StaticBody3D(_)
                        | NodeKind::RigidBody3D(_)
                        | NodeKind::CharacterBody3D(_),
                    ) => bodies += 1,
                    Some(NodeKind::TileMapLayer(t)) => bodies += t.colliders().len(),
                    Some(NodeKind::Area2D { .. }) => areas += 1,
                    Some(NodeKind::CpuParticles2D(p)) => particles += p.active_count(),
                    _ => {}
                }
            }
            let text = format!(
                "FPS {:.0}  ({:.1} ms)\nnodes {nodes}   quads {}\nbodies {bodies}   areas {areas}\ntweens {}   particles {particles}\nF3 stats · F4 collision shapes",
                self.debug.fps,
                self.debug.frame_ms,
                self.debug.last_draw_count,
                self.tweens.len(),
            );
            let font = crate::FontId::DEFAULT;
            let size = 15.0;
            let measured = self.fonts.measure(font, &text, size);
            // Bottom-left corner, out of the way of typical HUDs at the top.
            let origin = Vec2::new(8.0, self.viewport_size().y - measured.y - 24.0);
            items.push(world(
                Affine2::from_scale_angle_translation(measured + Vec2::splat(16.0), 0.0, origin),
                Color::rgba(0.0, 0.0, 0.0, 0.6),
                DrawShape::Rect,
                true,
            ));
            let atlas = self.fonts.atlas_texture(&mut self.textures);
            let oversample = self.text_oversampling();
            for g in self
                .fonts
                .layout_scaled(font, &text, size, HAlign::Left, oversample)
            {
                items.push(DrawItem {
                    transform: Affine2::from_scale_angle_translation(
                        g.size,
                        0.0,
                        origin + Vec2::splat(8.0) + g.position,
                    ),
                    color: Color::hex(0x9cff9c),
                    texture: atlas,
                    shape: DrawShape::Rect,
                    uv: g.uv,
                    z: 1,
                    layer: i32::MAX,
                    screen_space: true,
                    clip: None,
                    material: crate::MaterialId::NONE,
                });
            }
            self.fonts.flush(&mut self.textures);
        }
        items
    }
}

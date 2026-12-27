//! How much room a node takes, for tools that select and outline nodes.

use glam::Vec2;

use crate::{HAlign, NodeId, NodeKind, Rect2, SceneTree};

/// The rectangle around some points, if there are any.
fn around(points: impl IntoIterator<Item = Vec2>) -> Option<Rect2> {
    let mut points = points.into_iter();
    let first = points.next()?;
    let (lo, hi) = points.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
    Some(Rect2::new(lo, hi - lo))
}

fn centered(size: Vec2) -> Rect2 {
    Rect2::new(size * -0.5, size)
}

impl SceneTree {
    /// The rectangle a node draws in or occupies, in its own space: pictures,
    /// texts, controls, outlines, collision shapes and tile maps. `None` for
    /// nodes without a size, such as `Node2D`, lights, cameras and particles.
    /// Containers have theirs once they are laid out.
    pub fn item_rect(&mut self, id: NodeId) -> Option<Rect2> {
        let at_origin = |size: Vec2| Some(Rect2::new(Vec2::ZERO, size));
        let shape = |s: &crate::Shape2D| {
            let (size, center) = s.bounds();
            (!s.is_empty()).then(|| Rect2::new(center - size * 0.5, size))
        };
        match &self.node(id)?.kind {
            NodeKind::Sprite2D {
                size,
                centered: false,
                ..
            } => at_origin(*size),
            NodeKind::Sprite2D { size, .. } => Some(centered(*size)),
            NodeKind::AnimatedSprite2D(s) if !s.centered => at_origin(s.size),
            NodeKind::AnimatedSprite2D(s) => Some(centered(s.size)),
            NodeKind::Circle2D { radius, .. } => Some(centered(Vec2::splat(radius * 2.0))),
            NodeKind::ColorRect { size, .. } => at_origin(*size),
            NodeKind::Label {
                text,
                font,
                font_size,
                align,
                ..
            } => {
                let (text, font, font_size, align) = (text.clone(), *font, *font_size, *align);
                let size = self.fonts.measure(font, &text, font_size);
                let left = match align {
                    HAlign::Left => 0.0,
                    HAlign::Center => size.x * -0.5,
                    HAlign::Right => -size.x,
                };
                Some(Rect2::new(Vec2::new(left, 0.0), size))
            }
            NodeKind::Button(b) => at_origin(b.size),
            NodeKind::Slider(s) => at_origin(s.size),
            NodeKind::LineEdit(e) => at_origin(e.size),
            NodeKind::TextEdit(e) => at_origin(e.size),
            NodeKind::ProgressBar(p) => at_origin(p.size),
            NodeKind::OptionButton(o) => at_origin(o.size),
            NodeKind::ItemList(l) => at_origin(l.size),
            NodeKind::Tree(t) => at_origin(t.size),
            NodeKind::RichTextLabel(l) => at_origin(l.size),
            NodeKind::Container(c) => Some(Rect2::new(c.top_left(), c.size)),
            NodeKind::TouchScreenButton(b) => {
                let (position, size) = b.bounds();
                Some(Rect2::new(position, size))
            }
            NodeKind::TouchJoystick(j) => Some(centered(Vec2::splat(j.radius * 2.0))),
            NodeKind::Polygon2D(p) => around(p.polygon.iter().map(|v| *v + p.offset)),
            NodeKind::Line2D(l) => {
                around(l.points.iter().copied()).map(|r| r.grow(l.width.max(0.0) * 0.5))
            }
            NodeKind::Path2D(c) => {
                let points = c.points();
                // A curve stays inside its control points.
                around(points.iter().enumerate().flat_map(|(i, p)| {
                    let before = (i > 0).then_some(p.position + p.in_handle);
                    let after = (i + 1 < points.len()).then_some(p.position + p.out_handle);
                    [Some(p.position), before, after].into_iter().flatten()
                }))
            }
            NodeKind::LightOccluder2D(o) => around(o.polygon.iter().copied()),
            NodeKind::CollisionPolygon2D(c) => around(c.polygon().iter().copied()),
            NodeKind::NavigationRegion2D(r) => {
                around(r.navigation_polygon.outlines().iter().flatten().copied())
            }
            NodeKind::NavigationObstacle2D(o) => around(o.vertices.iter().copied())
                .or_else(|| (o.radius > 0.0).then(|| centered(Vec2::splat(o.radius * 2.0)))),
            NodeKind::RayCast2D(r) => around([Vec2::ZERO, r.target_position]),
            NodeKind::Area2D { shape: s, .. } | NodeKind::StaticBody2D { shape: s, .. } => shape(s),
            NodeKind::CharacterBody2D(b) => shape(&b.shape),
            NodeKind::RigidBody2D(b) => shape(&b.shape),
            NodeKind::TileMapLayer(t) => {
                let (min, max) = t.used_rect()?;
                let corner = |c: (i32, i32)| Vec2::new(c.0 as f32, c.1 as f32) * t.tile_size();
                Some(Rect2::new(corner(min), corner(max) - corner(min)))
            }
            NodeKind::Node
            | NodeKind::Node2D
            | NodeKind::Node3D
            | NodeKind::Camera3D(_)
            | NodeKind::MeshInstance3D(_)
            | NodeKind::DirectionalLight3D(_)
            | NodeKind::OmniLight3D(_)
            | NodeKind::SpotLight3D(_)
            | NodeKind::StaticBody3D(_)
            | NodeKind::RigidBody3D(_)
            | NodeKind::CharacterBody3D(_)
            | NodeKind::WorldEnvironment(_)
            | NodeKind::Camera2D(_)
            | NodeKind::AnimationPlayer(_)
            | NodeKind::AnimationTree(_)
            | NodeKind::NavigationAgent2D(_)
            | NodeKind::Timer { .. }
            | NodeKind::CanvasLayer { .. }
            | NodeKind::CpuParticles2D(_)
            | NodeKind::CanvasModulate { .. }
            | NodeKind::PointLight2D(_)
            | NodeKind::DirectionalLight2D(_)
            | NodeKind::Joint2D(_)
            | NodeKind::PathFollow2D(_)
            | NodeKind::AudioStreamPlayer { .. }
            | NodeKind::AudioListener2D { .. } => None,
        }
    }
}

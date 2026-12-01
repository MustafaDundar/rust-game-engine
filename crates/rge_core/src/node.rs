use glam::Vec2;

use crate::{Color, NodeId, Script, TextureId, Transform2D};

/// Collision shape of an [`NodeKind::Area2D`], centered on the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape2D {
    Circle { radius: f32 },
    Rect { size: Vec2 },
}

/// The built-in type of a node. Mirrors Godot's core node classes.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    /// Plain node with no transform. Good for managers and grouping logic.
    Node,
    /// A node with a 2D transform; children inherit it.
    Node2D,
    /// Draws a texture (or a solid color with `TextureId::WHITE`).
    Sprite2D {
        texture: TextureId,
        size: Vec2,
        modulate: Color,
        centered: bool,
        /// Texture coordinates `[u0, v0, u1, v1]`. Values above 1 repeat the
        /// texture (tiling); a sub-range shows part of a sprite sheet.
        uv_rect: [f32; 4],
    },
    /// A filled rectangle drawn from the node's origin (top-left).
    ColorRect { size: Vec2, color: Color },
    /// A filled, anti-aliased circle centered on the node.
    Circle2D { radius: f32, color: Color },
    /// Makes the view follow this node when `current` is true. `zoom > 1` zooms in.
    Camera2D { zoom: Vec2, current: bool },
    /// Detects overlaps with other areas and emits `area_entered` / `area_exited`.
    Area2D { shape: Shape2D, monitoring: bool },
    /// Emits `timeout` every `wait_time` seconds (once if `one_shot`).
    Timer {
        wait_time: f32,
        one_shot: bool,
        autostart: bool,
        time_left: f32,
        running: bool,
    },
}

impl NodeKind {
    /// Whether the node has a 2D transform (everything except `Node` and `Timer`).
    pub fn is_2d(&self) -> bool {
        !matches!(self, NodeKind::Node | NodeKind::Timer { .. })
    }

    /// Human readable class name, like Godot's `get_class()`.
    pub fn class_name(&self) -> &'static str {
        match self {
            NodeKind::Node => "Node",
            NodeKind::Node2D => "Node2D",
            NodeKind::Sprite2D { .. } => "Sprite2D",
            NodeKind::ColorRect { .. } => "ColorRect",
            NodeKind::Circle2D { .. } => "Circle2D",
            NodeKind::Camera2D { .. } => "Camera2D",
            NodeKind::Area2D { .. } => "Area2D",
            NodeKind::Timer { .. } => "Timer",
        }
    }
}

/// Live data of a node inside a [`crate::SceneTree`].
#[derive(Debug)]
pub struct NodeData {
    pub name: String,
    pub kind: NodeKind,
    /// Transform relative to the parent.
    pub transform: Transform2D,
    pub visible: bool,
    /// Draw order: higher values are drawn on top. Ties keep tree order.
    pub z_index: i32,
    pub groups: Vec<String>,
    /// When false, `process`/`physics_process` are not called (Godot's process_mode).
    pub processing: bool,
    pub(crate) parent: Option<NodeId>,
    pub(crate) children: Vec<NodeId>,
    pub(crate) global: glam::Affine2,
    pub(crate) is_ready: bool,
    pub(crate) queued_for_free: bool,
}

impl NodeData {
    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    pub fn children(&self) -> &[NodeId] {
        &self.children
    }

    pub fn is_in_group(&self, group: &str) -> bool {
        self.groups.iter().any(|g| g == group)
    }

    /// Global position as of the last transform update (start of the frame).
    pub fn global_position(&self) -> Vec2 {
        self.global.translation
    }
}

/// A node description used to build scenes, similar to a Godot `PackedScene`.
///
/// ```
/// use rge_core::prelude::*;
/// let player = Node::new("Player", NodeKind::Node2D)
///     .with_position(vec2(100.0, 50.0))
///     .with_child(Node::circle("Body", 16.0, Color::hex(0x4fc3f7)));
/// ```
pub struct Node {
    pub(crate) name: String,
    pub(crate) kind: NodeKind,
    pub(crate) transform: Transform2D,
    pub(crate) visible: bool,
    pub(crate) z_index: i32,
    pub(crate) groups: Vec<String>,
    pub(crate) script: Option<Box<dyn Script>>,
    pub(crate) children: Vec<Node>,
    pub(crate) connections: Vec<(String, String, String)>,
}

impl Node {
    pub fn new(name: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            name: name.into(),
            kind,
            transform: Transform2D::IDENTITY,
            visible: true,
            z_index: 0,
            groups: Vec::new(),
            script: None,
            children: Vec::new(),
            connections: Vec::new(),
        }
    }

    // ----- convenience constructors -----

    /// A plain `Node` (no transform).
    #[allow(clippy::self_named_constructors)] // mirrors Godot's `Node` class name
    pub fn node(name: impl Into<String>) -> Self {
        Self::new(name, NodeKind::Node)
    }

    pub fn node2d(name: impl Into<String>) -> Self {
        Self::new(name, NodeKind::Node2D)
    }

    pub fn sprite(name: impl Into<String>, texture: TextureId, size: Vec2) -> Self {
        Self::new(
            name,
            NodeKind::Sprite2D {
                texture,
                size,
                modulate: Color::WHITE,
                centered: true,
                uv_rect: [0.0, 0.0, 1.0, 1.0],
            },
        )
    }

    pub fn rect(name: impl Into<String>, size: Vec2, color: Color) -> Self {
        Self::new(name, NodeKind::ColorRect { size, color })
    }

    pub fn circle(name: impl Into<String>, radius: f32, color: Color) -> Self {
        Self::new(name, NodeKind::Circle2D { radius, color })
    }

    pub fn camera(name: impl Into<String>) -> Self {
        Self::new(
            name,
            NodeKind::Camera2D {
                zoom: Vec2::ONE,
                current: true,
            },
        )
    }

    pub fn area(name: impl Into<String>, shape: Shape2D) -> Self {
        Self::new(
            name,
            NodeKind::Area2D {
                shape,
                monitoring: true,
            },
        )
    }

    pub fn timer(name: impl Into<String>, wait_time: f32, one_shot: bool, autostart: bool) -> Self {
        Self::new(
            name,
            NodeKind::Timer {
                wait_time,
                one_shot,
                autostart,
                time_left: 0.0,
                running: false,
            },
        )
    }

    // ----- builder methods -----

    pub fn with_position(mut self, position: Vec2) -> Self {
        self.transform.position = position;
        self
    }

    pub fn with_rotation(mut self, radians: f32) -> Self {
        self.transform.rotation = radians;
        self
    }

    pub fn with_scale(mut self, scale: Vec2) -> Self {
        self.transform.scale = scale;
        self
    }

    /// Sets the texture coordinates of a `Sprite2D` (ignored for other kinds).
    pub fn with_uv_rect(mut self, uv_rect: [f32; 4]) -> Self {
        if let NodeKind::Sprite2D { uv_rect: uv, .. } = &mut self.kind {
            *uv = uv_rect;
        }
        self
    }

    /// Repeats a `Sprite2D`'s texture `tiles.x` times horizontally and `tiles.y` vertically.
    pub fn with_tiling(self, tiles: Vec2) -> Self {
        self.with_uv_rect([0.0, 0.0, tiles.x, tiles.y])
    }

    pub fn with_z_index(mut self, z: i32) -> Self {
        self.z_index = z;
        self
    }

    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.groups.push(group.into());
        self
    }

    pub fn with_script(mut self, script: impl Script) -> Self {
        self.script = Some(Box::new(script));
        self
    }

    pub fn with_child(mut self, child: Node) -> Self {
        self.children.push(child);
        self
    }

    pub fn with_children(mut self, children: impl IntoIterator<Item = Node>) -> Self {
        self.children.extend(children);
        self
    }

    /// Connects `signal` of the node at `source_path` (relative to this node, `"."`
    /// for itself) to `method` of this node. Resolved when the scene is added.
    pub fn with_connection(
        mut self,
        source_path: impl Into<String>,
        signal: impl Into<String>,
        method: impl Into<String>,
    ) -> Self {
        self.connections
            .push((source_path.into(), signal.into(), method.into()));
        self
    }
}

use glam::{Quat, Vec2, Vec3};

use crate::{
    CharacterBody, Color, FontId, HAlign, NodeId, Particles, Script, SoundId, TextureId,
    TileMapLayer, Transform2D, Transform3D,
};

/// Collision shape of an [`NodeKind::Area2D`], centered on the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape2D {
    Circle {
        radius: f32,
    },
    Rect {
        size: Vec2,
    },
    /// A convex polygon of up to 8 points around the node's origin (Godot's
    /// `ConvexPolygonShape2D`). Make one with [`Shape2D::convex`]. For
    /// concave outlines, use `CollisionPolygon2D` children instead.
    Convex(ConvexPolygon),
}

/// Points of a [`Shape2D::Convex`] (at most [`ConvexPolygon::MAX_POINTS`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConvexPolygon {
    points: [Vec2; ConvexPolygon::MAX_POINTS],
    len: u8,
}

impl ConvexPolygon {
    pub const MAX_POINTS: usize = 8;

    pub fn points(&self) -> &[Vec2] {
        &self.points[..self.len as usize]
    }
}

impl Shape2D {
    /// A convex polygon shape. Returns `None` if the points are fewer than 3,
    /// more than 8, or not convex.
    pub fn convex(points: &[Vec2]) -> Option<Self> {
        if points.len() > ConvexPolygon::MAX_POINTS || !crate::geometry::is_convex(points) {
            return None;
        }
        let mut p = ConvexPolygon {
            points: [Vec2::ZERO; ConvexPolygon::MAX_POINTS],
            len: points.len() as u8,
        };
        p.points[..points.len()].copy_from_slice(points);
        Some(Shape2D::Convex(p))
    }

    /// No shape of its own: for a `StaticBody2D` or `Area2D` whose collision
    /// comes from `CollisionPolygon2D` children.
    pub const EMPTY: Shape2D = Shape2D::Rect { size: Vec2::ZERO };

    /// True for [`Shape2D::EMPTY`] (and other zero-sized shapes), which never collide.
    pub fn is_empty(&self) -> bool {
        match self {
            Shape2D::Circle { radius } => *radius <= 0.0,
            Shape2D::Rect { size } => size.x <= 0.0 || size.y <= 0.0,
            Shape2D::Convex(_) => false,
        }
    }

    /// Size of the shape's bounding box, and its center relative to the origin.
    pub fn bounds(&self) -> (Vec2, Vec2) {
        match self {
            Shape2D::Circle { radius } => (Vec2::splat(radius * 2.0), Vec2::ZERO),
            Shape2D::Rect { size } => (*size, Vec2::ZERO),
            Shape2D::Convex(p) => {
                let (lo, hi) = p
                    .points()
                    .iter()
                    .fold((Vec2::MAX, Vec2::MIN), |(lo, hi), q| {
                        (lo.min(*q), hi.max(*q))
                    });
                (hi - lo, (lo + hi) * 0.5)
            }
        }
    }
}

/// A named frame sequence of an [`AnimatedSprite`].
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteAnimation {
    /// Cell indices into the sprite sheet, row-major (`0` is the top-left cell).
    pub frames: Vec<u32>,
    /// Frames per second.
    pub fps: f32,
    pub looping: bool,
}

/// State of an [`NodeKind::AnimatedSprite2D`]: a sprite sheet plus named animations.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatedSprite {
    pub texture: TextureId,
    pub size: Vec2,
    pub modulate: Color,
    pub centered: bool,
    pub flip_h: bool,
    /// Number of columns and rows in the sprite sheet.
    pub hframes: u32,
    pub vframes: u32,
    pub animations: Vec<(String, SpriteAnimation)>,
    /// Name of the current animation.
    pub animation: String,
    /// Index into the current animation's `frames`.
    pub frame: usize,
    pub(crate) elapsed: f32,
    pub playing: bool,
}

impl AnimatedSprite {
    pub fn current(&self) -> Option<&SpriteAnimation> {
        self.animations
            .iter()
            .find(|(n, _)| *n == self.animation)
            .map(|(_, a)| a)
    }

    /// Texture coordinates of the frame being shown.
    pub fn frame_uv(&self) -> [f32; 4] {
        // With no current animation, `frame` is the sheet cell (as Godot's
        // Sprite2D.frame), so an AnimationPlayer can key it directly.
        let cell = match self.current() {
            Some(a) => a.frames.get(self.frame).copied().unwrap_or(0),
            None => self.frame as u32,
        };
        let (h, v) = (self.hframes.max(1), self.vframes.max(1));
        let (col, row) = (cell % h, (cell / h).min(v - 1));
        let (w, hh) = (1.0 / h as f32, 1.0 / v as f32);
        let (mut u0, mut u1) = (col as f32 * w, (col + 1) as f32 * w);
        if self.flip_h {
            std::mem::swap(&mut u0, &mut u1);
        }
        [u0, row as f32 * hh, u1, (row + 1) as f32 * hh]
    }

    /// Advances the animation. Returns true when a non-looping animation just finished.
    pub(crate) fn advance(&mut self, delta: f32) -> bool {
        if !self.playing {
            return false;
        }
        let Some(anim) = self.current() else {
            return false;
        };
        let (count, fps, looping) = (anim.frames.len(), anim.fps, anim.looping);
        if count == 0 || fps <= 0.0 {
            return false;
        }
        self.elapsed += delta;
        // Faster than anyone could see; it bounds the loop.
        let step = 1.0 / fps.min(10_000.0);
        while self.elapsed >= step {
            self.elapsed -= step;
            if self.frame + 1 < count {
                self.frame += 1;
            } else if looping {
                self.frame = 0;
            } else {
                self.playing = false;
                self.elapsed = 0.0;
                return true;
            }
        }
        false
    }
}

/// State of a [`NodeKind::Button`].
#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub text: String,
    pub size: Vec2,
    pub font: FontId,
    pub font_size: f32,
    pub text_color: Color,
    pub color: Color,
    pub hover_color: Color,
    pub pressed_color: Color,
    pub disabled_color: Color,
    /// Corners, border and shadow of the background (its fill comes from the
    /// color fields). Set by themes ([`crate::StyleBox`]).
    pub stylebox: crate::StyleBox,
    pub disabled: bool,
    /// Tint applied to the whole button (animated by `"modulate"` tweens).
    pub modulate: Color,
    pub(crate) hovered: bool,
    pub(crate) held: bool,
    /// A toggle button stays pressed until clicked again and emits
    /// `toggled(on)` before `pressed` (Godot's `toggle_mode`).
    pub toggle_mode: bool,
    pub(crate) button_pressed: bool,
    /// Buttons sharing a group name act like radio buttons: pressing one
    /// releases the others (Godot's `ButtonGroup`, without `allow_unpress`).
    pub button_group: Option<String>,
    /// How it looks: a plain button, a check box or a switch.
    pub style: ButtonStyle,
}

/// Look of a [`Button`]. Check boxes and switches are toggle buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonStyle {
    #[default]
    Normal,
    /// A box with a check mark, then the text (Godot's `CheckBox`).
    CheckBox,
    /// The text, then an on/off switch at the right (Godot's `CheckButton`).
    CheckButton,
}

impl Button {
    /// Whether a toggle button is on (Godot's `button_pressed`).
    pub fn button_pressed(&self) -> bool {
        self.button_pressed
    }

    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    /// True while the mouse button is held down on it.
    pub fn is_pressed(&self) -> bool {
        self.held
    }

    pub(crate) fn current_color(&self) -> Color {
        self.state_color() * self.modulate
    }

    /// The fill for the button's state, before `modulate`.
    pub(crate) fn state_color(&self) -> Color {
        if self.disabled {
            self.disabled_color
        } else if self.held
            || (self.toggle_mode && self.button_pressed && self.style == ButtonStyle::Normal)
        {
            self.pressed_color
        } else if self.hovered {
            self.hover_color
        } else {
            self.color
        }
    }
}

/// The built-in type of a node. Mirrors Godot's core node classes.
///
/// More kinds will come, so a `match` on it needs a `_` arm.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum NodeKind {
    /// Plain node with no transform. Good for managers and grouping logic.
    Node,
    /// A node with a 2D transform; children inherit it.
    Node2D,
    /// A node with a 3D transform; 3D children inherit it. It is read and
    /// changed with [`SceneTree::transform_3d`](crate::SceneTree::transform_3d)
    /// and its relatives: `NodeData::transform` means nothing for it.
    Node3D,
    /// The eye in the 3D world (see [`crate::CameraView3D`]).
    Camera3D(crate::Camera3D),
    /// Shows a mesh in the 3D world.
    MeshInstance3D(crate::MeshInstance3D),
    /// The sun of the 3D world: it shines along its -Z.
    DirectionalLight3D(crate::DirectionalLight3D),
    /// A lamp in the 3D world that shines to all sides.
    OmniLight3D(crate::OmniLight3D),
    /// A lamp in the 3D world that shines in a cone along its -Z.
    SpotLight3D(crate::SpotLight3D),
    /// A floor or a wall in the 3D world: other bodies stop at it.
    StaticBody3D(Box<crate::StaticBody3D>),
    /// A body in the 3D world that falls, rolls and is pushed.
    RigidBody3D(Box<crate::RigidBody3D>),
    /// A body in the 3D world that a script moves with
    /// [`SceneTree::move_and_slide_3d`](crate::SceneTree::move_and_slide_3d).
    CharacterBody3D(Box<crate::CharacterBody3D>),
    /// The background of the 3D world, and light from all sides. The first
    /// visible one in tree order counts. It has no place: 3D children start at
    /// the origin.
    WorldEnvironment(Box<crate::Environment>),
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
    /// Makes the view follow this node when `current` is true. Supports zoom,
    /// limits, smoothing, drag margins, offset and shake (see [`crate::Camera`]).
    Camera2D(Box<crate::Camera>),
    /// Detects overlaps. Emits `area_entered` / `area_exited` for other areas and
    /// `body_entered` / `body_exited` for physics bodies on layers in `collision_mask`.
    Area2D {
        shape: Shape2D,
        monitoring: bool,
        collision_layer: u32,
        collision_mask: u32,
    },
    /// A solid that never moves by itself (floors, walls, platforms).
    StaticBody2D {
        shape: Shape2D,
        collision_layer: u32,
        /// Only blocks bodies landing on it from above (a jump-through platform).
        one_way: bool,
    },
    /// A body moved by script with `move_and_slide`, like a player or enemy.
    CharacterBody2D(Box<CharacterBody>),
    /// A body moved by the physics simulation: it falls, tumbles, bounces and
    /// is pushed by others (see [`crate::RigidBody`]).
    RigidBody2D(Box<crate::RigidBody>),
    /// Casts a ray from the node to `target_position` every physics frame and
    /// reports the first body it hits (see [`crate::RayCast`]).
    RayCast2D(Box<crate::RayCast>),
    /// Plays keyframe animations on other nodes (see [`crate::AnimationPlayer`]).
    AnimationPlayer(Box<crate::AnimationPlayer>),
    /// Blends animations through state machines and blend spaces (see
    /// [`crate::AnimationTree`]).
    AnimationTree(Box<crate::AnimationTree>),
    /// A walkable area joined into the navigation map (see [`crate::NavigationRegion`]).
    NavigationRegion2D(Box<crate::NavigationRegion>),
    /// Finds paths for its parent and avoids other agents (see [`crate::NavigationAgent`]).
    NavigationAgent2D(Box<crate::NavigationAgent>),
    /// A circle agents avoid and/or an outline cut from baked navigation (see
    /// [`crate::NavigationObstacle`]).
    NavigationObstacle2D(Box<crate::NavigationObstacle>),
    /// Emits `timeout` every `wait_time` seconds (once if `one_shot`).
    Timer {
        wait_time: f32,
        one_shot: bool,
        autostart: bool,
        time_left: f32,
        running: bool,
    },
    /// Draws text. The node's origin is the top of the first line; `align`
    /// places each line to the right of, centered on, or left of the origin.
    Label {
        text: String,
        font: FontId,
        font_size: f32,
        color: Color,
        align: HAlign,
    },
    /// Draws its subtree in screen space, ignoring the camera, for HUDs and menus.
    /// The world is layer 0; higher layers draw on top.
    CanvasLayer {
        layer: i32,
        /// The nodes in this layer are placed and anchored in the display's safe
        /// area (away from notches, rounded corners and the home indicator)
        /// instead of the whole viewport. See [`SceneTree::viewport_safe_area`](crate::SceneTree::viewport_safe_area).
        follow_safe_area: bool,
    },
    /// Plays frame animations from a sprite sheet. Emits `animation_finished`.
    AnimatedSprite2D(Box<AnimatedSprite>),
    /// A clickable button with a centered caption, drawn from its origin (top-left).
    /// Emits `pressed`, `button_down`, `button_up`, `mouse_entered` and `mouse_exited`.
    Button(Box<Button>),
    /// A grid of tiles from a `TileSet`, with merged collision.
    TileMapLayer(Box<TileMapLayer>),
    /// CPU particle emitter. Emits `finished` when a one-shot burst is over.
    CpuParticles2D(Box<Particles>),
    /// An on-screen button for touch screens that supports multitouch and holds
    /// an input action while pressed. Emits `pressed` and `released`.
    TouchScreenButton(Box<crate::TouchScreenButton>),
    /// An on-screen analog stick that presses movement actions with analog strength.
    TouchJoystick(Box<crate::TouchJoystick>),
    /// Lays out its control children: VBox, HBox, Margin, Center or Panel
    /// (see [`crate::ui`]).
    Container(Box<crate::Container>),
    /// A horizontal slider (Godot's `HSlider`). Emits `value_changed(value)`,
    /// `drag_started` and `drag_ended`.
    Slider(Box<crate::Slider>),
    /// A one-line text field (see [`crate::LineEdit`]).
    LineEdit(Box<crate::LineEdit>),
    /// A multi-line text editor (see [`crate::TextEdit`]).
    TextEdit(Box<crate::TextEdit>),
    /// A drop-down list (see [`crate::OptionButton`]).
    OptionButton(Box<crate::OptionButton>),
    /// A scrollable list of selectable items (see [`crate::ItemList`]).
    ItemList(Box<crate::ItemList>),
    /// A hierarchy of items with columns (see [`crate::Tree`]).
    Tree(Box<crate::Tree>),
    /// Text with BBCode markup and effects (see [`crate::RichTextLabel`]).
    RichTextLabel(Box<crate::RichTextLabel>),
    /// A filled polygon (see [`crate::Polygon2D`]).
    Polygon2D(Box<crate::Polygon2D>),
    /// Tints everything in the world (not in canvas layers), Godot's
    /// `CanvasModulate`: darken it and add `PointLight2D`s for lighting.
    CanvasModulate { color: Color },
    /// A light that brightens the world around it (see [`crate::PointLight`]).
    PointLight2D(Box<crate::PointLight>),
    /// Light from one direction over the whole world, like the sun (see
    /// [`crate::DirectionalLight`]).
    DirectionalLight2D(Box<crate::DirectionalLight>),
    /// An outline that casts shadows from lights with `shadow_enabled`
    /// (see [`crate::LightOccluder`]).
    LightOccluder2D(Box<crate::LightOccluder>),
    /// Connects two bodies (see [`crate::Joint`]): Godot's `PinJoint2D`,
    /// `DampedSpringJoint2D` or `GrooveJoint2D`.
    Joint2D(Box<crate::Joint>),
    /// Holds a [`crate::Curve2D`] for `PathFollow2D` children to move along.
    Path2D(Box<crate::Curve2D>),
    /// Placed `progress` pixels along its parent `Path2D` (see [`crate::PathFollow`]).
    PathFollow2D(Box<crate::PathFollow>),
    /// A polyline with joints and caps (see [`crate::Line2D`]).
    Line2D(Box<crate::Line2D>),
    /// Adds a polygon (split into convex pieces) to its parent `StaticBody2D`
    /// or `Area2D` (Godot's `CollisionPolygon2D`).
    CollisionPolygon2D(Box<crate::CollisionPolygon>),
    /// A bar filled from `min_value` to `value` (see [`crate::ProgressBar`]).
    ProgressBar(Box<crate::ProgressBar>),
    /// Plays a sound. Emits `finished` when playback ends.
    AudioStreamPlayer {
        stream: Option<SoundId>,
        volume_db: f32,
        pitch_scale: f32,
        autoplay: bool,
        playing: bool,
        /// Bus to play on (see [`crate::Audio::add_bus`]); `"Master"` by default.
        bus: String,
        /// Set for Godot's `AudioStreamPlayer2D`: the sound fades with its
        /// distance from the listener and pans left or right.
        spatial: Option<Box<crate::Spatial2D>>,
    },
    /// Where positional sounds are heard from when `current` (Godot's
    /// `AudioListener2D`); without one, the center of the screen.
    AudioListener2D { current: bool },
}

/// Where the transform of a node counts. Only a parent in the same space moves
/// a node; below any other it starts at the origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Space {
    /// It has none.
    None,
    /// 2D.
    Canvas,
    /// 3D.
    World3D,
}

impl NodeKind {
    /// Lists every kind, so that a new one is not 2D by mistake.
    pub(crate) fn space(&self) -> Space {
        match self {
            NodeKind::Node
            | NodeKind::WorldEnvironment(_)
            | NodeKind::Timer { .. }
            | NodeKind::AudioStreamPlayer { spatial: None, .. } => Space::None,
            NodeKind::Node2D
            | NodeKind::Sprite2D { .. }
            | NodeKind::ColorRect { .. }
            | NodeKind::Circle2D { .. }
            | NodeKind::Camera2D(_)
            | NodeKind::Area2D { .. }
            | NodeKind::StaticBody2D { .. }
            | NodeKind::CharacterBody2D(_)
            | NodeKind::RigidBody2D(_)
            | NodeKind::RayCast2D(_)
            | NodeKind::AnimationPlayer(_)
            | NodeKind::AnimationTree(_)
            | NodeKind::NavigationRegion2D(_)
            | NodeKind::NavigationAgent2D(_)
            | NodeKind::NavigationObstacle2D(_)
            | NodeKind::Label { .. }
            | NodeKind::CanvasLayer { .. }
            | NodeKind::AnimatedSprite2D(_)
            | NodeKind::Button(_)
            | NodeKind::TileMapLayer(_)
            | NodeKind::CpuParticles2D(_)
            | NodeKind::TouchScreenButton(_)
            | NodeKind::TouchJoystick(_)
            | NodeKind::Container(_)
            | NodeKind::Slider(_)
            | NodeKind::LineEdit(_)
            | NodeKind::TextEdit(_)
            | NodeKind::OptionButton(_)
            | NodeKind::ItemList(_)
            | NodeKind::Tree(_)
            | NodeKind::RichTextLabel(_)
            | NodeKind::Polygon2D(_)
            | NodeKind::CanvasModulate { .. }
            | NodeKind::PointLight2D(_)
            | NodeKind::DirectionalLight2D(_)
            | NodeKind::LightOccluder2D(_)
            | NodeKind::Joint2D(_)
            | NodeKind::Path2D(_)
            | NodeKind::PathFollow2D(_)
            | NodeKind::Line2D(_)
            | NodeKind::CollisionPolygon2D(_)
            | NodeKind::ProgressBar(_)
            | NodeKind::AudioStreamPlayer { .. }
            | NodeKind::AudioListener2D { .. } => Space::Canvas,
            NodeKind::Node3D
            | NodeKind::Camera3D(_)
            | NodeKind::MeshInstance3D(_)
            | NodeKind::DirectionalLight3D(_)
            | NodeKind::OmniLight3D(_)
            | NodeKind::SpotLight3D(_)
            | NodeKind::StaticBody3D(_)
            | NodeKind::RigidBody3D(_)
            | NodeKind::CharacterBody3D(_) => Space::World3D,
        }
    }

    /// Whether the node has a 2D transform (everything except `Node`, `Timer`,
    /// `AudioStreamPlayer`, `WorldEnvironment` and what `is_3d`).
    pub fn is_2d(&self) -> bool {
        self.space() == Space::Canvas
    }

    /// Whether the node has a 3D transform.
    pub fn is_3d(&self) -> bool {
        self.space() == Space::World3D
    }

    /// Whether scene files have its settings in `properties`: 3D nodes, and
    /// `WorldEnvironment`, which has no transform.
    pub fn has_properties_3d(&self) -> bool {
        self.is_3d() || matches!(self, NodeKind::WorldEnvironment(_))
    }

    /// Human readable class name, like Godot's `get_class()`.
    pub fn class_name(&self) -> &'static str {
        match self {
            NodeKind::Node => "Node",
            NodeKind::Node2D => "Node2D",
            NodeKind::Node3D => "Node3D",
            NodeKind::Camera3D(_) => "Camera3D",
            NodeKind::MeshInstance3D(_) => "MeshInstance3D",
            NodeKind::DirectionalLight3D(_) => "DirectionalLight3D",
            NodeKind::OmniLight3D(_) => "OmniLight3D",
            NodeKind::SpotLight3D(_) => "SpotLight3D",
            NodeKind::StaticBody3D(_) => "StaticBody3D",
            NodeKind::RigidBody3D(_) => "RigidBody3D",
            NodeKind::CharacterBody3D(_) => "CharacterBody3D",
            NodeKind::WorldEnvironment(_) => "WorldEnvironment",
            NodeKind::Sprite2D { .. } => "Sprite2D",
            NodeKind::ColorRect { .. } => "ColorRect",
            NodeKind::Circle2D { .. } => "Circle2D",
            NodeKind::Camera2D(_) => "Camera2D",
            NodeKind::Area2D { .. } => "Area2D",
            NodeKind::StaticBody2D { .. } => "StaticBody2D",
            NodeKind::CharacterBody2D(_) => "CharacterBody2D",
            NodeKind::RigidBody2D(_) => "RigidBody2D",
            NodeKind::RayCast2D(_) => "RayCast2D",
            NodeKind::AnimationPlayer(_) => "AnimationPlayer",
            NodeKind::AnimationTree(_) => "AnimationTree",
            NodeKind::NavigationRegion2D(_) => "NavigationRegion2D",
            NodeKind::NavigationAgent2D(_) => "NavigationAgent2D",
            NodeKind::NavigationObstacle2D(_) => "NavigationObstacle2D",
            NodeKind::Timer { .. } => "Timer",
            NodeKind::Label { .. } => "Label",
            NodeKind::CanvasLayer { .. } => "CanvasLayer",
            NodeKind::AnimatedSprite2D(_) => "AnimatedSprite2D",
            NodeKind::AudioStreamPlayer { spatial: None, .. } => "AudioStreamPlayer",
            NodeKind::AudioStreamPlayer { .. } => "AudioStreamPlayer2D",
            NodeKind::AudioListener2D { .. } => "AudioListener2D",
            NodeKind::Button(b) => match b.style {
                ButtonStyle::Normal => "Button",
                ButtonStyle::CheckBox => "CheckBox",
                ButtonStyle::CheckButton => "CheckButton",
            },
            NodeKind::CpuParticles2D(_) => "CPUParticles2D",
            NodeKind::TileMapLayer(_) => "TileMapLayer",
            NodeKind::TouchScreenButton(_) => "TouchScreenButton",
            NodeKind::TouchJoystick(_) => "TouchJoystick",
            NodeKind::Container(c) => match c.kind {
                crate::ContainerKind::VBox => "VBoxContainer",
                crate::ContainerKind::HBox => "HBoxContainer",
                crate::ContainerKind::Margin => "MarginContainer",
                crate::ContainerKind::Center => "CenterContainer",
                crate::ContainerKind::Panel => "PanelContainer",
                crate::ContainerKind::Scroll => "ScrollContainer",
                crate::ContainerKind::Tabs => "TabContainer",
            },
            NodeKind::Slider(_) => "HSlider",
            NodeKind::LineEdit(_) => "LineEdit",
            NodeKind::TextEdit(_) => "TextEdit",
            NodeKind::OptionButton(_) => "OptionButton",
            NodeKind::ItemList(_) => "ItemList",
            NodeKind::Tree(_) => "Tree",
            NodeKind::RichTextLabel(_) => "RichTextLabel",
            NodeKind::Polygon2D(_) => "Polygon2D",
            NodeKind::CanvasModulate { .. } => "CanvasModulate",
            NodeKind::PointLight2D(_) => "PointLight2D",
            NodeKind::DirectionalLight2D(_) => "DirectionalLight2D",
            NodeKind::LightOccluder2D(_) => "LightOccluder2D",
            NodeKind::Joint2D(j) => j.kind.class_name(),
            NodeKind::Path2D(_) => "Path2D",
            NodeKind::PathFollow2D(_) => "PathFollow2D",
            NodeKind::Line2D(_) => "Line2D",
            NodeKind::CollisionPolygon2D(_) => "CollisionPolygon2D",
            NodeKind::ProgressBar(_) => "ProgressBar",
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
    /// How it is drawn: blend and light modes, or a shader (Godot's `material`).
    pub material: crate::MaterialId,
    /// Use the parent's material instead (Godot's `use_parent_material`).
    pub use_parent_material: bool,
    /// Theme, type variation and overrides (see [`crate::Theme`]).
    pub(crate) theme: Option<Box<crate::NodeTheme>>,
    /// The control as it was before themes changed it, to restore from.
    pub(crate) theme_base: Option<Box<NodeKind>>,
    /// When false, `process`/`physics_process` are not called (Godot's process_mode).
    pub processing: bool,
    /// Offsets the position by `anchor * window size`, e.g. `(0.5, 1.0)` is the
    /// bottom-center of the window. Mostly useful inside a `CanvasLayer`, where a
    /// layer that follows the safe area anchors to that instead.
    pub anchor: Option<Vec2>,
    /// Free-form key/value data, e.g. settings from a scene file (Godot's metadata).
    pub meta: std::collections::BTreeMap<String, crate::Variant>,
    pub(crate) parent: Option<NodeId>,
    /// While nodes are being freed, this still holds the ones that are gone.
    pub(crate) children: Vec<NodeId>,
    pub(crate) freed_children: Option<Box<FreedChildren>>,
    /// As of the last update, like the two below (see `transforms.rs`).
    pub(crate) global: glam::Affine2,
    /// What its kind meant for its place.
    pub(crate) role: crate::transforms::Role,
    /// Where this node's children are placed.
    pub(crate) below: crate::transforms::Area,
    pub(crate) is_ready: bool,
    pub(crate) queued_for_free: bool,
}

/// Children that were freed but are still in `NodeData::children`, because
/// taking them out one by one would be slow.
#[derive(Debug, Default)]
pub(crate) struct FreedChildren {
    ids: Vec<NodeId>,
    /// The children without them, once someone asks; kept up to date from then on.
    others: std::cell::OnceCell<Shrinking>,
    /// Children looked at so far, for the counters.
    looked: usize,
}

impl FreedChildren {
    pub fn freed(&mut self, id: NodeId) {
        self.ids.push(id);
        self.moved_away(id);
    }

    pub fn moved_away(&mut self, id: NodeId) {
        if let Some(others) = self.others.get_mut() {
            self.looked += others.remove(id);
        }
    }

    pub fn added(&mut self, id: NodeId) {
        if let Some(others) = self.others.get_mut() {
            others.ids.push(id);
        }
    }

    /// The children that are left, in a new order.
    pub fn reordered(&mut self, left: &[NodeId]) {
        self.others = std::cell::OnceCell::from(Shrinking::from(left.to_vec()));
    }

    /// `children` without the freed ones, and how many were looked at.
    pub fn finish(self, children: Vec<NodeId>) -> (Vec<NodeId>, usize) {
        let mut looked = self.looked;
        if let Some(others) = self.others.into_inner() {
            return (others.into_vec(), looked + children.len());
        }
        if self.ids.len() > 4 {
            looked += children.len();
            return (without(&children, &self.ids), looked);
        }
        let mut left = Shrinking::from(children);
        for id in self.ids {
            looked += left.remove(id);
        }
        (left.into_vec(), looked)
    }
}

fn without(children: &[NodeId], freed: &[NodeId]) -> Vec<NodeId> {
    let freed: std::collections::HashSet<_> = freed.iter().collect();
    let children = children.iter().copied();
    children.filter(|c| !freed.contains(c)).collect()
}

/// Nodes that leave, mostly the first or the last one: that takes no time,
/// however many there are.
#[derive(Debug)]
pub(crate) struct Shrinking {
    /// Those before `start` have left.
    ids: Vec<NodeId>,
    start: usize,
}

impl From<Vec<NodeId>> for Shrinking {
    fn from(ids: Vec<NodeId>) -> Self {
        Self { ids, start: 0 }
    }
}

impl Shrinking {
    fn left(&self) -> &[NodeId] {
        &self.ids[self.start..]
    }

    /// Returns how many nodes it looked at.
    pub fn remove(&mut self, id: NodeId) -> usize {
        let left = &mut self.ids[self.start..];
        let count = left.len();
        for i in 0..count.div_ceil(2) {
            if left[i] == id {
                left.copy_within(..i, 1);
                self.start += 1;
                return 2 * i + 1;
            }
            let from_end = count - 1 - i;
            if left[from_end] == id {
                self.ids.remove(self.start + from_end);
                return 2 * i + 2;
            }
        }
        count
    }

    pub fn into_vec(mut self) -> Vec<NodeId> {
        self.ids.drain(..self.start);
        self.ids
    }
}

impl NodeData {
    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    pub fn children(&self) -> &[NodeId] {
        let Some(freed) = &self.freed_children else {
            return &self.children;
        };
        let others = || without(&self.children, &freed.ids).into();
        freed.others.get_or_init(others).left()
    }

    /// Local transform including the anchor offset within `area` (the viewport,
    /// or the safe area inside a `CanvasLayer` that follows it).
    pub(crate) fn local_affine(&self, area: crate::Rect2) -> glam::Affine2 {
        let mut t = self.transform;
        t.position += self.anchor_offset(area);
        t.to_affine()
    }

    /// How far the anchor (and the area's corner, for a layer's direct children)
    /// moves the node within `area`.
    pub(crate) fn anchor_offset(&self, area: crate::Rect2) -> Vec2 {
        area.position + self.anchor.unwrap_or(Vec2::ZERO) * area.size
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
    pub(crate) anchor: Option<Vec2>,
    pub(crate) meta: std::collections::BTreeMap<String, crate::Variant>,
    pub(crate) name: String,
    pub(crate) kind: NodeKind,
    pub(crate) transform: Transform2D,
    /// `None` is the identity.
    pub(crate) transform_3d: Option<Box<crate::transforms_3d::Local3D>>,
    pub(crate) visible: bool,
    pub(crate) z_index: i32,
    pub(crate) groups: Vec<String>,
    pub(crate) material: crate::MaterialId,
    pub(crate) use_parent_material: bool,
    pub(crate) theme: Option<Box<crate::NodeTheme>>,
    pub(crate) script: Option<Box<dyn Script>>,
    pub(crate) children: Vec<Node>,
    pub(crate) connections: Vec<(String, String, String)>,
}

impl Node {
    pub fn new(name: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            anchor: None,
            meta: Default::default(),
            name: name.into(),
            kind,
            transform: Transform2D::IDENTITY,
            transform_3d: None,
            visible: true,
            z_index: 0,
            groups: Vec::new(),
            material: crate::MaterialId::NONE,
            use_parent_material: false,
            theme: None,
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

    /// A node with a 3D transform (see [`NodeKind::Node3D`]).
    pub fn node3d(name: impl Into<String>) -> Self {
        Self::new(name, NodeKind::Node3D)
    }

    /// A camera in the 3D world.
    pub fn camera_3d(name: impl Into<String>, camera: crate::Camera3D) -> Self {
        Self::new(name, NodeKind::Camera3D(camera))
    }

    /// Shows a mesh of [`SceneTree::meshes`](crate::SceneTree::meshes) in the 3D
    /// world.
    pub fn mesh_instance_3d(name: impl Into<String>, mesh: crate::MeshId) -> Self {
        let shown = crate::MeshInstance3D {
            mesh,
            ..Default::default()
        };
        Self::new(name, NodeKind::MeshInstance3D(shown))
    }

    /// A material for this node only, in place of those of its mesh. For a
    /// [`Self::mesh_instance_3d`].
    pub fn with_material_override(mut self, material: crate::Material3DId) -> Self {
        if let NodeKind::MeshInstance3D(m) = &mut self.kind {
            m.material_override = material;
        }
        self
    }

    /// The sun of the 3D world.
    pub fn directional_light_3d(name: impl Into<String>, light: crate::DirectionalLight3D) -> Self {
        Self::new(name, NodeKind::DirectionalLight3D(light))
    }

    /// A lamp in the 3D world that shines to all sides.
    pub fn omni_light_3d(name: impl Into<String>, light: crate::OmniLight3D) -> Self {
        Self::new(name, NodeKind::OmniLight3D(light))
    }

    /// A lamp in the 3D world that shines in a cone along its -Z.
    pub fn spot_light_3d(name: impl Into<String>, light: crate::SpotLight3D) -> Self {
        Self::new(name, NodeKind::SpotLight3D(light))
    }

    /// A floor or a wall in the 3D world.
    pub fn static_body_3d(name: impl Into<String>, shape: crate::Shape3D) -> Self {
        let body = crate::StaticBody3D::new(shape);
        Self::new(name, NodeKind::StaticBody3D(Box::new(body)))
    }

    /// A body in the 3D world that falls, rolls and is pushed.
    pub fn rigid_body_3d(name: impl Into<String>, body: crate::RigidBody3D) -> Self {
        Self::new(name, NodeKind::RigidBody3D(Box::new(body)))
    }

    /// A body in the 3D world that a script moves.
    pub fn character_body_3d(name: impl Into<String>, body: crate::CharacterBody3D) -> Self {
        Self::new(name, NodeKind::CharacterBody3D(Box::new(body)))
    }

    /// The background of the 3D world, and light from all sides.
    pub fn world_environment(name: impl Into<String>, environment: crate::Environment) -> Self {
        Self::new(name, NodeKind::WorldEnvironment(Box::new(environment)))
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
        Self::new(name, NodeKind::Camera2D(Box::default()))
    }

    /// A camera with custom settings.
    pub fn camera_with(name: impl Into<String>, camera: crate::Camera) -> Self {
        Self::new(name, NodeKind::Camera2D(Box::new(camera)))
    }

    pub fn area(name: impl Into<String>, shape: Shape2D) -> Self {
        Self::new(
            name,
            NodeKind::Area2D {
                shape,
                monitoring: true,
                collision_layer: 1,
                collision_mask: 1,
            },
        )
    }

    /// A tile map layer. Fill it with `set_cell`, `set_cells_terrain` or `fill_ascii`.
    pub fn tilemap(name: impl Into<String>, layer: TileMapLayer) -> Self {
        Self::new(name, NodeKind::TileMapLayer(Box::new(layer)))
    }

    /// A particle emitter configured by a [`Particles`] value.
    pub fn particles(name: impl Into<String>, particles: Particles) -> Self {
        Self::new(name, NodeKind::CpuParticles2D(Box::new(particles)))
    }

    /// A solid, immovable body.
    pub fn static_body(name: impl Into<String>, shape: Shape2D) -> Self {
        Self::new(
            name,
            NodeKind::StaticBody2D {
                shape,
                collision_layer: 1,
                one_way: false,
            },
        )
    }

    /// A jump-through platform: solid from above, passable from below and the sides.
    pub fn one_way_platform(name: impl Into<String>, shape: Shape2D) -> Self {
        Self::new(
            name,
            NodeKind::StaticBody2D {
                shape,
                collision_layer: 1,
                one_way: true,
            },
        )
    }

    /// A body moved by script with `SceneTree::move_and_slide` / `Ctx::move_and_slide`.
    pub fn character_body(name: impl Into<String>, shape: Shape2D) -> Self {
        Self::new(
            name,
            NodeKind::CharacterBody2D(Box::new(CharacterBody::new(shape))),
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

    /// A text label using the default font.
    pub fn label(
        name: impl Into<String>,
        text: impl Into<String>,
        font_size: f32,
        color: Color,
    ) -> Self {
        Self::new(
            name,
            NodeKind::Label {
                text: text.into(),
                font: FontId::DEFAULT,
                font_size,
                color,
                align: HAlign::Left,
            },
        )
    }

    /// A screen-space layer for UI. Children ignore the camera.
    pub fn canvas_layer(name: impl Into<String>, layer: i32) -> Self {
        Self::new(
            name,
            NodeKind::CanvasLayer {
                layer,
                follow_safe_area: false,
            },
        )
    }

    /// For a `CanvasLayer`: anchor its nodes to the display's safe area, so HUDs
    /// and touch buttons stay clear of notches and rounded corners on phones.
    pub fn with_follow_safe_area(mut self, on: bool) -> Self {
        if let NodeKind::CanvasLayer {
            follow_safe_area, ..
        } = &mut self.kind
        {
            *follow_safe_area = on;
        }
        self
    }

    /// An animated sprite over a sheet of `hframes` x `vframes` equally sized cells.
    /// Add animations with [`Node::with_animation`].
    pub fn animated_sprite(
        name: impl Into<String>,
        texture: TextureId,
        size: Vec2,
        hframes: u32,
        vframes: u32,
    ) -> Self {
        Self::new(
            name,
            NodeKind::AnimatedSprite2D(Box::new(AnimatedSprite {
                texture,
                size,
                modulate: Color::WHITE,
                centered: true,
                flip_h: false,
                hframes,
                vframes,
                animations: Vec::new(),
                animation: String::new(),
                frame: 0,
                elapsed: 0.0,
                playing: false,
            })),
        )
    }

    /// A sound player. Set `autoplay` with [`Node::with_autoplay`] or call
    /// `SceneTree::play_audio`.
    pub fn audio_player(name: impl Into<String>, stream: SoundId) -> Self {
        Self::new(
            name,
            NodeKind::AudioStreamPlayer {
                stream: Some(stream),
                volume_db: 0.0,
                pitch_scale: 1.0,
                autoplay: false,
                playing: false,
                bus: crate::audio::MASTER_BUS.into(),
                spatial: None,
            },
        )
    }

    /// Godot's `AudioStreamPlayer2D`: a sound player with a position, heard
    /// quieter with distance from the listener and panned left or right.
    pub fn audio_player_2d(name: impl Into<String>, stream: SoundId) -> Self {
        let mut n = Self::audio_player(name, stream);
        if let NodeKind::AudioStreamPlayer { spatial, .. } = &mut n.kind {
            *spatial = Some(Box::default());
        }
        n
    }

    /// Godot's `AudioListener2D`, already current.
    pub fn audio_listener(name: impl Into<String>) -> Self {
        Self::new(name, NodeKind::AudioListener2D { current: true })
    }

    /// Distance falloff and panning of an `AudioStreamPlayer2D`.
    pub fn with_spatial(mut self, settings: crate::Spatial2D) -> Self {
        if let NodeKind::AudioStreamPlayer { spatial, .. } = &mut self.kind {
            *spatial = Some(Box::new(settings));
        }
        self
    }

    // ----- builder methods -----

    /// A button with default dark-theme colors.
    pub fn button(name: impl Into<String>, text: impl Into<String>, size: Vec2) -> Self {
        Self::new(
            name,
            NodeKind::Button(Box::new(Button {
                text: text.into(),
                size,
                font: FontId::DEFAULT,
                font_size: (size.y * 0.45).clamp(12.0, 48.0),
                text_color: Color::WHITE,
                color: Color::hex(0x3a3f5c),
                hover_color: Color::hex(0x4b5178),
                pressed_color: Color::hex(0x2a2e44),
                disabled_color: Color::hex(0x2b2d38),
                stylebox: crate::StyleBox::default(),
                disabled: false,
                modulate: Color::WHITE,
                hovered: false,
                held: false,
                toggle_mode: false,
                button_pressed: false,
                button_group: None,
                style: ButtonStyle::Normal,
            })),
        )
    }

    /// A rectangular on-screen touch button (from the origin) that holds `action`
    /// while pressed. Put it under a `CanvasLayer` for a HUD.
    pub fn touch_button(name: impl Into<String>, size: Vec2, action: &str) -> Self {
        Self::new(
            name,
            NodeKind::TouchScreenButton(Box::new(crate::touch::touch_button(
                Shape2D::Rect { size },
                Some(action.to_owned()),
            ))),
        )
    }

    /// A round on-screen touch button centered on the node.
    pub fn touch_button_circle(name: impl Into<String>, radius: f32, action: &str) -> Self {
        Self::new(
            name,
            NodeKind::TouchScreenButton(Box::new(crate::touch::touch_button(
                Shape2D::Circle { radius },
                Some(action.to_owned()),
            ))),
        )
    }

    /// A virtual analog stick centered on the node, driving `ui_left`,
    /// `ui_right`, `ui_up` and `ui_down` (change with [`Self::with_joystick_actions`]).
    pub fn touch_joystick(name: impl Into<String>, radius: f32) -> Self {
        Self::new(
            name,
            NodeKind::TouchJoystick(Box::new(crate::touch::joystick(radius))),
        )
    }

    /// Sets the actions a `TouchJoystick` presses: left, right, up, down.
    pub fn with_joystick_actions(mut self, left: &str, right: &str, up: &str, down: &str) -> Self {
        if let NodeKind::TouchJoystick(j) = &mut self.kind {
            j.actions = Some([left, right, up, down].map(String::from));
        }
        self
    }

    /// Sets the caption of a `TouchScreenButton`.
    pub fn with_touch_text(mut self, text: impl Into<String>, font_size: f32) -> Self {
        if let NodeKind::TouchScreenButton(b) = &mut self.kind {
            b.text = text.into();
            b.font_size = font_size;
        }
        self
    }

    /// Shows a touch control always or only on touch screens.
    pub fn with_touch_visibility(mut self, visibility: crate::TouchVisibility) -> Self {
        match &mut self.kind {
            NodeKind::TouchScreenButton(b) => b.visibility = visibility,
            NodeKind::TouchJoystick(j) => j.visibility = visibility,
            _ => {}
        }
        self
    }

    /// Makes a `TouchScreenButton` react to fingers sliding onto it (d-pads).
    pub fn with_passby_press(mut self, passby: bool) -> Self {
        if let NodeKind::TouchScreenButton(b) = &mut self.kind {
            b.passby_press = passby;
        }
        self
    }

    /// A body simulated by physics (Godot's `RigidBody2D`). The shape is
    /// centered on the node; add a sprite or rect as a child to see it.
    pub fn rigid_body(name: impl Into<String>, shape: Shape2D) -> Self {
        Self::new(
            name,
            NodeKind::RigidBody2D(Box::new(crate::RigidBody::new(shape))),
        )
    }

    /// A ray from the node's origin to `target_position` (Godot's `RayCast2D`).
    /// Read it with `SceneTree::raycast`.
    pub fn raycast(name: impl Into<String>, target_position: Vec2) -> Self {
        Self::new(
            name,
            NodeKind::RayCast2D(Box::new(crate::RayCast::new(target_position))),
        )
    }

    /// Godot's `AnimationPlayer`: plays keyframe [`crate::Animation`]s. Tracks are
    /// relative to its parent, so add it as a child of the node it animates.
    pub fn animation_player(name: impl Into<String>, player: crate::AnimationPlayer) -> Self {
        Self::new(name, NodeKind::AnimationPlayer(Box::new(player)))
    }

    /// Godot's `AnimationTree`: blends animations through a
    /// [`crate::StateMachine`] or blend spaces. Track paths are relative to
    /// its parent, or to the `root_node` of the `AnimationPlayer` it uses.
    pub fn animation_tree(name: impl Into<String>, tree: crate::AnimationTree) -> Self {
        Self::new(name, NodeKind::AnimationTree(Box::new(tree)))
    }

    /// Godot's `NavigationRegion2D` with a (baked) navigation polygon.
    pub fn navigation_region(name: impl Into<String>, polygon: crate::NavigationPolygon) -> Self {
        Self::new(
            name,
            NodeKind::NavigationRegion2D(Box::new(crate::NavigationRegion::new(polygon))),
        )
    }

    /// A region baked from the scene once ready: `outline` minus the static
    /// bodies and obstacles among its children, shrunk by `agent_radius`.
    pub fn navigation_region_baked(
        name: impl Into<String>,
        outline: Vec<Vec2>,
        agent_radius: f32,
    ) -> Self {
        let polygon = crate::NavigationPolygon::new()
            .with_agent_radius(agent_radius)
            .with_outline(outline);
        let mut region = crate::NavigationRegion::new(polygon);
        region.bake_on_ready = true;
        Self::new(name, NodeKind::NavigationRegion2D(Box::new(region)))
    }

    /// Godot's `NavigationAgent2D`: add it as a child of what it moves.
    pub fn navigation_agent(name: impl Into<String>, agent: crate::NavigationAgent) -> Self {
        Self::new(name, NodeKind::NavigationAgent2D(Box::new(agent)))
    }

    /// Godot's `NavigationObstacle2D`.
    pub fn navigation_obstacle(
        name: impl Into<String>,
        obstacle: crate::NavigationObstacle,
    ) -> Self {
        Self::new(name, NodeKind::NavigationObstacle2D(Box::new(obstacle)))
    }

    /// Runs `f` on the `RayCast` of a ray cast node (mask, exceptions…).
    pub fn with_raycast(mut self, f: impl FnOnce(&mut crate::RayCast)) -> Self {
        if let NodeKind::RayCast2D(r) = &mut self.kind {
            f(r);
        }
        self
    }

    /// Runs `f` on the `RigidBody` of a rigid body node (mass, bounce, velocity…).
    pub fn with_rigid(mut self, f: impl FnOnce(&mut crate::RigidBody)) -> Self {
        if let NodeKind::RigidBody2D(b) = &mut self.kind {
            f(b);
        }
        self
    }

    /// A container stacking its children vertically (Godot's `VBoxContainer`).
    pub fn vbox(name: impl Into<String>) -> Self {
        Self::container(name, crate::ContainerKind::VBox)
    }

    /// A container placing its children in a row (Godot's `HBoxContainer`).
    pub fn hbox(name: impl Into<String>) -> Self {
        Self::container(name, crate::ContainerKind::HBox)
    }

    /// Shows a `size` window onto its child and scrolls it (Godot's
    /// `ScrollContainer`): mouse wheel, touch or mouse drag, scroll bars.
    /// Put one container (a VBox, say) inside it.
    pub fn scroll_container(name: impl Into<String>, size: Vec2) -> Self {
        Self::container(name, crate::ContainerKind::Scroll).with_min_size(size)
    }

    /// Scroll modes of a scroll container (horizontal, vertical).
    pub fn with_scroll_modes(
        mut self,
        horizontal: crate::ScrollMode,
        vertical: crate::ScrollMode,
    ) -> Self {
        if let NodeKind::Container(c) = &mut self.kind {
            c.horizontal_scroll_mode = horizontal;
            c.vertical_scroll_mode = vertical;
        }
        self
    }

    /// Keeps the focused control in view (Godot's `follow_focus`).
    pub fn with_follow_focus(mut self, on: bool) -> Self {
        if let NodeKind::Container(c) = &mut self.kind {
            c.follow_focus = on;
        }
        self
    }

    /// Insets its children by `margins` (left, top, right, bottom).
    pub fn margin_container(name: impl Into<String>, margins: [f32; 4]) -> Self {
        Self::container(name, crate::ContainerKind::Margin).with_margins(margins)
    }

    /// Centers its children inside `size`.
    pub fn center_container(name: impl Into<String>, size: Vec2) -> Self {
        Self::container(name, crate::ContainerKind::Center).with_min_size(size)
    }

    /// A background panel around its children (Godot's `PanelContainer`).
    pub fn panel(name: impl Into<String>) -> Self {
        Self::container(name, crate::ContainerKind::Panel).with_margins([16.0; 4])
    }

    pub fn container(name: impl Into<String>, kind: crate::ContainerKind) -> Self {
        Self::new(
            name,
            NodeKind::Container(Box::new(crate::Container::new(kind))),
        )
    }

    /// A horizontal slider from `min` to `max` (step 1, like Godot's).
    pub fn hslider(name: impl Into<String>, min: f64, max: f64, value: f64, width: f32) -> Self {
        Self::new(
            name,
            NodeKind::Slider(Box::new(crate::Slider::new(min, max, value, width))),
        )
    }

    /// Snapping of a slider's value (0 = continuous).
    pub fn with_step(mut self, step: f64) -> Self {
        if let NodeKind::Slider(s) = &mut self.kind {
            s.step = step;
            s.value = s.snap(s.value);
        }
        self
    }

    /// Space between a box container's children.
    pub fn with_separation(mut self, separation: f32) -> Self {
        if let NodeKind::Container(c) = &mut self.kind {
            c.separation = separation;
        }
        self
    }

    pub fn with_alignment(mut self, alignment: crate::BoxAlignment) -> Self {
        if let NodeKind::Container(c) = &mut self.kind {
            c.alignment = alignment;
        }
        self
    }

    /// Insets (left, top, right, bottom) of a margin container or panel.
    pub fn with_margins(mut self, margins: [f32; 4]) -> Self {
        if let NodeKind::Container(c) = &mut self.kind {
            c.margins = margins;
        }
        self
    }

    /// Minimum size of a container (it still grows to fit its children).
    pub fn with_min_size(mut self, size: Vec2) -> Self {
        if let NodeKind::Container(c) = &mut self.kind {
            c.min_size = size;
        }
        self
    }

    /// Which point of a container sits at its position: `(0.5, 0.5)` centers it.
    pub fn with_pivot(mut self, pivot: Vec2) -> Self {
        if let NodeKind::Container(c) = &mut self.kind {
            c.pivot = pivot;
        }
        self
    }

    /// Background color of a container (`None` for none).
    pub fn with_panel_color(mut self, color: Option<Color>) -> Self {
        if let NodeKind::Container(c) = &mut self.kind {
            c.color = color;
        }
        self
    }

    /// Attaches metadata that scripts can read with `Ctx::meta`.
    pub fn with_meta(mut self, key: impl Into<String>, value: impl Into<crate::Variant>) -> Self {
        self.meta.insert(key.into(), value.into());
        self
    }

    /// Positions the node relative to the window: `(0,0)` top-left, `(1,1)` bottom-right.
    /// The node's position becomes an offset from that point.
    pub fn with_anchor(mut self, anchor: Vec2) -> Self {
        self.anchor = Some(anchor);
        self
    }

    /// A check box: a toggle button drawn as a box with a check mark
    /// (Godot's `CheckBox`). Emits `toggled(on)` and `pressed`.
    pub fn check_box(name: impl Into<String>, text: impl Into<String>, size: Vec2) -> Self {
        Self::button(name, text, size).with_style(ButtonStyle::CheckBox)
    }

    /// An on/off switch with a label (Godot's `CheckButton`).
    pub fn check_button(name: impl Into<String>, text: impl Into<String>, size: Vec2) -> Self {
        Self::button(name, text, size).with_style(ButtonStyle::CheckButton)
    }

    /// Sets a button's style; check styles also turn on `toggle_mode`.
    pub fn with_style(mut self, style: ButtonStyle) -> Self {
        if let NodeKind::Button(b) = &mut self.kind {
            b.style = style;
            if style != ButtonStyle::Normal {
                b.toggle_mode = true;
                b.color = Color::TRANSPARENT;
                b.hover_color = Color::rgba(1.0, 1.0, 1.0, 0.06);
                b.pressed_color = Color::rgba(1.0, 1.0, 1.0, 0.1);
                b.disabled_color = Color::TRANSPARENT;
            }
        }
        self
    }

    /// Makes a button stay pressed until clicked again (Godot's `toggle_mode`).
    pub fn with_toggle_mode(mut self, on: bool) -> Self {
        if let NodeKind::Button(b) = &mut self.kind {
            b.toggle_mode = on;
        }
        self
    }

    /// Starts a toggle button on (without emitting `toggled`).
    pub fn with_button_pressed(mut self, on: bool) -> Self {
        if let NodeKind::Button(b) = &mut self.kind {
            b.button_pressed = on;
        }
        self
    }

    /// Puts a toggle button in a radio group (see [`Button::button_group`]).
    pub fn with_button_group(mut self, group: impl Into<String>) -> Self {
        if let NodeKind::Button(b) = &mut self.kind {
            b.toggle_mode = true;
            b.button_group = Some(group.into());
        }
        self
    }

    /// A one-line text field (Godot's `LineEdit`). Emits `text_changed(text)`,
    /// `text_submitted(text)` on Enter, `text_change_rejected(text)` past
    /// `max_length`, and `editing_toggled(on)`.
    pub fn line_edit(name: impl Into<String>, placeholder: impl Into<String>, size: Vec2) -> Self {
        let mut e = crate::LineEdit::new(size);
        e.placeholder = placeholder.into();
        Self::new(name, NodeKind::LineEdit(Box::new(e)))
    }

    /// A multi-line text editor (Godot's `TextEdit`). Emits `text_changed`,
    /// `text_set`, `caret_changed`, `lines_edited_from(from_line, to_line)`
    /// and `editing_toggled(on)`.
    pub fn text_edit(name: impl Into<String>, placeholder: impl Into<String>, size: Vec2) -> Self {
        let mut e = crate::TextEdit::new(size);
        e.placeholder = placeholder.into();
        Self::new(name, NodeKind::TextEdit(Box::new(e)))
    }

    /// Runs `f` on a `TextEdit` (wrapping, line numbers, colors...).
    pub fn with_text_edit(mut self, f: impl FnOnce(&mut crate::TextEdit)) -> Self {
        if let NodeKind::TextEdit(e) = &mut self.kind {
            f(e);
        }
        self
    }

    /// Initial text of a `LineEdit` or `TextEdit`.
    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        match &mut self.kind {
            NodeKind::LineEdit(e) => {
                e.text = text.into();
                e.caret = e.text.chars().count();
            }
            NodeKind::TextEdit(e) => e.init_text(&text.into()),
            NodeKind::Label { text: t, .. } => *t = text.into(),
            NodeKind::Button(b) => b.text = text.into(),
            _ => {}
        }
        self
    }

    /// Hides a `LineEdit`'s text behind `secret_character` (for passwords).
    pub fn with_secret(mut self, secret: bool) -> Self {
        if let NodeKind::LineEdit(e) = &mut self.kind {
            e.secret = secret;
        }
        self
    }

    /// Most characters a `LineEdit` accepts (0: no limit).
    pub fn with_max_length(mut self, max_length: usize) -> Self {
        if let NodeKind::LineEdit(e) = &mut self.kind {
            e.max_length = max_length;
        }
        self
    }

    /// Pins two bodies together at this node's position (Godot's `PinJoint2D`).
    /// `node_a` / `node_b` are paths from the joint; leave `node_b` empty to
    /// pin `node_a` to the world.
    pub fn pin_joint(name: impl Into<String>, node_a: &str, node_b: &str) -> Self {
        Self::joint(name, crate::JointKind::pin(), node_a, node_b)
    }

    /// A spring from this node's position (on A) to `length` below it (on B)
    /// (Godot's `DampedSpringJoint2D`; rotate the node to aim it).
    pub fn spring_joint(name: impl Into<String>, node_a: &str, node_b: &str, length: f32) -> Self {
        Self::joint(
            name,
            crate::JointKind::damped_spring(length),
            node_a,
            node_b,
        )
    }

    /// B slides along a groove on A from this node down to `length`
    /// (Godot's `GrooveJoint2D`).
    pub fn groove_joint(
        name: impl Into<String>,
        node_a: &str,
        node_b: &str,
        length: f32,
        initial_offset: f32,
    ) -> Self {
        Self::joint(
            name,
            crate::JointKind::groove(length, initial_offset),
            node_a,
            node_b,
        )
    }

    pub fn joint(
        name: impl Into<String>,
        kind: crate::JointKind,
        node_a: &str,
        node_b: &str,
    ) -> Self {
        Self::new(
            name,
            NodeKind::Joint2D(Box::new(crate::Joint::new(kind, node_a, node_b))),
        )
    }

    /// Runs `f` on a joint (bias, disable_collision, kind parameters…).
    pub fn with_joint(mut self, f: impl FnOnce(&mut crate::Joint)) -> Self {
        if let NodeKind::Joint2D(j) = &mut self.kind {
            f(j);
        }
        self
    }

    /// Tints the whole world (Godot's `CanvasModulate`); a dark color makes
    /// night, and `PointLight2D`s light it up again.
    pub fn canvas_modulate(name: impl Into<String>, color: Color) -> Self {
        Self::new(name, NodeKind::CanvasModulate { color })
    }

    /// A soft round light of `radius` pixels (Godot's `PointLight2D`; use
    /// [`Node::with_light`] for a texture, energy or offset).
    pub fn point_light(name: impl Into<String>, radius: f32, color: Color) -> Self {
        Self::new(
            name,
            NodeKind::PointLight2D(Box::new(crate::PointLight {
                radius,
                color,
                ..Default::default()
            })),
        )
    }

    /// Light from one direction over the whole world, like the sun (Godot's
    /// `DirectionalLight2D`). It shines along the node's +y axis: down
    /// unrotated, rotate the node to aim it. Use
    /// [`Node::with_directional_light`] for shadows and height.
    pub fn directional_light(name: impl Into<String>, color: Color, energy: f32) -> Self {
        Self::new(
            name,
            NodeKind::DirectionalLight2D(Box::new(crate::DirectionalLight {
                color,
                energy,
                ..Default::default()
            })),
        )
    }

    /// Runs `f` on a `DirectionalLight2D`.
    pub fn with_directional_light(mut self, f: impl FnOnce(&mut crate::DirectionalLight)) -> Self {
        if let NodeKind::DirectionalLight2D(l) = &mut self.kind {
            f(l);
        }
        self
    }

    /// Runs `f` on a `PointLight2D`.
    pub fn with_light(mut self, f: impl FnOnce(&mut crate::PointLight)) -> Self {
        if let NodeKind::PointLight2D(l) = &mut self.kind {
            f(l);
        }
        self
    }

    /// Casts shadows from lights with `shadow_enabled` (Godot's
    /// `LightOccluder2D` with an `OccluderPolygon2D`); `polygon` is a closed
    /// outline in local space.
    pub fn light_occluder(name: impl Into<String>, polygon: impl Into<Vec<Vec2>>) -> Self {
        Self::new(
            name,
            NodeKind::LightOccluder2D(Box::new(crate::LightOccluder::new(polygon))),
        )
    }

    /// Runs `f` on a `LightOccluder2D`.
    pub fn with_occluder(mut self, f: impl FnOnce(&mut crate::LightOccluder)) -> Self {
        if let NodeKind::LightOccluder2D(o) = &mut self.kind {
            f(o);
        }
        self
    }

    /// A path for `PathFollow2D` children (Godot's `Path2D`).
    pub fn path(name: impl Into<String>, curve: crate::Curve2D) -> Self {
        Self::new(name, NodeKind::Path2D(Box::new(curve)))
    }

    /// Follows its parent `Path2D`: set `progress` (or animate it) to move it
    /// along the path (Godot's `PathFollow2D`).
    pub fn path_follow(name: impl Into<String>) -> Self {
        Self::new(name, NodeKind::PathFollow2D(Box::default()))
    }

    /// Runs `f` on a `PathFollow2D` (offsets, rotates, looping…).
    pub fn with_path_follow(mut self, f: impl FnOnce(&mut crate::PathFollow)) -> Self {
        if let NodeKind::PathFollow2D(p) = &mut self.kind {
            f(p);
        }
        self
    }

    /// A filled polygon, convex or concave (Godot's `Polygon2D`).
    pub fn polygon(name: impl Into<String>, points: Vec<Vec2>, color: Color) -> Self {
        Self::new(
            name,
            NodeKind::Polygon2D(Box::new(crate::Polygon2D::new(points, color))),
        )
    }

    /// A line through `points` (Godot's `Line2D`). Tune joints and caps with
    /// [`Node::with_line`].
    pub fn line(name: impl Into<String>, points: Vec<Vec2>, width: f32, color: Color) -> Self {
        Self::new(
            name,
            NodeKind::Line2D(Box::new(crate::Line2D::new(points, width, color))),
        )
    }

    /// Runs `f` on a `Line2D` (closed, joint and cap modes…).
    pub fn with_line(mut self, f: impl FnOnce(&mut crate::Line2D)) -> Self {
        if let NodeKind::Line2D(l) = &mut self.kind {
            f(l);
        }
        self
    }

    /// A collision outline for its parent `StaticBody2D` or `Area2D` (Godot's
    /// `CollisionPolygon2D`): any simple polygon, split into convex pieces.
    pub fn collision_polygon(name: impl Into<String>, points: Vec<Vec2>) -> Self {
        Self::new(
            name,
            NodeKind::CollisionPolygon2D(Box::new(crate::CollisionPolygon::new(points))),
        )
    }

    /// A list of selectable text items, scrolling when they don't fit
    /// (Godot's `ItemList`). Emits `item_selected`, `multi_selected`,
    /// `item_clicked`, `item_activated` and `empty_clicked`.
    pub fn item_list<S: Into<String>>(
        name: impl Into<String>,
        items: impl IntoIterator<Item = S>,
        size: Vec2,
    ) -> Self {
        Self::new(
            name,
            NodeKind::ItemList(Box::new(crate::ItemList::new(items, size))),
        )
    }

    /// Runs `f` on an `ItemList` (select mode, columns, colors...).
    pub fn with_item_list(mut self, f: impl FnOnce(&mut crate::ItemList)) -> Self {
        if let NodeKind::ItemList(l) = &mut self.kind {
            f(l);
        }
        self
    }

    /// An empty hierarchy of items with columns, scrolling when it doesn't fit
    /// (Godot's `Tree`). Add items in [`Node::with_tree`]. Emits
    /// `item_selected`, `multi_selected`, `item_activated`, `item_edited`,
    /// `item_collapsed` and more (see [`crate::Tree`]).
    pub fn tree(name: impl Into<String>, size: Vec2) -> Self {
        Self::new(name, NodeKind::Tree(Box::new(crate::Tree::new(size))))
    }

    /// Runs `f` on a `Tree` (items, columns, select mode, colors...).
    pub fn with_tree(mut self, f: impl FnOnce(&mut crate::Tree)) -> Self {
        if let NodeKind::Tree(t) = &mut self.kind {
            f(t);
        }
        self
    }

    /// Text with BBCode markup (Godot's `RichTextLabel` with `bbcode_enabled`),
    /// wrapped at `size.x`: `"[b]Bold[/b] and [wave]wavy[/wave]"`.
    pub fn rich_text(name: impl Into<String>, bbcode: &str, size: Vec2) -> Self {
        Self::new(
            name,
            NodeKind::RichTextLabel(Box::new(crate::RichTextLabel::new(bbcode, size))),
        )
    }

    /// Runs `f` on a `RichTextLabel` (font size, fit content, alignment...).
    pub fn with_rich_text(mut self, f: impl FnOnce(&mut crate::RichTextLabel)) -> Self {
        if let NodeKind::RichTextLabel(l) = &mut self.kind {
            f(l);
        }
        self
    }

    /// Shows one child at a time, chosen with a row of tabs named after the
    /// children (Godot's `TabContainer`). `size` is its minimum size.
    pub fn tab_container(name: impl Into<String>, size: Vec2) -> Self {
        Self::container(name, crate::ContainerKind::Tabs).with_min_size(size)
    }

    /// A drop-down list of `items` (Godot's `OptionButton`); the first item is
    /// selected. Emits `item_selected(index)`.
    pub fn option_button<S: Into<String>>(
        name: impl Into<String>,
        items: impl IntoIterator<Item = S>,
        size: Vec2,
    ) -> Self {
        let items = items.into_iter().map(Into::into).collect();
        Self::new(
            name,
            NodeKind::OptionButton(Box::new(crate::OptionButton::new(items, size))),
        )
    }

    /// Which item of an `OptionButton` starts selected (-1: none).
    pub fn with_selected(mut self, index: i32) -> Self {
        if let NodeKind::OptionButton(o) = &mut self.kind {
            o.selected = if (0..o.items.len() as i32).contains(&index) {
                index
            } else {
                -1
            };
        }
        self
    }

    /// A bar showing how far `value` is between `min` and `max`, with a
    /// percentage (Godot's `ProgressBar`). Emits `value_changed(value)`.
    pub fn progress_bar(
        name: impl Into<String>,
        min: f64,
        max: f64,
        value: f64,
        size: Vec2,
    ) -> Self {
        Self::new(
            name,
            NodeKind::ProgressBar(Box::new(crate::ProgressBar::new(min, max, value, size))),
        )
    }

    /// Whether a `ProgressBar` prints its percentage.
    pub fn with_show_percentage(mut self, show: bool) -> Self {
        if let NodeKind::ProgressBar(p) = &mut self.kind {
            p.show_percentage = show;
        }
        self
    }

    /// Sets a `Button`'s colors (normal, hover, pressed).
    pub fn with_button_colors(mut self, normal: Color, hover: Color, pressed: Color) -> Self {
        if let NodeKind::Button(b) = &mut self.kind {
            b.color = normal;
            b.hover_color = hover;
            b.pressed_color = pressed;
        }
        self
    }

    /// Sets the collision layer bits of a body or area (which layers it is on).
    pub fn with_collision_layer(mut self, layer: u32) -> Self {
        match &mut self.kind {
            NodeKind::Area2D {
                collision_layer, ..
            }
            | NodeKind::StaticBody2D {
                collision_layer, ..
            } => {
                *collision_layer = layer;
            }
            NodeKind::RigidBody2D(b) => b.collision_layer = layer,
            NodeKind::CharacterBody2D(b) => b.collision_layer = layer,
            NodeKind::StaticBody3D(b) => b.collision_layer = layer,
            NodeKind::RigidBody3D(b) => b.collision_layer = layer,
            NodeKind::CharacterBody3D(b) => b.collision_layer = layer,
            NodeKind::TileMapLayer(t) => t.collision_layer = layer,
            _ => {}
        }
        self
    }

    /// Sets the collision mask bits of a body or area (which layers it detects).
    pub fn with_collision_mask(mut self, mask: u32) -> Self {
        match &mut self.kind {
            NodeKind::Area2D { collision_mask, .. } => *collision_mask = mask,
            NodeKind::RigidBody2D(b) => b.collision_mask = mask,
            NodeKind::CharacterBody2D(b) => b.collision_mask = mask,
            NodeKind::StaticBody3D(b) => b.collision_mask = mask,
            NodeKind::RigidBody3D(b) => b.collision_mask = mask,
            NodeKind::CharacterBody3D(b) => b.collision_mask = mask,
            NodeKind::RayCast2D(r) => r.collision_mask = mask,
            _ => {}
        }
        self
    }

    /// Sets a `Label`'s horizontal alignment.
    pub fn with_align(mut self, align: HAlign) -> Self {
        if let NodeKind::Label { align: a, .. } = &mut self.kind {
            *a = align;
        }
        self
    }

    /// Sets the font of a `Label` or another node with text (a `TabContainer`
    /// uses it for its titles, a `Tree` also for its column titles).
    pub fn with_font(mut self, font: FontId) -> Self {
        match &mut self.kind {
            NodeKind::Label { font: f, .. } => *f = font,
            NodeKind::RichTextLabel(l) => l.font = font,
            NodeKind::Button(b) => b.font = font,
            NodeKind::OptionButton(o) => o.font = font,
            NodeKind::LineEdit(e) => e.font = font,
            NodeKind::TextEdit(e) => e.font = font,
            NodeKind::ItemList(l) => l.font = font,
            NodeKind::Tree(t) => (t.font, t.title_font) = (font, font),
            NodeKind::ProgressBar(p) => p.font = font,
            NodeKind::TouchScreenButton(b) => b.font = font,
            NodeKind::Container(c) => c.tab_font = font,
            _ => {}
        }
        self
    }

    /// Adds an animation to an `AnimatedSprite2D`. The first one added starts playing.
    pub fn with_animation(
        mut self,
        name: impl Into<String>,
        frames: impl Into<Vec<u32>>,
        fps: f32,
        looping: bool,
    ) -> Self {
        if let NodeKind::AnimatedSprite2D(sprite) = &mut self.kind {
            let name = name.into();
            if sprite.animations.is_empty() {
                sprite.animation = name.clone();
                sprite.playing = true;
            }
            sprite.animations.push((
                name,
                SpriteAnimation {
                    frames: frames.into(),
                    fps,
                    looping,
                },
            ));
        }
        self
    }

    /// Mirrors an `AnimatedSprite2D` horizontally.
    pub fn with_flip_h(mut self, flip: bool) -> Self {
        if let NodeKind::AnimatedSprite2D(sprite) = &mut self.kind {
            sprite.flip_h = flip;
        }
        self
    }

    /// Starts an `AudioStreamPlayer` as soon as it enters the tree.
    pub fn with_autoplay(mut self, autoplay: bool) -> Self {
        if let NodeKind::AudioStreamPlayer { autoplay: a, .. } = &mut self.kind {
            *a = autoplay;
        }
        self
    }

    /// The bus an `AudioStreamPlayer` plays on, e.g. `"Music"`.
    pub fn with_bus(mut self, name: &str) -> Self {
        if let NodeKind::AudioStreamPlayer { bus, .. } = &mut self.kind {
            *bus = name.to_owned();
        }
        self
    }

    /// Volume of an `AudioStreamPlayer` in decibels (0 = unchanged, -6 ≈ half).
    pub fn with_volume_db(mut self, volume_db: f32) -> Self {
        if let NodeKind::AudioStreamPlayer { volume_db: v, .. } = &mut self.kind {
            *v = volume_db;
        }
        self
    }

    /// A 3D node has no 2D transform, and only 3D nodes have a 3D one.
    fn expect_space(&self, is_3d: bool, method: &str) {
        debug_assert!(
            self.kind.is_3d() == is_3d,
            "Node::{method} does nothing for '{}', a {}",
            self.name,
            self.kind.class_name()
        );
    }

    /// For 3D nodes there is [`Self::with_position_3d`].
    pub fn with_position(mut self, position: Vec2) -> Self {
        self.expect_space(false, "with_position");
        self.transform.position = position;
        self
    }

    pub fn with_rotation(mut self, radians: f32) -> Self {
        self.expect_space(false, "with_rotation");
        self.transform.rotation = radians;
        self
    }

    fn local_3d(&mut self, method: &str) -> &mut crate::transforms_3d::Local3D {
        self.expect_space(true, method);
        self.transform_3d.get_or_insert_default()
    }

    /// The position of a 3D node, relative to a 3D parent.
    pub fn with_position_3d(mut self, position: Vec3) -> Self {
        self.local_3d("with_position_3d").transform.position = position;
        self
    }

    /// The rotation of a 3D node.
    pub fn with_rotation_3d(mut self, rotation: Quat) -> Self {
        self.local_3d("with_rotation_3d").transform.rotation = rotation;
        self
    }

    /// The rotation of a 3D node in degrees (see
    /// [`SceneTree::rotation_degrees_3d`](crate::SceneTree::rotation_degrees_3d)).
    pub fn with_rotation_degrees_3d(mut self, degrees: Vec3) -> Self {
        let local = self.local_3d("with_rotation_degrees_3d");
        local.set_rotation_degrees(degrees);
        self
    }

    /// The scale of a 3D node.
    pub fn with_scale_3d(mut self, scale: Vec3) -> Self {
        self.local_3d("with_scale_3d").transform.scale = scale;
        self
    }

    /// Position, rotation and scale of a 3D node.
    pub fn with_transform_3d(mut self, transform: Transform3D) -> Self {
        self.local_3d("with_transform_3d").transform = transform;
        self
    }

    /// Draws it with a material (Godot's `material`): see [`crate::Materials`].
    pub fn with_material(mut self, material: crate::MaterialId) -> Self {
        self.material = material;
        self
    }

    /// Gives this node and everything below it a theme (Godot's `theme`).
    pub fn with_theme(mut self, theme: crate::ThemeId) -> Self {
        self.theme.get_or_insert_with(Box::default).theme = Some(theme);
        self
    }

    /// Looks theme items up in `variation` first (Godot's `theme_type_variation`).
    pub fn with_theme_type_variation(mut self, variation: &str) -> Self {
        self.theme.get_or_insert_with(Box::default).type_variation = variation.to_owned();
        self
    }

    /// Overrides one theme item on this node (Godot's `theme_override_*`):
    /// `.with_theme_override("font_color", Color::RED)`,
    /// `.with_theme_override("normal", StyleBox::flat(...))`.
    pub fn with_theme_override(mut self, name: &str, value: impl Into<crate::ThemeValue>) -> Self {
        let t = self.theme.get_or_insert_with(Box::default);
        let value = value.into();
        let dt = value.data_type();
        t.overrides
            .retain(|(n, v)| !(n == name && v.data_type() == dt));
        t.overrides.push((name.to_owned(), value));
        self
    }

    /// Overrides the `font_size` item (a float can't tell sizes from constants).
    pub fn with_theme_font_size_override(self, name: &str, size: f32) -> Self {
        self.with_theme_override(name, crate::ThemeValue::FontSize(size))
    }

    /// Overrides a constant item (`separation`, `margin_left`...).
    pub fn with_theme_constant_override(self, name: &str, value: f32) -> Self {
        self.with_theme_override(name, crate::ThemeValue::Constant(value))
    }

    /// Draws it with its parent's material (Godot's `use_parent_material`).
    pub fn with_parent_material(mut self, on: bool) -> Self {
        self.use_parent_material = on;
        self
    }

    pub fn with_scale(mut self, scale: Vec2) -> Self {
        self.expect_space(false, "with_scale");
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

//! Touch screens: touch events with mouse emulation, `TouchScreenButton` and
//! a virtual joystick.
//!
//! Like Godot, the first finger also acts as the left mouse button
//! ([`Input::emulate_mouse_from_touch`](crate::Input::emulate_mouse_from_touch)),
//! so menus built with `Button` work on phones without changes. For gameplay,
//! [`TouchScreenButton`] supports multitouch (run and jump at the same time)
//! and presses an input action, so the same `is_action_pressed("jump")` code
//! works with a keyboard, a gamepad and a touch screen. [`TouchJoystick`] does
//! the same for analog movement (`get_vector`).

use glam::Vec2;

pub use crate::input::{TouchPhase, TouchPoint};
use crate::lists::Tag;
use crate::{Color, FontId, MouseButton, NodeId, NodeKind, SceneTree, Shape2D, TextureId};

/// Finger id used when the mouse emulates a touch.
pub const MOUSE_TOUCH_ID: u64 = u64::MAX;

/// When a touch control is shown (Godot's `TouchScreenButton.visibility_mode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TouchVisibility {
    #[default]
    Always,
    /// Only on devices with a touch screen
    /// ([`Input::touchscreen_available`](crate::Input::touchscreen_available)).
    TouchscreenOnly,
}

/// State of a [`NodeKind::TouchScreenButton`].
#[derive(Clone, Debug, PartialEq)]
pub struct TouchScreenButton {
    /// Touch area: a rectangle from the node's origin (top-left) or a circle
    /// centered on it.
    pub shape: Shape2D,
    /// Input action held down while the button is pressed.
    pub action: Option<String>,
    /// Press when a finger slides onto the button, release when it slides off
    /// (handy for d-pads), instead of only reacting to fingers that start on it.
    pub passby_press: bool,
    pub visibility: TouchVisibility,
    /// Drawn instead of a solid shape when set.
    pub texture: Option<TextureId>,
    pub texture_pressed: Option<TextureId>,
    pub color: Color,
    pub pressed_color: Color,
    /// Optional caption, centered.
    pub text: String,
    pub font: FontId,
    pub font_size: f32,
    pub text_color: Color,
    pub(crate) finger: Option<u64>,
}

impl TouchScreenButton {
    pub fn is_pressed(&self) -> bool {
        self.finger.is_some()
    }

    fn contains(&self, local: Vec2) -> bool {
        match self.shape {
            Shape2D::Rect { size } => {
                local.x >= 0.0 && local.y >= 0.0 && local.x <= size.x && local.y <= size.y
            }
            Shape2D::Circle { radius } => local.length() <= radius,
            Shape2D::Convex(_) => {
                crate::physics::WorldShape::new(self.shape, &glam::Affine2::IDENTITY)
                    .contains(local)
            }
        }
    }

    /// Top-left corner and size of the drawn area, in local coordinates.
    pub(crate) fn bounds(&self) -> (Vec2, Vec2) {
        match self.shape {
            Shape2D::Rect { size } => (Vec2::ZERO, size),
            Shape2D::Circle { radius } => (Vec2::splat(-radius), Vec2::splat(radius * 2.0)),
            Shape2D::Convex(_) => {
                let (size, center) = self.shape.bounds();
                (center - size * 0.5, size)
            }
        }
    }
}

/// State of a [`NodeKind::TouchJoystick`]: an on-screen analog stick centered
/// on the node.
#[derive(Clone, Debug, PartialEq)]
pub struct TouchJoystick {
    /// How far the knob can move from the center.
    pub radius: f32,
    pub knob_radius: f32,
    /// Actions for left, right, up and down, pressed with analog strength.
    pub actions: Option<[String; 4]>,
    /// Fraction of `radius` that counts as centered.
    pub deadzone: f32,
    pub visibility: TouchVisibility,
    pub base_color: Color,
    pub knob_color: Color,
    pub(crate) finger: Option<u64>,
    pub(crate) knob: Vec2,
    pub(crate) output: Vec2,
}

impl TouchJoystick {
    /// Current direction, length 0..1 (+Y is down).
    pub fn output(&self) -> Vec2 {
        self.output
    }

    pub fn is_pressed(&self) -> bool {
        self.finger.is_some()
    }

    /// Knob offset from the center, for drawing.
    pub fn knob_offset(&self) -> Vec2 {
        self.knob
    }

    fn apply(&mut self, local: Vec2) {
        let radius = self.radius.max(1e-3);
        self.knob = local.clamp_length_max(radius);
        let v = self.knob / radius;
        let dz = self.deadzone.clamp(0.0, 0.99);
        let len = v.length();
        self.output = if len <= dz {
            Vec2::ZERO
        } else {
            v / len * ((len - dz) / (1.0 - dz)).min(1.0)
        };
    }
}

pub(crate) fn touch_button(shape: Shape2D, action: Option<String>) -> TouchScreenButton {
    TouchScreenButton {
        shape,
        action,
        passby_press: false,
        visibility: TouchVisibility::Always,
        texture: None,
        texture_pressed: None,
        color: Color::rgba(1.0, 1.0, 1.0, 0.25),
        pressed_color: Color::rgba(1.0, 1.0, 1.0, 0.5),
        text: String::new(),
        font: FontId::DEFAULT,
        font_size: 24.0,
        text_color: Color::WHITE,
        finger: None,
    }
}

pub(crate) fn joystick(radius: f32) -> TouchJoystick {
    TouchJoystick {
        radius,
        knob_radius: radius * 0.45,
        actions: Some(["ui_left", "ui_right", "ui_up", "ui_down"].map(String::from)),
        deadzone: 0.2,
        visibility: TouchVisibility::Always,
        base_color: Color::rgba(1.0, 1.0, 1.0, 0.18),
        knob_color: Color::rgba(1.0, 1.0, 1.0, 0.45),
        finger: None,
        knob: Vec2::ZERO,
        output: Vec2::ZERO,
    }
}

impl SceneTree {
    /// Called by the platform layer for every touch event; `physical` is in
    /// window pixels. Updates [`Input::touches`](crate::Input::touches) and, if
    /// enabled, emulates the left mouse button with the first finger.
    pub fn touch_event(&mut self, id: u64, phase: TouchPhase, physical: Vec2) {
        if id != MOUSE_TOUCH_ID {
            self.input.touchscreen_available = true;
        }
        let position = self.window_to_viewport(physical);
        match phase {
            TouchPhase::Started => self.input.touch_start(id, position),
            TouchPhase::Moved => self.input.touch_move(id, position),
            TouchPhase::Ended | TouchPhase::Cancelled => self.input.touch_end(id, position),
        }
        if !self.input.emulate_mouse_from_touch || id == MOUSE_TOUCH_ID {
            return;
        }
        match phase {
            TouchPhase::Started if self.mouse_finger.is_none() => {
                self.mouse_finger = Some(id);
                self.set_mouse_window_position(physical);
                self.input.press(MouseButton::Left);
            }
            TouchPhase::Moved if self.mouse_finger == Some(id) => {
                self.set_mouse_window_position(physical);
            }
            TouchPhase::Ended | TouchPhase::Cancelled if self.mouse_finger == Some(id) => {
                self.mouse_finger = None;
                self.set_mouse_window_position(physical);
                self.input.release(MouseButton::Left);
            }
            _ => {}
        }
    }

    /// Called by the platform layer for mouse buttons. With
    /// [`Input::emulate_touch_from_mouse`](crate::Input::emulate_touch_from_mouse)
    /// the left button also acts as a finger.
    pub fn mouse_button_event(&mut self, button: MouseButton, pressed: bool) {
        if pressed {
            self.input.press(button);
        } else {
            self.input.release(button);
        }
        if button != MouseButton::Left {
            return;
        }
        let at = self.input.mouse_position();
        if pressed && self.input.emulate_touch_from_mouse {
            self.input.touch_start(MOUSE_TOUCH_ID, at);
        } else if !pressed && self.input.touch(MOUSE_TOUCH_ID).is_some() {
            self.input.touch_end(MOUSE_TOUCH_ID, at);
        }
    }

    /// Whether a touch control should be shown and react to touches.
    fn touch_control_active(&self, id: NodeId, visibility: TouchVisibility) -> bool {
        self.is_visible_in_tree(id)
            && (visibility == TouchVisibility::Always || self.input.touchscreen_available)
    }

    pub(crate) fn touch_control_visible(&self, visibility: TouchVisibility) -> bool {
        visibility == TouchVisibility::Always || self.input.touchscreen_available
    }

    /// A touch position in a node's local coordinates.
    fn touch_local(&self, id: NodeId, position: Vec2) -> Vec2 {
        let p = if self.is_in_canvas_layer(id) {
            position
        } else {
            self.screen_to_world(position)
        };
        self.global_transform(id).inverse().transform_point2(p)
    }

    /// Runs `TouchScreenButton` and `TouchJoystick` nodes (once per frame).
    pub(crate) fn update_touch_controls(&mut self) {
        // Release actions held by nodes that no longer exist.
        let held = std::mem::take(&mut self.touch_held);
        for (node, action) in held {
            if self.node(node).is_some() {
                self.touch_held.push((node, action));
            } else {
                self.input.action_release(&action);
            }
        }

        let started: Vec<TouchPoint> = self.input.just_started_touches().copied().collect();
        let current: Vec<TouchPoint> = self.input.touches().to_vec();
        let ended: Vec<TouchPoint> = self.input.just_ended_touches().to_vec();

        let kinds = [Tag::TouchScreenButton, Tag::TouchJoystick];
        for &id in self.nodes_of(kinds).iter() {
            match self.node(id).map(|n| &n.kind) {
                Some(NodeKind::TouchScreenButton(b)) => {
                    let active = self.touch_control_active(id, b.visibility);
                    self.update_touch_button(id, active, &started, &current, &ended);
                }
                Some(NodeKind::TouchJoystick(j)) => {
                    let active = self.touch_control_active(id, j.visibility);
                    self.update_joystick(id, active, &started, &current, &ended);
                }
                _ => {}
            }
        }
    }

    fn update_touch_button(
        &mut self,
        id: NodeId,
        active: bool,
        started: &[TouchPoint],
        current: &[TouchPoint],
        ended: &[TouchPoint],
    ) {
        let locals: Vec<(u64, Vec2, bool)> = started
            .iter()
            .map(|t| (t.id, t.position, true))
            .chain(current.iter().map(|t| (t.id, t.position, false)))
            .map(|(f, p, s)| (f, self.touch_local(id, p), s))
            .collect();
        let Some(NodeKind::TouchScreenButton(b)) = self.node_mut(id).map(|n| &mut n.kind) else {
            return;
        };
        let was = b.finger;
        if !active {
            b.finger = None;
        } else {
            if let Some(f) = b.finger {
                let lifted = ended.iter().any(|t| t.id == f);
                let gone = !current.iter().any(|t| t.id == f);
                let slid_off = b.passby_press
                    && locals
                        .iter()
                        .any(|(id, local, _)| *id == f && !b.contains(*local));
                if lifted || gone || slid_off {
                    b.finger = None;
                }
            }
            if b.finger.is_none() {
                b.finger = locals
                    .iter()
                    .find(|(f, local, just_started)| {
                        (*just_started || b.passby_press) && b.contains(*local) && Some(*f) != was
                    })
                    .map(|(f, _, _)| *f);
            }
        }
        let now = b.finger;
        let action = b.action.clone();
        if was.is_some() == now.is_some() {
            return;
        }
        if now.is_some() {
            if let Some(a) = action {
                self.input.action_press(&a, 1.0);
                self.touch_held.push((id, a));
            }
            self.emit_signal(id, "pressed", []);
        } else {
            if let Some(a) = action {
                self.input.action_release(&a);
                self.touch_held.retain(|(n, x)| !(*n == id && *x == a));
            }
            self.emit_signal(id, "released", []);
        }
    }

    fn update_joystick(
        &mut self,
        id: NodeId,
        active: bool,
        started: &[TouchPoint],
        current: &[TouchPoint],
        ended: &[TouchPoint],
    ) {
        let starts: Vec<(u64, Vec2)> = started
            .iter()
            .map(|t| (t.id, self.touch_local(id, t.position)))
            .collect();
        let moves: Vec<(u64, Vec2)> = current
            .iter()
            .map(|t| (t.id, self.touch_local(id, t.position)))
            .collect();
        let Some(NodeKind::TouchJoystick(j)) = self.node_mut(id).map(|n| &mut n.kind) else {
            return;
        };
        let was_pressed = j.finger.is_some();
        if !active {
            j.finger = None;
        }
        if let Some(f) = j.finger
            && (ended.iter().any(|t| t.id == f) || !current.iter().any(|t| t.id == f))
        {
            j.finger = None;
        }
        if active && j.finger.is_none() {
            // A little slack around the base makes it easier to grab.
            let reach = j.radius * 1.25;
            j.finger = starts
                .iter()
                .find(|(_, local)| local.length() <= reach)
                .map(|(f, _)| *f);
        }
        match j.finger.and_then(|f| moves.iter().find(|(id, _)| *id == f)) {
            Some((_, local)) => j.apply(*local),
            None => {
                j.knob = Vec2::ZERO;
                j.output = Vec2::ZERO;
            }
        }
        let out = j.output;
        let Some(actions) = j.actions.clone() else {
            return;
        };
        let strengths = [
            (-out.x).max(0.0),
            out.x.max(0.0),
            (-out.y).max(0.0),
            out.y.max(0.0),
        ];
        for (action, strength) in actions.iter().zip(strengths) {
            if strength > 0.0 {
                self.input.action_press(action, strength);
                if !self.touch_held.iter().any(|(n, a)| *n == id && a == action) {
                    self.touch_held.push((id, action.clone()));
                }
            } else if was_pressed || self.touch_held.iter().any(|(n, a)| *n == id && a == action) {
                self.input.action_release(action);
                self.touch_held.retain(|(n, a)| !(*n == id && a == action));
            }
        }
    }
}

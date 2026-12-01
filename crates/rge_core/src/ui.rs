//! UI layout and widgets: containers (like Godot's `VBoxContainer`,
//! `HBoxContainer`, `MarginContainer`, `CenterContainer` and `PanelContainer`),
//! `HSlider`, and keyboard/gamepad focus.
//!
//! Containers arrange their *control* children (buttons, labels, sliders,
//! color rects, sprites, touch buttons and other containers) every frame;
//! other children keep their own positions. Like Godot's default `SIZE_FILL`,
//! boxes stretch buttons, sliders and nested containers across their width
//! (VBox) or height (HBox).
//!
//! Focus: one control at a time can have it ([`SceneTree::grab_focus`]).
//! `ui_up` / `ui_down` / `ui_left` / `ui_right` move it to the closest control
//! in that direction, `ui_accept` presses the focused button and `ui_left` /
//! `ui_right` change a focused slider, so menus work with a keyboard or a
//! gamepad. Clicking a control also focuses it.

use glam::Vec2;

use crate::{Color, NodeId, NodeKind, SceneTree, Variant};

/// What a [`Container`] does with its children.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerKind {
    /// Stacks children top to bottom.
    VBox,
    /// Places children left to right.
    HBox,
    /// Insets children by `margins`.
    Margin,
    /// Centers each child.
    Center,
    /// Like `Margin`, with a background color (Godot's `PanelContainer`).
    Panel,
}

/// Where a box puts its children when it is bigger than they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoxAlignment {
    #[default]
    Begin,
    Center,
    End,
}

/// State of a [`NodeKind::Container`].
#[derive(Clone, Debug, PartialEq)]
pub struct Container {
    pub kind: ContainerKind,
    /// Minimum size; the container grows to fit its children.
    pub min_size: Vec2,
    /// Space between children of a box (Godot's default is 4).
    pub separation: f32,
    pub alignment: BoxAlignment,
    /// Left, top, right, bottom insets (`Margin` and `Panel`).
    pub margins: [f32; 4],
    /// Background (always drawn for `Panel`, optional for the others).
    pub color: Option<Color>,
    /// Which point of the container sits at the node's position: `(0, 0)` is
    /// the top-left corner, `(0.5, 0.5)` the center. Combined with an anchor
    /// this keeps a menu centered on screen whatever its size.
    pub pivot: Vec2,
    pub(crate) size: Vec2,
}

impl Container {
    pub fn new(kind: ContainerKind) -> Self {
        Self {
            kind,
            min_size: Vec2::ZERO,
            separation: 4.0,
            alignment: BoxAlignment::Begin,
            margins: [0.0; 4],
            color: (kind == ContainerKind::Panel).then(|| Color::rgba(0.08, 0.1, 0.16, 0.85)),
            pivot: Vec2::ZERO,
            size: Vec2::ZERO,
        }
    }

    /// The size from the last layout.
    pub fn size(&self) -> Vec2 {
        self.size
    }

    /// Top-left corner of the container relative to the node.
    pub fn top_left(&self) -> Vec2 {
        -self.pivot * self.size
    }

    fn insets(&self) -> (Vec2, Vec2) {
        match self.kind {
            ContainerKind::Margin | ContainerKind::Panel => {
                let [l, t, r, b] = self.margins;
                (Vec2::new(l, t), Vec2::new(l + r, t + b))
            }
            _ => (Vec2::ZERO, Vec2::ZERO),
        }
    }
}

/// State of a [`NodeKind::Slider`] (Godot's `HSlider`). Emits
/// `value_changed(value)`, `drag_started` and `drag_ended`.
#[derive(Clone, Debug, PartialEq)]
pub struct Slider {
    pub size: Vec2,
    pub min_value: f64,
    pub max_value: f64,
    /// Values snap to multiples of this above `min_value` (0 = no snapping).
    pub step: f64,
    pub(crate) value: f64,
    pub track_color: Color,
    pub fill_color: Color,
    pub grabber_color: Color,
    pub editable: bool,
    pub(crate) dragging: bool,
}

impl Slider {
    pub fn value(&self) -> f64 {
        self.value
    }

    /// `value` clamped to the range and snapped to `step`.
    pub fn snap(&self, value: f64) -> f64 {
        let (lo, hi) = (
            self.min_value.min(self.max_value),
            self.max_value.max(self.min_value),
        );
        let mut v = value.clamp(lo, hi);
        if self.step > 0.0 {
            v = lo + ((v - lo) / self.step).round() * self.step;
            // Drop float noise such as 0.30000000000000004.
            v = ((v * 1e9).round() / 1e9).clamp(lo, hi);
        }
        v
    }

    /// Position of the value along the track, 0..1.
    pub fn ratio(&self) -> f32 {
        let span = self.max_value - self.min_value;
        if span.abs() < f64::EPSILON {
            0.0
        } else {
            ((self.value - self.min_value) / span).clamp(0.0, 1.0) as f32
        }
    }

    pub(crate) fn new(min_value: f64, max_value: f64, value: f64, width: f32) -> Self {
        let mut s = Self {
            size: Vec2::new(width, 24.0),
            min_value,
            max_value,
            step: 1.0,
            value: min_value,
            track_color: Color::hex(0x2b2f45),
            fill_color: Color::hex(0x2a9d8f),
            grabber_color: Color::hex(0xe9f5f3),
            editable: true,
            dragging: false,
        };
        // Clamped now; snapped to `step` once it is set (see `Node::with_step`).
        s.value = value.clamp(min_value.min(max_value), max_value.max(min_value));
        s
    }
}

/// Minimum size of a control for layout, or `None` for non-control nodes.
fn control_size(tree: &mut SceneTree, id: NodeId) -> Option<Vec2> {
    let node = tree.node(id)?;
    if !node.visible {
        return None;
    }
    Some(match &node.kind {
        NodeKind::Button(b) => b.size,
        NodeKind::ColorRect { size, .. } => *size,
        NodeKind::Sprite2D { size, .. } => *size,
        NodeKind::Slider(s) => s.size,
        NodeKind::TouchScreenButton(b) => b.bounds().1,
        NodeKind::Container(c) => c.size,
        NodeKind::Label {
            text,
            font,
            font_size,
            ..
        } => {
            let (text, font, size) = (text.clone(), *font, *font_size);
            tree.fonts.measure(font, &text, size)
        }
        _ => return None,
    })
}

/// Whether a box may stretch this control across its cross axis.
fn fills(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Button(_)
            | NodeKind::Slider(_)
            | NodeKind::Container(_)
            | NodeKind::ColorRect { .. }
            // Labels get the whole row so that their alignment applies to it.
            | NodeKind::Label { .. }
    )
}

impl SceneTree {
    /// Lays out every container (called once per frame before transforms).
    pub(crate) fn update_layout(&mut self) {
        let containers: Vec<NodeId> = self
            .tree_order()
            .into_iter()
            .filter(|&id| matches!(self.node(id).map(|n| &n.kind), Some(NodeKind::Container(_))))
            .collect();
        // Outermost containers first; nested ones are arranged by their parent.
        for id in containers {
            let parent_is_container = self
                .node(id)
                .and_then(|n| n.parent)
                .and_then(|p| self.node(p))
                .is_some_and(|p| matches!(p.kind, NodeKind::Container(_)));
            if !parent_is_container {
                let size = self.measure_container(id);
                self.arrange(id, size);
            }
        }
    }

    /// Bottom-up: the size a container needs for its children.
    fn measure_container(&mut self, id: NodeId) -> Vec2 {
        let children: Vec<NodeId> = self
            .node(id)
            .map(|n| n.children.clone())
            .unwrap_or_default();
        let mut sizes = Vec::new();
        for c in children {
            if matches!(self.node(c).map(|n| &n.kind), Some(NodeKind::Container(_)))
                && self.node(c).is_some_and(|n| n.visible)
            {
                let s = self.measure_container(c);
                if let Some(NodeKind::Container(cc)) = self.node_mut(c).map(|n| &mut n.kind) {
                    cc.size = s;
                }
            }
            if let Some(s) = control_size(self, c) {
                sizes.push(s);
            }
        }
        let Some(NodeKind::Container(c)) = self.node(id).map(|n| &n.kind) else {
            return Vec2::ZERO;
        };
        let gaps = c.separation * sizes.len().saturating_sub(1) as f32;
        let content = match c.kind {
            ContainerKind::VBox => Vec2::new(
                sizes.iter().map(|s| s.x).fold(0.0, f32::max),
                sizes.iter().map(|s| s.y).sum::<f32>() + gaps,
            ),
            ContainerKind::HBox => Vec2::new(
                sizes.iter().map(|s| s.x).sum::<f32>() + gaps,
                sizes.iter().map(|s| s.y).fold(0.0, f32::max),
            ),
            _ => sizes.iter().fold(Vec2::ZERO, |a, s| a.max(*s)),
        };
        let (_, extra) = c.insets();
        (content + extra).max(c.min_size)
    }

    /// Top-down: gives the container its final size and places its children.
    fn arrange(&mut self, id: NodeId, size: Vec2) {
        let Some(NodeKind::Container(c)) = self.node_mut(id).map(|n| &mut n.kind) else {
            return;
        };
        c.size = size;
        let c = (**c).clone();
        let (offset, extra) = c.insets();
        let origin = c.top_left() + offset;
        let inner = (size - extra).max(Vec2::ZERO);
        let children: Vec<NodeId> = self
            .node(id)
            .map(|n| n.children.clone())
            .unwrap_or_default();
        let mut items = Vec::new();
        for ch in children {
            if let Some(s) = control_size(self, ch) {
                items.push((ch, s));
            }
        }
        let gaps = c.separation * items.len().saturating_sub(1) as f32;
        let main_total: f32 = match c.kind {
            ContainerKind::VBox => items.iter().map(|(_, s)| s.y).sum::<f32>() + gaps,
            ContainerKind::HBox => items.iter().map(|(_, s)| s.x).sum::<f32>() + gaps,
            _ => 0.0,
        };
        let free = match c.kind {
            ContainerKind::VBox => inner.y - main_total,
            ContainerKind::HBox => inner.x - main_total,
            _ => 0.0,
        }
        .max(0.0);
        let mut cursor = match c.alignment {
            BoxAlignment::Begin => 0.0,
            BoxAlignment::Center => (free * 0.5).floor(),
            BoxAlignment::End => free,
        };
        for (ch, min) in items {
            let min: Vec2 = min;
            let fill = self.node(ch).is_some_and(|n| fills(&n.kind));
            let (pos, size) = match c.kind {
                ContainerKind::VBox => {
                    let w = if fill { inner.x } else { min.x };
                    let p = Vec2::new(0.0, cursor);
                    cursor += min.y + c.separation;
                    (p, Vec2::new(w, min.y))
                }
                ContainerKind::HBox => {
                    let h = if fill { inner.y } else { min.y };
                    let p = Vec2::new(cursor, 0.0);
                    cursor += min.x + c.separation;
                    (p, Vec2::new(min.x, h))
                }
                ContainerKind::Center => (((inner - min) * 0.5).floor(), min),
                ContainerKind::Margin | ContainerKind::Panel => {
                    (Vec2::ZERO, if fill { inner } else { min })
                }
            };
            self.place(ch, origin + pos, size);
        }
    }

    /// Moves (and for fill-able controls, resizes) a child to `rect`.
    fn place(&mut self, id: NodeId, top_left: Vec2, size: Vec2) {
        let Some(node) = self.node_mut(id) else {
            return;
        };
        let mut pos = top_left;
        let mut nested = false;
        match &mut node.kind {
            NodeKind::Button(b) => b.size = size,
            NodeKind::Slider(s) => s.size = size,
            NodeKind::ColorRect { size: s, .. } => *s = size,
            NodeKind::Container(c) => {
                // Its own pivot shifts its rect; compensate so it lands on `top_left`.
                pos += c.pivot * size;
                nested = true;
            }
            NodeKind::Label { align, .. } => {
                // Labels are positioned by their alignment point.
                pos.x += match align {
                    crate::HAlign::Left => 0.0,
                    crate::HAlign::Center => size.x * 0.5,
                    crate::HAlign::Right => size.x,
                };
            }
            NodeKind::Sprite2D { centered: true, .. } => pos += size * 0.5,
            NodeKind::TouchScreenButton(b) => pos -= b.bounds().0,
            _ => {}
        }
        node.transform.position = pos;
        node.anchor = None;
        if nested {
            self.arrange(id, size);
        }
    }

    // ------------------------------------------------------------------
    // Focus
    // ------------------------------------------------------------------

    /// Gives keyboard/gamepad focus to a button or slider (Godot's `grab_focus`).
    pub fn grab_focus(&mut self, id: NodeId) {
        if self.is_focusable(id) {
            self.focused = Some(id);
        }
    }

    pub fn release_focus(&mut self) {
        self.focused = None;
    }

    /// The control that has focus, if any.
    pub fn focused(&self) -> Option<NodeId> {
        self.focused
    }

    pub(crate) fn is_focusable(&self, id: NodeId) -> bool {
        let Some(n) = self.node(id) else {
            return false;
        };
        let enabled = match &n.kind {
            NodeKind::Button(b) => !b.disabled,
            NodeKind::Slider(s) => s.editable,
            _ => false,
        };
        enabled && self.is_visible_in_tree(id)
    }

    /// Screen-ish rectangle (min, max) of a focusable control, for navigation.
    fn control_rect(&self, id: NodeId) -> Option<(Vec2, Vec2)> {
        let size = match &self.node(id)?.kind {
            NodeKind::Button(b) => b.size,
            NodeKind::Slider(s) => s.size,
            _ => return None,
        };
        let g = self.global_transform(id);
        let a = g.transform_point2(Vec2::ZERO);
        let b = g.transform_point2(size);
        Some((a.min(b), a.max(b)))
    }

    /// Moves focus to the nearest focusable control in `dir`, like Godot does
    /// when no focus neighbor is set.
    pub fn move_focus(&mut self, dir: Vec2) -> bool {
        let Some(from) = self.focused else {
            return false;
        };
        let Some((fa, fb)) = self.control_rect(from) else {
            return false;
        };
        let center = (fa + fb) * 0.5;
        let screen = self.is_in_canvas_layer(from);
        let mut best: Option<(f32, NodeId)> = None;
        for id in self.tree_order() {
            if id == from || !self.is_focusable(id) || self.is_in_canvas_layer(id) != screen {
                continue;
            }
            let Some((a, b)) = self.control_rect(id) else {
                continue;
            };
            let c = (a + b) * 0.5;
            let d = c - center;
            let along = d.dot(dir);
            if along <= 1.0 {
                continue;
            }
            // Prefer controls straight ahead over ones off to the side.
            let side = (d - dir * along).length();
            let score = along + side * 2.0;
            if best.is_none_or(|(s, _)| score < s) {
                best = Some((score, id));
            }
        }
        match best {
            Some((_, id)) => {
                self.focused = Some(id);
                true
            }
            None => false,
        }
    }

    /// Focus navigation, accept and slider keys (once per frame).
    pub(crate) fn update_focus(&mut self) {
        let Some(id) = self.focused else {
            return;
        };
        if !self.is_focusable(id) {
            self.focused = None;
            return;
        }
        let pressed =
            |tree: &Self, a: &str| tree.input.has_action(a) && tree.input.is_action_just_pressed(a);
        let is_slider = matches!(self.node(id).map(|n| &n.kind), Some(NodeKind::Slider(_)));
        let (left, right) = (pressed(self, "ui_left"), pressed(self, "ui_right"));
        if is_slider && (left || right) {
            if let Some(NodeKind::Slider(s)) = self.node(id).map(|n| &n.kind) {
                let step = if s.step > 0.0 {
                    s.step
                } else {
                    (s.max_value - s.min_value) / 20.0
                };
                let v = s.value + if right { step } else { -step };
                self.set_slider_value(id, v);
            }
            return;
        }
        let dir = if pressed(self, "ui_down") {
            Vec2::Y
        } else if pressed(self, "ui_up") {
            Vec2::NEG_Y
        } else if left {
            Vec2::NEG_X
        } else if right {
            Vec2::X
        } else {
            Vec2::ZERO
        };
        if dir != Vec2::ZERO {
            self.move_focus(dir);
            return;
        }
        if pressed(self, "ui_accept")
            && matches!(self.node(id).map(|n| &n.kind), Some(NodeKind::Button(_)))
        {
            self.emit_signal(id, "pressed", []);
        }
    }

    // ------------------------------------------------------------------
    // Sliders
    // ------------------------------------------------------------------

    /// The value of a slider.
    pub fn slider_value(&self, id: NodeId) -> Option<f64> {
        match &self.node(id)?.kind {
            NodeKind::Slider(s) => Some(s.value),
            _ => None,
        }
    }

    /// Sets a slider's value (snapped and clamped); emits `value_changed` if it changed.
    pub fn set_slider_value(&mut self, id: NodeId, value: f64) {
        let Some(NodeKind::Slider(s)) = self.node_mut(id).map(|n| &mut n.kind) else {
            return;
        };
        let v = s.snap(value);
        if (v - s.value).abs() > f64::EPSILON {
            s.value = v;
            self.emit_signal(id, "value_changed", [Variant::Float(v)]);
        }
    }

    /// Mouse (and touch, through mouse emulation) dragging of sliders.
    pub(crate) fn update_sliders(&mut self) {
        use crate::MouseButton;
        let screen = self.input.mouse_position();
        let world = self.screen_to_world(screen);
        let down = self.input.is_mouse_button_just_pressed(MouseButton::Left);
        let held = self.input.is_mouse_button_pressed(MouseButton::Left);
        for id in self.tree_order() {
            let Some(NodeKind::Slider(s)) = self.node(id).map(|n| &n.kind) else {
                continue;
            };
            let (size, editable, dragging) = (s.size, s.editable, s.dragging);
            let active = editable && self.is_visible_in_tree(id);
            let mouse = if self.is_in_canvas_layer(id) {
                screen
            } else {
                world
            };
            let local = self.global_transform(id).inverse().transform_point2(mouse);
            let inside = local.x >= 0.0 && local.y >= 0.0 && local.x <= size.x && local.y <= size.y;
            if active && down && inside {
                if let Some(NodeKind::Slider(s)) = self.node_mut(id).map(|n| &mut n.kind) {
                    s.dragging = true;
                }
                self.focused = Some(id);
                self.emit_signal(id, "drag_started", []);
            }
            let now_dragging = matches!(
                self.node(id).map(|n| &n.kind),
                Some(NodeKind::Slider(s)) if s.dragging
            );
            if now_dragging && active && held {
                if let Some(NodeKind::Slider(s)) = self.node(id).map(|n| &n.kind) {
                    let t = (local.x / size.x.max(1.0)).clamp(0.0, 1.0) as f64;
                    let v = s.min_value + t * (s.max_value - s.min_value);
                    self.set_slider_value(id, v);
                }
            } else if dragging || now_dragging {
                if let Some(NodeKind::Slider(s)) = self.node_mut(id).map(|n| &mut n.kind) {
                    s.dragging = false;
                }
                self.emit_signal(id, "drag_ended", []);
            }
        }
    }
}

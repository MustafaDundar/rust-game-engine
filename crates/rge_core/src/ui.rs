//! UI layout and widgets: containers (like Godot's `VBoxContainer`,
//! `HBoxContainer`, `MarginContainer`, `CenterContainer`, `PanelContainer`,
//! `ScrollContainer` and `TabContainer`), `HSlider`, and keyboard/gamepad focus.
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

use crate::lists::Tag;
use crate::{Color, Key, NodeId, NodeKind, SceneTree, Variant};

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
    /// Shows part of a bigger child and scrolls it (Godot's `ScrollContainer`):
    /// mouse wheel, dragging (touch or mouse) and scroll bars. It clips what
    /// is outside.
    Scroll,
    /// Shows one child at a time, picked from a row of tabs titled with the
    /// children's names (Godot's `TabContainer`). Emits `tab_selected(tab)`,
    /// `tab_changed(tab)`, `tab_clicked(tab)` and `tab_hovered(tab)`.
    Tabs,
}

/// When a [`ContainerKind::Scroll`] container scrolls and shows a bar along
/// an axis (Godot's `ScrollMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum ScrollMode {
    /// No scrolling: the content is fitted to this axis.
    Disabled,
    /// Scrolls, with a bar only when the content does not fit (Godot's default).
    #[default]
    Auto,
    ShowAlways,
    /// Scrolls without a bar.
    ShowNever,
}

/// Thickness of a scroll container's bars.
pub(crate) const SCROLL_BAR: f32 = 8.0;
/// A press must move this far before it scrolls instead of clicking.
const DRAG_THRESHOLD: f32 = 8.0;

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
    // ScrollContainer
    pub horizontal_scroll_mode: ScrollMode,
    pub vertical_scroll_mode: ScrollMode,
    /// Touch-drag distance before scrolling starts (at least 8 px here, so
    /// taps still press buttons).
    pub scroll_deadzone: f32,
    /// Scroll to keep the focused control in view.
    pub follow_focus: bool,
    pub(crate) scroll: Vec2,
    pub(crate) content: Vec2,
    pub(crate) drag: Option<ScrollDrag>,
    pub(crate) fling: Vec2,
    // TabContainer
    pub(crate) current_tab: i32,
    /// Show the row of tabs (Godot's `tabs_visible`).
    pub tabs_visible: bool,
    pub tab_font: crate::FontId,
    pub tab_font_size: f32,
    /// Titles that replace a page's node name (Godot's `set_tab_title`).
    pub tab_titles: std::collections::BTreeMap<usize, String>,
    pub tab_color: Color,
    pub tab_hover_color: Color,
    pub tab_selected_color: Color,
    /// Title colors of the other tabs and of the current one.
    pub tab_font_color: Color,
    pub tab_font_selected_color: Color,
    /// Corners, border and shadow of the background (its fill comes from the
    /// color fields). Set by themes ([`crate::StyleBox`]).
    pub stylebox: crate::StyleBox,
    pub(crate) tab_hovered: i32,
    /// Each tab's x offset and width, from the last layout.
    pub(crate) tab_rects: Vec<(f32, f32)>,
}

/// Padding around a tab's title.
const TAB_PAD: f32 = 14.0;

/// A press on a scroll container being followed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScrollDrag {
    start_mouse: Vec2,
    start_scroll: Vec2,
    last_mouse: Vec2,
    /// Moved past the deadzone: now scrolling (emitted `scroll_started`).
    active: bool,
    /// Dragging a bar's grabber (0: horizontal, 1: vertical).
    bar: Option<usize>,
}

impl Container {
    pub fn new(kind: ContainerKind) -> Self {
        Self {
            kind,
            min_size: Vec2::ZERO,
            separation: 4.0,
            alignment: BoxAlignment::Begin,
            margins: if kind == ContainerKind::Tabs {
                [8.0; 4]
            } else {
                [0.0; 4]
            },
            color: matches!(kind, ContainerKind::Panel | ContainerKind::Tabs)
                .then(|| Color::rgba(0.08, 0.1, 0.16, 0.85)),
            pivot: Vec2::ZERO,
            size: Vec2::ZERO,
            horizontal_scroll_mode: ScrollMode::Auto,
            vertical_scroll_mode: ScrollMode::Auto,
            scroll_deadzone: 0.0,
            follow_focus: false,
            scroll: Vec2::ZERO,
            content: Vec2::ZERO,
            drag: None,
            fling: Vec2::ZERO,
            current_tab: -1,
            tabs_visible: true,
            tab_font: crate::FontId::DEFAULT,
            tab_font_size: 18.0,
            tab_titles: std::collections::BTreeMap::new(),
            tab_color: Color::hex(0x2b2f45),
            tab_hover_color: Color::hex(0x3a3f5c),
            tab_selected_color: Color::hex(0x2a9d8f),
            tab_font_color: Color::rgba(1.0, 1.0, 1.0, 0.75),
            tab_font_selected_color: Color::WHITE,
            tab_hovered: -1,
            tab_rects: Vec::new(),
            stylebox: crate::StyleBox::default(),
        }
    }

    /// The shown page of a `Tabs` container (-1: none), Godot's `current_tab`.
    pub fn current_tab(&self) -> i32 {
        self.current_tab
    }

    /// Height of the row of tabs (0 when hidden or not a `Tabs` container).
    pub fn tab_bar_height(&self) -> f32 {
        if self.kind == ContainerKind::Tabs && self.tabs_visible {
            (self.tab_font_size + 16.0).round()
        } else {
            0.0
        }
    }

    /// Tab `i`'s rectangle (offset, size) relative to the node.
    pub fn tab_rect(&self, i: usize) -> Option<(Vec2, Vec2)> {
        let &(x, w) = self.tab_rects.get(i)?;
        Some((
            self.top_left() + Vec2::new(x, 0.0),
            Vec2::new(w, self.tab_bar_height()),
        ))
    }

    /// How far it is scrolled (Godot's `scroll_horizontal` / `scroll_vertical`).
    pub fn scroll(&self) -> Vec2 {
        self.scroll
    }

    /// Size of the scrolled content (from the last layout).
    pub fn content_size(&self) -> Vec2 {
        self.content
    }

    /// Which bars show (horizontal, vertical).
    pub(crate) fn bars(&self) -> (bool, bool) {
        let show = |mode: ScrollMode, content: f32, room: f32| match mode {
            ScrollMode::ShowAlways => true,
            ScrollMode::Auto => content > room + 0.5,
            _ => false,
        };
        let v = show(self.vertical_scroll_mode, self.content.y, self.size.y);
        let h = show(
            self.horizontal_scroll_mode,
            self.content.x,
            self.size.x - if v { SCROLL_BAR } else { 0.0 },
        );
        // A horizontal bar can make the vertical one needed.
        let v = v
            || show(
                self.vertical_scroll_mode,
                self.content.y,
                self.size.y - if h { SCROLL_BAR } else { 0.0 },
            );
        (h, v)
    }

    /// The visible part of the content (the size minus the bars).
    pub(crate) fn view_size(&self) -> Vec2 {
        let (h, v) = self.bars();
        self.size
            - Vec2::new(
                if v { SCROLL_BAR } else { 0.0 },
                if h { SCROLL_BAR } else { 0.0 },
            )
    }

    /// Largest scroll per axis.
    pub(crate) fn max_scroll(&self) -> Vec2 {
        let can = |mode: ScrollMode| mode != ScrollMode::Disabled;
        let room = (self.content - self.view_size()).max(Vec2::ZERO);
        Vec2::new(
            if can(self.horizontal_scroll_mode) {
                room.x
            } else {
                0.0
            },
            if can(self.vertical_scroll_mode) {
                room.y
            } else {
                0.0
            },
        )
    }

    /// Track (offset, size) and grabber (offset, size) of a bar, in the
    /// container's space; axis 0 is horizontal.
    pub(crate) fn bar_rects(&self, axis: usize) -> Option<((Vec2, Vec2), (Vec2, Vec2))> {
        let (h, v) = self.bars();
        let view = self.view_size();
        let tl = self.top_left();
        let (track_pos, track_size) = match axis {
            0 if h => (
                tl + Vec2::new(0.0, self.size.y - SCROLL_BAR),
                Vec2::new(view.x, SCROLL_BAR),
            ),
            1 if v => (
                tl + Vec2::new(self.size.x - SCROLL_BAR, 0.0),
                Vec2::new(SCROLL_BAR, view.y),
            ),
            _ => return None,
        };
        let len = track_size[axis];
        let content = self.content[axis].max(1.0);
        let grab = (view[axis] / content * len).max(SCROLL_BAR * 2.0).min(len);
        let max = self.max_scroll()[axis];
        let t = if max > 0.0 {
            self.scroll[axis] / max
        } else {
            0.0
        };
        let mut grab_pos = track_pos;
        grab_pos[axis] += (len - grab) * t;
        let mut grab_size = track_size;
        grab_size[axis] = grab;
        Some(((track_pos, track_size), (grab_pos, grab_size)))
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
            ContainerKind::Margin | ContainerKind::Panel | ContainerKind::Tabs => {
                let [l, t, r, b] = self.margins;
                let bar = self.tab_bar_height();
                (Vec2::new(l, t + bar), Vec2::new(l + r, t + b + bar))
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
        snap_range(self.min_value, self.max_value, self.step, value)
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
        NodeKind::LineEdit(e) => e.size,
        NodeKind::TextEdit(e) => e.size,
        NodeKind::ProgressBar(p) => p.size,
        NodeKind::OptionButton(o) => o.size,
        NodeKind::ItemList(l) => l.min_size(),
        NodeKind::Tree(t) => t.size,
        NodeKind::RichTextLabel(l) => l.min_size(),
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
            | NodeKind::LineEdit(_)
            | NodeKind::TextEdit(_)
            | NodeKind::ProgressBar(_)
            | NodeKind::OptionButton(_)
            | NodeKind::ItemList(_)
            | NodeKind::Tree(_)
            | NodeKind::RichTextLabel(_)
            | NodeKind::Container(_)
            | NodeKind::ColorRect { .. }
            // Labels get the whole row so that their alignment applies to it.
            | NodeKind::Label { .. }
    )
}

/// The kinds that `is_focusable` accepts.
pub(crate) const FOCUSABLE: [Tag; 8] = [
    Tag::Button,
    Tag::Slider,
    Tag::LineEdit,
    Tag::TextEdit,
    Tag::OptionButton,
    Tag::ItemList,
    Tag::Tree,
    Tag::Container,
];

impl SceneTree {
    /// Lays out every container (called once per frame before transforms).
    pub(crate) fn update_layout(&mut self) {
        let containers: Vec<NodeId> = self
            .nodes_of(Tag::Container)
            .iter()
            .copied()
            .filter(|&id| matches!(self.node(id).map(|n| &n.kind), Some(NodeKind::Container(_))))
            .collect();
        for &id in &containers {
            if self.tab_container(id).is_some() {
                self.sync_tab_pages(id);
            }
        }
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
            .map(|n| n.children().to_vec())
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
        if c.kind == ContainerKind::Tabs {
            // The row of tabs needs room for every title.
            let (font, size) = (c.tab_font, c.tab_font_size);
            let titles = self.tab_titles(id);
            let mut rects = Vec::new();
            let mut x = 0.0;
            for t in titles {
                let w = (self.fonts.measure(font, &t, size).x + TAB_PAD * 2.0).round();
                rects.push((x, w));
                x += w + 2.0;
            }
            let Some(NodeKind::Container(c)) = self.node_mut(id).map(|n| &mut n.kind) else {
                return Vec2::ZERO;
            };
            c.tab_rects = rects;
            let (_, extra) = c.insets();
            let mut min = (content + extra).max(c.min_size);
            if c.tabs_visible {
                min.x = min.x.max(x);
            }
            return min;
        }
        if c.kind == ContainerKind::Scroll {
            // Like Godot: a scrolling axis needs no room for the content, a
            // disabled one takes the content's size.
            let content = sizes.iter().fold(Vec2::ZERO, |a, s| a.max(*s));
            let mut min = Vec2::ZERO;
            if c.horizontal_scroll_mode == ScrollMode::Disabled {
                min.x = content.x;
            }
            if c.vertical_scroll_mode == ScrollMode::Disabled {
                min.y = content.y;
            }
            return min.max(c.min_size);
        }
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
            .map(|n| n.children().to_vec())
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
        if c.kind == ContainerKind::Scroll {
            self.arrange_scroll(id, size, items);
            return;
        }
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
                ContainerKind::Margin | ContainerKind::Panel | ContainerKind::Tabs => {
                    (Vec2::ZERO, if fill { inner } else { min })
                }
                ContainerKind::Scroll => unreachable!("arranged above"),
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
            NodeKind::LineEdit(e) => e.size = size,
            NodeKind::TextEdit(e) => e.size = size,
            NodeKind::ProgressBar(p) => p.size = size,
            NodeKind::OptionButton(o) => o.size = size,
            NodeKind::ItemList(l) => {
                l.size = size;
                l.scroll = l.scroll.clamp(0.0, l.max_scroll());
            }
            NodeKind::Tree(t) => t.size = size,
            NodeKind::RichTextLabel(l) => l.size = size,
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
            NodeKind::LineEdit(e) => e.editable,
            // Read-only text can still be scrolled and copied.
            NodeKind::TextEdit(_) => true,
            NodeKind::OptionButton(o) => !o.disabled,
            NodeKind::ItemList(l) => !l.items.is_empty(),
            NodeKind::Tree(t) => t.root().is_some(),
            NodeKind::Container(c) => c.kind == ContainerKind::Tabs && c.tabs_visible,
            _ => false,
        };
        enabled && self.is_visible_in_tree(id) && !self.is_behind_modal(id)
    }

    /// Screen-ish rectangle (min, max) of a focusable control, for navigation.
    fn control_rect(&self, id: NodeId) -> Option<(Vec2, Vec2)> {
        let size = match &self.node(id)?.kind {
            NodeKind::Button(b) => b.size,
            NodeKind::Slider(s) => s.size,
            NodeKind::LineEdit(e) => e.size,
            NodeKind::TextEdit(e) => e.size,
            NodeKind::OptionButton(o) => o.size,
            NodeKind::ItemList(l) => l.size,
            NodeKind::Tree(t) => t.size,
            // The row of tabs.
            NodeKind::Container(c) if c.kind == ContainerKind::Tabs => {
                let g = self.global_transform(id);
                let tl = c.top_left();
                let a = g.transform_point2(tl);
                let b = g.transform_point2(tl + Vec2::new(c.size.x, c.tab_bar_height()));
                return Some((a.min(b), a.max(b)));
            }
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
        for &id in self.nodes_of(FOCUSABLE).iter() {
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
        // A field being edited takes the arrow keys and Enter itself, and so
        // does an option button (opening it, or moving through its list).
        if self.is_editing_text()
            || self.option_button_keys(id)
            || self.item_list_keys(id)
            || self.tree_view_keys(id)
            || self.tab_keys(id)
        {
            return;
        }
        if pressed(self, "ui_accept") && self.line_edit(id).is_some() {
            self.edit_line(id);
            return;
        }
        if pressed(self, "ui_accept") && self.text_edit(id).is_some() {
            self.edit_text(id);
            return;
        }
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
            self.activate_button(id);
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
        let down =
            self.input.is_mouse_button_just_pressed(MouseButton::Left) && !self.press_consumed;
        let held = self.input.is_mouse_button_pressed(MouseButton::Left);
        for &id in self.nodes_of(Tag::Slider).iter() {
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
            let inside = local.x >= 0.0
                && local.y >= 0.0
                && local.x <= size.x
                && local.y <= size.y
                && self.visible_at(id, mouse);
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

// ----------------------------------------------------------------------
// LineEdit
// ----------------------------------------------------------------------

/// What a `LineEdit` shows: visible text, caret x, selection x range.
pub(crate) type LineView = (String, f32, Option<(f32, f32)>);

/// Inner padding of a `LineEdit` (left and right).
pub(crate) const LINE_EDIT_PAD: f32 = 8.0;

/// State of a one-line text field (Godot's `LineEdit`).
///
/// Click it (or focus it and press `ui_accept`) to edit; type, use
/// Backspace/Delete, Left/Right and Home/End; Enter submits and Escape stops
/// editing. While editing, keyboard keys don't trigger input actions.
#[derive(Clone, Debug, PartialEq)]
pub struct LineEdit {
    pub size: Vec2,
    pub(crate) text: String,
    /// Shown dimmed while the text is empty.
    pub placeholder: String,
    /// Most characters accepted; 0 means no limit.
    pub max_length: usize,
    pub editable: bool,
    /// Draw every character as `secret_character` (for passwords).
    pub secret: bool,
    pub secret_character: char,
    /// Keep editing after Enter (Godot's `keep_editing_on_text_submit`).
    pub keep_editing_on_text_submit: bool,
    pub font: crate::FontId,
    pub font_size: f32,
    pub text_color: Color,
    pub placeholder_color: Color,
    pub color: Color,
    pub caret_color: Color,
    /// Behind selected text.
    pub selection_color: Color,
    /// Corners, border and shadow of the background (its fill comes from the
    /// color fields). Set by themes ([`crate::StyleBox`]).
    pub stylebox: crate::StyleBox,

    /// Caret position in characters.
    pub(crate) caret: usize,
    pub(crate) editing: bool,
    /// First visible character when the text is wider than the field.
    pub(crate) scroll: usize,
    /// The other end of the selection (the caret is one end); none or equal
    /// to the caret means nothing is selected.
    pub(crate) anchor: Option<usize>,
    /// The mouse is held down, dragging out a selection.
    pub(crate) selecting: bool,
    /// When and where the last click landed, for double clicks.
    pub(crate) last_click: Option<(f64, Vec2)>,
}

impl LineEdit {
    pub(crate) fn new(size: Vec2) -> Self {
        Self {
            size,
            text: String::new(),
            placeholder: String::new(),
            max_length: 0,
            editable: true,
            secret: false,
            secret_character: '•',
            keep_editing_on_text_submit: false,
            font: crate::FontId::DEFAULT,
            font_size: (size.y * 0.5).clamp(12.0, 40.0),
            text_color: Color::WHITE,
            placeholder_color: Color::rgba(1.0, 1.0, 1.0, 0.4),
            color: Color::hex(0x1d2033),
            caret_color: Color::hex(0xe9f5f3),
            selection_color: Color::rgba(0.16, 0.62, 0.56, 0.55),
            stylebox: crate::StyleBox::default(),
            caret: 0,
            editing: false,
            scroll: 0,
            anchor: None,
            selecting: false,
            last_click: None,
        }
    }

    /// The selected characters as a range (Godot's `get_selection_from_column`
    /// and `get_selection_to_column`), if any.
    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        (a != self.caret).then(|| (a.min(self.caret), a.max(self.caret)))
    }

    pub fn has_selection(&self) -> bool {
        self.selection().is_some()
    }

    /// The selected text (Godot's `get_selected_text`).
    pub fn selected_text(&self) -> String {
        self.selection()
            .map(|(a, b)| self.text.chars().skip(a).take(b - a).collect())
            .unwrap_or_default()
    }

    /// Selects characters `from..to` (Godot's `select`); the caret goes to `to`.
    pub fn select(&mut self, from: usize, to: usize) {
        let n = self.text.chars().count();
        self.anchor = Some(from.min(n));
        self.caret = to.min(n);
    }

    pub fn select_all(&mut self) {
        let n = self.text.chars().count();
        self.select(0, n);
    }

    pub fn deselect(&mut self) {
        self.anchor = None;
    }

    /// Moves the caret; with `extend` the selection grows to follow it,
    /// otherwise it goes away.
    pub(crate) fn move_caret(&mut self, to: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = to;
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Caret position in characters (Godot's `caret_column`).
    pub fn caret_column(&self) -> usize {
        self.caret
    }

    pub fn is_editing(&self) -> bool {
        self.editing
    }

    /// The text as drawn (secret characters replace it when `secret`).
    pub(crate) fn display(&self) -> Vec<char> {
        if self.secret {
            vec![self.secret_character; self.text.chars().count()]
        } else {
            self.text.chars().collect()
        }
    }

    /// Width of `chars[from..to]` in the field's font.
    fn chars_width(&self, fonts: &mut crate::Fonts, chars: &[char], from: usize, to: usize) -> f32 {
        let s: String = chars[from.min(chars.len())..to.min(chars.len())]
            .iter()
            .collect();
        fonts.measure(self.font, &s, self.font_size).x
    }

    /// The visible characters, the caret's x and the visible part of the
    /// selection (from, to x), all from the inner left edge.
    pub(crate) fn view(&self, fonts: &mut crate::Fonts) -> LineView {
        let chars = self.display();
        let inner = (self.size.x - 2.0 * LINE_EDIT_PAD).max(1.0);
        let mut end = self.scroll;
        while end < chars.len() && self.chars_width(fonts, &chars, self.scroll, end + 1) <= inner {
            end += 1;
        }
        let caret_x = self.chars_width(fonts, &chars, self.scroll, self.caret.max(self.scroll));
        let selection = self.selection().and_then(|(a, b)| {
            let (a, b) = (a.clamp(self.scroll, end), b.clamp(self.scroll, end));
            (a < b).then(|| {
                (
                    self.chars_width(fonts, &chars, self.scroll, a),
                    self.chars_width(fonts, &chars, self.scroll, b),
                )
            })
        });
        (
            chars[self.scroll.min(chars.len())..end].iter().collect(),
            caret_x,
            selection,
        )
    }

    /// Keeps the caret inside the visible part of the field.
    pub(crate) fn scroll_to_caret(&mut self, fonts: &mut crate::Fonts) {
        let chars = self.display();
        let inner = (self.size.x - 2.0 * LINE_EDIT_PAD).max(1.0);
        let mut scroll = self.scroll.min(self.caret);
        while scroll < self.caret && self.chars_width(fonts, &chars, scroll, self.caret) > inner {
            scroll += 1;
        }
        // Show as much text as fits when the text got shorter.
        while scroll > 0 && self.chars_width(fonts, &chars, scroll - 1, chars.len()) <= inner {
            scroll -= 1;
        }
        self.scroll = scroll;
    }

    /// The character boundary closest to `x` (from the inner left edge).
    pub(crate) fn caret_from_x(&self, fonts: &mut crate::Fonts, x: f32) -> usize {
        let chars = self.display();
        let mut best = (f32::MAX, self.scroll);
        for i in self.scroll..=chars.len() {
            let w = self.chars_width(fonts, &chars, self.scroll, i);
            let d = (w - x).abs();
            if d < best.0 {
                best = (d, i);
            }
            if w > x {
                break;
            }
        }
        best.1
    }

    /// The mouse went down on character boundary `caret`: places the caret, or
    /// selects a word on a second click. `at` and `now` tell double clicks,
    /// `extend` is Shift and `was_editing` whether editing had started before.
    pub(crate) fn press(
        &mut self,
        caret: usize,
        at: Vec2,
        now: f64,
        extend: bool,
        was_editing: bool,
    ) {
        // A second click soon after, at the same spot, while editing.
        let double = was_editing
            && self
                .last_click
                .is_some_and(|(t, p)| now - t <= 0.4 && p.distance(at) <= 5.0);
        self.last_click = if double { None } else { Some((now, at)) };
        if double && !self.secret {
            // A double click selects the word under it.
            let chars: Vec<char> = self.text.chars().collect();
            let (a, b) = word_at(&chars, caret);
            self.select(a, b);
        } else {
            self.move_caret(caret, extend && was_editing);
            self.selecting = true;
        }
    }

    /// Applies one typed text or editing key and returns what came of it, in
    /// the order to report it. Shared by the `LineEdit` control and the
    /// in-place editors of other controls (a `Tree`'s cells).
    pub(crate) fn text_event(&mut self, event: crate::TextEvent) -> Vec<LineChange> {
        use crate::TextEvent;
        let mut chars: Vec<char> = self.text.chars().collect();
        let mut changed = false;
        let mut rejected = String::new();
        let mut copy = None;
        match event {
            TextEvent::Text(t) | TextEvent::Paste(t) if self.editable => {
                // Typing or pasting replaces the selection.
                changed |= delete_selection(self, &mut chars);
                let mut insert: Vec<char> = t
                    .chars()
                    .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
                    .filter(|c| !c.is_control())
                    .collect();
                if self.max_length > 0 {
                    let room = self.max_length.saturating_sub(chars.len());
                    if insert.len() > room {
                        rejected = insert.split_off(room).into_iter().collect();
                    }
                }
                if !insert.is_empty() {
                    let at = self.caret.min(chars.len());
                    let n = insert.len();
                    chars.splice(at..at, insert);
                    self.caret = at + n;
                    changed = true;
                }
            }
            TextEvent::Backspace | TextEvent::Delete if self.editable && self.has_selection() => {
                changed = delete_selection(self, &mut chars);
            }
            TextEvent::DeleteWordLeft | TextEvent::DeleteWordRight if self.editable => {
                if !self.has_selection() {
                    let to = if event == TextEvent::DeleteWordLeft {
                        word_left(&chars, self.caret)
                    } else {
                        word_right(&chars, self.caret)
                    };
                    self.anchor = Some(to);
                }
                changed = delete_selection(self, &mut chars);
            }
            TextEvent::Backspace if self.editable && self.caret > 0 => {
                chars.remove(self.caret - 1);
                self.caret -= 1;
                changed = true;
            }
            TextEvent::Delete if self.editable && self.caret < chars.len() => {
                chars.remove(self.caret);
                changed = true;
            }
            // Without Shift, an arrow collapses a selection to its side.
            TextEvent::Left => {
                let to = match self.selection() {
                    Some((a, _)) => a,
                    None => self.caret.saturating_sub(1),
                };
                self.move_caret(to, false);
            }
            TextEvent::Right => {
                let to = match self.selection() {
                    Some((_, b)) => b,
                    None => (self.caret + 1).min(chars.len()),
                };
                self.move_caret(to, false);
            }
            TextEvent::Home | TextEvent::DocumentStart => self.move_caret(0, false),
            TextEvent::End | TextEvent::DocumentEnd => self.move_caret(chars.len(), false),
            TextEvent::WordLeft => self.move_caret(word_left(&chars, self.caret), false),
            TextEvent::WordRight => self.move_caret(word_right(&chars, self.caret), false),
            TextEvent::SelectLeft => self.move_caret(self.caret.saturating_sub(1), true),
            TextEvent::SelectRight => self.move_caret((self.caret + 1).min(chars.len()), true),
            TextEvent::SelectHome | TextEvent::SelectDocumentStart => self.move_caret(0, true),
            TextEvent::SelectEnd | TextEvent::SelectDocumentEnd => {
                self.move_caret(chars.len(), true)
            }
            TextEvent::SelectWordLeft => self.move_caret(word_left(&chars, self.caret), true),
            TextEvent::SelectWordRight => self.move_caret(word_right(&chars, self.caret), true),
            TextEvent::SelectAll => self.select_all(),
            // Passwords are never copied.
            TextEvent::Copy if !self.secret && self.has_selection() => {
                copy = Some(self.selected_text());
            }
            TextEvent::Cut if !self.secret && self.has_selection() => {
                copy = Some(self.selected_text());
                if self.editable {
                    changed = delete_selection(self, &mut chars);
                }
            }
            TextEvent::Enter => return vec![LineChange::Submitted(self.text.clone())],
            TextEvent::Escape => return vec![LineChange::Cancelled],
            _ => {}
        }
        let mut out = Vec::new();
        if changed {
            self.text = chars.into_iter().collect();
            out.push(LineChange::Text(self.text.clone()));
        }
        out.extend(copy.map(LineChange::Copied));
        if !rejected.is_empty() {
            out.push(LineChange::Rejected(rejected));
        }
        out
    }
}

/// What came of a text event (see [`LineEdit::text_event`]).
pub(crate) enum LineChange {
    /// The text is now this.
    Text(String),
    /// Copied or cut: goes to the clipboard.
    Copied(String),
    /// These characters did not fit `max_length`.
    Rejected(String),
    /// Enter.
    Submitted(String),
    /// Escape.
    Cancelled,
}

// ----------------------------------------------------------------------
// ProgressBar
// ----------------------------------------------------------------------

/// Which way a [`ProgressBar`] fills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum FillMode {
    #[default]
    BeginToEnd,
    EndToBegin,
    TopToBottom,
    BottomToTop,
}

/// A bar showing a value between a minimum and a maximum (Godot's `ProgressBar`).
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressBar {
    pub size: Vec2,
    pub min_value: f64,
    pub max_value: f64,
    /// Values snap to multiples of this (Godot's Range default is 0.01).
    pub step: f64,
    pub(crate) value: f64,
    /// Print the percentage in the middle (Godot's default: on).
    pub show_percentage: bool,
    pub fill_mode: FillMode,
    pub color: Color,
    pub fill_color: Color,
    /// Corners, border and shadow of the background (its fill comes from the
    /// color fields). Set by themes ([`crate::StyleBox`]).
    pub stylebox: crate::StyleBox,
    pub font: crate::FontId,
    pub font_size: f32,
    pub text_color: Color,
}

impl ProgressBar {
    pub(crate) fn new(min_value: f64, max_value: f64, value: f64, size: Vec2) -> Self {
        let mut p = Self {
            size,
            min_value,
            max_value,
            step: 0.01,
            value: min_value,
            show_percentage: true,
            fill_mode: FillMode::BeginToEnd,
            color: Color::hex(0x2b2f45),
            fill_color: Color::hex(0x2a9d8f),
            stylebox: crate::StyleBox::default(),
            font: crate::FontId::DEFAULT,
            font_size: (size.y * 0.6).clamp(10.0, 32.0),
            text_color: Color::WHITE,
        };
        p.value = p.snap(value);
        p
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    /// `value` clamped to the range and snapped to `step`.
    pub fn snap(&self, value: f64) -> f64 {
        snap_range(self.min_value, self.max_value, self.step, value)
    }

    /// How full the bar is, 0..1 (Godot's `get_as_ratio`).
    pub fn ratio(&self) -> f32 {
        let span = self.max_value - self.min_value;
        if span.abs() < f64::EPSILON {
            0.0
        } else {
            ((self.value - self.min_value) / span).clamp(0.0, 1.0) as f32
        }
    }

    /// The percentage text, truncated like Godot's (`"42%"`).
    pub fn percentage_text(&self) -> String {
        let span = self.max_value - self.min_value;
        let ratio = if span.abs() < f64::EPSILON {
            0.0
        } else {
            ((self.value - self.min_value) / span).clamp(0.0, 1.0)
        };
        format!("{}%", (ratio * 100.0 + 1e-9).floor() as i64)
    }

    /// The filled part as (offset, size) inside the bar.
    pub(crate) fn fill_rect(&self) -> (Vec2, Vec2) {
        let r = self.ratio();
        let s = self.size;
        match self.fill_mode {
            FillMode::BeginToEnd => (Vec2::ZERO, Vec2::new(s.x * r, s.y)),
            FillMode::EndToBegin => (Vec2::new(s.x * (1.0 - r), 0.0), Vec2::new(s.x * r, s.y)),
            FillMode::TopToBottom => (Vec2::ZERO, Vec2::new(s.x, s.y * r)),
            FillMode::BottomToTop => (Vec2::new(0.0, s.y * (1.0 - r)), Vec2::new(s.x, s.y * r)),
        }
    }
}

/// Range clamping and snapping shared by sliders and progress bars.
pub(crate) fn snap_range(min: f64, max: f64, step: f64, value: f64) -> f64 {
    let (lo, hi) = (min.min(max), max.max(min));
    let mut v = value.clamp(lo, hi);
    if step > 0.0 {
        v = lo + ((v - lo) / step).round() * step;
        // Drop float noise such as 0.30000000000000004.
        v = ((v * 1e9).round() / 1e9).clamp(lo, hi);
    }
    v
}

impl SceneTree {
    // ------------------------------------------------------------------
    // Toggle buttons
    // ------------------------------------------------------------------

    /// Whether a toggle button (or check box) is on.
    pub fn button_pressed(&self, id: NodeId) -> bool {
        matches!(self.node(id).map(|n| &n.kind), Some(NodeKind::Button(b)) if b.button_pressed)
    }

    /// Turns a toggle button on or off like Godot's `set_pressed`: emits
    /// `toggled` if it changed, and turning it on releases the rest of its group.
    pub fn set_button_pressed(&mut self, id: NodeId, on: bool) {
        let Some(NodeKind::Button(b)) = self.node_mut(id).map(|n| &mut n.kind) else {
            return;
        };
        if !b.toggle_mode || b.button_pressed == on {
            return;
        }
        b.button_pressed = on;
        let group = b.button_group.clone();
        if on {
            self.unpress_group(id, group.as_deref());
        }
        self.emit_signal(id, "toggled", [Variant::Bool(on)]);
    }

    /// Releases the other pressed buttons of `group`.
    fn unpress_group(&mut self, except: NodeId, group: Option<&str>) {
        let Some(group) = group else { return };
        for &other in self.nodes_of(Tag::Button).iter() {
            if other == except {
                continue;
            }
            if let Some(NodeKind::Button(b)) = self.node_mut(other).map(|n| &mut n.kind)
                && b.button_group.as_deref() == Some(group)
                && b.button_pressed
            {
                b.button_pressed = false;
                self.emit_signal(other, "toggled", [Variant::Bool(false)]);
            }
        }
    }

    /// The button was clicked or accepted: toggles it if it is a toggle
    /// button, then emits `pressed` (Godot's order: `toggled`, then `pressed`).
    pub(crate) fn activate_button(&mut self, id: NodeId) {
        if let Some(NodeKind::Button(b)) = self.node_mut(id).map(|n| &mut n.kind)
            && b.toggle_mode
        {
            let group = b.button_group.clone();
            // In a group, clicking the pressed button keeps it pressed.
            let on = !b.button_pressed || group.is_some();
            b.button_pressed = on;
            if on {
                self.unpress_group(id, group.as_deref());
            }
            self.emit_signal(id, "toggled", [Variant::Bool(on)]);
        }
        self.emit_signal(id, "pressed", []);
    }

    // ------------------------------------------------------------------
    // Progress bars
    // ------------------------------------------------------------------

    pub fn progress_value(&self, id: NodeId) -> Option<f64> {
        match &self.node(id)?.kind {
            NodeKind::ProgressBar(p) => Some(p.value),
            _ => None,
        }
    }

    /// Sets a progress bar's value (clamped, snapped); emits `value_changed`.
    pub fn set_progress_value(&mut self, id: NodeId, value: f64) {
        let Some(NodeKind::ProgressBar(p)) = self.node_mut(id).map(|n| &mut n.kind) else {
            return;
        };
        let v = p.snap(value);
        if (v - p.value).abs() > f64::EPSILON {
            p.value = v;
            self.emit_signal(id, "value_changed", [Variant::Float(v)]);
        }
    }

    pub fn progress_bar_mut(&mut self, id: NodeId) -> Option<&mut ProgressBar> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::ProgressBar(p) => Some(p),
            _ => None,
        }
    }

    // ------------------------------------------------------------------
    // Line edits
    // ------------------------------------------------------------------

    pub fn line_edit(&self, id: NodeId) -> Option<&LineEdit> {
        match &self.node(id)?.kind {
            NodeKind::LineEdit(e) => Some(e),
            _ => None,
        }
    }

    /// Settings of a `LineEdit` (placeholder, max length, colors…). Use
    /// [`SceneTree::set_line_edit_text`] to change the text.
    pub fn line_edit_mut(&mut self, id: NodeId) -> Option<&mut LineEdit> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::LineEdit(e) => Some(e),
            _ => None,
        }
    }

    /// The text of a `LineEdit`.
    pub fn line_edit_text(&self, id: NodeId) -> Option<&str> {
        self.line_edit(id).map(LineEdit::text)
    }

    /// Replaces a `LineEdit`'s text and puts the caret at the end. Like Godot's
    /// `set_text`, this does not emit `text_changed`.
    pub fn set_line_edit_text(&mut self, id: NodeId, text: &str) {
        if let Some(e) = self.line_edit_mut(id) {
            e.text = if e.max_length > 0 {
                text.chars().take(e.max_length).collect()
            } else {
                text.to_owned()
            };
            e.caret = e.text.chars().count();
            e.anchor = None;
            e.scroll = 0;
        }
    }

    /// Moves the caret (clamped to the text).
    pub fn set_caret_column(&mut self, id: NodeId, column: usize) {
        if let Some(e) = self.line_edit_mut(id) {
            e.caret = column.min(e.text.chars().count());
        }
    }

    /// Starts editing a `LineEdit` (and focuses it), like Godot's `edit()`.
    pub fn edit_line(&mut self, id: NodeId) {
        let Some(e) = self.line_edit(id) else {
            return;
        };
        if !e.editable || e.editing || self.is_behind_modal(id) {
            return;
        }
        let Some(e) = self.line_edit_mut(id) else {
            return;
        };
        e.editing = true;
        self.focused = Some(id);
        self.input.keyboard_captured = true;
        self.emit_signal(id, "editing_toggled", [Variant::Bool(true)]);
    }

    /// Stops editing a `LineEdit`, keeping its focus (Godot's `unedit()`).
    pub fn unedit_line(&mut self, id: NodeId) {
        if let Some(e) = self.line_edit_mut(id)
            && e.editing
        {
            e.editing = false;
            // Godot's `deselect_on_focus_loss_enabled`.
            e.anchor = None;
            e.selecting = false;
            self.emit_signal(id, "editing_toggled", [Variant::Bool(false)]);
        }
    }

    /// True while a `LineEdit`, a `TextEdit` or a `Tree` cell is being edited:
    /// keys don't trigger actions. See also
    /// [`SceneTree::wants_virtual_keyboard`].
    pub fn is_editing_text(&self) -> bool {
        let line_or_cell = self.focused.is_some_and(|id| {
            self.line_edit(id).is_some_and(|e| e.editing)
                || self.tree_view(id).is_some_and(|t| t.editor().is_some())
        });
        line_or_cell || self.is_editing_text_edit()
    }

    /// What the field (or the editor of a `Tree` cell) shows (see
    /// [`LineEdit::view`]).
    pub(crate) fn line_edit_view(&mut self, id: NodeId) -> Option<LineView> {
        let e = self
            .line_edit(id)
            .or_else(|| self.tree_view(id).and_then(|t| t.editor()))?
            .clone();
        Some(e.view(&mut self.fonts))
    }

    /// The character boundary closest to `x` (from the inner left edge).
    fn caret_from_x(&mut self, id: NodeId, x: f32) -> usize {
        match self.line_edit(id).cloned() {
            Some(e) => e.caret_from_x(&mut self.fonts, x),
            None => 0,
        }
    }

    /// Clicks and typing for line edits (once per frame, before focus handling).
    pub(crate) fn update_line_edits(&mut self) {
        use crate::{MouseButton, TextEvent};
        // Keys stay captured for the frame editing ends in, so the Enter that
        // submits does not also trigger `ui_accept`.
        self.input.keyboard_captured = self.is_editing_text();
        let down =
            self.input.is_mouse_button_just_pressed(MouseButton::Left) && !self.press_consumed;
        let held = self.input.is_mouse_button_pressed(MouseButton::Left);
        let shift =
            self.input.is_key_pressed(Key::LeftShift) || self.input.is_key_pressed(Key::RightShift);
        let screen = self.input.mouse_position();
        let world = self.screen_to_world(screen);
        if down {
            let mut clicked = None;
            for &id in self.nodes_of(Tag::LineEdit).iter() {
                let Some(e) = self.line_edit(id) else {
                    continue;
                };
                let size = e.size;
                if !self.is_visible_in_tree(id) {
                    continue;
                }
                let mouse = if self.is_in_canvas_layer(id) {
                    screen
                } else {
                    world
                };
                let local = self.global_transform(id).inverse().transform_point2(mouse);
                if local.cmpge(Vec2::ZERO).all()
                    && local.cmple(size).all()
                    && self.visible_at(id, mouse)
                {
                    clicked = Some((id, local.x - LINE_EDIT_PAD, mouse));
                }
            }
            // Clicking anywhere else stops editing (and hides a soft keyboard).
            if let Some(editing) = self.focused.filter(|_| self.is_editing_text())
                && clicked.is_none_or(|(id, _, _)| id != editing)
            {
                self.unedit_line(editing);
            }
            if let Some((id, x, at)) = clicked {
                let was_editing = self.focused == Some(id) && self.is_editing_text();
                self.focused = Some(id);
                let caret = self.caret_from_x(id, x);
                let now = self.time();
                let e = self.line_edit_mut(id).expect("clicked");
                e.press(caret, at, now, shift, was_editing);
                self.edit_line(id);
            }
        }
        // Dragging extends the selection.
        if let Some(id) = self.focused.filter(|_| self.is_editing_text())
            && self.line_edit(id).is_some_and(|e| e.selecting)
        {
            if held {
                let local = self.local_mouse(id, screen, world);
                let caret = self.caret_from_x(id, local.x - LINE_EDIT_PAD);
                let e = self.line_edit_mut(id).expect("checked");
                if caret != e.caret {
                    e.move_caret(caret, true);
                }
            } else if let Some(e) = self.line_edit_mut(id) {
                e.selecting = false;
            }
        }

        let Some(id) = self.focused.filter(|_| self.is_editing_text()) else {
            return;
        };
        let events: Vec<TextEvent> = self.input.text_events().to_vec();
        'events: for event in events {
            let Some(e) = self.line_edit_mut(id) else {
                return;
            };
            let keep = e.keep_editing_on_text_submit;
            for change in e.text_event(event) {
                match change {
                    LineChange::Text(t) => {
                        self.emit_signal(id, "text_changed", [Variant::from(t)]);
                    }
                    LineChange::Copied(t) => self.clipboard_set(&t),
                    LineChange::Rejected(t) => {
                        self.emit_signal(id, "text_change_rejected", [Variant::from(t)]);
                    }
                    LineChange::Submitted(t) => {
                        self.emit_signal(id, "text_submitted", [Variant::from(t)]);
                        if !keep {
                            self.unedit_line(id);
                            break 'events;
                        }
                    }
                    LineChange::Cancelled => {
                        self.unedit_line(id);
                        break 'events;
                    }
                }
            }
        }
        if let Some(mut e) = self.line_edit(id).cloned() {
            e.scroll_to_caret(&mut self.fonts);
            let scroll = e.scroll;
            self.line_edit_mut(id).expect("checked").scroll = scroll;
        }
        self.input.keyboard_captured |= self.is_editing_text();
    }
}

// ----------------------------------------------------------------------
// ScrollContainer
// ----------------------------------------------------------------------

impl SceneTree {
    /// Places a scroll container's children at its scroll offset.
    fn arrange_scroll(&mut self, id: NodeId, size: Vec2, items: Vec<(NodeId, Vec2)>) {
        let content = items.iter().fold(Vec2::ZERO, |a, (_, s)| a.max(*s));
        let Some(NodeKind::Container(c)) = self.node_mut(id).map(|n| &mut n.kind) else {
            return;
        };
        c.size = size;
        c.content = content;
        let view = c.view_size();
        // Content smaller than the view is stretched to it (Godot's SIZE_FILL);
        // a disabled axis always fits the view.
        let mut child = content.max(view);
        if c.horizontal_scroll_mode == ScrollMode::Disabled {
            child.x = view.x;
        }
        if c.vertical_scroll_mode == ScrollMode::Disabled {
            child.y = view.y;
        }
        c.content = child;
        c.scroll = c.scroll.clamp(Vec2::ZERO, c.max_scroll());
        let origin = c.top_left() - c.scroll.round();
        for (ch, min) in items {
            let fill = self.node(ch).is_some_and(|n| fills(&n.kind));
            self.place(ch, origin, if fill { child } else { min });
        }
    }

    /// A scroll container's state.
    pub fn scroll_container(&self, id: NodeId) -> Option<&Container> {
        match &self.node(id)?.kind {
            NodeKind::Container(c) if c.kind == ContainerKind::Scroll => Some(c),
            _ => None,
        }
    }

    pub fn scroll_container_mut(&mut self, id: NodeId) -> Option<&mut Container> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::Container(c) if c.kind == ContainerKind::Scroll => Some(c),
            _ => None,
        }
    }

    /// Scrolls a scroll container to `offset` (clamped on the next layout),
    /// like setting Godot's `scroll_horizontal` / `scroll_vertical`.
    pub fn set_scroll(&mut self, id: NodeId, offset: Vec2) {
        if let Some(c) = self.scroll_container_mut(id) {
            c.scroll = offset.max(Vec2::ZERO);
            c.fling = Vec2::ZERO;
        }
    }

    /// `mouse` (in the node's space: screen or world) relative to node `id`.
    fn local_mouse(&self, id: NodeId, screen: Vec2, world: Vec2) -> Vec2 {
        let mouse = if self.is_in_canvas_layer(id) {
            screen
        } else {
            world
        };
        self.global_transform(id).inverse().transform_point2(mouse)
    }

    /// False if a scroll container above `id` hides the point `mouse`
    /// (given in the space `id` is drawn in), so clicks on scrolled-away
    /// controls do nothing. Nor do clicks behind a modal branch.
    pub(crate) fn visible_at(&self, id: NodeId, mouse: Vec2) -> bool {
        if self.is_behind_modal(id) {
            return false;
        }
        let mut cur = self.node(id).and_then(|n| n.parent);
        while let Some(p) = cur {
            let Some(n) = self.node(p) else { break };
            if let NodeKind::Container(c) = &n.kind
                && c.kind == ContainerKind::Scroll
            {
                let local = self.global_transform(p).inverse().transform_point2(mouse);
                let tl = c.top_left();
                if !(local.cmpge(tl).all() && local.cmple(tl + c.view_size()).all()) {
                    return false;
                }
            }
            cur = n.parent;
        }
        true
    }

    /// The topmost control above `id` that takes the mouse at `screen` (or at
    /// `world`, outside of canvas layers). As in Godot, layers and the tree
    /// order count, `z_index` does not.
    pub(crate) fn control_above(&self, id: NodeId, screen: Vec2, world: Vec2) -> Option<NodeId> {
        let layer = |id: NodeId| {
            let mut cur = Some(id);
            while let Some(n) = cur.and_then(|c| self.node(c)) {
                if let NodeKind::CanvasLayer { layer, .. } = n.kind {
                    return layer;
                }
                cur = n.parent;
            }
            0
        };
        let own = layer(id);
        let mut found: Option<(i32, NodeId)> = None;
        for &n in self.nodes_of(FOCUSABLE).iter() {
            if n == id {
                continue;
            }
            let after = self.order.key(n.index) > self.order.key(id.index);
            let (at, size) = match self.node(n).map(|x| &x.kind) {
                Some(NodeKind::Button(b)) => (Vec2::ZERO, b.size),
                Some(NodeKind::Slider(s)) => (Vec2::ZERO, s.size),
                Some(NodeKind::LineEdit(e)) => (Vec2::ZERO, e.size),
                Some(NodeKind::TextEdit(e)) => (Vec2::ZERO, e.size),
                Some(NodeKind::OptionButton(o)) => (Vec2::ZERO, o.size),
                Some(NodeKind::ItemList(l)) => (Vec2::ZERO, l.size),
                Some(NodeKind::Tree(t)) => (Vec2::ZERO, t.size),
                Some(NodeKind::Container(c)) if c.kind == ContainerKind::Panel => {
                    (c.top_left(), c.size)
                }
                _ => continue,
            };
            let l = layer(n);
            if l < own || (l == own && !after) || found.is_some_and(|(top, _)| l < top) {
                continue;
            }
            let mouse = if self.is_in_canvas_layer(n) {
                screen
            } else {
                world
            };
            let local = self.global_transform(n).inverse().transform_point2(mouse) - at;
            if local.cmpge(Vec2::ZERO).all()
                && local.cmple(size).all()
                && self.is_visible_in_tree(n)
                && self.visible_at(n, mouse)
            {
                found = Some((l, n));
            }
        }
        found.map(|(_, n)| n)
    }

    /// Wheel, drag, fling, scroll bars and follow-focus for scroll containers
    /// (once per frame, before buttons so a drag never clicks one).
    pub(crate) fn update_scroll_containers(&mut self, delta: f32) {
        use crate::MouseButton;
        let ids: Vec<NodeId> = self
            .nodes_of(Tag::Container)
            .iter()
            .copied()
            .filter(|&id| self.scroll_container(id).is_some() && self.is_visible_in_tree(id))
            .collect();
        let screen = self.input.mouse_position();
        let world = self.screen_to_world(screen);
        let down =
            self.input.is_mouse_button_just_pressed(MouseButton::Left) && !self.press_consumed;
        let held = self.input.is_mouse_button_pressed(MouseButton::Left);
        if down {
            self.scroll_dragging = false;
        }
        let inside = |c: &Container, local: Vec2| {
            let tl = c.top_left();
            local.cmpge(tl).all() && local.cmple(tl + c.size()).all()
        };

        // Wheel: the innermost container under the mouse that can scroll.
        let (wheel, pixels) = (self.input.wheel_delta(), self.input.wheel_pixel_delta());
        if (wheel != Vec2::ZERO || pixels != Vec2::ZERO) && !self.wheel_consumed {
            for &id in ids.iter().rev() {
                let local = self.local_mouse(id, screen, world);
                let mouse = if self.is_in_canvas_layer(id) {
                    screen
                } else {
                    world
                };
                let Some(c) = self.scroll_container(id) else {
                    continue;
                };
                if !inside(c, local) || !self.visible_at(id, mouse) {
                    continue;
                }
                let max = c.max_scroll();
                // A notch moves an eighth of the view (Godot's PAGE_DIVISOR);
                // positive deltas reveal content above / to the left.
                let mut d = -(wheel * c.view_size() / 8.0) - pixels;
                if max.y <= 0.0 && max.x > 0.0 && d.x == 0.0 {
                    d = Vec2::new(d.y, 0.0);
                }
                let before = c.scroll;
                let c = self.scroll_container_mut(id).expect("checked");
                c.scroll = (c.scroll + d).clamp(Vec2::ZERO, max);
                c.fling = Vec2::ZERO;
                if c.scroll != before {
                    break;
                }
            }
        }

        // A press starts following a drag in the innermost container under it
        // (unless it lands on a slider or text field, which drag themselves).
        if down {
            for &id in ids.iter().rev() {
                let local = self.local_mouse(id, screen, world);
                let mouse = if self.is_in_canvas_layer(id) {
                    screen
                } else {
                    world
                };
                let Some(c) = self.scroll_container(id) else {
                    continue;
                };
                if !inside(c, local)
                    || !self.visible_at(id, mouse)
                    || self.drag_control_under(id, mouse)
                {
                    continue;
                }
                let mut bar = None;
                let mut start_scroll = c.scroll;
                for axis in 0..2 {
                    if let Some(((tp, ts), (gp, gs))) = c.bar_rects(axis)
                        && local.cmpge(tp).all()
                        && local.cmple(tp + ts).all()
                    {
                        bar = Some(axis);
                        let on_grabber = local.cmpge(gp).all() && local.cmple(gp + gs).all();
                        if !on_grabber {
                            // Clicking the track centers the grabber there.
                            let free = (ts[axis] - gs[axis]).max(1.0);
                            let t =
                                ((local[axis] - tp[axis] - gs[axis] * 0.5) / free).clamp(0.0, 1.0);
                            start_scroll[axis] = t * c.max_scroll()[axis];
                        }
                    }
                }
                let c = self.scroll_container_mut(id).expect("checked");
                c.scroll = start_scroll;
                c.fling = Vec2::ZERO;
                c.drag = Some(ScrollDrag {
                    start_mouse: local,
                    start_scroll,
                    last_mouse: local,
                    active: bar.is_some(),
                    bar,
                });
                break;
            }
        }

        for &id in &ids {
            let local = self.local_mouse(id, screen, world);
            let Some(c) = self.scroll_container(id) else {
                continue;
            };
            let (max, deadzone) = (c.max_scroll(), c.scroll_deadzone.max(DRAG_THRESHOLD));
            let bar_track = |axis: usize| {
                c.bar_rects(axis)
                    .map(|((_, ts), (_, gs))| (ts[axis] - gs[axis]).max(1.0))
            };
            let tracks = [bar_track(0), bar_track(1)];
            let mut signal = None;
            let c = self.scroll_container_mut(id).expect("checked");
            if let Some(mut drag) = c.drag {
                if held {
                    let d = local - drag.start_mouse;
                    if let Some(axis) = drag.bar {
                        let track = tracks[axis].unwrap_or(1.0);
                        c.scroll[axis] = drag.start_scroll[axis] + d[axis] / track * max[axis];
                    } else {
                        if !drag.active && d.length() > deadzone {
                            drag.active = true;
                            signal = Some("scroll_started");
                        }
                        if drag.active {
                            let mut s = drag.start_scroll - d;
                            if max.x <= 0.0 {
                                s.x = c.scroll.x;
                            }
                            if max.y <= 0.0 {
                                s.y = c.scroll.y;
                            }
                            if delta > 0.0 {
                                c.fling = (drag.last_mouse - local) / delta;
                            }
                            c.scroll = s;
                        }
                    }
                    drag.last_mouse = local;
                    c.drag = Some(drag);
                } else {
                    c.drag = None;
                    if drag.bar.is_some() {
                        c.fling = Vec2::ZERO;
                    }
                    if drag.active && drag.bar.is_none() {
                        signal = Some("scroll_ended");
                    } else {
                        c.fling = Vec2::ZERO;
                    }
                }
                if drag.active {
                    self.scroll_dragging = true;
                }
            } else if c.fling.length() > 5.0 {
                // Flicked: keep gliding and slow down.
                c.scroll += c.fling * delta;
                c.fling *= (1.0 - 4.0 * delta).max(0.0);
            } else {
                c.fling = Vec2::ZERO;
            }
            let c = self.scroll_container_mut(id).expect("checked");
            let clamped = c.scroll.clamp(Vec2::ZERO, max);
            if clamped != c.scroll {
                c.fling = Vec2::ZERO;
            }
            c.scroll = clamped;
            if let Some(s) = signal {
                self.emit_signal(id, s, []);
            }
        }

        // Follow focus: keep the focused control inside the view.
        if let Some(focused) = self.focused
            && let Some((a, b)) = self.control_rect_global(focused)
        {
            for &id in &ids {
                let Some(c) = self.scroll_container(id) else {
                    continue;
                };
                if !c.follow_focus || !self.is_ancestor(id, focused) {
                    continue;
                }
                let inv = self.global_transform(id).inverse();
                let (la, lb) = (inv.transform_point2(a), inv.transform_point2(b));
                let (lo, hi) = (la.min(lb), la.max(lb));
                let (tl, view, max) = (c.top_left(), c.view_size(), c.max_scroll());
                let mut s = c.scroll;
                for axis in 0..2 {
                    if lo[axis] < tl[axis] {
                        s[axis] -= tl[axis] - lo[axis];
                    } else if hi[axis] > tl[axis] + view[axis] {
                        s[axis] += (hi[axis] - (tl[axis] + view[axis])).min(lo[axis] - tl[axis]);
                    }
                }
                let c = self.scroll_container_mut(id).expect("checked");
                c.scroll = s.clamp(Vec2::ZERO, max);
            }
        }
    }

    /// Whether a slider or text field inside container `id` is under `mouse`.
    fn drag_control_under(&self, id: NodeId, mouse: Vec2) -> bool {
        let kinds = [Tag::Slider, Tag::LineEdit, Tag::TextEdit];
        self.nodes_of(kinds).iter().any(|&n| {
            if !self.is_ancestor(id, n) {
                return false;
            }
            let size = match self.node(n).map(|x| &x.kind) {
                Some(NodeKind::Slider(s)) => s.size,
                Some(NodeKind::LineEdit(e)) => e.size,
                Some(NodeKind::TextEdit(e)) => e.size,
                _ => return false,
            };
            let local = self.global_transform(n).inverse().transform_point2(mouse);
            local.cmpge(Vec2::ZERO).all() && local.cmple(size).all()
        })
    }

    /// True if `ancestor` is above `id` in the tree.
    pub(crate) fn is_ancestor(&self, ancestor: NodeId, id: NodeId) -> bool {
        let mut cur = self.node(id).and_then(|n| n.parent);
        while let Some(p) = cur {
            if p == ancestor {
                return true;
            }
            cur = self.node(p).and_then(|n| n.parent);
        }
        false
    }

    /// A control's rectangle in its drawing space (for focus following).
    fn control_rect_global(&self, id: NodeId) -> Option<(Vec2, Vec2)> {
        self.control_rect(id)
    }
}

// ----------------------------------------------------------------------
// OptionButton
// ----------------------------------------------------------------------

/// A button showing the selected item of a list, which pops up when pressed
/// (Godot's `OptionButton`). Emits `item_selected(index)` and, while moving
/// through the list with keys, `item_focused(index)`.
#[derive(Clone, Debug, PartialEq)]
pub struct OptionButton {
    pub size: Vec2,
    pub items: Vec<String>,
    pub(crate) selected: i32,
    pub disabled: bool,
    /// Picking the selected item again emits `item_selected` again.
    pub allow_reselect: bool,
    pub font: crate::FontId,
    pub font_size: f32,
    pub text_color: Color,
    pub color: Color,
    pub hover_color: Color,
    pub popup_color: Color,
    pub highlight_color: Color,
    /// Corners, border and shadow of the background (its fill comes from the
    /// color fields). Set by themes ([`crate::StyleBox`]).
    pub stylebox: crate::StyleBox,
    pub(crate) open: bool,
    /// The list is above the button, where it has more room.
    pub(crate) above: bool,
    pub(crate) highlighted: i32,
    pub(crate) hovered: bool,
}

impl OptionButton {
    pub(crate) fn new(items: Vec<String>, size: Vec2) -> Self {
        Self {
            size,
            selected: if items.is_empty() { -1 } else { 0 },
            items,
            disabled: false,
            allow_reselect: false,
            font: crate::FontId::DEFAULT,
            font_size: (size.y * 0.45).clamp(12.0, 40.0),
            text_color: Color::WHITE,
            color: Color::hex(0x3a3f5c),
            hover_color: Color::hex(0x4b5178),
            popup_color: Color::hex(0x23263a),
            highlight_color: Color::hex(0x2a9d8f),
            stylebox: crate::StyleBox::default(),
            open: false,
            above: false,
            highlighted: -1,
            hovered: false,
        }
    }

    /// Index of the selected item, or -1 (Godot's `selected`).
    pub fn selected(&self) -> i32 {
        self.selected
    }

    pub fn selected_text(&self) -> Option<&str> {
        usize::try_from(self.selected)
            .ok()
            .and_then(|i| self.items.get(i))
            .map(String::as_str)
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The popup's item rectangles, (offset, size) relative to the button.
    pub(crate) fn item_rects(&self) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
        let h = self.size.y;
        let top = self.popup_rect().0.y + 2.0;
        (0..self.items.len()).map(move |i| {
            (
                Vec2::new(0.0, top + h * i as f32),
                Vec2::new(self.size.x, h),
            )
        })
    }

    /// The popup, (offset, size) relative to the button.
    pub(crate) fn popup_rect(&self) -> (Vec2, Vec2) {
        let height = self.size.y * self.items.len() as f32 + 4.0;
        let top = if self.above { -height } else { self.size.y };
        (Vec2::new(0.0, top), Vec2::new(self.size.x, height))
    }
}

impl SceneTree {
    pub fn option_button(&self, id: NodeId) -> Option<&OptionButton> {
        match &self.node(id)?.kind {
            NodeKind::OptionButton(o) => Some(o),
            _ => None,
        }
    }

    /// Items and settings of an `OptionButton` (use `select_option` to select).
    pub fn option_button_mut(&mut self, id: NodeId) -> Option<&mut OptionButton> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::OptionButton(o) => Some(o),
            _ => None,
        }
    }

    /// Selects an item without emitting `item_selected` (Godot's `select`).
    pub fn select_option(&mut self, id: NodeId, index: i32) {
        if let Some(o) = self.option_button_mut(id) {
            o.selected = if (0..o.items.len() as i32).contains(&index) {
                index
            } else {
                -1
            };
        }
    }

    fn pick_option(&mut self, id: NodeId, index: i32) {
        let Some(o) = self.option_button_mut(id) else {
            return;
        };
        o.open = false;
        if index < 0 || index as usize >= o.items.len() {
            return;
        }
        let changed = o.selected != index;
        o.selected = index;
        if changed || o.allow_reselect {
            self.emit_signal(id, "item_selected", [Variant::Int(index as i64)]);
        }
    }

    /// Opens the list below the button, or above it if only there is room.
    fn open_options(&mut self, id: NodeId, highlighted: i32) {
        // A height of the screen in the button's own space.
        let local = |tree: &Self, y: f32| {
            let screen = Vec2::new(0.0, y);
            tree.local_mouse(id, screen, tree.screen_to_world(screen)).y
        };
        let above = -local(self, 0.0);
        let bottom = local(self, self.viewport_size().y);
        if let Some(o) = self.option_button_mut(id) {
            let below = bottom - o.size.y;
            o.above = o.popup_rect().1.y > below && above > below;
            o.open = true;
            o.highlighted = highlighted;
        }
    }

    /// The option button whose popup is open, if any.
    pub(crate) fn open_popup(&self) -> Option<NodeId> {
        self.nodes_of(Tag::OptionButton)
            .iter()
            .copied()
            .find(|&id| self.option_button(id).is_some_and(|o| o.open))
    }

    /// Mouse and keys for option buttons. Runs first: a press that opens,
    /// picks from or closes a popup is not seen by other controls.
    pub(crate) fn update_option_buttons(&mut self) {
        use crate::MouseButton;
        self.press_consumed = false;
        let screen = self.input.mouse_position();
        let world = self.screen_to_world(screen);
        let down = self.input.is_mouse_button_just_pressed(MouseButton::Left);

        // An open popup takes every click.
        if let Some(id) = self.open_popup() {
            let local = self.local_mouse(id, screen, world);
            let o = self.option_button(id).expect("open");
            let hit = o
                .item_rects()
                .position(|(p, s)| local.cmpge(p).all() && local.cmple(p + s).all())
                .map(|i| i as i32);
            let on_button = local.cmpge(Vec2::ZERO).all() && local.cmple(o.size).all();
            if let Some(i) = hit
                && o.highlighted != i
            {
                self.option_button_mut(id).expect("open").highlighted = i;
            }
            if down {
                self.press_consumed = true;
                match hit {
                    Some(i) => self.pick_option(id, i),
                    None => {
                        let o = self.option_button_mut(id).expect("open");
                        o.open = false;
                        if on_button {
                            self.focused = Some(id);
                        }
                    }
                }
            }
            return;
        }

        for &id in self.nodes_of(Tag::OptionButton).iter() {
            let Some(o) = self.option_button(id) else {
                continue;
            };
            let size = o.size;
            let active = !o.disabled && self.is_visible_in_tree(id);
            let mouse = if self.is_in_canvas_layer(id) {
                screen
            } else {
                world
            };
            let local = self.local_mouse(id, screen, world);
            let inside = active
                && local.cmpge(Vec2::ZERO).all()
                && local.cmple(size).all()
                && self.visible_at(id, mouse);
            let o = self.option_button_mut(id).expect("checked");
            o.hovered = inside;
            // Like Godot's OptionButton, it opens on press.
            if down && inside {
                let selected = o.selected;
                self.open_options(id, selected);
                self.focused = Some(id);
                self.press_consumed = true;
            }
        }
    }

    /// Keys for a focused option button; returns true if it used them.
    pub(crate) fn option_button_keys(&mut self, id: NodeId) -> bool {
        let pressed =
            |tree: &Self, a: &str| tree.input.has_action(a) && tree.input.is_action_just_pressed(a);
        let Some(o) = self.option_button(id) else {
            return false;
        };
        if !o.open {
            if pressed(self, "ui_accept") {
                let selected = o.selected.max(0);
                self.open_options(id, selected);
                return true;
            }
            return false;
        }
        let n = o.items.len() as i32;
        let mut h = o.highlighted;
        if pressed(self, "ui_down") {
            h = (h + 1).min(n - 1);
        } else if pressed(self, "ui_up") {
            h = (h - 1).max(0);
        } else if pressed(self, "ui_accept") {
            self.pick_option(id, h);
            return true;
        } else if pressed(self, "ui_cancel") {
            self.option_button_mut(id).expect("checked").open = false;
            return true;
        }
        if h != o.highlighted {
            self.option_button_mut(id).expect("checked").highlighted = h;
            self.emit_signal(id, "item_focused", [Variant::Int(h as i64)]);
        }
        true
    }
}

// ----------------------------------------------------------------------
// TabContainer
// ----------------------------------------------------------------------

/// Whether a node kind is a control (can be a container's child or a tab page).
fn is_control(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Button(_)
            | NodeKind::ColorRect { .. }
            | NodeKind::Sprite2D { .. }
            | NodeKind::Slider(_)
            | NodeKind::LineEdit(_)
            | NodeKind::TextEdit(_)
            | NodeKind::ProgressBar(_)
            | NodeKind::OptionButton(_)
            | NodeKind::ItemList(_)
            | NodeKind::Tree(_)
            | NodeKind::RichTextLabel(_)
            | NodeKind::TouchScreenButton(_)
            | NodeKind::Container(_)
            | NodeKind::Label { .. }
    )
}

impl SceneTree {
    /// A `Tabs` container (Godot's `TabContainer`).
    pub fn tab_container(&self, id: NodeId) -> Option<&Container> {
        match &self.node(id)?.kind {
            NodeKind::Container(c) if c.kind == ContainerKind::Tabs => Some(c),
            _ => None,
        }
    }

    pub fn tab_container_mut(&mut self, id: NodeId) -> Option<&mut Container> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::Container(c) if c.kind == ContainerKind::Tabs => Some(c),
            _ => None,
        }
    }

    /// The pages of a tab container: its control children, in order.
    pub fn tab_pages(&self, id: NodeId) -> Vec<NodeId> {
        let Some(n) = self.node(id) else {
            return Vec::new();
        };
        n.children()
            .iter()
            .copied()
            .filter(|&c| self.node(c).is_some_and(|n| is_control(&n.kind)))
            .collect()
    }

    pub fn tab_count(&self, id: NodeId) -> usize {
        self.tab_pages(id).len()
    }

    /// Tab titles: `tab_titles` overrides, else each page's name.
    pub fn tab_titles(&self, id: NodeId) -> Vec<String> {
        let Some(c) = self.tab_container(id) else {
            return Vec::new();
        };
        self.tab_pages(id)
            .into_iter()
            .enumerate()
            .map(|(i, p)| {
                c.tab_titles
                    .get(&i)
                    .cloned()
                    .unwrap_or_else(|| self.node(p).map(|n| n.name.clone()).unwrap_or_default())
            })
            .collect()
    }

    /// Sets a tab's title (Godot's `set_tab_title`); an empty title goes back to the page name.
    pub fn set_tab_title(&mut self, id: NodeId, tab: usize, title: &str) {
        if let Some(c) = self.tab_container_mut(id) {
            if title.is_empty() {
                c.tab_titles.remove(&tab);
            } else {
                c.tab_titles.insert(tab, title.to_owned());
            }
        }
    }

    /// The shown page (-1: none).
    pub fn current_tab(&self, id: NodeId) -> i32 {
        self.tab_container(id).map_or(-1, |c| c.current_tab)
    }

    /// Shows page `tab`, emitting `tab_selected` and, if it changed,
    /// `tab_changed` (Godot's `set_current_tab`).
    pub fn set_current_tab(&mut self, id: NodeId, tab: i32) {
        let count = self.tab_count(id) as i32;
        let Some(c) = self.tab_container_mut(id) else {
            return;
        };
        if !(0..count).contains(&tab) {
            return;
        }
        let changed = c.current_tab != tab;
        c.current_tab = tab;
        self.sync_tab_pages(id);
        self.emit_signal(id, "tab_selected", [Variant::Int(tab as i64)]);
        if changed {
            self.emit_signal(id, "tab_changed", [Variant::Int(tab as i64)]);
        }
    }

    /// Shows the current page and hides the others (a first page becomes current).
    pub(crate) fn sync_tab_pages(&mut self, id: NodeId) {
        let pages = self.tab_pages(id);
        let Some(c) = self.tab_container_mut(id) else {
            return;
        };
        let n = pages.len() as i32;
        c.current_tab = if n == 0 {
            -1
        } else {
            c.current_tab.clamp(0, n - 1)
        };
        let current = c.current_tab;
        for (i, p) in pages.into_iter().enumerate() {
            if let Some(node) = self.node_mut(p) {
                node.visible = i as i32 == current;
            }
        }
    }

    /// Hovering and clicking tabs (once per frame, before buttons).
    pub(crate) fn update_tab_containers(&mut self) {
        use crate::MouseButton;
        let screen = self.input.mouse_position();
        let world = self.screen_to_world(screen);
        let down = self.input.is_mouse_button_just_pressed(MouseButton::Left);
        let ids: Vec<NodeId> = self
            .nodes_of(Tag::Container)
            .iter()
            .copied()
            .filter(|&id| self.tab_container(id).is_some() && self.is_visible_in_tree(id))
            .collect();
        for id in ids {
            let mouse = if self.is_in_canvas_layer(id) {
                screen
            } else {
                world
            };
            let local = self.local_mouse(id, screen, world);
            let c = self.tab_container(id).expect("filtered");
            let hit = if c.tabs_visible && self.visible_at(id, mouse) {
                (0..c.tab_rects.len()).find(|&i| {
                    let (p, s) = c.tab_rect(i).expect("in range");
                    local.cmpge(p).all() && local.cmplt(p + s).all()
                })
            } else {
                None
            };
            let hovered = hit.map_or(-1, |i| i as i32);
            if hovered != c.tab_hovered {
                self.tab_container_mut(id).expect("filtered").tab_hovered = hovered;
                if hovered >= 0 {
                    self.emit_signal(id, "tab_hovered", [Variant::Int(hovered as i64)]);
                }
            }
            if let Some(i) = hit
                && down
                && !self.press_consumed
            {
                self.press_consumed = true;
                self.focused = Some(id);
                self.set_current_tab(id, i as i32);
                self.emit_signal(id, "tab_clicked", [Variant::Int(i as i64)]);
            }
        }
    }

    /// Left and right switch tabs of a focused tab container.
    pub(crate) fn tab_keys(&mut self, id: NodeId) -> bool {
        let pressed =
            |tree: &Self, a: &str| tree.input.has_action(a) && tree.input.is_action_just_pressed(a);
        let Some(c) = self.tab_container(id) else {
            return false;
        };
        let step = if pressed(self, "ui_right") {
            1
        } else if pressed(self, "ui_left") {
            -1
        } else {
            return false;
        };
        let to = c.current_tab + step;
        if (0..self.tab_count(id) as i32).contains(&to) {
            self.set_current_tab(id, to);
        }
        true
    }
}

/// Whether a character belongs to a word (for word jumps and double clicks).
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Start of the word before `caret` (skipping spaces first).
pub(crate) fn word_left(chars: &[char], caret: usize) -> usize {
    let mut i = caret.min(chars.len());
    while i > 0 && !is_word(chars[i - 1]) {
        i -= 1;
    }
    while i > 0 && is_word(chars[i - 1]) {
        i -= 1;
    }
    i
}

/// End of the word after `caret` (skipping spaces first).
pub(crate) fn word_right(chars: &[char], caret: usize) -> usize {
    let mut i = caret.min(chars.len());
    while i < chars.len() && !is_word(chars[i]) {
        i += 1;
    }
    while i < chars.len() && is_word(chars[i]) {
        i += 1;
    }
    i
}

/// The word (or run of other characters) around `caret`.
pub(crate) fn word_at(chars: &[char], caret: usize) -> (usize, usize) {
    if chars.is_empty() {
        return (0, 0);
    }
    let at = caret.min(chars.len() - 1);
    let kind = is_word(chars[at]);
    let mut a = at;
    while a > 0 && is_word(chars[a - 1]) == kind {
        a -= 1;
    }
    let mut b = at;
    while b < chars.len() && is_word(chars[b]) == kind {
        b += 1;
    }
    (a, b)
}

/// Removes the selected characters; returns whether anything was removed.
fn delete_selection(e: &mut LineEdit, chars: &mut Vec<char>) -> bool {
    let Some((a, b)) = e.selection() else {
        e.anchor = None;
        return false;
    };
    let (a, b) = (a.min(chars.len()), b.min(chars.len()));
    chars.drain(a..b);
    e.caret = a;
    e.anchor = None;
    true
}

impl SceneTree {
    /// Puts text on the clipboard (Godot's `DisplayServer.clipboard_set`).
    /// The platform layer copies it to the system clipboard.
    pub fn clipboard_set(&mut self, text: &str) {
        self.clipboard = text.to_owned();
        self.clipboard_changed = true;
    }

    /// The text last put on the clipboard by the game or pasted into it
    /// (Godot's `DisplayServer.clipboard_get`, without the system clipboard).
    pub fn clipboard_get(&self) -> &str {
        &self.clipboard
    }

    /// The selected text of the line edit, text edit or `Tree` cell being
    /// edited (empty for none or for a secret field), for platforms that copy
    /// from their own events.
    pub fn selected_text(&self) -> String {
        if let Some(e) = self.focused.and_then(|id| self.text_edit(id)) {
            return if e.editing {
                e.selected_text()
            } else {
                String::new()
            };
        }
        self.focused
            .and_then(|id| {
                self.line_edit(id)
                    .or_else(|| self.tree_view(id).and_then(|t| t.editor()))
            })
            .filter(|e| e.editing && !e.secret)
            .map(LineEdit::selected_text)
            .unwrap_or_default()
    }

    /// What a copy or cut would take now, for platforms that copy from their
    /// own events: the selected text, or a `TextEdit`'s whole line if nothing
    /// is selected.
    pub fn copied_text(&self) -> String {
        match self.focused.and_then(|id| self.text_edit(id)) {
            Some(e) if e.editing => e.copied_text(),
            _ => self.selected_text(),
        }
    }

    /// For platform layers: text copied since the last call, to put on the
    /// system clipboard.
    pub fn take_clipboard_update(&mut self) -> Option<String> {
        std::mem::take(&mut self.clipboard_changed).then(|| self.clipboard.clone())
    }
}

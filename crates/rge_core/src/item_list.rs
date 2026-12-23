//! `ItemList`: a scrollable list of selectable text items, like Godot's.
//!
//! Signals (with Godot's names and arguments):
//! * `item_selected(index)`: an item was selected (single mode)
//! * `multi_selected(index, selected)`: an item was (de)selected (multi and toggle modes)
//! * `item_clicked(index, at_position, mouse_button_index)`
//! * `item_activated(index)`: double-clicked, or Enter on the current item
//! * `empty_clicked(at_position, mouse_button_index)`

use glam::Vec2;

use crate::lists::Tag;
use crate::{Color, Key, MouseButton, NodeId, NodeKind, SceneTree, Variant};

/// How items get selected (Godot's `ItemList.SelectMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum SelectMode {
    /// One item at a time.
    #[default]
    Single,
    /// Ctrl+click adds or removes items, Shift+click selects a range.
    Multi,
    /// Every click toggles an item.
    Toggle,
}

/// One entry of an [`ItemList`].
#[derive(Clone, Debug, PartialEq)]
pub struct ListItem {
    pub text: String,
    /// Shown dimmed; clicks do nothing.
    pub disabled: bool,
    /// Can be selected (unselectable items still emit `item_clicked`).
    pub selectable: bool,
    pub(crate) selected: bool,
}

impl ListItem {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            disabled: false,
            selectable: true,
            selected: false,
        }
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }
}

/// Width of an item list's scroll bar.
const BAR: f32 = 8.0;
/// Two clicks on one item within this time activate it.
const DOUBLE_CLICK: f64 = 0.4;

/// State of a [`NodeKind::ItemList`] (Godot's `ItemList`).
#[derive(Clone, Debug, PartialEq)]
pub struct ItemList {
    pub size: Vec2,
    pub items: Vec<ListItem>,
    pub select_mode: SelectMode,
    /// Clicking the selected item emits `item_selected` again.
    pub allow_reselect: bool,
    /// Items per row (at least 1).
    pub max_columns: u32,
    /// Grow to show every item instead of scrolling.
    pub auto_height: bool,
    pub font: crate::FontId,
    pub font_size: f32,
    pub text_color: Color,
    pub color: Color,
    pub hover_color: Color,
    pub selected_color: Color,
    /// Corners, border and shadow of the background (its fill comes from the
    /// color fields). Set by themes ([`crate::StyleBox`]).
    pub stylebox: crate::StyleBox,

    pub(crate) current: i32,
    pub(crate) hovered: i32,
    pub(crate) scroll: f32,
    pub(crate) last_click: Option<(usize, f64)>,
}

impl ItemList {
    pub fn new(items: impl IntoIterator<Item = impl Into<String>>, size: Vec2) -> Self {
        Self {
            size,
            items: items.into_iter().map(ListItem::new).collect(),
            select_mode: SelectMode::Single,
            allow_reselect: false,
            max_columns: 1,
            auto_height: false,
            font: crate::FontId::DEFAULT,
            font_size: 18.0,
            text_color: Color::WHITE,
            color: Color::hex(0x23263a),
            hover_color: Color::rgba(1.0, 1.0, 1.0, 0.04),
            selected_color: Color::hex(0x2a9d8f),
            stylebox: crate::StyleBox::default(),
            current: -1,
            hovered: -1,
            scroll: 0.0,
            last_click: None,
        }
    }

    pub fn item_height(&self) -> f32 {
        (self.font_size + 14.0).round()
    }

    fn columns(&self) -> usize {
        self.max_columns.max(1) as usize
    }

    /// Height of every row together.
    pub fn content_height(&self) -> f32 {
        self.items.len().div_ceil(self.columns()) as f32 * self.item_height()
    }

    /// The size it needs: taller with `auto_height`.
    pub(crate) fn min_size(&self) -> Vec2 {
        if self.auto_height {
            Vec2::new(self.size.x, self.content_height().max(self.item_height()))
        } else {
            self.size
        }
    }

    /// Whether the content is taller than the list (a scroll bar shows).
    pub fn shows_bar(&self) -> bool {
        self.content_height() > self.size.y + 0.5
    }

    /// How far it is scrolled, in pixels.
    pub fn scroll_offset(&self) -> f32 {
        self.scroll
    }

    pub(crate) fn max_scroll(&self) -> f32 {
        (self.content_height() - self.size.y).max(0.0)
    }

    /// Rectangle (offset, size) of item `i` relative to the list, scrolled.
    pub fn item_rect(&self, i: usize) -> (Vec2, Vec2) {
        let cols = self.columns();
        let width = self.size.x - if self.shows_bar() { BAR } else { 0.0 };
        let w = (width / cols as f32).floor();
        let h = self.item_height();
        let (col, row) = (i % cols, i / cols);
        (
            Vec2::new(col as f32 * w, row as f32 * h - self.scroll),
            Vec2::new(w, h),
        )
    }

    /// The item at `local` (relative to the list), if any.
    pub fn item_at(&self, local: Vec2) -> Option<usize> {
        if !(local.cmpge(Vec2::ZERO).all() && local.cmple(self.size).all()) {
            return None;
        }
        (0..self.items.len()).find(|&i| {
            let (p, s) = self.item_rect(i);
            local.cmpge(p).all() && local.cmplt(p + s).all()
        })
    }

    /// The scroll bar's track and grabber (offset, size), when it shows.
    pub(crate) fn bar_rects(&self) -> Option<((Vec2, Vec2), (Vec2, Vec2))> {
        if !self.shows_bar() {
            return None;
        }
        let track = (
            Vec2::new(self.size.x - BAR, 0.0),
            Vec2::new(BAR, self.size.y),
        );
        let len = self.size.y;
        let grab = (self.size.y / self.content_height() * len)
            .max(BAR * 2.0)
            .min(len);
        let t = self.scroll / self.max_scroll().max(1.0);
        let grabber = (
            Vec2::new(self.size.x - BAR, (len - grab) * t),
            Vec2::new(BAR, grab),
        );
        Some((track, grabber))
    }

    /// Indexes of the selected items (Godot's `get_selected_items`).
    pub fn selected_items(&self) -> Vec<usize> {
        (0..self.items.len())
            .filter(|&i| self.items[i].selected)
            .collect()
    }

    pub fn is_selected(&self, i: usize) -> bool {
        self.items.get(i).is_some_and(|it| it.selected)
    }

    /// The item keyboard navigation is on (-1: none).
    pub fn current(&self) -> i32 {
        self.current
    }

    /// Selects item `i`; in single mode (or with `single`) others are deselected.
    pub fn select(&mut self, i: usize, single: bool) {
        if i >= self.items.len() || !self.items[i].selectable {
            return;
        }
        if single || self.select_mode == SelectMode::Single {
            for it in &mut self.items {
                it.selected = false;
            }
        }
        self.items[i].selected = true;
        self.current = i as i32;
    }

    pub fn deselect(&mut self, i: usize) {
        if let Some(it) = self.items.get_mut(i) {
            it.selected = false;
        }
    }

    pub fn deselect_all(&mut self) {
        for it in &mut self.items {
            it.selected = false;
        }
    }

    pub fn add_item(&mut self, text: impl Into<String>) -> usize {
        self.items.push(ListItem::new(text));
        self.items.len() - 1
    }

    pub fn remove_item(&mut self, i: usize) {
        if i < self.items.len() {
            self.items.remove(i);
            if self.current >= self.items.len() as i32 {
                self.current = self.items.len() as i32 - 1;
            }
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.current = -1;
        self.scroll = 0.0;
    }

    /// Scrolls so that item `i` is fully visible (Godot's `ensure_current_is_visible`).
    pub fn ensure_visible(&mut self, i: usize) {
        let h = self.item_height();
        let top = (i / self.columns()) as f32 * h;
        if top < self.scroll {
            self.scroll = top;
        } else if top + h > self.scroll + self.size.y {
            self.scroll = top + h - self.size.y;
        }
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
    }
}

impl SceneTree {
    pub fn item_list(&self, id: NodeId) -> Option<&ItemList> {
        match &self.node(id)?.kind {
            NodeKind::ItemList(l) => Some(l),
            _ => None,
        }
    }

    pub fn item_list_mut(&mut self, id: NodeId) -> Option<&mut ItemList> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::ItemList(l) => Some(l),
            _ => None,
        }
    }

    /// Mouse wheel, clicks and the scroll bar of item lists (before scroll
    /// containers, so a list under the mouse scrolls instead of its parent).
    pub(crate) fn update_item_lists(&mut self) {
        self.wheel_consumed = false;
        let screen = self.input.mouse_position();
        let world = self.screen_to_world(screen);
        let wheel = self.input.wheel_delta().y;
        let pixels = self.input.wheel_pixel_delta().y;
        let buttons = [MouseButton::Left, MouseButton::Right];
        let pressed: Vec<MouseButton> = buttons
            .into_iter()
            .filter(|&b| self.input.is_mouse_button_just_pressed(b))
            .collect();
        let ctrl =
            self.input.is_key_pressed(Key::LeftCtrl) || self.input.is_key_pressed(Key::RightCtrl);
        let shift =
            self.input.is_key_pressed(Key::LeftShift) || self.input.is_key_pressed(Key::RightShift);
        let held = self.input.is_mouse_button_pressed(MouseButton::Left);
        let ids: Vec<NodeId> = self
            .nodes_of(Tag::ItemList)
            .iter()
            .copied()
            .filter(|&id| self.item_list(id).is_some() && self.is_visible_in_tree(id))
            .collect();
        for id in ids.into_iter().rev() {
            let mouse = if self.is_in_canvas_layer(id) {
                screen
            } else {
                world
            };
            let local = self.global_transform(id).inverse().transform_point2(mouse);
            let list = self.item_list(id).expect("filtered");
            let inside = local.cmpge(Vec2::ZERO).all()
                && local.cmple(list.size).all()
                && self.visible_at(id, mouse);
            let hovered = if inside {
                list.item_at(local).map_or(-1, |i| i as i32)
            } else {
                -1
            };
            let (wheel_consumed, dragging) = (self.wheel_consumed, self.dragged_list == Some(id));
            let list = self.item_list_mut(id).expect("filtered");
            list.hovered = hovered;

            // Wheel: an eighth of the view per notch, like scroll containers.
            let mut scrolled = false;
            if inside && (wheel != 0.0 || pixels != 0.0) && !wheel_consumed {
                let before = list.scroll;
                list.scroll = (list.scroll - wheel * list.size.y / 8.0 - pixels)
                    .clamp(0.0, list.max_scroll());
                scrolled = list.scroll != before;
            }
            // Dragging the scroll bar's grabber.
            if dragging && held {
                let t = (local.y / list.size.y.max(1.0)).clamp(0.0, 1.0);
                list.scroll = t * list.max_scroll();
            }
            if scrolled {
                self.wheel_consumed = true;
            }
            if dragging && !held {
                self.dragged_list = None;
            }
            if !inside || self.press_consumed {
                continue;
            }
            for &button in &pressed {
                self.press_consumed = true;
                let list = self.item_list(id).expect("filtered");
                let on_bar = list
                    .bar_rects()
                    .is_some_and(|((track_pos, _), _)| local.x >= track_pos.x);
                let item = list.item_at(local);
                if button == MouseButton::Left && on_bar {
                    let list = self.item_list_mut(id).expect("filtered");
                    let t = (local.y / list.size.y.max(1.0)).clamp(0.0, 1.0);
                    list.scroll = t * list.max_scroll();
                    self.dragged_list = Some(id);
                    continue;
                }
                self.focused = Some(id);
                let at = Variant::Vec2(local);
                let index = Variant::Int(button as i64 + 1);
                match item {
                    Some(i) => self.click_item(id, i, button, ctrl, shift, at, index),
                    None => self.emit_signal(id, "empty_clicked", [at, index]),
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn click_item(
        &mut self,
        id: NodeId,
        i: usize,
        button: MouseButton,
        ctrl: bool,
        shift: bool,
        at: Variant,
        index: Variant,
    ) {
        let now = self.time();
        let list = self.item_list_mut(id).expect("list");
        if list.items[i].disabled {
            return;
        }
        let item_clicked = [Variant::Int(i as i64), at, index];
        if button != MouseButton::Left {
            self.emit_signal(id, "item_clicked", item_clicked);
            return;
        }
        let double = list
            .last_click
            .is_some_and(|(last, t)| last == i && now - t <= DOUBLE_CLICK);
        list.last_click = if double { None } else { Some((i, now)) };
        let mode = list.select_mode;
        let mut signals: Vec<(&str, Vec<Variant>)> = Vec::new();
        let selectable = list.items[i].selectable;
        if mode == SelectMode::Multi && ctrl && list.items[i].selected {
            list.deselect(i);
            list.current = i as i32;
            signals.push((
                "multi_selected",
                vec![Variant::Int(i as i64), Variant::Bool(false)],
            ));
        } else if mode == SelectMode::Multi
            && shift
            && list.current >= 0
            && list.current != i as i32
        {
            let (a, b) = (list.current as usize, i);
            let (lo, hi) = (a.min(b), a.max(b));
            for (j, it) in list.items.iter_mut().enumerate().take(hi + 1).skip(lo) {
                if it.selectable && !it.disabled && !it.selected {
                    it.selected = true;
                    signals.push((
                        "multi_selected",
                        vec![Variant::Int(j as i64), Variant::Bool(true)],
                    ));
                }
            }
        } else if mode == SelectMode::Toggle {
            if selectable {
                let now_selected = !list.items[i].selected;
                list.items[i].selected = now_selected;
                list.current = i as i32;
                signals.push((
                    "multi_selected",
                    vec![Variant::Int(i as i64), Variant::Bool(now_selected)],
                ));
            }
        } else if selectable {
            let was = list.items[i].selected;
            // A plain click in multi mode selects just this item.
            let single = mode == SelectMode::Single || !ctrl;
            let others = single
                && list
                    .items
                    .iter()
                    .enumerate()
                    .any(|(j, it)| j != i && it.selected);
            list.select(i, single);
            if !was || list.allow_reselect || (mode == SelectMode::Multi && others) {
                signals.push(match mode {
                    SelectMode::Single => ("item_selected", vec![Variant::Int(i as i64)]),
                    _ => (
                        "multi_selected",
                        vec![Variant::Int(i as i64), Variant::Bool(true)],
                    ),
                });
            }
        }
        for (name, args) in signals {
            self.emit_signal(id, name, args);
        }
        self.emit_signal(id, "item_clicked", item_clicked);
        if double {
            self.emit_signal(id, "item_activated", [Variant::Int(i as i64)]);
        }
    }

    /// Selects item `i` of a list as if clicked in single mode, without signals
    /// (Godot's `select`).
    pub fn select_item(&mut self, id: NodeId, i: usize, single: bool) {
        if let Some(l) = self.item_list_mut(id) {
            l.select(i, single);
            l.ensure_visible(i);
        }
    }

    /// Arrow keys and Enter for a focused list; returns true if it used them.
    /// At either end, up/down are left to move focus out of the list.
    pub(crate) fn item_list_keys(&mut self, id: NodeId) -> bool {
        let pressed =
            |tree: &Self, a: &str| tree.input.has_action(a) && tree.input.is_action_just_pressed(a);
        let Some(list) = self.item_list(id) else {
            return false;
        };
        let n = list.items.len() as i32;
        if n == 0 {
            return false;
        }
        let cols = list.max_columns.max(1) as i32;
        if pressed(self, "ui_accept") && list.current >= 0 {
            let i = list.current;
            self.emit_signal(id, "item_activated", [Variant::Int(i as i64)]);
            return true;
        }
        let step = if pressed(self, "ui_down") {
            cols
        } else if pressed(self, "ui_up") {
            -cols
        } else if cols > 1 && pressed(self, "ui_right") {
            1
        } else if cols > 1 && pressed(self, "ui_left") {
            -1
        } else {
            return false;
        };
        let from = list.current;
        let to = if from < 0 { 0 } else { from + step };
        if !(0..n).contains(&to) {
            return false;
        }
        let i = to as usize;
        let list = self.item_list_mut(id).expect("checked");
        list.current = to;
        list.ensure_visible(i);
        let it = &list.items[i];
        if it.disabled || !it.selectable {
            return true;
        }
        match list.select_mode {
            SelectMode::Single => {
                list.select(i, true);
                self.emit_signal(id, "item_selected", [Variant::Int(to as i64)]);
            }
            SelectMode::Multi => {
                list.select(i, true);
                self.emit_signal(
                    id,
                    "multi_selected",
                    [Variant::Int(to as i64), Variant::Bool(true)],
                );
            }
            // Toggle mode only moves the cursor; Enter or a click toggles.
            SelectMode::Toggle => {}
        }
        true
    }
}

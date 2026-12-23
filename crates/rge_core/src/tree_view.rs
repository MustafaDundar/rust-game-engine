//! `Tree`: a hierarchy of items with columns, like Godot's `Tree` control and
//! its `TreeItem`s (inventories, quest logs, file lists, inspectors).
//!
//! ```
//! # use rge_core::*;
//! let node = Node::tree("Items", vec2(300.0, 200.0)).with_tree(|t| {
//!     t.set_columns(2);
//!     t.hide_root = true;
//!     let root = t.create_item(None, None);
//!     let weapons = t.add_item(Some(root), ["Weapons"]);
//!     let sword = t.add_item(Some(weapons), ["Sword", "12"]);
//!     t.set_editable(sword, 1, true);
//! });
//! ```
//!
//! Items live in the [`Tree`] and are addressed by [`TreeItemId`]s, which
//! signals carry as `Variant::Int` (`TreeItemId::from(args[0].as_int()?)`).
//! Methods given the id of a removed item, or a column the tree does not have,
//! do nothing and return defaults.
//!
//! Signals (with Godot's names and arguments):
//! * `item_selected`: an item was selected (single and row modes)
//! * `cell_selected`: the cursor moved to another cell (single and multi modes)
//! * `multi_selected(item, column, selected)`: a cell was (de)selected (multi mode)
//! * `item_mouse_selected(position, mouse_button_index)`
//! * `item_activated`: double-clicked, or Enter on the current cell
//! * `item_edited`: a text or check box was edited (see [`Tree::edited`])
//! * `item_collapsed(item)`: it was folded or unfolded
//! * `check_propagated_to_item(item, column)`
//! * `column_title_clicked(column, mouse_button_index)`
//! * `empty_clicked(position, mouse_button_index)`, and `nothing_selected` for
//!   the left button
//!
//! Methods of [`Tree`] never emit signals; the `SceneTree` methods at the end
//! of this file (`set_tree_item_collapsed`, `set_tree_selected`...) do, as
//! Godot's do.

use std::cell::RefCell;
use std::rc::Rc;

use glam::Vec2;

use crate::lists::Tag;
use crate::ui::{LINE_EDIT_PAD, LineChange, LineView};
use crate::{
    Color, FontId, HAlign, Key, LineEdit, MouseButton, NodeId, NodeKind, Rect2, SceneTree,
    StyleBox, TextureId, Variant,
};

/// Handle to an item of a [`Tree`]. It stays invalid once its item is removed,
/// even when another item takes its place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TreeItemId {
    index: u32,
    /// 0 for no item.
    generation: u32,
}

impl TreeItemId {
    /// The handle of no item (Godot's `null`); 0 as an integer.
    pub const NONE: Self = Self {
        index: 0,
        generation: 0,
    };
}

impl From<TreeItemId> for i64 {
    fn from(id: TreeItemId) -> i64 {
        (id.generation as i64) << 32 | id.index as i64
    }
}

impl From<i64> for TreeItemId {
    fn from(v: i64) -> Self {
        Self {
            index: v as u32,
            generation: (v >> 32) as u32,
        }
    }
}

impl From<TreeItemId> for Variant {
    fn from(id: TreeItemId) -> Self {
        Variant::Int(id.into())
    }
}

/// What a click selects (Godot's `Tree.SelectMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TreeSelectMode {
    /// One cell.
    #[default]
    Single,
    /// One whole row.
    Row,
    /// Many cells: Ctrl+click adds or removes one, Shift+click selects a range.
    Multi,
}

/// What a cell shows (Godot's `TreeItem.TreeCellMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum TreeCellMode {
    /// Text, with an icon before it if it has one.
    #[default]
    String,
    /// A check box before the icon and text.
    Check,
    /// Only the icon, centered.
    Icon,
}

/// Width of the scroll bars.
const BAR: f32 = 8.0;
/// Two clicks on one cell within this time activate or edit it.
const DOUBLE_CLICK: f64 = 0.4;
/// Around the text of a title button.
const TITLE_PAD: f32 = 8.0;
/// The colors of the engine's check boxes.
const CHECK_ON: Color = Color::hex(0x2a9d8f);
const CHECK_OFF: Color = Color::hex(0x5a607f);
const CHECK_INSIDE: Color = Color::hex(0x1d2033);
const CHECK_MARK: Color = Color::hex(0xe9f5f3);

/// One cell of an item.
#[derive(Clone, Debug, PartialEq)]
struct Cell {
    text: String,
    mode: TreeCellMode,
    checked: bool,
    indeterminate: bool,
    editable: bool,
    selectable: bool,
    selected: bool,
    color: Option<Color>,
    bg_color: Option<Color>,
    align: HAlign,
    icon: Option<TextureId>,
    icon_region: [f32; 4],
    icon_max_width: f32,
    icon_modulate: Color,
    metadata: Variant,
    /// Its text and icon, once measured.
    measured: Option<Measured>,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            text: String::new(),
            mode: TreeCellMode::String,
            checked: false,
            indeterminate: false,
            editable: false,
            selectable: true,
            selected: false,
            color: None,
            bg_color: None,
            align: HAlign::Left,
            icon: None,
            icon_region: [0.0, 0.0, 1.0, 1.0],
            icon_max_width: 0.0,
            icon_modulate: Color::WHITE,
            metadata: Variant::Nil,
            measured: None,
        }
    }
}

/// Sizes of what a cell shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Measured {
    text_width: f32,
    /// Height of the lines of the text after the first one.
    more_lines: f32,
    icon: Vec2,
}

/// An item: links to its relatives, folding, and a cell per column.
#[derive(Clone, Debug, PartialEq)]
struct Item {
    parent: Option<TreeItemId>,
    first: Option<TreeItemId>,
    last: Option<TreeItemId>,
    prev: Option<TreeItemId>,
    next: Option<TreeItemId>,
    child_count: usize,
    collapsed: bool,
    visible: bool,
    disable_folding: bool,
    custom_minimum_height: f32,
    cells: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq)]
struct Slot {
    generation: u32,
    item: Option<Item>,
}

/// Settings of one column.
#[derive(Clone, Debug, PartialEq)]
struct Column {
    title: String,
    title_alignment: HAlign,
    expand: bool,
    expand_ratio: u32,
    custom_minimum_width: f32,
    clip_content: bool,
    title_width: Option<f32>,
}

impl Default for Column {
    fn default() -> Self {
        Self {
            title: String::new(),
            title_alignment: HAlign::Center,
            expand: true,
            expand_ratio: 1,
            custom_minimum_width: 0.0,
            clip_content: false,
            title_width: None,
        }
    }
}

/// A shown row; `y` is from the top of the content.
#[derive(Clone, Debug)]
struct Row {
    id: TreeItemId,
    depth: usize,
    y: f32,
    height: f32,
}

/// Everything a [`Layout`] depends on; a different key rebuilds it.
#[derive(Clone, Debug, PartialEq)]
struct LayoutKey {
    rev: u64,
    size: Vec2,
    margins: Option<[f32; 4]>,
    fonts: MeasuredWith,
    separation: Vec2,
    item_margin: f32,
    flags: [bool; 5],
}

/// The fonts and sizes widths were measured with.
type MeasuredWith = (FontId, f32, FontId, f32);

/// The shown rows and the columns' places, kept until something changes.
#[derive(Debug)]
struct Layout {
    key: LayoutKey,
    rows: Vec<Row>,
    /// Item slot → row (`u32::MAX`: not shown).
    row_of: Vec<u32>,
    /// (x from the left of the content, width) of each column.
    columns: Vec<(f32, f32)>,
    content: Vec2,
    /// Where rows show, relative to the control.
    view: Rect2,
    /// The row of titles.
    titles: Rect2,
}

impl Layout {
    fn row(&self, id: TreeItemId) -> Option<usize> {
        let r = *self.row_of.get(id.index as usize)?;
        (r != u32::MAX && self.rows[r as usize].id == id).then_some(r as usize)
    }

    fn max_scroll(&self) -> Vec2 {
        (self.content - self.view.size).max(Vec2::ZERO)
    }
}

/// The cached layout. Not part of a tree's value: copies share it and
/// comparisons skip it.
#[derive(Clone, Debug, Default)]
struct LayoutCache(RefCell<Option<Rc<Layout>>>);

impl PartialEq for LayoutCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Signals to emit, in order. `item_edited` is listed with its item and column:
/// they are not passed on, but [`Tree::edited`] tells them to its handlers.
type Signals = Vec<(&'static str, Vec<Variant>)>;

/// A piece of a drawn tree, relative to the control and cut off at `clip`.
pub(crate) struct TreePiece {
    pub clip: Option<Rect2>,
    pub shape: TreeShape,
}

pub(crate) enum TreeShape {
    Box(StyleBox, Rect2),
    Rect(Rect2, Color),
    Image(Rect2, TextureId, [f32; 4], Color),
    Triangle([Vec2; 3], Color),
    /// A stroke from one point to another, of a width.
    Stroke(Vec2, Vec2, f32, Color),
    /// One line of text, vertically centered in the rectangle and aligned in it.
    Text {
        rect: Rect2,
        text: String,
        font: FontId,
        size: f32,
        color: Color,
        align: HAlign,
    },
}

/// Where the parts of a cell are, relative to the control.
struct CellGeometry {
    /// The whole cell, without the indentation of the first column.
    cell: Rect2,
    check: Option<Rect2>,
    icon: Option<Rect2>,
    text: Rect2,
}

/// State of a [`NodeKind::Tree`] (Godot's `Tree`). See the module docs of
/// `tree_view.rs` for its signals.
#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    pub size: Vec2,
    pub select_mode: TreeSelectMode,
    /// Selecting the selected cell emits its signals again.
    pub allow_reselect: bool,
    /// The right mouse button selects too (off in Godot, on here).
    pub allow_rmb_select: bool,
    /// Show the root's children as the top level instead of the root.
    pub hide_root: bool,
    /// No fold arrows (and no folding by the player).
    pub hide_folding: bool,
    /// Shift+click on a fold arrow folds the whole branch.
    pub enable_recursive_folding: bool,
    pub column_titles_visible: bool,
    pub scroll_horizontal_enabled: bool,
    pub scroll_vertical_enabled: bool,

    pub font: FontId,
    pub font_size: f32,
    pub title_font: FontId,
    pub title_font_size: f32,
    pub text_color: Color,
    pub hovered_text_color: Color,
    pub selected_text_color: Color,
    pub title_color: Color,
    /// Fill of the background.
    pub color: Color,
    /// Corners, border, shadow and content margins of the background (its fill
    /// comes from `color`). Set by themes ([`crate::StyleBox`]).
    pub stylebox: StyleBox,
    pub selected_style: StyleBox,
    pub hovered_style: StyleBox,
    /// Around the current cell while the tree has focus.
    pub cursor_style: StyleBox,
    /// Around the current cell of a multi-select tree without focus.
    pub cursor_unfocused_style: StyleBox,
    pub title_style: StyleBox,
    pub title_hover_style: StyleBox,
    pub title_pressed_style: StyleBox,
    /// Lines under the rows.
    pub draw_guides: bool,
    pub guide_color: Color,
    /// Lines from parents to their children.
    pub draw_relationship_lines: bool,
    pub relationship_line_color: Color,
    /// Between a cell's edges, check box, icon and text.
    pub h_separation: f32,
    /// Added to the height of a row.
    pub v_separation: f32,
    /// Indentation of each level.
    pub item_margin: f32,

    slots: Vec<Slot>,
    free: Vec<u32>,
    root: Option<TreeItemId>,
    item_count: usize,
    columns: Vec<Column>,
    /// The current item and column (Godot's `get_selected`).
    cursor: Option<(TreeItemId, usize)>,
    edited: Option<(TreeItemId, usize)>,
    /// The cell of the `item_edited` being handled: signals arrive later in the
    /// frame, when `edited` may already be another one.
    pub(crate) reported_edit: Option<(TreeItemId, usize)>,
    /// The line editor over the edited cell.
    editor: Option<Box<LineEdit>>,
    hovered: Option<(TreeItemId, usize)>,
    hovered_title: Option<usize>,
    pressed_title: Option<(usize, MouseButton)>,
    scroll: Vec2,
    /// The scroll bar being dragged (0: horizontal) and where its grabber is held.
    dragged_bar: Option<(usize, f32)>,
    last_click: Option<(TreeItemId, usize, f64)>,
    /// Counts changes that move rows or columns.
    rev: u64,
    measured_with: Option<MeasuredWith>,
    /// Everything that shows is measured as long as this is the layout's key.
    measured_for: Option<LayoutKey>,
    cache: LayoutCache,
}

/// Getters and setters of cell fields. `resizes` marks those that change widths
/// and heights; the others leave the layout alone.
macro_rules! cell_field {
    (
        $(#[$get_doc:meta])* $get:ident, $(#[$set_doc:meta])* $set:ident,
        $field:ident: $ty:ty $(, $resizes:ident)?
    ) => {
        $(#[$get_doc])*
        pub fn $get(&self, item: TreeItemId, column: usize) -> $ty {
            self.cell(item, column)
                .map_or_else(|| Cell::default().$field, |c| c.$field)
        }

        $(#[$set_doc])*
        pub fn $set(&mut self, item: TreeItemId, column: usize, value: $ty) {
            if let Some(c) = self.cell_mut(item, column)
                && c.$field != value
            {
                c.$field = value;
                $(cell_field!($resizes self, c);)?
            }
        }
    };
    (resizes $self:ident, $cell:ident) => {
        $cell.measured = None;
        $self.rev += 1;
    };
}

// ----------------------------------------------------------------------
// Items
// ----------------------------------------------------------------------

impl Tree {
    /// An empty tree with one column.
    pub fn new(size: Vec2) -> Self {
        let title = StyleBox::flat(Color::hex(0x2f334d)).with_border(1.0, Color::hex(0x23263a));
        Self {
            size,
            select_mode: TreeSelectMode::Single,
            allow_reselect: false,
            allow_rmb_select: true,
            hide_root: false,
            hide_folding: false,
            enable_recursive_folding: true,
            column_titles_visible: false,
            scroll_horizontal_enabled: true,
            scroll_vertical_enabled: true,
            font: FontId::DEFAULT,
            font_size: 18.0,
            title_font: FontId::DEFAULT,
            title_font_size: 16.0,
            text_color: Color::WHITE,
            hovered_text_color: Color::WHITE,
            selected_text_color: Color::WHITE,
            title_color: Color::rgba(1.0, 1.0, 1.0, 0.8),
            color: Color::hex(0x23263a),
            stylebox: StyleBox::default(),
            selected_style: StyleBox::flat(Color::hex(0x2a9d8f)),
            hovered_style: StyleBox::flat(Color::rgba(1.0, 1.0, 1.0, 0.04)),
            cursor_style: StyleBox::empty().with_border(2.0, crate::scene::FOCUS_COLOR),
            cursor_unfocused_style: StyleBox::empty()
                .with_border(1.0, Color::rgba(1.0, 1.0, 1.0, 0.3)),
            title_style: title,
            title_hover_style: title.with_bg_color(Color::hex(0x3a3f5c)),
            title_pressed_style: title.with_bg_color(Color::hex(0x4b5178)),
            draw_guides: true,
            guide_color: Color::rgba(1.0, 1.0, 1.0, 0.03),
            draw_relationship_lines: false,
            relationship_line_color: Color::rgba(1.0, 1.0, 1.0, 0.25),
            h_separation: 4.0,
            v_separation: 4.0,
            item_margin: 16.0,
            slots: Vec::new(),
            free: Vec::new(),
            root: None,
            item_count: 0,
            columns: vec![Column::default()],
            cursor: None,
            edited: None,
            reported_edit: None,
            editor: None,
            hovered: None,
            hovered_title: None,
            pressed_title: None,
            scroll: Vec2::ZERO,
            dragged_bar: None,
            last_click: None,
            rev: 0,
            measured_with: None,
            measured_for: None,
            cache: LayoutCache::default(),
        }
    }

    fn item(&self, id: TreeItemId) -> Option<&Item> {
        self.slots
            .get(id.index as usize)
            .filter(|s| s.generation == id.generation)?
            .item
            .as_ref()
    }

    fn item_mut(&mut self, id: TreeItemId) -> Option<&mut Item> {
        self.slots
            .get_mut(id.index as usize)
            .filter(|s| s.generation == id.generation)?
            .item
            .as_mut()
    }

    fn cell(&self, id: TreeItemId, column: usize) -> Option<&Cell> {
        self.item(id)?.cells.get(column)
    }

    fn cell_mut(&mut self, id: TreeItemId, column: usize) -> Option<&mut Cell> {
        self.item_mut(id)?.cells.get_mut(column)
    }

    /// Creates an item under `parent`, before its child number `index` or at
    /// the end (Godot's `create_item`). With no parent it becomes the root of
    /// an empty tree, or else a child of the root. A parent that is gone gives
    /// [`TreeItemId::NONE`].
    pub fn create_item(&mut self, parent: Option<TreeItemId>, index: Option<usize>) -> TreeItemId {
        let parent = parent.or(self.root);
        if parent.is_some_and(|p| self.item(p).is_none()) {
            log::warn!("Tree::create_item: the parent item does not exist");
            return TreeItemId::NONE;
        }
        let item = Item {
            parent: None,
            first: None,
            last: None,
            prev: None,
            next: None,
            child_count: 0,
            collapsed: false,
            visible: true,
            disable_folding: false,
            custom_minimum_height: 0.0,
            cells: vec![Cell::default(); self.columns.len()],
        };
        let index_in_slots = self.free.pop().unwrap_or_else(|| {
            self.slots.push(Slot {
                generation: 1,
                item: None,
            });
            self.slots.len() as u32 - 1
        });
        let slot = &mut self.slots[index_in_slots as usize];
        slot.item = Some(item);
        let id = TreeItemId {
            index: index_in_slots,
            generation: slot.generation,
        };
        self.item_count += 1;
        self.rev += 1;
        match parent {
            Some(p) => {
                let before = index.and_then(|i| self.child(p, i));
                self.link(id, p, before);
            }
            None => self.root = Some(id),
        }
        id
    }

    /// Creates an item at the end of `parent`'s children (or as
    /// [`Tree::create_item`] does without a parent) and sets the text of its
    /// first columns.
    pub fn add_item<S: Into<String>>(
        &mut self,
        parent: Option<TreeItemId>,
        texts: impl IntoIterator<Item = S>,
    ) -> TreeItemId {
        let id = self.create_item(parent, None);
        for (column, text) in texts.into_iter().enumerate() {
            self.set_text(id, column, text);
        }
        id
    }

    /// Puts an unlinked item under `parent`, before its child `before` (or last).
    fn link(&mut self, id: TreeItemId, parent: TreeItemId, before: Option<TreeItemId>) {
        let p = self.item_mut(parent).expect("the parent exists");
        p.child_count += 1;
        let prev = match before {
            Some(b) => {
                let b = self.item_mut(b).expect("a child of the parent");
                b.prev.replace(id)
            }
            None => p.last.replace(id),
        };
        match prev {
            Some(prev) => self.item_mut(prev).expect("linked").next = Some(id),
            None => self.item_mut(parent).expect("the parent exists").first = Some(id),
        }
        let item = self.item_mut(id).expect("just created");
        (item.parent, item.prev, item.next) = (Some(parent), prev, before);
        self.rev += 1;
    }

    /// Takes an item (with its children) out of its parent's list.
    fn unlink(&mut self, id: TreeItemId) {
        let item = self.item_mut(id).expect("checked");
        let (parent, prev, next) = (item.parent.take(), item.prev.take(), item.next.take());
        if let Some(prev) = prev {
            self.item_mut(prev).expect("linked").next = next;
        }
        if let Some(next) = next {
            self.item_mut(next).expect("linked").prev = prev;
        }
        if let Some(p) = parent.and_then(|p| self.item_mut(p)) {
            p.child_count -= 1;
            if p.first == Some(id) {
                p.first = next;
            }
            if p.last == Some(id) {
                p.last = prev;
            }
        }
        self.rev += 1;
    }

    /// Removes an item and everything below it (Godot's `TreeItem.free()`).
    /// Their ids stay invalid.
    pub fn remove_item(&mut self, id: TreeItemId) {
        if self.item(id).is_none() {
            return;
        }
        self.unlink(id);
        if self.root == Some(id) {
            self.root = None;
        }
        let mut stack = vec![id];
        while let Some(at) = stack.pop() {
            let slot = &mut self.slots[at.index as usize];
            let Some(item) = slot.item.take() else {
                continue;
            };
            // 31 bits, so that ids are positive integers; never 0.
            slot.generation = (slot.generation % 0x7fff_ffff) + 1;
            self.free.push(at.index);
            self.item_count -= 1;
            stack.extend(item.first);
            // The removed item's own siblings are already unlinked.
            stack.extend(item.next);
        }
        let gone = |id: TreeItemId| self.item(id).is_none();
        let cursor_gone = self.cursor.is_some_and(|c| gone(c.0));
        let edited_gone = self.edited.is_some_and(|c| gone(c.0));
        if cursor_gone {
            self.cursor = None;
        }
        if edited_gone {
            self.edited = None;
            self.editor = None;
        }
        self.hovered = None;
        self.last_click = None;
    }

    /// Removes every item (Godot's `clear`). Columns stay.
    pub fn clear(&mut self) {
        if let Some(root) = self.root {
            self.remove_item(root);
        }
        self.scroll = Vec2::ZERO;
    }

    /// True if `id` is `ancestor` or somewhere below it.
    fn is_in_branch(&self, id: TreeItemId, ancestor: TreeItemId) -> bool {
        let mut at = Some(id);
        while let Some(a) = at {
            if a == ancestor {
                return true;
            }
            at = self.parent(a);
        }
        false
    }

    /// Moves an item (with its children) right before `other`. Returns false,
    /// changing nothing, if `other` is the root or inside the item's own branch.
    pub fn move_before(&mut self, id: TreeItemId, other: TreeItemId) -> bool {
        let Some(parent) = self.can_move(id, other).and_then(|_| self.parent(other)) else {
            return false;
        };
        self.unlink(id);
        self.link(id, parent, Some(other));
        true
    }

    /// Moves an item right after `other`, like [`Tree::move_before`].
    pub fn move_after(&mut self, id: TreeItemId, other: TreeItemId) -> bool {
        let Some(parent) = self.can_move(id, other).and_then(|_| self.parent(other)) else {
            return false;
        };
        self.unlink(id);
        let before = self.next(other);
        self.link(id, parent, before);
        true
    }

    /// Moves an item under `parent`, before its child number `index` (counted
    /// without the item) or at the end. Returns false, changing nothing, if
    /// `parent` is inside the item's own branch.
    pub fn move_to_parent(
        &mut self,
        id: TreeItemId,
        parent: TreeItemId,
        index: Option<usize>,
    ) -> bool {
        if self.can_move(id, parent).is_none() {
            return false;
        }
        self.unlink(id);
        let before = index.and_then(|i| self.child(parent, i));
        self.link(id, parent, before);
        true
    }

    /// `Some` if both items exist and `to` is not in the branch of `id`.
    fn can_move(&self, id: TreeItemId, to: TreeItemId) -> Option<()> {
        self.item(id)?;
        self.item(to)?;
        (!self.is_in_branch(to, id)).then_some(())
    }

    /// Whether the item still exists.
    pub fn is_valid(&self, id: TreeItemId) -> bool {
        self.item(id).is_some()
    }

    /// How many items there are, shown or not.
    pub fn item_count(&self) -> usize {
        self.item_count
    }

    /// The root item (Godot's `get_root`).
    pub fn root(&self) -> Option<TreeItemId> {
        self.root
    }

    pub fn parent(&self, id: TreeItemId) -> Option<TreeItemId> {
        self.item(id)?.parent
    }

    pub fn first_child(&self, id: TreeItemId) -> Option<TreeItemId> {
        self.item(id)?.first
    }

    /// The next sibling (Godot's `get_next`).
    pub fn next(&self, id: TreeItemId) -> Option<TreeItemId> {
        self.item(id)?.next
    }

    /// The previous sibling (Godot's `get_prev`).
    pub fn prev(&self, id: TreeItemId) -> Option<TreeItemId> {
        self.item(id)?.prev
    }

    pub fn child_count(&self, id: TreeItemId) -> usize {
        self.item(id).map_or(0, |i| i.child_count)
    }

    pub fn child(&self, id: TreeItemId, index: usize) -> Option<TreeItemId> {
        self.siblings(self.first_child(id)).nth(index)
    }

    pub fn children(&self, id: TreeItemId) -> Vec<TreeItemId> {
        self.siblings(self.first_child(id)).collect()
    }

    /// The item's place among its siblings (Godot's `get_index`).
    pub fn index(&self, id: TreeItemId) -> usize {
        std::iter::successors(self.prev(id), |&i| self.prev(i)).count()
    }

    /// An item and the siblings after it.
    fn siblings(&self, from: Option<TreeItemId>) -> impl Iterator<Item = TreeItemId> {
        std::iter::successors(from, |&i| self.next(i))
    }

    /// The next item from top to bottom, shown or not (Godot's `get_next_in_tree`).
    pub fn next_in_tree(&self, id: TreeItemId) -> Option<TreeItemId> {
        if let Some(c) = self.first_child(id) {
            return Some(c);
        }
        std::iter::successors(Some(id), |&i| self.parent(i)).find_map(|i| self.next(i))
    }

    /// Every item from top to bottom.
    fn walk(&self) -> Vec<TreeItemId> {
        std::iter::successors(self.root, |&i| self.next_in_tree(i)).collect()
    }

    /// The row below a shown item (Godot's `get_next_visible`); with `wrap` the
    /// last one is followed by the first.
    pub fn next_visible(&self, id: TreeItemId, wrap: bool) -> Option<TreeItemId> {
        let l = self.layout();
        let i = l.row(id)? + 1;
        let i = if wrap { i % l.rows.len() } else { i };
        Some(l.rows.get(i)?.id)
    }

    /// The row above a shown item (Godot's `get_prev_visible`).
    pub fn prev_visible(&self, id: TreeItemId, wrap: bool) -> Option<TreeItemId> {
        let l = self.layout();
        match l.row(id)? {
            0 if wrap => Some(l.rows.last()?.id),
            0 => None,
            i => Some(l.rows[i - 1].id),
        }
    }

    // ------------------------------------------------------------------
    // Item settings
    // ------------------------------------------------------------------

    pub fn is_collapsed(&self, id: TreeItemId) -> bool {
        self.item(id).is_some_and(|i| i.collapsed)
    }

    /// Folds or unfolds an item, without a signal (see
    /// [`SceneTree::set_tree_item_collapsed`]).
    pub fn set_collapsed(&mut self, id: TreeItemId, collapsed: bool) {
        self.fold(id, collapsed, &mut Vec::new());
    }

    /// Folds an item without moving the cursor, for loading a tree as saved.
    #[cfg(feature = "scene")]
    pub(crate) fn set_collapsed_quietly(&mut self, id: TreeItemId, collapsed: bool) {
        if let Some(i) = self.item_mut(id) {
            i.collapsed = collapsed;
            self.rev += 1;
        }
    }

    /// Folds or unfolds an item and everything below it.
    pub fn set_collapsed_recursive(&mut self, id: TreeItemId, collapsed: bool) {
        self.fold_recursive(id, collapsed, &mut Vec::new());
    }

    /// Unfolds everything above an item so that it shows (Godot's `uncollapse_tree`).
    pub fn uncollapse_tree(&mut self, id: TreeItemId) {
        self.unfold_ancestors(id, &mut Vec::new());
    }

    fn fold(&mut self, id: TreeItemId, collapsed: bool, out: &mut Signals) {
        let Some(item) = self.item_mut(id).filter(|i| i.collapsed != collapsed) else {
            return;
        };
        item.collapsed = collapsed;
        self.rev += 1;
        // The cursor does not stay on a row that is folded away.
        if let Some((cursor, column)) = self.cursor
            && collapsed
            && cursor != id
            && self.is_in_branch(cursor, id)
            && !(self.hide_root && self.root == Some(id))
        {
            if self.select_mode == TreeSelectMode::Multi {
                self.cursor = Some((id, column));
                out.push(("cell_selected", vec![]));
            } else {
                self.select_single(id, column, out);
            }
        }
        out.push(("item_collapsed", vec![id.into()]));
    }

    fn fold_recursive(&mut self, id: TreeItemId, collapsed: bool, out: &mut Signals) {
        for i in self.branch(id) {
            self.fold(i, collapsed, out);
        }
    }

    fn unfold_ancestors(&mut self, id: TreeItemId, out: &mut Signals) {
        let mut at = self.parent(id);
        while let Some(a) = at {
            self.fold(a, false, out);
            at = self.parent(a);
        }
    }

    /// An item and everything below it, from top to bottom.
    fn branch(&self, id: TreeItemId) -> Vec<TreeItemId> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(i) = stack.pop() {
            if let Some(item) = self.item(i) {
                out.push(i);
                stack.extend(std::iter::successors(item.last, |&c| self.prev(c)));
            }
        }
        out
    }

    pub fn is_item_visible(&self, id: TreeItemId) -> bool {
        self.item(id).is_some_and(|i| i.visible)
    }

    /// Hides or shows an item with its children (Godot's `TreeItem.visible`).
    pub fn set_item_visible(&mut self, id: TreeItemId, visible: bool) {
        if let Some(i) = self.item_mut(id) {
            i.visible = visible;
            self.rev += 1;
        }
    }

    /// Whether the item has a row: it is visible and nothing above it is
    /// hidden or folded (it may still be scrolled away).
    pub fn is_visible_in_tree(&self, id: TreeItemId) -> bool {
        self.layout().row(id).is_some()
    }

    pub fn is_folding_disabled(&self, id: TreeItemId) -> bool {
        self.item(id).is_some_and(|i| i.disable_folding)
    }

    /// Takes the item's fold arrow away (Godot's `disable_folding`).
    pub fn set_disable_folding(&mut self, id: TreeItemId, disable: bool) {
        if let Some(i) = self.item_mut(id) {
            i.disable_folding = disable;
            self.rev += 1;
        }
    }

    pub fn custom_minimum_height(&self, id: TreeItemId) -> f32 {
        self.item(id).map_or(0.0, |i| i.custom_minimum_height)
    }

    pub fn set_custom_minimum_height(&mut self, id: TreeItemId, height: f32) {
        if let Some(i) = self.item_mut(id) {
            i.custom_minimum_height = height.max(0.0);
            self.rev += 1;
        }
    }

    /// Whether the player can fold the item: it has a fold arrow.
    fn can_fold(&self, id: TreeItemId) -> bool {
        !self.hide_folding
            && self.item(id).is_some_and(|i| {
                !i.disable_folding && self.siblings(i.first).any(|c| self.is_item_visible(c))
            })
    }

    // ------------------------------------------------------------------
    // Cells
    // ------------------------------------------------------------------

    pub fn text(&self, item: TreeItemId, column: usize) -> &str {
        self.cell(item, column).map_or("", |c| &c.text)
    }

    pub fn set_text(&mut self, item: TreeItemId, column: usize, text: impl Into<String>) {
        let text = text.into();
        if let Some(c) = self.cell_mut(item, column)
            && c.text != text
        {
            c.text = text;
            c.measured = None;
            self.rev += 1;
        }
    }

    cell_field!(cell_mode, set_cell_mode, mode: TreeCellMode, resizes);
    cell_field!(
        /// Whether the player can edit the text or toggle the check box.
        is_editable,
        set_editable,
        editable: bool
    );
    cell_field!(is_selectable, set_selectable, selectable: bool);
    cell_field!(
        custom_color,
        /// Text color of the cell; `None` for the tree's own.
        set_custom_color,
        color: Option<Color>
    );
    cell_field!(
        custom_bg_color,
        /// Fills the cell's background.
        set_custom_bg_color,
        bg_color: Option<Color>
    );
    cell_field!(text_alignment, set_text_alignment, align: HAlign);
    cell_field!(icon, set_icon, icon: Option<TextureId>, resizes);
    cell_field!(
        icon_region,
        /// The part of the texture the icon shows, `[u0, v0, u1, v1]`.
        set_icon_region,
        icon_region: [f32; 4],
        resizes
    );
    cell_field!(
        icon_max_width,
        /// Icons wider than this are scaled down; 0 for no limit.
        set_icon_max_width,
        icon_max_width: f32,
        resizes
    );
    cell_field!(icon_modulate, set_icon_modulate, icon_modulate: Color);

    /// The value kept with a cell for the game's own use (`Nil` if none).
    pub fn metadata(&self, item: TreeItemId, column: usize) -> &Variant {
        self.cell(item, column)
            .map_or(&Variant::Nil, |c| &c.metadata)
    }

    pub fn set_metadata(&mut self, item: TreeItemId, column: usize, value: impl Into<Variant>) {
        if let Some(c) = self.cell_mut(item, column) {
            c.metadata = value.into();
        }
    }

    pub fn is_checked(&self, item: TreeItemId, column: usize) -> bool {
        self.cell(item, column).is_some_and(|c| c.checked)
    }

    /// Checks or unchecks a cell; it is no longer indeterminate.
    pub fn set_checked(&mut self, item: TreeItemId, column: usize, checked: bool) {
        if let Some(c) = self.cell_mut(item, column) {
            c.checked = checked;
            c.indeterminate = false;
        }
    }

    pub fn is_indeterminate(&self, item: TreeItemId, column: usize) -> bool {
        self.cell(item, column).is_some_and(|c| c.indeterminate)
    }

    /// Shows the box half checked; an indeterminate cell is not checked.
    pub fn set_indeterminate(&mut self, item: TreeItemId, column: usize, indeterminate: bool) {
        if let Some(c) = self.cell_mut(item, column)
            && c.indeterminate != indeterminate
        {
            c.indeterminate = indeterminate;
            c.checked = false;
        }
    }

    /// Gives an item's check to everything below it, and makes each item above
    /// checked, unchecked or indeterminate after its children (Godot's
    /// `propagate_check`). Returns the items it went through, in Godot's order.
    /// See [`SceneTree::propagate_tree_check`] for the signals.
    pub fn propagate_check(&mut self, item: TreeItemId, column: usize) -> Vec<TreeItemId> {
        if self.cell(item, column).is_none() {
            return Vec::new();
        }
        let checked = self.is_checked(item, column);
        let mut out = self.branch(item);
        for &i in &out[1..] {
            self.set_checked(i, column, checked);
        }
        let mut at = self.parent(item);
        while let Some(p) = at {
            let (mut any_on, mut any_off) = (false, false);
            for c in self.children(p) {
                let half = self.is_indeterminate(c, column);
                any_on |= half || self.is_checked(c, column);
                any_off |= half || !self.is_checked(c, column);
            }
            if any_on && any_off {
                self.set_indeterminate(p, column, true);
            } else {
                self.set_checked(p, column, any_on);
            }
            out.push(p);
            at = self.parent(p);
        }
        out
    }

    // ------------------------------------------------------------------
    // Columns
    // ------------------------------------------------------------------

    pub fn columns(&self) -> usize {
        self.columns.len()
    }

    /// Changes the number of columns (at least 1), keeping the cells of the
    /// ones that stay.
    pub fn set_columns(&mut self, columns: usize) {
        let n = columns.max(1);
        self.columns.resize_with(n, Column::default);
        for item in self.slots.iter_mut().filter_map(|s| s.item.as_mut()) {
            item.cells.resize_with(n, Cell::default);
        }
        if let Some((item, column)) = self.cursor
            && column >= n
        {
            // The cursor stays on its item; in single mode it is the selection.
            self.cursor = Some((item, n - 1));
            if self.select_mode == TreeSelectMode::Single {
                self.cursor = None;
                self.set_selected(item, n - 1);
            }
        }
        if self.edited.is_some_and(|(_, c)| c >= n) {
            self.edited = None;
            self.editor = None;
        }
        (self.hovered, self.hovered_title, self.pressed_title) = (None, None, None);
        self.rev += 1;
    }

    fn change_column(&mut self, column: usize, f: impl FnOnce(&mut Column)) {
        if let Some(c) = self.columns.get_mut(column) {
            f(c);
            self.rev += 1;
        }
    }

    pub fn column_title(&self, column: usize) -> &str {
        self.columns.get(column).map_or("", |c| &c.title)
    }

    /// Sets a column's title; they show with `column_titles_visible`.
    pub fn set_column_title(&mut self, column: usize, title: impl Into<String>) {
        self.change_column(column, |c| {
            c.title = title.into();
            c.title_width = None;
        });
    }

    /// `Center` unless set.
    pub fn column_title_alignment(&self, column: usize) -> HAlign {
        self.columns
            .get(column)
            .map_or(HAlign::Center, |c| c.title_alignment)
    }

    pub fn set_column_title_alignment(&mut self, column: usize, align: HAlign) {
        self.change_column(column, |c| c.title_alignment = align);
    }

    pub fn is_column_expanding(&self, column: usize) -> bool {
        self.columns.get(column).is_some_and(|c| c.expand)
    }

    /// Whether the column takes a share of the space left over (on at first).
    pub fn set_column_expand(&mut self, column: usize, expand: bool) {
        self.change_column(column, |c| c.expand = expand);
    }

    pub fn column_expand_ratio(&self, column: usize) -> u32 {
        self.columns.get(column).map_or(1, |c| c.expand_ratio)
    }

    /// The column's part of the space expanding columns share.
    pub fn set_column_expand_ratio(&mut self, column: usize, ratio: u32) {
        self.change_column(column, |c| c.expand_ratio = ratio);
    }

    pub fn column_custom_minimum_width(&self, column: usize) -> f32 {
        self.columns
            .get(column)
            .map_or(0.0, |c| c.custom_minimum_width)
    }

    pub fn set_column_custom_minimum_width(&mut self, column: usize, width: f32) {
        self.change_column(column, |c| c.custom_minimum_width = width.max(0.0));
    }

    pub fn is_column_clipping_content(&self, column: usize) -> bool {
        self.columns.get(column).is_some_and(|c| c.clip_content)
    }

    /// Lets the column get narrower than its widest cell, cutting texts off.
    /// Off at first: the tree scrolls sideways instead.
    pub fn set_column_clip_content(&mut self, column: usize, clip: bool) {
        self.change_column(column, |c| c.clip_content = clip);
    }

    /// A column's width in pixels.
    pub fn column_width(&self, column: usize) -> f32 {
        self.layout().columns.get(column).map_or(0.0, |c| c.1)
    }

    // ------------------------------------------------------------------
    // Selection
    // ------------------------------------------------------------------

    /// The current item: the selected one, or in multi mode the one with the
    /// cursor, selected or not (Godot's `get_selected`).
    pub fn selected(&self) -> Option<TreeItemId> {
        self.cursor.map(|c| c.0)
    }

    /// The current column (0 in row mode).
    pub fn selected_column(&self) -> Option<usize> {
        self.cursor.map(|c| c.1)
    }

    pub fn is_selected(&self, item: TreeItemId, column: usize) -> bool {
        self.cell(item, column).is_some_and(|c| c.selected)
    }

    fn is_any_selected(&self, item: TreeItemId) -> bool {
        self.item(item)
            .is_some_and(|i| i.cells.iter().any(|c| c.selected))
    }

    /// Items with a selected cell, from top to bottom.
    pub fn selected_items(&self) -> Vec<TreeItemId> {
        let mut all = self.walk();
        all.retain(|&i| self.is_any_selected(i));
        all
    }

    /// The next item with a selected cell after `from`, or the first
    /// (Godot's `get_next_selected`).
    pub fn next_selected(&self, from: Option<TreeItemId>) -> Option<TreeItemId> {
        let start = match from {
            Some(f) => self.next_in_tree(f),
            None => self.root,
        };
        std::iter::successors(start, |&i| self.next_in_tree(i)).find(|&i| self.is_any_selected(i))
    }

    /// Selects a cell (or the row, in row mode) and nothing else, without
    /// signals (see [`SceneTree::set_tree_selected`]).
    pub fn set_selected(&mut self, item: TreeItemId, column: usize) {
        self.select_single(item, column, &mut Vec::new());
    }

    /// Adds a cell to the selection of a multi-select tree; in other modes the
    /// same as [`Tree::set_selected`] (Godot's `TreeItem.select`).
    pub fn select(&mut self, item: TreeItemId, column: usize) {
        if self.select_mode != TreeSelectMode::Multi {
            self.set_selected(item, column);
        } else if let Some(c) = self.cell_mut(item, column).filter(|c| c.selectable) {
            c.selected = true;
            self.cursor = Some((item, column));
        }
    }

    /// Takes a cell (or the row, in row mode) out of the selection.
    pub fn deselect(&mut self, item: TreeItemId, column: usize) {
        let mode = self.select_mode;
        let Some(i) = self.item_mut(item) else {
            return;
        };
        for (n, c) in i.cells.iter_mut().enumerate() {
            c.selected &= mode != TreeSelectMode::Row && n != column;
        }
        if mode != TreeSelectMode::Multi && !self.is_any_selected(item) {
            self.cursor = self.cursor.filter(|c| c.0 != item);
        }
    }

    /// Clears the selection and the cursor (Godot's `deselect_all`).
    pub fn deselect_all(&mut self) {
        for item in self.slots.iter_mut().filter_map(|s| s.item.as_mut()) {
            for c in &mut item.cells {
                c.selected = false;
            }
        }
        self.cursor = None;
    }

    /// Whether the keyboard can stop at a row: at any selectable cell in row
    /// mode, else at the cell of `column`.
    fn can_select(&self, item: TreeItemId, column: usize) -> bool {
        match self.select_mode {
            TreeSelectMode::Row => self
                .item(item)
                .is_some_and(|i| i.cells.iter().any(|c| c.selectable)),
            _ => self.cell(item, column).is_some_and(|c| c.selectable),
        }
    }

    /// Selects one cell (or row) and deselects the rest, collecting signals.
    fn select_single(&mut self, id: TreeItemId, column: usize, out: &mut Signals) {
        if !self.can_select(id, column) {
            return;
        }
        let reselect = self.allow_reselect;
        match self.select_mode {
            TreeSelectMode::Row => {
                let was = self.is_any_selected(id);
                self.deselect_all();
                for c in &mut self.item_mut(id).expect("checked").cells {
                    c.selected = c.selectable;
                }
                self.cursor = Some((id, 0));
                if !was || reselect {
                    out.push(("item_selected", vec![]));
                }
            }
            TreeSelectMode::Single => {
                let was = self.is_selected(id, column);
                self.deselect_all();
                self.cell_mut(id, column).expect("checked").selected = true;
                self.cursor = Some((id, column));
                if !was || reselect {
                    out.push(("cell_selected", vec![]));
                    out.push(("item_selected", vec![]));
                }
            }
            TreeSelectMode::Multi => {
                let moved = self.cursor != Some((id, column));
                self.cursor = Some((id, column));
                for i in self.walk() {
                    for (n, c) in self
                        .item_mut(i)
                        .expect("walked")
                        .cells
                        .iter_mut()
                        .enumerate()
                    {
                        let target = i == id && n == column;
                        let was = std::mem::replace(&mut c.selected, target);
                        if target && (!was || reselect) {
                            out.push(("cell_selected", vec![]));
                            out.push(multi_selected(i, n, true));
                        } else if target && moved {
                            out.push(("cell_selected", vec![]));
                        } else if !target && was {
                            out.push(multi_selected(i, n, false));
                        }
                    }
                }
            }
        }
    }

    /// Adds every selectable cell of the rows from the cursor to `id`, or
    /// selects only the clicked cell if the cursor's row does not show.
    fn select_range(&mut self, id: TreeItemId, column: usize, out: &mut Signals) {
        let l = self.layout();
        let ends = self.cursor.and_then(|c| l.row(c.0)).zip(l.row(id));
        let Some((a, b)) = ends else {
            return self.select_single(id, column, out);
        };
        for row in &l.rows[a.min(b)..=a.max(b)] {
            let item = self.item_mut(row.id).expect("shown");
            for (n, c) in item.cells.iter_mut().enumerate() {
                if c.selectable && !c.selected {
                    c.selected = true;
                    out.push(multi_selected(row.id, n, true));
                }
            }
        }
    }

    /// Adds a cell to the selection or takes it out, moving the cursor there.
    fn toggle_selected(&mut self, id: TreeItemId, column: usize, out: &mut Signals) {
        if let Some(c) = self.cell_mut(id, column).filter(|c| c.selectable) {
            c.selected = !c.selected;
            out.push(multi_selected(id, column, c.selected));
            self.cursor = Some((id, column));
        }
    }

    // ------------------------------------------------------------------
    // Editing
    // ------------------------------------------------------------------

    /// The item edited last, or being edited (Godot's `get_edited`). While
    /// `item_edited` is handled, the item that signal is about.
    pub fn edited(&self) -> Option<TreeItemId> {
        self.edited_cell().map(|e| e.0)
    }

    pub fn edited_column(&self) -> Option<usize> {
        self.edited_cell().map(|e| e.1)
    }

    fn edited_cell(&self) -> Option<(TreeItemId, usize)> {
        match self.reported_edit {
            // Another handler may have removed it.
            Some((item, column)) => self.cell(item, column).map(|_| (item, column)),
            None => self.edited,
        }
    }

    /// The line editor over the cell being edited, if any.
    pub fn editor(&self) -> Option<&LineEdit> {
        self.editor.as_deref()
    }

    /// The same, to change its look or `max_length` while editing.
    pub fn editor_mut(&mut self) -> Option<&mut LineEdit> {
        self.editor.as_deref_mut()
    }

    /// Edits a cell as if clicked: opens the line editor over a text, or
    /// toggles a check box. False if the cell can't be edited.
    fn edit(&mut self, id: TreeItemId, column: usize, force: bool, out: &mut Signals) -> bool {
        let Some(c) = self.cell(id, column).filter(|c| c.editable || force) else {
            return false;
        };
        match c.mode {
            TreeCellMode::Icon => return false,
            TreeCellMode::Check => {
                let on = !c.checked;
                self.set_checked(id, column, on);
                (self.edited, self.reported_edit) = (Some((id, column)), None);
                out.push(item_edited(id, column));
            }
            TreeCellMode::String => {
                if self.layout().row(id).is_none() {
                    return false;
                }
                let mut e = LineEdit::new(Vec2::ZERO);
                e.text = one_line(self.text(id, column));
                e.font = self.font;
                e.font_size = self.font_size;
                e.editing = true;
                e.select_all();
                (self.edited, self.reported_edit) = (Some((id, column)), None);
                self.editor = Some(Box::new(e));
                self.show_cell(id, Some(column), false);
                let rect = self.editor_rect(&self.layout());
                if let (Some(e), Some(r)) = (&mut self.editor, rect) {
                    e.size = r.size;
                }
            }
        }
        true
    }

    /// Closes the line editor, keeping what was typed.
    fn commit_edit(&mut self, out: &mut Signals) {
        if let (Some(e), Some((id, column))) = (self.editor.take(), self.edited) {
            // Line breaks the editor could not show stay if nothing was typed.
            if e.text() != one_line(self.text(id, column)) {
                self.set_text(id, column, e.text());
            }
            out.push(item_edited(id, column));
        }
    }

    // ------------------------------------------------------------------
    // Layout
    // ------------------------------------------------------------------

    /// Height of a row's text or check box, without the separation.
    fn line_height(&self) -> f32 {
        (self.font_size * 1.4).round()
    }

    fn check_size(&self) -> f32 {
        (self.line_height() + self.v_separation - 8.0).clamp(12.0, 22.0)
    }

    fn fonts_key(&self) -> MeasuredWith {
        (
            self.font,
            self.font_size,
            self.title_font,
            self.title_font_size,
        )
    }

    fn layout_key(&self) -> LayoutKey {
        LayoutKey {
            rev: self.rev,
            size: self.size,
            margins: self.stylebox.content_margins,
            fonts: self.fonts_key(),
            separation: Vec2::new(self.h_separation, self.v_separation),
            item_margin: self.item_margin,
            flags: [
                self.hide_root,
                self.hide_folding,
                self.column_titles_visible,
                self.scroll_horizontal_enabled,
                self.scroll_vertical_enabled,
            ],
        }
    }

    fn layout(&self) -> Rc<Layout> {
        let key = self.layout_key();
        let mut cache = self.cache.0.borrow_mut();
        match &*cache {
            Some(l) if l.key == key => l.clone(),
            _ => cache.insert(Rc::new(self.build_layout(key))).clone(),
        }
    }

    /// The items that have a row, from top to bottom, and their depths.
    fn shown_items(&self) -> Vec<(TreeItemId, usize)> {
        let mut out = Vec::new();
        let mut depth = 0usize;
        let mut at = match self.root {
            Some(r) if self.hide_root && self.is_item_visible(r) => self.first_child(r),
            root => root,
        };
        while let Some(id) = at {
            let item = self.item(id).expect("linked");
            if item.visible {
                out.push((id, depth));
                if !item.collapsed && item.first.is_some() {
                    at = item.first;
                    depth += 1;
                    continue;
                }
            }
            // The next sibling, or that of the closest item above with one.
            let mut from = Some(id);
            at = None;
            while let Some(f) = from {
                at = self.next(f);
                if at.is_some() {
                    break;
                }
                from = self.parent(f);
                depth = depth.saturating_sub(1);
            }
        }
        out
    }

    fn build_layout(&self, key: LayoutKey) -> Layout {
        let n = self.columns.len();
        let line = self.line_height();

        // The narrowest each column can be.
        let mut widths: Vec<f32> = self
            .columns
            .iter()
            .map(|c| {
                if !self.column_titles_visible {
                    return c.custom_minimum_width;
                }
                let title = c.title_width.unwrap_or(0.0) + 2.0 * TITLE_PAD;
                c.custom_minimum_width.max(title.ceil())
            })
            .collect();

        let shown = self.shown_items();
        let mut rows = Vec::with_capacity(shown.len());
        let mut row_of = vec![u32::MAX; self.slots.len()];
        let mut y = 0.0;
        for (id, depth) in shown {
            let item = self.item(id).expect("shown");
            let mut height = line.max(item.custom_minimum_height);
            for (i, c) in item.cells.iter().enumerate() {
                let m = c.measured.unwrap_or_default();
                height = height.max(m.icon.y.ceil());
                if c.mode != TreeCellMode::Icon {
                    height = height.max((line + m.more_lines).ceil());
                }
                if !self.columns[i].clip_content {
                    widths[i] = widths[i].max(self.cell_width(item, i, depth).ceil());
                }
            }
            height += self.v_separation;
            row_of[id.index as usize] = rows.len() as u32;
            rows.push(Row {
                id,
                depth,
                y,
                height,
            });
            y += height;
        }

        let [left, top, right, bottom] = self.stylebox.content_margins.unwrap_or_default();
        let inner = (self.size - Vec2::new(left + right, top + bottom)).max(Vec2::ZERO);
        let title_height = if self.column_titles_visible {
            ((self.title_font_size * 1.4).round() + 8.0).min(inner.y)
        } else {
            0.0
        };
        // Each bar takes room the other axis may then miss.
        let mut view = inner - Vec2::new(0.0, title_height);
        let needed: f32 = widths.iter().sum();
        let (mut h, mut v) = (false, false);
        for _ in 0..2 {
            if !v && self.scroll_vertical_enabled && y > view.y + 0.5 {
                v = true;
                view.x -= BAR;
            }
            if !h && self.scroll_horizontal_enabled && needed > view.x + 0.5 {
                h = true;
                view.y -= BAR;
            }
        }
        let view = view.max(Vec2::ZERO);

        // Expanding columns share what is left, by ratio.
        let free = (view.x - needed).max(0.0);
        let ratios: f32 = self
            .columns
            .iter()
            .filter(|c| c.expand)
            .map(|c| c.expand_ratio as f32)
            .sum();
        let mut x = 0.0;
        let mut columns = Vec::with_capacity(n);
        for (c, w) in self.columns.iter().zip(widths) {
            let share = if c.expand && ratios > 0.0 {
                free * (c.expand_ratio as f32 / ratios)
            } else {
                0.0
            };
            // Whole pixels, without losing any over the columns.
            let end = (x + w + share).round();
            columns.push((x, end - x));
            x = end;
        }
        Layout {
            key,
            rows,
            row_of,
            columns,
            content: Vec2::new(x, y),
            view: Rect2::new(Vec2::new(left, top + title_height), view),
            titles: Rect2::new(Vec2::new(left, top), Vec2::new(inner.x, title_height)),
        }
    }

    /// Where a cell's content starts, from the left of its column.
    fn lead(&self, item: &Item, column: usize, depth: usize) -> f32 {
        if column > 0 {
            return self.h_separation;
        }
        let own = if self.hide_folding || item.disable_folding {
            self.h_separation
        } else {
            self.item_margin
        };
        depth as f32 * self.item_margin + own
    }

    /// The room a cell needs to show everything.
    fn cell_width(&self, item: &Item, column: usize, depth: usize) -> f32 {
        let c = &item.cells[column];
        let m = c.measured.unwrap_or_default();
        let sep = self.h_separation;
        let mut w = self.lead(item, column, depth) + sep;
        if c.mode == TreeCellMode::Check {
            w += self.check_size() + sep;
        }
        if m.icon.x > 0.0 {
            w += m.icon.x + sep;
        }
        if c.mode != TreeCellMode::Icon {
            w += m.text_width;
        }
        w
    }

    /// Whether [`Tree::measure`] has something to do.
    fn needs_measuring(&self) -> bool {
        self.measured_for.as_ref() != Some(&self.layout_key())
    }

    /// Finds the size of shown texts and icons that changed.
    fn measure(&mut self, fonts: &mut crate::Fonts, textures: &crate::Textures) {
        let key = self.fonts_key();
        let mut changed = false;
        if self.measured_with != Some(key) {
            for item in self.slots.iter_mut().filter_map(|s| s.item.as_mut()) {
                for c in &mut item.cells {
                    c.measured = None;
                }
            }
            for c in &mut self.columns {
                c.title_width = None;
            }
            self.measured_with = Some(key);
        }
        let (font, size, title_font, title_size) = key;
        for c in self.columns.iter_mut().filter(|c| c.title_width.is_none()) {
            c.title_width = Some(fonts.measure(title_font, &c.title, title_size).x);
            changed = true;
        }
        for (id, _) in self.shown_items() {
            for c in &mut self.item_mut(id).expect("shown").cells {
                if c.measured.is_some() {
                    continue;
                }
                let text = if c.text.is_empty() {
                    Vec2::ZERO
                } else {
                    fonts.measure(font, &c.text, size)
                };
                let lines = c.text.split('\n').count() as f32;
                let icon = c.icon.and_then(|t| textures.size(t)).map(|(w, h)| {
                    let [u0, v0, u1, v1] = c.icon_region;
                    let s = Vec2::new(w as f32 * (u1 - u0).abs(), h as f32 * (v1 - v0).abs());
                    if c.icon_max_width > 0.0 && s.x > c.icon_max_width {
                        s * (c.icon_max_width / s.x)
                    } else {
                        s
                    }
                });
                c.measured = Some(Measured {
                    text_width: text.x,
                    more_lines: text.y / lines * (lines - 1.0),
                    icon: icon.unwrap_or_default(),
                });
                changed = true;
            }
        }
        if changed {
            self.rev += 1;
        }
        self.measured_for = Some(self.layout_key());
    }

    /// The scroll offset, kept inside the content.
    fn offset(&self, l: &Layout) -> Vec2 {
        self.scroll.clamp(Vec2::ZERO, l.max_scroll())
    }

    /// How far it is scrolled, in pixels (Godot's `get_scroll`).
    pub fn scroll_offset(&self) -> Vec2 {
        self.offset(&self.layout())
    }

    pub fn set_scroll_offset(&mut self, offset: Vec2) {
        self.scroll = offset.clamp(Vec2::ZERO, self.layout().max_scroll());
    }

    /// Whether the horizontal and vertical scroll bars show.
    pub fn shows_bars(&self) -> (bool, bool) {
        let l = self.layout();
        (self.bar(&l, 0).is_some(), self.bar(&l, 1).is_some())
    }

    /// The track and grabber of the scroll bar of an axis, when it shows.
    fn bar(&self, l: &Layout, axis: usize) -> Option<(Rect2, Rect2)> {
        let enabled = [self.scroll_horizontal_enabled, self.scroll_vertical_enabled][axis];
        let (len, content) = (l.view.size[axis], l.content[axis]);
        if !enabled || len <= 0.0 || content <= len + 0.5 {
            return None;
        }
        let mut track = l.view;
        track.position[1 - axis] = l.view.end()[1 - axis];
        track.size[1 - axis] = BAR;
        let mut grabber = track;
        grabber.size[axis] = (len / content * len).max(BAR * 2.0).min(len);
        let t = self.offset(l)[axis] / (content - len);
        grabber.position[axis] += (len - grabber.size[axis]) * t;
        Some((track, grabber))
    }

    /// Where a row is, relative to the control: as wide as the columns, or the
    /// view if that is wider.
    fn row_rect(&self, l: &Layout, row: usize) -> Rect2 {
        let r = &l.rows[row];
        Rect2::new(
            l.view.position + Vec2::new(0.0, r.y) - self.offset(l),
            Vec2::new(l.content.x.max(l.view.size.x), r.height),
        )
    }

    fn column_rect(&self, l: &Layout, row: usize, column: usize) -> Rect2 {
        let r = self.row_rect(l, row);
        let (x, w) = l.columns[column];
        Rect2::new(
            r.position + Vec2::new(x, 0.0),
            Vec2::new(w, l.rows[row].height),
        )
    }

    fn cell_geometry(&self, l: &Layout, row: usize, column: usize) -> CellGeometry {
        let r = self.column_rect(l, row, column);
        let item = self.item(l.rows[row].id).expect("shown");
        let c = &item.cells[column];
        let sep = self.h_separation;
        let (left, right) = (r.position.x, r.end().x);
        let mut x = left + self.lead(item, column, l.rows[row].depth);
        // The highlight starts a little before the content.
        let start = if column > 0 {
            left
        } else {
            (x - sep).max(left)
        };
        let cell = Rect2::new(
            Vec2::new(start, r.position.y),
            Vec2::new((right - start).max(0.0), r.size.y),
        );
        let middle = |x: f32, size: Vec2| {
            let y = r.position.y + ((r.size.y - size.y) * 0.5).round();
            Rect2::new(Vec2::new(x, y), size)
        };
        let check = (c.mode == TreeCellMode::Check).then(|| {
            let s = self.check_size();
            let b = middle(x, Vec2::splat(s));
            x += s + sep;
            b
        });
        let size = c.measured.unwrap_or_default().icon;
        let icon = (size.x > 0.0).then(|| {
            if c.mode == TreeCellMode::Icon {
                return middle(
                    (x + (right - sep - x - size.x).max(0.0) * 0.5).round(),
                    size,
                );
            }
            let i = middle(x, size);
            x += size.x + sep;
            i
        });
        let text = Rect2::new(
            Vec2::new(x, r.position.y),
            Vec2::new((right - sep - x).max(0.0), r.size.y),
        );
        CellGeometry {
            cell,
            check,
            icon,
            text,
        }
    }

    /// The row and column at `at` (relative to the control).
    fn hit(&self, l: &Layout, at: Vec2) -> Option<(usize, usize)> {
        if !in_rect(&l.view, at) {
            return None;
        }
        let p = at - l.view.position + self.offset(l);
        let row = l
            .rows
            .partition_point(|r| r.y + r.height <= p.y)
            .min(l.rows.len());
        l.rows.get(row)?;
        let column = l.columns.iter().position(|&(x, w)| p.x < x + w)?;
        Some((row, column))
    }

    /// The title button at `at`.
    fn title_at(&self, l: &Layout, at: Vec2) -> Option<usize> {
        if !in_rect(&l.titles, at) {
            return None;
        }
        let x = at.x - l.view.position.x + self.offset(l).x;
        l.columns.iter().position(|&(cx, w)| x < cx + w)
    }

    /// The item at `position`, relative to the control (Godot's
    /// `get_item_at_position`).
    pub fn item_at_position(&self, position: Vec2) -> Option<TreeItemId> {
        let l = self.layout();
        self.hit(&l, position).map(|(row, _)| l.rows[row].id)
    }

    /// The column of the cell at `position` (Godot's `get_column_at_position`).
    pub fn column_at_position(&self, position: Vec2) -> Option<usize> {
        self.hit(&self.layout(), position).map(|(_, column)| column)
    }

    /// The rectangle of an item's row, or of one of its cells, relative to the
    /// control and scrolled (Godot's `get_item_area_rect`). `None` if the item
    /// is hidden or folded away.
    pub fn item_area_rect(&self, item: TreeItemId, column: Option<usize>) -> Option<Rect2> {
        let l = self.layout();
        let row = l.row(item)?;
        match column {
            Some(c) => (c < l.columns.len()).then(|| self.column_rect(&l, row, c)),
            None => Some(self.row_rect(&l, row)),
        }
    }

    /// Scrolls to an item's row, only as far as needed or with `center` to put
    /// it in the middle (Godot's `scroll_to_item`). A folded-away item needs
    /// [`Tree::uncollapse_tree`] first.
    pub fn scroll_to_item(&mut self, item: TreeItemId, center: bool) {
        self.show_cell(item, None, center);
    }

    /// Scrolls so that a row, and one of its columns, are in view.
    fn show_cell(&mut self, item: TreeItemId, column: Option<usize>, center: bool) {
        let l = self.layout();
        let Some(row) = l.row(item) else {
            return;
        };
        let mut s = self.offset(&l);
        let mut show = |axis: usize, from: f32, len: f32| {
            let view = l.view.size[axis];
            if center && axis == 1 {
                s.y = from + (len - view) * 0.5;
            } else if from < s[axis] {
                s[axis] = from;
            } else if from + len > s[axis] + view {
                s[axis] = (from + len - view).min(from);
            }
        };
        show(1, l.rows[row].y, l.rows[row].height);
        if let Some((c, &(x, w))) = column.and_then(|c| Some((c, l.columns.get(c)?))) {
            // If there is no room for all of it, what is in the cell counts
            // and not the lines before it.
            let depth = l.rows[row].depth;
            let lead = match w > l.view.size.x {
                true if c == 0 => depth as f32 * self.item_margin,
                _ => 0.0,
            };
            show(0, x + lead, w - lead);
        }
        self.scroll = s.clamp(Vec2::ZERO, l.max_scroll());
    }

    /// The line editor's place: over the text of the edited cell.
    fn editor_rect(&self, l: &Layout) -> Option<Rect2> {
        self.editor.as_ref()?;
        let (id, column) = self.edited?;
        let mut r = self.cell_geometry(l, l.row(id)?, column).text;
        // Its text lands on the cell's where there is room before it.
        let before = (LINE_EDIT_PAD - self.h_separation).max(0.0);
        if r.position.x - before >= l.view.position.x {
            r.position.x -= before;
            r.size.x += before;
        }
        // Narrow cells still get a usable field, inside the content.
        if r.size.x < 48.0 {
            r.size.x = 48.0;
            let left = l.view.position.x - self.offset(l).x;
            let right = left + l.content.x.max(l.view.size.x);
            r.position.x = r.position.x.min(right - 48.0).max(left);
        }
        Some(r)
    }

    // ------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------

    /// What to draw, back to front (texts go over everything else). `line` is
    /// the visible part of the line editor.
    pub(crate) fn pieces(&self, focused: bool, line: Option<&LineView>) -> Vec<TreePiece> {
        let l = self.layout();
        let mut out = Vec::new();
        let whole = Rect2::new(Vec2::ZERO, self.size);
        out.push(TreePiece {
            clip: None,
            shape: TreeShape::Box(self.stylebox.filled(self.color), whole),
        });
        let mut push = |clip: &Rect2, shape: TreeShape| {
            if clip.size.x > 0.0 && clip.size.y > 0.0 {
                out.push(TreePiece {
                    clip: Some(clip.intersection(&whole)),
                    shape,
                });
            }
        };

        let top = self.offset(&l).y;
        let first = l.rows.partition_point(|r| r.y + r.height <= top);
        let editor = self.editor_rect(&l);
        for (i, row) in l.rows.iter().enumerate().skip(first) {
            if row.y >= top + l.view.size.y {
                break;
            }
            let item = self.item(row.id).expect("shown");
            let rect = self.row_rect(&l, i);
            if self.draw_guides {
                let y = rect.end().y - 1.0;
                let line = Rect2::new(Vec2::new(rect.position.x, y), Vec2::new(rect.size.x, 1.0));
                push(&l.view, TreeShape::Rect(line, self.guide_color));
            }
            let row_mode = self.select_mode == TreeSelectMode::Row;
            let row_selected = row_mode && self.is_any_selected(row.id);
            let hovered = self.hovered.filter(|h| h.0 == row.id).map(|h| h.1);
            for (n, c) in item.cells.iter().enumerate() {
                if let Some(bg) = c.bg_color {
                    push(&l.view, TreeShape::Rect(self.column_rect(&l, i, n), bg));
                }
            }
            if row_selected {
                push(&l.view, TreeShape::Box(self.selected_style, rect));
            } else if row_mode && hovered.is_some() {
                push(&l.view, TreeShape::Box(self.hovered_style, rect));
            }
            if self.draw_relationship_lines {
                self.relationship_lines(row, &rect, &mut |r| {
                    push(&l.view, TreeShape::Rect(r, self.relationship_line_color))
                });
            }
            if self.can_fold(row.id) {
                let size = (self.item_margin * 0.3).clamp(3.0, 7.0);
                let x = rect.position.x + (row.depth as f32 + 0.5) * self.item_margin;
                let at = Vec2::new(x.round(), rect.center().y.round());
                let points = if item.collapsed {
                    [(-0.6, -1.0), (0.8, 0.0), (-0.6, 1.0)]
                } else {
                    [(-1.0, -0.6), (1.0, -0.6), (0.0, 0.8)]
                }
                .map(|(x, y)| at + Vec2::new(x, y) * size);
                let clip = self.column_rect(&l, i, 0).intersection(&l.view);
                push(&clip, TreeShape::Triangle(points, self.text_color));
            }
            for (n, c) in item.cells.iter().enumerate() {
                let g = self.cell_geometry(&l, i, n);
                let clip = g.cell.intersection(&l.view);
                let selected = c.selected || row_selected;
                if !row_mode && c.selected {
                    push(&l.view, TreeShape::Box(self.selected_style, g.cell));
                } else if !row_mode && hovered == Some(n) {
                    push(&l.view, TreeShape::Box(self.hovered_style, g.cell));
                }
                // Check boxes the player can't change are dimmed.
                let locked = c.mode == TreeCellMode::Check && !c.editable;
                let tint = Color::rgba(1.0, 1.0, 1.0, if locked { 0.45 } else { 1.0 });
                if let Some(b) = g.check {
                    check_box(c, &b, tint, &mut |s| push(&clip, s));
                }
                if let (Some(r), Some(t)) = (g.icon, c.icon) {
                    push(
                        &clip,
                        TreeShape::Image(r, t, c.icon_region, c.icon_modulate * tint),
                    );
                }
                let edited = editor.is_some() && self.edited == Some((row.id, n));
                if c.mode != TreeCellMode::Icon && !c.text.is_empty() && !edited {
                    let color = if selected {
                        self.selected_text_color
                    } else if hovered == Some(n) || (row_mode && hovered.is_some()) {
                        self.hovered_text_color
                    } else {
                        self.text_color
                    };
                    // A text that does not fit loses its end, however aligned.
                    let mut clip = clip.intersection(&g.text);
                    // Texts are drawn over all boxes, the line editor's too, so
                    // those beside a narrow edited cell end or start at it.
                    if let Some(e) = editor.filter(|_| self.edited.is_some_and(|c| c.0 == row.id)) {
                        let (mut from, mut to) = (clip.position.x, clip.end().x);
                        if self.edited.is_some_and(|c| c.1 > n) {
                            to = to.min(e.position.x);
                        } else {
                            from = from.max(e.end().x);
                        }
                        clip.position.x = from;
                        clip.size.x = to - from;
                    }
                    let fits = c.measured.is_none_or(|m| m.text_width <= g.text.size.x);
                    push(
                        &clip,
                        TreeShape::Text {
                            rect: g.text,
                            text: c.text.clone(),
                            font: self.font,
                            size: self.font_size,
                            color: c.color.unwrap_or(color) * tint,
                            align: if fits { c.align } else { HAlign::Left },
                        },
                    );
                }
                if self.cursor == Some((row.id, n)) {
                    let around = if row_mode { rect } else { g.cell };
                    // An outline wider than the view would lose its sides.
                    let from = around.position.x.max(l.view.position.x);
                    let to = around.end().x.min(l.view.end().x);
                    let around = Rect2::new(
                        Vec2::new(from, around.position.y),
                        Vec2::new(to - from, around.size.y),
                    );
                    if focused {
                        push(&l.view, TreeShape::Box(self.cursor_style, around));
                    } else if self.select_mode == TreeSelectMode::Multi {
                        push(&l.view, TreeShape::Box(self.cursor_unfocused_style, around));
                    }
                }
            }
        }

        if l.titles.size.y > 0.0 {
            self.draw_titles(&l, &mut |s| push(&l.titles, s));
        }
        if let (Some(e), Some(r)) = (&self.editor, editor) {
            let (text, caret, selection) = line.cloned().unwrap_or_default();
            draw_editor(e, &r, text, caret, selection, &mut |s| push(&l.view, s));
        }
        for axis in 0..2 {
            if let Some((track, grabber)) = self.bar(&l, axis) {
                let light = Color::rgba(1.0, 1.0, 1.0, 0.08);
                push(&whole, TreeShape::Rect(track, light));
                // Thinner than its track, centered in it.
                let mut inset = Vec2::splat(2.0);
                inset[axis] = 0.0;
                let thin = Rect2::new(grabber.position + inset, grabber.size - inset * 2.0);
                let color = Color::rgba(1.0, 1.0, 1.0, 0.45);
                push(&whole, TreeShape::Rect(thin, color));
            }
        }
        if focused && self.cursor.is_none_or(|c| l.row(c.0).is_none()) {
            push(&whole, TreeShape::Box(self.cursor_style, whole));
        }
        out
    }

    /// The part of the lines from parents to children inside one row.
    fn relationship_lines(&self, row: &Row, rect: &Rect2, push: &mut dyn FnMut(Rect2)) {
        let shown_after = |id| {
            self.siblings(self.next(id))
                .any(|s| self.is_item_visible(s))
        };
        let x = |level: usize| (rect.position.x + (level as f32 + 0.5) * self.item_margin).round();
        let (top, bottom) = (rect.position.y, rect.end().y);
        let middle = rect.center().y.round();
        let mut id = row.id;
        for level in (0..row.depth).rev() {
            let more = shown_after(id);
            // From the parent down to this item, and on if it has siblings.
            if more || level + 1 == row.depth {
                let end = if more { bottom } else { middle };
                push(Rect2::new(
                    Vec2::new(x(level), top),
                    Vec2::new(1.0, end - top),
                ));
            }
            if level + 1 == row.depth {
                let to = if self.can_fold(id) {
                    x(level + 1) - self.item_margin * 0.4
                } else {
                    x(level + 1) + self.item_margin * 0.3
                };
                push(Rect2::new(
                    Vec2::new(x(level), middle),
                    Vec2::new((to - x(level)).max(1.0), 1.0),
                ));
            }
            match self.parent(id) {
                Some(p) => id = p,
                None => break,
            }
        }
    }

    fn draw_titles(&self, l: &Layout, push: &mut dyn FnMut(TreeShape)) {
        let left = l.titles.position.x - self.offset(l).x;
        let bar = |x: f32, w: f32| {
            Rect2::new(
                Vec2::new(x, l.titles.position.y),
                Vec2::new(w, l.titles.size.y),
            )
        };
        // The strip goes on over the scroll bar and past narrow columns.
        let end = left + l.content.x;
        if end < l.titles.end().x {
            let rest = bar(end, l.titles.end().x - end);
            push(TreeShape::Box(self.title_style, rest));
        }
        for (i, (&(x, w), c)) in l.columns.iter().zip(&self.columns).enumerate() {
            let r = bar(left + x, w);
            let hovered = self.hovered_title == Some(i);
            let style = match self.pressed_title {
                Some((p, _)) if p == i && hovered => &self.title_pressed_style,
                None if hovered => &self.title_hover_style,
                _ => &self.title_style,
            };
            push(TreeShape::Box(*style, r));
            push(TreeShape::Text {
                rect: Rect2::new(
                    r.position + Vec2::new(TITLE_PAD, 0.0),
                    r.size - Vec2::new(2.0 * TITLE_PAD, 0.0),
                ),
                text: c.title.clone(),
                font: self.title_font,
                size: self.title_font_size,
                color: self.title_color,
                align: c.title_alignment,
            });
        }
    }
}

/// A field of [`Tree::style_items`].
#[cfg(feature = "scene")]
pub(crate) enum StyleField<'a> {
    Color(&'a mut Color),
    Number(&'a mut f32),
    Box(&'a mut StyleBox),
}

impl Tree {
    /// A tree without items that looks the same: what themes work on, so that
    /// applying them does not copy the items.
    pub(crate) fn look(&self) -> Tree {
        let mut t = Tree::new(self.size);
        t.restore_theme(self);
        t
    }

    /// The parts of the look scene files keep in `tree_style`, by the names of
    /// their theme items (the others have fields of their own there).
    #[cfg(feature = "scene")]
    pub(crate) fn style_items(&mut self) -> Vec<(&'static str, StyleField<'_>)> {
        use StyleField::{Box, Color, Number};
        vec![
            ("font_hovered_color", Color(&mut self.hovered_text_color)),
            ("font_selected_color", Color(&mut self.selected_text_color)),
            ("title_button_color", Color(&mut self.title_color)),
            ("guide_color", Color(&mut self.guide_color)),
            (
                "relationship_line_color",
                Color(&mut self.relationship_line_color),
            ),
            ("title_button_font_size", Number(&mut self.title_font_size)),
            ("h_separation", Number(&mut self.h_separation)),
            ("v_separation", Number(&mut self.v_separation)),
            ("item_margin", Number(&mut self.item_margin)),
            ("panel", Box(&mut self.stylebox)),
            ("selected", Box(&mut self.selected_style)),
            ("hovered", Box(&mut self.hovered_style)),
            ("cursor", Box(&mut self.cursor_style)),
            ("cursor_unfocused", Box(&mut self.cursor_unfocused_style)),
            ("title_button_normal", Box(&mut self.title_style)),
            ("title_button_hover", Box(&mut self.title_hover_style)),
            ("title_button_pressed", Box(&mut self.title_pressed_style)),
        ]
    }

    /// Takes the fields themes can change from `o` (the control before themes).
    pub(crate) fn restore_theme(&mut self, o: &Tree) {
        self.font = o.font;
        self.font_size = o.font_size;
        self.title_font = o.title_font;
        self.title_font_size = o.title_font_size;
        self.text_color = o.text_color;
        self.hovered_text_color = o.hovered_text_color;
        self.selected_text_color = o.selected_text_color;
        self.title_color = o.title_color;
        self.color = o.color;
        self.stylebox = o.stylebox;
        self.selected_style = o.selected_style;
        self.hovered_style = o.hovered_style;
        self.cursor_style = o.cursor_style;
        self.cursor_unfocused_style = o.cursor_unfocused_style;
        self.title_style = o.title_style;
        self.title_hover_style = o.title_hover_style;
        self.title_pressed_style = o.title_pressed_style;
        self.draw_guides = o.draw_guides;
        self.guide_color = o.guide_color;
        self.draw_relationship_lines = o.draw_relationship_lines;
        self.relationship_line_color = o.relationship_line_color;
        self.h_separation = o.h_separation;
        self.v_separation = o.v_separation;
        self.item_margin = o.item_margin;
    }
}

fn multi_selected(id: TreeItemId, column: usize, on: bool) -> (&'static str, Vec<Variant>) {
    let args = vec![id.into(), Variant::Int(column as i64), Variant::Bool(on)];
    ("multi_selected", args)
}

/// `item_edited` about a cell (see [`Signals`]).
fn item_edited(id: TreeItemId, column: usize) -> (&'static str, Vec<Variant>) {
    ("item_edited", vec![id.into(), Variant::Int(column as i64)])
}

/// A text as the line editor shows it.
fn one_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}

fn in_rect(r: &Rect2, p: Vec2) -> bool {
    p.cmpge(r.position).all() && p.cmplt(r.end()).all()
}

/// A check box like the `CheckBox` button's, with a bar when indeterminate.
fn check_box(c: &Cell, at: &Rect2, tint: Color, push: &mut dyn FnMut(TreeShape)) {
    let s = at.size.x;
    let on = c.checked || c.indeterminate;
    let fill = if on { CHECK_ON } else { CHECK_OFF };
    push(TreeShape::Rect(*at, fill * tint));
    let p = |x: f32, y: f32| at.position + Vec2::new(x, y) * s;
    let thick = (s * 0.14).max(2.0);
    if c.indeterminate {
        push(TreeShape::Stroke(
            p(0.25, 0.5),
            p(0.75, 0.5),
            thick,
            CHECK_MARK * tint,
        ));
    } else if c.checked {
        for (a, b) in [(p(0.2, 0.52), p(0.42, 0.74)), (p(0.42, 0.74), p(0.8, 0.28))] {
            push(TreeShape::Stroke(a, b, thick, CHECK_MARK * tint));
        }
    } else {
        push(TreeShape::Rect(at.grow(-2.0), CHECK_INSIDE * tint));
    }
}

/// The line editor, in the look of a `LineEdit` being edited.
fn draw_editor(
    e: &LineEdit,
    at: &Rect2,
    text: String,
    caret: f32,
    selection: Option<(f32, f32)>,
    push: &mut dyn FnMut(TreeShape),
) {
    let frame = e.stylebox.filled(e.color).with_border(2.0, CHECK_ON);
    push(TreeShape::Box(frame, *at));
    let bar = |x: f32, w: f32, height: f32| {
        let h = (e.font_size * height).min(at.size.y - 4.0);
        let y = ((at.size.y - h) * 0.5).round();
        Rect2::new(
            at.position + Vec2::new(LINE_EDIT_PAD + x, y),
            Vec2::new(w, h),
        )
    };
    if let Some((a, b)) = selection {
        push(TreeShape::Rect(bar(a, b - a, 1.25), e.selection_color));
    }
    push(TreeShape::Text {
        rect: Rect2::new(
            at.position + Vec2::new(LINE_EDIT_PAD, 0.0),
            at.size - Vec2::new(2.0 * LINE_EDIT_PAD, 0.0),
        ),
        text,
        font: e.font,
        size: e.font_size,
        color: e.text_color,
        align: HAlign::Left,
    });
    push(TreeShape::Rect(bar(caret, 2.0, 1.15), e.caret_color));
}

// ----------------------------------------------------------------------
// Input and signals
// ----------------------------------------------------------------------

impl SceneTree {
    /// A `Tree` control (not named `tree`, which this is one of already).
    pub fn tree_view(&self, id: NodeId) -> Option<&Tree> {
        match &self.node(id)?.kind {
            NodeKind::Tree(t) => Some(t),
            _ => None,
        }
    }

    pub fn tree_view_mut(&mut self, id: NodeId) -> Option<&mut Tree> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::Tree(t) => Some(t),
            _ => None,
        }
    }

    /// Changes a tree and emits the signals that come of it.
    fn change_tree<R>(
        &mut self,
        id: NodeId,
        f: impl FnOnce(&mut Tree, &mut Signals) -> R,
    ) -> Option<R> {
        let mut signals = Vec::new();
        let result = f(self.tree_view_mut(id)?, &mut signals);
        for (name, args) in signals {
            match args[..] {
                [Variant::Int(item), Variant::Int(column)] if name == "item_edited" => {
                    self.emit_item_edited(id, (item.into(), column as usize));
                }
                _ => self.emit_signal(id, name, args),
            }
        }
        Some(result)
    }

    /// Folds or unfolds an item, emitting `item_collapsed` if that changed it
    /// (setting Godot's `TreeItem.collapsed`).
    pub fn set_tree_item_collapsed(&mut self, id: NodeId, item: TreeItemId, collapsed: bool) {
        self.change_tree(id, |t, out| t.fold(item, collapsed, out));
    }

    /// The same for an item and everything below it (Godot's
    /// `set_collapsed_recursive`).
    pub fn set_tree_item_collapsed_recursive(
        &mut self,
        id: NodeId,
        item: TreeItemId,
        collapsed: bool,
    ) {
        self.change_tree(id, |t, out| t.fold_recursive(item, collapsed, out));
    }

    /// Unfolds everything above an item (Godot's `uncollapse_tree`), emitting
    /// `item_collapsed` for each.
    pub fn uncollapse_tree_item(&mut self, id: NodeId, item: TreeItemId) {
        self.change_tree(id, |t, out| t.unfold_ancestors(item, out));
    }

    /// Selects a cell (or row) and nothing else, emitting the signals of the
    /// select mode (Godot's `Tree.set_selected`).
    pub fn set_tree_selected(&mut self, id: NodeId, item: TreeItemId, column: usize) {
        self.change_tree(id, |t, out| t.select_single(item, column, out));
    }

    /// [`Tree::propagate_check`], emitting `check_propagated_to_item` for every
    /// item it goes through.
    pub fn propagate_tree_check(&mut self, id: NodeId, item: TreeItemId, column: usize) {
        self.change_tree(id, |t, out| {
            for i in t.propagate_check(item, column) {
                let args = vec![i.into(), Variant::Int(column as i64)];
                out.push(("check_propagated_to_item", args));
            }
        });
    }

    /// Edits the current cell as if clicked: a text gets a line editor, a check
    /// box is toggled. Cells that are not editable need `force_edit` (Godot's
    /// `edit_selected`). Returns whether there was something to edit.
    pub fn edit_tree_selected(&mut self, id: NodeId, force_edit: bool) -> bool {
        self.measure_tree(id);
        let cursor = self.tree_view(id).and_then(|t| t.cursor);
        let Some((item, column)) = cursor else {
            return false;
        };
        let started = self
            .change_tree(id, |t, out| {
                t.commit_edit(out);
                t.edit(item, column, force_edit, out)
            })
            .unwrap_or(false);
        self.tree_editor_opened(id);
        started
    }

    /// Focuses a tree whose line editor just opened, and gives it the keys.
    fn tree_editor_opened(&mut self, id: NodeId) {
        if self.tree_view(id).is_some_and(|t| t.editor.is_some()) {
            self.focus_tree(id);
            self.input.keyboard_captured = true;
        }
    }

    /// Gives a tree focus; a text field that had it stops editing.
    fn focus_tree(&mut self, id: NodeId) {
        if let Some(old) = self.focused.filter(|&f| f != id) {
            self.unedit_line(old);
        }
        self.focused = Some(id);
    }

    /// Measures the texts of a tree that changed since the last time.
    pub(crate) fn measure_tree(&mut self, id: NodeId) {
        if let Some(t) = self.tree_view_mut(id)
            && t.needs_measuring()
        {
            let mut taken = std::mem::replace(t, Tree::new(Vec2::ZERO));
            taken.measure(&mut self.fonts, &self.textures);
            *self.tree_view_mut(id).expect("checked") = taken;
        }
    }

    /// Mouse wheel, clicks, scroll bars and hovering of trees (once per frame,
    /// after item lists: whichever is under the mouse takes the wheel).
    pub(crate) fn update_trees(&mut self) {
        let ids: Vec<NodeId> = self
            .nodes_of(Tag::Tree)
            .iter()
            .copied()
            .filter(|&id| self.tree_view(id).is_some())
            .collect();
        if ids.is_empty() {
            return;
        }
        let screen = self.input.mouse_position();
        let world = self.screen_to_world(screen);
        let (wheel, pixels) = (self.input.wheel_delta(), self.input.wheel_pixel_delta());
        let buttons = [MouseButton::Left, MouseButton::Right];
        let pressed = buttons.map(|b| self.input.is_mouse_button_just_pressed(b));
        let released = buttons.map(|b| self.input.is_mouse_button_just_released(b));
        let held = self.input.is_mouse_button_pressed(MouseButton::Left);
        let shift =
            self.input.is_key_pressed(Key::LeftShift) || self.input.is_key_pressed(Key::RightShift);
        for id in ids.into_iter().rev() {
            let visible = self.is_visible_in_tree(id);
            // Losing focus or being hidden (the tree, or only the row) ends an
            // edit, keeping its text.
            let t = self.tree_view(id).expect("filtered");
            let editing = t.editor.is_some();
            if editing
                && (self.focused != Some(id) || !visible || t.editor_rect(&t.layout()).is_none())
            {
                self.change_tree(id, |t, out| t.commit_edit(out));
            }
            if !visible {
                // Nothing is hovered, held or half clicked when it shows again.
                let t = self.tree_view_mut(id).expect("filtered");
                (t.hovered, t.hovered_title, t.pressed_title) = (None, None, None);
                (t.dragged_bar, t.last_click) = (None, None);
                continue;
            }
            self.measure_tree(id);
            let mouse = if self.is_in_canvas_layer(id) {
                screen
            } else {
                world
            };
            let local = self.global_transform(id).inverse().transform_point2(mouse);
            let t = self.tree_view(id).expect("filtered");
            let l = t.layout();
            let whole = Rect2::new(Vec2::ZERO, t.size);
            let inside = whole.has_point(local) && self.visible_at(id, mouse);

            // The line editor: clicks and dragging inside, or a click elsewhere.
            if editing && t.editor.is_some() {
                let over = inside
                    && in_rect(&l.view, local)
                    && t.editor_rect(&l).is_some_and(|r| in_rect(&r, local));
                self.tree_editor_mouse(id, local, over, pressed, held, shift);
                if over && (pressed[0] || pressed[1]) {
                    self.press_consumed = true;
                }
            }

            let dragging = self.tree_view(id).expect("filtered").dragged_bar;
            let t = self.tree_view_mut(id).expect("filtered");
            t.scroll = t.offset(&l);
            let hit = if inside && dragging.is_none() {
                t.hit(&l, local)
            } else {
                None
            };
            t.hovered = hit.map(|(row, column)| (l.rows[row].id, column));
            t.hovered_title = if inside { t.title_at(&l, local) } else { None };

            if inside && (wheel != Vec2::ZERO || pixels != Vec2::ZERO) && !self.wheel_consumed {
                let max = l.max_scroll();
                // An eighth of the view per notch, like scroll containers;
                // Shift turns it sideways.
                let t = self.tree_view_mut(id).expect("filtered");
                let sideways = shift || (max.y <= 0.0 && wheel.x == 0.0 && pixels.x == 0.0);
                let turn = |v: Vec2| {
                    if sideways {
                        Vec2::new(v.x + v.y, 0.0)
                    } else {
                        v
                    }
                };
                let d = -(turn(wheel) * l.view.size / 8.0) - turn(pixels);
                let before = t.scroll;
                t.scroll = (t.scroll + d).clamp(Vec2::ZERO, max);
                self.wheel_consumed = t.scroll != before;
            }
            if let Some((axis, grab)) = dragging {
                let t = self.tree_view_mut(id).expect("filtered");
                if held {
                    t.drag_bar(&l, axis, local[axis] - grab);
                } else {
                    t.dragged_bar = None;
                }
            }
            if inside && !self.press_consumed && pressed.contains(&true) {
                self.press_consumed = true;
                for (i, button) in buttons.into_iter().enumerate() {
                    if pressed[i] {
                        self.press_tree(id, &l, local, button);
                    }
                }
            }
            // A title is clicked when the button comes up over it again.
            let t = self.tree_view_mut(id).expect("filtered");
            if let Some((column, button)) = t.pressed_title
                && released[button as usize]
            {
                t.pressed_title = None;
                if t.hovered_title == Some(column) {
                    let args = [Variant::Int(column as i64), button_index(button)];
                    self.emit_signal(id, "column_title_clicked", args);
                }
            }
        }
    }

    /// A press inside a tree.
    fn press_tree(&mut self, id: NodeId, l: &Layout, local: Vec2, button: MouseButton) {
        let t = self.tree_view_mut(id).expect("a tree");
        for axis in 0..2 {
            let Some((track, grabber)) = t.bar(l, axis) else {
                continue;
            };
            if track.has_point(local) {
                if button == MouseButton::Left {
                    // Clicking the track centers the grabber there.
                    let grab = if grabber.has_point(local) {
                        local[axis] - grabber.position[axis]
                    } else {
                        grabber.size[axis] * 0.5
                    };
                    t.dragged_bar = Some((axis, grab));
                    t.drag_bar(l, axis, local[axis] - grab);
                }
                return;
            }
        }
        if let Some(column) = t.title_at(l, local) {
            t.pressed_title = Some((column, button));
            self.focus_tree(id);
            return;
        }
        let hit = t.hit(l, local);
        self.focus_tree(id);
        match hit {
            Some((row, column)) => self.click_tree_cell(id, l, row, column, local, button),
            None => {
                let args = [Variant::Vec2(local), button_index(button)];
                self.emit_signal(id, "empty_clicked", args);
                if button == MouseButton::Left {
                    self.emit_signal(id, "nothing_selected", []);
                }
            }
        }
    }

    fn click_tree_cell(
        &mut self,
        id: NodeId,
        l: &Layout,
        row: usize,
        column: usize,
        local: Vec2,
        button: MouseButton,
    ) {
        let now = self.time();
        let ctrl =
            self.input.is_key_pressed(Key::LeftCtrl) || self.input.is_key_pressed(Key::RightCtrl);
        let shift =
            self.input.is_key_pressed(Key::LeftShift) || self.input.is_key_pressed(Key::RightShift);
        let left = button == MouseButton::Left;
        self.change_tree(id, |t, out| {
            let item = l.rows[row].id;
            // The fold arrow, and the indentation before it.
            let depth = l.rows[row].depth;
            let arrow = t.column_rect(l, row, 0).position.x + (depth + 1) as f32 * t.item_margin;
            if left && column == 0 && local.x < arrow && t.can_fold(item) {
                let collapsed = !t.is_collapsed(item);
                if shift && t.enable_recursive_folding {
                    t.fold_recursive(item, collapsed, out);
                } else {
                    t.fold(item, collapsed, out);
                }
                return;
            }
            if !left && !t.allow_rmb_select {
                return;
            }
            let double = left
                && t.last_click
                    .is_some_and(|(i, c, at)| (i, c) == (item, column) && now - at <= DOUBLE_CLICK);
            t.last_click = (left && !double).then_some((item, column, now));
            let c = t.cell(item, column).expect("hit");
            let (editable, mode) = (c.editable && c.mode != TreeCellMode::Icon, c.mode);
            if double && !editable {
                out.push(("item_activated", vec![]));
                return;
            }

            if t.can_select(item, column) {
                let multi = t.select_mode == TreeSelectMode::Multi;
                if multi && left && ctrl {
                    t.toggle_selected(item, column, out);
                } else if multi && left && shift && t.cursor.is_some_and(|c| c.0 != item) {
                    t.select_range(item, column, out);
                } else if left || !t.is_selected(item, column) {
                    // The right button keeps a selection it lands on.
                    t.select_single(item, column, out);
                }
                // Not after Ctrl+click took the cell out.
                if t.is_selected(item, column) || !ctrl {
                    let args = vec![Variant::Vec2(local), button_index(button)];
                    out.push(("item_mouse_selected", args));
                }
            }
            // One click toggles a check box, a second one opens a text.
            if left && editable && (mode == TreeCellMode::Check || double) {
                t.edit(item, column, false, out);
            }
        });
        self.tree_editor_opened(id);
    }

    /// Clicks and drags in the line editor of a tree; a click elsewhere
    /// commits it.
    fn tree_editor_mouse(
        &mut self,
        id: NodeId,
        local: Vec2,
        over: bool,
        pressed: [bool; 2],
        held: bool,
        shift: bool,
    ) {
        let now = self.time();
        let t = self.tree_view_mut(id).expect("a tree");
        let l = t.layout();
        let Some(rect) = t.editor_rect(&l) else {
            return;
        };
        let Some(mut e) = t.editor.take() else {
            return;
        };
        e.size = rect.size;
        let x = local.x - rect.position.x - LINE_EDIT_PAD;
        if pressed[0] && over && !self.press_consumed {
            let caret = e.caret_from_x(&mut self.fonts, x);
            e.press(caret, local, now, shift, true);
        } else if held && e.selecting {
            let caret = e.caret_from_x(&mut self.fonts, x);
            if caret != e.caret {
                e.move_caret(caret, true);
            }
        } else if !held {
            e.selecting = false;
        }
        let elsewhere = pressed.contains(&true) && !over;
        self.change_tree(id, |t, out| {
            t.editor = Some(e);
            if elsewhere {
                t.commit_edit(out);
            }
        });
    }

    /// Typing in the line editor of the focused tree. Runs after line edits,
    /// which decide whether the keyboard is captured this frame.
    pub(crate) fn update_tree_editor(&mut self) {
        let Some(id) = self.focused else {
            return;
        };
        let Some(t) = self.tree_view_mut(id) else {
            return;
        };
        let l = t.layout();
        let size = t.editor_rect(&l).map_or(Vec2::ZERO, |r| r.size);
        // Taken out while typing; it goes back unless this ends the edit.
        let Some(mut e) = t.editor.take() else {
            return;
        };
        e.size = size;
        let mut end = None;
        'events: for event in self.input.text_events().to_vec() {
            for change in e.text_event(event) {
                match change {
                    LineChange::Copied(text) => self.clipboard_set(&text),
                    LineChange::Submitted(_) => end = Some(true),
                    LineChange::Cancelled => end = Some(false),
                    LineChange::Text(_) | LineChange::Rejected(_) => {}
                }
                if end.is_some() {
                    break 'events;
                }
            }
        }
        e.scroll_to_caret(&mut self.fonts);
        self.change_tree(id, |t, out| match end {
            Some(true) => {
                t.editor = Some(e);
                t.commit_edit(out);
            }
            Some(false) => {}
            None => t.editor = Some(e),
        });
    }

    /// Arrow keys and accept for a focused tree; returns true if it used them.
    /// Where there is nowhere left to go, arrows are left to move focus out.
    pub(crate) fn tree_view_keys(&mut self, id: NodeId) -> bool {
        let pressed =
            |tree: &Self, a: &str| tree.input.has_action(a) && tree.input.is_action_just_pressed(a);
        if self.tree_view(id).is_none() {
            return false;
        }
        let multi = self.tree_view(id).expect("checked").select_mode == TreeSelectMode::Multi;
        // Godot's `ui_select` (Space there, and here if the game adds the
        // action) toggles the current cell; Enter activates it.
        let select = self.input.is_key_just_pressed(Key::Space) || pressed(self, "ui_select");
        let accept = pressed(self, "ui_accept");
        if multi && select {
            self.change_tree(id, |t, out| {
                if let Some((item, column)) = t.cursor {
                    t.toggle_selected(item, column, out);
                }
            });
            return true;
        }
        if accept {
            if self.tree_view(id).is_none_or(|t| t.cursor.is_none()) {
                return false;
            }
            if !self.edit_tree_selected(id, false) {
                self.emit_signal(id, "item_activated", []);
            }
            return true;
        }
        let shift =
            self.input.is_key_pressed(Key::LeftShift) || self.input.is_key_pressed(Key::RightShift);
        let keys = ["ui_up", "ui_down", "ui_left", "ui_right"].map(|a| pressed(self, a));
        if !keys.contains(&true) {
            return false;
        }
        self.measure_tree(id);
        self.change_tree(id, |t, out| match keys {
            [true, ..] => t.go_vertical(-1, out),
            [_, true, ..] => t.go_vertical(1, out),
            [_, _, true, _] => t.go_left(shift, out),
            _ => t.go_right(shift, out),
        })
        .unwrap_or(false)
    }
}

/// Godot's `MouseButton` numbers.
fn button_index(b: MouseButton) -> Variant {
    Variant::Int(b as i64 + 1)
}

impl Tree {
    /// Scrolls so that the grabber of a bar starts at `at` along the track.
    fn drag_bar(&mut self, l: &Layout, axis: usize, at: f32) {
        if let Some((track, grabber)) = self.bar(l, axis) {
            let free = (track.size[axis] - grabber.size[axis]).max(1.0);
            let t = ((at - track.position[axis]) / free).clamp(0.0, 1.0);
            self.scroll[axis] = t * l.max_scroll()[axis];
        }
    }

    /// The row and column of the cursor; the closest shown item above it if it
    /// is folded away.
    fn cursor_row(&self, l: &Layout) -> Option<(usize, usize)> {
        let (id, column) = self.cursor?;
        let row = std::iter::successors(Some(id), |&i| self.parent(i)).find_map(|i| l.row(i))?;
        Some((row, column))
    }

    /// Moves to a cell with the keyboard: selects it, or in multi mode only
    /// puts the cursor there.
    fn go_to(&mut self, id: TreeItemId, column: usize, out: &mut Signals) {
        if self.select_mode == TreeSelectMode::Multi {
            self.cursor = Some((id, column));
            out.push(("cell_selected", vec![]));
        } else {
            self.select_single(id, column, out);
        }
        let column = (self.select_mode != TreeSelectMode::Row).then_some(column);
        self.show_cell(id, column, false);
    }

    fn go_vertical(&mut self, step: isize, out: &mut Signals) -> bool {
        let l = self.layout();
        let (mut row, column) = match self.cursor_row(&l) {
            Some((row, column)) => (row as isize, column),
            // Nothing current yet: the first row.
            None => (0 - step, 0),
        };
        loop {
            row += step;
            let Some(r) = usize::try_from(row).ok().and_then(|r| l.rows.get(r)) else {
                return false;
            };
            if self.can_select(r.id, column) {
                self.go_to(r.id, column, out);
                return true;
            }
            // Without a cursor, look down from the first row either way.
            if self.cursor.is_none() && step < 0 {
                return self.go_vertical(1, out);
            }
        }
    }

    /// The closest column to `column` that can be selected, going by `step`.
    fn next_column(&self, id: TreeItemId, column: usize, step: isize) -> Option<usize> {
        if self.select_mode == TreeSelectMode::Row {
            return None;
        }
        std::iter::successors(Some(column), |c| c.checked_add_signed(step))
            .skip(1)
            .take_while(|&c| c < self.columns.len())
            .find(|&c| self.is_selectable(id, c))
    }

    /// To the previous column, else fold, else to the parent.
    fn go_left(&mut self, shift: bool, out: &mut Signals) -> bool {
        let l = self.layout();
        let Some((row, column)) = self.cursor_row(&l) else {
            return false;
        };
        let id = l.rows[row].id;
        let open = self.can_fold(id) && !self.is_collapsed(id);
        if open && shift && self.enable_recursive_folding {
            self.fold_recursive(id, true, out);
        } else if let Some(c) = self.next_column(id, column, -1) {
            self.go_to(id, c, out);
        } else if open {
            self.fold(id, true, out);
        } else {
            let above = std::iter::successors(self.parent(id), |&p| self.parent(p))
                .find(|&p| l.row(p).is_some() && self.can_select(p, column));
            match above {
                Some(p) => self.go_to(p, column, out),
                None => return false,
            }
        }
        true
    }

    /// Unfold, else to the next column, else to the first child.
    fn go_right(&mut self, shift: bool, out: &mut Signals) -> bool {
        let l = self.layout();
        let Some((row, column)) = self.cursor_row(&l) else {
            return false;
        };
        let id = l.rows[row].id;
        let foldable = self.can_fold(id);
        if foldable && shift && self.enable_recursive_folding {
            self.fold_recursive(id, false, out);
        } else if foldable && self.is_collapsed(id) {
            self.fold(id, false, out);
        } else if let Some(c) = self.next_column(id, column, 1) {
            self.go_to(id, c, out);
        } else {
            let child = self
                .children(id)
                .into_iter()
                .filter(|&c| l.row(c).is_some())
                .find_map(|c| {
                    let column = (0..self.columns.len()).find(|&n| self.can_select(c, n))?;
                    Some((c, column))
                });
            match child {
                Some((c, column)) => self.go_to(c, column, out),
                None => return false,
            }
        }
        true
    }
}

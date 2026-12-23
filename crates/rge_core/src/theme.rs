//! Themes, like Godot's `Theme` resource: colors, constants, fonts, font sizes
//! and style boxes for each control type, set once and inherited by every
//! control below the node that owns the theme.
//!
//! ```
//! # use rge_core::*;
//! let mut tree = SceneTree::new();
//! let mut theme = Theme::new();
//! theme.set_stylebox("normal", "Button", StyleBox::flat(Color::hex(0x264653)).with_corner_radius(8.0));
//! theme.set_color("font_color", "Button", Color::hex(0xe9c46a));
//! theme.set_default_font_size(20.0);
//! // A variation: a Button that uses "DangerButton" items first.
//! theme.set_type_variation("DangerButton", "Button");
//! theme.set_stylebox("normal", "DangerButton", StyleBox::flat(Color::hex(0xe63946)).with_corner_radius(8.0));
//! let id = tree.themes.add(theme);
//! let root = tree.root();
//! let menu = tree.add_child(root, Node::vbox("Menu").with_theme(id).with_children([
//!     Node::button("Play", "Play", vec2(200.0, 48.0)),
//!     Node::button("Quit", "Quit", vec2(200.0, 48.0)).with_theme_type_variation("DangerButton"),
//! ]));
//! tree.update_themes();
//! let play = tree.get_node_from(menu, "Play").unwrap();
//! let NodeKind::Button(b) = &tree.node(play).unwrap().kind else { unreachable!() };
//! assert_eq!(b.text_color, Color::hex(0xe9c46a));
//! assert_eq!(b.font_size, 20.0);
//! ```
//!
//! A control looks an item up in the theme of the closest node above it (its
//! own first) that has one, then in [`SceneTree::set_default_theme`]'s theme
//! (Godot's project theme). Within a theme it tries its type variation, the
//! variation's base types, then its own type and base types (a `CheckBox`
//! falls back to `Button` items). A node's own overrides beat every theme.
//! Items no theme defines keep the control's own values.
//!
//! Themes are applied to the controls' fields when something changes (a
//! theme is edited, a node is added, a theme or override is set), before the
//! next frame. A control remembers how it was before themes touched it, so
//! items a theme stops setting, or a removed theme, give its own values
//! back. Change a themed control's look through overrides: fields changed by
//! hand return to the theme's values at the next theme update.

use std::collections::BTreeMap;

use glam::Vec2;

use crate::lists::Tag;
use crate::render_list::DrawShape;
use crate::{Color, FontId, NodeId, NodeKind, SceneTree};

/// A box drawn behind a control: Godot's `StyleBoxFlat` (with one border width
/// and one corner radius for all sides).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StyleBox {
    pub bg_color: Color,
    /// Draw the inside (off: only the border and shadow).
    pub draw_center: bool,
    pub border_width: f32,
    pub border_color: Color,
    pub corner_radius: f32,
    pub shadow_color: Color,
    /// Blur of the shadow, in pixels (0: no shadow).
    pub shadow_size: f32,
    pub shadow_offset: Vec2,
    /// Space between the box and its content (left, top, right, bottom), used
    /// by panels for their margins. `None` keeps the control's own.
    pub content_margins: Option<[f32; 4]>,
}

impl Default for StyleBox {
    fn default() -> Self {
        Self::flat(Color::hex(0x3a3f5c))
    }
}

impl StyleBox {
    /// A plain filled box.
    pub fn flat(bg_color: Color) -> Self {
        Self {
            bg_color,
            draw_center: true,
            border_width: 0.0,
            border_color: Color::rgba(0.8, 0.8, 0.8, 1.0),
            corner_radius: 0.0,
            shadow_color: Color::rgba(0.0, 0.0, 0.0, 0.6),
            shadow_size: 0.0,
            shadow_offset: Vec2::ZERO,
            content_margins: None,
        }
    }

    /// An invisible box (Godot's `StyleBoxEmpty`).
    pub fn empty() -> Self {
        Self {
            draw_center: false,
            ..Self::flat(Color::TRANSPARENT)
        }
    }

    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.corner_radius = radius.max(0.0);
        self
    }

    pub fn with_border(mut self, width: f32, color: Color) -> Self {
        self.border_width = width.max(0.0);
        self.border_color = color;
        self
    }

    pub fn with_shadow(mut self, size: f32, offset: Vec2, color: Color) -> Self {
        self.shadow_size = size.max(0.0);
        self.shadow_offset = offset;
        self.shadow_color = color;
        self
    }

    pub fn with_content_margins(mut self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        self.content_margins = Some([left, top, right, bottom]);
        self
    }

    pub fn with_bg_color(mut self, color: Color) -> Self {
        self.bg_color = color;
        self
    }

    /// The same box with another fill (for a control's hover or pressed color).
    pub(crate) fn filled(self, color: Color) -> Self {
        Self {
            bg_color: color,
            ..self
        }
    }

    /// True when it is a plain rectangle (drawn as one quad).
    pub fn is_plain(&self) -> bool {
        self.corner_radius <= 0.0
            && self.border_width <= 0.0
            && (self.shadow_size <= 0.0 || self.shadow_color.a <= 0.0)
    }

    /// The quads that draw this box over `size` at `offset`, tinted by
    /// `tint`: `(size, offset, color, shape, params)`, back to front.
    pub(crate) fn quads(
        &self,
        size: Vec2,
        offset: Vec2,
        tint: Color,
    ) -> Vec<(Vec2, Vec2, Color, DrawShape, [f32; 4])> {
        let mut out = Vec::new();
        if size.x <= 0.0 || size.y <= 0.0 {
            return out;
        }
        let r = self.corner_radius.min(size.x * 0.5).min(size.y * 0.5);
        let half = size * 0.5;
        if self.shadow_size > 0.0 && self.shadow_color.a > 0.0 {
            let f = self.shadow_size;
            let s = size + Vec2::splat(f * 2.0);
            out.push((
                s,
                offset + self.shadow_offset - Vec2::splat(f),
                self.shadow_color * tint,
                DrawShape::RoundRect,
                [s.x * 0.5, s.y * 0.5, r, f],
            ));
        }
        if self.draw_center && self.bg_color.a > 0.0 {
            if self.is_plain() {
                out.push((
                    size,
                    offset,
                    self.bg_color * tint,
                    DrawShape::Rect,
                    [0.0, 0.0, 1.0, 1.0],
                ));
            } else {
                // Inset under the border so a see-through fill doesn't show it.
                let b = self.border_width.min(half.x).min(half.y);
                let inner = size - Vec2::splat(b * 2.0);
                if inner.x > 0.0 && inner.y > 0.0 {
                    out.push((
                        inner,
                        offset + Vec2::splat(b),
                        self.bg_color * tint,
                        DrawShape::RoundRect,
                        [inner.x * 0.5, inner.y * 0.5, (r - b).max(0.0), 0.0],
                    ));
                }
            }
        }
        if self.border_width > 0.0 && self.border_color.a > 0.0 {
            out.push((
                size,
                offset,
                self.border_color * tint,
                DrawShape::RoundRing,
                [half.x, half.y, r, self.border_width],
            ));
        }
        out
    }
}

/// One theme item's value, for overrides.
#[derive(Clone, Debug, PartialEq)]
pub enum ThemeValue {
    Color(Color),
    Constant(f32),
    FontSize(f32),
    Font(FontId),
    StyleBox(StyleBox),
}

impl From<Color> for ThemeValue {
    fn from(c: Color) -> Self {
        Self::Color(c)
    }
}

impl From<StyleBox> for ThemeValue {
    fn from(s: StyleBox) -> Self {
        Self::StyleBox(s)
    }
}

impl From<FontId> for ThemeValue {
    fn from(f: FontId) -> Self {
        Self::Font(f)
    }
}

/// The kinds of theme items (Godot's `Theme.DataType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ThemeDataType {
    Color,
    Constant,
    FontSize,
    Font,
    StyleBox,
}

impl ThemeValue {
    pub fn data_type(&self) -> ThemeDataType {
        match self {
            Self::Color(_) => ThemeDataType::Color,
            Self::Constant(_) => ThemeDataType::Constant,
            Self::FontSize(_) => ThemeDataType::FontSize,
            Self::Font(_) => ThemeDataType::Font,
            Self::StyleBox(_) => ThemeDataType::StyleBox,
        }
    }
}

type Items = BTreeMap<(ThemeDataType, String, String), ThemeValue>;

/// Theme items by control type (Godot's `Theme`). Types are Godot's class
/// names: `Button`, `CheckBox`, `CheckButton`, `Label`, `LineEdit`, `TextEdit`,
/// `PanelContainer`, `TabContainer`, `ProgressBar`, `HSlider`,
/// `OptionButton`, `PopupMenu`, `ItemList`, `Tree`, `RichTextLabel`,
/// `VBoxContainer`, `HBoxContainer`, `MarginContainer`, `ScrollContainer`. See the README for
/// the item names of each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Theme {
    items: Items,
    /// Variation → base type.
    variations: BTreeMap<String, String>,
    default_font: Option<FontId>,
    default_font_size: Option<f32>,
}

macro_rules! accessors {
    ($set:ident, $get:ident, $has:ident, $clear:ident, $ty:ty, $dt:ident) => {
        pub fn $set(&mut self, name: &str, theme_type: &str, value: $ty) {
            self.items.insert(
                (ThemeDataType::$dt, theme_type.to_owned(), name.to_owned()),
                ThemeValue::$dt(value),
            );
        }

        pub fn $get(&self, name: &str, theme_type: &str) -> Option<$ty> {
            match self.get_item(ThemeDataType::$dt, name, theme_type)? {
                ThemeValue::$dt(v) => Some(*v),
                _ => None,
            }
        }

        pub fn $has(&self, name: &str, theme_type: &str) -> bool {
            self.get_item(ThemeDataType::$dt, name, theme_type)
                .is_some()
        }

        pub fn $clear(&mut self, name: &str, theme_type: &str) {
            self.items
                .remove(&(ThemeDataType::$dt, theme_type.to_owned(), name.to_owned()));
        }
    };
}

impl Theme {
    pub fn new() -> Self {
        Self::default()
    }

    accessors!(set_color, get_color, has_color, clear_color, Color, Color);
    accessors!(
        set_constant,
        get_constant,
        has_constant,
        clear_constant,
        f32,
        Constant
    );
    accessors!(
        set_font_size,
        get_font_size,
        has_font_size,
        clear_font_size,
        f32,
        FontSize
    );
    accessors!(set_font, get_font, has_font, clear_font, FontId, Font);
    accessors!(
        set_stylebox,
        get_stylebox,
        has_stylebox,
        clear_stylebox,
        StyleBox,
        StyleBox
    );

    /// Any item, by its data type.
    pub fn get_item(
        &self,
        data_type: ThemeDataType,
        name: &str,
        theme_type: &str,
    ) -> Option<&ThemeValue> {
        self.items
            .get(&(data_type, theme_type.to_owned(), name.to_owned()))
    }

    pub fn set_item(&mut self, name: &str, theme_type: &str, value: ThemeValue) {
        self.items.insert(
            (value.data_type(), theme_type.to_owned(), name.to_owned()),
            value,
        );
    }

    /// Makes `variation` a variation of `base_type` (Godot's
    /// `set_type_variation`): controls using it look in `variation` first.
    pub fn set_type_variation(&mut self, variation: &str, base_type: &str) {
        if base_type.is_empty() {
            self.variations.remove(variation);
        } else {
            self.variations
                .insert(variation.to_owned(), base_type.to_owned());
        }
    }

    pub fn type_variation_base(&self, variation: &str) -> Option<&str> {
        self.variations.get(variation).map(String::as_str)
    }

    /// The font of controls with no `font` item.
    pub fn set_default_font(&mut self, font: Option<FontId>) {
        self.default_font = font;
    }

    pub fn default_font(&self) -> Option<FontId> {
        self.default_font
    }

    /// The font size of controls with no `font_size` item.
    pub fn set_default_font_size(&mut self, size: f32) {
        self.default_font_size = (size > 0.0).then_some(size);
    }

    pub fn default_font_size(&self) -> Option<f32> {
        self.default_font_size
    }

    /// The control types that have items, sorted.
    pub fn type_list(&self) -> Vec<String> {
        let mut types: Vec<String> = self.items.keys().map(|(_, t, _)| t.clone()).collect();
        types.dedup();
        types.sort();
        types.dedup();
        types
    }

    /// Copies `other`'s items over this theme's (Godot's `merge_with`).
    pub fn merge_with(&mut self, other: &Theme) {
        for (k, v) in &other.items {
            self.items.insert(k.clone(), v.clone());
        }
        for (k, v) in &other.variations {
            self.variations.insert(k.clone(), v.clone());
        }
        if other.default_font.is_some() {
            self.default_font = other.default_font;
        }
        if other.default_font_size.is_some() {
            self.default_font_size = other.default_font_size;
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Handle to a theme in [`Themes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ThemeId(pub(crate) u32);

/// The themes of a scene tree (`tree.themes`). Editing one through
/// [`Themes::get_mut`] re-applies themes before the next frame.
#[derive(Clone, Debug, Default)]
pub struct Themes {
    list: Vec<Theme>,
    /// The file each theme was loaded from.
    paths: Vec<Option<std::path::PathBuf>>,
    version: u64,
}

impl Themes {
    pub fn add(&mut self, theme: Theme) -> ThemeId {
        self.list.push(theme);
        self.paths.push(None);
        self.version += 1;
        ThemeId(self.list.len() as u32 - 1)
    }

    /// The file a theme was loaded from ([`SceneTree::load_theme`]).
    pub fn path_of(&self, id: ThemeId) -> Option<&std::path::Path> {
        self.paths.get(id.0 as usize)?.as_deref()
    }

    /// The theme loaded from `path`, if any (paths as given to `load_theme`).
    pub fn find_path(&self, path: &std::path::Path) -> Option<ThemeId> {
        let key = crate::fs::normalize(path);
        self.paths
            .iter()
            .position(|p| p.as_deref().is_some_and(|p| crate::fs::normalize(p) == key))
            .map(|i| ThemeId(i as u32))
    }

    /// Adds or replaces (keeping its id) the theme of a file.
    #[cfg_attr(not(feature = "scene"), allow(dead_code))]
    pub(crate) fn set_file_theme(&mut self, path: &std::path::Path, theme: Theme) -> ThemeId {
        match self.find_path(path) {
            Some(id) => {
                self.list[id.0 as usize] = theme;
                self.version += 1;
                id
            }
            None => {
                let id = self.add(theme);
                self.paths[id.0 as usize] = Some(path.to_path_buf());
                id
            }
        }
    }

    pub fn get(&self, id: ThemeId) -> Option<&Theme> {
        self.list.get(id.0 as usize)
    }

    pub fn get_mut(&mut self, id: ThemeId) -> Option<&mut Theme> {
        self.version += 1;
        self.list.get_mut(id.0 as usize)
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub(crate) fn version(&self) -> u64 {
        self.version
    }
}

/// A node's theme settings: its own theme, type variation and overrides.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeTheme {
    pub theme: Option<ThemeId>,
    /// Godot's `theme_type_variation`.
    pub type_variation: String,
    /// Godot's `theme_override_*`: `("font_color", Color)`, `("normal", StyleBox)`.
    pub overrides: Vec<(String, ThemeValue)>,
}

impl NodeTheme {
    fn is_empty(&self) -> bool {
        self.theme.is_none() && self.type_variation.is_empty() && self.overrides.is_empty()
    }
}

/// Godot's class names and base classes for a node's kind.
fn theme_types(kind: &NodeKind) -> &'static [&'static str] {
    use crate::ContainerKind as K;
    match kind {
        NodeKind::Label { .. } => &["Label"],
        NodeKind::Button(b) => match b.style {
            crate::ButtonStyle::Normal => &["Button"],
            crate::ButtonStyle::CheckBox => &["CheckBox", "Button"],
            crate::ButtonStyle::CheckButton => &["CheckButton", "Button"],
        },
        NodeKind::LineEdit(_) => &["LineEdit"],
        NodeKind::TextEdit(_) => &["TextEdit"],
        NodeKind::ProgressBar(_) => &["ProgressBar"],
        NodeKind::Slider(_) => &["HSlider", "Slider"],
        NodeKind::OptionButton(_) => &["OptionButton", "Button"],
        NodeKind::ItemList(_) => &["ItemList"],
        NodeKind::Tree(_) => &["Tree"],
        NodeKind::RichTextLabel(_) => &["RichTextLabel"],
        NodeKind::Container(c) => match c.kind {
            K::VBox => &["VBoxContainer", "BoxContainer"],
            K::HBox => &["HBoxContainer", "BoxContainer"],
            K::Margin => &["MarginContainer"],
            K::Center => &["CenterContainer"],
            K::Panel => &["PanelContainer"],
            K::Scroll => &["ScrollContainer"],
            K::Tabs => &["TabContainer"],
        },
        _ => &[],
    }
}

/// The kinds that have `theme_types`.
const THEMED: [Tag; 11] = [
    Tag::Label,
    Tag::Button,
    Tag::LineEdit,
    Tag::TextEdit,
    Tag::ProgressBar,
    Tag::Slider,
    Tag::OptionButton,
    Tag::ItemList,
    Tag::Tree,
    Tag::RichTextLabel,
    Tag::Container,
];

/// Finds theme items for one node.
struct Lookup<'a> {
    /// Themes from the node up, then the default theme.
    themes: Vec<&'a Theme>,
    types: Vec<String>,
    overrides: &'a [(String, ThemeValue)],
}

impl Lookup<'_> {
    fn item(&self, dt: ThemeDataType, name: &str) -> Option<&ThemeValue> {
        if let Some((_, v)) = self
            .overrides
            .iter()
            .rev()
            .find(|(n, v)| n == name && v.data_type() == dt)
        {
            return Some(v);
        }
        for theme in &self.themes {
            for t in &self.types {
                if let Some(v) = theme.get_item(dt, name, t) {
                    return Some(v);
                }
            }
        }
        None
    }

    fn color(&self, name: &str) -> Option<Color> {
        match self.item(ThemeDataType::Color, name)? {
            ThemeValue::Color(c) => Some(*c),
            _ => None,
        }
    }

    fn constant(&self, name: &str) -> Option<f32> {
        match self.item(ThemeDataType::Constant, name)? {
            ThemeValue::Constant(c) => Some(*c),
            _ => None,
        }
    }

    fn stylebox(&self, name: &str) -> Option<StyleBox> {
        match self.item(ThemeDataType::StyleBox, name)? {
            ThemeValue::StyleBox(s) => Some(*s),
            _ => None,
        }
    }

    /// `font_size` (or `name`), else a theme's default font size.
    fn font_size(&self, name: &str) -> Option<f32> {
        if let Some(ThemeValue::FontSize(s)) = self.item(ThemeDataType::FontSize, name) {
            return Some(*s);
        }
        self.themes.iter().find_map(|t| t.default_font_size)
    }

    fn font(&self, name: &str) -> Option<FontId> {
        if let Some(ThemeValue::Font(f)) = self.item(ThemeDataType::Font, name) {
            return Some(*f);
        }
        self.themes.iter().find_map(|t| t.default_font)
    }
}

/// A copy of a control for themes to work on. The items of a `Tree`, which can
/// be thousands, are left out.
fn look(kind: &NodeKind) -> NodeKind {
    match kind {
        NodeKind::Tree(t) => NodeKind::Tree(Box::new(t.look())),
        _ => kind.clone(),
    }
}

/// Gives a control the look worked out on a [`look`] of it.
fn put_look(kind: &mut NodeKind, look: NodeKind) {
    match (kind, look) {
        (NodeKind::Tree(t), NodeKind::Tree(look)) => t.restore_theme(&look),
        (kind, look) => *kind = look,
    }
}

fn set<T>(field: &mut T, value: Option<T>) {
    if let Some(v) = value {
        *field = v;
    }
}

/// Copies the fields themes can change from `base` (the control before
/// themes) into `kind`.
fn restore(kind: &mut NodeKind, base: &NodeKind) {
    match (kind, base) {
        (
            NodeKind::Label {
                font,
                font_size,
                color,
                ..
            },
            NodeKind::Label {
                font: f,
                font_size: s,
                color: c,
                ..
            },
        ) => {
            (*font, *font_size, *color) = (*f, *s, *c);
        }
        (NodeKind::Button(b), NodeKind::Button(o)) => {
            b.text_color = o.text_color;
            b.font_size = o.font_size;
            b.font = o.font;
            b.color = o.color;
            b.stylebox = o.stylebox;
            b.hover_color = o.hover_color;
            b.pressed_color = o.pressed_color;
            b.disabled_color = o.disabled_color;
        }
        (NodeKind::LineEdit(e), NodeKind::LineEdit(o)) => {
            e.text_color = o.text_color;
            e.placeholder_color = o.placeholder_color;
            e.caret_color = o.caret_color;
            e.selection_color = o.selection_color;
            e.font_size = o.font_size;
            e.font = o.font;
            e.color = o.color;
            e.stylebox = o.stylebox;
        }
        (NodeKind::TextEdit(e), NodeKind::TextEdit(o)) => {
            e.text_color = o.text_color;
            e.readonly_color = o.readonly_color;
            e.placeholder_color = o.placeholder_color;
            e.selected_text_color = o.selected_text_color;
            e.caret_color = o.caret_color;
            e.selection_color = o.selection_color;
            e.current_line_color = o.current_line_color;
            e.line_number_color = o.line_number_color;
            e.line_spacing = o.line_spacing;
            e.font_size = o.font_size;
            e.font = o.font;
            e.color = o.color;
            e.stylebox = o.stylebox;
        }
        (NodeKind::ProgressBar(p), NodeKind::ProgressBar(o)) => {
            p.text_color = o.text_color;
            p.font_size = o.font_size;
            p.font = o.font;
            p.color = o.color;
            p.stylebox = o.stylebox;
            p.fill_color = o.fill_color;
        }
        (NodeKind::Slider(s), NodeKind::Slider(o)) => {
            s.track_color = o.track_color;
            s.fill_color = o.fill_color;
            s.grabber_color = o.grabber_color;
        }
        (NodeKind::OptionButton(b), NodeKind::OptionButton(o)) => {
            b.text_color = o.text_color;
            b.font_size = o.font_size;
            b.font = o.font;
            b.color = o.color;
            b.stylebox = o.stylebox;
            b.hover_color = o.hover_color;
            b.popup_color = o.popup_color;
            b.highlight_color = o.highlight_color;
        }
        (NodeKind::ItemList(i), NodeKind::ItemList(o)) => {
            i.text_color = o.text_color;
            i.font_size = o.font_size;
            i.font = o.font;
            i.color = o.color;
            i.stylebox = o.stylebox;
            i.hover_color = o.hover_color;
            i.selected_color = o.selected_color;
        }
        (NodeKind::Tree(t), NodeKind::Tree(o)) => t.restore_theme(o),
        (NodeKind::RichTextLabel(r), NodeKind::RichTextLabel(o)) => {
            r.default_color = o.default_color;
            r.font_size = o.font_size;
            r.font = o.font;
        }
        (NodeKind::Container(c), NodeKind::Container(o)) => {
            c.separation = o.separation;
            c.margins = o.margins;
            c.color = o.color;
            c.stylebox = o.stylebox;
            c.tab_color = o.tab_color;
            c.tab_hover_color = o.tab_hover_color;
            c.tab_selected_color = o.tab_selected_color;
            c.tab_font = o.tab_font;
            c.tab_font_size = o.tab_font_size;
            c.tab_font_color = o.tab_font_color;
            c.tab_font_selected_color = o.tab_font_selected_color;
        }
        _ => {}
    }
}

/// A node's kind with its own values where themes changed them.
#[cfg_attr(not(feature = "scene"), allow(dead_code))]
pub(crate) fn unthemed(node: &crate::NodeData) -> std::borrow::Cow<'_, NodeKind> {
    match &node.theme_base {
        Some(base) => {
            let mut kind = node.kind.clone();
            restore(&mut kind, base);
            std::borrow::Cow::Owned(kind)
        }
        None => std::borrow::Cow::Borrowed(&node.kind),
    }
}

/// Writes the looked-up items into a control's fields.
fn apply(kind: &mut NodeKind, l: &Lookup) {
    match kind {
        NodeKind::Label {
            font,
            font_size,
            color,
            ..
        } => {
            set(color, l.color("font_color"));
            set(font_size, l.font_size("font_size"));
            set(font, l.font("font"));
        }
        NodeKind::Button(b) => {
            set(&mut b.text_color, l.color("font_color"));
            set(&mut b.font_size, l.font_size("font_size"));
            set(&mut b.font, l.font("font"));
            if let Some(s) = l.stylebox("normal") {
                b.color = s.bg_color;
                b.stylebox = s;
            }
            set(&mut b.hover_color, l.stylebox("hover").map(|s| s.bg_color));
            set(
                &mut b.pressed_color,
                l.stylebox("pressed").map(|s| s.bg_color),
            );
            set(
                &mut b.disabled_color,
                l.stylebox("disabled").map(|s| s.bg_color),
            );
        }
        NodeKind::LineEdit(e) => {
            set(&mut e.text_color, l.color("font_color"));
            set(&mut e.placeholder_color, l.color("font_placeholder_color"));
            set(&mut e.caret_color, l.color("caret_color"));
            set(&mut e.selection_color, l.color("selection_color"));
            set(&mut e.font_size, l.font_size("font_size"));
            set(&mut e.font, l.font("font"));
            if let Some(s) = l.stylebox("normal") {
                e.color = s.bg_color;
                e.stylebox = s;
            }
        }
        NodeKind::TextEdit(e) => {
            set(&mut e.text_color, l.color("font_color"));
            set(&mut e.readonly_color, l.color("font_readonly_color"));
            set(&mut e.placeholder_color, l.color("font_placeholder_color"));
            set(&mut e.selected_text_color, l.color("font_selected_color"));
            set(&mut e.caret_color, l.color("caret_color"));
            set(&mut e.selection_color, l.color("selection_color"));
            set(&mut e.current_line_color, l.color("current_line_color"));
            set(&mut e.line_number_color, l.color("line_number_color"));
            set(&mut e.line_spacing, l.constant("line_spacing"));
            set(&mut e.font_size, l.font_size("font_size"));
            set(&mut e.font, l.font("font"));
            if let Some(s) = l.stylebox("normal") {
                e.color = s.bg_color;
                e.stylebox = s;
            }
        }
        NodeKind::ProgressBar(p) => {
            set(&mut p.text_color, l.color("font_color"));
            set(&mut p.font_size, l.font_size("font_size"));
            set(&mut p.font, l.font("font"));
            if let Some(s) = l.stylebox("background") {
                p.color = s.bg_color;
                p.stylebox = s;
            }
            set(&mut p.fill_color, l.stylebox("fill").map(|s| s.bg_color));
        }
        NodeKind::Slider(s) => {
            set(&mut s.track_color, l.stylebox("slider").map(|b| b.bg_color));
            set(
                &mut s.fill_color,
                l.stylebox("grabber_area").map(|b| b.bg_color),
            );
            set(&mut s.grabber_color, l.color("grabber_color"));
        }
        NodeKind::OptionButton(o) => {
            set(&mut o.text_color, l.color("font_color"));
            set(&mut o.font_size, l.font_size("font_size"));
            set(&mut o.font, l.font("font"));
            if let Some(s) = l.stylebox("normal") {
                o.color = s.bg_color;
                o.stylebox = s;
            }
            set(&mut o.hover_color, l.stylebox("hover").map(|s| s.bg_color));
            // Godot themes the list through PopupMenu; here it is part of the button.
            set(
                &mut o.popup_color,
                l.stylebox("popup_panel").map(|s| s.bg_color),
            );
            set(
                &mut o.highlight_color,
                l.stylebox("popup_hover").map(|s| s.bg_color),
            );
        }
        NodeKind::ItemList(i) => {
            set(&mut i.text_color, l.color("font_color"));
            set(&mut i.font_size, l.font_size("font_size"));
            set(&mut i.font, l.font("font"));
            if let Some(s) = l.stylebox("panel") {
                i.color = s.bg_color;
                i.stylebox = s;
            }
            set(
                &mut i.hover_color,
                l.stylebox("hovered").map(|s| s.bg_color),
            );
            set(
                &mut i.selected_color,
                l.stylebox("selected").map(|s| s.bg_color),
            );
        }
        NodeKind::Tree(t) => {
            set(&mut t.text_color, l.color("font_color"));
            // Hovered and selected texts keep a themed color unless they have
            // their own.
            let own = l.color("font_color");
            set(
                &mut t.hovered_text_color,
                l.color("font_hovered_color").or(own),
            );
            set(
                &mut t.selected_text_color,
                l.color("font_selected_color").or(own),
            );
            set(&mut t.font_size, l.font_size("font_size"));
            set(&mut t.font, l.font("font"));
            set(&mut t.title_color, l.color("title_button_color"));
            set(
                &mut t.title_font_size,
                l.font_size("title_button_font_size"),
            );
            set(&mut t.title_font, l.font("title_button_font"));
            if let Some(s) = l.stylebox("panel") {
                t.color = s.bg_color;
                t.stylebox = s;
            }
            for (field, name) in [
                (&mut t.selected_style, "selected"),
                (&mut t.hovered_style, "hovered"),
                (&mut t.cursor_style, "cursor"),
                (&mut t.cursor_unfocused_style, "cursor_unfocused"),
                (&mut t.title_style, "title_button_normal"),
                (&mut t.title_hover_style, "title_button_hover"),
                (&mut t.title_pressed_style, "title_button_pressed"),
            ] {
                set(field, l.stylebox(name));
            }
            set(&mut t.guide_color, l.color("guide_color"));
            set(
                &mut t.relationship_line_color,
                l.color("relationship_line_color"),
            );
            set(&mut t.h_separation, l.constant("h_separation"));
            set(&mut t.v_separation, l.constant("v_separation"));
            set(&mut t.item_margin, l.constant("item_margin"));
            // Godot's constants for switches: 0 or 1.
            let on = |name| l.constant(name).map(|v| v != 0.0);
            set(&mut t.draw_guides, on("draw_guides"));
            set(
                &mut t.draw_relationship_lines,
                on("draw_relationship_lines"),
            );
        }
        NodeKind::RichTextLabel(r) => {
            if let Some(c) = l.color("default_color") {
                r.default_color = c;
            }
            if let Some(s) = l.font_size("normal_font_size") {
                r.font_size = s;
            }
            if let Some(f) = l.font("normal_font") {
                r.font = f;
            }
        }
        NodeKind::Container(c) => {
            use crate::ContainerKind as K;
            set(&mut c.separation, l.constant("separation"));
            match c.kind {
                K::Margin => {
                    for (i, side) in ["margin_left", "margin_top", "margin_right", "margin_bottom"]
                        .iter()
                        .enumerate()
                    {
                        set(&mut c.margins[i], l.constant(side));
                    }
                }
                K::Panel | K::Scroll | K::Tabs => {
                    if let Some(s) = l.stylebox("panel") {
                        c.color = (s.draw_center && s.bg_color.a > 0.0).then_some(s.bg_color);
                        if let Some(m) = s.content_margins {
                            c.margins = m;
                        }
                        c.stylebox = s;
                    }
                    if c.kind == K::Tabs {
                        set(
                            &mut c.tab_color,
                            l.stylebox("tab_unselected").map(|s| s.bg_color),
                        );
                        set(
                            &mut c.tab_hover_color,
                            l.stylebox("tab_hovered").map(|s| s.bg_color),
                        );
                        set(
                            &mut c.tab_selected_color,
                            l.stylebox("tab_selected").map(|s| s.bg_color),
                        );
                        set(&mut c.tab_font, l.font("font"));
                        set(&mut c.tab_font_size, l.font_size("font_size"));
                        set(&mut c.tab_font_color, l.color("font_unselected_color"));
                        set(
                            &mut c.tab_font_selected_color,
                            l.color("font_selected_color"),
                        );
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
}

impl SceneTree {
    /// Sets the theme used where no node above has one (Godot's project theme).
    pub fn set_default_theme(&mut self, theme: Option<ThemeId>) {
        self.default_theme = theme;
        self.theme_dirty = true;
    }

    pub fn default_theme(&self) -> Option<ThemeId> {
        self.default_theme
    }

    /// The node's own theme settings, if any.
    pub fn node_theme(&self, id: NodeId) -> Option<&NodeTheme> {
        self.node(id)?.theme.as_deref()
    }

    fn node_theme_mut(&mut self, id: NodeId) -> Option<&mut NodeTheme> {
        self.theme_dirty = true;
        Some(self.node_mut(id)?.theme.get_or_insert_with(Box::default))
    }

    /// Gives a node (and its subtree) a theme, Godot's `theme` property.
    pub fn set_theme(&mut self, id: NodeId, theme: Option<ThemeId>) {
        if let Some(t) = self.node_theme_mut(id) {
            t.theme = theme;
        }
    }

    /// Godot's `theme_type_variation` (`""` for none).
    pub fn set_theme_type_variation(&mut self, id: NodeId, variation: &str) {
        if let Some(t) = self.node_theme_mut(id) {
            t.type_variation = variation.to_owned();
        }
    }

    /// Overrides one theme item on this node only (Godot's
    /// `add_theme_color_override` and friends).
    pub fn add_theme_override(&mut self, id: NodeId, name: &str, value: impl Into<ThemeValue>) {
        if let Some(t) = self.node_theme_mut(id) {
            let value = value.into();
            let dt = value.data_type();
            t.overrides
                .retain(|(n, v)| !(n == name && v.data_type() == dt));
            t.overrides.push((name.to_owned(), value));
        }
    }

    /// Removes an override (Godot's `remove_theme_*_override`). The item
    /// comes from the themes again; with no theme item the control keeps the
    /// overridden value.
    pub fn remove_theme_override(&mut self, id: NodeId, name: &str, data_type: ThemeDataType) {
        if let Some(t) = self.node_theme_mut(id) {
            t.overrides
                .retain(|(n, v)| !(n == name && v.data_type() == data_type));
        }
    }

    /// Asks for themes to be applied again before the next frame (after
    /// editing a node's fields directly).
    pub fn queue_theme_update(&mut self) {
        self.theme_dirty = true;
    }

    /// Applies themes and overrides to every control now if anything changed.
    /// Runs by itself at the start of each frame.
    pub fn update_themes(&mut self) {
        let version = self.themes.version();
        if !self.theme_dirty && version == self.theme_version {
            return;
        }
        self.theme_dirty = false;
        self.theme_version = version;
        let any_theme = !self.themes.is_empty();
        let ids = self.nodes_of(THEMED);
        let mut changes: Vec<(NodeId, NodeKind, bool)> = Vec::new();
        for &id in ids.iter() {
            let Some(n) = self.node(id) else {
                continue;
            };
            let types = theme_types(&n.kind);
            if types.is_empty() {
                continue;
            }
            let own = n.theme.as_deref().filter(|t| !t.is_empty());
            if !any_theme && own.is_none_or(|t| t.overrides.is_empty()) && n.theme_base.is_none() {
                continue;
            }
            // Themes from this node up, then the default theme.
            let mut themes = Vec::new();
            let mut at = Some(id);
            while let Some(a) = at {
                let Some(node) = self.node(a) else { break };
                if let Some(t) = node.theme.as_deref().and_then(|t| t.theme)
                    && let Some(theme) = self.themes.get(t)
                {
                    themes.push(theme);
                }
                at = node.parent;
            }
            if let Some(theme) = self.default_theme.and_then(|t| self.themes.get(t)) {
                themes.push(theme);
            }
            let overrides: &[(String, ThemeValue)] = own.map_or(&[], |t| &t.overrides);
            if themes.is_empty() && overrides.is_empty() {
                // No longer themed: back to how it was.
                if let Some(base) = &n.theme_base {
                    let mut kind = look(&n.kind);
                    restore(&mut kind, base);
                    changes.push((id, kind, false));
                }
                continue;
            }
            // Type variation chain (in every theme), then the node's own types.
            let mut type_list: Vec<String> = Vec::new();
            if let Some(var) = own
                .map(|t| t.type_variation.as_str())
                .filter(|v| !v.is_empty())
            {
                let mut v = var.to_owned();
                for _ in 0..8 {
                    if type_list.contains(&v) {
                        break;
                    }
                    type_list.push(v.clone());
                    match themes.iter().find_map(|t| t.type_variation_base(&v)) {
                        Some(base) => v = base.to_owned(),
                        None => break,
                    }
                }
            }
            for t in types {
                if !type_list.iter().any(|x| x == t) {
                    type_list.push((*t).to_owned());
                }
            }
            let lookup = Lookup {
                themes,
                types: type_list,
                overrides,
            };
            // Start from the unthemed control, so items a theme no longer
            // sets go back to the control's own values.
            let mut kind = look(&n.kind);
            if let Some(base) = &n.theme_base {
                restore(&mut kind, base);
            }
            apply(&mut kind, &lookup);
            changes.push((id, kind, true));
        }
        for (id, kind, themed) in changes {
            if let Some(n) = self.node_mut(id) {
                if themed && n.theme_base.is_none() {
                    n.theme_base = Some(Box::new(look(&n.kind)));
                } else if !themed {
                    n.theme_base = None;
                }
                put_look(&mut n.kind, kind);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ContainerKind, Node, Shape2D};

    #[test]
    fn lists_of_kinds_are_complete() {
        let size = Vec2::new(20.0, 20.0);
        let mut tree = Node::tree("Tree", size);
        if let NodeKind::Tree(t) = &mut tree.kind {
            t.create_item(None, None);
        }
        let nodes = [
            Node::label("Label", "", 16.0, Color::WHITE),
            Node::button("Button", "", size),
            Node::check_box("CheckBox", "", size),
            Node::check_button("CheckButton", "", size),
            Node::line_edit("LineEdit", "", size),
            Node::text_edit("TextEdit", "", size),
            Node::progress_bar("ProgressBar", 0.0, 1.0, 0.0, size),
            Node::hslider("HSlider", 0.0, 1.0, 0.0, 20.0),
            Node::option_button("OptionButton", ["A"], size),
            Node::item_list("ItemList", ["A"], size),
            tree,
            Node::rich_text("RichText", "", size),
            Node::tab_container("Tabs", size),
            Node::container("Panel", ContainerKind::Panel),
            Node::node2d("Node2D"),
            Node::rect("Rect", size, Color::WHITE),
            Node::camera("Camera"),
            Node::touch_button("Touch", size, "jump"),
            Node::area("Area", Shape2D::Circle { radius: 1.0 }),
        ];
        let mut tree = crate::SceneTree::new();
        for node in nodes {
            let root = tree.root();
            let id = tree.add_child(root, node);
            let node = tree.node(id).unwrap();
            let tag = node.kind.tag();
            let themed = !theme_types(&node.kind).is_empty();
            assert_eq!(THEMED.contains(&tag), themed, "{tag:?}");
            let focusable = tree.is_focusable(id);
            assert!(!focusable || crate::ui::FOCUSABLE.contains(&tag), "{tag:?}");
        }
    }

    #[test]
    fn stylebox_quads() {
        let plain = StyleBox::flat(Color::WHITE);
        let q = plain.quads(Vec2::new(10.0, 4.0), Vec2::ZERO, Color::WHITE);
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].3, DrawShape::Rect);
        let fancy = StyleBox::flat(Color::WHITE)
            .with_corner_radius(30.0)
            .with_border(2.0, Color::BLACK)
            .with_shadow(4.0, Vec2::new(0.0, 2.0), Color::BLACK);
        let q = fancy.quads(Vec2::new(20.0, 10.0), Vec2::new(5.0, 5.0), Color::WHITE);
        assert_eq!(q.len(), 3);
        // Shadow: grown by its size and moved by its offset.
        assert_eq!(q[0].0, Vec2::new(28.0, 18.0));
        assert_eq!(q[0].1, Vec2::new(1.0, 3.0));
        // The radius is capped to half the short side.
        assert_eq!(q[0].4[2], 5.0);
        // The fill sits inside the border.
        assert_eq!(q[1].0, Vec2::new(16.0, 6.0));
        assert_eq!(q[2].3, DrawShape::RoundRing);
        assert!(
            StyleBox::empty()
                .quads(Vec2::ONE, Vec2::ZERO, Color::WHITE)
                .is_empty()
        );
    }

    #[test]
    fn variations_and_lookup_order() {
        let mut a = Theme::new();
        a.set_color("font_color", "Button", Color::WHITE);
        a.set_type_variation("Big", "Button");
        a.set_font_size("font_size", "Big", 30.0);
        assert!(a.has_color("font_color", "Button"));
        assert_eq!(a.get_font_size("font_size", "Big"), Some(30.0));
        assert_eq!(a.type_variation_base("Big"), Some("Button"));
        a.clear_color("font_color", "Button");
        assert!(!a.has_color("font_color", "Button"));
        assert_eq!(a.type_list(), vec!["Big".to_owned()]);
    }
}

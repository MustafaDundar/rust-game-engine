//! `TextEdit`: a multi-line text editor, like Godot's.
//!
//! Click it (or focus it and press `ui_accept`) to edit; Escape stops. While
//! it is edited, keyboard keys type text instead of triggering input actions.
//!
//! Signals (with Godot's names and arguments):
//! * `text_changed`: the text was edited, once per frame at most
//! * `text_set`: [`TextEdit::set_text`] or [`TextEdit::clear`] was used
//! * `caret_changed`: the caret is somewhere else
//! * `lines_edited_from(from_line, to_line)`: each edit; after a removal
//!   `to_line` is less than `from_line`
//! * `editing_toggled(on)`, as for this engine's `LineEdit`
//!
//! Lines are laid out one by one and remembered until their text, the font or
//! the wrap width changes. A frame lays out the rows it shows plus a bounded
//! number of other lines, so a long text never stalls the game; until every
//! line was measured, the scroll bars go by an estimate.

use glam::Vec2;

use crate::lists::Tag;
use crate::ui::{word_at, word_left, word_right};
use crate::{Color, FontId, Fonts, Key, MouseButton, NodeId, NodeKind, SceneTree, TextEvent};
use crate::{PlacedGlyph, StyleBox, Variant};

/// Whether long lines wrap (Godot's `TextEdit.LineWrappingMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum LineWrappingMode {
    /// Long lines run out of the control and it scrolls sideways.
    #[default]
    None,
    /// Lines wrap at the control's edge, between words (a word too long for
    /// a row is broken).
    Boundary,
}

/// A place in the text: line, then column in characters.
type Pos = (usize, usize);

/// Thickness of the scroll bars.
const BAR: f32 = 8.0;
/// Bars stay this far inside, so that the focus frame is not covered.
const BAR_INSET: f32 = 2.0;
/// Space around the text (left, top, right, bottom) when the style box has no
/// content margins.
const PAD: [f32; 4] = [8.0, 6.0, 8.0, 6.0];
/// Space on both sides of the line numbers.
const GUTTER_PAD: f32 = 8.0;
const CARET_WIDTH: f32 = 2.0;
/// Rows scrolled by a mouse wheel notch, as in Godot.
const WHEEL_ROWS: f32 = 3.0;
/// Clicks this close together (seconds, pixels) select a word, then a line.
const MULTI_CLICK: (f64, f32) = (0.4, 5.0);
/// A pause in typing after which undo starts a new step (Godot's
/// `gui/timers/text_edit_idle_detect_sec`).
const IDLE: f64 = 3.0;
/// Undo steps kept (Godot's `gui/common/text_edit_undo_stack_max_size`).
const MAX_UNDO: usize = 1024;
/// Characters of not yet visible lines measured per frame.
const LAYOUT_BUDGET: usize = 20_000;

/// Where a line's characters are.
#[derive(Clone, Debug, Default)]
struct Layout {
    /// The [`Cache::generation`] it was made in.
    generation: u32,
    /// First column of each row (the first is always 0).
    starts: Vec<usize>,
    /// Where each row's last character ends.
    ends: Vec<f32>,
    /// The pen before each character, from the start of its row.
    xs: Vec<f32>,
}

impl Layout {
    /// The row that shows column `col`, and its x there.
    fn locate(&self, col: usize) -> (usize, f32) {
        let row = self.starts.partition_point(|&s| s <= col) - 1;
        let x = self.xs.get(col).copied();
        (row, x.unwrap_or_else(|| self.ends[row]))
    }

    /// First column of `row` and the one after its last character.
    fn row_range(&self, row: usize) -> (usize, usize) {
        let end = self.starts.get(row + 1).copied();
        (self.starts[row], end.unwrap_or(self.xs.len()))
    }

    /// Last column the caret can have in `row`: a wrapped row's end belongs to
    /// the next row's start.
    fn last_column(&self, row: usize) -> usize {
        let (start, end) = self.row_range(row);
        if row + 1 < self.starts.len() {
            (end - 1).max(start)
        } else {
            end
        }
    }

    /// The column boundary of `row` closest to `x`, or with `cell` the
    /// character under it.
    fn column_at(&self, row: usize, x: f32, cell: bool) -> usize {
        let (start, end) = self.row_range(row);
        let after = start + self.xs[start..end].partition_point(|&p| p <= x);
        let before = after.saturating_sub(1).max(start);
        let left = self.xs.get(before).copied().unwrap_or(0.0);
        let right = if after < end {
            self.xs[after]
        } else {
            self.ends[row]
        };
        let col = if cell || x - left < right - x {
            before
        } else {
            after
        };
        col.min(self.last_column(row))
    }
}

#[derive(Clone, Debug, Default)]
struct Line {
    chars: Vec<char>,
    /// `None` until measured, and after an edit.
    layout: Option<Box<Layout>>,
}

impl PartialEq for Line {
    fn eq(&self, other: &Self) -> bool {
        self.chars == other.chars
    }
}

/// What line layouts depend on besides their text.
#[derive(Clone, Copy, Debug, PartialEq)]
struct LayoutKey {
    font: FontId,
    size: f32,
    tab_size: u32,
    wrap: Option<f32>,
}

/// Derived from the text and settings; not part of the control's state.
#[derive(Clone, Debug)]
struct Cache {
    key: Option<LayoutKey>,
    /// Goes up when `key` changes: older line layouts are out of date.
    generation: u32,
    /// The row each line starts at, and the number of rows.
    tops: Vec<u32>,
    tops_dirty: bool,
    /// Width of the widest line.
    width: f32,
    /// Every line before this one has been measured.
    cursor: usize,
    row_height: f32,
    ascent: f32,
    /// Width of the line numbers.
    gutter: f32,
    /// Goes up with every edit.
    revision: u64,
}

impl PartialEq for Cache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Kinds of edits; runs of the same mergeable kind are one undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Typing,
    Backspace,
    Delete,
    Other,
}

/// One replaced piece of text.
#[derive(Clone, Debug, PartialEq)]
struct Edit {
    at: Pos,
    removed: Vec<char>,
    inserted: Vec<char>,
}

/// Caret and selection start.
type CaretState = (Pos, Option<Pos>);

#[derive(Clone, Debug, PartialEq)]
struct UndoStep {
    action: Action,
    edits: Vec<Edit>,
    before: CaretState,
    after: CaretState,
    time: f64,
}

/// What a mouse drag selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectBy {
    Character,
    Word,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// `origin`: the word or line the drag started on, always selected.
    Select {
        by: SelectBy,
        origin: (Pos, Pos),
        start: Vec2,
        moved: bool,
    },
    /// The grabber of a bar (0: horizontal), held `offset` from its start.
    Bar { axis: usize, offset: f32 },
}

/// What to scroll to before the next frame is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Reveal {
    #[default]
    None,
    Caret,
    /// The caret in the middle.
    Center,
}

/// Changes not yet told through signals.
#[derive(Clone, Debug, Default, PartialEq)]
struct Pending {
    lines: Vec<(usize, usize)>,
    text_changed: bool,
    text_set: bool,
}

/// What a text edit's copied text depends on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CopyKey {
    id: NodeId,
    revision: u64,
    caret: CaretState,
    whole_line: bool,
}

/// Offset and size of a rectangle inside the control.
type Area = (Vec2, Vec2);

/// The parts of the control.
#[derive(Clone, Copy, Debug)]
struct View {
    /// Where the text shows.
    text: Area,
    /// Which bars show (horizontal, vertical).
    bars: [bool; 2],
}

/// A quad to draw, relative to the control.
pub(crate) struct Piece {
    pub(crate) offset: Vec2,
    pub(crate) size: Vec2,
    pub(crate) color: Color,
    /// Set for glyphs: their place in the font atlas.
    pub(crate) glyph: Option<PlacedGlyph>,
    clip: Clip,
}

impl Piece {
    /// The part of it inside `area`, if any. Cut here instead of with a clip
    /// rectangle on screen, which could not follow a rotated control.
    fn cut_to(mut self, (at, size): Area) -> Option<Self> {
        let end = self.offset + self.size;
        let (a, b) = (self.offset.max(at), end.min(at + size));
        if !a.cmplt(b).all() {
            return None;
        }
        if (a, b) != (self.offset, end) {
            if let Some(g) = &mut self.glyph {
                let [u0, v0, u1, v1] = g.uv;
                let (from, to) = (Vec2::new(u0, v0), Vec2::new(u1, v1));
                let uv = |p: Vec2| from + (to - from) * (p - self.offset) / self.size;
                let (from, to) = (uv(a), uv(b));
                g.uv = [from.x, from.y, to.x, to.y];
            }
            (self.offset, self.size) = (a, b - a);
        }
        Some(self)
    }
}

/// The part of the control a [`Piece`] may show in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clip {
    /// Everything inside the frame.
    Box,
    /// Where the text is.
    Text,
    /// Left of the text.
    Numbers,
}

/// State of a [`NodeKind::TextEdit`] (Godot's `TextEdit`).
///
/// Lines and columns count from 0, columns in characters. Changes made
/// through these functions emit their signals in the next frame.
#[derive(Clone, Debug, PartialEq)]
pub struct TextEdit {
    pub size: Vec2,
    /// Shown dimmed while the text is empty.
    pub placeholder: String,
    /// Off: the text can be scrolled, selected and copied, but not changed.
    pub editable: bool,
    pub wrap_mode: LineWrappingMode,
    /// Allow scrolling until only the last line shows.
    pub scroll_past_end_of_file: bool,
    pub highlight_current_line: bool,
    /// Show line numbers (Godot's `CodeEdit.gutters_draw_line_numbers`).
    pub draw_line_numbers: bool,
    /// Distance of tab stops, in spaces.
    pub tab_size: u32,
    /// Copy and cut take the whole line when nothing is selected.
    pub empty_selection_clipboard_enabled: bool,
    pub font: FontId,
    pub font_size: f32,
    /// Space between rows, on top of the font's line height.
    pub line_spacing: f32,
    pub text_color: Color,
    /// Text color when it is not `editable`.
    pub readonly_color: Color,
    pub placeholder_color: Color,
    /// Color of selected text; transparent keeps the text's own color.
    pub selected_text_color: Color,
    pub color: Color,
    pub caret_color: Color,
    /// Behind selected text.
    pub selection_color: Color,
    /// Behind the caret's row, with `highlight_current_line`.
    pub current_line_color: Color,
    pub line_number_color: Color,
    /// Corners, border and shadow of the background (its fill comes from the
    /// color fields). Set by themes ([`crate::StyleBox`]).
    pub stylebox: StyleBox,

    /// Never empty: an empty text is one empty line.
    lines: Vec<Line>,
    caret: Pos,
    /// The other end of the selection (the caret is one end); none or equal
    /// to the caret means nothing is selected.
    anchor: Option<Pos>,
    pub(crate) editing: bool,
    /// Pixels to the right, rows down.
    scroll: Vec2,
    reveal: Reveal,
    /// The x that up and down aim for.
    fit_x: Option<f32>,
    drag: Option<Drag>,
    /// When and where the last click landed, and how many there were in a row.
    last_click: Option<(f64, Vec2, u32)>,
    /// The line last copied without a selection: pasted above the caret's line.
    line_clipboard: Option<String>,

    undo: Vec<UndoStep>,
    redo: Vec<UndoStep>,
    /// The step being recorded, and how many operations it is inside of.
    step: Option<UndoStep>,
    depth: u32,
    /// The caret moved: the next edit starts a new undo step.
    step_ended: bool,
    now: f64,
    pending: Pending,
    /// The caret as of the last `caret_changed`.
    reported_caret: Pos,
    cache: Cache,
}

/// Characters with "\r\n" and "\r" turned into "\n".
fn normalized(text: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            chars.next_if_eq(&'\n');
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether a row may end between `c` and the character after it.
fn can_break_after(c: char, next: char) -> bool {
    // Chinese, Japanese and Korean text breaks anywhere.
    let ideographic = |c: char| matches!(c as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF);
    c.is_whitespace() || c == '-' || ideographic(c) || ideographic(next)
}

/// Where the text inserted at `at` ends.
fn end_of(at: Pos, inserted: &[char]) -> Pos {
    match inserted.iter().rposition(|&c| c == '\n') {
        Some(last) => (
            at.0 + inserted.iter().filter(|&&c| c == '\n').count(),
            inserted.len() - last - 1,
        ),
        None => (at.0, at.1 + inserted.len()),
    }
}

/// Where `p` is after `from..to` was removed.
fn after_removal(p: Pos, from: Pos, to: Pos) -> Pos {
    if p <= from {
        p
    } else if p <= to {
        from
    } else if p.0 == to.0 {
        (from.0, from.1 + p.1 - to.1)
    } else {
        (p.0 - (to.0 - from.0), p.1)
    }
}

/// Where `p` is after text from `at` to `end` was inserted. `push`: also when
/// it is right at the insertion.
fn after_insertion(p: Pos, at: Pos, end: Pos, push: bool) -> Pos {
    if p < at || (p == at && !push) {
        p
    } else if p.0 == at.0 {
        (end.0, end.1 + p.1 - at.1)
    } else {
        (p.0 + (end.0 - at.0), p.1)
    }
}

/// Where `p` is after `from..to` was replaced with text that ends at `end`.
/// Positions right at the new text move behind it, except for the end of
/// `selection`, which would grow over it.
fn after_replacing(p: Pos, from: Pos, to: Pos, end: Pos, selection: Option<(Pos, Pos)>) -> Pos {
    let push = selection.is_none_or(|(start, _)| p == start);
    after_insertion(after_removal(p, from, to), from, end, push)
}

fn layout_line(chars: &[char], fonts: &mut Fonts, key: &LayoutKey, generation: u32) -> Layout {
    let mut l = Layout {
        generation,
        starts: vec![0],
        ends: Vec::new(),
        xs: Vec::with_capacity(chars.len()),
    };
    let space = fonts.char_glyph(key.font, ' ', key.size, 1.0).0;
    let tab = (space * key.tab_size.max(1) as f32).max(1.0);
    let mut pen = 0.0;
    let mut prev: Option<char> = None;
    // The last place in this row where the next one could start.
    let mut last_break: Option<(usize, f32)> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let (x, next) = if c == '\t' {
            // The small amount keeps rounding from giving a zero-width tab.
            (pen, (((pen + 0.01) / tab).floor() + 1.0) * tab)
        } else {
            let kern = prev.map_or(0.0, |p| fonts.kerning(key.font, p, c, key.size));
            let x = pen + kern;
            (x, x + fonts.char_glyph(key.font, c, key.size, 1.0).0)
        };
        // Spaces that don't fit hang over the edge instead of wrapping.
        if key.wrap.is_some_and(|w| next > w)
            && !c.is_whitespace()
            && i > *l.starts.last().expect("has a row")
        {
            let (at, end) = last_break.take().unwrap_or((i, pen));
            l.ends.push(end);
            l.starts.push(at);
            l.xs.truncate(at);
            (i, pen, prev) = (at, 0.0, None);
            continue;
        }
        l.xs.push(x);
        pen = next;
        prev = (c != '\t').then_some(c);
        i += 1;
        if i < chars.len() && can_break_after(c, chars[i]) {
            last_break = Some((i, pen));
        }
    }
    l.ends.push(pen);
    l
}

/// Adds a character's quad with the pen at `pen` (on the baseline), on whole
/// screen pixels (MSDF fonts anywhere, so that they zoom smoothly).
fn push_glyph(
    out: &mut Vec<Piece>,
    fonts: &mut Fonts,
    (font, size, oversample): (FontId, f32, f32),
    c: char,
    pen: Vec2,
    color: Color,
    clip: Clip,
) {
    if let (_, Some(q)) = fonts.char_glyph(font, c, size, oversample) {
        let mut offset = pen + q.position;
        if !fonts.is_msdf(font) {
            offset = (offset * oversample).round() / oversample;
        }
        out.push(Piece {
            offset,
            size: q.size,
            color,
            glyph: Some(q),
            clip,
        });
    }
}

// ----------------------------------------------------------------------
// Text, caret and selection
// ----------------------------------------------------------------------

impl TextEdit {
    pub fn new(size: Vec2) -> Self {
        Self {
            size,
            placeholder: String::new(),
            editable: true,
            wrap_mode: LineWrappingMode::None,
            scroll_past_end_of_file: false,
            highlight_current_line: false,
            draw_line_numbers: false,
            tab_size: 4,
            empty_selection_clipboard_enabled: true,
            font: FontId::DEFAULT,
            font_size: 18.0,
            line_spacing: 4.0,
            text_color: Color::WHITE,
            readonly_color: Color::rgba(1.0, 1.0, 1.0, 0.6),
            placeholder_color: Color::rgba(1.0, 1.0, 1.0, 0.4),
            selected_text_color: Color::TRANSPARENT,
            color: Color::hex(0x1d2033),
            caret_color: Color::hex(0xe9f5f3),
            selection_color: Color::rgba(0.16, 0.62, 0.56, 0.55),
            current_line_color: Color::rgba(1.0, 1.0, 1.0, 0.06),
            line_number_color: Color::rgba(1.0, 1.0, 1.0, 0.35),
            stylebox: StyleBox::default(),
            lines: vec![Line::default()],
            caret: (0, 0),
            anchor: None,
            editing: false,
            scroll: Vec2::ZERO,
            reveal: Reveal::None,
            fit_x: None,
            drag: None,
            last_click: None,
            line_clipboard: None,
            undo: Vec::new(),
            redo: Vec::new(),
            step: None,
            depth: 0,
            step_ended: false,
            now: 0.0,
            pending: Pending::default(),
            reported_caret: (0, 0),
            cache: Cache {
                key: None,
                generation: 0,
                tops: Vec::new(),
                tops_dirty: true,
                width: 0.0,
                cursor: 0,
                row_height: 26.0,
                ascent: 18.0,
                gutter: 0.0,
                revision: 0,
            },
        }
    }

    /// The whole text (Godot's `get_text`), lines separated by `'\n'`.
    pub fn text(&self) -> String {
        self.chars_between((0, 0), self.end())
    }

    /// Replaces the text and moves the caret to its start. Like Godot's, this
    /// can be undone and emits `text_set` instead of `text_changed`.
    pub fn set_text(&mut self, text: &str) {
        let changed = self.pending.text_changed;
        self.begin(Action::Other);
        self.replace((0, 0), self.end(), &normalized(text));
        self.set_state(((0, 0), None));
        self.end_complex_operation();
        self.pending.text_changed = changed;
        self.pending.text_set = true;
        self.scroll = Vec2::ZERO;
        self.drag = None;
    }

    /// The text a new node starts with: no signals, nothing to undo.
    pub(crate) fn init_text(&mut self, text: &str) {
        self.set_text(text);
        self.clear_undo_history();
        self.pending = Pending::default();
    }

    pub fn clear(&mut self) {
        self.set_text("");
    }

    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].chars.is_empty()
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// The text of a line (empty if there is no such line).
    pub fn get_line(&self, line: usize) -> String {
        self.lines
            .get(line)
            .map(|l| l.chars.iter().collect())
            .unwrap_or_default()
    }

    /// Characters in a line.
    fn len(&self, line: usize) -> usize {
        self.lines[line].chars.len()
    }

    fn end(&self) -> Pos {
        let last = self.lines.len() - 1;
        (last, self.len(last))
    }

    fn clamp(&self, (line, column): Pos) -> Pos {
        let line = line.min(self.lines.len() - 1);
        (line, column.min(self.len(line)))
    }

    /// Replaces a line's text; the caret keeps its column, and the view stays.
    pub fn set_line(&mut self, line: usize, text: &str) {
        if line >= self.lines.len() {
            return;
        }
        let (caret, anchor) = (self.caret, self.anchor);
        self.begin(Action::Other);
        self.replace((line, 0), (line, self.len(line)), &normalized(text));
        let added = end_of((line, 0), &normalized(text)).0 - line;
        let fix = |p: Pos| if p.0 > line { (p.0 + added, p.1) } else { p };
        self.caret = self.clamp(fix(caret));
        self.anchor = anchor.map(|a| self.clamp(fix(a)));
        self.end_complex_operation();
    }

    /// Inserts a line before `line` (or at the end).
    pub fn insert_line_at(&mut self, line: usize, text: &str) {
        if line < self.lines.len() {
            self.insert_text(&format!("{text}\n"), line, 0);
        } else {
            let (l, c) = self.end();
            self.insert_text(&format!("\n{text}"), l, c);
        }
    }

    /// Removes a whole line.
    pub fn remove_line_at(&mut self, line: usize) {
        if line >= self.lines.len() {
            return;
        }
        let ((a, b), (c, d)) = self.line_with_break(line);
        self.remove_text(a, b, c, d);
    }

    /// What to remove so that `line` is gone: its line break too, or the one
    /// before it for the last line.
    fn line_with_break(&self, line: usize) -> (Pos, Pos) {
        if line + 1 < self.lines.len() {
            ((line, 0), (line + 1, 0))
        } else if line > 0 {
            ((line - 1, self.len(line - 1)), (line, self.len(line)))
        } else {
            ((0, 0), (0, self.len(0)))
        }
    }

    /// Inserts text at a position; a caret or selection there or after it
    /// moves along.
    pub fn insert_text(&mut self, text: &str, line: usize, column: usize) {
        let at = self.clamp((line, column));
        self.begin(Action::Other);
        self.replace(at, at, &normalized(text));
        self.end_complex_operation();
    }

    /// Inserts text at the caret, replacing the selection.
    pub fn insert_text_at_caret(&mut self, text: &str) {
        self.insert_at_caret(&normalized(text), Action::Other);
    }

    fn insert_at_caret(&mut self, text: &[char], action: Action) {
        self.begin(action);
        self.delete_selection();
        self.replace(self.caret, self.caret, text);
        self.end_complex_operation();
        self.caret_moved();
    }

    /// Removes the text between two positions.
    pub fn remove_text(
        &mut self,
        from_line: usize,
        from_col: usize,
        to_line: usize,
        to_col: usize,
    ) {
        let from = self.clamp((from_line, from_col));
        let to = self.clamp((to_line, to_col));
        self.begin(Action::Other);
        self.replace(from.min(to), to.max(from), &[]);
        self.end_complex_operation();
    }

    pub fn caret_line(&self) -> usize {
        self.caret.0
    }

    /// Caret position in its line, in characters.
    pub fn caret_column(&self) -> usize {
        self.caret.1
    }

    /// Moves the caret to a line, keeping its column if the line is long
    /// enough, and scrolls to it.
    pub fn set_caret_line(&mut self, line: usize) {
        self.set_caret(line, self.caret.1);
    }

    pub fn set_caret_column(&mut self, column: usize) {
        self.set_caret(self.caret.0, column);
    }

    /// Moves the caret (clamped to the text) and scrolls to it. As in Godot,
    /// a selection stays and ends at the caret's new place.
    pub fn set_caret(&mut self, line: usize, column: usize) {
        let to = self.clamp((line, column));
        self.move_caret(to, self.has_selection());
    }

    /// Moves the caret; with `extend` the selection grows to follow it,
    /// otherwise it goes away.
    fn move_caret(&mut self, to: Pos, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = to;
        self.step_ended = true;
        self.caret_moved();
    }

    /// The caret was put somewhere: show it, and aim for its x from now on.
    fn caret_moved(&mut self) {
        self.fit_x = None;
        self.reveal = Reveal::Caret;
    }

    fn set_state(&mut self, (caret, anchor): CaretState) {
        self.caret = caret;
        self.anchor = anchor;
        self.caret_moved();
    }

    /// The selection as `((line, column), (line, column))`, first to last.
    pub fn selection(&self) -> Option<((usize, usize), (usize, usize))> {
        let a = self.anchor?;
        (a != self.caret).then(|| (a.min(self.caret), a.max(self.caret)))
    }

    pub fn has_selection(&self) -> bool {
        self.selection().is_some()
    }

    /// The selected text (Godot's `get_selected_text`).
    pub fn selected_text(&self) -> String {
        self.selection()
            .map(|(a, b)| self.chars_between(a, b))
            .unwrap_or_default()
    }

    fn chars_between<T: Default + Extend<char>>(&self, from: Pos, to: Pos) -> T {
        let mut out = T::default();
        for l in from.0..=to.0 {
            let a = if l == from.0 { from.1 } else { 0 };
            let b = if l == to.0 { to.1 } else { self.len(l) };
            out.extend(self.lines[l].chars[a..b].iter().copied());
            if l != to.0 {
                out.extend(['\n']);
            }
        }
        out
    }

    /// Selects from one position to another; the caret goes to the second.
    pub fn select(
        &mut self,
        origin_line: usize,
        origin_column: usize,
        caret_line: usize,
        caret_column: usize,
    ) {
        let origin = self.clamp((origin_line, origin_column));
        let caret = self.clamp((caret_line, caret_column));
        self.set_state((caret, Some(origin)));
        self.step_ended = true;
    }

    /// Selects everything (without scrolling to the end).
    pub fn select_all(&mut self) {
        let ((l, c), reveal) = (self.end(), self.reveal);
        self.select(0, 0, l, c);
        self.reveal = reveal;
    }

    pub fn deselect(&mut self) {
        self.anchor = None;
    }

    pub fn select_word_under_caret(&mut self) {
        let line = self.caret.0;
        let (a, b) = word_at(&self.lines[line].chars, self.caret.1);
        self.select(line, a, line, b);
    }

    /// The word the caret is in or in front of (Godot's `get_word_under_caret`).
    pub fn word_under_caret(&self) -> String {
        let chars = &self.lines[self.caret.0].chars;
        let (a, b) = word_at(chars, self.caret.1);
        chars[a..b].iter().collect()
    }

    /// Removes the selected text.
    pub fn delete_selection(&mut self) {
        if let Some((a, b)) = self.selection() {
            self.begin(Action::Other);
            self.replace(a, b, &[]);
            self.end_complex_operation();
            self.caret_moved();
        }
        self.anchor = None;
    }

    pub fn is_editing(&self) -> bool {
        self.editing
    }

    /// What copying takes: the selection, or the caret's line.
    pub(crate) fn copied_text(&self) -> String {
        if self.has_selection() {
            self.selected_text()
        } else if self.empty_selection_clipboard_enabled && !self.is_empty() {
            self.get_line(self.caret.0) + "\n"
        } else {
            String::new()
        }
    }
}

// ----------------------------------------------------------------------
// Editing and undo
// ----------------------------------------------------------------------

impl TextEdit {
    /// Replaces `from..to`, moving the caret and the selection with the text
    /// around them and recording it for undo. Inside `begin` and
    /// `end_complex_operation`.
    fn replace(&mut self, from: Pos, to: Pos, inserted: &[char]) {
        if from == to && inserted.is_empty() {
            return;
        }
        let removed = self.apply(from, to, inserted);
        let end = end_of(from, inserted);
        let selection = self.selection();
        let moved = |p: Pos| after_replacing(p, from, to, end, selection);
        if (from.0..=to.0).contains(&self.caret.0) {
            self.fit_x = None;
        }
        let state = (moved(self.caret), self.anchor.map(moved));
        (self.caret, self.anchor) = state;
        if let Some(step) = &mut self.step {
            step.edits.push(Edit {
                at: from,
                removed,
                inserted: inserted.to_vec(),
            });
        }
    }

    /// Changes the lines and notes it for signals; returns what was removed.
    fn apply(&mut self, from: Pos, to: Pos, inserted: &[char]) -> Vec<char> {
        let removed = self.chars_between(from, to);
        let selection = self.selection();
        if let Some(Drag::Select { origin, .. }) = &mut self.drag {
            // The mouse is still held, and what it started on moves along.
            let end = end_of(from, inserted);
            for p in [&mut origin.0, &mut origin.1] {
                *p = after_replacing(*p, from, to, end, selection);
            }
        }
        let line = &mut self.lines[from.0];
        if from.0 == to.0 && !inserted.contains(&'\n') {
            line.chars.splice(from.1..to.1, inserted.iter().copied());
            line.layout = None;
        } else {
            let mut chars: Vec<char> = line.chars[..from.1].to_vec();
            chars.extend_from_slice(inserted);
            chars.extend_from_slice(&self.lines[to.0].chars[to.1..]);
            let lines: Vec<Line> = chars
                .split(|&c| c == '\n')
                .map(|l| Line {
                    chars: l.to_vec(),
                    layout: None,
                })
                .collect();
            self.lines.splice(from.0..=to.0, lines);
        }
        self.cache.tops_dirty = true;
        self.cache.revision += 1;
        self.cache.cursor = self.cache.cursor.min(from.0);
        if from != to {
            self.pending.lines.push((to.0, from.0));
        }
        if !inserted.is_empty() {
            let end = end_of(from, inserted);
            self.pending.lines.push((from.0, end.0));
        }
        self.pending.text_changed = true;
        removed
    }

    fn begin(&mut self, action: Action) {
        self.depth += 1;
        if self.depth == 1 {
            self.start_step(action);
        }
    }

    fn start_step(&mut self, action: Action) {
        self.step = Some(UndoStep {
            action,
            edits: Vec::new(),
            before: (self.caret, self.anchor),
            after: (self.caret, self.anchor),
            time: self.now,
        });
    }

    /// Everything until [`Self::end_complex_operation`] is undone as one step.
    pub fn begin_complex_operation(&mut self) {
        self.begin(Action::Other);
    }

    pub fn end_complex_operation(&mut self) {
        self.depth = self.depth.saturating_sub(1);
        if self.depth == 0 {
            self.finish_step();
        }
    }

    /// Puts the recorded step, if it did anything, on the undo stack.
    fn finish_step(&mut self) {
        let Some(mut step) = self.step.take().filter(|s| !s.edits.is_empty()) else {
            return;
        };
        step.after = (self.caret, self.anchor);
        self.redo.clear();
        if !self.editable {
            // Godot records nothing then; older steps no longer fit the text.
            self.undo.clear();
            return;
        }
        let ended = std::mem::take(&mut self.step_ended);
        if let Some(last) = self.undo.last_mut()
            && step.action != Action::Other
            && last.action == step.action
            && !ended
            && last.after == step.before
            && step.time - last.time <= IDLE
        {
            for e in step.edits {
                match last.edits.last_mut() {
                    // Typed right after: the same piece of text.
                    Some(l) if e.removed.is_empty() && end_of(l.at, &l.inserted) == e.at => {
                        l.inserted.extend(e.inserted);
                    }
                    _ => last.edits.push(e),
                }
            }
            last.after = step.after;
            last.time = step.time;
            return;
        }
        self.undo.push(step);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    pub fn has_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn has_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Takes the last step back, caret and selection included. Inside a
    /// complex operation that is what it did so far; the rest of it becomes
    /// another step.
    pub fn undo(&mut self) {
        self.finish_step();
        if let Some(step) = self.undo.pop() {
            for e in step.edits.iter().rev() {
                self.apply(e.at, end_of(e.at, &e.inserted), &e.removed);
            }
            self.set_state(step.before);
            self.step_ended = true;
            self.redo.push(step);
        }
        self.restart_step();
    }

    pub fn redo(&mut self) {
        self.finish_step();
        if let Some(step) = self.redo.pop() {
            for e in &step.edits {
                self.apply(e.at, end_of(e.at, &e.removed), &e.inserted);
            }
            self.set_state(step.after);
            self.step_ended = true;
            self.undo.push(step);
        }
        self.restart_step();
    }

    pub fn clear_undo_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.restart_step();
    }

    /// Records from here on if a complex operation is open.
    fn restart_step(&mut self) {
        if self.depth > 0 {
            self.start_step(Action::Other);
        }
    }

    /// The position a word before `p`, crossing lines.
    fn word_before(&self, (line, col): Pos) -> Pos {
        if col > 0 {
            (line, word_left(&self.lines[line].chars, col))
        } else {
            self.before((line, col))
        }
    }

    fn word_after(&self, (line, col): Pos) -> Pos {
        if col < self.len(line) {
            (line, word_right(&self.lines[line].chars, col))
        } else {
            self.after((line, col))
        }
    }

    /// The position one character before `p`, crossing lines.
    fn before(&self, (line, col): Pos) -> Pos {
        if col > 0 {
            (line, col - 1)
        } else if line > 0 {
            (line - 1, self.len(line - 1))
        } else {
            (0, 0)
        }
    }

    fn after(&self, (line, col): Pos) -> Pos {
        if col < self.len(line) {
            (line, col + 1)
        } else if line + 1 < self.lines.len() {
            (line + 1, 0)
        } else {
            (line, col)
        }
    }

    /// Backspace and Delete: the selection, else from the caret to `to`.
    fn delete_to(&mut self, to: Pos, action: Action) {
        if self.has_selection() {
            return self.delete_selection();
        }
        self.anchor = None;
        self.begin(action);
        self.replace(self.caret.min(to), self.caret.max(to), &[]);
        self.end_complex_operation();
        self.caret_moved();
    }

    fn cut(&mut self) {
        if self.has_selection() {
            self.delete_selection();
        } else if self.empty_selection_clipboard_enabled {
            let column = self.caret.1;
            self.begin(Action::Other);
            self.remove_line_at(self.caret.0);
            let to = self.clamp((self.caret.0, column));
            self.set_state((to, None));
            self.end_complex_operation();
        }
    }

    fn paste(&mut self, text: &str) {
        let text: Vec<char> = normalized(text)
            .into_iter()
            .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
            .collect();
        // A line copied without a selection comes back as a line.
        let whole_line = !self.has_selection()
            && self
                .line_clipboard
                .as_ref()
                .is_some_and(|l| l.chars().eq(text.iter().copied()));
        if whole_line {
            let at = (self.caret.0, 0);
            self.begin(Action::Other);
            self.replace(at, at, &text);
            self.end_complex_operation();
            self.caret_moved();
        } else {
            self.insert_at_caret(&text, Action::Other);
        }
    }

    /// Applies one input event. Returns text for the clipboard.
    fn text_event(&mut self, event: TextEvent, fonts: &mut Fonts) -> Option<String> {
        use TextEvent as T;
        let caret = self.caret;
        match event {
            T::Text(t) if self.editable => {
                let t: Vec<char> = t.chars().filter(|c| !c.is_control()).collect();
                self.insert_at_caret(&t, Action::Typing);
            }
            T::Tab if self.editable => self.insert_at_caret(&['\t'], Action::Typing),
            T::Enter if self.editable => self.insert_at_caret(&['\n'], Action::Other),
            T::Paste(t) if self.editable => self.paste(&t),
            T::Backspace if self.editable => self.delete_to(self.before(caret), Action::Backspace),
            T::Delete if self.editable => self.delete_to(self.after(caret), Action::Delete),
            T::DeleteWordLeft if self.editable => {
                self.delete_to(self.word_before(caret), Action::Other);
            }
            T::DeleteWordRight if self.editable => {
                self.delete_to(self.word_after(caret), Action::Other);
            }
            T::Undo if self.editable => self.undo(),
            T::Redo if self.editable => self.redo(),
            T::Copy | T::Cut => {
                let text = self.copied_text();
                self.line_clipboard = (!self.has_selection()).then(|| text.clone());
                if event == T::Cut && self.editable {
                    self.cut();
                }
                return (!text.is_empty()).then_some(text);
            }
            // Without Shift, an arrow collapses a selection to its side.
            T::Left => {
                let to = self.selection().map_or(self.before(caret), |(a, _)| a);
                self.move_caret(to, false);
            }
            T::Right => {
                let to = self.selection().map_or(self.after(caret), |(_, b)| b);
                self.move_caret(to, false);
            }
            T::SelectLeft => self.move_caret(self.before(caret), true),
            T::SelectRight => self.move_caret(self.after(caret), true),
            T::WordLeft => self.move_caret(self.word_before(caret), false),
            T::WordRight => self.move_caret(self.word_after(caret), false),
            T::SelectWordLeft => self.move_caret(self.word_before(caret), true),
            T::SelectWordRight => self.move_caret(self.word_after(caret), true),
            T::Up => self.move_rows(-1, false, fonts),
            T::Down => self.move_rows(1, false, fonts),
            T::SelectUp => self.move_rows(-1, true, fonts),
            T::SelectDown => self.move_rows(1, true, fonts),
            T::PageUp => self.move_page(-1, false, fonts),
            T::PageDown => self.move_page(1, false, fonts),
            T::SelectPageUp => self.move_page(-1, true, fonts),
            T::SelectPageDown => self.move_page(1, true, fonts),
            T::Home | T::SelectHome => {
                let to = self.home(fonts);
                self.move_caret(to, event == T::SelectHome);
            }
            T::End | T::SelectEnd => {
                let to = self.row_end(fonts);
                self.move_caret(to, event == T::SelectEnd);
            }
            T::DocumentStart => self.move_caret((0, 0), false),
            T::DocumentEnd => self.move_caret(self.end(), false),
            T::SelectDocumentStart => self.move_caret((0, 0), true),
            T::SelectDocumentEnd => self.move_caret(self.end(), true),
            T::SelectAll => self.select_all(),
            _ => {}
        }
        None
    }

    /// Where Home goes: the start of a wrapped row, then the first character
    /// that is not blank, then column 0 and back.
    fn home(&mut self, fonts: &mut Fonts) -> Pos {
        let (line, col) = self.caret;
        let layout = self.layout(line, fonts);
        let (row, _) = layout.locate(col);
        let start = layout.starts[row];
        if row > 0 && col != start {
            return (line, start);
        }
        let chars = &self.lines[line].chars;
        let text = chars.iter().position(|c| !c.is_whitespace());
        let text = text.unwrap_or(chars.len());
        (line, if col == text { 0 } else { text })
    }

    /// Where End goes: the end of a wrapped row, then of the line.
    fn row_end(&mut self, fonts: &mut Fonts) -> Pos {
        let (line, col) = self.caret;
        let layout = self.layout(line, fonts);
        let last = layout.last_column(layout.locate(col).0);
        (line, if col == last { self.len(line) } else { last })
    }

    /// Up and down: a row further at the same x, or to the end of the text.
    fn move_rows(&mut self, by: i32, extend: bool, fonts: &mut Fonts) {
        let x = self.aimed_x(fonts);
        let to = self.next_row(self.caret, x, by, fonts);
        self.move_caret(
            to.unwrap_or(if by < 0 { (0, 0) } else { self.end() }),
            extend,
        );
        self.fit_x = to.map(|_| x);
    }

    fn move_page(&mut self, by: i32, extend: bool, fonts: &mut Fonts) {
        let x = self.aimed_x(fonts);
        let mut to = self.caret;
        let rows = self.visible_line_count().max(1);
        for _ in 0..rows {
            let Some(p) = self.next_row(to, x, by, fonts) else {
                break;
            };
            to = p;
        }
        self.move_caret(to, extend);
        self.fit_x = Some(x);
        // The view moves along, so the caret stays where it is on screen.
        self.scroll.y = (self.scroll.y + by as f32 * rows as f32).max(0.0);
    }

    fn aimed_x(&mut self, fonts: &mut Fonts) -> f32 {
        let (line, col) = self.caret;
        match self.fit_x {
            Some(x) => x,
            None => self.layout(line, fonts).locate(col).1,
        }
    }

    /// The position at `x` in the row above or below `(line, col)`'s.
    fn next_row(&mut self, (line, col): Pos, x: f32, by: i32, fonts: &mut Fonts) -> Option<Pos> {
        let layout = self.layout(line, fonts);
        let (row, _) = layout.locate(col);
        let (line, row) = if by < 0 {
            if row > 0 {
                (line, row - 1)
            } else {
                let line = line.checked_sub(1)?;
                (line, self.layout(line, fonts).starts.len() - 1)
            }
        } else if row + 1 < layout.starts.len() {
            (line, row + 1)
        } else if line + 1 < self.lines.len() {
            (line + 1, 0)
        } else {
            return None;
        };
        Some((line, self.layout(line, fonts).column_at(row, x, false)))
    }
}

// ----------------------------------------------------------------------
// Layout and scrolling
// ----------------------------------------------------------------------

impl TextEdit {
    fn margins(&self) -> [f32; 4] {
        self.stylebox.content_margins.unwrap_or(PAD)
    }

    /// Height of a row of text (Godot's `get_line_height`).
    pub fn line_height(&self) -> f32 {
        self.cache.row_height
    }

    /// Rows that fit in the control (Godot's `get_visible_line_count`).
    pub fn visible_line_count(&self) -> usize {
        (self.visible_rows() + 0.001) as usize
    }

    fn visible_rows(&self) -> f32 {
        self.view().text.1.y / self.cache.row_height
    }

    /// Rows of the whole text, wrapped ones counted (Godot's
    /// `get_total_visible_line_count`).
    pub fn total_row_count(&self) -> usize {
        self.cache.tops.last().map_or(1, |&t| t as usize)
    }

    /// The scroll position in rows (Godot's `scroll_vertical`).
    pub fn scroll_vertical(&self) -> f32 {
        self.scroll.y
    }

    /// Scrolls to a row (limited before the next frame is drawn).
    pub fn set_scroll_vertical(&mut self, rows: f32) {
        self.scroll.y = rows.max(0.0);
        self.reveal = Reveal::None;
    }

    /// How far it is scrolled sideways, in pixels.
    pub fn scroll_horizontal(&self) -> f32 {
        self.scroll.x
    }

    pub fn set_scroll_horizontal(&mut self, pixels: f32) {
        self.scroll.x = pixels.max(0.0);
        self.reveal = Reveal::None;
    }

    /// The line at the top of the control.
    pub fn first_visible_line(&self) -> usize {
        self.line_at_row(self.scroll.y as usize)
    }

    /// Scrolls so that the caret is visible.
    pub fn adjust_viewport_to_caret(&mut self) {
        self.reveal = Reveal::Caret;
    }

    /// Scrolls so that the caret's row is in the middle.
    pub fn center_viewport_to_caret(&mut self) {
        self.reveal = Reveal::Center;
    }

    /// The line that `row` belongs to.
    fn line_at_row(&self, row: usize) -> usize {
        let tops = &self.cache.tops;
        let line = tops.partition_point(|&t| t as usize <= row);
        line.saturating_sub(1).min(self.lines.len() - 1)
    }

    fn view(&self) -> View {
        let [l, t, r, b] = self.margins();
        let c = &self.cache;
        let rows = self.total_row_count();
        let room = (self.size - Vec2::new(l + c.gutter + r, t + b)).max(Vec2::ONE);
        let wraps = self.wrap_mode == LineWrappingMode::Boundary;
        let height = rows as f32 * c.row_height;
        let tall = |h: f32| height > h + 0.5 || (self.scroll_past_end_of_file && rows > 1);
        let bar = |on: bool| if on { BAR } else { 0.0 };
        let wide = |w: f32| !wraps && c.width + CARET_WIDTH > w + 0.5;
        let v = tall(room.y);
        let h = wide(room.x - bar(v));
        // A horizontal bar can make the vertical one needed.
        let v = v || tall(room.y - bar(h));
        View {
            text: (
                Vec2::new(l + c.gutter, t),
                (room - Vec2::new(bar(v), bar(h))).max(Vec2::ONE),
            ),
            bars: [h, v],
        }
    }

    /// The rectangle a [`Piece`] is cut to: inside the control, also when the
    /// line numbers alone are wider than it.
    fn clip_area(&self, clip: Clip) -> Area {
        let frame = Vec2::splat(BAR_INSET);
        let (at, size) = self.view().text;
        let (from, to) = match clip {
            Clip::Box => (frame, self.size - frame),
            // A pixel more, for letters that lean out of their box.
            Clip::Text => (at - Vec2::X, at + size + Vec2::X),
            Clip::Numbers => (Vec2::new(frame.x, at.y), Vec2::new(at.x, at.y + size.y)),
        };
        let (from, to) = (from.max(Vec2::ZERO), to.min(self.size));
        (from, to - from)
    }

    /// Furthest scroll offset (pixels, rows).
    fn max_scroll(&self) -> Vec2 {
        let v = self.view();
        let rows = self.total_row_count() as f32;
        let x = if v.bars[0] {
            (self.cache.width + CARET_WIDTH - v.text.1.x).max(0.0)
        } else {
            0.0
        };
        let y = if self.scroll_past_end_of_file {
            rows - 1.0
        } else {
            // Whole rows, so that the top one is not cut.
            (rows - v.text.1.y / self.cache.row_height - 0.001).ceil()
        };
        Vec2::new(x, y.max(0.0))
    }

    /// Track and grabber of a bar, when it shows (axis 0 is horizontal).
    fn bar_rects(&self, axis: usize) -> Option<(Area, Area)> {
        let v = self.view();
        if !v.bars[axis] {
            return None;
        }
        let room = self.size - Vec2::splat(BAR_INSET * 2.0);
        let other = if v.bars[1 - axis] { BAR } else { 0.0 };
        let mut pos = Vec2::splat(BAR_INSET);
        pos[1 - axis] = self.size[1 - axis] - BAR - BAR_INSET;
        let mut size = Vec2::splat(BAR);
        size[axis] = (room[axis] - other).max(1.0);
        let shown = if axis == 0 {
            v.text.1.x
        } else {
            self.visible_rows()
        };
        let max = self.max_scroll()[axis].max(0.001);
        let len = size[axis];
        let grab = (len * shown / (shown + max)).clamp(BAR * 2.0, len.max(BAR * 2.0));
        let (mut grab_pos, mut grab_size) = (pos, size);
        grab_pos[axis] += (len - grab) * (self.scroll[axis] / max).clamp(0.0, 1.0);
        grab_size[axis] = grab;
        Some(((pos, size), (grab_pos, grab_size)))
    }

    /// Rows a line takes: known, or a guess before it was measured.
    fn row_count(&self, line: usize) -> u32 {
        let Some(LayoutKey {
            wrap: Some(width),
            size,
            ..
        }) = self.cache.key
        else {
            return 1;
        };
        let line = &self.lines[line];
        match &line.layout {
            Some(l) => l.starts.len() as u32,
            None => ((line.chars.len() as f32 * size * 0.5 / width).ceil() as u32).max(1),
        }
    }

    /// Adds up the rows again after lines changed.
    fn sync_rows(&mut self) {
        if !std::mem::take(&mut self.cache.tops_dirty) {
            return;
        }
        let mut tops = std::mem::take(&mut self.cache.tops);
        tops.clear();
        tops.push(0);
        let mut top = 0;
        let mut width: f32 = 0.0;
        for (i, line) in self.lines.iter().enumerate() {
            top += self.row_count(i);
            tops.push(top);
            if let Some(l) = &line.layout {
                width = width.max(l.ends[0]);
            }
        }
        self.cache.tops = tops;
        self.cache.width = width;
    }

    /// Measures a line if needed; returns how many rows it grew by.
    fn measure(&mut self, i: usize, fonts: &mut Fonts) -> i64 {
        let Some(key) = self.cache.key else {
            return 0;
        };
        let generation = self.cache.generation;
        let line = &self.lines[i];
        if line
            .layout
            .as_ref()
            .is_some_and(|l| l.generation == generation)
        {
            return 0;
        }
        let rows = self.row_count(i);
        let layout = layout_line(&line.chars, fonts, &key, generation);
        self.lines[i].layout = Some(Box::new(layout));
        self.cache.tops_dirty = true;
        self.row_count(i) as i64 - rows as i64
    }

    /// A line's layout, up to date.
    fn layout(&mut self, line: usize, fonts: &mut Fonts) -> &Layout {
        if self.cache.key.is_none() {
            self.prepare(fonts);
        }
        self.sync_rows();
        let top = self.first_visible_line();
        let grew = self.measure(line, fonts);
        if line < top {
            self.scroll.y = (self.scroll.y + grew as f32).max(0.0);
        }
        self.sync_rows();
        self.lines[line].layout.as_ref().expect("measured")
    }

    fn clamp_scroll(&mut self) {
        self.scroll = self.scroll.clamp(Vec2::ZERO, self.max_scroll());
    }

    /// Measures the lines in view and some of the others.
    fn prepare(&mut self, fonts: &mut Fonts) {
        let size = if fonts.is_msdf(self.font) {
            self.font_size.max(1.0)
        } else {
            self.font_size.round().max(1.0)
        };
        let c = &mut self.cache;
        c.row_height = (fonts.line_height(self.font, size) + self.line_spacing)
            .round()
            .max(1.0);
        c.ascent = fonts.ascent(self.font, size);
        c.gutter = if self.draw_line_numbers {
            // Room for at least three digits, Godot's `line_numbers_min_digits`.
            let digits = self.lines.len().ilog10().max(2) + 1;
            let digit = fonts.char_glyph(self.font, '0', size, 1.0).0;
            (digits as f32 * digit + GUTTER_PAD * 2.0).round()
        } else {
            0.0
        };
        let gutter = c.gutter;
        let [l, _, r, _] = self.margins();
        // Room for the bar is always kept: text would otherwise wrap again
        // when the bar appears.
        let width = (self.size.x - l - r - gutter - BAR).max(size);
        let key = LayoutKey {
            font: self.font,
            size,
            tab_size: self.tab_size,
            wrap: (self.wrap_mode == LineWrappingMode::Boundary).then_some(width),
        };
        if self.cache.key != Some(key) {
            // Keep the same line at the top.
            self.sync_rows();
            let top = self.first_visible_line();
            let within = self.scroll.y - self.cache.tops[top] as f32;
            self.cache.key = Some(key);
            self.cache.generation += 1;
            self.cache.cursor = 0;
            self.cache.tops_dirty = true;
            self.measure(top, fonts);
            self.sync_rows();
            let rows = self.cache.tops[top + 1] - self.cache.tops[top];
            self.scroll.y = self.cache.tops[top] as f32 + within.min(rows as f32 - 1.0).max(0.0);
        }
        self.sync_rows();
        self.clamp_scroll();
        let top = self.first_visible_line();
        let bottom = self.scroll.y + self.size.y / self.cache.row_height;
        let mut row = self.cache.tops[top] as f32;
        for line in top..self.lines.len() {
            if row > bottom {
                break;
            }
            self.measure(line, fonts);
            row += self.row_count(line) as f32;
        }
        let mut budget = LAYOUT_BUDGET;
        while self.cache.cursor < self.lines.len() && budget > 0 {
            let line = self.cache.cursor;
            let dirty = std::mem::take(&mut self.cache.tops_dirty);
            let grew = self.measure(line, fonts);
            if self.cache.tops_dirty {
                budget = budget.saturating_sub(self.len(line) + 1);
            }
            self.cache.tops_dirty |= dirty;
            if line < top {
                self.scroll.y += grew as f32;
            }
            self.cache.cursor += 1;
        }
        self.sync_rows();
        self.clamp_scroll();
    }

    /// Ready to draw: lines measured, and the caret scrolled to if it moved.
    fn settle(&mut self, fonts: &mut Fonts) {
        self.prepare(fonts);
        let reveal = std::mem::take(&mut self.reveal);
        if reveal == Reveal::None {
            return;
        }
        let (line, col) = self.caret;
        let (row, x) = self.layout(line, fonts).locate(col);
        let row = self.cache.tops[line] as f32 + row as f32;
        let (rows, width) = (self.visible_rows(), self.view().text.1.x);
        if reveal == Reveal::Center {
            self.scroll = Vec2::new(0.0, (row - (rows - 1.0) * 0.5).floor().max(0.0));
        } else if row < self.scroll.y {
            self.scroll.y = row;
        } else if row + 1.0 > self.scroll.y + rows + 0.001 {
            self.scroll.y = (row + 1.0 - rows - 0.001).ceil().min(row);
        }
        if x < self.scroll.x {
            // With some of the text before it.
            self.scroll.x = (x - width * 0.2).max(0.0);
        } else if x + CARET_WIDTH > self.scroll.x + width {
            self.scroll.x = x + CARET_WIDTH - width;
        }
        self.prepare(fonts);
    }

    /// Top left of the caret at a position, inside the control.
    fn point_of(&mut self, p: Pos, fonts: &mut Fonts) -> Vec2 {
        let (row, x) = self.layout(p.0, fonts).locate(p.1);
        let row = self.cache.tops[p.0] as f32 + row as f32 - self.scroll.y;
        let area = self.view().text.0;
        area + Vec2::new(x - self.scroll.x, row * self.cache.row_height)
    }

    /// The position closest to a point inside the control, or with `cell` the
    /// character under it.
    fn position_at(&mut self, local: Vec2, cell: bool, fonts: &mut Fonts) -> Pos {
        self.prepare(fonts);
        let p = local - self.view().text.0;
        let row = (p.y / self.cache.row_height + self.scroll.y).floor();
        if row >= self.total_row_count() as f32 {
            return self.end();
        }
        let row = row.max(0.0) as usize;
        let line = self.line_at_row(row);
        let row = row - self.cache.tops[line] as usize;
        let x = p.x + self.scroll.x;
        let layout = self.layout(line, fonts);
        let row = row.min(layout.starts.len() - 1);
        (line, layout.column_at(row, x, cell))
    }

    /// Everything inside the box, back to front, cut to where it may show.
    pub(crate) fn pieces(&mut self, fonts: &mut Fonts, oversample: f32) -> Vec<Piece> {
        self.settle(fonts);
        let View {
            text: (at, size), ..
        } = self.view();
        let k = oversample.clamp(0.25, 8.0);
        let face = (self.font, self.font_size, k);
        let msdf = fonts.is_msdf(self.font);
        let snap = |x: f32| if msdf { x } else { x.round() };
        let row_height = self.cache.row_height;
        let baseline = (self.line_spacing * 0.5 + self.cache.ascent).round();
        let mut back = Vec::new();
        let mut glyphs = Vec::new();
        let rect = |offset: Vec2, size: Vec2, color: Color, clip: Clip| Piece {
            offset,
            size,
            color,
            glyph: None,
            clip,
        };

        if self.is_empty() && !self.placeholder.is_empty() {
            let key = self.cache.key.expect("prepared");
            let mut y = at.y;
            for line in normalized(&self.placeholder).split(|&c| c == '\n') {
                let l = layout_line(line, fonts, &key, 0);
                for (i, &c) in line.iter().enumerate().filter(|(_, c)| **c != '\t') {
                    let (row, x) = l.locate(i);
                    let pen = Vec2::new(at.x + x, y + row as f32 * row_height + baseline);
                    push_glyph(
                        &mut glyphs,
                        fonts,
                        face,
                        c,
                        pen,
                        self.placeholder_color,
                        Clip::Text,
                    );
                }
                y += l.starts.len() as f32 * row_height;
            }
        }

        let selection = self.selection();
        let color = if self.editable {
            self.text_color
        } else {
            self.readonly_color
        };
        let selected_color = if self.selected_text_color.a > 0.0 {
            self.selected_text_color
        } else {
            color
        };
        let caret_at = self.caret;
        let (caret_row, caret_x) = self.layout(caret_at.0, fonts).locate(caret_at.1);
        let mut caret = None;
        let first = self.first_visible_line();
        let mut y = (at.y + (self.cache.tops[first] as f32 - self.scroll.y) * row_height).round();
        'lines: for (i, line) in self.lines.iter().enumerate().skip(first) {
            let l = line.layout.as_ref().expect("in view, so measured");
            for row in 0..l.starts.len() {
                if y >= self.size.y {
                    break 'lines;
                }
                if y + row_height <= 0.0 {
                    y += row_height;
                    continue;
                }
                let (start, end) = l.row_range(row);
                let last_row = row + 1 == l.starts.len();
                let left = at.x - self.scroll.x;
                if (i, row) == (self.caret.0, caret_row) {
                    if self.highlight_current_line {
                        let row = Vec2::new(self.size.x, row_height);
                        back.push(rect(
                            Vec2::new(0.0, y),
                            row,
                            self.current_line_color,
                            Clip::Box,
                        ));
                    }
                    // Spaces hanging over the edge leave the caret at it.
                    let x = caret_x.min((self.scroll.x + size.x - CARET_WIDTH).max(0.0));
                    let h = (row_height - self.line_spacing + 2.0)
                        .max(4.0)
                        .min(row_height);
                    caret = Some(rect(
                        Vec2::new(snap(left + x), y + ((row_height - h) * 0.5).round()),
                        Vec2::new(CARET_WIDTH, h),
                        self.caret_color,
                        Clip::Text,
                    ));
                }
                if self.draw_line_numbers && row == 0 {
                    let number = (i + 1).to_string();
                    let digit = fonts.char_glyph(self.font, '0', self.font_size, 1.0).0;
                    let mut x = at.x - GUTTER_PAD - number.len() as f32 * digit;
                    for c in number.chars() {
                        // Each digit in a cell of the same width, so that
                        // numbers line up.
                        let own = fonts.char_glyph(self.font, c, self.font_size, 1.0).0;
                        let pen = Vec2::new(x + (digit - own) * 0.5, y + baseline);
                        push_glyph(
                            &mut glyphs,
                            fonts,
                            face,
                            c,
                            pen,
                            self.line_number_color,
                            Clip::Numbers,
                        );
                        x += digit;
                    }
                }
                let selected = selection.and_then(|(a, b)| {
                    let (from, to) = (a.max((i, start)), b.min((i, end)));
                    let break_selected = last_row && a <= (i, end) && b > (i, end);
                    (from < to || break_selected).then_some((from.1, to.1, break_selected))
                });
                if let Some((from, to, break_selected)) = selected {
                    let x = |c: usize| if c < end { l.xs[c] } else { l.ends[row] };
                    let (x0, mut x1) = (x(from), x(to));
                    if break_selected {
                        // The line break shows as a bit of space.
                        x1 += (self.font_size * 0.35).round();
                    }
                    let (x0, x1) = (snap(left + x0), snap(left + x1));
                    back.push(rect(
                        Vec2::new(x0, y),
                        Vec2::new(x1 - x0, row_height),
                        self.selection_color,
                        Clip::Text,
                    ));
                }
                let xs = &l.xs[start..end];
                let from = xs
                    .partition_point(|&x| x <= self.scroll.x)
                    .saturating_sub(1);
                let to = xs.partition_point(|&x| x <= self.scroll.x + size.x);
                for c in start + from..start + to {
                    if line.chars[c] == '\t' {
                        continue;
                    }
                    let inside = selection.is_some_and(|(a, b)| a <= (i, c) && (i, c) < b);
                    let color = if inside { selected_color } else { color };
                    let pen = Vec2::new(left + l.xs[c], y + baseline);
                    push_glyph(
                        &mut glyphs,
                        fonts,
                        face,
                        line.chars[c],
                        pen,
                        color,
                        Clip::Text,
                    );
                }
                y += row_height;
            }
        }
        back.append(&mut glyphs);
        if self.editing && self.editable {
            back.extend(caret);
        }
        for axis in 0..2 {
            if let Some(((track, len), (grabber, grab_len))) = self.bar_rects(axis) {
                let mut inset = Vec2::ZERO;
                inset[1 - axis] = 2.0;
                back.push(rect(
                    track,
                    len,
                    Color::rgba(1.0, 1.0, 1.0, 0.08),
                    Clip::Box,
                ));
                back.push(rect(
                    grabber + inset,
                    grab_len - inset * 2.0,
                    Color::rgba(1.0, 1.0, 1.0, 0.45),
                    Clip::Box,
                ));
            }
        }
        let areas = [Clip::Box, Clip::Text, Clip::Numbers].map(|c| (c, self.clip_area(c)));
        back.into_iter()
            .filter_map(|p| {
                let (_, area) = areas.iter().find(|(c, _)| *c == p.clip)?;
                p.cut_to(*area)
            })
            .collect()
    }
}

// ----------------------------------------------------------------------
// Mouse
// ----------------------------------------------------------------------

impl TextEdit {
    /// The word or line at a position.
    fn unit_at(&self, p: Pos, by: SelectBy) -> (Pos, Pos) {
        match by {
            SelectBy::Character => (p, p),
            SelectBy::Word => {
                let (a, b) = word_at(&self.lines[p.0].chars, p.1);
                ((p.0, a), (p.0, b))
            }
            SelectBy::Line if p.0 + 1 < self.lines.len() => ((p.0, 0), (p.0 + 1, 0)),
            SelectBy::Line => ((p.0, 0), self.end()),
        }
    }

    /// A press of the left button on the text or the line numbers.
    fn press(&mut self, local: Vec2, shift: bool, fonts: &mut Fonts) {
        let clicks = match self.last_click {
            Some((t, p, n))
                if self.now - t <= MULTI_CLICK.0 && p.distance(local) <= MULTI_CLICK.1 =>
            {
                n % 3 + 1
            }
            _ => 1,
        };
        self.last_click = Some((self.now, local, clicks));
        let on_numbers = self.draw_line_numbers && local.x < self.view().text.0.x - GUTTER_PAD;
        let by = match clicks {
            _ if on_numbers => SelectBy::Line,
            1 => SelectBy::Character,
            2 => SelectBy::Word,
            _ => SelectBy::Line,
        };
        let at = self.position_at(local, by != SelectBy::Character, fonts);
        let mut origin = self.unit_at(at, by);
        if by == SelectBy::Character {
            self.move_caret(at, shift && self.editing);
            let anchor = self.anchor.unwrap_or(at);
            origin = (anchor, anchor);
        } else {
            self.set_state((origin.1, Some(origin.0)));
            self.step_ended = true;
        }
        self.drag = Some(Drag::Select {
            by,
            origin,
            start: local,
            moved: false,
        });
        // The place was picked on screen: don't scroll it away.
        self.reveal = Reveal::None;
    }

    /// A press on a bar; false if there is none at `local`.
    fn press_bar(&mut self, local: Vec2) -> bool {
        for axis in 0..2 {
            if let Some(((tp, ts), (gp, gs))) = self.bar_rects(axis)
                && local.cmpge(tp).all()
                && local.cmple(tp + ts).all()
            {
                let mut offset = local[axis] - gp[axis];
                if !(0.0..=gs[axis]).contains(&offset) {
                    // Clicking the track centers the grabber there.
                    offset = gs[axis] * 0.5;
                }
                self.drag = Some(Drag::Bar { axis, offset });
                self.follow_drag(local, 0.0, None);
                return true;
            }
        }
        false
    }

    /// The mouse is held after a press: scroll or select.
    fn follow_drag(&mut self, local: Vec2, delta: f32, fonts: Option<&mut Fonts>) {
        match self.drag {
            Some(Drag::Bar { axis, offset }) => {
                if let Some(((tp, ts), (_, gs))) = self.bar_rects(axis) {
                    let t = (local[axis] - offset - tp[axis]) / (ts[axis] - gs[axis]).max(1.0);
                    let mut to = t.clamp(0.0, 1.0) * self.max_scroll()[axis];
                    if axis == 1 {
                        to = to.round();
                    }
                    self.scroll[axis] = to;
                    self.reveal = Reveal::None;
                }
            }
            Some(Drag::Select {
                by,
                origin,
                start,
                moved,
            }) => {
                let Some(fonts) = fonts else { return };
                if !moved && local.distance(start) < 2.0 {
                    return;
                }
                self.drag = Some(Drag::Select {
                    by,
                    origin,
                    start,
                    moved: true,
                });
                // Past an edge: scroll, faster further out.
                let (at, size) = self.view().text;
                let past = |v: f32, lo: f32, hi: f32| (v - hi).max(0.0) - (lo - v).max(0.0);
                let out = Vec2::new(
                    past(local.x, at.x, at.x + size.x),
                    past(local.y, 0.0, self.size.y),
                );
                if out != Vec2::ZERO {
                    // A start speed and more with the distance, per second.
                    for (axis, base, more) in [(0, 100.0, 8.0), (1, 5.0, 0.4)] {
                        if out[axis] != 0.0 {
                            let speed = base * out[axis].signum() + more * out[axis];
                            self.scroll[axis] += speed * delta;
                        }
                    }
                    self.clamp_scroll();
                }
                let inside = local.clamp(at, (at + size - Vec2::ONE).max(at));
                let p = self.position_at(inside, by != SelectBy::Character, fonts);
                let (a, b) = self.unit_at(p, by);
                let state = if a < origin.0 {
                    (a, Some(origin.1))
                } else {
                    (b.max(origin.1), Some(origin.0))
                };
                if state != (self.caret, self.anchor) {
                    self.set_state(state);
                    self.step_ended = true;
                    self.reveal = Reveal::None;
                }
            }
            None => {}
        }
    }
}

impl SceneTree {
    pub fn text_edit(&self, id: NodeId) -> Option<&TextEdit> {
        match &self.node(id)?.kind {
            NodeKind::TextEdit(e) => Some(e),
            _ => None,
        }
    }

    /// Text, caret, selection and settings of a `TextEdit`. Signals for what
    /// is changed here are emitted in the next frame.
    pub fn text_edit_mut(&mut self, id: NodeId) -> Option<&mut TextEdit> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::TextEdit(e) => Some(e),
            _ => None,
        }
    }

    /// The text of a `TextEdit`.
    pub fn text_edit_text(&self, id: NodeId) -> Option<String> {
        self.text_edit(id).map(TextEdit::text)
    }

    /// Replaces a `TextEdit`'s text and moves the caret to its start. Like
    /// Godot's `set_text`, this emits `text_set`, not `text_changed`, and can
    /// be undone (see [`TextEdit::clear_undo_history`]).
    pub fn set_text_edit_text(&mut self, id: NodeId, text: &str) {
        if let Some(e) = self.text_edit_mut(id) {
            e.set_text(text);
            self.emit_text_edit_signals(id);
        }
    }

    /// Starts editing a `TextEdit` and focuses it. A read-only one can be
    /// scrolled and copied from with the keyboard then.
    pub fn edit_text(&mut self, id: NodeId) {
        if self.text_edit(id).is_none_or(|e| e.editing) || self.is_behind_modal(id) {
            return;
        }
        self.focus_text_edit(id);
        self.text_edit_mut(id).expect("checked").editing = true;
        self.input.keyboard_captured = true;
        self.emit_signal(id, "editing_toggled", [Variant::Bool(true)]);
    }

    /// Stops editing a `TextEdit`, keeping its focus.
    pub fn unedit_text(&mut self, id: NodeId) {
        if let Some(e) = self.text_edit_mut(id)
            && e.editing
        {
            e.editing = false;
            // Godot's `deselect_on_focus_loss_enabled`.
            e.anchor = None;
            e.drag = None;
            e.step_ended = true;
            self.emit_signal(id, "editing_toggled", [Variant::Bool(false)]);
        }
    }

    /// Focuses a text edit; whatever else was being edited is not anymore.
    fn focus_text_edit(&mut self, id: NodeId) {
        if let Some(other) = self.focused.filter(|&f| f != id) {
            self.unedit_line(other);
            self.unedit_text(other);
        }
        self.focused = Some(id);
    }

    /// Whether a `TextEdit` has the focus and is being edited.
    pub(crate) fn is_editing_text_edit(&self) -> bool {
        self.focused
            .and_then(|id| self.text_edit(id))
            .is_some_and(TextEdit::is_editing)
    }

    /// Whether what is being edited takes text, so that a phone should show
    /// its on-screen keyboard: not for a read-only `TextEdit`.
    pub fn wants_virtual_keyboard(&self) -> bool {
        self.is_editing_text()
            && self
                .focused
                .and_then(|id| self.text_edit(id))
                .is_none_or(|e| e.editable)
    }

    /// Where a line and column of a `TextEdit` show: the top left of the caret
    /// there, relative to the node (Godot's `get_pos_at_line_column`).
    pub fn text_edit_position(&mut self, id: NodeId, line: usize, column: usize) -> Option<Vec2> {
        self.with_text_edit_fonts(id, |e, fonts| {
            e.settle(fonts);
            e.point_of(e.clamp((line, column)), fonts)
        })
    }

    /// The line and column at a point relative to a `TextEdit` (Godot's
    /// `get_line_column_at_pos`).
    pub fn text_edit_line_column_at(&mut self, id: NodeId, at: Vec2) -> Option<(usize, usize)> {
        self.with_text_edit_fonts(id, |e, fonts| {
            e.settle(fonts);
            e.position_at(at, false, fonts)
        })
    }

    /// Runs `f` with a text edit and the fonts, which measuring text changes.
    fn with_text_edit_fonts<R>(
        &mut self,
        id: NodeId,
        f: impl FnOnce(&mut TextEdit, &mut Fonts) -> R,
    ) -> Option<R> {
        self.text_edit(id)?;
        // Taken out for a moment: both are part of the tree.
        let kind = &mut self.node_mut(id)?.kind;
        let mut kind = std::mem::replace(kind, NodeKind::Node);
        let NodeKind::TextEdit(e) = &mut kind else {
            unreachable!("checked")
        };
        let result = f(e, &mut self.fonts);
        self.node_mut(id)?.kind = kind;
        Some(result)
    }

    /// What is drawn inside a text edit's box.
    pub(crate) fn text_edit_pieces(&mut self, id: NodeId, oversample: f32) -> Vec<Piece> {
        self.with_text_edit_fonts(id, |e, fonts| e.pieces(fonts, oversample))
            .unwrap_or_default()
    }

    /// For platform layers: [`SceneTree::copied_text`], if it may be another
    /// than at the last call. Asking every frame is cheap, also with a long
    /// text selected.
    pub fn take_copied_text_update(&mut self) -> Option<String> {
        let key = self.focused.and_then(|id| {
            let e = self.text_edit(id).filter(|e| e.editing)?;
            Some(CopyKey {
                id,
                revision: e.cache.revision,
                caret: (e.caret, e.anchor),
                whole_line: e.empty_selection_clipboard_enabled,
            })
        });
        // Other controls' texts are short.
        if key.is_some() && key == self.copied_text_key {
            return None;
        }
        self.copied_text_key = key;
        Some(self.copied_text())
    }

    fn text_edits(&self) -> Vec<NodeId> {
        self.nodes_of(Tag::TextEdit)
            .iter()
            .copied()
            .filter(|&id| self.text_edit(id).is_some())
            .collect()
    }

    /// Wheel, scroll bars, clicks and drags of text edits (before scroll
    /// containers, so a text under the mouse scrolls instead of its parent).
    pub(crate) fn update_text_edit_mouse(&mut self, delta: f32) {
        let ids = self.text_edits();
        if ids.is_empty() {
            return;
        }
        let screen = self.input.mouse_position();
        let world = self.screen_to_world(screen);
        let down =
            self.input.is_mouse_button_just_pressed(MouseButton::Left) && !self.press_consumed;
        let held = self.input.is_mouse_button_pressed(MouseButton::Left);
        let shift =
            self.input.is_key_pressed(Key::LeftShift) || self.input.is_key_pressed(Key::RightShift);
        let (mut wheel, pixels) = (self.input.wheel_delta(), self.input.wheel_pixel_delta());
        if shift && wheel.x == 0.0 {
            wheel = Vec2::new(wheel.y, 0.0);
        }
        let now = self.time();
        let mut pressed = None;
        for id in ids.into_iter().rev() {
            // The focus went elsewhere, or the control was hidden.
            if self.focused != Some(id) {
                self.unedit_text(id);
            }
            let e = self.text_edit_mut(id).expect("filtered");
            e.now = now;
            if !self.is_visible_in_tree(id) {
                self.text_edit_mut(id).expect("filtered").drag = None;
                continue;
            }
            let mouse = if self.is_in_canvas_layer(id) {
                screen
            } else {
                world
            };
            let local = self.global_transform(id).inverse().transform_point2(mouse);
            let e = self.text_edit(id).expect("filtered");
            let dragging = e.drag.is_some();
            let inside = local.cmpge(Vec2::ZERO).all()
                && local.cmple(e.size).all()
                && self.visible_at(id, mouse);
            let scrolled = wheel != Vec2::ZERO || pixels != Vec2::ZERO;
            let above = if inside && (scrolled || down) {
                self.control_above(id, screen, world)
            } else {
                None
            };
            // As in Godot, the wheel goes on from a control to its parents.
            let reached = above.is_none_or(|c| self.is_ancestor(id, c));
            if inside && scrolled && reached && !self.wheel_consumed {
                let e = self.text_edit_mut(id).expect("filtered");
                let before = e.scroll;
                let row = e.cache.row_height;
                e.scroll -= wheel * Vec2::new(row * WHEEL_ROWS, WHEEL_ROWS);
                e.scroll -= pixels / Vec2::new(1.0, row);
                e.clamp_scroll();
                if e.scroll != before {
                    e.reveal = Reveal::None;
                    self.wheel_consumed = true;
                }
            }
            if dragging {
                self.with_text_edit_fonts(id, |e, fonts| {
                    if held {
                        e.follow_drag(local, delta, Some(fonts));
                    } else {
                        e.drag = None;
                    }
                });
            }
            if down && inside && above.is_none() && !self.press_consumed {
                self.press_consumed = true;
                pressed = Some(id);
                self.focus_text_edit(id);
                let on_bar = self.text_edit_mut(id).expect("filtered").press_bar(local);
                if !on_bar {
                    self.with_text_edit_fonts(id, |e, fonts| e.press(local, shift, fonts));
                    self.edit_text(id);
                }
            }
        }
        // Clicking anywhere else stops editing (and hides a soft keyboard).
        if let Some(id) = self.focused.filter(|&id| down && pressed != Some(id)) {
            self.unedit_text(id);
        }
    }

    /// Typing for text edits, and their signals (after line edits).
    pub(crate) fn update_text_edits(&mut self) {
        if let Some(id) = self.focused.filter(|_| self.is_editing_text_edit()) {
            for event in self.input.text_events().to_vec() {
                if event == TextEvent::Escape {
                    // Keys stay captured for this frame, so that Escape does
                    // not also trigger `ui_cancel`.
                    self.unedit_text(id);
                    break;
                }
                let copied = self.with_text_edit_fonts(id, |e, fonts| {
                    let revision = e.cache.revision;
                    let copied = e.text_event(event, fonts);
                    if e.cache.revision != revision {
                        // A mouse still held would select what was typed, and
                        // the next letter replace it.
                        e.drag.take_if(|d| matches!(d, Drag::Select { .. }));
                    }
                    copied
                });
                if let Some(text) = copied.flatten() {
                    self.clipboard_set(&text);
                }
            }
        }
        for id in self.text_edits() {
            if self.is_visible_in_tree(id) {
                self.with_text_edit_fonts(id, TextEdit::settle);
            }
            self.emit_text_edit_signals(id);
        }
    }

    fn emit_text_edit_signals(&mut self, id: NodeId) {
        let Some(e) = self.text_edit_mut(id) else {
            return;
        };
        let pending = std::mem::take(&mut e.pending);
        let caret = e.caret;
        let caret_changed = std::mem::replace(&mut e.reported_caret, caret) != caret;
        for (from, to) in pending.lines {
            let args = [Variant::Int(from as i64), Variant::Int(to as i64)];
            self.emit_signal(id, "lines_edited_from", args);
        }
        if pending.text_set {
            self.emit_signal(id, "text_set", []);
        }
        if pending.text_changed {
            self.emit_signal(id, "text_changed", []);
        }
        if caret_changed {
            self.emit_signal(id, "caret_changed", []);
        }
    }
}

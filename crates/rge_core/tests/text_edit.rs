//! TextEdit: typing, caret movement, selection, clipboard, undo, wrapping,
//! scrolling, drawing and scene files.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{DrawItem, LineWrappingMode, StyleBox, TextEdit, TextEvent, Theme};

type Log = Rc<RefCell<Vec<String>>>;

/// Records signals as `method(args)`.
struct Recorder(Log);

impl Script for Recorder {
    fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let args: Vec<String> = args
            .iter()
            .map(|a| match a {
                Variant::Int(i) => i.to_string(),
                Variant::Bool(b) => b.to_string(),
                other => format!("{other:?}"),
            })
            .collect();
        self.0
            .borrow_mut()
            .push(format!("{method}({})", args.join(", ")));
    }
}

const DT: f32 = 1.0 / 60.0;
/// Where the text edit of these tests is.
const AT: Vec2 = Vec2::new(10.0, 10.0);

fn frame(tree: &mut SceneTree) {
    tree.process_step(DT);
    tree.input.end_frame();
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

/// A canvas layer with a 300 x 200 text edit, being edited, after `setup`.
fn editor_with(text: &str, setup: impl FnOnce(&mut TextEdit)) -> (SceneTree, NodeId, Log) {
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let ui = tree.add_child(
        root,
        Node::canvas_layer("UI", 1)
            .with_script(Recorder(log.clone()))
            .with_child(
                Node::text_edit("Text", "Notes", vec2(300.0, 200.0))
                    .with_position(AT)
                    .with_text(text)
                    .with_text_edit(setup),
            ),
    );
    tree.flush_ready();
    let id = tree.get_node_from(ui, "Text").unwrap();
    for s in [
        "text_changed",
        "text_set",
        "caret_changed",
        "lines_edited_from",
        "editing_toggled",
    ] {
        tree.connect(id, s, ui, s);
    }
    frame(&mut tree);
    tree.edit_text(id);
    frame(&mut tree);
    take(&log);
    (tree, id, log)
}

fn editor(text: &str) -> (SceneTree, NodeId, Log) {
    editor_with(text, |_| {})
}

fn keys(tree: &mut SceneTree, events: impl IntoIterator<Item = TextEvent>) {
    for e in events {
        tree.input.push_text_event(e);
        frame(tree);
    }
}

fn type_text(tree: &mut SceneTree, text: &str) {
    tree.input.type_text(text);
    frame(tree);
}

fn text(tree: &SceneTree, id: NodeId) -> String {
    tree.text_edit_text(id).unwrap()
}

fn caret(tree: &SceneTree, id: NodeId) -> (usize, usize) {
    let e = tree.text_edit(id).unwrap();
    (e.caret_line(), e.caret_column())
}

fn selected(tree: &SceneTree, id: NodeId) -> String {
    tree.text_edit(id).unwrap().selected_text()
}

fn set_caret(tree: &mut SceneTree, id: NodeId, line: usize, column: usize) {
    let e = tree.text_edit_mut(id).unwrap();
    e.deselect();
    e.set_caret(line, column);
    frame(tree);
}

/// The middle of the caret at a position, on screen.
fn point(tree: &mut SceneTree, id: NodeId, line: usize, column: usize) -> Vec2 {
    let p = tree.text_edit_position(id, line, column).unwrap();
    AT + p + vec2(0.0, tree.text_edit(id).unwrap().line_height() * 0.5)
}

fn press(tree: &mut SceneTree, at: Vec2) {
    tree.input.set_mouse_position(at);
    tree.input.press(MouseButton::Left);
    frame(tree);
}

fn release(tree: &mut SceneTree) {
    tree.input.release(MouseButton::Left);
    frame(tree);
}

fn click(tree: &mut SceneTree, at: Vec2) {
    press(tree, at);
    release(tree);
}

fn wait(tree: &mut SceneTree, seconds: f32) {
    tree.process_step(seconds);
    tree.input.end_frame();
}

#[test]
fn typing_and_joining_lines() {
    use TextEvent::*;
    let (mut tree, id, log) = editor("");
    type_text(&mut tree, "Şah ğ");
    keys(&mut tree, [Enter]);
    type_text(&mut tree, "two");
    assert_eq!(text(&tree, id), "Şah ğ\ntwo");
    assert_eq!(caret(&tree, id), (1, 3));
    assert_eq!(
        take(&log),
        [
            "lines_edited_from(0, 0)",
            "text_changed()",
            "caret_changed()",
            "lines_edited_from(0, 1)",
            "text_changed()",
            "caret_changed()",
            "lines_edited_from(1, 1)",
            "text_changed()",
            "caret_changed()",
        ]
    );
    // Backspace at a line's start joins it to the one before.
    keys(&mut tree, [Home, Backspace]);
    assert_eq!(text(&tree, id), "Şah ğtwo");
    assert_eq!(caret(&tree, id), (0, 5));
    assert!(take(&log).contains(&"lines_edited_from(1, 0)".to_owned()));
    // Delete at a line's end joins the next one.
    keys(&mut tree, [Enter, Left, Delete]);
    assert_eq!(text(&tree, id), "Şah ğtwo");
    // At the ends of the text they do nothing, and say nothing.
    keys(&mut tree, [DocumentEnd]);
    take(&log);
    keys(&mut tree, [Delete]);
    keys(&mut tree, [DocumentStart]);
    keys(&mut tree, [Backspace]);
    assert_eq!(take(&log), ["caret_changed()"]);
    // By word: over the line break first.
    let (mut tree, id, _) = editor("one two\n  three");
    set_caret(&mut tree, id, 1, 7);
    keys(&mut tree, [DeleteWordLeft]);
    assert_eq!(text(&tree, id), "one two\n  ");
    keys(&mut tree, [DeleteWordLeft, DeleteWordLeft, DeleteWordLeft]);
    assert_eq!(text(&tree, id), "one ");
    keys(&mut tree, [DocumentStart, DeleteWordRight]);
    assert_eq!(text(&tree, id), " ");
    // Tab types a tab; Escape stops.
    keys(&mut tree, [Tab, Escape, Text("x".into())]);
    assert_eq!(text(&tree, id), "\t ");
    assert!(!tree.is_editing_text());
    assert_eq!(tree.focused(), Some(id), "keeps the focus");
}

#[test]
fn caret_movement() {
    use TextEvent::*;
    let (mut tree, id, log) = editor("  a long first line\nshort\n\nanother long line");
    keys(&mut tree, [End]);
    assert_eq!(caret(&tree, id), (0, 19));
    // Down remembers the x through shorter lines.
    keys(&mut tree, [Down]);
    assert_eq!(caret(&tree, id), (1, 5));
    keys(&mut tree, [Down]);
    assert_eq!(caret(&tree, id), (2, 0));
    keys(&mut tree, [Down]);
    let (line, column) = caret(&tree, id);
    assert!(line == 3 && column > 10, "{column}");
    keys(&mut tree, [Up, Up, Up]);
    assert_eq!(caret(&tree, id), (0, 19));
    // Past the first and last line: to the ends of the text.
    keys(&mut tree, [Up]);
    assert_eq!(caret(&tree, id), (0, 0));
    keys(&mut tree, [DocumentEnd, Home, Down]);
    assert_eq!(caret(&tree, id), (3, 17));
    // Left and right cross lines.
    set_caret(&mut tree, id, 1, 0);
    keys(&mut tree, [Left]);
    assert_eq!(caret(&tree, id), (0, 19));
    keys(&mut tree, [Right]);
    assert_eq!(caret(&tree, id), (1, 0));
    // So do words.
    keys(&mut tree, [WordRight]);
    assert_eq!(caret(&tree, id), (1, 5));
    keys(&mut tree, [WordRight, WordRight, WordRight]);
    assert_eq!(caret(&tree, id), (3, 7));
    keys(&mut tree, [WordLeft, WordLeft, WordLeft, WordLeft]);
    assert_eq!(caret(&tree, id), (1, 0));
    // Home: first the text, then column 0, and back.
    set_caret(&mut tree, id, 0, 8);
    keys(&mut tree, [Home]);
    assert_eq!(caret(&tree, id), (0, 2));
    keys(&mut tree, [Home]);
    assert_eq!(caret(&tree, id), (0, 0));
    keys(&mut tree, [Home]);
    assert_eq!(caret(&tree, id), (0, 2));
    take(&log);
    keys(&mut tree, [Left, Left]);
    assert_eq!(take(&log), ["caret_changed()", "caret_changed()"]);
    keys(&mut tree, [Left]);
    assert!(take(&log).is_empty(), "it did not move");
}

#[test]
fn pages() {
    use TextEvent::*;
    let lines: Vec<String> = (0..100).map(|i| format!("line {i}")).collect();
    let (mut tree, id, _) = editor(&lines.join("\n"));
    let page = tree.text_edit(id).unwrap().visible_line_count();
    assert!((5..10).contains(&page), "{page}");
    keys(&mut tree, [Right, Right, PageDown]);
    assert_eq!(caret(&tree, id), (page, 2));
    assert_eq!(tree.text_edit(id).unwrap().scroll_vertical(), page as f32);
    keys(&mut tree, [SelectPageDown]);
    assert_eq!(caret(&tree, id), (2 * page, 2));
    assert_eq!(
        selected(&tree, id).lines().count(),
        page + 1,
        "from the middle of a line to the middle of another"
    );
    keys(&mut tree, [PageUp, PageUp, PageUp]);
    assert_eq!(caret(&tree, id), (0, 2));
    assert_eq!(tree.text_edit(id).unwrap().scroll_vertical(), 0.0);
    keys(&mut tree, [DocumentEnd]);
    let e = tree.text_edit(id).unwrap();
    assert_eq!(e.first_visible_line(), 100 - page, "whole rows");
    keys(&mut tree, [SelectDocumentStart]);
    assert_eq!(selected(&tree, id), lines.join("\n"));
}

#[test]
fn selection_and_clipboard() {
    use TextEvent::*;
    let (mut tree, id, log) = editor("one\ntwo\nthree");
    keys(&mut tree, [Right, SelectDown, SelectRight]);
    assert_eq!(selected(&tree, id), "ne\ntw");
    let e = tree.text_edit(id).unwrap();
    assert_eq!(e.selection(), Some(((0, 1), (1, 2))));
    assert_eq!(tree.selected_text(), "ne\ntw");
    // An arrow collapses it to its side.
    keys(&mut tree, [Left]);
    assert_eq!(caret(&tree, id), (0, 1));
    assert!(!tree.text_edit(id).unwrap().has_selection());
    // Cut, and paste with other line breaks.
    keys(&mut tree, [SelectDown, Cut]);
    assert_eq!(text(&tree, id), "owo\nthree");
    assert_eq!(tree.clipboard_get(), "ne\nt");
    keys(&mut tree, [Paste("A\r\nB\rC".into())]);
    assert_eq!(text(&tree, id), "oA\nB\nCwo\nthree");
    assert_eq!(caret(&tree, id), (2, 1));
    // Typing replaces the selection.
    keys(&mut tree, [SelectAll, Text("x".into())]);
    assert_eq!(text(&tree, id), "x");
    // Nothing selected: the whole line, which comes back above the caret's.
    let (mut tree, id, _) = editor("one\ntwo\nthree");
    set_caret(&mut tree, id, 1, 2);
    assert_eq!(tree.copied_text(), "two\n");
    assert_eq!(tree.selected_text(), "");
    keys(&mut tree, [Cut]);
    assert_eq!(
        (text(&tree, id).as_str(), caret(&tree, id)),
        ("one\nthree", (1, 2))
    );
    assert_eq!(tree.clipboard_get(), "two\n");
    keys(&mut tree, [Up, Paste("two\n".into())]);
    assert_eq!(text(&tree, id), "two\none\nthree");
    assert_eq!(caret(&tree, id), (1, 2));
    keys(&mut tree, [Undo, Undo]);
    assert_eq!(
        (text(&tree, id).as_str(), caret(&tree, id)),
        ("one\ntwo\nthree", (1, 2))
    );
    // The last line goes with the line break before it.
    keys(&mut tree, [DocumentEnd, Cut]);
    assert_eq!(text(&tree, id), "one\ntwo");
    tree.text_edit_mut(id)
        .unwrap()
        .empty_selection_clipboard_enabled = false;
    keys(&mut tree, [Cut]);
    assert_eq!(text(&tree, id), "one\ntwo");
    take(&log);
}

#[test]
fn undo_steps() {
    use TextEvent::*;
    let (mut tree, id, _) = editor("");
    let e = |tree: &SceneTree| {
        let e = tree.text_edit(id).unwrap();
        (e.has_undo(), e.has_redo())
    };
    assert_eq!(e(&tree), (false, false), "the first text can't be undone");
    for c in ["h", "e", "l", "l", "o"] {
        type_text(&mut tree, c);
    }
    keys(&mut tree, [Enter]);
    type_text(&mut tree, "a");
    type_text(&mut tree, "b");
    keys(&mut tree, [Undo]);
    assert_eq!(text(&tree, id), "hello\n", "typing is one step");
    keys(&mut tree, [Undo]);
    assert_eq!(text(&tree, id), "hello");
    keys(&mut tree, [Redo, Redo]);
    assert_eq!(
        (text(&tree, id).as_str(), caret(&tree, id)),
        ("hello\nab", (1, 2))
    );
    assert_eq!(e(&tree), (true, false));
    // Moving the caret, even to and fro, or waiting starts a new step.
    keys(&mut tree, [Left, Right]);
    type_text(&mut tree, "c");
    wait(&mut tree, 4.0);
    type_text(&mut tree, "d");
    keys(&mut tree, [Undo]);
    assert_eq!(text(&tree, id), "hello\nabc");
    keys(&mut tree, [Undo]);
    assert_eq!(text(&tree, id), "hello\nab");
    // A new edit forgets what was undone.
    keys(&mut tree, [Backspace, Backspace, Backspace]);
    assert_eq!(text(&tree, id), "hello");
    assert_eq!(e(&tree), (true, false));
    keys(&mut tree, [Undo]);
    assert_eq!(text(&tree, id), "hello\nab", "so are deletions");
    // Undo restores the selection a word was typed over.
    keys(
        &mut tree,
        [DocumentStart, SelectEnd, Text("X".into()), Text("Y".into())],
    );
    assert_eq!(text(&tree, id), "XY\nab");
    keys(&mut tree, [Undo]);
    assert_eq!(
        (text(&tree, id).as_str(), selected(&tree, id).as_str()),
        ("hello\nab", "hello")
    );
    // Several edits as one.
    let t = tree.text_edit_mut(id).unwrap();
    t.begin_complex_operation();
    t.insert_text("1", 0, 0);
    t.insert_text("2", 1, 0);
    t.begin_complex_operation();
    t.remove_text(0, 1, 1, 0);
    t.end_complex_operation();
    t.end_complex_operation();
    assert_eq!(t.text(), "12ab");
    t.undo();
    assert_eq!(t.text(), "hello\nab");
    t.redo();
    assert_eq!(t.text(), "12ab");
    t.clear_undo_history();
    assert!(!t.has_undo() && !t.has_redo());
    t.undo();
    assert_eq!(t.text(), "12ab");
}

#[test]
fn text_functions_and_signals() {
    let (mut tree, id, log) = editor("one\ntwo\nthree");
    set_caret(&mut tree, id, 1, 1);
    take(&log);
    tree.set_text_edit_text(id, "a\r\nb\rc");
    tree.flush_signals();
    let set = [
        "lines_edited_from(2, 0)",
        "lines_edited_from(0, 2)",
        "text_set()",
        "caret_changed()",
    ];
    assert_eq!(take(&log), set, "no text_changed");
    let e = tree.text_edit_mut(id).unwrap();
    assert_eq!((e.text().as_str(), e.line_count()), ("a\nb\nc", 3));
    e.undo();
    assert_eq!(
        e.text(),
        "one\ntwo\nthree",
        "Godot's set_text can be undone"
    );
    assert_eq!((e.caret_line(), e.caret_column()), (1, 1));
    // Inserting before the caret moves it along; after it does not.
    e.insert_text("0\n", 0, 0);
    assert_eq!((e.caret_line(), e.caret_column()), (2, 1));
    e.insert_text("__", 2, 0);
    e.insert_text("!", 2, 5);
    assert_eq!((e.caret_line(), e.caret_column()), (2, 3));
    assert_eq!(e.get_line(2), "__two!");
    assert_eq!(e.get_line(9), "");
    // A selection does not grow over text at its ends.
    e.select(2, 2, 2, 5);
    e.insert_text("(", 2, 2);
    e.insert_text(")", 2, 6);
    assert_eq!(
        (e.get_line(2).as_str(), e.selected_text().as_str()),
        ("__(two)!", "two")
    );
    e.set_line(2, "2");
    assert_eq!(e.text(), "0\none\n2\nthree");
    e.insert_line_at(1, "x");
    e.insert_line_at(99, "end");
    e.remove_line_at(0);
    assert_eq!(e.text(), "x\none\n2\nthree\nend");
    e.remove_line_at(4);
    assert_eq!(e.text(), "x\none\n2\nthree");
    e.remove_text(3, 2, 1, 1);
    assert_eq!(e.text(), "x\noree", "positions in any order");
    e.set_caret(0, 0);
    e.deselect();
    e.insert_text_at_caret("hey you ");
    assert_eq!((e.caret_line(), e.caret_column()), (0, 8));
    assert_eq!(e.word_under_caret(), "x");
    e.set_caret_column(5);
    e.select_word_under_caret();
    assert_eq!(e.selected_text(), "you");
    e.delete_selection();
    assert_eq!(e.text(), "hey  x\noree");
    e.set_caret_line(1);
    assert_eq!((e.caret_line(), e.caret_column()), (1, 4));
    e.select_all();
    assert_eq!(e.selected_text(), e.text());
    e.clear();
    assert!(e.is_empty());
    frame(&mut tree);
    let log = take(&log);
    assert_eq!(log.iter().filter(|l| *l == "text_changed()").count(), 1);
    assert!(log.contains(&"text_set()".to_owned()));
}

#[test]
fn wrapping() {
    use TextEvent::*;
    let words = "the quick brown fox jumps over the lazy dog ".repeat(4);
    let long = "x".repeat(120);
    let source = format!("{words}\n{long}\nend");
    let (mut tree, id, _) = editor_with(&source, |e| {
        e.wrap_mode = LineWrappingMode::Boundary;
    });
    let row = tree.text_edit(id).unwrap().line_height();
    let top = tree.text_edit_position(id, 0, 0).unwrap();
    // Every row starts with a word and stays inside.
    let mut starts = vec![0];
    let mut y = top.y;
    for c in 0..=words.len() {
        let p = tree.text_edit_position(id, 0, c).unwrap();
        if p.y != y {
            assert_eq!(p.y, y + row, "one row at a time");
            assert_eq!(p.x, top.x);
            assert_eq!(&words[c - 1..c], " ");
            starts.push(c);
            y = p.y;
        }
        let hanging = words[..c].ends_with(' ');
        assert!(p.x <= 300.0 - 8.0 || hanging, "{c}: {p}");
    }
    assert!(starts.len() > 3, "{starts:?}");
    // The word too long for a row is broken into full rows.
    let rows = tree.text_edit(id).unwrap().total_row_count();
    let long_rows = rows - starts.len() - 1;
    let per_row = (1..=120)
        .find(|&c| tree.text_edit_position(id, 1, c).unwrap().x == top.x)
        .unwrap();
    assert_eq!(long_rows, 120usize.div_ceil(per_row));

    // Down goes to the next row of the same line, at the same x.
    keys(&mut tree, [Right, Right, Right, Down]);
    let (line, column) = caret(&tree, id);
    assert_eq!(line, 0);
    assert!((starts[1]..starts[2]).contains(&column));
    // End: the row's end, then the line's. Home: the row's start, then the line's.
    keys(&mut tree, [End]);
    assert_eq!(caret(&tree, id), (0, starts[2] - 1));
    keys(&mut tree, [Home]);
    assert_eq!(caret(&tree, id), (0, starts[1]));
    keys(&mut tree, [Home]);
    assert_eq!(caret(&tree, id), (0, 0));
    keys(&mut tree, [End, End]);
    assert_eq!(caret(&tree, id), (0, words.len()));
    // There and back over every row.
    keys(&mut tree, [DocumentStart]);
    keys(&mut tree, std::iter::repeat_n(Down, rows - 1));
    assert_eq!(caret(&tree, id), (2, 0));
    keys(&mut tree, std::iter::repeat_n(Up, rows - 1));
    assert_eq!(caret(&tree, id), (0, 0));
    // A narrower control wraps again; without wrapping lines are rows.
    tree.text_edit_mut(id).unwrap().size.x = 150.0;
    frame(&mut tree);
    assert!(tree.text_edit(id).unwrap().total_row_count() > rows + 4);
    tree.text_edit_mut(id).unwrap().wrap_mode = LineWrappingMode::None;
    frame(&mut tree);
    assert_eq!(tree.text_edit(id).unwrap().total_row_count(), 3);
}

#[test]
fn clicks_and_drags() {
    let (mut tree, id, log) = editor("alpha beta gamma\nsecond line\nthird");
    keys(&mut tree, [TextEvent::Escape]);
    take(&log);
    let p = point(&mut tree, id, 1, 3);
    click(&mut tree, p);
    assert_eq!(caret(&tree, id), (1, 3));
    assert!(tree.is_editing_text() && tree.input.is_keyboard_captured());
    assert_eq!(take(&log), ["editing_toggled(true)", "caret_changed()"]);
    // Below the text: its end. Right of a line: the line's end.
    wait(&mut tree, 1.0);
    click(&mut tree, AT + vec2(20.0, 180.0));
    assert_eq!(caret(&tree, id), (2, 5));
    let p = point(&mut tree, id, 0, 16);
    click(&mut tree, p + vec2(60.0, 0.0));
    assert_eq!(caret(&tree, id), (0, 16));
    // Shift+click extends.
    wait(&mut tree, 1.0);
    let p = point(&mut tree, id, 1, 6);
    tree.input.press(Key::LeftShift);
    click(&mut tree, p);
    tree.input.release(Key::LeftShift);
    assert_eq!(selected(&tree, id), "\nsecond");
    // Two clicks take a word, three a line, the fourth starts over.
    wait(&mut tree, 1.0);
    let p = point(&mut tree, id, 0, 8) + vec2(1.0, 0.0);
    click(&mut tree, p);
    assert_eq!(selected(&tree, id), "");
    click(&mut tree, p);
    assert_eq!(selected(&tree, id), "beta");
    click(&mut tree, p);
    assert_eq!(selected(&tree, id), "alpha beta gamma\n");
    click(&mut tree, p);
    assert_eq!(
        (selected(&tree, id).as_str(), caret(&tree, id)),
        ("", (0, 8))
    );
    // Dragging selects, backwards too.
    wait(&mut tree, 1.0);
    let (a, b) = (point(&mut tree, id, 1, 2), point(&mut tree, id, 0, 11));
    press(&mut tree, a);
    tree.input.set_mouse_position(b);
    frame(&mut tree);
    release(&mut tree);
    assert_eq!(selected(&tree, id), "gamma\nse");
    assert_eq!(caret(&tree, id), (0, 11));
    // Dragging after a double click goes by word.
    wait(&mut tree, 1.0);
    let a = point(&mut tree, id, 0, 7) + vec2(1.0, 0.0);
    let b = point(&mut tree, id, 0, 13);
    click(&mut tree, a);
    press(&mut tree, a);
    tree.input.set_mouse_position(b);
    frame(&mut tree);
    assert_eq!(selected(&tree, id), "beta gamma");
    let b = point(&mut tree, id, 0, 2);
    tree.input.set_mouse_position(b);
    frame(&mut tree);
    release(&mut tree);
    assert_eq!(selected(&tree, id), "alpha beta");
}

#[test]
fn dragging_past_an_edge_scrolls() {
    let lines: Vec<String> = (0..60).map(|i| format!("line {i}")).collect();
    let (mut tree, id, _) = editor(&lines.join("\n"));
    let p = point(&mut tree, id, 1, 0);
    press(&mut tree, p);
    tree.input.set_mouse_position(AT + vec2(30.0, 260.0));
    for _ in 0..30 {
        frame(&mut tree);
    }
    let e = tree.text_edit(id).unwrap();
    assert!(e.scroll_vertical() > 5.0, "{}", e.scroll_vertical());
    assert!(e.caret_line() > 12, "{}", e.caret_line());
    assert_eq!(e.selection().unwrap().0, (1, 0));
    for _ in 0..600 {
        frame(&mut tree);
    }
    assert_eq!(caret(&tree, id).0, 59);
    tree.input.set_mouse_position(AT + vec2(30.0, -400.0));
    for _ in 0..600 {
        frame(&mut tree);
    }
    release(&mut tree);
    let e = tree.text_edit(id).unwrap();
    assert_eq!((e.scroll_vertical(), e.caret_line()), (0.0, 0));
}

#[test]
fn wheel_and_bars() {
    let wide = "w".repeat(80);
    let source = format!("{}{wide}", "line\n".repeat(60));
    let (mut tree, id, _) = editor(&source);
    let scroll = |tree: &SceneTree| {
        let e = tree.text_edit(id).unwrap();
        vec2(e.scroll_horizontal(), e.scroll_vertical())
    };
    tree.input.set_mouse_position(AT + vec2(100.0, 100.0));
    tree.input.scroll_wheel(vec2(0.0, -2.0));
    frame(&mut tree);
    assert_eq!(scroll(&tree), vec2(0.0, 6.0), "three lines a notch");
    assert_eq!(caret(&tree, id), (0, 0), "the caret stays");
    frame(&mut tree);
    assert_eq!(scroll(&tree).y, 6.0);
    tree.input.press(Key::LeftShift);
    tree.input.scroll_wheel(vec2(0.0, -1.0));
    frame(&mut tree);
    tree.input.release(Key::LeftShift);
    assert!(scroll(&tree).x > 20.0 && scroll(&tree).y == 6.0);
    let row = tree.text_edit(id).unwrap().line_height();
    tree.input.scroll_pixels(vec2(0.0, -row * 0.5));
    frame(&mut tree);
    assert_eq!(scroll(&tree).y, 6.5, "touchpads scroll by pixels");
    // Typing brings the caret back.
    type_text(&mut tree, "a");
    assert_eq!(scroll(&tree), Vec2::ZERO);

    // Dragging the vertical bar's grabber to the end, then a click on the
    // track. The caret and the selection stay.
    let x = AT.x + 300.0 - 5.0;
    press(&mut tree, vec2(x, AT.y + 10.0));
    tree.input.set_mouse_position(vec2(x, AT.y + 400.0));
    frame(&mut tree);
    release(&mut tree);
    let e = tree.text_edit(id).unwrap();
    let end = e.scroll_vertical();
    assert_eq!(end, (61 - e.visible_line_count()) as f32);
    assert_eq!(caret(&tree, id), (0, 1));
    click(&mut tree, vec2(x, AT.y + 95.0));
    let middle = scroll(&tree).y;
    assert!((middle - end * 0.5).abs() < 2.0, "{middle} of {end}");
    // The horizontal one.
    let y = AT.y + 200.0 - 5.0;
    press(&mut tree, vec2(AT.x + 20.0, y));
    tree.input.set_mouse_position(vec2(AT.x + 400.0, y));
    frame(&mut tree);
    release(&mut tree);
    assert!(scroll(&tree).x > 400.0);
    // The end of the wide line is just inside.
    let p = tree.text_edit_position(id, 60, 80).unwrap();
    assert!(p.x > 250.0 && p.x < 292.0, "{p}");

    // Past the end, until one line shows.
    tree.text_edit_mut(id).unwrap().scroll_past_end_of_file = true;
    tree.text_edit_mut(id).unwrap().set_scroll_vertical(1000.0);
    frame(&mut tree);
    assert_eq!(scroll(&tree).y, 60.0);
    // The caret in the middle.
    let e = tree.text_edit_mut(id).unwrap();
    e.set_caret(30, 0);
    e.center_viewport_to_caret();
    frame(&mut tree);
    let first = tree.text_edit(id).unwrap().first_visible_line();
    assert!((26..29).contains(&first), "{first}");
}

#[test]
fn inside_a_scroll_container() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let scroller = tree.add_child(
        root,
        Node::scroll_container("Scroll", vec2(300.0, 200.0)).with_child(
            Node::vbox("List")
                .with_child(
                    Node::text_edit("Text", "", vec2(280.0, 100.0))
                        .with_text("one\ntwo\n3\n4\n5\n6\n7\n8"),
                )
                .with_child(Node::rect("Big", vec2(280.0, 600.0), Color::WHITE)),
        ),
    );
    tree.flush_ready();
    let id = tree.get_node_from(scroller, "List/Text").unwrap();
    // World space: the camera looks at the origin's middle.
    frame(&mut tree);
    let offset = tree.global_transform(id).translation - tree.screen_to_world(Vec2::ZERO);
    let at = |tree: &mut SceneTree, l, c| {
        offset + tree.text_edit_position(id, l, c).unwrap() + vec2(0.0, 5.0)
    };
    // A drag selects and does not scroll the container.
    let (a, b) = (at(&mut tree, 2, 1), at(&mut tree, 0, 1));
    press(&mut tree, a);
    tree.input.set_mouse_position(b);
    frame(&mut tree);
    frame(&mut tree);
    release(&mut tree);
    assert_eq!(selected(&tree, id), "ne\ntwo\n3");
    let container = |tree: &SceneTree| tree.scroll_container(scroller).unwrap().scroll().y;
    assert_eq!(container(&tree), 0.0);
    // The wheel scrolls the text to its end, then the container.
    for _ in 0..4 {
        tree.input.scroll_wheel(vec2(0.0, -1.0));
        frame(&mut tree);
        if container(&tree) > 0.0 {
            break;
        }
    }
    let e = tree.text_edit(id).unwrap();
    assert!(e.scroll_vertical() > 0.0 && container(&tree) > 0.0);
    // The VBox stretches it.
    assert_eq!(tree.text_edit(id).unwrap().size, vec2(292.0, 100.0));
}

#[test]
fn editing_is_handed_over() {
    let (mut tree, id, log) = editor("text");
    let ui = tree.get_node("UI").unwrap();
    let line = tree.add_child(
        ui,
        Node::line_edit("Line", "", vec2(200.0, 30.0)).with_position(vec2(400.0, 10.0)),
    );
    let button = tree.add_child(
        ui,
        Node::button("Button", "OK", vec2(100.0, 30.0)).with_position(vec2(400.0, 100.0)),
    );
    tree.flush_ready();
    tree.connect(line, "editing_toggled", ui, "line_toggled");
    // From the text to the line edit...
    click(&mut tree, vec2(410.0, 20.0));
    type_text(&mut tree, "abc");
    assert_eq!(tree.line_edit_text(line), Some("abc"));
    assert_eq!(text(&tree, id), "text");
    assert!(!tree.text_edit(id).unwrap().is_editing());
    assert_eq!(take(&log), ["editing_toggled(false)", "line_toggled(true)"]);
    // ...and back.
    let p = point(&mut tree, id, 0, 4);
    click(&mut tree, p);
    type_text(&mut tree, "!");
    assert_eq!(tree.line_edit_text(line), Some("abc"));
    assert_eq!(text(&tree, id), "text!");
    assert!(!tree.line_edit(line).unwrap().is_editing());
    assert_eq!(
        take(&log)[..2],
        ["line_toggled(false)", "editing_toggled(true)"]
    );
    // In code too.
    tree.edit_line(line);
    frame(&mut tree);
    assert!(!tree.text_edit(id).unwrap().is_editing());
    tree.edit_text(id);
    assert!(!tree.line_edit(line).unwrap().is_editing());
    // A button takes the focus.
    click(&mut tree, vec2(410.0, 110.0));
    assert_eq!(tree.focused(), Some(button));
    assert!(!tree.is_editing_text() && !tree.text_edit(id).unwrap().is_editing());
    assert!(!tree.input.is_keyboard_captured());
    // Empty space stops it but leaves the focus; ui_accept starts again,
    // without typing a new line.
    click(&mut tree, p);
    click(&mut tree, vec2(600.0, 500.0));
    assert!(!tree.is_editing_text());
    assert_eq!(tree.focused(), Some(id));
    tree.input.press(Key::Enter);
    tree.input.push_text_event(TextEvent::Enter);
    frame(&mut tree);
    tree.input.release(Key::Enter);
    assert!(tree.is_editing_text());
    assert_eq!(text(&tree, id), "text!");
    // While editing, keys are not actions: not even the last Escape.
    tree.input.press(Key::Up);
    assert!(!tree.input.is_action_pressed("ui_up"));
    tree.input.release(Key::Up);
    frame(&mut tree);
    tree.input.press(Key::Escape);
    tree.input.push_text_event(TextEvent::Escape);
    tree.process_step(DT);
    assert!(!tree.is_editing_text());
    assert!(!tree.input.is_action_just_pressed("ui_cancel"));
    tree.input.end_frame();
    tree.input.release(Key::Escape);
    frame(&mut tree);
    // Focused but not editing, arrows move the focus.
    tree.input.press(Key::Right);
    frame(&mut tree);
    assert_ne!(tree.focused(), Some(id));
    // Hidden while editing.
    tree.edit_text(id);
    tree.node_mut(id).unwrap().visible = false;
    frame(&mut tree);
    frame(&mut tree);
    assert!(!tree.is_editing_text() && !tree.text_edit(id).unwrap().is_editing());
}

#[test]
fn read_only() {
    use TextEvent::*;
    let (mut tree, id, log) = editor("one\ntwo\nthree");
    tree.text_edit_mut(id).unwrap().editable = false;
    keys(
        &mut tree,
        [
            Text("x".into()),
            Enter,
            Tab,
            Backspace,
            Delete,
            DeleteWordRight,
            Paste("p".into()),
            Undo,
            Redo,
            Down,
            SelectEnd,
            Cut,
        ],
    );
    assert_eq!(text(&tree, id), "one\ntwo\nthree");
    assert_eq!(tree.clipboard_get(), "two");
    assert_eq!(tree.selected_text(), "two");
    assert!(!take(&log).contains(&"text_changed()".to_owned()));
    // It takes keys, but no on-screen keyboard is needed for it.
    assert!(tree.is_editing_text() && !tree.wants_virtual_keyboard());
    tree.text_edit_mut(id).unwrap().editable = true;
    assert!(tree.wants_virtual_keyboard());
}

fn glyphs(items: &[DrawItem]) -> Vec<&DrawItem> {
    items
        .iter()
        .filter(|i| i.texture != rge_core::TextureId::WHITE)
        .collect()
}

/// Left, top, right and bottom of a quad.
fn bounds(i: &DrawItem) -> [f32; 4] {
    let a = i.transform.transform_point2(Vec2::ZERO);
    let b = i.transform.transform_point2(Vec2::ONE);
    [a.x, a.y, b.x, b.y]
}

#[test]
fn the_caret_and_selection_fit_the_drawn_glyphs() {
    for scale in [1.0, 2.0, 2.5] {
        check_glyphs(scale);
    }
}

fn check_glyphs(scale: f32) {
    // Kerned pairs, a tab and letters that are drawn as they are placed.
    let source = "AVATAR Te\tHIH";
    let (mut tree, id, _) = editor(source);
    // Also when the text is drawn larger than it is laid out.
    tree.set_content_scale(ContentScale::canvas_items(1280.0, 720.0));
    tree.set_window_size(vec2(1280.0, 720.0) * scale, 1.0);
    let n = source.chars().count();
    let items = tree.draw_list().items;
    let glyphs = glyphs(&items);
    // Spaces and tabs have no quad.
    let columns: Vec<usize> = source
        .chars()
        .enumerate()
        .filter(|(_, c)| !c.is_whitespace())
        .map(|(i, _)| i)
        .collect();
    assert_eq!(glyphs.len(), columns.len());
    for (g, &c) in glyphs.iter().zip(&columns) {
        let left = AT.x + tree.text_edit_position(id, 0, c).unwrap().x;
        let right = AT.x + tree.text_edit_position(id, 0, c + 1).unwrap().x;
        let [a, _, b, _] = bounds(g);
        assert!(
            a > left - 1.5 && b < right + 2.0,
            "{c}: {a}..{b} {left}..{right}"
        );
    }
    // The tab ends at a multiple of four spaces.
    let space = tree.measure_text(FontId::DEFAULT, " ", 18.0).x;
    let start = tree.text_edit_position(id, 0, 0).unwrap().x;
    let after_tab = tree.text_edit_position(id, 0, 10).unwrap().x - start;
    let stops = after_tab / (4.0 * space);
    assert!(
        (stops - stops.round()).abs() < 1e-3 && stops > 1.0,
        "{stops}"
    );
    // Everything adds up to what the font measures (kerning included).
    let width = tree.measure_text(FontId::DEFAULT, "AVATAR Te", 18.0).x;
    let end = tree.text_edit_position(id, 0, 9).unwrap().x - start;
    assert!((end - width).abs() < 0.01, "{end} {width}");

    // The caret and selection quads are at those places.
    let find = |tree: &mut SceneTree, color: Color| {
        let items = tree.draw_list().items;
        items.iter().find(|i| i.color == color).map(bounds)
    };
    let (caret_color, selection_color) = {
        let e = tree.text_edit(id).unwrap();
        (e.caret_color, e.selection_color)
    };
    set_caret(&mut tree, id, 0, 4);
    let x = AT.x + tree.text_edit_position(id, 0, 4).unwrap().x;
    assert_eq!(find(&mut tree, caret_color).unwrap()[0], x.round());
    assert_eq!(find(&mut tree, selection_color), None);
    tree.text_edit_mut(id).unwrap().select(0, 2, 0, n);
    let s = find(&mut tree, selection_color).unwrap();
    let x = |tree: &mut SceneTree, c| (AT.x + tree.text_edit_position(id, 0, c).unwrap().x).round();
    assert_eq!((s[0], s[2]), (x(&mut tree, 2), x(&mut tree, n)));
    // Not editing: no caret.
    keys(&mut tree, [TextEvent::Escape]);
    assert_eq!(find(&mut tree, caret_color), None);
}

#[test]
fn drawing_is_clipped_and_shows_extras() {
    let (mut tree, id, _) = editor_with("", |e| {
        e.draw_line_numbers = true;
        e.highlight_current_line = true;
    });
    let placeholder = tree.text_edit(id).unwrap().placeholder_color;
    let count = |tree: &mut SceneTree, color: Color| {
        let items = tree.draw_list().items;
        items.iter().filter(|i| i.color == color).count()
    };
    assert_eq!(count(&mut tree, placeholder), 5, "Notes");
    assert_eq!(count(&mut tree, Color::WHITE), 0);
    // Out of 12 lines the first seven show, each with its number.
    tree.set_text_edit_text(id, &["wide ".repeat(30).as_str(); 12].join("\n"));
    frame(&mut tree);
    let e = tree.text_edit(id).unwrap();
    let (numbers, line) = (e.line_number_color, e.current_line_color);
    assert_eq!(count(&mut tree, placeholder), 0);
    let shown = count(&mut tree, numbers);
    assert!((7..9).contains(&shown), "{shown}");
    assert_eq!(count(&mut tree, line), 1);
    let start = AT.x + tree.text_edit_position(id, 0, 0).unwrap().x;
    assert!(start > AT.x + 40.0, "room for the numbers");
    let items = tree.draw_list().items;
    let text: Vec<_> = items
        .iter()
        .filter(|i| i.color == Color::WHITE && i.texture != rge_core::TextureId::WHITE)
        .collect();
    assert!(!text.is_empty());
    for i in &items {
        if i.texture != rge_core::TextureId::WHITE {
            let [x0, y0, x1, y1] = bounds(i);
            assert!(x0 >= AT.x && y0 >= AT.y && x1 <= AT.x + 300.0 && y1 <= AT.y + 200.0);
        }
    }
    for [x0, _, x1, _] in text.iter().map(|i| bounds(i)) {
        assert!(x0 >= start - 1.0 && x1 <= AT.x + 300.0 - 7.0);
    }
    // Only letters in view are drawn: far fewer than 8 rows of 120.
    assert!(text.len() < 8 * 60, "{}", text.len());
    // A click on a number selects its line.
    let p = point(&mut tree, id, 1, 0);
    click(&mut tree, vec2(AT.x + 10.0, p.y));
    assert_eq!(selected(&tree, id), "wide ".repeat(30) + "\n");
}

#[test]
fn long_texts_only_cost_what_shows() {
    for wrap_mode in [LineWrappingMode::None, LineWrappingMode::Boundary] {
        let lines: Vec<String> = (0..10_000)
            .map(|i| format!("{i}: {}", "some words of a line ".repeat(i % 5)))
            .collect();
        let (mut tree, id, _) = editor_with("", |e| e.wrap_mode = wrap_mode);
        tree.set_text_edit_text(id, &lines.join("\n"));
        frame(&mut tree);
        assert!(tree.draw_list().items.len() < 600);
        // The guess gets exact within some frames, and the text in view does
        // not move while it does.
        tree.text_edit_mut(id).unwrap().set_caret(5_000, 0);
        frame(&mut tree);
        let p = tree.text_edit_position(id, 5_000, 0).unwrap();
        for _ in 0..60 {
            frame(&mut tree);
        }
        assert_eq!(tree.text_edit_position(id, 5_000, 0).unwrap(), p);
        let rows = tree.text_edit(id).unwrap().total_row_count();
        if wrap_mode == LineWrappingMode::None {
            assert_eq!(rows, 10_000);
        } else {
            assert!(rows > 13_000, "{rows}");
        }
        for _ in 0..100 {
            type_text(&mut tree, "x");
        }
        keys(&mut tree, [TextEvent::Enter, TextEvent::DocumentEnd]);
        type_text(&mut tree, "!");
        let e = tree.text_edit(id).unwrap();
        assert_eq!(e.line_count(), 10_001);
        assert!(e.get_line(10_000).ends_with('!'));
        assert_eq!(e.get_line(5_000), "x".repeat(100));
    }
}

/// Random edits against a plain list of characters, and all of them undone
/// and redone.
#[test]
fn random_edits_match_a_simple_model() {
    use TextEvent::*;
    for seed in 1..=40u64 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut random = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % n as u64) as usize
        };
        let (mut tree, id, _) = editor_with("start\n\tmiddle of it\n\nend", |e| {
            if seed % 2 == 0 {
                e.wrap_mode = LineWrappingMode::Boundary;
            }
            e.size.x = 120.0;
        });
        let mut model: Vec<char> = text(&tree, id).chars().collect();
        let index = |tree: &SceneTree, (l, c): (usize, usize)| {
            let e = tree.text_edit(id).unwrap();
            (0..l)
                .map(|l| e.get_line(l).chars().count() + 1)
                .sum::<usize>()
                + c
        };
        let moves = [
            Left,
            Right,
            Up,
            Down,
            Home,
            End,
            WordLeft,
            WordRight,
            SelectLeft,
            SelectRight,
            SelectUp,
            SelectDown,
            SelectWordRight,
            PageUp,
            SelectPageDown,
            SelectHome,
            SelectEnd,
        ];
        let start = text(&tree, id);
        for _ in 0..150 {
            let edited = random(2) == 0;
            if !edited {
                keys(&mut tree, [moves[random(moves.len())].clone()]);
                assert_eq!(text(&tree, id).chars().collect::<Vec<_>>(), model);
                continue;
            }
            let e = tree.text_edit(id).unwrap();
            let caret = (e.caret_line(), e.caret_column());
            let selection = e.selection();
            let at = index(&tree, caret);
            let range = selection.map(|(a, b)| index(&tree, a)..index(&tree, b));
            let (event, range, insert) = match random(5) {
                0 => (Text("ab".into()), range.unwrap_or(at..at), "ab"),
                1 => (Enter, range.unwrap_or(at..at), "\n"),
                2 => {
                    let t = "one two\nthree\n";
                    (Paste(t.into()), range.unwrap_or(at..at), t)
                }
                3 => (Backspace, range.unwrap_or(at.saturating_sub(1)..at), ""),
                _ => (Delete, range.unwrap_or(at..(at + 1).min(model.len())), ""),
            };
            let end = range.start + insert.chars().count();
            model.splice(range, insert.chars());
            keys(&mut tree, [event]);
            assert_eq!(
                text(&tree, id).chars().collect::<Vec<_>>(),
                model,
                "seed {seed}"
            );
            let now = self::caret(&tree, id);
            assert_eq!(index(&tree, now), end, "seed {seed}");
        }
        let last = text(&tree, id);
        let e = tree.text_edit_mut(id).unwrap();
        while e.has_undo() {
            e.undo();
        }
        assert_eq!(e.text(), start, "seed {seed}");
        while e.has_redo() {
            e.redo();
        }
        assert_eq!(e.text(), last, "seed {seed}");
    }
}

#[test]
fn themes() {
    let mut tree = SceneTree::new();
    let mut theme = Theme::new();
    let color = |i: u32| Color::hex(0x101010 * i);
    for (i, name) in [
        "font_color",
        "font_readonly_color",
        "font_placeholder_color",
        "font_selected_color",
        "caret_color",
        "selection_color",
        "current_line_color",
    ]
    .iter()
    .enumerate()
    {
        theme.set_color(name, "TextEdit", color(i as u32 + 1));
    }
    theme.set_constant("line_spacing", "TextEdit", 10.0);
    theme.set_font_size("font_size", "TextEdit", 30.0);
    let normal = StyleBox::flat(color(9))
        .with_corner_radius(6.0)
        .with_content_margins(20.0, 10.0, 20.0, 10.0);
    theme.set_stylebox("normal", "TextEdit", normal);
    let theme = tree.themes.add(theme);
    let root = tree.root();
    let id = tree.add_child(
        root,
        Node::text_edit("Text", "", vec2(200.0, 100.0)).with_theme(theme),
    );
    frame(&mut tree);
    let e = tree.text_edit(id).unwrap();
    let colors = [
        e.text_color,
        e.readonly_color,
        e.placeholder_color,
        e.selected_text_color,
        e.caret_color,
        e.selection_color,
        e.current_line_color,
    ];
    assert_eq!(colors, std::array::from_fn(|i| color(i as u32 + 1)));
    assert_eq!(
        (e.color, e.line_spacing, e.font_size),
        (color(9), 10.0, 30.0)
    );
    assert!(e.line_height() > 40.0);
    assert_eq!(tree.text_edit_position(id, 0, 0), Some(vec2(20.0, 10.0)));
    tree.set_theme(id, None);
    frame(&mut tree);
    let e = tree.text_edit(id).unwrap();
    assert_eq!((e.text_color, e.font_size), (Color::WHITE, 18.0));
}

#[cfg(feature = "scene")]
#[test]
fn scene_files() {
    use rge_core::PackedScene;
    let source = r#"(
        name: "Notes", type: "TextEdit", size: (300, 200), text: "a\nb \"c\"\n\td",
        placeholder_text: "Notes", editable: false, wrap_mode: Boundary, tab_size: 2,
        scroll_past_end_of_file: true, highlight_current_line: true, draw_line_numbers: true,
        line_spacing: 6, empty_selection_clipboard_enabled: false, font_size: 22,
        text_color: "ff0000",
    )"#;
    let load = |source: &str| {
        let mut tree = SceneTree::new();
        let node = PackedScene::parse(source, ".")
            .unwrap()
            .instantiate(&mut tree)
            .unwrap();
        let root = tree.root();
        let id = tree.add_child(root, node);
        frame(&mut tree);
        (tree, id)
    };
    let check = |e: &TextEdit| {
        assert_eq!(e.text(), "a\nb \"c\"\n\td");
        assert_eq!(e.size, vec2(300.0, 200.0));
        assert_eq!((e.placeholder.as_str(), e.editable), ("Notes", false));
        assert_eq!((e.wrap_mode, e.tab_size), (LineWrappingMode::Boundary, 2));
        assert!(e.scroll_past_end_of_file && e.highlight_current_line && e.draw_line_numbers);
        assert!(!e.empty_selection_clipboard_enabled && !e.has_undo());
        assert_eq!((e.line_spacing, e.font_size), (6.0, 22.0));
        assert_eq!(e.text_color, Color::hex(0xff0000));
    };
    let (tree, id) = load(source);
    check(tree.text_edit(id).unwrap());
    let saved = PackedScene::pack(&tree, id, ".").unwrap().to_ron().unwrap();
    let (tree, id) = load(&saved);
    check(tree.text_edit(id).unwrap());
    // Defaults are left out.
    let (tree, id) = load(r#"(name: "T", type: "TextEdit")"#);
    let saved = PackedScene::pack(&tree, id, ".").unwrap().to_ron().unwrap();
    for field in ["text:", "wrap_mode", "tab_size", "editable", "line_spacing"] {
        assert!(!saved.contains(field), "{field} in {saved}");
    }
    assert!(PackedScene::parse(r#"(name: "T", type: "TextEdit", wrap: true)"#, ".").is_err());
}

#[test]
fn line_edits_take_the_new_keys() {
    use TextEvent::*;
    let mut tree = SceneTree::new();
    let root = tree.root();
    let id = tree.add_child(
        root,
        Node::line_edit("L", "", vec2(200.0, 30.0)).with_text("one two three"),
    );
    frame(&mut tree);
    tree.edit_line(id);
    keys(&mut tree, [DeleteWordLeft]);
    assert_eq!(tree.line_edit_text(id), Some("one two "));
    keys(&mut tree, [DocumentStart, DeleteWordRight, Up, Tab, Undo]);
    assert_eq!(tree.line_edit_text(id), Some(" two "));
    keys(
        &mut tree,
        [SelectDocumentEnd, DeleteWordLeft, DeleteWordLeft],
    );
    assert_eq!(tree.line_edit_text(id), Some(""));
    keys(&mut tree, [Paste("a\nb".into())]);
    assert_eq!(tree.line_edit_text(id), Some("a b"));
}

#[test]
fn a_drag_follows_edits() {
    // A script drops old lines while the mouse is held.
    let (mut tree, id, _) = editor("line 0\nline 1\nline 2\nline 3\nline 4");
    let (from, to) = (point(&mut tree, id, 4, 6), point(&mut tree, id, 3, 2));
    press(&mut tree, from);
    tree.input.set_mouse_position(to);
    frame(&mut tree);
    assert_eq!(selected(&tree, id), "ne 3\nline 4");
    for _ in 0..3 {
        tree.text_edit_mut(id).unwrap().remove_line_at(0);
    }
    frame(&mut tree);
    // The start moved up with its line, and the mouse is below the text now.
    assert_eq!(selected(&tree, id), "");
    let at = point(&mut tree, id, 1, 2);
    tree.input.set_mouse_position(at);
    frame(&mut tree);
    assert_eq!(selected(&tree, id), "ne 4");
    tree.text_edit_mut(id).unwrap().insert_line_at(0, "new");
    let at = point(&mut tree, id, 1, 0);
    tree.input.set_mouse_position(at);
    frame(&mut tree);
    assert_eq!(selected(&tree, id), "line 3\nline 4");
    tree.text_edit_mut(id).unwrap().undo();
    frame(&mut tree);
    release(&mut tree);
    let e = tree.text_edit(id).unwrap();
    assert!(e.selected_text().ends_with("line 4"), "{:?}", e.selection());

    // Typing ends the drag: what is typed is not selected again.
    let (mut tree, id, _) = editor("one\ntwo\nthree");
    let (from, to) = (point(&mut tree, id, 2, 3), point(&mut tree, id, 0, 1));
    press(&mut tree, from);
    tree.input.set_mouse_position(to);
    frame(&mut tree);
    keys(&mut tree, [TextEvent::SelectAll, TextEvent::Backspace]);
    tree.input.push_text_event(TextEvent::SelectAll);
    tree.input.push_text_event(TextEvent::Backspace);
    frame(&mut tree);
    for c in ["x", "y", "z"] {
        type_text(&mut tree, c);
    }
    release(&mut tree);
    assert_eq!(
        text(&tree, id).chars().rev().collect::<String>()[..3],
        *"zyx"
    );
    assert_eq!(selected(&tree, id), "");
}

#[test]
fn undo_inside_an_operation() {
    let mut e = TextEdit::new(vec2(300.0, 200.0));
    e.insert_text_at_caret("hello\nworld");
    e.insert_text_at_caret("!!!");
    e.begin_complex_operation();
    e.remove_text(0, 0, 1, 8);
    assert_eq!(e.text(), "");
    // What the operation did so far goes first, then the steps before it.
    e.undo();
    assert_eq!(e.text(), "hello\nworld!!!");
    e.undo();
    assert_eq!(e.text(), "hello\nworld");
    e.redo();
    assert_eq!(e.text(), "hello\nworld!!!");
    e.redo();
    assert_eq!(e.text(), "");
    // It goes on: the rest is a step of its own.
    e.insert_text("a", 0, 0);
    e.insert_text("b", 0, 0);
    e.redo();
    e.end_complex_operation();
    assert_eq!(e.text(), "ba");
    e.undo();
    assert_eq!(e.text(), "");
    e.undo();
    assert_eq!(e.text(), "hello\nworld!!!");
    // Clearing the history forgets what an open operation did, too.
    e.begin_complex_operation();
    e.insert_text("a", 0, 0);
    e.clear_undo_history();
    e.end_complex_operation();
    assert!(!e.has_undo() && !e.has_redo());
}

#[test]
fn edits_elsewhere_leave_the_view_alone() {
    let lines: Vec<String> = (0..100).map(|i| format!("line {i}")).collect();
    let (mut tree, id, _) = editor(&lines.join("\n"));
    let scroll = |tree: &SceneTree| tree.text_edit(id).unwrap().scroll_vertical();
    set_caret(&mut tree, id, 0, 3);
    tree.text_edit_mut(id).unwrap().set_scroll_vertical(60.0);
    let edits: [fn(&mut TextEdit); 4] = [
        |e| e.insert_text("x", 70, 0),
        |e| e.set_line(70, "y"),
        |e| e.set_line(0, "status"),
        |e| e.remove_line_at(80),
    ];
    for edit in edits {
        edit(tree.text_edit_mut(id).unwrap());
        frame(&mut tree);
        assert_eq!(scroll(&tree), 60.0);
    }
    assert_eq!(caret(&tree, id), (0, 3));
    // The x that up and down aim for stays as well.
    tree.set_text_edit_text(id, "a long line\nb\nanother one\nlast");
    set_caret(&mut tree, id, 0, 8);
    keys(&mut tree, [TextEvent::Down]);
    assert_eq!(caret(&tree, id), (1, 1));
    tree.text_edit_mut(id).unwrap().set_line(3, "changed");
    keys(&mut tree, [TextEvent::Down]);
    assert!(caret(&tree, id).1 > 5, "{:?}", caret(&tree, id));
}

#[test]
fn controls_on_top_get_the_mouse() {
    let lines = ["line"; 100].join("\n");
    let (mut tree, id, log) = editor(&lines);
    let ui = tree.node(id).unwrap().parent().unwrap();
    let on_button = AT + vec2(250.0, 20.0);
    let button = tree.add_child(
        ui,
        Node::button("Send", "Send", vec2(50.0, 30.0)).with_position(AT + vec2(230.0, 10.0)),
    );
    tree.connect(button, "pressed", ui, "pressed");
    frame(&mut tree);
    take(&log);
    let caret_before = caret(&tree, id);
    click(&mut tree, on_button);
    assert_eq!(take(&log), ["editing_toggled(false)", "pressed()"]);
    assert_eq!(tree.focused(), Some(button));
    assert_eq!(caret(&tree, id), caret_before);
    // Beside the button is the text.
    click(&mut tree, AT + vec2(100.0, 20.0));
    assert!(tree.is_editing_text());
    // The wheel does not reach through a button that is not part of it.
    let wheel = |tree: &mut SceneTree| {
        tree.input.scroll_wheel(vec2(0.0, -1.0));
        frame(tree);
        tree.text_edit(id).unwrap().scroll_vertical()
    };
    tree.input.set_mouse_position(on_button);
    assert_eq!(wheel(&mut tree), 0.0);
    tree.reparent(button, id);
    frame(&mut tree);
    assert_eq!(wheel(&mut tree), 3.0);
    take(&log);
    click(&mut tree, on_button);
    assert!(take(&log).contains(&"pressed()".to_owned()));

    // Not drawn, or drawn below: no obstacle.
    tree.node_mut(button).unwrap().visible = false;
    click(&mut tree, on_button);
    assert!(tree.is_editing_text());
    tree.release_focus();
    frame(&mut tree);
    let root = tree.root();
    let below = tree.add_child(root, Node::canvas_layer("Below", 0));
    tree.add_child(below, Node::button("B", "", vec2(500.0, 500.0)));
    click(&mut tree, on_button);
    assert!(tree.is_editing_text());
    // A field on top, and a panel (a dialog) with nothing to click on.
    let above = tree.add_child(root, Node::canvas_layer("Above", 2));
    let field = tree.add_child(
        above,
        Node::line_edit("L", "", vec2(80.0, 30.0)).with_position(AT + vec2(100.0, 100.0)),
    );
    frame(&mut tree);
    click(&mut tree, AT + vec2(120.0, 110.0));
    assert!(tree.line_edit(field).unwrap().is_editing());
    assert!(!tree.text_edit(id).unwrap().is_editing());
    let panel =
        Node::container("Dialog", rge_core::ContainerKind::Panel).with_min_size(vec2(400.0, 400.0));
    tree.add_child(above, panel);
    frame(&mut tree);
    click(&mut tree, AT + vec2(100.0, 20.0));
    assert!(!tree.is_editing_text());
}

#[test]
fn copied_text_is_only_built_when_it_changes() {
    let (mut tree, id, _) = editor("one\ntwo");
    assert_eq!(tree.take_copied_text_update().as_deref(), Some("one\n"));
    assert_eq!(tree.take_copied_text_update(), None);
    keys(&mut tree, [TextEvent::SelectAll]);
    assert_eq!(tree.take_copied_text_update().as_deref(), Some("one\ntwo"));
    frame(&mut tree);
    assert_eq!(tree.take_copied_text_update(), None);
    // The same selection of another text.
    tree.text_edit_mut(id).unwrap().set_line(0, "uno");
    assert_eq!(tree.take_copied_text_update().as_deref(), Some("uno\ntwo"));
    // Nothing is copied from outside, and it comes back after that.
    keys(&mut tree, [TextEvent::Escape]);
    assert_eq!(tree.take_copied_text_update().as_deref(), Some(""));
    tree.edit_text(id);
    assert_eq!(tree.take_copied_text_update().as_deref(), Some("two\n"));
}

/// Checks that everything a text edit draws is inside it, and returns how
/// many glyphs of its text that is.
fn drawn_inside(tree: &mut SceneTree, id: NodeId) -> usize {
    let size = tree.text_edit(id).unwrap().size;
    let to_local = tree.global_transform(id).inverse();
    let items = tree.draw_list().items;
    for i in &items {
        for corner in [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE] {
            let p = to_local.transform_point2(i.transform.transform_point2(corner));
            assert!(
                p.cmpge(Vec2::splat(-0.01)).all() && p.cmple(size + 0.01).all(),
                "{p} of {size}"
            );
        }
    }
    glyphs(&items)
        .iter()
        .filter(|i| i.color == Color::WHITE)
        .count()
}

#[test]
fn small_and_rotated_controls_keep_their_contents_inside() {
    let source = [&*"many words ".repeat(20); 20].join("\n");
    let (mut tree, id, _) = editor_with(&source, |e| e.draw_line_numbers = true);
    tree.text_edit_mut(id).unwrap().select_all();
    let resize = |tree: &mut SceneTree, size: Vec2| {
        let e = tree.text_edit_mut(id).unwrap();
        e.size = size;
        e.adjust_viewport_to_caret();
        frame(tree);
    };
    for (size, text_fits) in [(vec2(110.0, 60.0), true), (vec2(40.0, 60.0), false)] {
        resize(&mut tree, size);
        let shown = drawn_inside(&mut tree, id);
        assert_eq!(shown > 0, text_fits, "{size}: {shown}");
    }
    // No room for anything but the frame.
    for size in [vec2(3.0, 3.0), Vec2::ZERO] {
        resize(&mut tree, size);
        assert_eq!(glyphs(&tree.draw_list().items).len(), 0);
    }
    resize(&mut tree, vec2(300.0, 200.0));
    let shown = drawn_inside(&mut tree, id);
    for angle in [-0.588, 0.3, 1.0, 1.6, 4.0] {
        tree.node_mut(id).unwrap().transform.rotation = angle;
        tree.node_mut(id).unwrap().transform.position = vec2(400.0, 300.0);
        frame(&mut tree);
        assert_eq!(drawn_inside(&mut tree, id), shown, "{angle}");
        // Nothing else cuts it.
        assert!(tree.draw_list().items.iter().all(|i| i.clip.is_none()));
    }
}

#[cfg(feature = "scene")]
#[test]
fn scene_files_keep_all_colors() {
    use rge_core::PackedScene;
    fn colors(e: &mut TextEdit) -> [&mut Color; 9] {
        [
            &mut e.color,
            &mut e.text_color,
            &mut e.readonly_color,
            &mut e.placeholder_color,
            &mut e.selected_text_color,
            &mut e.caret_color,
            &mut e.selection_color,
            &mut e.current_line_color,
            &mut e.line_number_color,
        ]
    }
    let (mut tree, id, _) = editor("text");
    let mut i = 0;
    let expected = colors(tree.text_edit_mut(id).unwrap()).map(|c| {
        i += 1;
        *c = Color::hex(0x102030 + i);
        *c
    });
    let saved = PackedScene::pack(&tree, id, ".").unwrap().to_ron().unwrap();
    let mut tree = SceneTree::new();
    let node = PackedScene::parse(&saved, ".")
        .unwrap()
        .instantiate(&mut tree)
        .unwrap();
    let root = tree.root();
    let id = tree.add_child(root, node);
    let loaded = colors(tree.text_edit_mut(id).unwrap()).map(|c| *c);
    assert_eq!(loaded, expected);
}

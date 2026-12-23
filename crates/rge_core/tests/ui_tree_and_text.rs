//! A `Tree`, a `TextEdit` and a `LineEdit` in one scene: clicking one of them
//! while another is being edited hands the keyboard over.

use rge_core::prelude::*;
use rge_core::{TextEvent, TreeItemId};

struct Scene {
    tree: SceneTree,
    pages: NodeId,
    page: TreeItemId,
    text: NodeId,
    line: NodeId,
}

fn scene() -> Scene {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let mut page = None;
    let pages = tree.add_child(
        root,
        Node::tree("Pages", vec2(200.0, 200.0)).with_tree(|t| {
            t.hide_root = true;
            let top = t.create_item(None, None);
            let p = t.add_item(Some(top), ["One"]);
            t.set_editable(p, 0, true);
            page = Some(p);
        }),
    );
    let text = tree.add_child(
        root,
        Node::text_edit("Text", "", vec2(200.0, 200.0)).with_position(vec2(300.0, 0.0)),
    );
    let line = tree.add_child(
        root,
        Node::line_edit("Line", "", vec2(200.0, 40.0)).with_position(vec2(300.0, 300.0)),
    );
    let mut s = Scene {
        tree,
        pages,
        page: page.expect("set above"),
        text,
        line,
    };
    s.step();
    s
}

impl Scene {
    fn step(&mut self) {
        self.tree.process_step(1.0 / 60.0);
        self.tree.input.end_frame();
    }

    fn click(&mut self, at: Vec2) {
        self.tree.input.set_mouse_position(at);
        self.tree.input.press(MouseButton::Left);
        self.step();
        self.tree.input.release(MouseButton::Left);
        self.step();
    }

    fn type_text(&mut self, text: &str) {
        self.tree
            .input
            .push_text_event(TextEvent::Text(text.to_owned()));
        self.step();
    }

    fn title(&self) -> &str {
        self.tree.tree_view(self.pages).unwrap().text(self.page, 0)
    }

    fn rename(&mut self) {
        self.tree.set_tree_selected(self.pages, self.page, 0);
        self.tree.grab_focus(self.pages);
        assert!(self.tree.edit_tree_selected(self.pages, false));
        self.step();
        assert!(self.tree.is_editing_text());
    }
}

const TEXT: Vec2 = Vec2::new(350.0, 100.0);
const LINE: Vec2 = Vec2::new(350.0, 320.0);

#[test]
fn clicking_a_text_edit_keeps_the_title_being_typed() {
    let mut s = scene();
    s.rename();
    s.type_text("Two");
    s.click(TEXT);
    assert_eq!(s.title(), "Two");
    assert!(s.tree.tree_view(s.pages).unwrap().editor().is_none());
    s.type_text("body");
    assert_eq!(s.tree.text_edit_text(s.text).as_deref(), Some("body"));
    assert_eq!(s.title(), "Two");
}

#[test]
fn renaming_takes_the_keyboard_from_a_text_edit() {
    let mut s = scene();
    s.click(TEXT);
    s.type_text("body");
    s.rename();
    assert!(!s.tree.text_edit(s.text).unwrap().is_editing());
    s.type_text("Two");
    s.tree.input.push_text_event(TextEvent::Enter);
    s.step();
    assert_eq!(s.title(), "Two");
    assert_eq!(s.tree.text_edit_text(s.text).as_deref(), Some("body"));
}

#[test]
fn one_click_moves_between_a_line_and_a_text_edit() {
    let mut s = scene();
    s.click(LINE);
    s.type_text("a");
    s.click(TEXT);
    s.type_text("b");
    s.click(LINE);
    s.type_text("c");
    assert_eq!(s.tree.line_edit_text(s.line), Some("ac"));
    assert_eq!(s.tree.text_edit_text(s.text).as_deref(), Some("b"));
}

/// The events added for `TextEdit` also work where one line is edited.
#[test]
fn words_are_deleted_in_a_line_edit_and_in_a_tree_cell() {
    let mut s = scene();
    s.click(LINE);
    s.type_text("one two");
    s.tree.input.push_text_event(TextEvent::DeleteWordLeft);
    s.step();
    assert_eq!(s.tree.line_edit_text(s.line), Some("one "));
    s.rename();
    s.type_text("big ship");
    for event in [TextEvent::DocumentStart, TextEvent::DeleteWordRight] {
        s.tree.input.push_text_event(event);
    }
    s.tree.input.push_text_event(TextEvent::Enter);
    s.step();
    assert_eq!(s.title().trim(), "ship");
}

#[test]
fn a_tree_over_a_text_edit_takes_the_click() {
    let mut s = scene();
    let over = Node::tree("Over", vec2(100.0, 100.0))
        .with_position(vec2(320.0, 50.0))
        .with_tree(|t| {
            t.create_item(None, None);
        });
    let root = s.tree.root();
    s.tree.add_child(root, over);
    s.step();
    s.click(TEXT);
    assert!(!s.tree.text_edit(s.text).unwrap().is_editing());
}

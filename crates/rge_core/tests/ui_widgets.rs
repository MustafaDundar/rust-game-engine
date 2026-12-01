//! CheckBox / CheckButton / radio groups, LineEdit and ProgressBar.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{ButtonStyle, FillMode, TextEvent};

type Log = Rc<RefCell<Vec<String>>>;

/// Records signals with their first argument.
struct Recorder(Log);

impl Script for Recorder {
    fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let arg = match args.first() {
            Some(Variant::Bool(b)) => format!("({b})"),
            Some(Variant::Float(f)) => format!("({f})"),
            Some(v) => format!("({})", v.as_str().unwrap_or("?")),
            None => String::new(),
        };
        self.0.borrow_mut().push(format!("{method}{arg}"));
    }
}

/// A screen-space UI root with a recorder; children are placed by hand.
fn ui(children: Vec<Node>) -> (SceneTree, NodeId, Log) {
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let mut layer = Node::canvas_layer("UI", 1).with_script(Recorder(log.clone()));
    for c in children {
        layer = layer.with_child(c);
    }
    let ui = tree.add_child(root, layer);
    tree.flush_ready();
    (tree, ui, log)
}

fn listen(tree: &mut SceneTree, from: NodeId, to: NodeId, signals: &[&str]) {
    for s in signals {
        // Method names carry the sender's name so several widgets can share a log.
        let name = tree.node(from).unwrap().name.clone();
        tree.connect(from, s, to, &format!("{name}.{s}"));
    }
}

fn frame(tree: &mut SceneTree) {
    tree.process_step(0.016);
    tree.input.end_frame();
}

fn click(tree: &mut SceneTree, at: Vec2) {
    tree.input.set_mouse_position(at);
    tree.input.press(MouseButton::Left);
    frame(tree);
    tree.input.release(MouseButton::Left);
    frame(tree);
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

#[test]
fn check_boxes_toggle_and_emit_toggled_before_pressed() {
    let (mut tree, ui, log) = ui(vec![
        Node::check_box("Music", "Music", vec2(160.0, 30.0)).with_position(vec2(10.0, 10.0)),
        Node::check_button("Vsync", "V-Sync", vec2(160.0, 30.0))
            .with_position(vec2(10.0, 50.0))
            .with_button_pressed(true),
    ]);
    let music = tree.get_node_from(ui, "Music").unwrap();
    let vsync = tree.get_node_from(ui, "Vsync").unwrap();
    listen(&mut tree, music, ui, &["toggled", "pressed"]);
    listen(&mut tree, vsync, ui, &["toggled"]);

    click(&mut tree, vec2(20.0, 20.0));
    assert!(tree.button_pressed(music));
    assert_eq!(take(&log), ["Music.toggled(true)", "Music.pressed"]);
    click(&mut tree, vec2(100.0, 25.0));
    assert!(!tree.button_pressed(music));
    assert_eq!(take(&log), ["Music.toggled(false)", "Music.pressed"]);

    // Started on (no signal); keyboard focus + ui_accept toggles it.
    assert!(tree.button_pressed(vsync));
    tree.grab_focus(vsync);
    tree.input.press(Key::Enter);
    frame(&mut tree);
    tree.input.release(Key::Enter);
    assert!(!tree.button_pressed(vsync));
    assert_eq!(take(&log), ["Vsync.toggled(false)"]);

    // set_button_pressed emits only on change.
    tree.set_button_pressed(vsync, false);
    tree.set_button_pressed(vsync, true);
    frame(&mut tree);
    assert_eq!(take(&log), ["Vsync.toggled(true)"]);

    // Check styles are saved under Godot's type names.
    assert_eq!(tree.node(music).unwrap().kind.class_name(), "CheckBox");
    assert_eq!(tree.node(vsync).unwrap().kind.class_name(), "CheckButton");
    let NodeKind::Button(b) = &tree.node(vsync).unwrap().kind else {
        panic!()
    };
    assert_eq!((b.style, b.toggle_mode), (ButtonStyle::CheckButton, true));
}

#[test]
fn button_groups_work_like_radio_buttons() {
    let names = ["Easy", "Normal", "Hard"];
    let (mut tree, ui, log) = ui(names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            Node::check_box(*n, *n, vec2(120.0, 30.0))
                .with_position(vec2(10.0, 10.0 + 40.0 * i as f32))
                .with_button_group("difficulty")
                .with_button_pressed(i == 1)
        })
        .collect());
    let ids: Vec<NodeId> = names
        .iter()
        .map(|n| tree.get_node_from(ui, n).unwrap())
        .collect();
    for &id in &ids {
        listen(&mut tree, id, ui, &["toggled"]);
    }
    let on = |tree: &SceneTree| {
        ids.iter()
            .map(|&id| tree.button_pressed(id))
            .collect::<Vec<_>>()
    };

    click(&mut tree, vec2(20.0, 100.0)); // Hard
    assert_eq!(on(&tree), [false, false, true]);
    // Like Godot: the others are released first, then this one reports on.
    assert_eq!(take(&log), ["Normal.toggled(false)", "Hard.toggled(true)"]);

    // Clicking the pressed one keeps it pressed (no allow_unpress).
    click(&mut tree, vec2(20.0, 100.0));
    assert_eq!(on(&tree), [false, false, true]);
    assert_eq!(take(&log), ["Hard.toggled(true)"]);

    tree.set_button_pressed(ids[0], true);
    frame(&mut tree);
    assert_eq!(on(&tree), [true, false, false]);
    assert_eq!(take(&log), ["Hard.toggled(false)", "Easy.toggled(true)"]);

    // A plain toggle button looks pressed while on.
    let mut t = SceneTree::new();
    let b = t.add_child(
        t.root(),
        Node::button("B", "B", vec2(10.0, 10.0)).with_toggle_mode(true),
    );
    t.set_button_pressed(b, true);
    assert!(t.button_pressed(b));
}

#[test]
fn line_edits_type_edit_and_submit() {
    let (mut tree, ui, log) = ui(vec![
        Node::line_edit("Name", "Your name", vec2(200.0, 36.0)).with_position(vec2(10.0, 10.0)),
    ]);
    let name = tree.get_node_from(ui, "Name").unwrap();
    listen(
        &mut tree,
        name,
        ui,
        &[
            "text_changed",
            "text_submitted",
            "editing_toggled",
            "text_change_rejected",
        ],
    );
    tree.input.add_action("jump", [Key::Space]);

    click(&mut tree, vec2(100.0, 20.0));
    assert!(tree.is_editing_text());
    assert_eq!(tree.focused(), Some(name));
    assert_eq!(take(&log), ["Name.editing_toggled(true)"]);

    tree.input.type_text("Ada");
    tree.input.type_text(" L");
    tree.input.press(Key::Space); // typing a space must not make the player jump
    frame(&mut tree);
    assert!(!tree.input.is_action_pressed("jump"));
    assert!(tree.input.is_keyboard_captured());
    tree.input.release(Key::Space);
    assert_eq!(tree.line_edit_text(name), Some("Ada L"));
    assert_eq!(
        take(&log),
        ["Name.text_changed(Ada)", "Name.text_changed(Ada L)"]
    );

    for e in [TextEvent::Backspace, TextEvent::Home, TextEvent::Delete] {
        tree.input.push_text_event(e);
    }
    tree.input.type_text("Ö");
    tree.input.push_text_event(TextEvent::End);
    tree.input.push_text_event(TextEvent::Left);
    tree.input.type_text("ğ");
    frame(&mut tree);
    assert_eq!(tree.line_edit_text(name), Some("Ödağ "));
    assert_eq!(tree.line_edit(name).unwrap().caret_column(), 4);
    take(&log);

    // Control characters never get in.
    tree.input.type_text("\u{8}\t");
    frame(&mut tree);
    assert_eq!(tree.line_edit_text(name), Some("Ödağ "));

    // max_length keeps the start of the typed text and reports the rest.
    tree.set_line_edit_text(name, "");
    tree.line_edit_mut(name).unwrap().max_length = 4;
    tree.input.type_text("abcdef");
    frame(&mut tree);
    assert_eq!(tree.line_edit_text(name), Some("abcd"));
    assert_eq!(
        take(&log),
        ["Name.text_changed(abcd)", "Name.text_change_rejected(ef)"]
    );

    tree.input.push_text_event(TextEvent::Enter);
    tree.input.press(Key::Enter);
    frame(&mut tree);
    tree.input.release(Key::Enter);
    assert!(!tree.is_editing_text());
    assert_eq!(
        take(&log),
        ["Name.text_submitted(abcd)", "Name.editing_toggled(false)"]
    );
    // The same Enter does not start editing again through ui_accept.
    frame(&mut tree);
    assert!(!tree.is_editing_text());
    assert!(!tree.input.is_keyboard_captured());
    assert_eq!(tree.focused(), Some(name), "submitting keeps the focus");

    // Focused but not editing: ui_accept starts editing, a click elsewhere stops it.
    tree.input.press(Key::Enter);
    frame(&mut tree);
    tree.input.release(Key::Enter);
    assert!(tree.is_editing_text());
    click(&mut tree, vec2(500.0, 500.0));
    assert!(!tree.is_editing_text());

    // Clicking puts the caret near the click; Escape stops editing.
    click(&mut tree, vec2(12.0, 20.0));
    assert_eq!(tree.line_edit(name).unwrap().caret_column(), 0);
    tree.input.push_text_event(TextEvent::Escape);
    frame(&mut tree);
    assert!(!tree.is_editing_text());

    // Read-only fields can be focused but not changed.
    tree.line_edit_mut(name).unwrap().editable = false;
    click(&mut tree, vec2(100.0, 20.0));
    assert!(!tree.is_editing_text());
}

#[test]
fn long_text_scrolls_to_keep_the_caret_visible() {
    let (mut tree, ui, _log) = ui(vec![
        Node::line_edit("F", "", vec2(80.0, 30.0)).with_secret(true),
    ]);
    let f = tree.get_node_from(ui, "F").unwrap();
    tree.edit_line(f);
    tree.input.type_text("a very long password indeed");
    frame(&mut tree);
    let e = tree.line_edit(f).unwrap();
    assert!(e.text().len() > 20);
    // The window moved right and nothing is drawn past the field.
    let draw = tree.draw_list();
    let right = draw
        .items
        .iter()
        .map(|i| i.transform.translation.x + i.transform.matrix2.x_axis.x.max(0.0))
        .fold(0.0f32, f32::max);
    assert!(draw.items.len() > 8, "glyphs are drawn");
    assert!(right <= 80.0 + 1e-3, "drawn up to x = {right}");
    tree.input.push_text_event(TextEvent::Home);
    frame(&mut tree);
    assert_eq!(tree.line_edit(f).unwrap().caret_column(), 0);
}

#[test]
fn progress_bars_snap_clamp_and_fill() {
    let (mut tree, ui, log) = ui(vec![Node::progress_bar(
        "HP",
        0.0,
        200.0,
        50.0,
        vec2(200.0, 20.0),
    )]);
    let hp = tree.get_node_from(ui, "HP").unwrap();
    listen(&mut tree, hp, ui, &["value_changed"]);
    assert_eq!(tree.progress_value(hp), Some(50.0));
    tree.set_progress_value(hp, 123.456);
    tree.set_progress_value(hp, 999.0);
    tree.set_progress_value(hp, 999.0);
    frame(&mut tree);
    assert_eq!(
        take(&log),
        ["HP.value_changed(123.46)", "HP.value_changed(200)"]
    );
    let NodeKind::ProgressBar(p) = &tree.node(hp).unwrap().kind else {
        panic!()
    };
    assert_eq!(p.percentage_text(), "100%");

    let p = tree.progress_bar_mut(hp).unwrap();
    p.fill_mode = FillMode::BottomToTop;
    tree.set_progress_value(hp, 33.333);
    let NodeKind::ProgressBar(p) = &tree.node(hp).unwrap().kind else {
        panic!()
    };
    assert_eq!(p.percentage_text(), "16%");
    assert!((p.ratio() - 0.166_665).abs() < 1e-4);
}

#[test]
fn boxes_stretch_new_controls() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let vbox = tree.add_child(
        root,
        Node::vbox("Box")
            .with_min_size(vec2(300.0, 0.0))
            .with_child(Node::line_edit("Name", "", vec2(50.0, 30.0)))
            .with_child(Node::progress_bar("Bar", 0.0, 1.0, 0.5, vec2(50.0, 20.0)))
            .with_child(Node::check_box("Check", "On", vec2(50.0, 30.0))),
    );
    tree.process_step(0.016);
    for (name, h) in [("Name", 30.0), ("Bar", 20.0)] {
        let id = tree.get_node_from(vbox, name).unwrap();
        let size = match &tree.node(id).unwrap().kind {
            NodeKind::LineEdit(e) => e.size,
            NodeKind::ProgressBar(p) => p.size,
            _ => unreachable!(),
        };
        assert_eq!(size, vec2(300.0, h), "{name}");
    }
}

#[cfg(feature = "scene")]
#[test]
fn widgets_load_and_save_in_scene_files() {
    use rge_core::PackedScene;
    let text = r#"(
        name: "Menu", type: "VBoxContainer",
        children: [
            (name: "Sound", type: "CheckBox", text: "Sound", button_pressed: true),
            (name: "Easy", type: "CheckBox", text: "Easy", button_group: "diff"),
            (name: "Full", type: "CheckButton", text: "Fullscreen"),
            (name: "Name", type: "LineEdit", placeholder_text: "Name", max_length: 12, text: "Ada"),
            (name: "Pass", type: "LineEdit", secret: true, editable: false),
            (name: "Load", type: "ProgressBar", value: 40, fill_mode: EndToBegin, show_percentage: false),
        ],
    )"#;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let menu = tree.add_child(root, node);
    tree.flush_ready();
    let get = |tree: &SceneTree, n| tree.get_node_from(menu, n).unwrap();
    assert!(tree.button_pressed(get(&tree, "Sound")));
    let name = get(&tree, "Name");
    let e = tree.line_edit(name).unwrap();
    assert_eq!(
        (e.text(), e.placeholder.as_str(), e.max_length),
        ("Ada", "Name", 12)
    );
    assert_eq!(tree.progress_value(get(&tree, "Load")), Some(40.0));

    let saved = PackedScene::pack(&tree, menu, ".")
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "type: \"CheckBox\"",
        "button_pressed: true",
        "button_group: \"diff\"",
        "type: \"CheckButton\"",
        "placeholder_text: \"Name\"",
        "max_length: 12",
        "secret: true",
        "editable: false",
        "fill_mode: EndToBegin",
        "show_percentage: false",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
    assert!(
        !saved.contains("toggle_mode"),
        "check boxes toggle by default: {saved}"
    );
}

/// A field holding `text`, clicked into (so it is being edited).
fn editing(text: &str) -> (SceneTree, NodeId, Log) {
    let (mut tree, ui, log) = ui(vec![
        Node::line_edit("Field", "", vec2(300.0, 36.0)).with_position(vec2(10.0, 10.0)),
    ]);
    let field = tree.get_node_from(ui, "Field").unwrap();
    listen(&mut tree, field, ui, &["text_changed"]);
    tree.set_line_edit_text(field, text);
    click(&mut tree, vec2(300.0, 20.0)); // past the text: the caret goes to the end
    take(&log);
    (tree, field, log)
}

fn keys(tree: &mut SceneTree, events: impl IntoIterator<Item = TextEvent>) {
    for e in events {
        tree.input.push_text_event(e);
    }
    frame(tree);
}

#[test]
fn line_edit_selection_with_keys() {
    let (mut tree, field, log) = editing("hello brave world");
    let e = |tree: &SceneTree| tree.line_edit(field).unwrap().clone();
    assert_eq!(e(&tree).caret_column(), 17);

    keys(&mut tree, [TextEvent::SelectWordLeft]);
    assert_eq!(e(&tree).selected_text(), "world");
    keys(&mut tree, [TextEvent::SelectLeft]);
    assert_eq!(e(&tree).selected_text(), " world");
    // Typing replaces the selection.
    tree.input.type_text("!");
    frame(&mut tree);
    assert_eq!(tree.line_edit_text(field), Some("hello brave!"));
    assert!(!e(&tree).has_selection());
    assert_eq!(take(&log), ["Field.text_changed(hello brave!)"]);

    // Word jumps skip spaces and punctuation, then a word.
    keys(&mut tree, [TextEvent::WordLeft]);
    assert_eq!(e(&tree).caret_column(), 6);
    keys(&mut tree, [TextEvent::SelectHome]);
    assert_eq!(e(&tree).selection(), Some((0, 6)));
    // An arrow without Shift collapses the selection to that side.
    keys(&mut tree, [TextEvent::Right]);
    assert_eq!(
        (e(&tree).caret_column(), e(&tree).has_selection()),
        (6, false)
    );

    keys(&mut tree, [TextEvent::SelectAll, TextEvent::Backspace]);
    assert_eq!(tree.line_edit_text(field), Some(""));
}

#[test]
fn copy_cut_and_paste() {
    let (mut tree, field, _log) = editing("copy me");
    keys(&mut tree, [TextEvent::SelectWordLeft, TextEvent::Copy]);
    assert_eq!(tree.clipboard_get(), "me");
    assert_eq!(
        tree.take_clipboard_update().as_deref(),
        Some("me"),
        "for the system clipboard"
    );
    assert_eq!(tree.take_clipboard_update(), None);

    keys(
        &mut tree,
        [TextEvent::Home, TextEvent::SelectWordRight, TextEvent::Cut],
    );
    assert_eq!(tree.line_edit_text(field), Some(" me"));
    assert_eq!(tree.clipboard_get(), "copy");
    // Pasted line breaks become spaces; max_length still applies.
    tree.line_edit_mut(field).unwrap().max_length = 8;
    keys(
        &mut tree,
        [TextEvent::End, TextEvent::Paste("\ntoo much".into())],
    );
    assert_eq!(tree.line_edit_text(field), Some(" me too "));

    // Passwords are never copied.
    tree.line_edit_mut(field).unwrap().secret = true;
    keys(&mut tree, [TextEvent::SelectAll, TextEvent::Copy]);
    assert_eq!(tree.clipboard_get(), "copy");
    assert_eq!(
        tree.selected_text(),
        "",
        "nothing for the browser to copy either"
    );
}

#[test]
fn mouse_drag_and_double_click_select() {
    let (mut tree, field, _log) = editing("alpha beta gamma");
    let caret_x = |tree: &mut SceneTree, col: usize| {
        // The x of column `col` inside the field (8 px padding, field at x 10).
        let text: String = "alpha beta gamma".chars().take(col).collect();
        10.0 + 8.0 + tree.fonts.measure(rge_core::FontId::DEFAULT, &text, 18.0).x
    };
    let (from, to) = (caret_x(&mut tree, 6), caret_x(&mut tree, 10));
    tree.process_step(1.0); // well after the first click: no double click
    tree.input.set_mouse_position(vec2(from, 20.0));
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    tree.input.set_mouse_position(vec2(to, 20.0));
    frame(&mut tree);
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    assert_eq!(tree.line_edit(field).unwrap().selected_text(), "beta");

    // A double click selects the word under it.
    let at = caret_x(&mut tree, 13);
    click(&mut tree, vec2(at, 20.0));
    click(&mut tree, vec2(at, 20.0));
    assert_eq!(tree.line_edit(field).unwrap().selected_text(), "gamma");
    // Clicking elsewhere stops editing and drops the selection.
    click(&mut tree, vec2(600.0, 300.0));
    assert!(!tree.line_edit(field).unwrap().has_selection());
}

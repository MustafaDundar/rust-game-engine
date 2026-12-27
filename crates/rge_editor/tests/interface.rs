//! The whole editor, used with mouse and keyboard but without a window.

use std::path::{Path, PathBuf};

use rge::rge_core::TextEvent;
use rge::{Key, MouseButton, NodeId, SceneTree, Vec2, vec2};
use rge_editor::editor::{Editor, Options, setup};
use rge_editor::text::NodeUid;

const DELTA: f32 = 1.0 / 60.0;

const SCENE: &str = r##"// A small scene.
(
    name: "Main",
    type: "Node2D",
    children: [
        // The box.
        (name: "Box", type: "ColorRect", size: (100, 100), position: (200, 200), color: "#ff0000"),
        (name: "Ball", type: "Circle2D", radius: 40, position: (600, 300)), // round
        (
            name: "Turned",
            position: (900, 400),
            rotation_degrees: 90,
            children: [
                (name: "Inner", type: "ColorRect", size: (60, 60)),
            ],
        ),
        (name: "Player", type: "CharacterBody2D", script: "Player(speed: 3)", position: (640, 600), meta: {"hp": 5}),
    ],
)
"##;

/// A folder of a test, which goes away with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("rge_editor_{name}_{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        std::fs::remove_dir_all(&path).ok();
        std::fs::create_dir_all(&path).unwrap();
        // The end of the project.
        std::fs::write(path.join("Cargo.toml"), "").unwrap();
        Self(path)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Window {
    tree: SceneTree,
    id: NodeId,
    prefix: String,
}

impl Window {
    fn open(name: &str, scene: Option<&Path>) -> Self {
        Self::with_size(name, scene, vec2(1440.0, 900.0))
    }

    fn with_size(name: &str, scene: Option<&Path>, size: Vec2) -> Self {
        let mut tree = SceneTree::new();
        tree.set_viewport_size(size);
        let prefix = format!("user://test_{name}_{}/", std::process::id());
        for file in rge::rge_core::fs::list_user_files() {
            if file.starts_with(&prefix) {
                rge::rge_core::fs::remove(&file).ok();
            }
        }
        let mut window = Self {
            id: tree.root(),
            tree,
            prefix,
        };
        window.start(scene);
        window
    }

    fn start(&mut self, scene: Option<&Path>) {
        let options = Options {
            scene: scene.map(Path::to_path_buf),
            prefix: self.prefix.clone(),
            preview: None,
        };
        self.id = setup(&mut self.tree, options);
        self.frames(3);
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.tree.process_step(DELTA);
            self.tree.input.end_frame();
        }
    }

    fn editor(&mut self) -> &mut Editor {
        self.tree.script_mut(self.id).unwrap()
    }

    fn move_to(&mut self, at: Vec2) {
        self.tree.input.set_mouse_position(at);
        self.frames(1);
    }

    fn click(&mut self, at: Vec2) {
        self.move_to(at);
        self.tree.mouse_button_event(MouseButton::Left, true);
        self.frames(1);
        self.tree.mouse_button_event(MouseButton::Left, false);
        self.frames(2);
        // The next one is no double click.
        self.frames(40);
    }

    fn press(&mut self, from: Vec2, to: Vec2) {
        self.move_to(from);
        self.tree.mouse_button_event(MouseButton::Left, true);
        self.frames(1);
        for i in 1..=5 {
            self.move_to(from.lerp(to, i as f32 / 5.0));
        }
    }

    fn drag(&mut self, from: Vec2, to: Vec2) {
        self.press(from, to);
        self.release();
    }

    fn release(&mut self) {
        self.tree.mouse_button_event(MouseButton::Left, false);
        self.frames(40);
    }

    fn key(&mut self, key: Key) {
        self.tree.input.press(key);
        let event = match key {
            Key::Enter => Some(TextEvent::Enter),
            Key::Escape => Some(TextEvent::Escape),
            Key::Tab => Some(TextEvent::Tab),
            Key::Down => Some(TextEvent::Down),
            Key::Delete => Some(TextEvent::Delete),
            _ => None,
        };
        if let Some(event) = event {
            self.tree.input.push_text_event(event);
        }
        self.frames(1);
        self.tree.input.release(key);
        self.frames(2);
    }

    /// What the window sends for a key together with Ctrl.
    fn ctrl(&mut self, key: Key, event: TextEvent) {
        self.tree.input.press(Key::LeftCtrl);
        self.tree.input.press(key);
        self.tree.input.push_text_event(event);
        self.frames(1);
        self.tree.input.release(key);
        self.tree.input.release(Key::LeftCtrl);
        self.frames(2);
    }

    fn save(&mut self) {
        self.ctrl(Key::S, shortcut('s'));
    }

    fn undo(&mut self) {
        self.ctrl(Key::Z, TextEvent::Undo);
    }

    /// Replaces what is in the field that is edited.
    fn retype(&mut self, text: &str) {
        self.tree.input.push_text_event(TextEvent::SelectAll);
        self.frames(1);
        self.type_text(text);
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.tree.input.type_text(&c.to_string());
            self.frames(1);
        }
    }

    fn node(&mut self, path: &[usize]) -> NodeUid {
        let scene = self.editor().document().unwrap().scene().clone();
        scene.at(path).unwrap().uid()
    }

    /// Where a point of the canvas is in the window.
    fn on_canvas(&mut self, x: f32, y: f32) -> Vec2 {
        self.editor().canvas().to_window(vec2(x, y))
    }

    /// The middle of a row in the scene tree.
    fn row(&mut self, path: &[usize]) -> Vec2 {
        let uid = self.node(path);
        let script: &dyn std::any::Any = self.tree.script(self.id).unwrap();
        let editor: &Editor = script.downcast_ref().unwrap();
        let rect = editor.panel().row_rect(&self.tree, uid);
        let rect = rect.expect("the row is shown");
        vec2(rect.position.x + 90.0, rect.center().y)
    }

    fn center(&mut self, control: NodeId) -> Vec2 {
        let size = self.tree.item_rect(control).unwrap().size;
        self.tree.global_transform(control).translation + size * 0.5
    }

    /// The middle of a property's control.
    fn field(&mut self, name: &str, part: usize) -> Vec2 {
        let parts = self.editor().inspector().field(name);
        let id = parts.unwrap_or_else(|| panic!("{name} is not shown"))[part];
        self.center(id)
    }

    fn button(&mut self, name: &str) {
        let id = self.tree.get_node(&format!("Editor/{name}")).unwrap();
        let at = self.center(id);
        self.click(at);
    }

    fn answer(&mut self, button: usize) {
        let id = self.editor().dialog().expect("a dialog").button(button);
        let at = self.center(id.unwrap());
        self.click(at);
    }

    fn dialog(&mut self) -> Option<String> {
        self.editor().dialog_title().map(str::to_owned)
    }

    fn text(&mut self) -> String {
        self.editor().document().unwrap().scene().print()
    }

    fn selected(&mut self) -> Vec<String> {
        let document = self.editor().document().unwrap();
        let name = |uid| document.scene().node(uid).unwrap().desc().name.clone();
        document.selection().iter().map(|&n| name(n)).collect()
    }

    fn raw(&mut self, path: &[usize], field: &str) -> Option<String> {
        let document = self.editor().document().unwrap();
        let node = document.scene().at(path).unwrap();
        node.field(field).map(str::to_owned)
    }

    fn modified(&mut self) -> bool {
        self.editor().document().unwrap().is_modified()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        for file in rge::rge_core::fs::list_user_files() {
            if file.starts_with(&self.prefix) {
                rge::rge_core::fs::remove(&file).ok();
            }
        }
    }
}

fn shortcut(key: char) -> TextEvent {
    TextEvent::Shortcut { key, shift: false }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn edits_with_the_mouse_and_undoes_all() {
    let folder = Folder::new("all");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("all", Some(&path));
    assert_eq!(w.tree.take_window_title().unwrap(), "main.ron - RGE Editor");

    // Select in the view, then drag: the box follows the mouse exactly.
    let from = w.on_canvas(250.0, 250.0);
    w.click(from);
    assert_eq!(w.selected(), ["Box"]);
    let to = w.on_canvas(350.0, 200.0);
    w.drag(from, to);
    let moved = w.raw(&[0], "position").unwrap();
    let moved = rge_editor::literal::to_vec2(&moved).unwrap();
    assert!(
        (moved - vec2(300.0, 150.0)).abs().max_element() <= 1.0,
        "{moved}"
    );
    assert!(w.modified());
    assert_eq!(
        w.tree.take_window_title().unwrap(),
        "main.ron * - RGE Editor"
    );
    w.undo();
    assert_eq!(w.text(), SCENE, "one drag is one step");
    assert_eq!(w.tree.take_window_title().unwrap(), "main.ron - RGE Editor");
    w.drag(from, to);

    // A value.
    let at = w.row(&[1]);
    w.click(at);
    assert_eq!(w.selected(), ["Ball"]);
    let at = w.field("radius", 0);
    w.click(at);
    w.retype("55");
    w.key(Key::Enter);
    assert_eq!(w.raw(&[1], "radius").unwrap(), "55");

    // Hiding with the check box in the tree.
    let row = w.row(&[1]);
    let right = w.editor().rects().tree.end().x;
    let mut hidden = false;
    for x in (0..60).step_by(6) {
        w.click(vec2(right - x as f32, row.y));
        hidden = w.raw(&[1], "visible").is_some_and(|v| v == "false");
        if hidden {
            break;
        }
    }
    assert!(hidden, "no check box in the row");

    // A name.
    let at = w.row(&[1]);
    w.click(at);
    w.key(Key::F2);
    w.retype("Moon");
    w.key(Key::Enter);
    assert_eq!(w.raw(&[1], "name").unwrap(), "\"Moon\"");

    // Into the turned node: it is seen at the same place.
    let ball = w.node(&[1]);
    let before = w.editor().stage().transform(ball).translation;
    let (from, to) = (w.row(&[1]), w.row(&[2]));
    w.drag(from, to);
    assert_eq!(w.raw(&[1, 1], "name").unwrap(), "\"Moon\"");
    let after = w.editor().stage().transform(ball).translation;
    assert!(before.distance(after) < 0.1, "{before} {after}");

    // Above the box.
    let (from, to) = (w.row(&[2]), w.row(&[0]));
    w.drag(from, to - vec2(0.0, 9.0));
    assert_eq!(w.raw(&[0], "name").unwrap(), "\"Player\"");
    w.tree.input.press(Key::LeftAlt);
    w.key(Key::Down);
    w.tree.input.release(Key::LeftAlt);
    assert_eq!(w.raw(&[1], "name").unwrap(), "\"Player\"");
    // In a slow frame, Alt is released before the arrow key is seen.
    w.tree.input.press(Key::LeftAlt);
    w.frames(1);
    w.tree.input.release(Key::LeftAlt);
    w.key(Key::Down);
    assert_eq!(w.raw(&[2], "name").unwrap(), "\"Player\"");
    w.undo();

    // Copies, additions and removals.
    w.ctrl(Key::D, shortcut('d'));
    assert_eq!(w.selected(), ["Player2"]);
    w.key(Key::Delete);
    assert_eq!(
        w.editor().document().unwrap().scene().root().child_count(),
        3
    );
    w.button("Add");
    assert_eq!(w.dialog().unwrap(), "Add a node to Main");
    w.type_text("timer");
    w.key(Key::Enter);
    assert_eq!(w.dialog(), None);
    assert_eq!(w.selected(), ["Timer"]);

    w.save();
    assert_eq!(read(&path), w.text());
    assert!(!w.modified());
    assert!(read(&path).contains("script: \"Player(speed: 3)\""));
    for _ in 0..30 {
        w.undo();
    }
    assert_eq!(w.editor().status().0, "Nothing to undo");
    assert_eq!(w.text(), SCENE);
    w.save();
    assert_eq!(read(&path), SCENE);
}

#[test]
fn a_typed_value_belongs_to_its_node() {
    let folder = Folder::new("pending");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("pending", Some(&path));
    let at = w.row(&[1]);
    w.click(at);
    let at = w.field("radius", 0);
    w.click(at);
    w.retype("77");
    let at = w.row(&[0]);
    w.click(at);
    assert_eq!(w.selected(), ["Box"]);
    assert_eq!(w.raw(&[1], "radius").unwrap(), "77");
    assert_eq!(w.raw(&[0], "radius"), None);

    // Saving takes it as well.
    let at = w.field("position", 0);
    w.click(at);
    w.retype("5");
    w.save();
    assert!(
        read(&path).contains("position: (5, 200)"),
        "{}",
        read(&path)
    );

    // Escape does not.
    let at = w.field("position", 0);
    w.click(at);
    w.retype("6");
    w.key(Key::Escape);
    let at = w.row(&[1]);
    w.click(at);
    assert_eq!(w.raw(&[0], "position").unwrap(), "(5, 200)");
    assert!(!w.modified());
}

#[test]
fn nonsense_changes_nothing() {
    let folder = Folder::new("nonsense");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("nonsense", Some(&path));
    let at = w.row(&[0]);
    w.click(at);
    for (field, text) in [
        ("position", "nan"),
        ("position", "1), scale: (2"),
        ("color", "#12"),
        ("size", "big"),
        ("z_index", "1.5"),
        ("groups", "[\"a\""),
        ("name", "a/b"),
    ] {
        let at = w.field(field, 0);
        w.click(at);
        w.retype(text);
        let away = w.row(&[0]);
        w.click(away);
        let error = w.editor().inspector().field_error(field).map(str::to_owned);
        assert!(error.is_some(), "{field}: {text}");
        assert_eq!(w.text(), SCENE, "{field}: {text}");
        // And back.
        let at = w.field(field, 0);
        w.click(at);
        w.key(Key::Escape);
        assert_eq!(w.editor().inspector().field_error(field), None, "{field}");
    }

    // After Enter, typing goes on.
    let at = w.field("position", 0);
    w.click(at);
    w.retype("7x");
    w.key(Key::Enter);
    let error = w.editor().inspector().field_error("position");
    assert_eq!(error, Some("\"7x\" is not a number"));
    w.key(Key::Escape);
    assert_eq!(w.editor().inspector().field_error("position"), None);
    assert_eq!(w.selected(), ["Box"]);
    let at = w.field("position", 0);
    w.click(at);
    w.retype("7x");
    w.key(Key::Enter);
    w.retype("7");
    w.key(Key::Enter);
    assert_eq!(w.raw(&[0], "position").unwrap(), "(7, 200)");
}

#[test]
fn escape_ends_one_thing_at_a_time() {
    let folder = Folder::new("escape");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("escape", Some(&path));
    // A name in the tree.
    let at = w.row(&[0]);
    w.click(at);
    w.key(Key::F2);
    w.retype("Nothing");
    w.key(Key::Escape);
    assert_eq!(w.text(), SCENE);
    assert_eq!(w.selected(), ["Box"]);
    // A drag in the view, which goes nowhere after that.
    let (from, to) = (w.on_canvas(250.0, 250.0), w.on_canvas(400.0, 300.0));
    w.press(from, to);
    w.key(Key::Escape);
    w.move_to(from);
    w.release();
    assert_eq!(w.text(), SCENE);
    let uid = w.node(&[0]);
    let place = w.editor().stage().transform(uid).translation;
    assert_eq!(
        (place, w.selected()),
        (vec2(200.0, 200.0), vec!["Box".to_owned()])
    );
    // A dialog.
    w.button("Add");
    w.key(Key::Escape);
    assert_eq!((w.dialog(), w.selected()), (None, vec!["Box".to_owned()]));
    w.key(Key::Escape);
    assert_eq!(w.selected(), [""; 0]);
}

#[test]
fn enter_uses_the_button_that_tab_reached() {
    let folder = Folder::new("tab");
    let path = folder.file("main.ron", SCENE);
    // Cancel, "Don't save", and Save without Tab.
    for (tabs, stays, saves) in [(3, true, false), (2, false, false), (0, false, true)] {
        let mut w = Window::open("tab", Some(&path));
        let at = w.row(&[0]);
        w.click(at);
        w.key(Key::Delete);
        w.ctrl(Key::N, shortcut('n'));
        assert_eq!(w.dialog().unwrap(), "Save the changes?");
        for _ in 0..tabs {
            w.key(Key::Tab);
        }
        w.key(Key::Enter);
        assert_eq!(w.dialog(), None);
        let stayed = w.editor().document().unwrap().path().is_some();
        assert_eq!((stayed, read(&path) != SCENE), (stays, saves), "{tabs}");
    }
}

#[test]
fn shortcuts_do_not_move_the_cursor_of_the_tree() {
    let folder = Folder::new("cursor");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("cursor", Some(&path));
    let at = w.row(&[1]);
    w.click(at);
    w.save();
    assert_eq!(w.selected(), ["Ball"]);
    w.ctrl(Key::D, shortcut('d'));
    assert_eq!(w.selected(), ["Ball2"]);
    w.key(Key::Down);
    assert_eq!(w.selected(), ["Turned"], "the arrow keys do");
}

#[test]
fn the_clipboard_has_nodes_as_text() {
    let folder = Folder::new("clipboard");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("clipboard", Some(&path));
    let at = w.row(&[0]);
    w.click(at);
    w.ctrl(Key::X, TextEvent::Cut);
    let text = w.tree.clipboard_get().to_owned();
    assert!(text.contains("ColorRect"), "{text}");
    let at = w.row(&[1]);
    w.click(at);
    w.ctrl(Key::V, TextEvent::Paste(text));
    assert_eq!(w.raw(&[1, 1], "name").unwrap(), "\"Box\"");
    let before = w.text();
    for bad in ["hello", "(type: \"Node2D\"", "(typ: 3)", ""] {
        w.ctrl(Key::V, TextEvent::Paste(bad.to_owned()));
        assert!(w.editor().status().1, "{bad}");
        assert_eq!(w.text(), before);
    }
}

#[test]
fn closing_asks_about_changes() {
    let folder = Folder::new("close");
    let path = folder.file("main.ron", SCENE);
    let change = |w: &mut Window| {
        let at = w.row(&[0]);
        w.click(at);
        w.key(Key::Delete);
        assert!(w.modified());
        w.tree.request_close();
        w.frames(2);
        assert_eq!(w.dialog().unwrap(), "Save the changes?");
        assert!(!w.tree.is_quit_requested());
    };

    let mut w = Window::open("close", Some(&path));
    change(&mut w);
    // Cancel, with the button and the key.
    w.answer(2);
    assert_eq!(w.dialog(), None);
    w.tree.request_close();
    w.frames(2);
    w.key(Key::Escape);
    assert_eq!(w.dialog(), None);
    assert!(w.modified() && !w.tree.is_quit_requested());

    // Saving fails: the file is a folder now.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    w.tree.request_close();
    w.frames(2);
    w.answer(0);
    assert!(!w.tree.is_quit_requested());
    assert!(w.modified());
    assert!(w.dialog().is_some());
    std::fs::remove_dir(&path).unwrap();
    w.key(Key::Escape);
    std::fs::write(&path, SCENE).unwrap();
    w.tree.request_close();
    w.frames(2);
    w.key(Key::Enter);
    assert!(w.tree.is_quit_requested());
    assert!(!read(&path).contains("Box"));

    std::fs::write(&path, SCENE).unwrap();
    let mut w = Window::open("close2", Some(&path));
    change(&mut w);
    w.answer(1);
    assert!(w.tree.is_quit_requested());
    assert_eq!(read(&path), SCENE);

    // Nothing to ask.
    let mut w = Window::open("close3", Some(&path));
    w.tree.request_close();
    w.frames(2);
    assert!(w.tree.is_quit_requested());
}

#[test]
fn a_dialog_keeps_the_rest_from_acting() {
    let folder = Folder::new("modal");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("modal", Some(&path));
    let row = w.row(&[1]);
    let ball = w.on_canvas(600.0, 300.0);
    w.ctrl(Key::O, shortcut('o'));
    assert_eq!(w.dialog().unwrap(), "Open a scene");
    w.click(row);
    assert!(w.selected().is_empty());
    w.press(ball, ball + vec2(-60.0, -200.0));
    w.release();
    w.save();
    w.key(Key::F5);
    w.undo();
    assert_eq!(w.dialog().unwrap(), "Open a scene");
    assert!(w.selected().is_empty() && !w.editor().is_running());
    w.key(Key::Escape);
    assert_eq!(w.text(), SCENE);
    w.click(row);
    assert_eq!(w.selected(), ["Ball"]);
}

#[test]
fn opens_and_saves_through_dialogs() {
    let folder = Folder::new("files");
    let path = folder.file("main.ron", SCENE);
    folder.file("other.ron", "(name: \"Other\")");
    folder.file("broken.ron", "(name: \"Other\", ");
    let mut w = Window::open("files", Some(&path));
    let at = w.row(&[0]);
    w.click(at);
    w.key(Key::Delete);

    // Save as: a name that is taken is a question.
    let save_as = TextEvent::Shortcut {
        key: 's',
        shift: true,
    };
    w.ctrl(Key::S, save_as.clone());
    assert_eq!(w.dialog().unwrap(), "Save the scene as");
    w.retype("other");
    w.key(Key::Enter);
    assert_eq!(w.dialog().unwrap(), "Replace the file?");
    w.key(Key::Escape);
    assert_eq!(read(&folder.0.join("other.ron")), "(name: \"Other\")");
    w.key(Key::Escape);
    assert_eq!(w.dialog(), None);
    w.ctrl(Key::S, save_as);
    w.retype("new");
    w.key(Key::Enter);
    assert_eq!(w.dialog(), None);
    assert_eq!(read(&folder.0.join("new.ron")), w.text());
    assert_eq!(read(&path), SCENE);

    // Broken and missing files leave the open one alone.
    let before = w.text();
    w.ctrl(Key::O, shortcut('o'));
    w.type_text("nothing.ron");
    w.key(Key::Enter);
    assert_eq!(w.dialog().unwrap(), "Open a scene");
    w.retype("broken.ron");
    w.key(Key::Enter);
    assert_eq!(w.dialog().unwrap(), "broken.ron cannot be opened");
    assert!(w.editor().status().1);
    w.key(Key::Enter);
    assert_eq!(w.text(), before);

    // With the list: "../", then the files by name.
    w.ctrl(Key::O, shortcut('o'));
    let list = w.editor().dialog().unwrap().list().unwrap();
    let names: Vec<String> = w
        .tree
        .item_list(list)
        .unwrap()
        .items
        .iter()
        .map(|i| i.text.clone())
        .collect();
    assert_eq!(
        names,
        ["../", "broken.ron", "main.ron", "new.ron", "other.ron"]
    );
    w.type_text("main.ron");
    w.key(Key::Enter);
    assert_eq!(w.text(), SCENE);

    // A new scene asks for a name when it is saved.
    w.ctrl(Key::N, shortcut('n'));
    assert_eq!(w.dialog(), None);
    w.button("Save");
    assert_eq!(w.dialog().unwrap(), "Save the scene as");
    w.retype("fresh.ron");
    w.key(Key::Enter);
    assert!(folder.0.join("fresh.ron").is_file() || w.editor().status().1);
    let fresh = w.editor().document().unwrap().path().unwrap().to_path_buf();
    assert!(rge::PackedScene::load(&fresh).is_ok());
    std::fs::remove_file(fresh).unwrap();
}

#[test]
fn notices_a_file_that_others_change() {
    let folder = Folder::new("changed");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("changed", Some(&path));
    let at = w.row(&[1]);
    w.click(at);
    let other = SCENE.replace("radius: 40", "radius: 41");
    std::fs::write(&path, &other).unwrap();
    w.frames(200);
    assert_eq!(w.text(), other);
    assert_eq!(w.selected(), ["Ball"]);

    w.key(Key::Delete);
    std::fs::write(&path, SCENE).unwrap();
    w.frames(200);
    assert_eq!(w.dialog().unwrap(), "The file has changed");
    w.key(Key::Escape);
    // It is asked again before the other changes are lost.
    w.save();
    if w.dialog().is_some() {
        assert_eq!(read(&path), SCENE);
        w.key(Key::Enter);
    }
    assert_eq!(read(&path), w.text());
    assert!(!read(&path).contains("Ball"));
}

#[test]
fn unsaved_work_is_offered_after_a_crash() {
    let folder = Folder::new("crash");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("crash", Some(&path));
    let at = w.row(&[1]);
    w.click(at);
    w.key(Key::Delete);
    w.frames(70);
    let text = w.text();

    // Another editor: the first one never came to its end.
    w.tree = SceneTree::new();
    w.tree.set_viewport_size(vec2(1440.0, 900.0));
    w.start(None);
    assert_eq!(w.dialog().unwrap(), "Unsaved work was found");
    w.key(Key::Enter);
    assert_eq!(w.dialog(), None);
    assert_eq!(w.text(), text);
    assert!(w.modified());
    assert_eq!(read(&path), SCENE);

    // Also a second time.
    w.tree = SceneTree::new();
    w.tree.set_viewport_size(vec2(1440.0, 900.0));
    w.start(None);
    assert_eq!(w.dialog().unwrap(), "Unsaved work was found");
    w.key(Key::Enter);
    w.save();
    assert_eq!(read(&path), text);
    w.tree = SceneTree::new();
    w.start(None);
    assert_eq!(w.dialog(), None, "it was saved");
}

#[test]
fn fits_many_windows() {
    let folder = Folder::new("sizes");
    let path = folder.file("main.ron", SCENE);
    for (i, (size, scale)) in [
        (vec2(640.0, 400.0), 1.0),
        (vec2(640.0, 480.0), 1.0),
        (vec2(1000.0, 640.0), 1.0),
        (vec2(1440.0, 900.0), 2.0),
        (vec2(2560.0, 1300.0), 1.5),
        (vec2(200.0, 100.0), 1.0),
        (vec2(1.0, 1.0), 1.0),
    ]
    .into_iter()
    .enumerate()
    {
        let mut w = Window::with_size(&format!("size{i}"), Some(&path), size);
        w.tree.set_window_size(size * scale, scale);
        w.frames(3);
        if size.x < 600.0 {
            continue;
        }
        let r = *w.editor().rects();
        assert!(r.view.size.x >= 200.0, "{size}: {:?}", r.view);
        assert!((r.inspector.end().x - size.x).abs() < 1.0);
        let from = w.on_canvas(600.0, 300.0);
        assert!(r.view.has_point(from), "{size}: {from}");
        w.click(from);
        assert_eq!(w.selected(), ["Ball"], "{size}");
        let to = w.on_canvas(700.0, 300.0);
        w.drag(from, to);
        let x = rge_editor::literal::to_vec2(&w.raw(&[1], "position").unwrap());
        assert!((x.unwrap().x - 700.0).abs() < 3.0, "{size}: {x:?}");
        for name in ["Run", "Save", "Delete"] {
            let id = w.tree.get_node(&format!("Editor/{name}")).unwrap();
            let at = w.center(id);
            assert!(at.x > 0.0 && at.x < size.x, "{size}: {name}");
        }
        // Dialogs fit too.
        w.button("Setup");
        for button in [0, 1] {
            let id = w.editor().dialog().unwrap().button(button).unwrap();
            let end = w.tree.global_transform(id).translation + vec2(80.0, 30.0);
            assert!(end.cmple(size).all(), "{size}: {end}");
        }
        w.key(Key::Escape);
        w.button("Add");
        let dialog = w.editor().dialog().unwrap();
        let ok = dialog.button(0).unwrap();
        let at = w.center(ok);
        assert!(
            at.cmpgt(Vec2::ZERO).all() && at.cmplt(size).all(),
            "{size}: {at}"
        );
    }
}

#[test]
fn the_scene_does_not_act_in_the_editor() {
    let folder = Folder::new("acts");
    let path = folder.file(
        "main.ron",
        r##"(name: "Main", type: "Node2D", children: [
            (name: "Camera", type: "Camera2D", position: (5000, 5000), zoom: (4, 4)),
            (name: "Night", type: "CanvasModulate", color: "#000000"),
            (name: "Wait", type: "Timer", wait_time: 0.01, autostart: true),
            (name: "Hud", type: "CanvasLayer", layer: 100, children: [
                (name: "Full", type: "ColorRect", size: (5000, 5000)),
                (name: "Name", type: "LineEdit", size: (1280, 720), text: "abc"),
            ]),
        ])"##,
    );
    let mut w = Window::open("acts", Some(&path));
    let before = w.text();
    w.frames(30);
    let at = w.editor().rects().view.center();
    w.click(at);
    assert_eq!(w.selected(), ["Name"], "selected, not typed in");
    assert!(!w.tree.is_editing_text());
    w.type_text("xyz");
    assert_eq!(w.text(), before);
    // The editor's own things are where they were, and lit.
    let list = w.tree.draw_list();
    assert_eq!(list.viewport, vec2(1440.0, 900.0));
    assert_eq!(list.camera_center, vec2(720.0, 450.0));
    assert_eq!(list.camera_zoom, Vec2::ONE);
    assert!(list.lighting.is_none());
}

#[test]
fn leaving_asks_about_what_cannot_be_used() {
    let folder = Folder::new("typed");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("typed", Some(&path));
    let at = w.row(&[3]);
    w.click(at);
    let at = w.field("meta", 0);
    w.click(at);
    w.retype("{\"hp\": 5, \"names\": [\"a\"}");
    w.tree.request_close();
    w.frames(2);
    assert!(!w.tree.is_quit_requested());
    assert_eq!(w.dialog().unwrap(), "Go on without what was typed?");
    // Typing goes on where it was.
    w.key(Key::Enter);
    assert_eq!(w.dialog(), None);
    assert!(w.tree.is_editing_text());
    // It also waits while other nodes are looked at.
    let at = w.row(&[1]);
    w.click(at);
    assert!(w.editor().status().1, "it says why it was not used");
    assert_eq!(w.selected(), ["Ball"]);
    w.ctrl(Key::N, shortcut('n'));
    assert_eq!(w.dialog().unwrap(), "Go on without what was typed?");
    w.key(Key::Escape);
    assert_eq!((w.dialog(), w.selected()), (None, vec!["Player".into()]));
    let id = w.editor().inspector().field("meta").unwrap()[0];
    let text = w.tree.text_edit_text(id).unwrap();
    assert_eq!(text, "{\"hp\": 5, \"names\": [\"a\"}");
    w.retype("{\"hp\": 7}");
    w.key(Key::Enter);
    assert_eq!(w.raw(&[3], "meta").unwrap(), "{\"hp\": 7}");

    // Going on without it asks about the other changes next.
    let at = w.field("collision_mask", 0);
    w.click(at);
    w.retype("many");
    w.tree.request_close();
    w.frames(2);
    w.answer(1);
    assert_eq!(w.dialog().unwrap(), "Save the changes?");
    w.answer(1);
    assert!(w.tree.is_quit_requested());
    assert_eq!(read(&path), SCENE);
}

#[test]
fn a_name_that_is_typed_is_taken_over() {
    let folder = Folder::new("names");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("names", Some(&path));
    let at = w.row(&[0]);
    w.click(at);
    w.key(Key::F2);
    w.retype("Crate");
    w.save();
    assert!(read(&path).contains("name: \"Crate\""));
    w.key(Key::F2);
    w.retype("Chest");
    w.tree.request_close();
    w.frames(2);
    assert_eq!(w.dialog().unwrap(), "Save the changes?");
    assert_eq!(w.raw(&[0], "name").unwrap(), "\"Chest\"");
    w.key(Key::Escape);

    // One that is no name.
    w.save();
    w.key(Key::F2);
    w.retype("a/b");
    w.tree.request_close();
    w.frames(2);
    assert_eq!(w.dialog().unwrap(), "Go on without what was typed?");
    w.key(Key::Enter);
    let tree = w.editor().panel().control();
    let typed = |w: &Window| Some(w.tree.tree_view(tree)?.editor()?.text().to_owned());
    assert_eq!(typed(&w).as_deref(), Some("a/b"));
    // Escape shows the name that it has.
    w.key(Key::Escape);
    let view = w.tree.tree_view(tree).unwrap();
    let item = view.selected().unwrap();
    assert_eq!(view.text(item, 0), "Chest");
    w.tree.request_close();
    w.frames(2);
    assert!(w.tree.is_quit_requested());
}

#[test]
fn a_drag_ends_before_something_else_happens() {
    let folder = Folder::new("drag_ends");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("drag_ends", Some(&path));
    let (from, to) = (w.on_canvas(250.0, 250.0), w.on_canvas(350.0, 250.0));
    w.press(from, to);
    w.save();
    assert!(read(&path).contains("position: (300, 200)"));
    // The button that is still down does nothing more.
    w.move_to(from);
    w.release();
    assert!(!w.modified());
}

#[test]
fn a_reload_does_not_take_what_is_typed() {
    let folder = Folder::new("reload_typed");
    let path = folder.file("main.ron", SCENE);
    for (typed, value) in [("77", "77"), ("7x", "40")] {
        std::fs::write(&path, SCENE).unwrap();
        let mut w = Window::open("reload_typed", Some(&path));
        let at = w.row(&[1]);
        w.click(at);
        let at = w.field("radius", 0);
        w.click(at);
        w.retype(typed);
        std::fs::write(&path, SCENE.replace("(200, 200)", "(1, 1)")).unwrap();
        w.frames(200);
        assert_eq!(w.dialog().unwrap(), "The file has changed", "{typed}");
        assert_eq!(w.raw(&[1], "radius").unwrap(), value);
        let id = w.editor().inspector().field("radius").unwrap()[0];
        assert_eq!(w.tree.line_edit_text(id), Some(typed));
    }
}

#[test]
fn a_deleted_file_is_unsaved_work() {
    let folder = Folder::new("deleted");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("deleted", Some(&path));
    std::fs::remove_file(&path).unwrap();
    w.frames(200);
    assert!(w.editor().status().1);
    assert_eq!(
        w.tree.take_window_title().unwrap(),
        "main.ron * - RGE Editor"
    );
    w.tree.request_close();
    w.frames(2);
    assert_eq!(w.dialog().unwrap(), "Save the changes?");
    w.answer(0);
    assert!(w.tree.is_quit_requested());
    assert_eq!(read(&path), SCENE);
}

#[test]
fn clicking_into_a_text_changes_nothing() {
    let folder = Folder::new("breaks");
    let text = r#"(name: "Main", type: "Label", text: "one\r\ntwo\nthree")"#;
    let path = folder.file("main.ron", text);
    let mut w = Window::open("breaks", Some(&path));
    let at = w.row(&[]);
    w.click(at);
    let at = w.field("text", 0);
    w.click(at);
    w.click(vec2(700.0, 880.0));
    assert_eq!(w.text(), text);
    assert!(!w.modified());
    // The line breaks stay what they are when something is added.
    let at = w.row(&[]);
    w.click(at);
    let at = w.field("text", 0);
    w.click(at);
    w.retype("1");
    w.key(Key::Enter);
    w.type_text("2");
    w.save();
    assert_eq!(w.raw(&[], "text").unwrap(), r#""1\r\n2""#);
}

#[test]
fn enter_applies_values_of_one_line() {
    let folder = Folder::new("enter");
    let path = folder.file("main.ron", SCENE);
    let mut w = Window::open("enter", Some(&path));
    let at = w.row(&[0]);
    w.click(at);
    let at = w.field("groups", 0);
    w.click(at);
    w.retype("[\"a\"]");
    w.key(Key::Enter);
    assert_eq!(w.raw(&[0], "groups").unwrap(), "[\"a\"]");
    assert!(!w.tree.is_editing_text());

    // Something that cannot be used stays, on its line.
    let at = w.field("groups", 0);
    w.click(at);
    w.retype("[3]");
    w.key(Key::Enter);
    let id = w.editor().inspector().field("groups").unwrap()[0];
    assert_eq!(w.tree.text_edit_text(id).unwrap(), "[3]");
    assert!(w.editor().inspector().field_error("groups").is_some());
    assert!(w.editor().status().1);
    // The message goes away together with it.
    w.key(Key::Escape);
    assert_eq!(w.editor().status(), ("", false));

    // A list that goes on gets a line, and the field room for it.
    let at = w.field("groups", 0);
    w.click(at);
    let height = |w: &mut Window| w.tree.item_rect(id).unwrap().size.y;
    let one = height(&mut w);
    w.retype("[");
    w.key(Key::Enter);
    assert_eq!(w.tree.text_edit_text(id).unwrap().lines().count(), 1);
    assert!(height(&mut w) > one + 10.0);
    assert_eq!(w.tree.text_edit(id).unwrap().scroll_vertical(), 0.0);
    w.type_text("\"b\", \"c\"]");
    w.save();
    assert!(w.raw(&[0], "groups").unwrap().contains("\"c\""));
}

#[test]
fn scenes_do_not_go_into_each_other() {
    let folder = Folder::new("inside");
    std::fs::create_dir(folder.0.join("sub")).unwrap();
    let path = folder.file("main.ron", "(name: \"Main\")");
    folder.file(
        "sub/outer.ron",
        "(children: [(name: \"In\", instance: \"../main.ron\")])",
    );
    let mut w = Window::open("inside", Some(&path));
    w.button("Add");
    w.answer(1);
    assert_eq!(w.dialog().unwrap(), "Add a scene or 3D model as a node");
    w.type_text("sub/outer.ron");
    w.key(Key::Enter);
    assert_eq!(w.dialog(), None);
    assert_eq!(w.text(), "(name: \"Main\")");
    assert!(w.editor().status().1);
}

#[test]
fn nodes_find_their_files_in_another_folder() {
    let folder = Folder::new("paste_files");
    std::fs::create_dir(folder.0.join("sub")).unwrap();
    folder.file("coin.ron", "(name: \"Coin\")");
    let first = "(name: \"A\", children: [(name: \"C\", instance: \"coin.ron\")])";
    let first = folder.file("a.ron", first);
    folder.file("sub/b.ron", "(name: \"B\")");
    let mut w = Window::open("paste_files", Some(&first));
    let at = w.row(&[0]);
    w.click(at);
    w.ctrl(Key::C, TextEvent::Copy);
    let text = w.tree.clipboard_get().to_owned();
    w.ctrl(Key::O, shortcut('o'));
    w.type_text("sub/b.ron");
    w.key(Key::Enter);
    assert_eq!(w.text(), "(name: \"B\")");
    w.ctrl(Key::V, TextEvent::Paste(text));
    assert_eq!(w.raw(&[0], "instance").unwrap(), "\"../coin.ron\"");
    assert_eq!(w.editor().stage().problems(), []);
}

#[test]
fn the_click_that_opens_a_file_is_over() {
    let folder = Folder::new("recent");
    let text = r#"(name: "Main", type: "Node2D", children: [
        (name: "All", type: "ColorRect", position: (-5000, -5000), size: (10000, 10000)),
    ])"#;
    let path = folder.file("main.ron", text);
    let mut w = Window::open("recent", Some(&path));
    // The next editor has no scene, but this one in its list.
    w.tree = SceneTree::new();
    w.tree.set_viewport_size(vec2(1440.0, 900.0));
    w.start(None);
    let list = w.tree.get_node("Editor/Recent").unwrap();
    let at = w.tree.global_transform(list).translation + vec2(60.0, 15.0);
    w.press(at, at + vec2(80.0, 30.0));
    w.release();
    assert_eq!(w.text(), text);
    assert!(w.selected().is_empty());
}

#[test]
fn a_group_is_framed_with_what_is_in_it() {
    let folder = Folder::new("frame");
    let text = r#"(name: "Main", type: "Node2D", children: [
        (name: "Group", type: "Node2D", children: [
            (name: "Left", type: "ColorRect", position: (-900, 0), size: (100, 100)),
            (name: "Right", type: "ColorRect", position: (900, 300), size: (100, 100)),
            (name: "Off", type: "ColorRect", position: (90000, 0), size: (9, 9), visible: false),
        ]),
    ])"#;
    let path = folder.file("main.ron", text);
    let mut w = Window::open("frame", Some(&path));
    let at = w.row(&[0]);
    w.click(at);
    w.tree.input.press(Key::F);
    w.tree.input.type_text("f");
    w.frames(1);
    w.tree.input.release(Key::F);
    w.frames(1);
    let view = w.editor().rects().view;
    for (x, y) in [(-900.0, 0.0), (1000.0, 400.0)] {
        let at = w.on_canvas(x, y);
        assert!(view.has_point(at), "{at}");
    }
    assert!(w.editor().canvas().view.zoom > 0.3);
}

#[test]
fn deep_names_can_be_read() {
    let folder = Folder::new("deep");
    let mut text = "(name: \"Main\"".to_owned();
    for i in 1..=30 {
        text += &format!(", children: [(name: \"Node number {i}\"");
    }
    text += &")]".repeat(30);
    text += ")";
    let path = folder.file("main.ron", &text);
    let mut w = Window::open("deep", Some(&path));
    let tree = w.editor().panel().control();
    assert!(w.tree.tree_view(tree).unwrap().shows_bars().0);
    // The deepest one is hidden, and a click in the view finds it.
    let deepest = w.on_canvas(0.0, 0.0);
    w.click(deepest);
    w.frames(3);
    let (id, scroll) = (
        w.selected(),
        w.tree.tree_view(tree).unwrap().scroll_offset(),
    );
    assert_eq!(id, ["Node number 30"]);
    let r = w.editor().rects().tree;
    let name = 30.0 * 16.0 - scroll.x;
    assert!(name >= 0.0 && name + 130.0 <= r.size.x, "{name}");
    // Its name can be edited there.
    let at = w.row(&[0; 30]);
    w.move_to(at);
    w.key(Key::F2);
    w.frames(2);
    let view = w.tree.tree_view(tree).unwrap();
    assert!(view.editor().is_some());
    let name = 30.0 * 16.0 - view.scroll_offset().x;
    assert!(name >= 0.0 && name + 100.0 <= r.size.x, "{name}");
    w.key(Key::Escape);

    // A name without room is shown at the bottom.
    let text = r#"(name: "Main", children: [(name: "A name that is much longer than this panel is wide"),
        (name: "Short")])"#;
    let path = folder.file("long.ron", text);
    let mut w = Window::open("long", Some(&path));
    w.frames(300);
    let at = w.row(&[0]);
    w.move_to(at);
    w.frames(2);
    let status = w.tree.get_node("Editor/Status").unwrap();
    let shown = |w: &Window| match &w.tree.node(status).unwrap().kind {
        rge::NodeKind::Label { text, .. } => text.clone(),
        _ => String::new(),
    };
    assert_eq!(
        shown(&w),
        "A name that is much longer than this panel is wide"
    );
    let at = w.row(&[1]);
    w.move_to(at);
    w.frames(2);
    assert_ne!(shown(&w), "Short");
    let tree = w.editor().panel().control();
    assert!(!w.tree.tree_view(tree).unwrap().shows_bars().0);
}

#[test]
fn problems_say_why() {
    let folder = Folder::new("problems");
    let text = r#"(name: "Main", type: "Node2D", children: [
        (name: "Lost", type: "Sprite2D", texture: "nothere.png"),
        (name: "Pin", type: "PinJoint2D", node_a: "../Nobody"),
    ])"#;
    let path = folder.file("main.ron", text);
    let mut w = Window::open("problems", Some(&path));
    w.button("Problems");
    let list = w.editor().dialog().unwrap().list().unwrap();
    let lines: Vec<String> = {
        let items = &w.tree.item_list(list).unwrap().items;
        items.iter().map(|i| i.text.clone()).collect()
    };
    assert!(lines[0].starts_with("Lost: nothere.png: "), "{lines:?}");
    // All of it is below the list, also the folder.
    let all = path.with_file_name("nothere.png").display().to_string();
    let message = |w: &mut Window| w.editor().dialog().unwrap().message().to_owned();
    assert!(message(&mut w).starts_with(&all));
    let second = w.tree.global_transform(list).translation + vec2(60.0, 40.0);
    w.click(second);
    assert!(message(&mut w).contains("../Nobody"));
    w.key(Key::Enter);
    assert_eq!(w.selected(), ["Pin"]);
}

#[test]
fn what_the_gpu_refuses_is_a_problem() {
    let folder = Folder::new("gpu");
    let path = folder.file("main.ron", "(children: [(name: \"A\"), (name: \"B\")])");
    let mut w = Window::open("gpu", Some(&path));
    w.button("Problems");
    assert_eq!(w.dialog(), None);
    let error = "waves.wgsl cannot be used:\nno such binding".to_owned();
    w.tree.add_render_errors(vec![error.clone(), error.clone()]);
    w.frames(2);
    assert_eq!(w.editor().status(), (&*error, true));
    w.button("Problems");
    assert_eq!(w.editor().dialog().unwrap().message(), error);
    w.key(Key::Escape);
    // It is told again only if it is still true for the next picture.
    let at = w.row(&[1]);
    w.click(at);
    w.key(Key::Delete);
    w.button("Problems");
    assert_eq!(w.dialog(), None);
}

#[cfg(unix)]
#[test]
fn output_can_be_read_while_it_comes() {
    let folder = Folder::new("output");
    let path = folder.file("main.ron", "(name: \"Main\")");
    let mut w = Window::open("output", Some(&path));
    // Slowly from here on: more lines than are kept come after that.
    let command = "sh -c \"i=0; while :; do i=$((i+1)); echo line $i; \
                   [ $i -gt 1900 ] && sleep 0.002; done\"";
    w.button("Setup");
    w.retype(command);
    w.key(Key::Enter);
    w.key(Key::F5);
    assert!(w.editor().is_running(), "{:?}", w.editor().status());
    let output = w.tree.get_node("Editor/Output").unwrap();
    let from = std::time::Instant::now();
    let until = |w: &mut Window, number: usize| loop {
        let last = w.editor().output().last().map(str::to_owned);
        let last = last.and_then(|l| l.strip_prefix("line ")?.parse().ok());
        if last.is_some_and(|n: usize| n >= number) {
            break;
        }
        assert!(from.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(2));
        w.frames(1);
    };
    until(&mut w, 1950);
    // Scrolls to the last lines, as drawing does.
    w.tree.text_edit_position(output, 0, 0);
    let edit = |w: &Window| w.tree.text_edit(output).unwrap().clone();
    let e = edit(&w);
    let row = e.scroll_vertical() as usize;
    assert!(
        row + e.visible_line_count() >= e.line_count() - 1,
        "it follows"
    );
    // Reading further up: the lines stay, also when others before them go.
    let e = w.tree.text_edit_mut(output).unwrap();
    e.set_scroll_vertical(1000.0);
    w.frames(1);
    let top = |w: &Window| {
        let e = edit(w);
        e.get_line(e.first_visible_line())
    };
    let read = top(&w);
    until(&mut w, 2100);
    assert_eq!(edit(&w).line_count(), rge_editor::run::MAX_LINES);
    assert_eq!(top(&w), read);
    // So does a selection at the end.
    let e = w.tree.text_edit_mut(output).unwrap();
    let last = e.line_count() - 1;
    e.select(last - 1, 0, last, 0);
    let selected = e.selected_text();
    assert!(selected.starts_with("line "));
    e.adjust_viewport_to_caret();
    w.frames(1);
    until(&mut w, 2200);
    assert_eq!(edit(&w).selected_text(), selected);
    // What is shown is what there is.
    w.key(Key::F8);
    while w.editor().is_running() {
        w.frames(1);
    }
    w.frames(2);
    let all: Vec<String> = w.editor().output().map(str::to_owned).collect();
    assert_eq!(w.tree.text_edit_text(output).unwrap(), all.join("\n"));
    // Another run starts again.
    w.key(Key::F5);
    w.frames(3);
    let text = w.tree.text_edit_text(output).unwrap();
    assert!(text.starts_with("> sh -c"), "{text}");
    w.key(Key::F8);
}

#[test]
fn numbers_of_3d_nodes_are_edited_at_the_right() {
    let folder = Folder::new("three");
    let scenes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rge_core/tests/scenes");
    let text = read(&scenes.join("mixed_3d.ron"));
    let path = folder.file("mixed_3d.ron", &text);
    folder.file("crate_3d.ron", &read(&scenes.join("crate_3d.ron")));
    folder.file("flat.ron", "(name: \"Flat\", type: \"Sprite2D\")");
    let mut w = Window::open("three", Some(&path));
    let entry = |w: &mut Window, path: &[usize], key: &str| {
        let document = w.editor().document().unwrap();
        let node = document.scene().at(path).unwrap();
        node.entry("properties", key).map(str::to_owned)
    };

    // Every property has a row, and what is 2D has none.
    let at = w.row(&[0]);
    w.click(at);
    assert_eq!(w.selected(), ["Player"]);
    let inspector = w.editor().inspector();
    let parts = |name: &str| inspector.field(name).map(<[NodeId]>::len);
    assert_eq!(parts("properties/position"), Some(3));
    assert_eq!(parts("properties/quaternion"), Some(4));
    assert_eq!(parts("visible"), Some(1));
    for name in [
        "position",
        "scale",
        "properties",
        "properties/fov",
        "format",
    ] {
        assert_eq!(parts(name), None, "{name}");
    }

    let at = w.field("properties/position", 2);
    w.click(at);
    w.retype("-7,5");
    w.key(Key::Enter);
    assert_eq!(entry(&mut w, &[0], "position").unwrap(), "(0, 1, -7.5)");
    w.undo();
    assert_eq!(w.text(), text);

    // What cannot be used stays in its field.
    let at = w.field("properties/scale", 0);
    w.click(at);
    w.retype("big");
    w.key(Key::Enter);
    let error = w.editor().inspector().field_error("properties/scale");
    assert_eq!(error, Some("\"big\" is not a number"));
    assert_eq!(w.text(), text);
    w.key(Key::Escape);

    // A camera: a list, a check box and the button that resets.
    let at = w.row(&[0, 0]);
    w.click(at);
    assert_eq!(w.selected(), ["Eyes"]);
    let at = w.field("properties/current", 0);
    w.click(at);
    assert_eq!(
        entry(&mut w, &[0, 0], "current"),
        None,
        "that is the default"
    );
    let reset = w.editor().inspector().reset_button("properties/fov");
    let at = w.center(reset.unwrap());
    w.click(at);
    assert_eq!(entry(&mut w, &[0, 0], "fov"), None);
    assert_eq!(entry(&mut w, &[0, 0], "near").unwrap(), "0.1");

    // An instance has the properties of its root.
    let at = w.row(&[2]);
    w.click(at);
    assert_eq!(w.selected(), ["Crate"]);
    let inspector = w.editor().inspector();
    assert!(inspector.field("properties/scale").is_some());
    assert!(inspector.field("properties/fov").is_none());
    assert!(inspector.field("position").is_none());
    let at = w.field("properties/position", 0);
    w.click(at);
    w.retype("8");
    w.key(Key::Enter);
    assert_eq!(entry(&mut w, &[2], "position").unwrap(), "(8, 0, 0)");
    // What is not typed is as its file says.
    let scale = w.editor().inspector().field("properties/scale").unwrap()[1];
    assert_eq!(w.tree.line_edit_text(scale), Some("0.5"));
    let at = w.field("properties/scale", 0);
    w.click(at);
    w.retype("4");
    w.key(Key::Enter);
    assert_eq!(entry(&mut w, &[2], "scale").unwrap(), "(4, 0.5, 0.5)");

    w.save();
    let saved = read(&path);
    assert_eq!(saved, w.text());
    assert!(saved.contains("// where it starts") && !w.modified());
}

const ROOM: &str = r##"(
    format: 3,
    name: "Room",
    type: "Node3D",
    resources: {
        "wood": {"type": "StandardMaterial3D", "albedo_color": "#aa7744"},
        "crate": {"type": "BoxMesh", "material": "#wood"}, // of oak
    },
    children: [
        (name: "A", type: "MeshInstance3D"),
        (name: "B", type: "MeshInstance3D", properties: {"mesh": "#crate"}),
        (name: "Lamp", instance: "lamp.ron"),
        (name: "Gone", type: "MeshInstance3D", properties: {"mesh": "#gone"}),
    ],
)
"##;

impl Window {
    /// Picks something from the list of a mesh or material.
    fn choose(&mut self, name: &str, choice: &str) {
        let id = self.editor().inspector().field(name).expect("a row")[0];
        let options = self.tree.option_button(id).expect("a list");
        let index = options.items.iter().position(|o| o == choice);
        let index = index.unwrap_or_else(|| panic!("no {choice}: {:?}", options.items));
        let height = options.size.y;
        let at = self.center(id);
        self.click(at);
        self.click(at + vec2(0.0, height * (index as f32 + 1.0) + 2.0));
    }

    /// What such a list shows.
    fn chosen(&mut self, name: &str) -> String {
        let id = self.editor().inspector().field(name).expect("a row")[0];
        let options = self.tree.option_button(id).expect("a list");
        options.items[options.selected() as usize].clone()
    }

    fn select_row(&mut self, path: &[usize]) {
        let at = self.row(path);
        self.click(at);
    }

    fn enter(&mut self, name: &str, part: usize, text: &str) {
        let at = self.field(name, part);
        self.click(at);
        self.retype(text);
        self.key(Key::Enter);
    }

    fn has_row(&mut self, name: &str) -> bool {
        self.editor().inspector().field(name).is_some()
    }

    fn entry(&mut self, path: &[usize], key: &str) -> Option<String> {
        let document = self.editor().document().unwrap();
        let node = document.scene().at(path).unwrap();
        node.entry("properties", key).map(str::to_owned)
    }
}

#[test]
fn meshes_and_materials_are_chosen_and_edited() {
    let folder = Folder::new("room");
    let path = folder.file("room.ron", ROOM);
    let mut w = Window::with_size("room", Some(&path), vec2(1440.0, 1800.0));
    w.select_row(&[0]);
    assert_eq!(w.chosen("properties/mesh"), "(none)");
    assert!(!w.has_row("properties/mesh/size") && !w.has_row("resources/crate/size"));
    let mut size = "";
    for (choice, inside) in [
        ("BoxMesh", "size"),
        ("PlaneMesh", "orientation"),
        ("SphereMesh", "is_hemisphere"),
        ("CylinderMesh", "cap_top"),
        ("CapsuleMesh", "height"),
    ] {
        w.choose("properties/mesh", choice);
        let new = format!("{{\"type\": \"{choice}\"{size}}}");
        assert_eq!(w.entry(&[0], "mesh").as_deref(), Some(&*new));
        assert_eq!(w.chosen("properties/mesh"), choice);
        assert!(w.has_row(&format!("properties/mesh/{inside}")));
        if choice == "BoxMesh" {
            // A plane has another size.
            w.enter("properties/mesh/size", 0, "2");
        }
        if choice == "SphereMesh" {
            w.enter("properties/mesh/radius", 0, "2");
            w.enter("properties/mesh/height", 0, "7");
            // A cylinder has no radius.
            size = ", \"height\": 7";
        }
    }

    // A material inside of the mesh, and a color inside of that.
    w.choose("properties/mesh/material", "StandardMaterial3D");
    w.enter("properties/mesh/material/albedo_color", 0, "#123456");
    let mesh = "{\"type\": \"CapsuleMesh\", \"height\": 7, \"material\": \
                {\"type\": \"StandardMaterial3D\", \"albedo_color\": \"#123456\"}}";
    assert_eq!(w.entry(&[0], "mesh").as_deref(), Some(mesh));
    let name = "properties/mesh/material/albedo_color";
    w.enter(name, 0, "blue");
    assert!(w.editor().inspector().field_error(name).is_some());
    assert_eq!(w.entry(&[0], "mesh").as_deref(), Some(mesh));
    w.key(Key::Escape);
    let reset = w.editor().inspector().reset_button(name).unwrap();
    let at = w.center(reset);
    w.click(at);
    let mesh = mesh.replace(", \"albedo_color\": \"#123456\"", "");
    assert_eq!(w.entry(&[0], "mesh"), Some(mesh));

    // A shared one: the rows are those of the root, and each is there once.
    w.choose("properties/mesh", "#crate");
    assert_eq!(w.entry(&[0], "mesh").as_deref(), Some("\"#crate\""));
    assert!(!w.has_row("properties/mesh/size"));
    w.enter("resources/crate/size", 1, "5");
    w.select_row(&[1]);
    w.enter("resources/wood/albedo_color", 0, "#000000");
    w.enter("resources/crate/size", 0, "3");
    let resources = w.raw(&[], "resources").unwrap();
    let new = "{\"type\": \"BoxMesh\", \"material\": \"#wood\", \"size\": (3, 5, 1)}, // of oak";
    assert!(resources.contains(new), "{resources}");
    assert!(resources.contains("\"albedo_color\": \"#000000\""));
    assert_eq!(w.raw(&[1], "resources"), None);
    // A picture is chosen in a dialog, also for those of the root.
    folder.file("oak.png", "");
    // The button is at the right of the text.
    let id = w
        .editor()
        .inspector()
        .field("resources/wood/albedo_texture");
    let id = id.expect("a row")[0];
    let width = w.tree.item_rect(id).unwrap().size.x;
    let at = w.center(id) + vec2(width * 0.5 + 18.0, 0.0);
    w.click(at);
    assert_eq!(w.dialog().unwrap(), "Choose a file");
    w.type_text("oak.png");
    w.key(Key::Enter);
    assert_eq!(w.dialog(), None);
    let resources = w.raw(&[], "resources").unwrap();
    let new = "\"#000000\", \"albedo_texture\": \"oak.png\"}";
    assert!(resources.contains(new), "{resources}");
    w.choose("properties/mesh", "(none)");
    assert_eq!(w.raw(&[1], "properties"), None);
    w.undo();
    // One that is not there is a text, so that it can be seen and changed.
    w.select_row(&[3]);
    let id = w.editor().inspector().field("properties/mesh").unwrap()[0];
    assert!(w.tree.option_button(id).is_none());
    assert_eq!(w.tree.text_edit_text(id).as_deref(), Some("\"#gone\""));
    // The root has all of them as a text.
    w.select_row(&[]);
    assert!(w.has_row("resources"));

    while w.modified() {
        w.undo();
    }
    assert_eq!(w.text(), ROOM);
    // Only what was chosen last is new in the file.
    w.select_row(&[1]);
    w.choose("properties/material_override", "#wood");
    w.save();
    let crate_ = "\"mesh\": \"#crate\"";
    let expected = ROOM.replace(
        crate_,
        &format!("{crate_}, \"material_override\": \"#wood\""),
    );
    assert_eq!(read(&path), expected);
}

/// The names and paths in the file of an instance mean nothing beside it.
#[test]
fn an_instance_shows_the_type_of_its_mesh() {
    let folder = Folder::new("lamp");
    let path = folder.file("room.ron", ROOM);
    let lamp = "(format: 3, name: \"Lamp\", type: \"MeshInstance3D\", \
                resources: {\"shade\": {\"type\": \"SphereMesh\", \"radius\": 2}}, \
                properties: {\"mesh\": \"#shade\"})";
    let lamp_path = folder.file("lamp.ron", lamp);
    let mut w = Window::with_size("lamp", Some(&path), vec2(1440.0, 1800.0));
    w.select_row(&[2]);
    assert_eq!(w.chosen("properties/mesh"), "(SphereMesh)");
    assert_eq!(w.chosen("properties/material_override"), "(none)");
    assert!(!w.has_row("properties/mesh/radius") && !w.has_row("resources/shade/radius"));
    w.choose("properties/mesh", "BoxMesh");
    assert_eq!(w.entry(&[2], "mesh").unwrap(), "{\"type\": \"BoxMesh\"}");
    w.enter("properties/mesh/size", 2, "4");
    let size = "{\"type\": \"BoxMesh\", \"size\": (1, 1, 4)}";
    assert_eq!(w.entry(&[2], "mesh").unwrap(), size);
    w.choose("properties/mesh", "#crate");
    assert!(w.has_row("resources/crate/size"));
    w.choose("properties/mesh", "(SphereMesh)");
    assert_eq!(w.raw(&[2], "properties"), None);
    w.save();
    assert_eq!(read(&path), ROOM);
    assert_eq!(read(&lamp_path), lamp);
}

/// The line with the shared ones goes through the clipboard.
#[test]
fn shared_ones_go_through_the_clipboard() {
    let folder = Folder::new("shared");
    let path = folder.file("room.ron", ROOM);
    let mut w = Window::open("shared", Some(&path));
    w.select_row(&[1]);
    w.ctrl(Key::C, TextEvent::Copy);
    let text = w.tree.clipboard_get().to_owned();
    assert!(text.contains("\n// With resources ") || text.starts_with("// With resources "));
    let other = folder.file("other.ron", "(name: \"Other\", type: \"Node3D\")");
    let mut w = Window::open("shared2", Some(&other));
    w.select_row(&[]);
    w.ctrl(Key::V, TextEvent::Paste(text));
    assert_eq!(w.entry(&[0], "mesh").unwrap(), "\"#crate\"");
    assert!(!w.text().contains("With resources"));
    let resources = w.raw(&[], "resources").unwrap();
    assert!(resources.contains("#aa7744") && resources.contains("\"crate\""));
    w.undo();
    assert_eq!(w.text(), "(name: \"Other\", type: \"Node3D\")");
}

#[test]
fn inspector_edits_picks_and_reports_missing_normal_maps() {
    let folder = Folder::new("normal_ui");
    let png = rge::rge_core::Image {
        width: 1,
        height: 1,
        rgba: vec![128, 128, 255, 255],
    };
    png.save_png(folder.0.join("wood.png")).unwrap();
    png.save_png(folder.0.join("bump.png")).unwrap();
    let start = r##"(
    format: 3,
    name: "Room",
    type: "Node3D",
    resources: {
        "wood": {"type": "StandardMaterial3D", "albedo_texture": "wood.png"},
        "crate": {"type": "BoxMesh", "material": "#wood"},
    },
    children: [
        (name: "Box", type: "MeshInstance3D", properties: {"mesh": "#crate"}),
    ],
)
"##;
    let path = folder.file("room.ron", start);
    let mut w = Window::with_size("normal_ui", Some(&path), vec2(1440.0, 2200.0));
    w.select_row(&[0]);
    assert_eq!(w.editor().stage().problems(), []);
    assert!(w.has_row("resources/wood/normal_enabled"));
    assert!(w.has_row("resources/wood/normal_scale"));
    assert!(w.has_row("resources/wood/normal_texture"));

    // Toggle normal_enabled, edit normal_scale, pick normal_texture from file dialog.
    let check = w.field("resources/wood/normal_enabled", 0);
    w.click(check);
    w.enter("resources/wood/normal_scale", 0, "-2.5");
    let id = w
        .editor()
        .inspector()
        .field("resources/wood/normal_texture")
        .expect("normal_texture row")[0];
    let width = w.tree.item_rect(id).unwrap().size.x;
    let browse = w.center(id) + vec2(width * 0.5 + 18.0, 0.0);
    w.click(browse);
    assert_eq!(w.dialog().unwrap(), "Choose a file");
    w.type_text("bump.png");
    w.key(Key::Enter);
    assert_eq!(w.dialog(), None);

    let resources = w.raw(&[], "resources").unwrap();
    assert!(
        resources.contains("\"albedo_texture\": \"wood.png\""),
        "{resources}"
    );
    assert!(
        resources.contains("\"normal_enabled\": true"),
        "{resources}"
    );
    assert!(resources.contains("\"normal_scale\": -2.5"), "{resources}");
    assert!(
        resources.contains("\"normal_texture\": \"bump.png\""),
        "{resources}"
    );
    assert!(w.text().contains("format: 6"), "{}", w.text());
    assert_eq!(w.editor().stage().problems(), []);

    // Undo and redo work across all three edits, restoring format too.
    w.undo();
    assert!(!w.raw(&[], "resources").unwrap().contains("normal_texture"));
    w.undo();
    assert!(!w.raw(&[], "resources").unwrap().contains("normal_scale"));
    w.undo();
    assert!(!w.raw(&[], "resources").unwrap().contains("normal_enabled"));
    assert!(w.text().contains("format: 3"), "{}", w.text());
    for _ in 0..3 {
        w.ctrl(Key::Y, TextEvent::Redo);
    }
    let resources = w.raw(&[], "resources").unwrap();
    assert!(
        resources.contains("\"normal_texture\": \"bump.png\""),
        "{resources}"
    );
    assert!(w.text().contains("format: 6"), "{}", w.text());

    // Saving keeps both paths.
    w.save();
    let saved = read(&path);
    assert!(
        saved.contains("\"albedo_texture\": \"wood.png\""),
        "{saved}"
    );
    assert!(
        saved.contains("\"normal_texture\": \"bump.png\""),
        "{saved}"
    );

    // Removing the normal map file on disk is reported like a removed albedo_texture.
    std::fs::remove_file(folder.0.join("bump.png")).unwrap();
    w.frames(40);
    let problems = w.editor().stage().problems().to_vec();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].1.contains("bump.png"), "{problems:?}");

    // Typing a missing normal_texture path is also reported, and setting both
    // albedo_texture and normal_texture to the same file keeps both on save.
    w.enter("resources/wood/normal_texture", 0, "missing_n.png");
    let problems = w.editor().stage().problems().to_vec();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].1.contains("missing_n.png"), "{problems:?}");

    w.enter("resources/wood/normal_texture", 0, "wood.png");
    assert_eq!(w.editor().stage().problems(), []);
    w.save();
    let saved = read(&path);
    assert!(
        saved.contains("\"albedo_texture\": \"wood.png\""),
        "{saved}"
    );
    assert!(
        saved.contains("\"normal_texture\": \"wood.png\""),
        "{saved}"
    );
}

//! Containers, sliders and keyboard/gamepad focus.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{BoxAlignment, Slider};

type Log = Rc<RefCell<Vec<String>>>;

struct Recorder(Log);

impl Script for Recorder {
    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let who = ctx.name().to_owned();
        let arg = args
            .first()
            .and_then(Variant::as_float)
            .map(|v| format!("({v})"))
            .unwrap_or_default();
        self.0.borrow_mut().push(format!("{who}:{method}{arg}"));
    }
}

fn frame(tree: &mut SceneTree) {
    tree.process_step(1.0 / 60.0);
    tree.input.end_frame();
}

fn pos(tree: &SceneTree, root: NodeId, path: &str) -> Vec2 {
    let id = tree.get_node_from(root, path).unwrap();
    tree.global_transform(id).translation
}

fn tap(tree: &mut SceneTree, action_key: Key) {
    tree.input.press(action_key);
    frame(tree);
    tree.input.release(action_key);
    frame(tree);
}

#[test]
fn vbox_stacks_and_fills_its_width() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let ui = tree.add_child(
        root,
        Node::canvas_layer("Ui", 1).with_child(
            Node::vbox("Box")
                .with_position(vec2(100.0, 50.0))
                .with_min_size(vec2(200.0, 0.0))
                .with_separation(10.0)
                .with_children([
                    Node::button("A", "A", vec2(80.0, 40.0)),
                    Node::rect("Gap", vec2(10.0, 20.0), Color::WHITE),
                    Node::hslider("Volume", 0.0, 10.0, 5.0, 50.0),
                    Node::label("Note", "hi", 20.0, Color::WHITE).with_align(HAlign::Center),
                ]),
        ),
    );
    frame(&mut tree);
    assert_eq!(pos(&tree, ui, "Box/A"), vec2(100.0, 50.0));
    assert_eq!(pos(&tree, ui, "Box/Gap"), vec2(100.0, 100.0));
    assert_eq!(pos(&tree, ui, "Box/Volume"), vec2(100.0, 130.0));
    // Centered labels sit on the middle of the row.
    assert_eq!(pos(&tree, ui, "Box/Note").x, 200.0);
    let a = tree.get_node_from(ui, "Box/A").unwrap();
    match &tree.node(a).unwrap().kind {
        NodeKind::Button(b) => assert_eq!(b.size, vec2(200.0, 40.0), "filled to the box width"),
        _ => unreachable!(),
    }
    let bx = tree.get_node_from(ui, "Box").unwrap();
    let label_h = tree.measure_text(FontId::DEFAULT, "hi", 20.0).y;
    match &tree.node(bx).unwrap().kind {
        NodeKind::Container(c) => {
            assert_eq!(c.size(), vec2(200.0, 40.0 + 20.0 + 24.0 + label_h + 30.0));
        }
        _ => unreachable!(),
    }
}

#[test]
fn hbox_alignment_and_a_centered_panel() {
    let mut tree = SceneTree::new();
    tree.set_viewport_size(vec2(800.0, 600.0));
    let root = tree.root();
    let ui = tree.add_child(
        root,
        Node::canvas_layer("Ui", 1).with_child(
            // A panel centered on screen whatever its size.
            Node::panel("Panel")
                .with_anchor(vec2(0.5, 0.5))
                .with_pivot(vec2(0.5, 0.5))
                .with_margins([10.0, 20.0, 10.0, 20.0])
                .with_child(
                    Node::hbox("Row")
                        .with_min_size(vec2(300.0, 0.0))
                        .with_alignment(BoxAlignment::End)
                        .with_separation(0.0)
                        .with_children([
                            Node::button("Ok", "Ok", vec2(100.0, 50.0)),
                            Node::button("No", "No", vec2(100.0, 50.0)),
                        ]),
                ),
        ),
    );
    frame(&mut tree);
    // Panel: 300 + 20 wide, 50 + 40 tall, centered on (400, 300).
    let panel = tree.get_node_from(ui, "Panel").unwrap();
    match &tree.node(panel).unwrap().kind {
        NodeKind::Container(c) => assert_eq!(c.size(), vec2(320.0, 90.0)),
        _ => unreachable!(),
    }
    let top_left = vec2(400.0 - 160.0, 300.0 - 45.0);
    assert_eq!(pos(&tree, ui, "Panel/Row"), top_left + vec2(10.0, 20.0));
    // End alignment pushes the two 100 px buttons to the right of the 300 px row.
    assert_eq!(pos(&tree, ui, "Panel/Row/Ok"), top_left + vec2(110.0, 20.0));
    assert_eq!(pos(&tree, ui, "Panel/Row/No"), top_left + vec2(210.0, 20.0));
    // The panel draws a background behind everything.
    let list = tree.draw_list();
    assert_eq!(list.items[0].transform.translation, top_left);
}

#[test]
fn sliders_drag_snap_and_signal() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let s = tree.add_child(
        root,
        Node::hslider("Vol", 0.0, 1.0, 0.5, 200.0)
            .with_step(0.1)
            .with_position(vec2(100.0, 100.0))
            .with_script(Recorder(log.clone()))
            .with_connection(".", "value_changed", "changed")
            .with_connection(".", "drag_ended", "ended"),
    );
    frame(&mut tree);
    assert_eq!(tree.slider_value(s), Some(0.5));
    tree.input.set_mouse_position(vec2(150.0, 110.0)); // 25 %
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    assert_eq!(tree.slider_value(s), Some(0.3), "snapped to 0.1");
    tree.input.set_mouse_position(vec2(500.0, 110.0)); // past the end
    frame(&mut tree);
    assert_eq!(tree.slider_value(s), Some(1.0));
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    tree.set_slider_value(s, -4.0);
    frame(&mut tree);
    assert_eq!(tree.slider_value(s), Some(0.0));
    assert_eq!(
        *log.borrow(),
        [
            "Vol:changed(0.3)",
            "Vol:changed(1)",
            "Vol:ended",
            "Vol:changed(0)"
        ]
    );
    assert_eq!(tree.focused(), Some(s), "clicking focuses");
    let _ = Slider::snap; // public API
}

#[test]
fn focus_moves_with_ui_actions_and_accept_presses() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let menu = tree.add_child(
        root,
        Node::canvas_layer("Menu", 1).with_child(
            Node::vbox("Box").with_separation(8.0).with_children([
                Node::button("Play", "Play", vec2(200.0, 40.0))
                    .with_script(Recorder(log.clone()))
                    .with_connection(".", "pressed", "pressed"),
                Node::hslider("Volume", 0.0, 10.0, 5.0, 200.0)
                    .with_script(Recorder(log.clone()))
                    .with_connection(".", "value_changed", "changed"),
                Node::button("Quit", "Quit", vec2(200.0, 40.0))
                    .with_script(Recorder(log.clone()))
                    .with_connection(".", "pressed", "pressed"),
            ]),
        ),
    );
    frame(&mut tree);
    let id = |p: &str| tree.get_node_from(menu, p).unwrap();
    let (play, volume, quit) = (id("Box/Play"), id("Box/Volume"), id("Box/Quit"));
    tree.grab_focus(play);
    tap(&mut tree, Key::Down);
    assert_eq!(tree.focused(), Some(volume));
    tap(&mut tree, Key::Right); // a focused slider takes left/right
    tap(&mut tree, Key::Right);
    assert_eq!(tree.slider_value(volume), Some(7.0));
    tap(&mut tree, Key::Down);
    assert_eq!(tree.focused(), Some(quit));
    tap(&mut tree, Key::Down);
    assert_eq!(tree.focused(), Some(quit), "nothing below");
    tap(&mut tree, Key::Up);
    tap(&mut tree, Key::Up);
    assert_eq!(tree.focused(), Some(play));
    tap(&mut tree, Key::Enter);
    assert_eq!(
        *log.borrow(),
        ["Volume:changed(6)", "Volume:changed(7)", "Play:pressed"]
    );
    // The focused button gets an outline in front of nothing else: one more item.
    let with_focus = tree.draw_list().items.len();
    tree.release_focus();
    assert_eq!(tree.draw_list().items.len(), with_focus - 1);
    // Hiding a focused control drops its focus.
    tree.grab_focus(quit);
    tree.node_mut(menu).unwrap().visible = false;
    frame(&mut tree);
    assert_eq!(tree.focused(), None);
}

#[cfg(all(feature = "scene", feature = "image"))]
#[test]
fn ui_round_trips_through_scene_files() {
    use rge_core::PackedScene;
    let text = r#"(name: "Options", type: "PanelContainer", margins: (8, 8, 8, 8), pivot: (0.5, 0.5),
        children: [(name: "Box", type: "VBoxContainer", separation: 12, alignment: "center",
            size: (240, 0), children: [
            (name: "Title", type: "Label", text: "Options"),
            (name: "Music", type: "HSlider", min_value: 0, max_value: 1, step: 0.05, value: 0.8,
             size: (200, 20)),
        ])])"#;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let panel = tree.add_child(root, node);
    let music = tree.get_node_from(panel, "Box/Music").unwrap();
    assert_eq!(tree.slider_value(music), Some(0.8));
    frame(&mut tree);
    let packed = PackedScene::pack(&tree, panel, ".").unwrap();
    let again = PackedScene::parse(&packed.to_ron().unwrap(), ".").unwrap();
    assert_eq!(again.root, packed.root);
    assert_eq!(packed.root.type_name.as_deref(), Some("PanelContainer"));
    let b = &packed.root.children[0];
    assert_eq!(
        (b.separation, b.alignment.as_deref()),
        (Some(12.0), Some("center"))
    );
    assert!(
        PackedScene::parse(
            r#"(name: "X", type: "VBoxContainer", alignment: "middle")"#,
            "."
        )
        .and_then(|s| s.instantiate(&mut tree))
        .is_err()
    );
}

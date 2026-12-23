//! ScrollContainer (wheel, drag, fling, bars, clipping, follow focus) and OptionButton.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::ScrollMode;
use rge_core::prelude::*;

type Log = Rc<RefCell<Vec<String>>>;

struct Recorder(Log);

impl Script for Recorder {
    fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let arg = match args.first() {
            Some(Variant::Int(i)) => format!("({i})"),
            _ => String::new(),
        };
        self.0.borrow_mut().push(format!("{method}{arg}"));
    }
}

const DT: f32 = 1.0 / 60.0;

fn frame(tree: &mut SceneTree) {
    tree.process_step(DT);
    tree.input.end_frame();
}

/// A 200 x 200 scroll container at (50, 50) holding 20 buttons of 40 px.
fn list() -> (SceneTree, NodeId, Vec<NodeId>, Log) {
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let buttons: Vec<Node> = (0..20)
        .map(|i| Node::button(format!("B{i}"), format!("Item {i}"), vec2(180.0, 40.0)))
        .collect();
    let layer = tree.add_child(
        root,
        Node::canvas_layer("UI", 1)
            .with_script(Recorder(log.clone()))
            .with_child(
                Node::scroll_container("Scroll", vec2(200.0, 200.0))
                    .with_position(vec2(50.0, 50.0))
                    .with_child(Node::vbox("List").with_children(buttons)),
            ),
    );
    tree.flush_ready();
    let scroll = tree.get_node_from(layer, "Scroll").unwrap();
    let ids: Vec<NodeId> = (0..20)
        .map(|i| tree.get_node_from(scroll, &format!("List/B{i}")).unwrap())
        .collect();
    for (i, &b) in ids.iter().enumerate() {
        tree.connect(b, "pressed", layer, &format!("pressed{i}"));
    }
    tree.connect(scroll, "scroll_started", layer, "started");
    tree.connect(scroll, "scroll_ended", layer, "ended");
    frame(&mut tree);
    (tree, scroll, ids, log)
}

fn scroll_y(tree: &SceneTree, id: NodeId) -> f32 {
    tree.scroll_container(id).unwrap().scroll().y
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

#[test]
fn layout_wheel_and_bars() {
    let (mut tree, scroll, ids, _) = list();
    let c = tree.scroll_container(scroll).unwrap();
    // 20 buttons of 40 px with Godot's 4 px separation.
    assert_eq!(
        c.content_size(),
        vec2(192.0, 876.0),
        "content fills the view's width"
    );
    assert_eq!(c.size(), vec2(200.0, 200.0));
    // The mouse wheel moves an eighth of the view per notch.
    tree.input.set_mouse_position(vec2(100.0, 100.0));
    tree.input.scroll_wheel(vec2(0.0, -2.0));
    frame(&mut tree);
    assert_eq!(scroll_y(&tree, scroll), 50.0);
    frame(&mut tree);
    let b0 = tree.global_transform(ids[0]).translation;
    assert_eq!(b0, vec2(50.0, 0.0), "content moved up by 50");
    // Scrolling up past the top stops at 0; a wheel outside does nothing.
    tree.input.scroll_wheel(vec2(0.0, 10.0));
    frame(&mut tree);
    assert_eq!(scroll_y(&tree, scroll), 0.0);
    tree.input.set_mouse_position(vec2(400.0, 100.0));
    tree.input.scroll_wheel(vec2(0.0, -3.0));
    frame(&mut tree);
    assert_eq!(scroll_y(&tree, scroll), 0.0);

    // Dragging the bar's grabber to the bottom scrolls to the end.
    tree.input.set_mouse_position(vec2(246.0, 60.0));
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    for y in [100.0, 200.0, 400.0] {
        tree.input.set_mouse_position(vec2(246.0, y));
        frame(&mut tree);
    }
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    assert_eq!(scroll_y(&tree, scroll), 876.0 - 200.0);
}

#[test]
fn dragging_scrolls_flings_and_never_clicks() {
    let (mut tree, scroll, _ids, log) = list();
    // A tap on a button still clicks it.
    tree.input.set_mouse_position(vec2(100.0, 70.0));
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    assert_eq!(take(&log), ["pressed0"]);

    // Drag up by 120 px slowly: the list follows, no button is pressed.
    tree.input.set_mouse_position(vec2(100.0, 200.0));
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    for k in 1..=12 {
        tree.input
            .set_mouse_position(vec2(100.0, 200.0 - k as f32 * 10.0));
        frame(&mut tree);
    }
    assert_eq!(scroll_y(&tree, scroll), 120.0);
    // Hold still a moment so there is no fling, then let go over a button.
    frame(&mut tree);
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    assert_eq!(
        take(&log),
        ["started", "ended"],
        "no button pressed by the drag"
    );
    let still = scroll_y(&tree, scroll);
    for _ in 0..10 {
        frame(&mut tree);
    }
    assert_eq!(scroll_y(&tree, scroll), still);

    // A quick flick keeps gliding after the release, then stops.
    tree.input.set_mouse_position(vec2(100.0, 200.0));
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    tree.input.set_mouse_position(vec2(100.0, 170.0));
    frame(&mut tree);
    tree.input.set_mouse_position(vec2(100.0, 140.0));
    frame(&mut tree);
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    let at_release = scroll_y(&tree, scroll);
    for _ in 0..120 {
        frame(&mut tree);
    }
    let glided = scroll_y(&tree, scroll) - at_release;
    assert!(glided > 100.0, "flung on: {glided}");
    let end = scroll_y(&tree, scroll);
    frame(&mut tree);
    assert_eq!(scroll_y(&tree, scroll), end, "and stopped");
}

#[test]
fn dragging_in_a_field_does_not_scroll() {
    let fields = [
        ("Slider", Node::hslider("Field", 0.0, 10.0, 5.0, 180.0)),
        ("LineEdit", Node::line_edit("Field", "", vec2(180.0, 40.0))),
        ("TextEdit", Node::text_edit("Field", "", vec2(180.0, 40.0))),
        (
            "ColorRect",
            Node::rect("Field", vec2(180.0, 40.0), Color::WHITE),
        ),
    ];
    for (kind, field) in fields {
        let more = Node::rect("More", vec2(180.0, 400.0), Color::WHITE);
        let mut tree = SceneTree::new();
        let root = tree.root();
        let ui = tree.add_child(root, Node::canvas_layer("UI", 1));
        let content = Node::vbox("List").with_children([field, more]);
        let scroll = Node::scroll_container("Scroll", vec2(200.0, 200.0));
        let scroll = tree.add_child(ui, scroll.with_child(content));
        frame(&mut tree);
        let field = tree.get_node_from(scroll, "List/Field").unwrap();
        let at = tree.global_transform(field).translation + vec2(20.0, 4.0);
        tree.input.set_mouse_position(at);
        tree.input.press(MouseButton::Left);
        frame(&mut tree);
        for k in 1..=5 {
            let up = vec2(0.0, k as f32 * 10.0);
            tree.input.set_mouse_position(at - up);
            frame(&mut tree);
        }
        let scrolls = scroll_y(&tree, scroll) > 0.0;
        assert_eq!(scrolls, kind == "ColorRect", "{kind}");
    }
}

#[test]
fn hidden_content_is_clipped_and_not_clickable() {
    let (mut tree, scroll, ids, log) = list();
    // B6 is at y = 50 + 6 * 44 = 314: below the view (50..250). Its screen
    // spot is outside the container, so clicking there does nothing.
    let b6 = tree.global_transform(ids[6]).translation;
    assert_eq!(b6.y, 314.0);
    tree.input.set_mouse_position(b6 + vec2(10.0, 10.0));
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());

    // Everything inside is drawn clipped to the container (viewport coordinates).
    let list = tree.draw_list();
    let clipped: Vec<_> = list.items.iter().filter_map(|i| i.clip).collect();
    assert!(clipped.len() > 20);
    assert!(
        clipped.iter().all(|c| *c == [50.0, 50.0, 250.0, 250.0]),
        "{:?}",
        clipped[0]
    );

    // Keyboard focus follows into view when follow_focus is on.
    tree.scroll_container_mut(scroll).unwrap().follow_focus = true;
    tree.grab_focus(ids[10]);
    frame(&mut tree);
    // B10 spans 440..480 in the content; the view is 200 tall.
    assert_eq!(scroll_y(&tree, scroll), 280.0);
}

#[test]
fn a_disabled_axis_fits_the_content() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let s = tree.add_child(
        root,
        Node::scroll_container("S", vec2(100.0, 100.0))
            .with_scroll_modes(ScrollMode::Auto, ScrollMode::Disabled)
            .with_child(Node::rect("Wide", vec2(500.0, 300.0), Color::WHITE)),
    );
    tree.process_step(DT);
    let c = tree.scroll_container(s).unwrap();
    assert_eq!(
        c.size(),
        vec2(100.0, 300.0),
        "grows to the content's height"
    );
    assert_eq!(
        c.content_size(),
        vec2(500.0, 292.0),
        "minus the horizontal bar"
    );
}

#[test]
fn option_buttons_pick_from_a_popup() {
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let ui = tree.add_child(
        root,
        Node::canvas_layer("UI", 1)
            .with_script(Recorder(log.clone()))
            .with_child(
                Node::option_button("Quality", ["Low", "Medium", "High"], vec2(160.0, 30.0))
                    .with_position(vec2(20.0, 20.0)),
            )
            // A button under where the popup opens.
            .with_child(
                Node::button("Under", "Under", vec2(160.0, 30.0)).with_position(vec2(20.0, 60.0)),
            ),
    );
    tree.flush_ready();
    let q = tree.get_node_from(ui, "Quality").unwrap();
    let under = tree.get_node_from(ui, "Under").unwrap();
    tree.connect(q, "item_selected", ui, "selected");
    tree.connect(q, "item_focused", ui, "focused");
    tree.connect(under, "pressed", ui, "under");
    frame(&mut tree);
    assert_eq!(tree.option_button(q).unwrap().selected_text(), Some("Low"));

    let click = |tree: &mut SceneTree, at: Vec2| {
        tree.input.set_mouse_position(at);
        tree.input.press(MouseButton::Left);
        frame(tree);
        tree.input.release(MouseButton::Left);
        frame(tree);
    };
    click(&mut tree, vec2(60.0, 30.0));
    assert!(tree.option_button(q).unwrap().is_open());
    // Items are 30 px tall below the button: "High" is at y 20 + 30*3 + 2.
    click(&mut tree, vec2(60.0, 20.0 + 92.0 + 10.0));
    let o = tree.option_button(q).unwrap();
    assert!(!o.is_open());
    assert_eq!((o.selected(), o.selected_text()), (2, Some("High")));
    assert_eq!(take(&log), ["selected(2)"]);

    // "Medium" (y 82..112) lies over the Under button (60..90): picking it
    // doesn't press that button.
    click(&mut tree, vec2(60.0, 30.0));
    click(&mut tree, vec2(60.0, 85.0));
    assert_eq!(take(&log), ["selected(1)"]);
    // Clicking outside closes the popup and clicks nothing else.
    click(&mut tree, vec2(60.0, 30.0));
    click(&mut tree, vec2(400.0, 400.0));
    assert!(!tree.option_button(q).unwrap().is_open());
    assert!(take(&log).is_empty());

    // Keyboard: accept opens, down moves, accept picks.
    tree.grab_focus(q);
    for key in [Key::Enter, Key::Down, Key::Enter] {
        tree.input.press(key);
        frame(&mut tree);
        tree.input.release(key);
        frame(&mut tree);
    }
    assert_eq!(take(&log), ["focused(2)", "selected(2)"]);
    assert_eq!(tree.focused(), Some(q), "the focus stays on it");

    tree.select_option(q, 0);
    assert_eq!(tree.option_button(q).unwrap().selected_text(), Some("Low"));
    assert!(take(&log).is_empty(), "select() does not emit");
}

#[test]
fn an_option_button_at_the_bottom_opens_upwards() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let bottom = tree.viewport_size().y;
    let items = ["Low", "Medium", "High"];
    let q = tree.add_child(
        root,
        Node::option_button("Quality", items, vec2(160.0, 30.0))
            .with_position(vec2(20.0, bottom - 60.0)),
    );
    frame(&mut tree);
    let click = |tree: &mut SceneTree, at: Vec2| {
        tree.input.set_mouse_position(at);
        tree.input.press(MouseButton::Left);
        frame(tree);
        tree.input.release(MouseButton::Left);
        frame(tree);
    };
    click(&mut tree, vec2(60.0, bottom - 45.0));
    assert!(tree.option_button(q).unwrap().is_open());
    // The last item is just above the button.
    click(&mut tree, vec2(60.0, bottom - 60.0 - 15.0));
    let o = tree.option_button(q).unwrap();
    assert_eq!((o.is_open(), o.selected()), (false, 2));
    // With room below it opens there again.
    tree.node_mut(q).unwrap().transform.position.y = 100.0;
    click(&mut tree, vec2(60.0, 110.0));
    click(&mut tree, vec2(60.0, 100.0 + 30.0 + 15.0));
    assert_eq!(tree.option_button(q).unwrap().selected(), 0);
}

#[cfg(feature = "scene")]
#[test]
fn scroll_and_option_load_and_save() {
    use rge_core::PackedScene;
    let text = r#"(
        name: "Menu", type: "ScrollContainer", size: (200, 100), follow_focus: true,
        horizontal_scroll_mode: Disabled,
        children: [
            (name: "Box", type: "VBoxContainer", children: [
                (name: "Lang", type: "OptionButton", items: ["English", "Türkçe"], selected: 1),
            ]),
        ],
    )"#;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let menu = tree.add_child(root, node);
    tree.flush_ready();
    let lang = tree.get_node_from(menu, "Box/Lang").unwrap();
    assert_eq!(
        tree.option_button(lang).unwrap().selected_text(),
        Some("Türkçe")
    );
    let saved = PackedScene::pack(&tree, menu, ".")
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "type: \"ScrollContainer\"",
        "horizontal_scroll_mode: Disabled",
        "follow_focus: true",
        "items: [",
        "selected: 1",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
}

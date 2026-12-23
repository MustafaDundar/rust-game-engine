//! What tools made with the engine need: modal branches, the room nodes take,
//! moving nodes among siblings and holding back the window's close button.
#![cfg(all(feature = "scene", feature = "image"))]

use rge_core::prelude::*;
use rge_core::{PackedScene, Rect2, TextEvent};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Option<Rect2> {
    Some(Rect2::new(vec2(x, y), vec2(w, h)))
}

fn click(tree: &mut SceneTree, at: Vec2) {
    tree.input.set_mouse_position(at);
    tree.mouse_button_event(MouseButton::Left, true);
    tree.process_step(0.016);
    tree.input.end_frame();
    tree.mouse_button_event(MouseButton::Left, false);
    tree.process_step(0.016);
    tree.input.end_frame();
}

#[test]
fn a_modal_branch_keeps_mouse_and_focus() {
    let mut tree = SceneTree::new();
    let scene = PackedScene::parse(
        r#"(name: "Ui", type: "CanvasLayer", children: [
            (name: "Field", type: "LineEdit", size: (100, 30), text: "abc"),
            (name: "Box", type: "CheckBox", size: (100, 30), position: (0, 40)),
            (name: "Options", type: "OptionButton", size: (100, 30), position: (0, 80), items: ["a", "b"]),
            (name: "List", type: "ItemList", size: (100, 60), position: (0, 200), items: ["a", "b"]),
            (name: "Text", type: "TextEdit", size: (100, 60), position: (0, 300)),
            (name: "Dialog", type: "PanelContainer", position: (300, 0), children: [
                (name: "Yes", type: "CheckBox", size: (100, 30)),
            ]),
        ])"#,
        ".",
    )
    .unwrap();
    tree.instantiate_scene(tree.root(), &scene).unwrap();
    tree.process_step(0.016);
    let get = |tree: &SceneTree, name: &str| tree.get_node(&format!("Ui/{name}")).unwrap();
    let on = |tree: &SceneTree, name: &str| matches!(&tree.node(get(tree, name)).unwrap().kind, NodeKind::Button(b) if b.button_pressed());
    let (field, dialog) = (get(&tree, "Field"), get(&tree, "Dialog"));
    let yes = tree.global_transform(get(&tree, "Dialog/Yes")).translation + vec2(8.0, 8.0);

    // A list that is open closes.
    click(&mut tree, vec2(10.0, 90.0));
    let options = get(&tree, "Options");
    let is_open = |tree: &SceneTree| tree.option_button(options).unwrap().is_open();
    assert!(is_open(&tree));
    tree.set_modal(Some(dialog));
    assert!(!is_open(&tree));
    tree.set_modal(None);

    click(&mut tree, vec2(10.0, 10.0));
    assert!(tree.is_editing_text());
    tree.set_modal(Some(dialog));
    assert_eq!(tree.modal(), Some(dialog));
    assert!(!tree.is_editing_text());
    assert_eq!(tree.focused(), None);

    click(&mut tree, vec2(10.0, 10.0));
    click(&mut tree, vec2(10.0, 50.0));
    click(&mut tree, vec2(10.0, 90.0));
    click(&mut tree, vec2(10.0, 210.0));
    assert_eq!(tree.focused(), None);
    assert!(!on(&tree, "Box"));
    tree.grab_focus(field);
    assert_eq!(tree.focused(), None);
    // Scripts cannot start typing there either.
    tree.edit_line(field);
    tree.edit_text(get(&tree, "Text"));
    assert_eq!(tree.focused(), None);
    assert!(!tree.is_editing_text());
    click(&mut tree, yes);
    assert!(on(&tree, "Dialog/Yes"));

    // Freeing the branch gives everything back.
    tree.queue_free(dialog);
    tree.process_step(0.016);
    assert_eq!(tree.modal(), None);
    click(&mut tree, vec2(10.0, 50.0));
    assert!(on(&tree, "Box"));
}

#[test]
fn nodes_know_the_room_they_take() {
    let mut tree = SceneTree::new();
    let mut size = |fields: &str| {
        let scene = PackedScene::parse(&format!("(name: \"N\", {fields})"), ".").unwrap();
        let id = tree.instantiate_scene(tree.root(), &scene).unwrap();
        tree.process_step(0.016);
        tree.item_rect(id)
    };
    assert_eq!(
        size(r#"type: "Sprite2D", size: (10, 20)"#),
        rect(-5.0, -10.0, 10.0, 20.0)
    );
    assert_eq!(
        size(r#"type: "Sprite2D", size: (10, 20), centered: false"#),
        rect(0.0, 0.0, 10.0, 20.0)
    );
    assert_eq!(
        size(r#"type: "ColorRect", size: (10, 20)"#),
        rect(0.0, 0.0, 10.0, 20.0)
    );
    assert_eq!(
        size(r#"type: "Circle2D", radius: 4"#),
        rect(-4.0, -4.0, 8.0, 8.0)
    );
    assert_eq!(
        size(r#"type: "Button", size: (30, 10)"#),
        rect(0.0, 0.0, 30.0, 10.0)
    );
    assert_eq!(
        size(r#"type: "RigidBody2D", shape: Rect(size: (6, 4))"#),
        rect(-3.0, -2.0, 6.0, 4.0)
    );
    assert_eq!(
        size(r#"type: "Line2D", points: [(0, 0), (10, 5)], width: 2"#),
        rect(-1.0, -1.0, 12.0, 7.0)
    );
    assert_eq!(
        size(r#"type: "Path2D", curve: [(0, 0), (position: (10, 5), in: (0, 20))]"#),
        rect(0.0, 0.0, 10.0, 25.0)
    );
    assert_eq!(
        size(r#"type: "TouchScreenButton", shape: Circle(radius: 5)"#),
        rect(-5.0, -5.0, 10.0, 10.0)
    );
    let left = size(r#"type: "Label", text: "Hello""#).unwrap();
    let right = size(r#"type: "Label", text: "Hello", align: "right""#).unwrap();
    assert_eq!(left.position, Vec2::ZERO);
    assert!(left.size.x > 20.0 && left.size.y > 10.0);
    assert_eq!(right, Rect2::new(vec2(-left.size.x, 0.0), left.size));
    let panel =
        size(r#"type: "PanelContainer", children: [(name: "B", type: "Button", size: (50, 20))]"#);
    assert!(panel.unwrap().size.cmpge(vec2(50.0, 20.0)).all());
    for none in [
        "type: \"Node\"",
        "type: \"Node2D\"",
        "type: \"Camera2D\"",
        "type: \"PointLight2D\"",
        "type: \"Timer\"",
        "type: \"CPUParticles2D\"",
        "type: \"Area2D\"",
        "type: \"Polygon2D\"",
    ] {
        assert_eq!(size(none), None, "{none}");
    }
}

#[test]
fn move_child_reorders_siblings() {
    let mut tree = SceneTree::new();
    let ids: Vec<NodeId> = ["A", "B", "C"]
        .map(|n| tree.add_child(tree.root(), Node::new(n, NodeKind::Node2D)))
        .to_vec();
    let order = |tree: &SceneTree| -> String {
        let children = tree.node(tree.root()).unwrap().children().to_vec();
        children
            .iter()
            .map(|&c| tree.node(c).unwrap().name.clone())
            .collect()
    };
    tree.move_child(ids[0], 2);
    assert_eq!(order(&tree), "BCA");
    tree.move_child(ids[0], 0);
    assert_eq!(order(&tree), "ABC");
    tree.move_child(ids[0], -1);
    assert_eq!(order(&tree), "BCA");
    tree.move_child(ids[0], 3);
    tree.move_child(ids[0], -4);
    tree.move_child(tree.root(), 0);
    assert_eq!(order(&tree), "BCA");
}

#[test]
fn closing_the_window_can_wait() {
    let mut tree = SceneTree::new();
    tree.set_auto_accept_quit(false);
    assert!(!tree.take_close_request());
    tree.request_close();
    assert!(!tree.is_quit_requested());
    assert!(tree.take_close_request());
    assert!(!tree.take_close_request());
    tree.set_auto_accept_quit(true);
    tree.request_close();
    assert!(tree.is_quit_requested());
}

#[test]
fn text_fields_ignore_shortcuts() {
    let mut tree = SceneTree::new();
    let scene = PackedScene::parse(
        r#"(name: "Ui", children: [
            (name: "Line", type: "LineEdit", text: "abc"),
            (name: "Text", type: "TextEdit", text: "abc"),
        ])"#,
        ".",
    )
    .unwrap();
    tree.instantiate_scene(tree.root(), &scene).unwrap();
    let line = tree.get_node("Ui/Line").unwrap();
    let text = tree.get_node("Ui/Text").unwrap();
    let shortcut = TextEvent::Shortcut {
        key: 's',
        shift: false,
    };
    tree.edit_line(line);
    tree.input.push_text_event(shortcut.clone());
    tree.process_step(0.016);
    tree.input.end_frame();
    tree.edit_text(text);
    tree.input.push_text_event(shortcut.clone());
    tree.process_step(0.016);
    assert_eq!(tree.line_edit_text(line), Some("abc"));
    assert_eq!(tree.text_edit_text(text).as_deref(), Some("abc"));
    assert_eq!(tree.input.text_events(), [shortcut]);
}

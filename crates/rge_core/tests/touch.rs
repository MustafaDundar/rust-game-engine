//! Touch input: multitouch, mouse emulation, TouchScreenButton and TouchJoystick.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{TouchPhase, TouchVisibility};

type Log = Rc<RefCell<Vec<String>>>;

struct Recorder(Log);

impl Script for Recorder {
    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, _args: &[Variant]) {
        let who = ctx.name().to_owned();
        self.0.borrow_mut().push(format!("{who}:{method}"));
    }
}

/// One frame like the app runs it: physics tick, process, end of frame.
fn frame(tree: &mut SceneTree) {
    tree.physics_step(1.0 / 60.0);
    tree.process_step(1.0 / 60.0);
    tree.input.end_frame();
}

fn touch(tree: &mut SceneTree, id: u64, phase: TouchPhase, x: f32, y: f32) {
    tree.touch_event(id, phase, vec2(x, y));
}

fn hud(tree: &mut SceneTree, log: &Log, children: Vec<Node>) -> NodeId {
    let children = children.into_iter().map(|n| {
        n.with_script(Recorder(log.clone()))
            .with_connection(".", "pressed", "pressed")
            .with_connection(".", "released", "released")
    });
    let root = tree.root();
    tree.add_child(root, Node::canvas_layer("Hud", 1).with_children(children))
}

#[test]
fn two_fingers_hold_two_actions() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    tree.input.add_action("run", [Key::D]);
    tree.input.add_action("jump", [Key::Space]);
    hud(
        &mut tree,
        &log,
        vec![
            Node::touch_button("Run", vec2(100.0, 100.0), "run").with_position(vec2(0.0, 600.0)),
            Node::touch_button_circle("Jump", 50.0, "jump").with_position(vec2(1200.0, 640.0)),
        ],
    );
    frame(&mut tree);

    touch(&mut tree, 7, TouchPhase::Started, 50.0, 650.0);
    frame(&mut tree);
    assert!(tree.input.is_action_pressed("run"));
    assert!(!tree.input.is_action_pressed("jump"));

    // A second finger while the first is still down.
    touch(&mut tree, 9, TouchPhase::Started, 1210.0, 630.0);
    tree.physics_step(1.0 / 60.0);
    assert!(
        tree.input.is_action_pressed("jump"),
        "seen by the physics tick of the same frame"
    );
    tree.process_step(1.0 / 60.0);
    assert!(tree.input.is_action_just_pressed("jump"));
    tree.input.end_frame();
    assert_eq!(tree.input.touches().len(), 2);

    touch(&mut tree, 9, TouchPhase::Ended, 1210.0, 630.0);
    frame(&mut tree);
    assert!(!tree.input.is_action_pressed("jump"));
    assert!(
        tree.input.is_action_pressed("run"),
        "first finger still down"
    );
    touch(&mut tree, 7, TouchPhase::Cancelled, 50.0, 650.0);
    frame(&mut tree);
    assert!(!tree.input.is_action_pressed("run"));
    assert_eq!(
        *log.borrow(),
        [
            "Run:pressed",
            "Jump:pressed",
            "Jump:released",
            "Run:released"
        ]
    );
}

#[test]
fn first_finger_emulates_the_mouse_for_buttons() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(
        root,
        Node::button("Play", "Play", vec2(200.0, 60.0))
            .with_position(vec2(100.0, 100.0))
            .with_script(Recorder(log.clone()))
            .with_connection(".", "pressed", "pressed"),
    );
    frame(&mut tree);
    // A finger elsewhere first: it becomes "the mouse".
    touch(&mut tree, 1, TouchPhase::Started, 900.0, 600.0);
    frame(&mut tree);
    assert!(tree.input.is_mouse_button_pressed(MouseButton::Left));
    // A second finger on the button does not click it.
    touch(&mut tree, 2, TouchPhase::Started, 150.0, 120.0);
    touch(&mut tree, 2, TouchPhase::Ended, 150.0, 120.0);
    frame(&mut tree);
    touch(&mut tree, 1, TouchPhase::Ended, 900.0, 600.0);
    frame(&mut tree);
    assert!(log.borrow().is_empty());
    assert!(!tree.input.is_mouse_button_pressed(MouseButton::Left));

    // A tap on the button clicks it.
    touch(&mut tree, 3, TouchPhase::Started, 150.0, 120.0);
    frame(&mut tree);
    touch(&mut tree, 3, TouchPhase::Ended, 151.0, 121.0);
    frame(&mut tree);
    assert_eq!(*log.borrow(), ["Play:pressed"]);
    assert_eq!(tree.input.mouse_position(), vec2(151.0, 121.0));

    // Turned off: touches no longer click.
    tree.input.emulate_mouse_from_touch = false;
    touch(&mut tree, 4, TouchPhase::Started, 150.0, 120.0);
    frame(&mut tree);
    touch(&mut tree, 4, TouchPhase::Ended, 150.0, 120.0);
    frame(&mut tree);
    assert_eq!(log.borrow().len(), 1);
}

#[test]
fn passby_press_follows_a_sliding_finger() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    tree.input.add_action("left", [Key::A]);
    tree.input.add_action("right", [Key::D]);
    hud(
        &mut tree,
        &log,
        vec![
            Node::touch_button("Left", vec2(80.0, 80.0), "left")
                .with_position(vec2(0.0, 0.0))
                .with_passby_press(true),
            Node::touch_button("Right", vec2(80.0, 80.0), "right").with_position(vec2(100.0, 0.0)),
        ],
    );
    frame(&mut tree);
    // Starts between the buttons, slides onto the pass-by one.
    touch(&mut tree, 1, TouchPhase::Started, 90.0, 40.0);
    frame(&mut tree);
    touch(&mut tree, 1, TouchPhase::Moved, 40.0, 40.0);
    frame(&mut tree);
    assert!(tree.input.is_action_pressed("left"));
    // Slides off it and onto the normal one, which ignores it.
    touch(&mut tree, 1, TouchPhase::Moved, 140.0, 40.0);
    frame(&mut tree);
    assert!(!tree.input.is_action_pressed("left"));
    assert!(!tree.input.is_action_pressed("right"));
    touch(&mut tree, 1, TouchPhase::Ended, 140.0, 40.0);
    frame(&mut tree);
    assert_eq!(*log.borrow(), ["Left:pressed", "Left:released"]);
}

#[test]
fn joystick_gives_analog_directions() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let hud = tree.add_child(
        root,
        Node::canvas_layer("Hud", 1)
            .with_child(Node::touch_joystick("Stick", 100.0).with_position(vec2(200.0, 500.0))),
    );
    let stick = tree.get_node_from(hud, "Stick").unwrap();
    frame(&mut tree);
    // Touches outside the stick are ignored.
    touch(&mut tree, 1, TouchPhase::Started, 900.0, 100.0);
    frame(&mut tree);
    assert_eq!(
        tree.input
            .get_vector("ui_left", "ui_right", "ui_up", "ui_down"),
        Vec2::ZERO
    );

    touch(&mut tree, 2, TouchPhase::Started, 200.0, 500.0);
    frame(&mut tree);
    assert_eq!(
        tree.input
            .get_vector("ui_left", "ui_right", "ui_up", "ui_down"),
        Vec2::ZERO
    );
    // Half way to the right: (0.5 - 0.2) / 0.8 after the dead zone.
    touch(&mut tree, 2, TouchPhase::Moved, 250.0, 500.0);
    frame(&mut tree);
    let v = tree
        .input
        .get_vector("ui_left", "ui_right", "ui_up", "ui_down");
    assert!((v.x - 0.375).abs() < 1e-4 && v.y.abs() < 1e-6, "{v}");
    assert!(tree.input.is_action_pressed("ui_right"));
    // Far up-left: clamped to length 1, knob stays on the rim.
    touch(&mut tree, 2, TouchPhase::Moved, 0.0, 300.0);
    frame(&mut tree);
    let v = tree
        .input
        .get_vector("ui_left", "ui_right", "ui_up", "ui_down");
    assert!(
        (v.length() - 1.0).abs() < 1e-4 && v.x < 0.0 && v.y < 0.0,
        "{v}"
    );
    assert!(!tree.input.is_action_pressed("ui_right"));
    match &tree.node(stick).unwrap().kind {
        NodeKind::TouchJoystick(j) => {
            assert!((j.knob_offset().length() - 100.0).abs() < 1e-3);
            assert!(j.is_pressed());
        }
        _ => unreachable!(),
    }
    // Lifting the finger recenters everything.
    touch(&mut tree, 2, TouchPhase::Ended, 0.0, 300.0);
    frame(&mut tree);
    assert_eq!(
        tree.input
            .get_vector("ui_left", "ui_right", "ui_up", "ui_down"),
        Vec2::ZERO
    );
    assert!(!tree.input.is_action_pressed("ui_left"));
}

#[test]
fn touchscreen_only_controls_wait_for_a_touch_screen() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    tree.input.add_action("jump", [Key::Space]);
    hud(
        &mut tree,
        &log,
        vec![
            Node::touch_button("Jump", vec2(100.0, 100.0), "jump")
                .with_touch_visibility(TouchVisibility::TouchscreenOnly),
        ],
    );
    frame(&mut tree);
    assert!(tree.draw_list().items.is_empty(), "hidden on desktops");
    // The mouse can act as a finger for testing, but the control stays hidden.
    tree.input.emulate_touch_from_mouse = true;
    tree.input.set_mouse_position(vec2(50.0, 50.0));
    tree.mouse_button_event(MouseButton::Left, true);
    frame(&mut tree);
    assert!(!tree.input.is_action_pressed("jump"));
    tree.mouse_button_event(MouseButton::Left, false);
    frame(&mut tree);

    // The first real touch reveals it (and presses it).
    touch(&mut tree, 5, TouchPhase::Started, 50.0, 50.0);
    frame(&mut tree);
    assert!(tree.input.touchscreen_available);
    assert!(tree.input.is_action_pressed("jump"));
    assert_eq!(tree.draw_list().items.len(), 1);
}

#[test]
fn mouse_can_act_as_a_finger() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    tree.input.add_action("jump", [Key::Space]);
    hud(
        &mut tree,
        &log,
        vec![Node::touch_button("Jump", vec2(100.0, 100.0), "jump")],
    );
    frame(&mut tree);
    tree.input.set_mouse_position(vec2(50.0, 50.0));
    tree.mouse_button_event(MouseButton::Left, true);
    frame(&mut tree);
    assert!(!tree.input.is_action_pressed("jump"), "off by default");
    tree.mouse_button_event(MouseButton::Left, false);
    frame(&mut tree);

    tree.input.emulate_touch_from_mouse = true;
    tree.mouse_button_event(MouseButton::Left, true);
    frame(&mut tree);
    assert!(tree.input.is_action_pressed("jump"));
    assert!(
        !tree.input.touchscreen_available,
        "a mouse is not a touch screen"
    );
    tree.mouse_button_event(MouseButton::Left, false);
    frame(&mut tree);
    assert!(!tree.input.is_action_pressed("jump"));
}

#[test]
fn freeing_a_pressed_button_releases_its_action() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    tree.input.add_action("fire", [Key::F]);
    let hud = hud(
        &mut tree,
        &log,
        vec![Node::touch_button("Fire", vec2(100.0, 100.0), "fire")],
    );
    frame(&mut tree);
    touch(&mut tree, 1, TouchPhase::Started, 50.0, 50.0);
    frame(&mut tree);
    assert!(tree.input.is_action_pressed("fire"));
    tree.queue_free(hud);
    frame(&mut tree);
    frame(&mut tree);
    assert!(!tree.input.is_action_pressed("fire"));
}

#[test]
fn stretched_touches_land_in_viewport_coordinates() {
    let mut tree = SceneTree::new();
    tree.input.add_action("jump", [Key::Space]);
    // 640x360 game on a 1920x1080 phone screen (3x).
    tree.set_content_scale(ContentScale::canvas_items(640.0, 360.0));
    tree.set_window_size(vec2(1920.0, 1080.0), 3.0);
    let root = tree.root();
    tree.add_child(
        root,
        Node::canvas_layer("Hud", 1).with_child(
            Node::touch_button("Jump", vec2(80.0, 80.0), "jump")
                .with_anchor(vec2(1.0, 1.0))
                .with_position(vec2(-100.0, -100.0)),
        ),
    );
    frame(&mut tree);
    touch(&mut tree, 1, TouchPhase::Started, 1650.0, 900.0); // (550, 300) in the game
    frame(&mut tree);
    assert_eq!(tree.input.touches()[0].position, vec2(550.0, 300.0));
    assert!(tree.input.is_action_pressed("jump"));
}

#[cfg(all(feature = "scene", feature = "image"))]
#[test]
fn touch_controls_round_trip_through_scene_files() {
    use rge_core::PackedScene;
    let text = r#"(name: "Hud", type: "CanvasLayer", layer: 2, children: [
        (name: "Jump", type: "TouchScreenButton", shape: Circle(radius: 40), action: "jump",
         text: "A", font_size: 30, visibility_mode: "touchscreen_only", passby_press: true),
        (name: "Stick", type: "TouchJoystick", radius: 90, knob_radius: 30,
         actions: ("l", "r", "u", "d"), deadzone: 0.1),
    ])"#;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let hud = tree.add_child(root, node);
    let jump = tree.get_node_from(hud, "Jump").unwrap();
    match &tree.node(jump).unwrap().kind {
        NodeKind::TouchScreenButton(b) => {
            assert_eq!(b.action.as_deref(), Some("jump"));
            assert_eq!(b.visibility, TouchVisibility::TouchscreenOnly);
            assert!(b.passby_press);
            assert_eq!(b.text, "A");
        }
        _ => panic!("wrong kind"),
    }
    let packed = PackedScene::pack(&tree, hud, ".").unwrap();
    let again = PackedScene::parse(&packed.to_ron().unwrap(), ".").unwrap();
    assert_eq!(again.root, packed.root);
    let stick = &packed.root.children[1];
    assert_eq!(stick.knob_radius, Some(30.0));
    assert_eq!(stick.deadzone, Some(0.1));
    assert_eq!(
        stick.actions,
        Some(("l".into(), "r".into(), "u".into(), "d".into()))
    );
}

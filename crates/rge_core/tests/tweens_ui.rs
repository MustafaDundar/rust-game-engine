//! Tween, Button and anchor behaviour.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;

type Log = Rc<RefCell<Vec<String>>>;

struct Recorder(Log);

impl Script for Recorder {
    fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, _args: &[Variant]) {
        self.0.borrow_mut().push(method.to_owned());
    }
}

fn pos(tree: &SceneTree, id: NodeId) -> Vec2 {
    tree.node(id).unwrap().transform.position
}

fn step(tree: &mut SceneTree, seconds: f32) {
    let frames = (seconds / 0.01).round() as u32;
    for _ in 0..frames {
        tree.process_step(0.01);
    }
}

#[test]
fn property_tween_moves_linearly_then_stops() {
    let mut tree = SceneTree::new();
    let n = tree.add_child(tree.root(), Node::node2d("N"));
    let id = tree
        .create_tween(n)
        .set_ease(Ease::In)
        .tween_property(n, "position", vec2(100.0, 0.0), 1.0)
        .id();
    step(&mut tree, 0.5);
    assert!((pos(&tree, n).x - 50.0).abs() < 1e-3, "{}", pos(&tree, n).x);
    step(&mut tree, 0.6);
    assert_eq!(pos(&tree, n).x, 100.0);
    assert!(!tree.is_tween_running(id));
}

#[test]
fn sequence_parallel_relative_and_callbacks() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    let n = tree.add_child(
        tree.root(),
        Node::circle("Ball", 5.0, Color::WHITE)
            .with_position(vec2(10.0, 10.0))
            .with_script(Recorder(log.clone())),
    );
    tree.create_tween(n)
        .tween_property(n, "position:x", 20.0, 0.5)
        .as_relative()
        .parallel()
        .tween_property(n, "modulate:a", 0.0, 0.5)
        .tween_interval(0.2)
        .tween_callback(n, "done")
        .tween_property(n, "scale", Vec2::splat(2.0), 0.3)
        .with_trans(Trans::Back)
        .with_ease(Ease::Out)
        .on_finished(n, "finished");

    step(&mut tree, 0.5);
    assert!((pos(&tree, n).x - 30.0).abs() < 1e-3, "relative: 10 + 20");
    let NodeKind::Circle2D { color, .. } = &tree.node(n).unwrap().kind else {
        unreachable!()
    };
    assert!(color.a.abs() < 1e-3, "faded out in parallel");
    assert!(log.borrow().is_empty(), "callback waits for the interval");

    step(&mut tree, 0.25);
    assert_eq!(*log.borrow(), ["done"]);
    step(&mut tree, 0.4);
    assert_eq!(tree.node(n).unwrap().transform.scale, Vec2::splat(2.0));
    assert_eq!(*log.borrow(), ["done", "finished"]);
}

#[test]
fn loops_and_infinite_tweens() {
    let mut tree = SceneTree::new();
    let n = tree.add_child(tree.root(), Node::node2d("Platform"));
    let twice = tree
        .create_tween(n)
        .tween_property(n, "position:y", 10.0, 0.1)
        .as_relative()
        .set_loops(2)
        .id();
    step(&mut tree, 0.5);
    assert!((pos(&tree, n).y - 20.0).abs() < 1e-3);
    assert!(!tree.is_tween_running(twice));

    let forever = tree
        .create_tween(n)
        .tween_property(n, "position:x", 100.0, 0.5)
        .tween_property(n, "position:x", 0.0, 0.5)
        .set_loops(0)
        .id();
    step(&mut tree, 5.25);
    assert!(tree.is_tween_running(forever));
    assert!(
        (pos(&tree, n).x - 50.0).abs() < 1.0,
        "half way through a loop: {}",
        pos(&tree, n).x
    );
}

#[test]
fn tweens_die_with_their_node() {
    let mut tree = SceneTree::new();
    let n = tree.add_child(tree.root(), Node::node2d("N"));
    let id = tree
        .create_tween(n)
        .tween_property(n, "rotation", 3.0, 1.0)
        .id();
    step(&mut tree, 0.1);
    tree.queue_free(n);
    step(&mut tree, 0.1);
    assert!(!tree.is_tween_running(id));
}

#[test]
fn buttons_emit_pressed_only_when_released_inside() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::canvas_layer("Ui", 1).with_child(
            Node::button("Play", "Play", vec2(100.0, 40.0))
                .with_position(vec2(50.0, 50.0))
                .with_script(Recorder(log.clone()))
                .with_connection(".", "pressed", "pressed")
                .with_connection(".", "mouse_entered", "enter"),
        ),
    );
    // A camera far away must not affect screen-space buttons.
    tree.add_child(
        tree.root(),
        Node::camera("Cam").with_position(vec2(5000.0, 5000.0)),
    );
    let click = |tree: &mut SceneTree, at: Vec2, release_at: Vec2| {
        tree.input.set_mouse_position(at);
        tree.input.press(MouseButton::Left);
        tree.process_step(0.016);
        tree.input.end_frame();
        tree.input.set_mouse_position(release_at);
        tree.input.release(MouseButton::Left);
        tree.process_step(0.016);
        tree.input.end_frame();
    };
    click(&mut tree, vec2(100.0, 70.0), vec2(100.0, 70.0));
    assert_eq!(*log.borrow(), ["enter", "pressed"]);
    // Dragging off before releasing cancels the press.
    click(&mut tree, vec2(100.0, 70.0), vec2(400.0, 400.0));
    assert_eq!(log.borrow().iter().filter(|m| *m == "pressed").count(), 1);
    // Clicking outside does nothing.
    click(&mut tree, vec2(10.0, 10.0), vec2(10.0, 10.0));
    assert_eq!(log.borrow().iter().filter(|m| *m == "pressed").count(), 1);
}

#[test]
fn buttons_draw_a_rect_and_centered_text() {
    let mut tree = SceneTree::new();
    tree.add_child(tree.root(), Node::button("B", "OK", vec2(100.0, 40.0)));
    let list = tree.draw_list();
    assert_eq!(list.items.len(), 3, "background + 2 glyphs");
    let glyphs = &list.items[1..];
    let left = glyphs[0].transform.translation.x;
    let right = glyphs[1].transform.translation.x + glyphs[1].transform.matrix2.x_axis.x;
    assert!(
        (((left + right) * 0.5) - 50.0).abs() < 2.0,
        "centered horizontally"
    );
}

#[test]
fn anchors_follow_the_window_size() {
    let mut tree = SceneTree::new();
    tree.set_viewport_size(vec2(800.0, 600.0));
    let label = tree.add_child(
        tree.root(),
        Node::canvas_layer("Hud", 1).with_child(
            Node::rect("BottomRight", vec2(10.0, 10.0), Color::WHITE)
                .with_anchor(vec2(1.0, 1.0))
                .with_position(vec2(-20.0, -20.0)),
        ),
    );
    let r = tree.get_node_from(label, "BottomRight").unwrap();
    assert_eq!(tree.global_transform(r).translation, vec2(780.0, 580.0));
    tree.set_viewport_size(vec2(1000.0, 700.0));
    tree.process_step(0.016);
    assert_eq!(tree.global_transform(r).translation, vec2(980.0, 680.0));
    assert_eq!(
        tree.draw_list().items[0].transform.translation,
        vec2(980.0, 680.0)
    );
}

#[test]
fn debug_overlay_toggles_with_f3_f4_and_draws_shapes() {
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::static_body(
            "Floor",
            Shape2D::Rect {
                size: vec2(100.0, 20.0),
            },
        )
        .with_position(vec2(50.0, 300.0)),
    );
    tree.add_child(
        tree.root(),
        Node::area("Coin", Shape2D::Circle { radius: 8.0 }),
    );
    tree.flush_ready();
    let base = tree.draw_list().items.len();
    assert_eq!(base, 0, "nothing visible without the overlay");

    tree.input.press(Key::F4);
    tree.process_step(0.016);
    tree.input.end_frame();
    let with_shapes = tree.draw_list().items.len();
    // Floor: fill + 4 edges. Coin: one circle.
    assert_eq!(with_shapes, 6);

    tree.input.release(Key::F4);
    tree.input.press(Key::F3);
    tree.process_step(0.016);
    let list = tree.draw_list();
    assert!(
        list.items.iter().any(|i| i.screen_space),
        "stats text is screen-space"
    );
    assert!(
        (tree.debug.fps() - 62.5).abs() < 1.0,
        "fps from frame time: {}",
        tree.debug.fps()
    );
}

#[test]
fn camera_nodes_follow_with_limits_after_process() {
    let mut tree = SceneTree::new();
    tree.set_viewport_size(vec2(800.0, 600.0));
    let mut cam = Camera::default();
    cam.set_limits(0.0, 0.0, 3000.0, 600.0);
    let player = tree.add_child(
        tree.root(),
        Node::node2d("Player")
            .with_position(vec2(100.0, 300.0))
            .with_child(Node::camera_with("Cam", cam)),
    );
    tree.process_step(0.016);
    // Clamped to the left limit: center x = 400.
    assert_eq!(tree.screen_to_world(vec2(400.0, 300.0)), vec2(400.0, 300.0));
    tree.node_mut(player).unwrap().transform.position.x = 1500.0;
    tree.process_step(0.016);
    assert_eq!(tree.screen_to_world(vec2(400.0, 300.0)).x, 1500.0);
    tree.shake_camera(20.0, 0.3);
    tree.process_step(0.016);
    assert_ne!(
        tree.screen_to_world(vec2(400.0, 300.0)),
        vec2(1500.0, 300.0),
        "shaking"
    );
}

#[test]
fn stretched_viewport_keeps_layout_and_maps_the_mouse() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    // Designed for 640x360 with black bars; shown in an 800x600 window on a 2x screen.
    tree.set_content_scale(
        ContentScale::canvas_items(640.0, 360.0).with_aspect(StretchAspect::Keep),
    );
    tree.set_window_size(vec2(1600.0, 1200.0), 2.0);
    assert_eq!(tree.viewport_size(), vec2(640.0, 360.0));
    let s = tree.stretch();
    assert_eq!(
        (s.screen_offset, s.screen_size),
        (vec2(0.0, 150.0), vec2(1600.0, 900.0))
    );

    let hud = tree.add_child(
        tree.root(),
        Node::canvas_layer("Hud", 1)
            .with_child(
                Node::rect("Corner", vec2(10.0, 10.0), Color::WHITE)
                    .with_anchor(vec2(1.0, 1.0))
                    .with_position(vec2(-20.0, -20.0)),
            )
            .with_child(
                Node::button("Play", "Play", vec2(100.0, 40.0))
                    .with_position(vec2(270.0, 160.0))
                    .with_script(Recorder(log.clone()))
                    .with_connection(".", "pressed", "pressed"),
            ),
    );
    let corner = tree.get_node_from(hud, "Corner").unwrap();
    tree.process_step(0.016);
    assert_eq!(
        tree.global_transform(corner).translation,
        vec2(620.0, 340.0)
    );

    // The button's center (320, 180) is the window's center in physical pixels.
    let at = tree.window_to_viewport(vec2(800.0, 600.0));
    assert_eq!(at, vec2(320.0, 180.0));
    tree.input.set_mouse_position(at);
    tree.input.press(MouseButton::Left);
    tree.process_step(0.016);
    tree.input.end_frame();
    tree.input.release(MouseButton::Left);
    tree.process_step(0.016);
    assert_eq!(*log.borrow(), ["pressed"]);

    // Turning stretching off again gives one unit per logical pixel, and the
    // mouse (reported by the OS in window pixels) is re-mapped.
    tree.set_mouse_window_position(vec2(800.0, 600.0));
    tree.set_content_scale(ContentScale::default());
    assert_eq!(tree.viewport_size(), vec2(800.0, 600.0));
    assert_eq!(tree.input.mouse_position(), vec2(400.0, 300.0));
}

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;

type Log = Rc<RefCell<Vec<String>>>;

/// Records every callback it receives into a shared log.
struct Recorder {
    log: Log,
}

impl Script for Recorder {
    fn ready(&mut self, ctx: &mut Ctx) {
        self.log.borrow_mut().push(format!("ready:{}", ctx.name()));
    }
    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        self.log
            .borrow_mut()
            .push(format!("{}:{method}:{:?}", ctx.name(), args.first()));
    }
    fn exit_tree(&mut self, ctx: &mut Ctx) {
        self.log.borrow_mut().push(format!("exit:{}", ctx.name()));
    }
}

fn rec(log: &Log) -> Recorder {
    Recorder { log: log.clone() }
}

#[test]
fn ready_runs_children_first() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::node("Main")
            .with_script(rec(&log))
            .with_child(Node::node("A").with_script(rec(&log)))
            .with_child(Node::node("B").with_script(rec(&log))),
    );
    tree.flush_ready();
    assert_eq!(*log.borrow(), ["ready:A", "ready:B", "ready:Main"]);
}

#[test]
fn paths_and_unique_names() {
    let mut tree = SceneTree::new();
    let main = tree.add_child(
        tree.root(),
        Node::node2d("Main").with_child(Node::node2d("Player").with_child(Node::node2d("Gun"))),
    );
    let coin1 = tree.add_child(main, Node::node2d("Coin"));
    let coin2 = tree.add_child(main, Node::node2d("Coin"));

    let gun = tree.get_node("Main/Player/Gun").unwrap();
    assert_eq!(tree.get_node_from(gun, "../.."), Some(main));
    assert_eq!(tree.get_node_from(gun, "/root/Main/Coin"), Some(coin1));
    assert_eq!(tree.node(coin2).unwrap().name, "Coin2");
    assert_eq!(tree.path_of(gun), "/root/Main/Player/Gun");
    assert!(tree.get_node("Main/Nope").is_none());
}

#[test]
fn global_transform_inherits_from_2d_parents_only() {
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::node2d("A")
            .with_position(vec2(10.0, 0.0))
            .with_scale(Vec2::splat(2.0))
            .with_child(Node::node2d("B").with_position(vec2(5.0, 5.0)))
            .with_child(
                Node::node("Plain").with_child(Node::node2d("C").with_position(vec2(1.0, 1.0))),
            ),
    );
    let b = tree.get_node("A/B").unwrap();
    let c = tree.get_node("A/Plain/C").unwrap();
    assert_eq!(tree.global_transform(b).translation, vec2(20.0, 10.0));
    // A plain Node breaks the transform chain, like in Godot.
    assert_eq!(tree.global_transform(c).translation, vec2(1.0, 1.0));
    assert_eq!(tree.node(b).unwrap().global_position(), vec2(20.0, 10.0));
}

#[test]
fn signals_are_delivered_and_disconnected() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    let button = tree.add_child(tree.root(), Node::node("Button"));
    let ui = tree.add_child(tree.root(), Node::node("Ui").with_script(rec(&log)));
    tree.flush_ready();
    log.borrow_mut().clear();

    tree.connect(button, "pressed", ui, "on_pressed");
    tree.emit_signal(button, "pressed", [Variant::from(7)]);
    tree.flush_signals();
    assert_eq!(*log.borrow(), ["Ui:on_pressed:Some(Int(7))"]);

    tree.disconnect(button, "pressed", ui, "on_pressed");
    tree.emit_signal(button, "pressed", []);
    tree.flush_signals();
    assert_eq!(log.borrow().len(), 1);
}

#[test]
fn builder_connections_resolve_relative_paths() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::node("Main")
            .with_script(rec(&log))
            .with_child(Node::timer("Tick", 0.5, true, true))
            .with_connection("Tick", "timeout", "on_tick"),
    );
    tree.process_step(0.3);
    assert!(!log.borrow().iter().any(|l| l.contains("on_tick")));
    tree.process_step(0.3);
    assert!(log.borrow().iter().any(|l| l == "Main:on_tick:None"));
    // One-shot timer does not fire again.
    let before = log.borrow().len();
    tree.process_step(1.0);
    assert_eq!(log.borrow().len(), before);
}

#[test]
fn queue_free_removes_subtree_and_connections() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    let enemy = tree.add_child(
        tree.root(),
        Node::node("Enemy")
            .with_script(rec(&log))
            .with_child(Node::node("Weapon").with_script(rec(&log))),
    );
    let weapon = tree.get_node("Enemy/Weapon").unwrap();
    let hud = tree.add_child(tree.root(), Node::node("Hud").with_script(rec(&log)));
    tree.connect(enemy, "died", hud, "on_died");
    tree.flush_ready();
    log.borrow_mut().clear();

    tree.queue_free(enemy);
    assert!(tree.is_alive(enemy), "freeing is deferred");
    tree.process_step(0.016);
    assert!(!tree.is_alive(enemy) && !tree.is_alive(weapon));
    assert_eq!(*log.borrow(), ["exit:Weapon", "exit:Enemy"]);
    assert!(!tree.is_connected(enemy, "died", hud, "on_died"));

    // The freed slot gets reused, but the old id stays dead.
    let fresh = tree.add_child(tree.root(), Node::node("Fresh"));
    assert!(tree.is_alive(fresh));
    assert!(!tree.is_alive(enemy));
    assert_eq!(tree.node_count(), 3); // root, Hud, Fresh
}

#[test]
fn areas_emit_entered_and_exited() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    let player = tree.add_child(
        tree.root(),
        Node::area("Player", Shape2D::Circle { radius: 10.0 })
            .with_script(rec(&log))
            .with_connection(".", "area_entered", "hit")
            .with_connection(".", "area_exited", "left"),
    );
    let coin = tree.add_child(
        tree.root(),
        Node::area(
            "Coin",
            Shape2D::Rect {
                size: vec2(10.0, 10.0),
            },
        )
        .with_position(vec2(100.0, 0.0)),
    );
    tree.physics_step(1.0 / 60.0);
    assert!(log.borrow().iter().all(|l| !l.contains("hit")));

    tree.node_mut(player).unwrap().transform.position = vec2(92.0, 0.0);
    tree.physics_step(1.0 / 60.0);
    assert!(
        log.borrow()
            .iter()
            .any(|l| l == &format!("Player:hit:Some(Node({coin:?}))"))
    );
    assert_eq!(tree.get_overlapping_areas(player), vec![coin]);

    tree.node_mut(player).unwrap().transform.position = vec2(0.0, 0.0);
    tree.physics_step(1.0 / 60.0);
    assert!(log.borrow().iter().any(|l| l.starts_with("Player:left")));
}

/// A script that moves with input and counts frames.
struct Mover {
    speed: f32,
    frames: u32,
}

impl Script for Mover {
    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let dir = ctx
            .input()
            .get_vector("ui_left", "ui_right", "ui_up", "ui_down");
        ctx.translate(dir * self.speed * delta);
        self.frames += 1;
    }
}

#[test]
fn scripts_move_nodes_with_input_and_can_be_downcast() {
    let mut tree = SceneTree::new();
    let p = tree.add_child(
        tree.root(),
        Node::node2d("P").with_script(Mover {
            speed: 60.0,
            frames: 0,
        }),
    );
    tree.input.press(Key::Right);
    for _ in 0..60 {
        tree.physics_step(1.0 / 60.0);
    }
    let pos = tree.node(p).unwrap().transform.position;
    assert!((pos.x - 60.0).abs() < 1e-3, "moved {pos}");
    assert_eq!(tree.script_mut::<Mover>(p).unwrap().frames, 60);
}

#[test]
fn draw_list_sorts_by_z_and_skips_hidden() {
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::node2d("World")
            .with_child(Node::rect("Top", vec2(10.0, 10.0), Color::RED).with_z_index(5))
            .with_child(Node::circle("Ball", 4.0, Color::WHITE))
            .with_child(
                Node::node2d("Hidden")
                    .with_visible(false)
                    .with_child(Node::rect("Inner", vec2(1.0, 1.0), Color::BLUE)),
            ),
    );
    let list = tree.draw_list();
    assert_eq!(list.items.len(), 2);
    assert_eq!(list.items[0].color, Color::WHITE);
    assert_eq!(list.items[1].z, 5);
}

#[test]
fn camera_controls_view() {
    let mut tree = SceneTree::new();
    tree.set_viewport_size(vec2(800.0, 600.0));
    assert_eq!(tree.screen_to_world(vec2(0.0, 0.0)), vec2(0.0, 0.0));
    tree.add_child(
        tree.root(),
        Node::camera("Cam").with_position(vec2(1000.0, 1000.0)),
    );
    assert_eq!(
        tree.screen_to_world(vec2(400.0, 300.0)),
        vec2(1000.0, 1000.0)
    );
    assert_eq!(tree.draw_list().camera_center, vec2(1000.0, 1000.0));
}

#[test]
fn builder_connections_can_point_at_later_siblings() {
    let log: Log = Default::default();
    let mut tree = SceneTree::new();
    tree.add_child(
        tree.root(),
        Node::node("Main").with_children([
            Node::node("Listener")
                .with_script(rec(&log))
                .with_connection("../Button", "pressed", "on_pressed"),
            Node::node("Button"),
        ]),
    );
    let button = tree.get_node("Main/Button").unwrap();
    tree.emit_signal(button, "pressed", []);
    tree.flush_signals();
    assert!(log.borrow().iter().any(|l| l == "Listener:on_pressed:None"));
}

/// Regression: with frames faster than physics, a jump pressed on a frame that has
/// no physics tick used to be lost (the "just pressed" flag was cleared first).
#[test]
fn just_pressed_reaches_physics_even_when_frames_outrun_ticks() {
    struct Jumper {
        jumps: u32,
        frame_presses: u32,
    }
    impl Script for Jumper {
        fn physics_process(&mut self, ctx: &mut Ctx, _delta: f32) {
            if ctx.input().is_action_just_pressed("ui_accept") {
                self.jumps += 1;
            }
        }
        fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
            if ctx.input().is_action_just_pressed("ui_accept") {
                self.frame_presses += 1;
            }
        }
    }
    let mut tree = SceneTree::new();
    let j = tree.add_child(
        tree.root(),
        Node::node("J").with_script(Jumper {
            jumps: 0,
            frame_presses: 0,
        }),
    );
    // Frame 1: key goes down, no physics tick this frame (240 Hz screen).
    tree.input.press(Key::Space);
    tree.process_step(1.0 / 240.0);
    tree.input.end_frame();
    // Frame 2: the key is released again before any tick (a quick tap).
    tree.input.release(Key::Space);
    tree.process_step(1.0 / 240.0);
    tree.input.end_frame();
    // Frame 3 finally has two physics ticks: only the first one sees the press.
    tree.physics_step(1.0 / 60.0);
    tree.physics_step(1.0 / 60.0);
    tree.process_step(1.0 / 240.0);
    tree.input.end_frame();
    let s = tree.script_mut::<Jumper>(j).unwrap();
    assert_eq!(s.jumps, 1, "the tap reached physics exactly once");
    assert_eq!(s.frame_presses, 1, "and process saw it exactly once");
}

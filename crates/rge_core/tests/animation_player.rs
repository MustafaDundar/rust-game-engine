//! AnimationPlayer: keyframe tracks, loops, signals, queues and scene files.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{Animation, AnimationPlayer, Interpolation, Keyframe, LoopMode, UpdateMode};

type Log = Rc<RefCell<Vec<String>>>;

/// Records signals and method-track calls with their arguments.
struct Recorder(Log);

impl Script for Recorder {
    fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let args: Vec<String> = args
            .iter()
            .map(|a| a.as_str().unwrap_or("?").to_owned())
            .collect();
        self.0.borrow_mut().push(if args.is_empty() {
            method.to_owned()
        } else {
            format!("{method}({})", args.join(","))
        });
    }
}

const DT: f32 = 0.25;

/// Hero (with a recorder script) > Body (rect) and Anim (the player).
fn setup(player: AnimationPlayer) -> (SceneTree, NodeId, NodeId, Log) {
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let hero = tree.add_child(
        root,
        Node::node2d("Hero")
            .with_script(Recorder(log.clone()))
            .with_child(Node::rect("Body", vec2(10.0, 10.0), Color::WHITE))
            .with_child(Node::animation_player("Anim", player)),
    );
    tree.flush_ready();
    let anim = tree.get_node_from(hero, "Anim").unwrap();
    let body = tree.get_node_from(hero, "Body").unwrap();
    for signal in [
        "animation_started",
        "animation_finished",
        "animation_changed",
        "current_animation_changed",
    ] {
        tree.connect(anim, signal, hero, signal);
    }
    (tree, anim, body, log)
}

fn x(tree: &SceneTree, id: NodeId) -> f32 {
    tree.node(id).unwrap().transform.position.x
}

fn slide() -> Animation {
    Animation::new(1.0).value_track("Body:position:x", [(0.0, 0.0), (1.0, 100.0)])
}

#[test]
fn value_tracks_play_and_finish() {
    let (mut tree, anim, body, log) =
        setup(AnimationPlayer::new().with_animation("slide", slide()));
    tree.play_animation(anim, "slide");
    let p = tree.animation_player(anim).unwrap();
    assert!(p.is_playing());
    assert_eq!(p.current_animation(), Some("slide"));

    // Like Godot, the first frame shows the start without advancing.
    tree.process_step(DT);
    assert_eq!(x(&tree, body), 0.0);
    let mut xs = Vec::new();
    for _ in 0..5 {
        tree.process_step(DT);
        xs.push(x(&tree, body));
    }
    assert_eq!(xs, [25.0, 50.0, 75.0, 100.0, 100.0]);
    let p = tree.animation_player(anim).unwrap();
    assert!(!p.is_playing());
    assert_eq!(p.current_animation(), None);
    assert_eq!(p.assigned_animation(), Some("slide"));
    assert_eq!(
        *log.borrow(),
        [
            "current_animation_changed(slide)",
            "animation_started(slide)",
            "animation_finished(slide)",
            "current_animation_changed()",
        ]
    );

    // Playing again after the end restarts it.
    log.borrow_mut().clear();
    tree.play_animation(anim, "slide");
    tree.process_step(DT);
    tree.process_step(DT);
    assert_eq!(x(&tree, body), 25.0);
    assert_eq!(*log.borrow(), ["animation_started(slide)"]);
}

#[test]
fn loops_ping_pong_and_backwards() {
    let player = AnimationPlayer::new()
        .with_animation("loop", slide().with_loop(LoopMode::Linear))
        .with_animation("pong", slide().with_loop(LoopMode::PingPong));
    let (mut tree, anim, body, log) = setup(player);

    tree.play_animation(anim, "loop");
    let mut xs = Vec::new();
    for _ in 0..7 {
        tree.process_step(DT);
        xs.push(x(&tree, body));
    }
    // A linear loop wraps from the last key back to the first: 1.0 is 0.0 again.
    assert_eq!(xs, [0.0, 25.0, 50.0, 75.0, 0.0, 25.0, 50.0]);
    assert!(tree.animation_player(anim).unwrap().is_playing());

    tree.play_animation(anim, "pong");
    let mut xs = Vec::new();
    for _ in 0..9 {
        tree.process_step(DT);
        xs.push(x(&tree, body));
    }
    assert_eq!(xs, [0.0, 25.0, 50.0, 75.0, 100.0, 75.0, 50.0, 25.0, 0.0]);
    assert!(
        !log.borrow()
            .iter()
            .any(|l| l.starts_with("animation_finished"))
    );

    tree.animation_play_backwards(anim, "loop");
    tree.animation_stop(anim, true);
    tree.animation_play_custom(anim, "loop", 1.0, false);
    let mut xs = Vec::new();
    for _ in 0..3 {
        tree.process_step(DT);
        xs.push(x(&tree, body));
    }
    assert_eq!(xs, [0.0, 25.0, 50.0]);
    tree.animation_play_backwards(anim, "slide_missing");
    // Backwards from the end of the non-looping one.
    let player = tree.animation_player_mut(anim).unwrap();
    player.add_animation("slide", slide());
    tree.animation_play_backwards(anim, "slide");
    let mut xs = Vec::new();
    for _ in 0..6 {
        tree.process_step(DT);
        xs.push(x(&tree, body));
    }
    assert_eq!(xs, [100.0, 75.0, 50.0, 25.0, 0.0, 0.0]);
    assert!(log.borrow().last().unwrap() == "current_animation_changed()");
}

#[test]
fn pause_resume_seek_and_stop() {
    let (mut tree, anim, body, _log) =
        setup(AnimationPlayer::new().with_animation("slide", slide()));
    tree.play_animation(anim, "slide");
    for _ in 0..3 {
        tree.process_step(DT);
    }
    assert_eq!(x(&tree, body), 50.0);
    tree.animation_pause(anim);
    tree.process_step(DT);
    assert_eq!(x(&tree, body), 50.0);
    assert_eq!(
        tree.animation_player(anim).unwrap().current_animation(),
        Some("slide")
    );
    // play("") resumes where it paused.
    tree.animation_play_custom(anim, "", 1.0, false);
    tree.process_step(DT); // start frame: no advance
    tree.process_step(DT);
    assert_eq!(x(&tree, body), 75.0);

    tree.animation_seek(anim, 0.1, true);
    assert_eq!(x(&tree, body), 10.0);
    tree.animation_seek(anim, 0.9, false);
    assert_eq!(
        x(&tree, body),
        10.0,
        "without update the nodes change on the next frame"
    );

    // stop() rewinds and shows the first frame; stop(keep_state) leaves nodes alone.
    tree.process_step(DT);
    tree.animation_stop(anim, true);
    assert_eq!(x(&tree, body), 100.0);
    assert_eq!(
        tree.animation_player(anim)
            .unwrap()
            .current_animation_position(),
        0.0
    );
    tree.play_animation(anim, "slide");
    tree.process_step(DT);
    tree.process_step(DT);
    tree.animation_stop(anim, false);
    assert_eq!(x(&tree, body), 0.0);
    assert!(!tree.animation_player(anim).unwrap().is_playing());
}

#[test]
fn queues_next_and_method_tracks() {
    let jump = Animation::new(0.5)
        .value_track("Body:position:x", [(0.0, 0.0), (0.5, 50.0)])
        .method_track(".", [(0.0, "on_takeoff"), (0.5, "on_land")]);
    let player = AnimationPlayer::new()
        .with_animation("jump", jump)
        .with_animation("slide", slide());
    let (mut tree, anim, body, log) = setup(player);

    tree.play_animation(anim, "jump");
    tree.animation_player_mut(anim).unwrap().queue("slide");
    for _ in 0..4 {
        tree.process_step(DT);
    }
    // jump: start frame (takeoff), 0.25, 0.5 (land, finished → slide starts),
    // then slide's start frame.
    assert_eq!(x(&tree, body), 0.0);
    assert_eq!(
        *log.borrow(),
        [
            "current_animation_changed(jump)",
            "animation_started(jump)",
            "on_takeoff",
            "on_land",
            "animation_finished(jump)",
            "current_animation_changed(slide)",
            "animation_started(slide)",
            "animation_changed(jump,slide)",
        ]
    );
    tree.process_step(DT);
    assert_eq!(x(&tree, body), 25.0);

    // set_next chains animations every time.
    log.borrow_mut().clear();
    tree.animation_player_mut(anim)
        .unwrap()
        .set_next("jump", "slide");
    tree.play_animation(anim, "jump");
    assert_eq!(
        tree.animation_player(anim)
            .unwrap()
            .queued()
            .collect::<Vec<_>>(),
        ["slide"]
    );
    // Method keys fire once per loop pass, including at the loop seam.
    let tick = Animation::new(1.0)
        .with_loop(LoopMode::Linear)
        .method_track(".", [(0.0, "tick")]);
    tree.animation_player_mut(anim)
        .unwrap()
        .add_animation("tick", tick);
    tree.play_animation(anim, "tick");
    log.borrow_mut().clear();
    for _ in 0..9 {
        tree.process_step(DT);
    }
    let ticks = log.borrow().iter().filter(|l| *l == "tick").count();
    assert_eq!(ticks, 3, "{:?}", log.borrow());
}

#[test]
fn interpolation_update_modes_and_easing() {
    let anim = Animation::new(1.0)
        .value_track("Body:position:x", [(0.0, 0.0), (1.0, 100.0)])
        .with_update(UpdateMode::Discrete)
        .value_track_keys(
            "Body:position:y",
            [
                Keyframe::new(0.0, 0.0).with_transition(2.0),
                Keyframe::new(1.0, 100.0),
            ],
        )
        .value_track("Body:modulate", [(0.0, Color::WHITE), (1.0, Color::BLACK)])
        .with_interpolation(Interpolation::Nearest);
    let (mut tree, player, body, _log) = setup(AnimationPlayer::new().with_animation("a", anim));
    tree.play_animation(player, "a");
    tree.process_step(DT);
    tree.process_step(DT);
    tree.process_step(DT);
    let n = tree.node(body).unwrap();
    assert_eq!(
        n.transform.position.x, 0.0,
        "discrete holds the previous key"
    );
    assert_eq!(
        n.transform.position.y, 25.0,
        "ease-in curve 2.0: 0.5² = 0.25"
    );
    let NodeKind::ColorRect { color, .. } = n.kind else {
        panic!()
    };
    assert_eq!(color, Color::BLACK, "nearest key at 0.5 rounds up");
}

#[test]
fn autoplay_manual_and_physics_processing() {
    let player = AnimationPlayer::new()
        .with_animation("slide", slide())
        .with_autoplay("slide");
    let (mut tree, anim, body, _log) = setup(player);
    tree.process_step(DT);
    tree.process_step(DT);
    assert_eq!(
        x(&tree, body),
        25.0,
        "autoplay starts on the first processed frame"
    );

    tree.animation_player_mut(anim).unwrap().process_callback = rge_core::AnimationProcess::Manual;
    tree.process_step(DT);
    assert_eq!(x(&tree, body), 25.0);
    tree.advance_animation(anim, 0.5);
    assert_eq!(x(&tree, body), 75.0);

    tree.animation_player_mut(anim).unwrap().process_callback = rge_core::AnimationProcess::Physics;
    tree.process_step(DT);
    assert_eq!(x(&tree, body), 75.0);
    tree.physics_step(DT);
    assert_eq!(x(&tree, body), 100.0);

    // speed_scale makes everything faster.
    let p = tree.animation_player_mut(anim).unwrap();
    p.process_callback = rge_core::AnimationProcess::Idle;
    p.speed_scale = 2.0;
    tree.play_animation(anim, "slide");
    tree.process_step(DT);
    tree.process_step(DT);
    assert_eq!(x(&tree, body), 50.0);
}

#[cfg(feature = "scene")]
#[test]
fn animation_players_load_and_save_in_scene_files() {
    use rge_core::PackedScene;
    let text = r##"(
        name: "Coin", type: "Node2D",
        children: [
            (name: "Body", type: "ColorRect", size: (10, 10), color: "#ffffff"),
            (name: "Anim", type: "AnimationPlayer", autoplay: "spin",
             library: {
                "spin": (length: 1.0, loop_mode: Linear, tracks: [
                    (path: "Body:position:y", keys: [(0, 0), (0.5, -8, 0.5), (1, 0)],
                     interpolation: Cubic),
                    (path: "Body:scale", keys: [(0, (1, 1)), (0.5, (1.5, 1.5))]),
                    (path: "Body:modulate", keys: [(0, "#ffffff"), (1, (1, 0, 0))], update: Discrete),
                    (path: ".", calls: [(0.5, "on_top")]),
                ]),
             }),
        ],
    )"##;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let coin = tree.add_child(root, node);
    tree.flush_ready();
    let anim = tree.get_node_from(coin, "Anim").unwrap();
    let body = tree.get_node_from(coin, "Body").unwrap();
    let p = tree.animation_player(anim).unwrap();
    assert_eq!(p.autoplay.as_deref(), Some("spin"));
    let spin = p.animation("spin").unwrap();
    assert_eq!(
        (spin.length, spin.loop_mode, spin.tracks.len()),
        (1.0, LoopMode::Linear, 4)
    );
    for _ in 0..3 {
        tree.process_step(0.25);
    }
    assert_eq!(tree.node(body).unwrap().transform.scale, vec2(1.5, 1.5));

    let saved = PackedScene::pack(&tree, coin, ".")
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "autoplay: \"spin\"",
        "loop_mode: Linear",
        "interpolation: Cubic",
        "update: Discrete",
        "(0.5, -8.0, 0.5)",
        "calls: [",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
    // The saved file loads back to the same animation.
    let again = PackedScene::parse(&saved, ".").unwrap();
    let node = again.instantiate(&mut tree).unwrap();
    let copy = tree.add_child(root, node);
    tree.flush_ready();
    let anim2 = tree.get_node_from(copy, "Anim").unwrap();
    assert_eq!(
        tree.animation_player(anim2).unwrap().animation("spin"),
        tree.animation_player(anim).unwrap().animation("spin")
    );

    let bad = PackedScene::parse(
        r#"(name: "A", type: "AnimationPlayer", library: {"x": (length: 1, tracks: [(path: "B:sizes", keys: [(0, 1)])])})"#,
        ".",
    )
    .unwrap();
    let Err(err) = bad.instantiate(&mut tree) else {
        panic!("bad track loaded")
    };
    let err = err.to_string();
    assert!(err.contains("not an animatable property"), "{err}");
}

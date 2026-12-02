//! AnimationTree: blend spaces, state machines, travel, cross-fades and scene files.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{AnimationProcess, BlendSpaceMode, LoopMode, SwitchMode, SyncMode};

type Log = Rc<RefCell<Vec<String>>>;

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

const DT: f32 = 0.1;

/// Hero (recorder script) > Body (rect at x = 0, rotation 0.3) and Tree.
fn setup(tree_res: AnimationTree) -> (SceneTree, NodeId, NodeId, Log) {
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let body = Node::rect("Body", vec2(10.0, 10.0), Color::WHITE).with_rotation(0.3);
    let hero = tree.add_child(
        root,
        Node::node2d("Hero")
            .with_script(Recorder(log.clone()))
            .with_child(body)
            .with_child(Node::animation_tree(
                "Tree",
                tree_res.with_process_callback(AnimationProcess::Manual),
            )),
    );
    tree.flush_ready();
    let t = tree.get_node_from(hero, "Tree").unwrap();
    let body = tree.get_node_from(hero, "Body").unwrap();
    for signal in [
        "animation_started",
        "animation_finished",
        "state_started",
        "state_finished",
    ] {
        tree.connect(t, signal, hero, signal);
    }
    (tree, t, body, log)
}

fn step(tree: &mut SceneTree, t: NodeId, n: usize) {
    for _ in 0..n {
        tree.advance_animation_tree(t, DT);
        tree.process_step(0.0);
    }
}

fn x(tree: &SceneTree, id: NodeId) -> f32 {
    tree.node(id).unwrap().transform.position.x
}

fn rot(tree: &SceneTree, id: NodeId) -> f32 {
    tree.node(id).unwrap().transform.rotation
}

/// An animation holding `Body:position:x` at `value`.
fn hold(value: f32, length: f32) -> Animation {
    Animation::new(length)
        .with_loop(LoopMode::Linear)
        .value_track("Body:position:x", [(0.0, value), (length, value)])
}

/// `Body:position:x` from 0 to 100 over one second.
fn slide() -> Animation {
    Animation::new(1.0).value_track("Body:position:x", [(0.0, 0.0), (1.0, 100.0)])
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn library(t: AnimationTree) -> AnimationTree {
    t.with_animation("idle", hold(0.0, 1.0))
        .with_animation("walk", hold(100.0, 1.0))
        .with_animation("run", hold(200.0, 0.5))
}

#[test]
fn blend_space_1d_interpolates_by_blend_position() {
    let bs = BlendSpace1D::new(0.0, 2.0)
        .with_point("idle", 0.0)
        .with_point("walk", 1.0)
        .with_point("run", 2.0);
    assert_eq!(bs.weights(0.25), vec![0.75, 0.25, 0.0]);
    let (mut tree, t, body, _) = setup(library(AnimationTree::new(bs)));
    for (pos, want) in [(0.5, 50.0), (1.5, 150.0), (-1.0, 0.0), (5.0, 200.0)] {
        tree.animation_tree_mut(t)
            .unwrap()
            .set("parameters/blend_position", pos);
        step(&mut tree, t, 1);
        assert!(close(x(&tree, body), want), "{pos}: {}", x(&tree, body));
    }
}

#[test]
fn discrete_blend_space_and_cyclic_sync() {
    let bs = BlendSpace1D::new(0.0, 2.0)
        .with_point("idle", 0.0)
        .with_point("walk", 1.0)
        .with_blend_mode(BlendSpaceMode::Discrete);
    let (mut tree, t, body, _) = setup(library(AnimationTree::new(bs)));
    tree.animation_tree_mut(t)
        .unwrap()
        .set("blend_position", 0.7);
    step(&mut tree, t, 1);
    assert_eq!(x(&tree, body), 100.0);

    // Cyclic: walk (1 s) and run (0.5 s) stay in phase.
    let bs = BlendSpace1D::new(0.0, 1.0)
        .with_point("walk", 0.0)
        .with_point("run", 1.0)
        .with_sync_mode(SyncMode::CyclicMutable);
    let (mut tree, t, _, _) = setup(library(AnimationTree::new(bs)));
    tree.animation_tree_mut(t)
        .unwrap()
        .set("blend_position", 0.5);
    step(&mut tree, t, 4);
    let at = tree.animation_tree(t).unwrap();
    let walk = at.get("walk/current_position").as_float().unwrap() as f32;
    let run = at.get("run/current_position").as_float().unwrap() as f32;
    assert!(walk > 0.0 && close(walk / 1.0, run / 0.5), "{walk} {run}");
}

#[test]
fn blend_space_2d_triangulates_and_blends() {
    let bs = BlendSpace2D::default()
        .with_point("idle", Vec2::ZERO)
        .with_point("walk", vec2(1.0, 0.0))
        .with_point("run", vec2(0.0, 1.0));
    assert_eq!(bs.triangles.len(), 1);
    let w = bs.weights(vec2(0.25, 0.25));
    assert!(
        close(w[0], 0.5) && close(w[1], 0.25) && close(w[2], 0.25),
        "{w:?}"
    );
    // Outside, the closest edge is used.
    let w = bs.weights(vec2(2.0, 0.0));
    assert!(close(w[1], 1.0), "{w:?}");

    let (mut tree, t, body, _) = setup(library(AnimationTree::new(bs)));
    tree.animation_tree_mut(t)
        .unwrap()
        .set("blend_position", vec2(0.5, 0.5));
    step(&mut tree, t, 1);
    // 0.5 × walk (100) + 0.5 × run (200).
    assert!(close(x(&tree, body), 150.0), "{}", x(&tree, body));
}

fn machine() -> StateMachine {
    StateMachine::new()
        .with_state("Idle", AnimationNode::animation("idle"))
        .with_state("Walk", AnimationNode::animation("walk"))
        .with_state("Attack", AnimationNode::animation("attack"))
        .with_transition("Start", "Idle", StateMachineTransition::auto())
        .with_transition(
            "Idle",
            "Walk",
            StateMachineTransition::new()
                .with_condition("moving")
                .with_xfade(0.5),
        )
        .with_transition("Walk", "Idle", StateMachineTransition::new())
        .with_transition("Idle", "Attack", StateMachineTransition::new())
        .with_transition("Attack", "Idle", StateMachineTransition::at_end())
}

fn attack() -> Animation {
    Animation::new(0.5)
        .value_track("Body:rotation", [(0.0, 1.0), (0.5, 2.0)])
        .method_track(".", [(0.2, "on_hit")])
}

#[test]
fn state_machine_conditions_and_cross_fade() {
    let (mut tree, t, body, log) =
        setup(library(AnimationTree::new(machine())).with_animation("attack", attack()));
    step(&mut tree, t, 1);
    let at = tree.animation_tree(t).unwrap();
    assert_eq!(at.playback("").unwrap().current_node(), "Idle");
    assert_eq!(x(&tree, body), 0.0);
    // Deterministic: the rotation the attack animates rests at its initial value.
    assert!(close(rot(&tree, body), 0.3));
    assert_eq!(
        *log.borrow(),
        [
            "state_started(Start,)",
            "state_finished(Start,)",
            "state_started(Idle,)"
        ]
    );
    log.borrow_mut().clear();

    tree.animation_tree_mut(t)
        .unwrap()
        .set("parameters/conditions/moving", true);
    step(&mut tree, t, 1);
    let pb = tree.animation_tree(t).unwrap().playback("").unwrap();
    assert_eq!(pb.current_node(), "Walk");
    assert_eq!(pb.fading_from_node(), "Idle");
    step(&mut tree, t, 2);
    // Two frames into the half-second fade: 0.4 of walk.
    assert!(close(x(&tree, body), 40.0), "{}", x(&tree, body));
    step(&mut tree, t, 3);
    assert!(close(x(&tree, body), 100.0));
    assert_eq!(
        *log.borrow(),
        ["state_started(Walk,)", "state_finished(Idle,)"]
    );
}

#[test]
fn travel_follows_routes_and_at_end_returns() {
    let (mut tree, t, body, log) =
        setup(library(AnimationTree::new(machine())).with_animation("attack", attack()));
    step(&mut tree, t, 1);
    log.borrow_mut().clear();
    tree.animation_tree_mut(t)
        .unwrap()
        .playback_mut("")
        .travel("Attack");
    // Like Godot, the transition is taken at the end of the frame and the
    // new state plays from the next one.
    step(&mut tree, t, 1);
    assert_eq!(
        tree.animation_tree(t)
            .unwrap()
            .playback("")
            .unwrap()
            .current_node(),
        "Attack"
    );
    assert!(close(rot(&tree, body), 0.3));
    step(&mut tree, t, 1);
    assert!(close(rot(&tree, body), 1.0));
    step(&mut tree, t, 3);
    assert!(close(rot(&tree, body), 1.6));
    // The method key at 0.2 fired once.
    assert_eq!(log.borrow().iter().filter(|l| *l == "on_hit").count(), 1);
    step(&mut tree, t, 3);
    let pb = tree.animation_tree(t).unwrap().playback("").unwrap();
    assert_eq!(pb.current_node(), "Idle");
    assert!(close(rot(&tree, body), 0.3));
    let l = log.borrow();
    assert!(l.contains(&"animation_started(attack)".to_owned()), "{l:?}");
    assert!(
        l.contains(&"animation_finished(attack)".to_owned()),
        "{l:?}"
    );
    drop(l);

    // Walk -> Attack has no transition, but Walk -> Idle -> Attack does.
    let at = tree.animation_tree_mut(t).unwrap();
    at.playback_mut("").start("Walk", true);
    step(&mut tree, t, 1);
    let at = tree.animation_tree_mut(t).unwrap();
    at.playback_mut("").travel("Attack");
    step(&mut tree, t, 1);
    assert_eq!(
        tree.animation_tree(t)
            .unwrap()
            .playback("")
            .unwrap()
            .current_node(),
        "Attack"
    );
}

#[test]
fn travel_without_route_teleports() {
    let sm = StateMachine::new()
        .with_state("A", AnimationNode::animation("idle"))
        .with_state("B", AnimationNode::animation("walk"))
        .with_transition("Start", "A", StateMachineTransition::auto());
    let (mut tree, t, body, _) = setup(library(AnimationTree::new(sm)));
    step(&mut tree, t, 1);
    tree.animation_tree_mut(t)
        .unwrap()
        .playback_mut("")
        .travel("B");
    step(&mut tree, t, 1);
    assert_eq!(x(&tree, body), 100.0);
    let pb = tree.animation_tree(t).unwrap().playback("").unwrap();
    assert_eq!(pb.current_node(), "B");
    assert!(pb.travel_path().is_empty());
}

#[test]
fn sync_switch_keeps_position_and_priority_picks() {
    let sm = StateMachine::new()
        .with_state("A", AnimationNode::animation("slide"))
        .with_state("B", AnimationNode::animation("slide2"))
        .with_state("C", AnimationNode::animation("idle"))
        .with_transition("Start", "A", StateMachineTransition::auto())
        .with_transition(
            "A",
            "B",
            StateMachineTransition::new()
                .with_condition("go")
                .with_switch_mode(SwitchMode::Sync)
                .with_reset(false)
                .with_priority(1),
        )
        .with_transition(
            "A",
            "C",
            StateMachineTransition::new()
                .with_condition("go")
                .with_priority(2),
        );
    let (mut tree, t, body, _) = setup(
        AnimationTree::new(sm)
            .with_animation("slide", slide())
            .with_animation("idle", hold(0.0, 1.0))
            .with_animation(
                "slide2",
                Animation::new(1.0).value_track("Body:position:x", [(0.0, 0.0), (1.0, 50.0)]),
            ),
    );
    step(&mut tree, t, 5);
    assert!(close(x(&tree, body), 40.0), "{}", x(&tree, body));
    tree.animation_tree_mut(t)
        .unwrap()
        .set("conditions/go", true);
    step(&mut tree, t, 1);
    // B (priority 1 beats C) continues from A's position, 0.5 s.
    assert_eq!(
        tree.animation_tree(t)
            .unwrap()
            .playback("")
            .unwrap()
            .current_node(),
        "B"
    );
    step(&mut tree, t, 1);
    assert!(close(x(&tree, body), 30.0), "{}", x(&tree, body));
}

#[test]
fn nested_state_machine_travel() {
    let air = StateMachine::new()
        .with_state("Jump", AnimationNode::animation("walk"))
        .with_state("Fall", AnimationNode::animation("run"))
        .with_transition("Start", "Jump", StateMachineTransition::auto())
        .with_transition("Jump", "Fall", StateMachineTransition::new());
    let sm = StateMachine::new()
        .with_state("Idle", AnimationNode::animation("idle"))
        .with_state("Air", air)
        .with_transition("Start", "Idle", StateMachineTransition::auto())
        .with_transition("Idle", "Air", StateMachineTransition::new())
        .with_transition("Air", "Idle", StateMachineTransition::new());
    let (mut tree, t, body, log) = setup(library(AnimationTree::new(sm)));
    step(&mut tree, t, 1);
    tree.animation_tree_mut(t)
        .unwrap()
        .playback_mut("")
        .travel("Air/Fall");
    step(&mut tree, t, 2);
    let at = tree.animation_tree(t).unwrap();
    assert_eq!(at.playback("").unwrap().current_node(), "Air");
    assert_eq!(at.playback("Air").unwrap().current_node(), "Fall");
    assert_eq!(x(&tree, body), 200.0);
    assert!(log.borrow().contains(&"state_started(Fall,Air)".to_owned()));
    // The nested machine's own playback travels too.
    tree.animation_tree_mut(t)
        .unwrap()
        .playback_mut("parameters/Air/playback")
        .start("Jump", true);
    step(&mut tree, t, 1);
    assert_eq!(x(&tree, body), 100.0);
}

#[test]
fn uses_an_animation_players_library() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let hero = tree.add_child(
        root,
        Node::node2d("Hero")
            .with_child(Node::rect("Body", vec2(10.0, 10.0), Color::WHITE))
            .with_child(Node::animation_player(
                "Player",
                AnimationPlayer::new().with_animation("walk", hold(100.0, 1.0)),
            ))
            .with_child(Node::animation_tree(
                "Tree",
                AnimationTree::new(AnimationNode::animation("walk"))
                    .with_anim_player("../Player")
                    .with_process_callback(AnimationProcess::Manual),
            )),
    );
    tree.flush_ready();
    let t = tree.get_node_from(hero, "Tree").unwrap();
    let body = tree.get_node_from(hero, "Body").unwrap();
    tree.advance_animation_tree(t, DT);
    assert_eq!(x(&tree, body), 100.0);
}

#[cfg(feature = "scene")]
#[test]
fn scene_file_round_trip() {
    use rge_core::PackedScene;
    let src = r#"(
    name: "Hero",
    type: "Node2D",
    children: [
        (name: "Body", type: "ColorRect", size: (10, 10)),
        (
            name: "Tree",
            type: "AnimationTree",
            process_callback: Manual,
            parameters: {"Move/blend_position": 1.0},
            library: {
                "idle": (length: 1.0, loop_mode: Linear, tracks: [(path: "Body:position:x", keys: [(0.0, 0.0)])]),
                "walk": (length: 1.0, loop_mode: Linear, tracks: [(path: "Body:position:x", keys: [(0.0, 80.0)])]),
            },
            tree_root: StateMachine((
                states: {
                    "Move": (node: BlendSpace1D((
                        points: [
                            (name: "idle", node: Animation((animation: "idle")), position: 0.0),
                            (name: "walk", node: Animation((animation: "walk")), position: 1.0),
                        ],
                    ))),
                },
                transitions: [(from: "Start", to: "Move", settings: (advance_mode: Auto))],
            )),
        ),
    ],
)"#;
    let scene = PackedScene::parse(src, ".").expect("parse");
    let mut tree = SceneTree::new();
    let root = tree.root();
    let node = scene.instantiate(&mut tree).expect("instantiate");
    let hero = tree.add_child(root, node);
    tree.flush_ready();
    let t = tree.get_node_from(hero, "Tree").unwrap();
    let body = tree.get_node_from(hero, "Body").unwrap();
    tree.advance_animation_tree(t, DT);
    assert_eq!(x(&tree, body), 80.0);
    // Saving and loading again gives the same tree.
    let saved = PackedScene::pack(&tree, hero, ".").expect("pack");
    let again = PackedScene::parse(&saved.to_ron().unwrap(), ".").unwrap();
    assert_eq!(saved.root, again.root);
    assert!(saved.root.children[1].tree_root.is_some());
}

#[test]
fn frame_tracks_drive_sprite_sheet_cells() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let hero = tree.add_child(
        root,
        Node::node2d("Hero")
            .with_child(Node::animated_sprite(
                "Sprite",
                TextureId::WHITE,
                vec2(16.0, 16.0),
                4,
                2,
            ))
            .with_child(Node::animation_tree(
                "Tree",
                AnimationTree::new(AnimationNode::animation("run"))
                    .with_animation(
                        "run",
                        Animation::new(0.4)
                            .with_loop(LoopMode::Linear)
                            .value_track(
                                "Sprite:frame",
                                [(0.0, 4.0), (0.1, 5.0), (0.2, 6.0), (0.3, 7.0)],
                            )
                            .with_update(rge_core::UpdateMode::Discrete),
                    )
                    .with_process_callback(AnimationProcess::Manual),
            )),
    );
    tree.flush_ready();
    let t = tree.get_node_from(hero, "Tree").unwrap();
    let sprite = tree.get_node_from(hero, "Sprite").unwrap();
    let frame = |tree: &SceneTree| match &tree.node(sprite).unwrap().kind {
        NodeKind::AnimatedSprite2D(s) => (s.frame, s.frame_uv()),
        _ => unreachable!(),
    };
    tree.advance_animation_tree(t, 0.0);
    assert_eq!(frame(&tree).0, 4);
    for _ in 0..2 {
        tree.advance_animation_tree(t, 0.1);
    }
    // Cell 6 is the third column of the second row.
    let (f, uv) = frame(&tree);
    assert_eq!(f, 6);
    assert_eq!(uv, [0.5, 0.5, 0.75, 1.0]);
}

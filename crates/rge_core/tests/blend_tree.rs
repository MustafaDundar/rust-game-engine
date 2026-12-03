//! AnimationTree blend trees: Blend2/3, Add2/3, Sub2, OneShot, TimeScale,
//! TimeSeek, Transition and filters.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{AnimationNodeTransition, AnimationProcess, LoopMode, OneShotMixMode};

type Log = Rc<RefCell<Vec<String>>>;

struct Recorder(Log);

impl Script for Recorder {
    fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let args: Vec<String> = args
            .iter()
            .map(|a| a.as_str().unwrap_or("?").to_owned())
            .collect();
        self.0
            .borrow_mut()
            .push(format!("{method}({})", args.join(",")));
    }
}

const DT: f32 = 0.1;

/// Hero (recorder) > Body (rect) and Tree. Returns (tree, Tree, Body, log).
fn setup(root: impl Into<AnimationNode>) -> (SceneTree, NodeId, NodeId, Log) {
    let at = AnimationTree::new(root)
        .with_animation("RESET", rest())
        .with_animation("a", hold(10.0, 20.0, 1.0))
        .with_animation("b", hold(30.0, 60.0, 1.0))
        .with_animation("lean", hold(5.0, 0.0, 1.0))
        .with_animation("slide", slide())
        .with_animation("swing", swing())
        .with_process_callback(AnimationProcess::Manual);
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let hero = tree.add_child(
        root,
        Node::node2d("Hero")
            .with_script(Recorder(log.clone()))
            .with_child(Node::rect("Body", vec2(10.0, 10.0), Color::WHITE))
            .with_child(Node::animation_tree("Tree", at)),
    );
    tree.flush_ready();
    let t = tree.get_node_from(hero, "Tree").unwrap();
    let body = tree.get_node_from(hero, "Body").unwrap();
    for s in [
        "one_shot_started",
        "one_shot_finished",
        "state_started",
        "state_finished",
    ] {
        tree.connect(t, s, hero, s);
    }
    (tree, t, body, log)
}

fn rest() -> Animation {
    Animation::new(0.0)
        .value_track("Body:position:x", [(0.0, 0.0)])
        .value_track("Body:position:y", [(0.0, 0.0)])
}

/// Holds `Body:position:x` at `x` and `Body:position:y` at `y`.
fn hold(x: f32, y: f32, length: f32) -> Animation {
    Animation::new(length)
        .with_loop(LoopMode::Linear)
        .value_track("Body:position:x", [(0.0, x), (length, x)])
        .value_track("Body:position:y", [(0.0, y), (length, y)])
}

/// `Body:position:x` from 0 to 100 over one second (not looping).
fn slide() -> Animation {
    Animation::new(1.0).value_track("Body:position:x", [(0.0, 0.0), (1.0, 100.0)])
}

/// A 0.5 s one-off moving x to 100 and y to 100.
fn swing() -> Animation {
    Animation::new(0.5)
        .value_track("Body:position:x", [(0.0, 100.0), (0.5, 100.0)])
        .value_track("Body:position:y", [(0.0, 100.0), (0.5, 100.0)])
}

fn step(tree: &mut SceneTree, t: NodeId, n: usize) {
    for _ in 0..n {
        tree.advance_animation_tree(t, DT);
        tree.process_step(0.0);
    }
}

fn pos(tree: &SceneTree, id: NodeId) -> Vec2 {
    tree.node(id).unwrap().transform.position
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn set(tree: &mut SceneTree, t: NodeId, path: &str, v: impl Into<Variant>) {
    tree.animation_tree_mut(t).unwrap().set(path, v);
}

fn get(tree: &SceneTree, t: NodeId, path: &str) -> Variant {
    tree.animation_tree(t).unwrap().get(path)
}

/// A tree whose output is `node` with inputs fed by animations `inputs`.
fn graph(node: AnimationNode, inputs: &[&str]) -> BlendTree {
    let mut bt = BlendTree::new().with_node("N", node);
    for (i, anim) in inputs.iter().enumerate() {
        let name = format!("in{i}");
        bt = bt
            .with_node(&name, AnimationNode::animation(anim))
            .with_connection("N", i, &name);
    }
    bt.with_connection(BlendTree::OUTPUT, 0, "N")
}

#[test]
fn blend2_mixes_by_blend_amount() {
    let (mut tree, t, body, _) = setup(graph(AnimationNode::blend2(), &["a", "b"]));
    for (amount, want) in [
        (0.0, vec2(10.0, 20.0)),
        (0.5, vec2(20.0, 40.0)),
        (1.0, vec2(30.0, 60.0)),
    ] {
        set(&mut tree, t, "parameters/N/blend_amount", amount);
        step(&mut tree, t, 1);
        assert_eq!(pos(&tree, body), want, "{amount}");
    }
}

#[test]
fn blend2_filters_mix_only_the_selected_tracks() {
    let node = AnimationNode::blend2().with_filters(["Body:position:y"]);
    let (mut tree, t, body, _) = setup(graph(node, &["a", "b"]));
    set(&mut tree, t, "N/blend_amount", 1.0);
    step(&mut tree, t, 1);
    // x stays with the main input; y comes from the blended one.
    assert_eq!(pos(&tree, body), vec2(10.0, 60.0));
    // A filter naming a property also selects its sub-properties.
    let node = AnimationNode::blend2().with_filters(["Body:position"]);
    let (mut tree, t, body, _) = setup(graph(node, &["a", "b"]));
    set(&mut tree, t, "N/blend_amount", 0.5);
    step(&mut tree, t, 1);
    assert_eq!(pos(&tree, body), vec2(20.0, 40.0));
}

#[test]
fn blend3_picks_by_sign() {
    let (mut tree, t, body, _) = setup(graph(AnimationNode::blend3(), &["lean", "a", "b"]));
    for (amount, want) in [(-1.0, 5.0), (0.0, 10.0), (0.5, 20.0), (1.0, 30.0)] {
        set(&mut tree, t, "N/blend_amount", amount);
        step(&mut tree, t, 1);
        assert!(
            close(pos(&tree, body).x, want),
            "{amount}: {}",
            pos(&tree, body).x
        );
    }
}

#[test]
fn add2_adds_on_top() {
    let (mut tree, t, body, _) = setup(graph(AnimationNode::add2(), &["a", "lean"]));
    set(&mut tree, t, "N/add_amount", 1.0);
    step(&mut tree, t, 1);
    // a holds x = 10; lean adds +5 relative to the rest pose (0).
    assert_eq!(pos(&tree, body), vec2(15.0, 20.0));
    set(&mut tree, t, "N/add_amount", 0.5);
    step(&mut tree, t, 1);
    assert_eq!(pos(&tree, body).x, 12.5);
}

#[test]
fn add3_and_sub2() {
    let (mut tree, t, body, _) = setup(graph(AnimationNode::add3(), &["lean", "a", "b"]));
    set(&mut tree, t, "N/add_amount", -1.0);
    step(&mut tree, t, 1);
    assert_eq!(pos(&tree, body).x, 15.0);
    set(&mut tree, t, "N/add_amount", 1.0);
    step(&mut tree, t, 1);
    assert_eq!(pos(&tree, body), vec2(40.0, 80.0));

    let (mut tree, t, body, _) = setup(graph(AnimationNode::sub2(), &["a", "lean"]));
    set(&mut tree, t, "N/sub_amount", 1.0);
    step(&mut tree, t, 1);
    assert_eq!(pos(&tree, body).x, 5.0);
}

fn one_shot_tree(shot: OneShot) -> BlendTree {
    BlendTree::new()
        .with_node("Base", AnimationNode::animation("a"))
        .with_node("Swing", AnimationNode::animation("swing"))
        .with_node("Shot", shot)
        .with_connection("Shot", 0, "Base")
        .with_connection("Shot", 1, "Swing")
        .with_connection("output", 0, "Shot")
}

#[test]
fn one_shot_fires_once_then_returns() {
    let (mut tree, t, body, log) = setup(one_shot_tree(OneShot::new()));
    step(&mut tree, t, 1);
    assert_eq!(pos(&tree, body), vec2(10.0, 20.0));
    assert_eq!(get(&tree, t, "Shot/active"), Variant::Bool(false));

    set(
        &mut tree,
        t,
        "parameters/Shot/request",
        OneShotRequest::Fire,
    );
    step(&mut tree, t, 1);
    assert_eq!(pos(&tree, body), vec2(100.0, 100.0));
    assert_eq!(get(&tree, t, "Shot/active"), Variant::Bool(true));
    // The request was taken.
    assert_eq!(get(&tree, t, "Shot/request"), Variant::Nil);
    // 0.5 s long: still on after 0.4 s, back to the main input after.
    step(&mut tree, t, 4);
    assert_eq!(pos(&tree, body), vec2(100.0, 100.0));
    step(&mut tree, t, 2);
    assert_eq!(pos(&tree, body), vec2(10.0, 20.0));
    assert_eq!(get(&tree, t, "Shot/active"), Variant::Bool(false));
    assert_eq!(
        *log.borrow(),
        ["one_shot_started(Shot)", "one_shot_finished(Shot)"]
    );
}

#[test]
fn one_shot_fades_in_and_out() {
    let (mut tree, t, body, _) = setup(one_shot_tree(OneShot::new().with_fades(0.2, 0.2)));
    step(&mut tree, t, 1);
    set(&mut tree, t, "Shot/request", OneShotRequest::Fire);
    // As in Godot the fade starts counting the frame after the shot fires:
    // blend 0 (only a sliver of the shot) for two frames.
    for _ in 0..2 {
        step(&mut tree, t, 1);
        assert!(
            close(pos(&tree, body).x, 10.0 + 90.0 * 1e-5),
            "{}",
            pos(&tree, body).x
        );
    }
    // Halfway through the fade-in.
    step(&mut tree, t, 1);
    assert!(close(pos(&tree, body).x, 55.0), "{}", pos(&tree, body).x);
    step(&mut tree, t, 1);
    assert!(close(pos(&tree, body).x, 100.0));
    // The fade-out starts 0.2 s before the end.
    step(&mut tree, t, 1);
    assert_eq!(get(&tree, t, "Shot/internal_active"), Variant::Bool(false));
    assert_eq!(get(&tree, t, "Shot/active"), Variant::Bool(true));
    let x = pos(&tree, body).x;
    assert!(x < 100.0 && x > 10.0, "{x}");
    step(&mut tree, t, 3);
    assert!(close(pos(&tree, body).x, 10.0));
    assert_eq!(get(&tree, t, "Shot/active"), Variant::Bool(false));
}

#[test]
fn one_shot_filters_keep_the_other_tracks() {
    let shot = OneShot::new().with_filters(["Body:position:y"]);
    let (mut tree, t, body, _) = setup(one_shot_tree(shot));
    set(&mut tree, t, "Shot/request", OneShotRequest::Fire);
    step(&mut tree, t, 1);
    // y swings, x keeps the base animation.
    assert_eq!(pos(&tree, body), vec2(10.0, 100.0));
}

#[test]
fn one_shot_abort_fade_out_and_add_mode() {
    let (mut tree, t, body, _) = setup(one_shot_tree(OneShot::new().with_fades(0.0, 0.2)));
    set(&mut tree, t, "Shot/request", OneShotRequest::Fire);
    step(&mut tree, t, 1);
    set(&mut tree, t, "Shot/request", OneShotRequest::Abort);
    step(&mut tree, t, 1);
    assert_eq!(pos(&tree, body), vec2(10.0, 20.0));
    assert_eq!(get(&tree, t, "Shot/active"), Variant::Bool(false));

    set(&mut tree, t, "Shot/request", OneShotRequest::Fire);
    step(&mut tree, t, 1);
    set(&mut tree, t, "Shot/request", OneShotRequest::FadeOut);
    step(&mut tree, t, 2);
    let x = pos(&tree, body).x;
    assert!(x > 10.0 && x < 100.0, "fading out: {x}");
    step(&mut tree, t, 2);
    assert_eq!(pos(&tree, body), vec2(10.0, 20.0));

    let add = OneShot::new().with_mix_mode(OneShotMixMode::Add);
    let (mut tree, t, body, _) = setup(one_shot_tree(add));
    set(&mut tree, t, "Shot/request", OneShotRequest::Fire);
    step(&mut tree, t, 1);
    assert_eq!(pos(&tree, body), vec2(110.0, 120.0));
}

#[test]
fn one_shot_auto_restarts() {
    let shot = OneShot::new().with_auto_restart(0.3, 0.0);
    let (mut tree, t, _, log) = setup(one_shot_tree(shot));
    set(&mut tree, t, "Shot/request", OneShotRequest::Fire);
    step(&mut tree, t, 6);
    assert_eq!(get(&tree, t, "Shot/active"), Variant::Bool(false));
    step(&mut tree, t, 4);
    assert_eq!(get(&tree, t, "Shot/active"), Variant::Bool(true));
    assert_eq!(log.borrow().len(), 3);
}

#[test]
fn time_scale_speeds_up_and_freezes() {
    let bt = BlendTree::new()
        .with_node("Slide", AnimationNode::animation("slide"))
        .with_node("Speed", AnimationNode::time_scale())
        .with_connection("Speed", 0, "Slide")
        .with_connection("output", 0, "Speed");
    let (mut tree, t, body, _) = setup(bt);
    step(&mut tree, t, 2);
    assert!(close(pos(&tree, body).x, 10.0));
    set(&mut tree, t, "Speed/scale", 2.0);
    step(&mut tree, t, 1);
    assert!(close(pos(&tree, body).x, 30.0));
    set(&mut tree, t, "Speed/scale", 0.0);
    step(&mut tree, t, 3);
    assert!(close(pos(&tree, body).x, 30.0));
    set(&mut tree, t, "Speed/scale", -1.0);
    step(&mut tree, t, 1);
    assert!(close(pos(&tree, body).x, 20.0));
}

#[test]
fn time_seek_jumps_once() {
    let bt = BlendTree::new()
        .with_node("Slide", AnimationNode::animation("slide"))
        .with_node("Seek", AnimationNode::time_seek())
        .with_connection("Seek", 0, "Slide")
        .with_connection("output", 0, "Seek");
    let (mut tree, t, body, _) = setup(bt);
    step(&mut tree, t, 1);
    set(&mut tree, t, "Seek/seek_request", 0.7);
    step(&mut tree, t, 1);
    assert!(close(pos(&tree, body).x, 70.0));
    assert_eq!(get(&tree, t, "Seek/seek_request"), Variant::Float(-1.0));
    step(&mut tree, t, 1);
    assert!(close(pos(&tree, body).x, 80.0));
}

fn transition_tree(tr: AnimationNodeTransition) -> BlendTree {
    BlendTree::new()
        .with_node("A", AnimationNode::animation("a"))
        .with_node("B", AnimationNode::animation("b"))
        .with_node("Mode", tr)
        .with_connection("Mode", 0, "A")
        .with_connection("Mode", 1, "B")
        .with_connection("output", 0, "Mode")
}

#[test]
fn transition_switches_with_a_cross_fade() {
    let tr = AnimationNodeTransition::new(["calm", "angry"]).with_xfade(0.2);
    let (mut tree, t, body, log) = setup(transition_tree(tr));
    step(&mut tree, t, 1);
    assert_eq!(pos(&tree, body).x, 10.0);
    assert_eq!(get(&tree, t, "Mode/current_state"), Variant::from("calm"));
    set(&mut tree, t, "Mode/transition_request", "angry");
    step(&mut tree, t, 1);
    assert_eq!(get(&tree, t, "Mode/current_state"), Variant::from("angry"));
    assert_eq!(get(&tree, t, "Mode/current_index"), Variant::Int(1));
    // Mostly the old input at first, then halfway, then all new.
    let x = pos(&tree, body).x;
    assert!(x < 12.0, "{x}");
    step(&mut tree, t, 1);
    assert!(close(pos(&tree, body).x, 20.0), "{}", pos(&tree, body).x);
    step(&mut tree, t, 2);
    assert!(close(pos(&tree, body).x, 30.0));
    assert_eq!(
        *log.borrow(),
        [
            "state_started(calm,Mode)",
            "state_started(angry,Mode)",
            "state_finished(calm,Mode)"
        ]
    );
}

#[test]
fn transition_auto_advance() {
    let mut tr = AnimationNodeTransition::new(["first", "second"]);
    tr.inputs[0].auto_advance = true;
    let bt = BlendTree::new()
        .with_node("Slide", AnimationNode::animation("slide"))
        .with_node("B", AnimationNode::animation("b"))
        .with_node("Mode", tr)
        .with_connection("Mode", 0, "Slide")
        .with_connection("Mode", 1, "B")
        .with_connection("output", 0, "Mode");
    let (mut tree, t, body, _) = setup(bt);
    step(&mut tree, t, 9);
    assert_eq!(get(&tree, t, "Mode/current_state"), Variant::from("first"));
    step(&mut tree, t, 3);
    assert_eq!(get(&tree, t, "Mode/current_state"), Variant::from("second"));
    assert_eq!(pos(&tree, body).x, 30.0);
}

#[test]
fn blend_trees_nest_with_state_machines() {
    // A state machine inside a blend tree, its playback at "Moves".
    let sm = StateMachine::new()
        .with_state("A", AnimationNode::animation("a"))
        .with_state("B", AnimationNode::animation("b"))
        .with_transition("Start", "A", StateMachineTransition::auto())
        .with_transition("A", "B", StateMachineTransition::new());
    let bt = BlendTree::new()
        .with_node("Moves", sm)
        .with_node("Lean", AnimationNode::animation("lean"))
        .with_node("Add", AnimationNode::add2())
        .with_connection("Add", 0, "Moves")
        .with_connection("Add", 1, "Lean")
        .with_connection("output", 0, "Add");
    let (mut tree, t, body, _) = setup(bt);
    set(&mut tree, t, "Add/add_amount", 1.0);
    step(&mut tree, t, 1);
    assert_eq!(pos(&tree, body).x, 15.0);
    tree.animation_tree_mut(t)
        .unwrap()
        .playback_mut("parameters/Moves/playback")
        .travel("B");
    step(&mut tree, t, 2);
    assert_eq!(pos(&tree, body).x, 35.0);

    // And a blend tree as a state.
    let sm = StateMachine::new()
        .with_state("Mix", graph(AnimationNode::blend2(), &["a", "b"]))
        .with_transition("Start", "Mix", StateMachineTransition::auto());
    let (mut tree, t, body, _) = setup(sm);
    set(&mut tree, t, "Mix/N/blend_amount", 0.5);
    step(&mut tree, t, 2);
    assert_eq!(pos(&tree, body), vec2(20.0, 40.0));
    assert!(
        tree.animation_tree(t)
            .unwrap()
            .tree_root
            .find("Mix/N")
            .is_some()
    );
}

#[test]
fn connections_are_checked() {
    let mut bt = BlendTree::new()
        .with_node("A", AnimationNode::blend2())
        .with_node("B", AnimationNode::blend2())
        .with_node("Anim", AnimationNode::animation("a"));
    assert!(bt.connect_node("A", 0, "B"));
    assert!(!bt.connect_node("B", 0, "A"), "a loop");
    assert!(!bt.connect_node("A", 0, "A"), "itself");
    assert!(!bt.connect_node("A", 5, "Anim"), "no such input");
    assert!(!bt.connect_node("A", 0, "Missing"));
    assert!(
        !bt.connect_node("Anim", 0, "A"),
        "animations have no inputs"
    );
    assert!(bt.connect_node("output", 0, "A"));
    assert_eq!(bt.node("A").unwrap().input_names(), ["in", "blend"]);
    bt.remove_node("B");
    assert_eq!(bt.nodes["A"].inputs, [None, None]);
    bt.remove_node("A");
    assert_eq!(bt.output, None);
}

#[cfg(feature = "scene")]
#[test]
fn blend_trees_round_trip_through_scene_files() {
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
            parameters: {"Mix/blend_amount": 0.5},
            library: {
                "a": (length: 1.0, loop_mode: Linear, tracks: [(path: "Body:position:x", keys: [(0.0, 10.0)])]),
                "b": (length: 1.0, loop_mode: Linear, tracks: [(path: "Body:position:x", keys: [(0.0, 30.0)])]),
            },
            tree_root: BlendTree((
                nodes: {
                    "A": (node: Animation((animation: "a"))),
                    "B": (node: Animation((animation: "b"))),
                    "Mix": (node: Blend2((filter_enabled: true, filters: ["Body"])), inputs: [Some("A"), Some("B")]),
                    "Shot": (node: OneShot((fade_in: 0.1)), position: (300, 0), inputs: [Some("Mix"), None]),
                },
                output: Some("Shot"),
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
    assert_eq!(pos(&tree, body).x, 20.0);
    let saved = PackedScene::pack(&tree, hero, ".").expect("pack");
    let again = PackedScene::parse(&saved.to_ron().unwrap(), ".").unwrap();
    assert_eq!(saved.root, again.root);
}

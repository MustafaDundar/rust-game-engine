//! AnimationTree — a knight built from shapes, animated by Godot's
//! AnimationTree. The root is a blend tree: a state machine (Move, Jump, Fall,
//! Land) with cross-fades, conditions and at-end transitions, whose Move state
//! is a 1D blend space of idle, walk and run; a OneShot that plays the sword
//! slash over it on the arms only (the legs keep running); and a TimeScale for
//! slow motion. A second tree with a 2D blend space turns the head toward the
//! mouse. The panel draws the state machine live.
//!
//! Run with: `cargo run --example animation_tree`
//! Controls: ←/→ or A/D: move · Shift: run · Space/W/↑: jump · X/K or left
//! click: attack · T: slow motion · mouse: look · Esc: quit

use rge::prelude::*;
use rge::rge_core::{AnimationProcess, Interpolation, Keyframe, LoopMode, SyncMode, UpdateMode};

const W: f32 = 1280.0;
const H: f32 = 640.0;
const FLOOR_Y: f32 = 580.0;
const WALK: f32 = 150.0;
const RUN: f32 = 320.0;
const GRAVITY: f32 = 1700.0;
const JUMP: f32 = 720.0;
/// The rig is drawn at this size.
const SCALE: f32 = 1.7;

// Rig paths, relative to the Hero (the trees' parent).
const RIG: &str = "Facing/Rig";
const TORSO: &str = "Facing/Rig/Torso";
const HIP_F: &str = "Facing/Rig/HipFront";
const HIP_B: &str = "Facing/Rig/HipBack";
const ARM_F: &str = "Facing/Rig/Torso/ArmFront";
const ARM_B: &str = "Facing/Rig/Torso/ArmBack";
const HEAD: &str = "Facing/Rig/Torso/Head";
const EYE: &str = "Facing/Rig/Torso/Head/Eye";

fn p(node: &str, prop: &str) -> String {
    format!("{node}:{prop}")
}

/// A looping swing of `amp` around `base` with period `len` (keys at quarters).
fn swing(anim: Animation, node: &str, base: f32, amp: f32, len: f32, phase: bool) -> Animation {
    let a = if phase { amp } else { -amp };
    anim.value_track(
        &p(node, "rotation"),
        [(0.0, base + a), (len * 0.5, base - a), (len, base + a)],
    )
    .with_interpolation(Interpolation::Cubic)
}

fn bob(anim: Animation, len: f32, depth: f32, twice: bool) -> Animation {
    let keys: Vec<(f32, f32)> = if twice {
        vec![
            (0.0, 0.0),
            (len * 0.25, -depth),
            (len * 0.5, 0.0),
            (len * 0.75, -depth),
            (len, 0.0),
        ]
    } else {
        vec![(0.0, 0.0), (len * 0.5, -depth), (len, 0.0)]
    };
    anim.value_track(&p(TORSO, "position:y"), keys)
        .with_interpolation(Interpolation::Cubic)
}

/// The knight's animations. RESET holds the rest pose that blends fall back to.
fn animations() -> Vec<(&'static str, Animation)> {
    let reset = Animation::new(0.0)
        .value_track(&p(RIG, "rotation"), [(0.0, 0.0)])
        .value_track(&p(RIG, "scale"), [(0.0, Vec2::ONE)])
        .value_track(&p(RIG, "position"), [(0.0, Vec2::ZERO)])
        .value_track(&p(TORSO, "position:y"), [(0.0, 0.0)])
        .value_track(&p(HIP_F, "rotation"), [(0.0, 0.0)])
        .value_track(&p(HIP_B, "rotation"), [(0.0, 0.0)])
        .value_track(&p(ARM_F, "rotation"), [(0.0, 0.2)])
        .value_track(&p(ARM_B, "rotation"), [(0.0, -0.2)]);

    let idle = Animation::new(1.6).with_loop(LoopMode::Linear);
    let idle = bob(idle, 1.6, 1.5, false);
    let idle = swing(idle, ARM_F, 0.2, 0.06, 1.6, true);
    let idle = swing(idle, ARM_B, -0.2, 0.06, 1.6, false);

    let walk = Animation::new(0.8).with_loop(LoopMode::Linear);
    let walk = bob(walk, 0.8, 2.5, true);
    let walk = swing(walk, HIP_F, 0.0, 0.55, 0.8, true);
    let walk = swing(walk, HIP_B, 0.0, 0.55, 0.8, false);
    let walk = swing(walk, ARM_F, 0.1, 0.45, 0.8, false);
    let walk = swing(walk, ARM_B, -0.1, 0.45, 0.8, true);
    let walk = walk.value_track(&p(RIG, "rotation"), [(0.0, 0.05)]);

    let run = Animation::new(0.5).with_loop(LoopMode::Linear);
    let run = bob(run, 0.5, 5.0, true);
    let run = swing(run, HIP_F, -0.1, 0.95, 0.5, true);
    let run = swing(run, HIP_B, -0.1, 0.95, 0.5, false);
    let run = swing(run, ARM_F, 0.3, 1.0, 0.5, false);
    let run = swing(run, ARM_B, -0.3, 1.0, 0.5, true);
    let run = run.value_track(&p(RIG, "rotation"), [(0.0, 0.2)]);

    let jump = Animation::new(0.25)
        .value_track(&p(HIP_F, "rotation"), [(0.0, 0.0), (0.25, -0.9)])
        .value_track(&p(HIP_B, "rotation"), [(0.0, 0.0), (0.25, 0.5)])
        .value_track(&p(ARM_F, "rotation"), [(0.0, 0.2), (0.25, 2.7)])
        .value_track(&p(ARM_B, "rotation"), [(0.0, -0.2), (0.25, 2.3)])
        .value_track(
            &p(RIG, "scale"),
            [(0.0, vec2(0.85, 1.2)), (0.25, Vec2::ONE)],
        );

    let fall = Animation::new(0.4).with_loop(LoopMode::Linear);
    let fall = swing(fall, HIP_F, 0.35, 0.15, 0.4, true);
    let fall = swing(fall, HIP_B, -0.3, 0.15, 0.4, false);
    let fall = swing(fall, ARM_F, 1.9, 0.25, 0.4, true);
    let fall = swing(fall, ARM_B, 1.5, 0.25, 0.4, false);

    // Squash on landing: shrink toward the feet (28 px below the center).
    let land = Animation::new(0.24)
        .value_track_keys(
            &p(RIG, "scale"),
            [
                Keyframe::new(0.0, vec2(1.3, 0.7)).with_transition(0.4),
                Keyframe::new(0.24, Vec2::ONE),
            ],
        )
        .value_track_keys(
            &p(RIG, "position"),
            [
                Keyframe::new(0.0, vec2(0.0, 8.4)).with_transition(0.4),
                Keyframe::new(0.24, Vec2::ZERO),
            ],
        )
        .value_track(&p(ARM_F, "rotation"), [(0.0, 1.0), (0.24, 0.2)])
        .value_track(&p(ARM_B, "rotation"), [(0.0, -1.0), (0.24, -0.2)]);

    // Wind up behind the head, slash forward, recover; the method key spawns
    // the slash effect at the moment of the hit.
    let attack = Animation::new(0.5)
        .value_track_keys(
            &p(ARM_F, "rotation"),
            [
                Keyframe::new(0.0, 0.2).with_transition(0.5),
                Keyframe::new(0.14, 2.7).with_transition(3.0),
                Keyframe::new(0.24, -1.6).with_transition(0.4),
                Keyframe::new(0.5, 0.2),
            ],
        )
        .value_track(
            &p(ARM_B, "rotation"),
            [(0.0, -0.2), (0.14, -0.9), (0.24, 0.6), (0.5, -0.2)],
        )
        .value_track(
            &p(RIG, "position"),
            [
                (0.0, Vec2::ZERO),
                (0.14, vec2(-4.0, 0.0)),
                (0.24, vec2(10.0, 0.0)),
                (0.5, Vec2::ZERO),
            ],
        )
        .value_track(
            &p(RIG, "rotation"),
            [(0.0, 0.0), (0.14, -0.12), (0.24, 0.2), (0.5, 0.0)],
        )
        .value_track(
            &p(HIP_F, "rotation"),
            [(0.0, 0.0), (0.24, -0.5), (0.5, 0.0)],
        )
        .value_track(
            &p(HIP_B, "rotation"),
            [(0.0, 0.0), (0.24, 0.45), (0.5, 0.0)],
        )
        .method_track(".", [(0.2, "on_slash")]);

    vec![
        ("RESET", reset),
        ("idle", idle),
        ("walk", walk),
        ("run", run),
        ("jump", jump),
        ("fall", fall),
        ("land", land),
        ("attack", attack),
    ]
}

/// Head turns and the eye moves toward a look direction.
fn look_animations() -> Vec<(&'static str, Animation)> {
    let look = |rot: f32, eye: Vec2| {
        Animation::new(0.0)
            .value_track(&p(HEAD, "rotation"), [(0.0, rot)])
            .value_track(&p(EYE, "position"), [(0.0, eye)])
            .with_update(UpdateMode::Continuous)
    };
    vec![
        ("look_ahead", look(0.0, vec2(5.0, -2.0))),
        ("look_back", look(0.0, vec2(-3.0, -2.0))),
        ("look_up", look(-0.35, vec2(4.0, -6.0))),
        ("look_down", look(0.35, vec2(4.0, 3.0))),
    ]
}

/// Graph positions (also used by `travel` to rank routes).
const GRAPH: [(&str, Vec2); 4] = [
    ("Move", vec2(80.0, 125.0)),
    ("Jump", vec2(205.0, 60.0)),
    ("Fall", vec2(330.0, 125.0)),
    ("Land", vec2(205.0, 190.0)),
];

/// The blend tree's nodes as the panel draws them, left to right.
const BLEND_NODES: [(&str, &str); 4] = [
    ("Locomotion", "StateMachine"),
    ("Slash", "OneShot"),
    ("Speed", "TimeScale"),
    ("output", ""),
];

fn state_machine() -> StateMachine {
    // Idle, walk and run share one cycle, so feet stay in step while blending.
    let move_space = BlendSpace1D::new(0.0, 1.0)
        .with_point("idle", 0.0)
        .with_point("walk", 0.45)
        .with_point("run", 1.0)
        .with_sync_mode(SyncMode::CyclicMutable);
    let t = StateMachineTransition::new;
    let mut sm = StateMachine::new();
    for (name, at) in GRAPH {
        let node = match name {
            "Move" => AnimationNode::from(move_space.clone()),
            other => AnimationNode::animation(&other.to_lowercase()),
        };
        sm = sm.with_state_at(name, node, at);
    }
    sm.with_transition("Start", "Move", StateMachineTransition::auto())
        .with_transition(
            "Move",
            "Jump",
            t().with_condition("jumping").with_xfade(0.08),
        )
        .with_transition(
            "Move",
            "Fall",
            t().with_condition("falling").with_xfade(0.2),
        )
        .with_transition(
            "Jump",
            "Fall",
            t().with_condition("falling").with_xfade(0.25),
        )
        .with_transition(
            "Jump",
            "Land",
            t().with_condition("on_floor").with_priority(2),
        )
        .with_transition("Fall", "Land", t().with_condition("on_floor"))
        .with_transition(
            "Land",
            "Move",
            StateMachineTransition::at_end().with_xfade(0.1),
        )
}

/// The root: Locomotion → Slash (the attack over the arms) → Speed → output.
fn blend_tree() -> BlendTree {
    // The slash only takes the arms and the method track (on the Hero itself);
    // the legs and body keep doing whatever Locomotion says.
    let slash = OneShot::new()
        .with_fades(0.05, 0.15)
        .with_filters([ARM_F, ARM_B, "."]);
    BlendTree::new()
        .with_node("Locomotion", state_machine())
        .with_node("Attack", AnimationNode::animation("attack"))
        .with_node("Slash", slash)
        .with_node("Speed", AnimationNode::time_scale())
        .with_connection("Slash", 0, "Locomotion")
        .with_connection("Slash", 1, "Attack")
        .with_connection("Speed", 0, "Slash")
        .with_connection(BlendTree::OUTPUT, 0, "Speed")
}

fn look_space() -> BlendSpace2D {
    BlendSpace2D::default()
        .with_point("look_ahead", vec2(1.0, 0.0))
        .with_point("look_back", vec2(-1.0, 0.0))
        .with_point("look_up", vec2(0.0, -1.0))
        .with_point("look_down", vec2(0.0, 1.0))
}

fn set_color(tree: &mut SceneTree, id: NodeId, c: Color) {
    if let Some(n) = tree.node_mut(id) {
        match &mut n.kind {
            NodeKind::Circle2D { color, .. }
            | NodeKind::ColorRect { color, .. }
            | NodeKind::Label { color, .. } => *color = c,
            NodeKind::Polygon2D(poly) => poly.color = c,
            NodeKind::Line2D(l) => l.default_color = c,
            _ => {}
        }
    }
}

struct Hero {
    facing: f32,
    blend: f32,
    slash: f32,
    log: Vec<String>,
}

impl Hero {
    fn event(&mut self, text: String) {
        self.log.push(text);
        if self.log.len() > 5 {
            self.log.remove(0);
        }
    }

    /// Paints the state graph from the playback.
    fn draw_panel(&self, ctx: &mut Ctx, tree_id: NodeId) {
        let Some(at) = ctx.tree.animation_tree(tree_id) else {
            return;
        };
        let pb = at.playback("Locomotion").cloned().unwrap_or_default();
        let sm = match at.tree_root.find("Locomotion") {
            Some(AnimationNode::StateMachine(sm)) => (**sm).clone(),
            _ => return,
        };
        let slashing = at.get("Slash/active") == Variant::Bool(true);
        let slash_in = at.get("Slash/internal_active") == Variant::Bool(true);
        let scale = at.get("Speed/scale").as_float().unwrap_or(1.0);
        let look = at.get("Look/blend_position");
        let fade = if pb.fading_length() > 0.0 {
            (pb.fading_position() / pb.fading_length()).min(1.0)
        } else {
            1.0
        };
        let Some(look_tree) = ctx.get_node("LookTree") else {
            return;
        };
        let look = ctx
            .tree
            .animation_tree(look_tree)
            .map(|t| t.get("blend_position"))
            .unwrap_or(look);
        let base = Color::hex(0x3d4f6b);
        let lit = Color::hex(0xf4a261);
        for (name, _) in GRAPH {
            let path = format!("../Hud/Panel/{name}");
            let Some(id) = ctx.get_node(&path) else {
                continue;
            };
            let c = if pb.current_node() == name {
                base.lerp(lit, fade)
            } else if pb.fading_from_node() == name {
                base.lerp(lit, 1.0 - fade)
            } else if pb.travel_path().iter().any(|s| s == name) {
                base.lerp(Color::hex(0x8ecae6), 0.6)
            } else {
                base
            };
            set_color(ctx.tree, id, c);
        }
        for tr in &sm.transitions {
            let Some(id) = ctx.get_node(&format!("../Hud/Panel/{}-{}", tr.from, tr.to)) else {
                continue;
            };
            let active = (tr.from == pb.fading_from_node() && tr.to == pb.current_node())
                || pb.travel_path().first().is_some_and(|n| *n == tr.to)
                    && tr.from == pb.current_node();
            let c = if active {
                lit
            } else {
                Color::hex(0x8d99ae).with_alpha(0.55)
            };
            set_color(ctx.tree, id, c);
        }
        // The blend tree: Slash lights up while it plays (dimmer as it fades out).
        for (name, _) in BLEND_NODES {
            let Some(id) = ctx.get_node(&format!("../Hud/Panel/Tree/{name}")) else {
                continue;
            };
            let c = match name {
                "Slash" if slash_in => lit,
                "Slash" if slashing => base.lerp(lit, 0.5),
                "Speed" if scale < 0.99 => Color::hex(0x8ecae6).lerp(base, 0.3),
                _ => base,
            };
            set_color(ctx.tree, id, c);
        }
        ctx.set_text("../Hud/Panel/Tree/Speed/Value", format!("scale {scale:.2}"));
        // Blend space markers.
        if let Some(m) = ctx.get_node("../Hud/Panel/Blend/Marker") {
            ctx.tree.node_mut(m).unwrap().transform.position.x = self.blend * 200.0;
        }
        if let (Some(m), Variant::Vec2(v)) = (ctx.get_node("../Hud/Panel/Look/Marker"), look) {
            ctx.tree.node_mut(m).unwrap().transform.position = v * 40.0;
        }
        let state = pb.current_node().to_owned();
        let pos = pb.current_play_position();
        let len = pb.current_length();
        let path = if pb.travel_path().is_empty() {
            String::new()
        } else {
            format!("   travel: {}", pb.travel_path().join(" → "))
        };
        let info = format!(
            "state: {state}  {pos:.2}/{len:.2}s{path}\nfading from: {}\n{}",
            if pb.fading_from_node().is_empty() {
                "-"
            } else {
                pb.fading_from_node()
            },
            self.log.join("\n")
        );
        ctx.set_text("../Hud/Panel/Info", info);
    }
}

impl Script for Hero {
    fn ready(&mut self, ctx: &mut Ctx) {
        let Some(t) = ctx.get_node("Tree") else {
            return;
        };
        for signal in [
            "state_started",
            "state_finished",
            "animation_finished",
            "one_shot_started",
            "one_shot_finished",
        ] {
            ctx.connect(t, signal, signal);
        }
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        match method {
            "on_slash" => {
                self.slash = 1.0;
                if let Some(s) = ctx.get_node("Facing/Slash") {
                    let n = ctx.tree.node_mut(s).unwrap();
                    n.visible = true;
                    n.transform.scale = Vec2::splat(0.7);
                }
                self.event("on_slash()  ← method track".to_owned());
            }
            _ => {
                let what = args.first().and_then(|a| a.as_str()).unwrap_or("");
                if what != "Start" {
                    self.event(format!("{method}({what})"));
                }
            }
        }
    }

    fn physics_process(&mut self, ctx: &mut Ctx, delta: f32) {
        let input = ctx.input();
        let dir = input.get_axis("ui_left", "ui_right");
        let running = input.is_key_pressed(Key::LeftShift) || input.is_key_pressed(Key::RightShift);
        let jump = input.is_action_just_pressed("jump");
        let attack = input.is_action_just_pressed("attack");
        let slow = input.is_key_just_pressed(Key::T);
        if input.is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
        let Some(tree_id) = ctx.get_node("Tree") else {
            return;
        };

        // The slash is a OneShot over the arms, so running and jumping go on.
        let body = ctx.body();
        let speed = if running { RUN } else { WALK };
        let target = dir * speed;
        let accel = if body.is_on_floor() { 2200.0 } else { 1200.0 };
        body.velocity.x += (target - body.velocity.x).clamp(-accel * delta, accel * delta);
        body.velocity.y = (body.velocity.y + GRAVITY * delta).min(1000.0);
        if jump && body.is_on_floor() {
            body.velocity.y = -JUMP;
        }
        ctx.move_and_slide(delta);
        let body = ctx.body();
        let (vel, on_floor) = (body.velocity, body.is_on_floor());
        if dir != 0.0 {
            self.facing = dir.signum();
        }

        // Feed the tree: conditions, the blend position, the slash request
        // and the time scale.
        let target_blend = if on_floor {
            (vel.x.abs() / RUN).min(1.0)
        } else {
            self.blend
        };
        self.blend += (target_blend - self.blend) * (1.0 - (-12.0 * delta).exp());
        let at = ctx.tree.animation_tree_mut(tree_id).unwrap();
        at.set("Locomotion/conditions/on_floor", on_floor);
        at.set("Locomotion/conditions/jumping", !on_floor && vel.y < 0.0);
        at.set("Locomotion/conditions/falling", !on_floor && vel.y > 0.0);
        at.set("Locomotion/Move/blend_position", self.blend);
        if attack && at.get("Slash/active") != Variant::Bool(true) {
            at.set("Slash/request", OneShotRequest::Fire);
        }
        if slow {
            let scale = at.get("Speed/scale").as_float().unwrap_or(1.0);
            at.set("Speed/scale", if scale < 1.0 { 1.0 } else { 0.3 });
        }

        // Look at the mouse (in the facing direction).
        let mouse = ctx.tree.global_mouse_position();
        let me = ctx.tree.global_transform(ctx.id).translation + vec2(0.0, -30.0 * SCALE);
        let d = (mouse - me) / 140.0;
        let look = vec2(d.x * self.facing, d.y).clamp(Vec2::splat(-1.0), Vec2::ONE);
        if let Some(lt) = ctx.get_node("LookTree")
            && let Some(t) = ctx.tree.animation_tree_mut(lt)
        {
            t.set("blend_position", look);
        }
        if let Some(f) = ctx.get_node("Facing") {
            ctx.tree.node_mut(f).unwrap().transform.scale = vec2(self.facing, 1.0) * SCALE;
        }
        // Fade the slash.
        if self.slash > 0.0 {
            self.slash = (self.slash - delta * 4.0).max(0.0);
            if let Some(s) = ctx.get_node("Facing/Slash") {
                let n = ctx.tree.node_mut(s).unwrap();
                n.visible = self.slash > 0.0;
                n.transform.scale = Vec2::splat(1.15 - 0.45 * self.slash);
                let c = Color::hex(0xfdf0d5).with_alpha(self.slash);
                set_color(ctx.tree, s, c);
            }
        }
        // Wrap around the screen.
        let x = ctx.node().transform.position.x;
        if !(-30.0..=W + 30.0).contains(&x) {
            ctx.node().transform.position.x = x.rem_euclid(W + 60.0) - 30.0;
        }
    }

    fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
        if let Some(t) = ctx.get_node("Tree") {
            self.draw_panel(ctx, t);
        }
    }
}

/// The knight: Facing (flips) > Rig (leans, squashes) > legs, torso > arms, head.
fn knight() -> Node {
    let steel = Color::hex(0xc9d6df);
    let dark = Color::hex(0x7a8a99);
    let leg = |name: &str, x: f32, c: Color| {
        Node::node2d(name)
            .with_position(vec2(x, 6.0))
            .with_children([
                Node::rect("Leg", vec2(8.0, 18.0), c).with_position(vec2(-4.0, 0.0)),
                Node::rect("Foot", vec2(12.0, 5.0), c).with_position(vec2(-4.0, 17.0)),
            ])
    };
    let arm = |name: &str, x: f32, c: Color, sword: bool| {
        let mut n = Node::node2d(name)
            .with_position(vec2(x, -12.0))
            .with_child(Node::rect("Arm", vec2(6.0, 17.0), c).with_position(vec2(-3.0, 0.0)));
        if sword {
            n = n.with_children([
                Node::rect("Guard", vec2(14.0, 3.0), Color::hex(0xb08968))
                    .with_position(vec2(-7.0, 15.0)),
                Node::rect("Blade", vec2(4.0, 30.0), Color::hex(0xedf2f4))
                    .with_position(vec2(-2.0, 18.0)),
            ]);
        }
        n
    };
    Node::node2d("Facing")
        .with_scale(Vec2::splat(SCALE))
        .with_children([
            Node::polygon(
                "Slash",
                (0..=16)
                    .map(|i| {
                        let a = -1.3 + 2.4 * i as f32 / 16.0;
                        vec2(a.cos(), a.sin()) * 52.0
                    })
                    .chain((0..=16).rev().map(|i| {
                        let a = -1.1 + 2.0 * i as f32 / 16.0;
                        vec2(a.cos(), a.sin()) * 40.0 + vec2(-4.0, 0.0)
                    }))
                    .collect(),
                Color::hex(0xfdf0d5),
            )
            .with_position(vec2(6.0, -10.0))
            .with_visible(false),
            Node::node2d("Rig").with_children([
                leg("HipBack", -4.0, dark),
                Node::node2d("Torso").with_children([
                    arm("ArmBack", -2.0, dark, false),
                    Node::rect("Chest", vec2(22.0, 24.0), steel).with_position(vec2(-11.0, -18.0)),
                    Node::rect("Belt", vec2(22.0, 4.0), Color::hex(0x6d4c41))
                        .with_position(vec2(-11.0, 2.0)),
                    Node::circle("Head", 11.0, steel)
                        .with_position(vec2(0.0, -30.0))
                        .with_children([
                            Node::rect("Plume", vec2(5.0, 10.0), Color::hex(0xe63946))
                                .with_position(vec2(-6.0, -18.0)),
                            Node::rect("Visor", vec2(12.0, 5.0), Color::hex(0x2b2d42))
                                .with_position(vec2(0.0, -4.0)),
                            Node::circle("Eye", 2.2, Color::hex(0xffd166))
                                .with_position(vec2(5.0, -2.0)),
                        ]),
                    arm("ArmFront", 2.0, steel, true),
                ]),
                leg("HipFront", 4.0, steel),
            ]),
        ])
}

/// The live state graph, a blend-space bar and a look pad.
fn panel() -> Node {
    let mut nodes = vec![
        Node::rect(
            "Bg",
            vec2(420.0, 530.0),
            Color::hex(0x0d1b2a).with_alpha(0.8),
        )
        .with_position(vec2(-10.0, -10.0)),
        Node::label(
            "Title",
            "AnimationTree · Locomotion (StateMachine)",
            16.0,
            Color::hex(0x8ecae6),
        ),
    ];
    let pos = |n: &str| GRAPH.iter().find(|(s, _)| *s == n).map(|(_, p)| *p);
    for tr in state_machine().transitions {
        let (Some(a), Some(b)) = (pos(&tr.from), pos(&tr.to)) else {
            continue;
        };
        // Offset both directions apart, and mark the head end with a dot.
        let dir = (b - a).normalize();
        let side = vec2(-dir.y, dir.x) * 6.0;
        let (a2, b2) = (a + dir * 32.0 + side, b - dir * 36.0 + side);
        nodes.push(
            Node::line(
                format!("{}-{}", tr.from, tr.to),
                vec![a2, b2],
                3.0,
                Color::WHITE,
            )
            .with_child(Node::circle("Head", 4.0, Color::WHITE).with_position(b2)),
        );
    }
    for (name, at) in GRAPH {
        nodes.push(
            Node::circle(name, 30.0, Color::hex(0x3d4f6b))
                .with_position(at)
                .with_child(
                    Node::label("Name", name, 14.0, Color::WHITE)
                        .with_align(HAlign::Center)
                        .with_position(vec2(0.0, -8.0)),
                ),
        );
    }
    // The root blend tree, as a row of boxes with the attack feeding Slash.
    let mut row = vec![
        Node::label(
            "L",
            "root BlendTree (X: Slash/request · T: Speed/scale)",
            13.0,
            Color::hex(0x8ecae6),
        )
        .with_position(vec2(0.0, -22.0)),
    ];
    for (i, (name, kind)) in BLEND_NODES.iter().enumerate() {
        let x = i as f32 * 100.0;
        if i > 0 {
            row.push(
                Node::rect(format!("Link{i}"), vec2(14.0, 2.0), Color::hex(0x8d99ae))
                    .with_position(vec2(x - 14.0, 17.0)),
            );
        }
        let mut b = Node::rect(*name, vec2(86.0, 36.0), Color::hex(0x3d4f6b))
            .with_position(vec2(x, 0.0))
            .with_child(
                Node::label("Name", *name, 13.0, Color::WHITE)
                    .with_align(HAlign::Center)
                    .with_position(vec2(43.0, 2.0)),
            );
        let sub = if *name == "Speed" { "scale 1.00" } else { kind };
        b = b.with_child(
            Node::label("Value", sub, 11.0, Color::hex(0xc9d6df))
                .with_align(HAlign::Center)
                .with_position(vec2(43.0, 19.0)),
        );
        row.push(b);
    }
    row.push(
        Node::label(
            "Shot",
            "attack → shot (arms only)",
            11.0,
            Color::hex(0xc9d6df),
        )
        .with_position(vec2(96.0, 40.0)),
    );
    nodes.push(
        Node::node2d("Tree")
            .with_position(vec2(0.0, 252.0))
            .with_children(row),
    );
    nodes.push(
        Node::node2d("Blend")
            .with_position(vec2(20.0, 348.0))
            .with_children([
                Node::label(
                    "L",
                    "Locomotion/Move/blend_position",
                    13.0,
                    Color::hex(0x8ecae6),
                )
                .with_position(vec2(-10.0, -26.0)),
                Node::rect("Bar", vec2(200.0, 4.0), Color::hex(0x8d99ae))
                    .with_position(vec2(0.0, -2.0)),
                Node::circle("P0", 4.0, Color::WHITE),
                Node::circle("P1", 4.0, Color::WHITE).with_position(vec2(90.0, 0.0)),
                Node::circle("P2", 4.0, Color::WHITE).with_position(vec2(200.0, 0.0)),
                Node::circle("Marker", 7.0, Color::hex(0xf4a261)),
            ]),
    );
    nodes.push(
        Node::node2d("Look")
            .with_position(vec2(330.0, 348.0))
            .with_children([
                Node::rect("Pad", vec2(80.0, 80.0), Color::hex(0x1b263b))
                    .with_position(vec2(-40.0, -40.0)),
                Node::label("L", "Look 2D", 13.0, Color::hex(0x8ecae6))
                    .with_position(vec2(-40.0, -60.0)),
                Node::circle("Ahead", 3.0, Color::WHITE).with_position(vec2(40.0, 0.0)),
                Node::circle("Back", 3.0, Color::WHITE).with_position(vec2(-40.0, 0.0)),
                Node::circle("Up", 3.0, Color::WHITE).with_position(vec2(0.0, -40.0)),
                Node::circle("Down", 3.0, Color::WHITE).with_position(vec2(0.0, 40.0)),
                Node::circle("Marker", 6.0, Color::hex(0xf4a261)),
            ]),
    );
    nodes.push(Node::label("Info", "", 13.0, Color::WHITE).with_position(vec2(0.0, 396.0)));
    Node::node2d("Panel")
        .with_position(vec2(W - 420.0, 20.0))
        .with_children(nodes)
}

fn main() {
    let config = AppConfig::new("RGE AnimationTree")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x1d2d44);
        tree.input.add_action("jump", [Key::Space, Key::W, Key::Up]);
        tree.input.add_action("attack", [Key::X, Key::K]);
        tree.input.add_action("ui_left", [Key::A]);
        tree.input.add_action("ui_right", [Key::D]);
        tree.input.add_action("attack", [MouseButton::Left]);

        let mut main = AnimationTree::new(blend_tree());
        for (name, anim) in animations() {
            main.add_animation(name, anim);
        }
        let mut look = AnimationTree::new(look_space());
        for (name, anim) in look_animations() {
            look.add_animation(name, anim);
        }
        look.set("blend_position", vec2(1.0, 0.0));

        let root = tree.root();
        tree.add_child(
            root,
            Node::node2d("World").with_children([
                Node::static_body(
                    "Floor",
                    Shape2D::Rect {
                        size: vec2(W * 2.0, 80.0),
                    },
                )
                .with_position(vec2(W * 0.5, FLOOR_Y + 40.0))
                .with_child(
                    Node::rect("Fill", vec2(W * 2.0, 80.0), Color::hex(0x3e5c76))
                        .with_position(vec2(-W, -40.0)),
                ),
                Node::static_body(
                    "Ledge",
                    Shape2D::Rect {
                        size: vec2(220.0, 20.0),
                    },
                )
                .with_position(vec2(260.0, 440.0))
                .with_child(
                    Node::rect("Fill", vec2(220.0, 20.0), Color::hex(0x748cab))
                        .with_position(vec2(-110.0, -10.0)),
                ),
                Node::character_body(
                    "Hero",
                    Shape2D::Rect {
                        size: vec2(26.0, 56.0) * SCALE,
                    },
                )
                .with_position(vec2(260.0, 380.0))
                .with_script(Hero {
                    facing: 1.0,
                    blend: 0.0,
                    slash: 0.0,
                    log: Vec::new(),
                })
                .with_children([
                    knight(),
                    Node::animation_tree(
                        "Tree",
                        main.with_process_callback(AnimationProcess::Physics),
                    ),
                    Node::animation_tree("LookTree", look),
                ]),
                Node::canvas_layer("Hud", 1).with_children([
                    panel(),
                    Node::label(
                        "Help",
                        "←/→ move · Shift run · Space jump · X / click attack · T slow motion · mouse look",
                        16.0,
                        Color::hex(0xe0e1dd),
                    )
                    .with_position(vec2(16.0, 14.0)),
                ]),
            ]),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

//! Godot's `AnimationTree`: blends the animations of a library through a tree
//! of animation nodes, which are state machines, 1D and 2D blend spaces, blend
//! trees (with `Blend2`, `Add2`, `OneShot`, `TimeScale`… nodes) and plain
//! animations.
//!
//! The tree reads its animations from its own library, or from an
//! `AnimationPlayer` named by [`AnimationTree::anim_player`]. Its
//! *parameters* drive the blending, as in Godot. Parameter paths are the node
//! path inside the tree plus the parameter name, with or without Godot's
//! `parameters/` prefix:
//!
//! - `"Move/blend_position"`: the blend position of the blend space `Move`
//!   (a float for 1D, a `Vec2` for 2D)
//! - `"conditions/on_floor"`: an advance condition of the root state machine
//! - `"Air/conditions/landed"`: a condition of the nested state machine `Air`
//! - `"Slash/request"`: fire the `OneShot` node `Slash` of a blend tree
//!
//! A state machine is driven through its playback ([`AnimationTree::playback_mut`],
//! Godot's `parameters/playback`): `travel` walks the shortest path of
//! transitions, `start` jumps, and transitions in `Auto` mode follow their
//! advance conditions by themselves.

use std::collections::{BTreeMap, HashMap};

use glam::{Quat, Vec2, Vec3};

use crate::animation::{Animation, AnimationProcess, LoopMode, TrackKind, UpdateMode};
use crate::lists::Tag;
use crate::transform_3d::{turn_between, turned};
use crate::tween::{TweenProperty, TweenValue};
use crate::{NodeId, NodeKind, SceneTree, Variant};

mod blend_tree;
pub use blend_tree::{
    AnimationNodeTransition, BlendTree, BlendTreeNode, Filters, MixNode, OneShot, OneShotMixMode,
    OneShotRequest, TransitionInput,
};

/// Godot's `CMP_EPSILON`: the smallest weight that still counts as blended.
const EPS: f32 = 1e-5;
/// Remaining time of something that never ends (Godot's `HUGE_LENGTH`).
const HUGE_LENGTH: f32 = 1e9;

#[cfg(feature = "scene")]
mod serde_vec2 {
    use glam::Vec2;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &Vec2, s: S) -> Result<S::Ok, S::Error> {
        (v.x, v.y).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec2, D::Error> {
        let (x, y) = <(f32, f32)>::deserialize(d)?;
        Ok(Vec2::new(x, y))
    }

    pub mod opt {
        use super::*;

        pub fn serialize<S: Serializer>(v: &Option<Vec2>, s: S) -> Result<S::Ok, S::Error> {
            v.map(|v| (v.x, v.y)).serialize(s)
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec2>, D::Error> {
            Ok(Option::<(f32, f32)>::deserialize(d)?.map(|(x, y)| Vec2::new(x, y)))
        }
    }
}

// ---------------------------------------------------------------------------
// Resources
// ---------------------------------------------------------------------------

/// The direction an [`AnimationNodeAnimation`] plays its animation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum PlayMode {
    #[default]
    Forward,
    Backward,
}

/// Plays one animation of the library (Godot's `AnimationNodeAnimation`).
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub struct AnimationNodeAnimation {
    pub animation: String,
    #[cfg_attr(feature = "scene", serde(default))]
    pub play_mode: PlayMode,
    /// Advances by the frame's delta right when (re)started, instead of
    /// showing time 0 for one frame.
    #[cfg_attr(feature = "scene", serde(default))]
    pub advance_on_start: bool,
}

/// A node of an [`AnimationTree`].
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum AnimationNode {
    Animation(AnimationNodeAnimation),
    BlendSpace1D(Box<BlendSpace1D>),
    BlendSpace2D(Box<BlendSpace2D>),
    StateMachine(Box<StateMachine>),
    BlendTree(Box<BlendTree>),
    /// Only inside a [`BlendTree`]; see [`AnimationNode::blend2`].
    Blend2(MixNode),
    /// Only inside a [`BlendTree`]; see [`AnimationNode::blend3`].
    Blend3(MixNode),
    /// Only inside a [`BlendTree`]; see [`AnimationNode::add2`].
    Add2(MixNode),
    /// Only inside a [`BlendTree`]; see [`AnimationNode::add3`].
    Add3(MixNode),
    /// Only inside a [`BlendTree`]; see [`AnimationNode::sub2`].
    Sub2(MixNode),
    /// Only inside a [`BlendTree`].
    OneShot(Box<OneShot>),
    /// Only inside a [`BlendTree`]; see [`AnimationNode::time_scale`].
    TimeScale,
    /// Only inside a [`BlendTree`]; see [`AnimationNode::time_seek`].
    TimeSeek,
    /// Only inside a [`BlendTree`].
    Transition(Box<AnimationNodeTransition>),
}

impl Default for AnimationNode {
    fn default() -> Self {
        Self::StateMachine(Box::default())
    }
}

impl AnimationNode {
    /// A node playing the library's animation `name`.
    pub fn animation(name: &str) -> Self {
        Self::Animation(AnimationNodeAnimation {
            animation: name.to_owned(),
            ..Default::default()
        })
    }

    /// The same, played backwards.
    pub fn animation_backward(name: &str) -> Self {
        Self::Animation(AnimationNodeAnimation {
            animation: name.to_owned(),
            play_mode: PlayMode::Backward,
            ..Default::default()
        })
    }

    /// The child node at `path` (`"Move"`, `"Air/Jump"`); `""` is this node.
    pub fn find(&self, path: &str) -> Option<&AnimationNode> {
        let mut node = self;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            node = node.child(part)?;
        }
        Some(node)
    }

    /// Mutable access to the child node at `path`.
    pub fn find_mut(&mut self, path: &str) -> Option<&mut AnimationNode> {
        let mut node = self;
        for part in path.split('/').filter(|p| !p.is_empty()) {
            node = node.child_mut(part)?;
        }
        Some(node)
    }

    fn child(&self, name: &str) -> Option<&AnimationNode> {
        match self {
            Self::StateMachine(sm) => sm.states.get(name).map(|s| &s.node),
            Self::BlendSpace1D(b) => b.points.iter().find(|p| p.name == name).map(|p| &p.node),
            Self::BlendSpace2D(b) => b.points.iter().find(|p| p.name == name).map(|p| &p.node),
            Self::BlendTree(b) => b.node(name),
            _ => None,
        }
    }

    fn child_mut(&mut self, name: &str) -> Option<&mut AnimationNode> {
        match self {
            Self::StateMachine(sm) => sm.states.get_mut(name).map(|s| &mut s.node),
            Self::BlendSpace1D(b) => b
                .points
                .iter_mut()
                .find(|p| p.name == name)
                .map(|p| &mut p.node),
            Self::BlendSpace2D(b) => b
                .points
                .iter_mut()
                .find(|p| p.name == name)
                .map(|p| &mut p.node),
            Self::BlendTree(b) => b.node_mut(name),
            _ => None,
        }
    }

    /// Triangulates 2D blend spaces whose points changed (`auto_triangles`).
    fn prepare(&mut self) {
        match self {
            Self::StateMachine(sm) => sm.states.values_mut().for_each(|s| s.node.prepare()),
            Self::BlendSpace1D(b) => b.points.iter_mut().for_each(|p| p.node.prepare()),
            Self::BlendSpace2D(b) => {
                if b.auto_triangles && b.triangles_dirty {
                    b.triangulate();
                }
                b.points.iter_mut().for_each(|p| p.node.prepare());
            }
            Self::BlendTree(b) => b.nodes.values_mut().for_each(|n| n.node.prepare()),
            _ => {}
        }
    }
}

impl From<AnimationNodeAnimation> for AnimationNode {
    fn from(a: AnimationNodeAnimation) -> Self {
        Self::Animation(a)
    }
}

impl From<BlendSpace1D> for AnimationNode {
    fn from(b: BlendSpace1D) -> Self {
        Self::BlendSpace1D(Box::new(b))
    }
}

impl From<BlendSpace2D> for AnimationNode {
    fn from(b: BlendSpace2D) -> Self {
        Self::BlendSpace2D(Box::new(b))
    }
}

impl From<StateMachine> for AnimationNode {
    fn from(s: StateMachine) -> Self {
        Self::StateMachine(Box::new(s))
    }
}

/// How a blend space mixes its points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum BlendSpaceMode {
    /// Linear interpolation between the points around the blend position.
    #[default]
    Interpolated,
    /// Only the closest point plays (frame-by-frame 2D animations).
    Discrete,
    /// Like `Discrete`, but a newly closest point starts where the last one was.
    DiscreteCarry,
}

/// How the animations of a blend space advance together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum SyncMode {
    /// Animations with no weight are frozen.
    #[default]
    None,
    /// Animations with no weight keep advancing.
    Independent,
    /// All animations are time-scaled to one cycle whose length is the
    /// weighted mean of the active animations' lengths (good for walk cycles).
    CyclicMutable,
    /// All animations are time-scaled to complete one cycle in `cyclic_length`.
    CyclicConstant,
}

/// A point of a [`BlendSpace1D`].
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub struct BlendPoint1D {
    pub name: String,
    pub node: AnimationNode,
    pub position: f32,
}

/// Blends the animations of points on an axis by the `blend_position`
/// parameter (Godot's `AnimationNodeBlendSpace1D`), for example idle, walk and
/// run by speed.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "scene", serde(default))]
pub struct BlendSpace1D {
    pub points: Vec<BlendPoint1D>,
    pub min_space: f32,
    pub max_space: f32,
    /// Position increment for editors.
    pub snap: f32,
    pub value_label: String,
    pub blend_mode: BlendSpaceMode,
    pub sync_mode: SyncMode,
    /// The cycle length for [`SyncMode::CyclicConstant`].
    pub cyclic_length: f32,
}

impl Default for BlendSpace1D {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            min_space: -1.0,
            max_space: 1.0,
            snap: 0.1,
            value_label: "value".to_owned(),
            blend_mode: BlendSpaceMode::Interpolated,
            sync_mode: SyncMode::None,
            cyclic_length: 0.0,
        }
    }
}

/// A free point name: the animation's name if it is unused, else a number.
fn point_name<'a>(node: &AnimationNode, used: impl Iterator<Item = &'a str> + Clone) -> String {
    let taken = |n: &str| used.clone().any(|u| u == n);
    if let AnimationNode::Animation(a) = node
        && !a.animation.is_empty()
        && !taken(&a.animation)
    {
        return a.animation.clone();
    }
    (0..)
        .map(|i: usize| i.to_string())
        .find(|n| !taken(n))
        .unwrap_or_default()
}

impl BlendSpace1D {
    pub fn new(min_space: f32, max_space: f32) -> Self {
        Self {
            min_space,
            max_space,
            ..Default::default()
        }
    }

    /// Adds a point and returns its index. It is named after its animation
    /// when that name is free (see [`BlendSpace1D::find_blend_point_by_name`]).
    pub fn add_blend_point(&mut self, node: impl Into<AnimationNode>, position: f32) -> usize {
        let node = node.into();
        let name = point_name(&node, self.points.iter().map(|p| p.name.as_str()));
        self.points.push(BlendPoint1D {
            name,
            node,
            position,
        });
        self.points.len() - 1
    }

    /// Adds a point playing the animation `animation`.
    pub fn with_point(mut self, animation: &str, position: f32) -> Self {
        self.add_blend_point(AnimationNode::animation(animation), position);
        self
    }

    pub fn with_blend_mode(mut self, mode: BlendSpaceMode) -> Self {
        self.blend_mode = mode;
        self
    }

    pub fn with_sync_mode(mut self, mode: SyncMode) -> Self {
        self.sync_mode = mode;
        self
    }

    pub fn remove_blend_point(&mut self, index: usize) {
        if index < self.points.len() {
            self.points.remove(index);
        }
    }

    pub fn find_blend_point_by_name(&self, name: &str) -> Option<usize> {
        self.points.iter().position(|p| p.name == name)
    }

    /// The weight of each point at `blend_position` (Godot's interpolation).
    pub fn weights(&self, blend_position: f32) -> Vec<f32> {
        weights_1d(self, blend_position).0
    }
}

/// A point of a [`BlendSpace2D`].
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub struct BlendPoint2D {
    pub name: String,
    pub node: AnimationNode,
    #[cfg_attr(feature = "scene", serde(with = "serde_vec2"))]
    pub position: Vec2,
}

/// Blends the animations of points on a plane by the `blend_position`
/// parameter (Godot's `AnimationNodeBlendSpace2D`), for example eight walk
/// directions. The points are triangulated (Delaunay), and a position is
/// blended from the three corners of the triangle around it.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "scene", serde(default))]
pub struct BlendSpace2D {
    pub points: Vec<BlendPoint2D>,
    /// Triangles as indices into `points`.
    pub triangles: Vec<[usize; 3]>,
    /// Triangulates again whenever points are added or removed.
    pub auto_triangles: bool,
    #[cfg_attr(feature = "scene", serde(with = "serde_vec2"))]
    pub min_space: Vec2,
    #[cfg_attr(feature = "scene", serde(with = "serde_vec2"))]
    pub max_space: Vec2,
    #[cfg_attr(feature = "scene", serde(with = "serde_vec2"))]
    pub snap: Vec2,
    pub x_label: String,
    pub y_label: String,
    pub blend_mode: BlendSpaceMode,
    pub sync_mode: SyncMode,
    pub cyclic_length: f32,
    #[cfg_attr(feature = "scene", serde(skip, default = "yes"))]
    triangles_dirty: bool,
}

#[cfg(feature = "scene")]
fn yes() -> bool {
    true
}

impl Default for BlendSpace2D {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            triangles: Vec::new(),
            auto_triangles: true,
            min_space: Vec2::splat(-1.0),
            max_space: Vec2::splat(1.0),
            snap: Vec2::splat(0.1),
            x_label: "x".to_owned(),
            y_label: "y".to_owned(),
            blend_mode: BlendSpaceMode::Interpolated,
            sync_mode: SyncMode::None,
            cyclic_length: 0.0,
            triangles_dirty: true,
        }
    }
}

impl BlendSpace2D {
    pub fn new(min_space: Vec2, max_space: Vec2) -> Self {
        Self {
            min_space,
            max_space,
            ..Default::default()
        }
    }

    pub fn add_blend_point(&mut self, node: impl Into<AnimationNode>, position: Vec2) -> usize {
        let node = node.into();
        let name = point_name(&node, self.points.iter().map(|p| p.name.as_str()));
        self.points.push(BlendPoint2D {
            name,
            node,
            position,
        });
        self.triangles_dirty = true;
        if self.auto_triangles {
            self.triangulate();
        }
        self.points.len() - 1
    }

    pub fn with_point(mut self, animation: &str, position: Vec2) -> Self {
        self.add_blend_point(AnimationNode::animation(animation), position);
        self
    }

    pub fn with_blend_mode(mut self, mode: BlendSpaceMode) -> Self {
        self.blend_mode = mode;
        self
    }

    pub fn with_sync_mode(mut self, mode: SyncMode) -> Self {
        self.sync_mode = mode;
        self
    }

    /// Removes a point and the triangles that use it.
    pub fn remove_blend_point(&mut self, index: usize) {
        if index >= self.points.len() {
            return;
        }
        self.points.remove(index);
        self.triangles.retain(|t| !t.contains(&index));
        for t in &mut self.triangles {
            for i in t.iter_mut() {
                if *i > index {
                    *i -= 1;
                }
            }
        }
        if self.auto_triangles {
            self.triangulate();
        }
    }

    pub fn set_blend_point_position(&mut self, index: usize, position: Vec2) {
        if let Some(p) = self.points.get_mut(index) {
            p.position = position;
            if self.auto_triangles {
                self.triangulate();
            }
        }
    }

    pub fn find_blend_point_by_name(&self, name: &str) -> Option<usize> {
        self.points.iter().position(|p| p.name == name)
    }

    /// Adds a triangle by hand (with `auto_triangles` off).
    pub fn add_triangle(&mut self, a: usize, b: usize, c: usize) {
        let n = self.points.len();
        if a < n && b < n && c < n && a != b && b != c && a != c {
            self.triangles.push([a, b, c]);
        }
    }

    /// Recomputes `triangles` as the Delaunay triangulation of the points.
    pub fn triangulate(&mut self) {
        let pts: Vec<Vec2> = self.points.iter().map(|p| p.position).collect();
        self.triangles = delaunay(&pts);
        self.triangles_dirty = false;
    }

    /// The weight of each point at `blend_position` (Godot's interpolation).
    pub fn weights(&self, blend_position: Vec2) -> Vec<f32> {
        weights_2d(self, blend_position).0
    }
}

/// When a state machine transition is taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum SwitchMode {
    /// Right away; the new state starts from its beginning.
    #[default]
    Immediate,
    /// Right away, and the new state continues at the old state's position.
    Sync,
    /// When the current state's animation ends (minus the cross-fade time).
    AtEnd,
}

/// Whether a transition is used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum AdvanceMode {
    /// Never.
    Disabled,
    /// Only on the path of a `travel`.
    #[default]
    Enabled,
    /// By itself, when its `advance_condition` (if any) is true; also by `travel`.
    Auto,
}

/// The settings of a transition (Godot's `AnimationNodeStateMachineTransition`).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "scene", serde(default))]
pub struct StateMachineTransition {
    pub switch_mode: SwitchMode,
    pub advance_mode: AdvanceMode,
    /// A boolean parameter (`"conditions/<name>"`) that must be true for an
    /// `Auto` transition.
    pub advance_condition: String,
    /// Lower values are preferred, by `travel` and by `Auto` transitions.
    pub priority: u32,
    /// Seconds of cross-fade from the old state into the new one.
    pub xfade_time: f32,
    /// Easing of the cross-fade, as Godot's `ease()` curve (1 is linear).
    /// Godot uses a `Curve` resource here.
    pub xfade_ease: f32,
    /// Plays the new state from its beginning.
    pub reset: bool,
    /// With `AtEnd`, leaves a looping state at the end of its current cycle.
    pub break_loop_at_end: bool,
}

impl Default for StateMachineTransition {
    fn default() -> Self {
        Self {
            switch_mode: SwitchMode::Immediate,
            advance_mode: AdvanceMode::Enabled,
            advance_condition: String::new(),
            priority: 1,
            xfade_time: 0.0,
            xfade_ease: 1.0,
            reset: true,
            break_loop_at_end: false,
        }
    }
}

impl StateMachineTransition {
    /// An `Immediate` transition used by `travel`.
    pub fn new() -> Self {
        Self::default()
    }

    /// A transition taken by itself (`AdvanceMode::Auto`).
    pub fn auto() -> Self {
        Self {
            advance_mode: AdvanceMode::Auto,
            ..Self::default()
        }
    }

    /// Taken by itself when the current state's animation ends.
    pub fn at_end() -> Self {
        Self {
            switch_mode: SwitchMode::AtEnd,
            advance_mode: AdvanceMode::Auto,
            ..Self::default()
        }
    }

    /// Requires the boolean parameter `conditions/<name>`, and makes the
    /// transition `Auto` (conditions are only checked in that mode).
    pub fn with_condition(mut self, name: &str) -> Self {
        self.advance_condition = name.to_owned();
        self.advance_mode = AdvanceMode::Auto;
        self
    }

    pub fn with_xfade(mut self, seconds: f32) -> Self {
        self.xfade_time = seconds.max(0.0);
        self
    }

    pub fn with_switch_mode(mut self, mode: SwitchMode) -> Self {
        self.switch_mode = mode;
        self
    }

    pub fn with_advance_mode(mut self, mode: AdvanceMode) -> Self {
        self.advance_mode = mode;
        self
    }

    pub fn with_priority(mut self, priority: u32) -> Self {
        self.priority = priority;
        self
    }

    pub fn with_reset(mut self, reset: bool) -> Self {
        self.reset = reset;
        self
    }

    pub fn with_break_loop_at_end(mut self, value: bool) -> Self {
        self.break_loop_at_end = value;
        self
    }
}

/// A state of a [`StateMachine`].
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub struct State {
    pub node: AnimationNode,
    /// Position in the graph. When every state on a route has one, `travel`
    /// prefers short distances (as in Godot's editor graph); otherwise each
    /// transition costs 1.
    #[cfg_attr(
        feature = "scene",
        serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "serde_vec2::opt"
        )
    )]
    pub position: Option<Vec2>,
}

/// A transition between two states.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub struct Transition {
    pub from: String,
    pub to: String,
    #[cfg_attr(feature = "scene", serde(default))]
    pub settings: StateMachineTransition,
}

/// States connected by transitions (Godot's `AnimationNodeStateMachine`).
/// `"Start"` and `"End"` always exist: the machine starts at `Start`, so add
/// an `Auto` transition from it to the first state.
///
/// ```
/// # use rge_core::*;
/// let sm = StateMachine::new()
///     .with_state("Idle", AnimationNode::animation("idle"))
///     .with_state("Run", AnimationNode::animation("run"))
///     .with_transition("Start", "Idle", StateMachineTransition::auto())
///     .with_transition("Idle", "Run", StateMachineTransition::new().with_condition("moving").with_xfade(0.2))
///     .with_transition("Run", "Idle", StateMachineTransition::new().with_xfade(0.2));
/// assert!(sm.has_transition("Idle", "Run"));
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "scene", serde(default))]
pub struct StateMachine {
    pub states: BTreeMap<String, State>,
    pub transitions: Vec<Transition>,
    /// Lets `travel` to the current state restart it.
    pub allow_transition_to_self: bool,
}

pub const START_STATE: &str = "Start";
pub const END_STATE: &str = "End";

impl StateMachine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(&mut self, name: &str, node: impl Into<AnimationNode>) {
        if name == START_STATE || name == END_STATE || name.contains('/') || name.is_empty() {
            log::warn!("StateMachine: '{name}' is not a valid state name");
            return;
        }
        self.states.insert(
            name.to_owned(),
            State {
                node: node.into(),
                position: None,
            },
        );
    }

    pub fn with_state(mut self, name: &str, node: impl Into<AnimationNode>) -> Self {
        self.add_node(name, node);
        self
    }

    /// Adds a state at a graph position (used by `travel` to rank routes).
    pub fn with_state_at(
        mut self,
        name: &str,
        node: impl Into<AnimationNode>,
        position: Vec2,
    ) -> Self {
        self.add_node(name, node);
        if let Some(s) = self.states.get_mut(name) {
            s.position = Some(position);
        }
        self
    }

    /// Removes a state and its transitions.
    pub fn remove_node(&mut self, name: &str) {
        self.states.remove(name);
        self.transitions.retain(|t| t.from != name && t.to != name);
    }

    pub fn has_node(&self, name: &str) -> bool {
        name == START_STATE || name == END_STATE || self.states.contains_key(name)
    }

    /// Adds (or replaces) the transition `from` → `to`.
    pub fn add_transition(&mut self, from: &str, to: &str, settings: StateMachineTransition) {
        if !self.has_node(from) || !self.has_node(to) {
            log::warn!("StateMachine: no state for transition '{from}' -> '{to}'");
            return;
        }
        if from == END_STATE || to == START_STATE {
            log::warn!("StateMachine: transitions can't leave End or enter Start");
            return;
        }
        if let Some(t) = self
            .transitions
            .iter_mut()
            .find(|t| t.from == from && t.to == to)
        {
            t.settings = settings;
            return;
        }
        self.transitions.push(Transition {
            from: from.to_owned(),
            to: to.to_owned(),
            settings,
        });
    }

    pub fn with_transition(
        mut self,
        from: &str,
        to: &str,
        settings: StateMachineTransition,
    ) -> Self {
        self.add_transition(from, to, settings);
        self
    }

    pub fn remove_transition(&mut self, from: &str, to: &str) {
        self.transitions.retain(|t| !(t.from == from && t.to == to));
    }

    pub fn has_transition(&self, from: &str, to: &str) -> bool {
        self.transitions
            .iter()
            .any(|t| t.from == from && t.to == to)
    }

    pub fn transition(&self, from: &str, to: &str) -> Option<&StateMachineTransition> {
        self.transitions
            .iter()
            .find(|t| t.from == from && t.to == to)
            .map(|t| &t.settings)
    }

    pub fn transition_mut(&mut self, from: &str, to: &str) -> Option<&mut StateMachineTransition> {
        self.transitions
            .iter_mut()
            .find(|t| t.from == from && t.to == to)
            .map(|t| &mut t.settings)
    }

    fn position(&self, state: &str) -> Option<Vec2> {
        self.states.get(state).and_then(|s| s.position)
    }

    /// Travel cost of a transition: distance in the graph times priority.
    fn cost(&self, t: &Transition) -> f32 {
        let d = match (self.position(&t.from), self.position(&t.to)) {
            (Some(a), Some(b)) => a.distance(b),
            _ => 1.0,
        };
        d * t.settings.priority as f32
    }

    /// Godot's A* over the transition graph: the states after `current` on
    /// the cheapest route to `target`, or `None` if there is no route.
    fn travel_path(&self, current: &str, target: &str) -> Option<Vec<String>> {
        struct Cost {
            prev: String,
            distance: f32,
        }
        let heuristic = |s: &str| match (self.position(s), self.position(target)) {
            (Some(a), Some(b)) => a.distance(b),
            _ => 0.0,
        };
        let usable = |t: &&Transition| t.settings.advance_mode != AdvanceMode::Disabled;
        let mut costs: HashMap<&str, Cost> = HashMap::new();
        let mut open: Vec<usize> = Vec::new();
        let mut found = false;
        for (i, t) in self.transitions.iter().enumerate() {
            if !usable(&t) || t.from != current {
                continue;
            }
            open.push(i);
            costs.insert(
                &t.to,
                Cost {
                    prev: current.to_owned(),
                    distance: self.cost(t),
                },
            );
            if t.to == target {
                found = true;
                break;
            }
        }
        while !found && !open.is_empty() {
            let (best, _) = open
                .iter()
                .enumerate()
                .map(|(k, &i)| {
                    let to = &self.transitions[i].to;
                    (k, costs[to.as_str()].distance + heuristic(to))
                })
                .fold((0, f32::MAX), |acc, x| if x.1 < acc.1 { x } else { acc });
            let (prev, at) = {
                let t = &self.transitions[open[best]];
                (t.from.as_str(), t.to.as_str())
            };
            for (i, t) in self.transitions.iter().enumerate() {
                if !usable(&t) || t.from != at || t.to == prev {
                    continue;
                }
                let distance = self.cost(t) + costs[t.from.as_str()].distance;
                if let Some(c) = costs.get_mut(t.to.as_str()) {
                    if distance < c.distance {
                        c.distance = distance;
                        c.prev = t.from.clone();
                    }
                } else {
                    costs.insert(
                        &t.to,
                        Cost {
                            prev: t.from.clone(),
                            distance,
                        },
                    );
                    open.push(i);
                    if t.to == target {
                        found = true;
                        break;
                    }
                }
            }
            if !found {
                open.remove(best);
            }
        }
        if !found {
            return None;
        }
        let mut path = Vec::new();
        let mut at = target.to_owned();
        while at != current {
            let prev = costs.get(at.as_str())?.prev.clone();
            path.push(at);
            at = prev;
            if path.len() > self.transitions.len() + 1 {
                return None;
            }
        }
        path.reverse();
        Some(path)
    }
}

// ---------------------------------------------------------------------------
// Playback
// ---------------------------------------------------------------------------

/// Timing reported by a processed node (Godot's `NodeTimeInfo`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct TimeInfo {
    length: f32,
    position: f32,
    /// How far the node's time moved this frame.
    delta: f32,
    loop_mode: LoopMode,
    will_end: bool,
    is_infinity: bool,
}

impl TimeInfo {
    fn remain(&self, break_loop: bool) -> f32 {
        let looping = self.loop_mode != LoopMode::None;
        if (looping && !break_loop) || self.is_infinity {
            return HUGE_LENGTH;
        }
        if looping && break_loop && self.will_end {
            return 0.0;
        }
        let r = self.length - self.position;
        if r.abs() < EPS { 0.0 } else { r }
    }
}

/// The running state of a [`StateMachine`] (Godot's
/// `AnimationNodeStateMachinePlayback`). Requests take effect when the tree
/// is next processed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StateMachinePlayback {
    current: String,
    fading_from: String,
    fading_time: f32,
    fading_pos: f32,
    fade_ease: f32,
    path: Vec<String>,
    playing: bool,
    start_request: String,
    travel_request: String,
    reset_request: bool,
    reset_request_on_teleport: bool,
    reset_for_fading_from: bool,
    teleport_request: bool,
    stop_request: bool,
    next_request: bool,
    current_nti: TimeInfo,
    fading_from_nti: TimeInfo,
}

impl StateMachinePlayback {
    /// Goes to `state` along the cheapest route of transitions. With no
    /// route, it teleports there (restarting it if it is the current state
    /// and `reset_on_teleport`). `"Air/Jump"` also travels inside the nested
    /// state machine `Air`.
    pub fn travel(&mut self, state: &str) {
        self.travel_with(state, true);
    }

    pub fn travel_with(&mut self, state: &str, reset_on_teleport: bool) {
        self.travel_request = state.to_owned();
        self.reset_request_on_teleport = reset_on_teleport;
        self.stop_request = false;
    }

    /// Jumps to `state`, from its beginning when `reset`.
    pub fn start(&mut self, state: &str, reset: bool) {
        self.travel_request.clear();
        self.path.clear();
        self.reset_request = reset;
        self.start_request = state.to_owned();
        self.stop_request = false;
    }

    /// Takes the next transition of the travel path (or an `Auto` one) now.
    pub fn next(&mut self) {
        self.next_request = true;
    }

    pub fn stop(&mut self) {
        self.stop_request = true;
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// True at the `End` state with no cross-fade left.
    pub fn is_end(&self) -> bool {
        self.current == END_STATE && self.fading_from.is_empty()
    }

    /// The current state. During a cross-fade this is already the new state.
    pub fn current_node(&self) -> &str {
        &self.current
    }

    /// The state being faded out, or `""`.
    pub fn fading_from_node(&self) -> &str {
        &self.fading_from
    }

    /// The states still to go through on a `travel`.
    pub fn travel_path(&self) -> &[String] {
        &self.path
    }

    pub fn current_play_position(&self) -> f32 {
        self.current_nti.position
    }

    pub fn current_length(&self) -> f32 {
        self.current_nti.length
    }

    pub fn fading_from_play_position(&self) -> f32 {
        if self.fading_from.is_empty() {
            0.0
        } else {
            self.fading_from_nti.position
        }
    }

    pub fn fading_length(&self) -> f32 {
        if self.fading_from.is_empty() {
            0.0
        } else {
            self.fading_time
        }
    }

    pub fn fading_position(&self) -> f32 {
        if self.fading_from.is_empty() {
            0.0
        } else {
            self.fading_pos
        }
    }
}

// ---------------------------------------------------------------------------
// The AnimationTree node
// ---------------------------------------------------------------------------

/// Per-node runtime values (Godot's `current_position` and friends).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Instance {
    position: f32,
    length: f32,
    backward: bool,
    closest: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
struct CachedTrack {
    target: NodeId,
    property: TweenProperty,
    init: TweenValue,
    /// Σ weight × (value − init) of continuous tracks.
    acc: TweenValue,
    total: f32,
    continuous: bool,
    /// The discrete value with the highest weight.
    dominant: Option<(f32, TweenValue)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct TrackCache {
    tracks: Vec<CachedTrack>,
    /// For each animation, the cache index of each of its tracks.
    by_animation: HashMap<String, Vec<Option<usize>>>,
}

/// An animation sampled this frame.
#[derive(Clone, Debug, PartialEq)]
struct Contribution {
    animation: String,
    time: f32,
    weight: f32,
    /// Filters that scale some tracks' weights.
    layer: Option<u32>,
    /// Times passed, for method keys: `(lo, hi, include_lo)`.
    spans: Vec<(f32, f32, bool)>,
}

/// State of an `AnimationTree` node: the root [`AnimationNode`], its
/// parameters and playbacks. Emits `animation_started` and
/// `animation_finished` (animation name) for non-looping animations, and
/// `state_started` / `state_finished` (state, state machine path) as state
/// machines move, like Godot's playback signals.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationTree {
    /// The root node, usually a [`StateMachine`] (Godot's `tree_root`).
    pub tree_root: AnimationNode,
    pub(crate) animations: BTreeMap<String, Animation>,
    /// Path (from this node) of an `AnimationPlayer` whose animations and
    /// `root_node` to use instead of this tree's own.
    pub anim_player: Option<String>,
    /// Track paths are relative to this node (default: the tree's parent).
    pub root_node: String,
    /// When false the tree is not processed and nothing is written.
    pub active: bool,
    /// Blends toward each property's initial value where weights add up to
    /// less than 1 (Godot's default), instead of normalizing the weights.
    /// The initial value is the first key of a `RESET` animation if there is
    /// one, else the property's value when the tree first ran.
    pub deterministic: bool,
    pub process_callback: AnimationProcess,
    params: BTreeMap<String, Variant>,
    instances: HashMap<String, Instance>,
    playbacks: BTreeMap<String, StateMachinePlayback>,
    /// OneShot and Transition states, by node path.
    node_states: HashMap<String, blend_tree::NodeState>,
    /// For OneShot's random restart delays.
    rng: u64,
    started: bool,
    cache: Option<TrackCache>,
}

impl Default for AnimationTree {
    fn default() -> Self {
        Self {
            tree_root: AnimationNode::default(),
            animations: BTreeMap::new(),
            anim_player: None,
            root_node: "..".to_owned(),
            active: true,
            deterministic: true,
            process_callback: AnimationProcess::Idle,
            params: BTreeMap::new(),
            instances: HashMap::new(),
            playbacks: BTreeMap::new(),
            node_states: HashMap::new(),
            rng: 0x9E37_79B9_7F4A_7C15,
            started: true,
            cache: None,
        }
    }
}

/// `"parameters/Move/blend_position"` → `"Move/blend_position"`.
fn param_key(path: &str) -> &str {
    let p = path.strip_prefix("parameters/").unwrap_or(path);
    p.strip_prefix('/').unwrap_or(p)
}

fn join(base: &str, name: &str) -> String {
    if base.is_empty() {
        name.to_owned()
    } else {
        format!("{base}/{name}")
    }
}

impl AnimationTree {
    pub fn new(root: impl Into<AnimationNode>) -> Self {
        Self {
            tree_root: root.into(),
            ..Self::default()
        }
    }

    pub fn with_animation(mut self, name: &str, animation: Animation) -> Self {
        self.add_animation(name, animation);
        self
    }

    /// Uses the animations (and `root_node`) of the `AnimationPlayer` at `path`.
    pub fn with_anim_player(mut self, path: &str) -> Self {
        self.anim_player = Some(path.to_owned());
        self
    }

    pub fn with_process_callback(mut self, mode: AnimationProcess) -> Self {
        self.process_callback = mode;
        self
    }

    pub fn add_animation(&mut self, name: &str, animation: Animation) {
        self.animations.insert(name.to_owned(), animation);
        self.cache = None;
    }

    pub fn remove_animation(&mut self, name: &str) -> Option<Animation> {
        self.cache = None;
        self.animations.remove(name)
    }

    pub fn animation(&self, name: &str) -> Option<&Animation> {
        self.animations.get(name)
    }

    pub fn animation_names(&self) -> impl Iterator<Item = &str> {
        self.animations.keys().map(String::as_str)
    }

    /// Sets a parameter (`"Move/blend_position"`, `"conditions/on_floor"`;
    /// Godot's `parameters/` prefix is optional).
    pub fn set(&mut self, path: &str, value: impl Into<Variant>) {
        self.params.insert(param_key(path).to_owned(), value.into());
    }

    /// A parameter's value, `Nil` if it was never set. The read-only
    /// `"<node>/current_position"` and `"<node>/current_length"` give a node's
    /// playback time, as in Godot; a OneShot's `active` and
    /// `internal_active` and a Transition's `current_state` and
    /// `current_index` its state.
    pub fn get(&self, path: &str) -> Variant {
        let key = param_key(path);
        let (node, name) = key.rsplit_once('/').unwrap_or(("", key));
        if let Some(state) = self.node_states.get(node)
            && let Some(v) = blend_tree::node_state_value(state, name, self.tree_root.find(node))
        {
            return v;
        }
        for (suffix, length) in [("current_position", false), ("current_length", true)] {
            if let Some(node) = key.strip_suffix(suffix) {
                let node = node.trim_end_matches('/');
                return self.instances.get(node).map_or(Variant::Nil, |i| {
                    Variant::Float(if length { i.length } else { i.position } as f64)
                });
            }
        }
        self.params.get(key).cloned().unwrap_or_default()
    }

    pub fn with_parameter(mut self, path: &str, value: impl Into<Variant>) -> Self {
        self.set(path, value);
        self
    }

    /// Parameter paths that have been set, sorted.
    pub fn parameters(&self) -> impl Iterator<Item = (&str, &Variant)> {
        self.params.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// The playback of the state machine at `path` (`""` for the root,
    /// `"Air"` for a nested one); Godot's `parameters/playback`.
    pub fn playback(&self, path: &str) -> Option<&StateMachinePlayback> {
        self.playbacks.get(Self::playback_key(path))
    }

    /// Mutable playback, to `travel`, `start` or `stop` (created if needed).
    pub fn playback_mut(&mut self, path: &str) -> &mut StateMachinePlayback {
        let key = Self::playback_key(path).to_owned();
        self.playbacks.entry(key).or_default()
    }

    fn playback_key(path: &str) -> &str {
        let p = param_key(path);
        let p = p.strip_suffix("playback").unwrap_or(p);
        p.trim_end_matches('/')
    }

    /// Forgets the cached tracks and their initial values (call after
    /// changing the animations of the `AnimationPlayer` in use).
    pub fn clear_caches(&mut self) {
        self.cache = None;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct PlaybackInfo {
    time: f32,
    delta: f32,
    seeked: bool,
    /// The absolute weight of the node (its parents' weights multiplied in).
    weight: f32,
    /// Filters applied on the way down, which scale some tracks' weights.
    layer: Option<u32>,
}

/// Everything a node's processing reads and writes.
struct Eval<'a> {
    lib: &'a BTreeMap<String, Animation>,
    params: &'a mut BTreeMap<String, Variant>,
    instances: &'a mut HashMap<String, Instance>,
    playbacks: &'a mut BTreeMap<String, StateMachinePlayback>,
    node_states: &'a mut HashMap<String, blend_tree::NodeState>,
    rng: &'a mut u64,
    /// Filters applied this frame (see [`PlaybackInfo::layer`]).
    layers: Vec<blend_tree::FilterLayer>,
    /// How deep blend tree nodes are nested, against runaway graphs.
    depth: u32,
    out: Vec<Contribution>,
    signals: Vec<(&'static str, Vec<Variant>)>,
}

/// Godot's `Math::pingpong`.
fn pingpong(value: f32, length: f32) -> f32 {
    if length == 0.0 {
        return 0.0;
    }
    let x = (value - length) / (length * 2.0);
    ((x - x.floor()) * length * 2.0 - length).abs()
}

/// Time ranges passed moving `d` from `prev` (both on the animation's own
/// timeline), split at loop seams, for firing method keys.
fn passed_spans(prev: f32, d: f32, length: f32, loop_mode: LoopMode) -> Vec<(f32, f32, bool)> {
    let mut spans = Vec::new();
    if d == 0.0 {
        return spans;
    }
    let next = prev + d;
    let backwards = d < 0.0;
    match loop_mode {
        LoopMode::Linear if length > 0.0 => {
            if !backwards && next >= length {
                spans.push((prev, length, false));
                spans.push((0.0, next.rem_euclid(length), true));
            } else if backwards && next <= 0.0 {
                spans.push((0.0, prev, true));
                spans.push((next.rem_euclid(length), length, false));
            } else {
                spans.push((prev.min(next), prev.max(next), false));
            }
        }
        LoopMode::PingPong if length > 0.0 => {
            if !backwards && next > length {
                spans.push((prev, length, false));
                spans.push(((2.0 * length - next).max(0.0), length, true));
            } else if backwards && next < 0.0 {
                spans.push((0.0, prev, true));
                spans.push((0.0, (-next).min(length), false));
            } else {
                spans.push((prev.min(next), prev.max(next), false));
            }
        }
        _ => {
            let next = next.clamp(0.0, length);
            spans.push((prev.min(next), prev.max(next), false));
        }
    }
    spans
}

impl Eval<'_> {
    fn signal(&mut self, name: &'static str, args: Vec<Variant>) {
        self.signals.push((name, args));
    }

    fn param_f32(&self, key: &str) -> f32 {
        match self.params.get(key) {
            Some(Variant::Float(f)) => *f as f32,
            Some(Variant::Int(i)) => *i as f32,
            _ => 0.0,
        }
    }

    fn param_vec2(&self, key: &str) -> Vec2 {
        match self.params.get(key) {
            Some(Variant::Vec2(v)) => *v,
            _ => Vec2::ZERO,
        }
    }

    fn param_bool(&self, key: &str) -> bool {
        match self.params.get(key) {
            Some(Variant::Bool(b)) => *b,
            Some(Variant::Int(i)) => *i != 0,
            Some(Variant::Float(f)) => *f != 0.0,
            _ => false,
        }
    }

    /// Godot's `AnimationNode::process`: works out the node's time, then
    /// processes it, then stores its time unless only testing.
    fn process(
        &mut self,
        node: &AnimationNode,
        path: &str,
        pi: PlaybackInfo,
        test_only: bool,
    ) -> TimeInfo {
        self.process_in(node, path, pi, test_only, None)
    }

    /// [`Self::process`] for a node that may sit in a blend tree.
    fn process_in(
        &mut self,
        node: &AnimationNode,
        path: &str,
        pi: PlaybackInfo,
        test_only: bool,
        at: Option<blend_tree::InTree<'_>>,
    ) -> TimeInfo {
        let inst = self.instances.get(path).copied().unwrap_or_default();
        let mut pi = pi;
        if !pi.seeked {
            let d = if matches!(node, AnimationNode::Animation(_)) && inst.backward {
                -pi.delta
            } else {
                pi.delta
            };
            pi.time = inst.position + d;
        }
        let nti = match node {
            AnimationNode::Animation(a) => self.process_animation(a, path, inst, pi, test_only),
            AnimationNode::BlendSpace1D(b) => self.process_blend_1d(b, path, inst, pi, test_only),
            AnimationNode::BlendSpace2D(b) => self.process_blend_2d(b, path, inst, pi, test_only),
            AnimationNode::StateMachine(sm) => self.process_state_machine(sm, path, pi, test_only),
            AnimationNode::BlendTree(bt) => self.process_blend_tree(bt, path, pi, test_only),
            other => self.process_tree_node(other, path, inst, pi, test_only, at),
        };
        if !test_only {
            let e = self.instances.entry(path.to_owned()).or_default();
            e.length = nti.length;
            e.position = nti.position;
        }
        nti
    }

    fn process_animation(
        &mut self,
        node: &AnimationNodeAnimation,
        path: &str,
        inst: Instance,
        pi: PlaybackInfo,
        test_only: bool,
    ) -> TimeInfo {
        let Some(anim) = self.lib.get(&node.animation) else {
            return TimeInfo::default();
        };
        let len = anim.length;
        let loop_mode = anim.loop_mode;
        let mut time = pi.time;
        let mut backward = inst.backward;
        let prev = inst.position;
        let node_backward = node.play_mode == PlayMode::Backward;
        let will_end = time + pi.delta >= len - EPS;
        let is_started = pi.seeked && time.abs() < EPS;
        if is_started && node.advance_on_start {
            time = pi.delta;
        }
        match loop_mode {
            LoopMode::Linear => {
                if len > EPS {
                    time = time.rem_euclid(len);
                }
                backward = false;
            }
            LoopMode::PingPong => {
                if len > EPS {
                    if prev >= 0.0 && time < 0.0 || prev <= len && time > len {
                        backward = !backward;
                    }
                    time = pingpong(time, len);
                }
            }
            LoopMode::None => {
                time = time.clamp(0.0, len);
                backward = false;
            }
        }
        let nti = TimeInfo {
            length: len,
            position: time,
            delta: if pi.seeked { time - prev } else { pi.delta },
            loop_mode,
            will_end,
            is_infinity: false,
        };
        if test_only {
            return nti;
        }
        if let Some(e) = self.instances.get_mut(path) {
            e.backward = backward;
        } else {
            self.instances.insert(
                path.to_owned(),
                Instance {
                    backward,
                    ..Instance::default()
                },
            );
        }
        if loop_mode == LoopMode::None {
            if is_started {
                self.signal("animation_started", vec![node.animation.as_str().into()]);
            }
            if prev < len - EPS && time >= len - EPS && !is_started {
                self.signal("animation_finished", vec![node.animation.as_str().into()]);
            }
        }
        if self.max_weight(&pi) <= 0.0 {
            return nti;
        }
        // The animation's own timeline (Backward plays it from the end).
        let to_anim = |t: f32| if node_backward { len - t } else { t };
        let spans = if pi.seeked {
            let t = to_anim(time);
            vec![(t, t, true)]
        } else {
            let moved = if backward { -pi.delta } else { pi.delta };
            let moved = if node_backward { -moved } else { moved };
            passed_spans(to_anim(prev), moved, len, loop_mode)
        };
        self.out.push(Contribution {
            animation: node.animation.clone(),
            time: to_anim(time),
            weight: pi.weight,
            layer: pi.layer,
            spans,
        });
        nti
    }

    /// Lengths of the points' animations, for the cyclic sync modes.
    fn point_length(&self, node: &AnimationNode) -> f32 {
        match node {
            AnimationNode::Animation(a) => self.lib.get(&a.animation).map_or(0.0, |a| a.length),
            _ => 0.0,
        }
    }

    /// Godot's shared blend-space loop: processes every point with its weight
    /// and the delta of the sync mode. Returns the closest point's time.
    #[allow(clippy::too_many_arguments)]
    fn blend_points(
        &mut self,
        path: &str,
        inst: Instance,
        pi: PlaybackInfo,
        test_only: bool,
        points: &[(&str, &AnimationNode)],
        weights: &[f32],
        new_closest: Option<usize>,
        blend_mode: BlendSpaceMode,
        sync_mode: SyncMode,
        cyclic_length: f32,
    ) -> TimeInfo {
        let n = points.len();
        let cyclic = matches!(
            sync_mode,
            SyncMode::CyclicMutable | SyncMode::CyclicConstant
        );
        let mut deltas: Vec<Option<f32>> = vec![None; n];
        if cyclic {
            let lengths: Vec<f32> = points.iter().map(|(_, p)| self.point_length(p)).collect();
            let inv = if sync_mode == SyncMode::CyclicMutable {
                let (mut target, mut total) = (0.0, 0.0);
                for i in 0..n {
                    if weights[i] > 0.0 && lengths[i] > EPS {
                        target += weights[i] * lengths[i];
                        total += weights[i];
                    }
                }
                if total > EPS {
                    target /= total;
                }
                if target > EPS { 1.0 / target } else { 0.0 }
            } else if cyclic_length > EPS {
                1.0 / cyclic_length
            } else {
                0.0
            };
            for i in 0..n {
                deltas[i] = Some(pi.delta * lengths[i] * inv);
            }
        } else {
            for i in 0..n {
                if sync_mode == SyncMode::Independent || weights[i] >= EPS {
                    deltas[i] = Some(pi.delta);
                }
            }
        }
        let mut mind = TimeInfo::default();
        if let (Some(new), Some(cur)) = (new_closest, inst.closest)
            && new != cur
            && cur < n
            && blend_mode == BlendSpaceMode::DiscreteCarry
            && !cyclic
        {
            // Start the new point where the old one was.
            let cur_path = join(path, points[cur].0);
            let from = self.process(
                points[cur].1,
                &cur_path,
                PlaybackInfo {
                    weight: 0.0,
                    seeked: false,
                    ..pi
                },
                true,
            );
            let new_path = join(path, points[new].0);
            mind = self.process(
                points[new].1,
                &new_path,
                PlaybackInfo {
                    time: from.position,
                    seeked: true,
                    ..pi
                },
                test_only,
            );
            deltas[new] = None;
        }
        for i in 0..n {
            let Some(delta) = deltas[i] else {
                continue;
            };
            let child = join(path, points[i].0);
            let t = self.process(
                points[i].1,
                &child,
                PlaybackInfo {
                    delta,
                    weight: pi.weight * weights[i],
                    ..pi
                },
                test_only,
            );
            if Some(i) == new_closest {
                mind = t;
            }
        }
        if !test_only {
            self.instances.entry(path.to_owned()).or_default().closest = new_closest;
        }
        mind
    }

    fn process_blend_1d(
        &mut self,
        b: &BlendSpace1D,
        path: &str,
        inst: Instance,
        pi: PlaybackInfo,
        test_only: bool,
    ) -> TimeInfo {
        if b.points.is_empty() {
            return TimeInfo::default();
        }
        let points: Vec<(&str, &AnimationNode)> = b
            .points
            .iter()
            .map(|p| (p.name.as_str(), &p.node))
            .collect();
        if b.points.len() == 1 {
            let child = join(path, &b.points[0].name);
            return self.process(&b.points[0].node, &child, pi, test_only);
        }
        let pos = self.param_f32(&join(path, "blend_position"));
        let (weights, closest) = weights_1d(b, pos);
        self.blend_points(
            path,
            inst,
            pi,
            test_only,
            &points,
            &weights,
            closest,
            b.blend_mode,
            b.sync_mode,
            b.cyclic_length,
        )
    }

    fn process_blend_2d(
        &mut self,
        b: &BlendSpace2D,
        path: &str,
        inst: Instance,
        pi: PlaybackInfo,
        test_only: bool,
    ) -> TimeInfo {
        if b.points.is_empty() {
            return TimeInfo::default();
        }
        let pos = self.param_vec2(&join(path, "blend_position"));
        let (weights, closest) = weights_2d(b, pos);
        if closest.is_none() {
            return TimeInfo::default();
        }
        let points: Vec<(&str, &AnimationNode)> = b
            .points
            .iter()
            .map(|p| (p.name.as_str(), &p.node))
            .collect();
        self.blend_points(
            path,
            inst,
            pi,
            test_only,
            &points,
            &weights,
            closest,
            b.blend_mode,
            b.sync_mode,
            b.cyclic_length,
        )
    }

    /// Processes the state `name` of the machine at `path` (Godot's `blend_node`).
    fn blend_state(
        &mut self,
        sm: &StateMachine,
        path: &str,
        name: &str,
        pi: PlaybackInfo,
        test_only: bool,
    ) -> TimeInfo {
        match sm.states.get(name) {
            Some(s) => {
                let child = join(path, name);
                self.process(&s.node, &child, pi, test_only)
            }
            // Start and End play nothing.
            None => TimeInfo::default(),
        }
    }

    fn state_signal(&mut self, path: &str, state: &str, started: bool, test_only: bool) {
        if test_only || state.is_empty() {
            return;
        }
        let name = if started {
            "state_started"
        } else {
            "state_finished"
        };
        self.signal(name, vec![state.into(), path.into()]);
    }

    fn set_current(
        &mut self,
        pb: &mut StateMachinePlayback,
        path: &str,
        state: &str,
        test_only: bool,
    ) {
        pb.current = state.to_owned();
        self.state_signal(path, state, true, test_only);
    }

    fn clear_fading(
        &mut self,
        pb: &mut StateMachinePlayback,
        path: &str,
        state: &str,
        test_only: bool,
    ) {
        let state = state.to_owned();
        self.state_signal(path, &state, false, test_only);
        pb.fading_from.clear();
        pb.fading_from_nti = TimeInfo::default();
    }

    fn start(&mut self, pb: &mut StateMachinePlayback, path: &str, test_only: bool) {
        pb.playing = true;
        let state = if pb.start_request.is_empty() {
            START_STATE.to_owned()
        } else {
            std::mem::take(&mut pb.start_request)
        };
        self.set_current(pb, path, &state, test_only);
        pb.teleport_request = true;
        pb.stop_request = false;
        pb.start_request.clear();
    }

    fn check_advance_condition(&self, path: &str, t: &StateMachineTransition) -> bool {
        if t.advance_mode != AdvanceMode::Auto {
            return false;
        }
        t.advance_condition.is_empty()
            || self.param_bool(&join(path, &format!("conditions/{}", t.advance_condition)))
    }

    /// Godot's `_find_next`: the next state of the travel path, or the
    /// preferred `Auto` transition whose condition holds.
    fn find_next<'s>(
        &self,
        sm: &'s StateMachine,
        pb: &StateMachinePlayback,
        path: &str,
    ) -> Option<&'s Transition> {
        if let Some(next) = pb.path.first() {
            sm.transitions.iter().rev().find(|t| {
                t.settings.advance_mode != AdvanceMode::Disabled
                    && t.from == pb.current
                    && &t.to == next
            })
        } else {
            let mut best: Option<&Transition> = None;
            for t in &sm.transitions {
                if t.from == pb.current
                    && self.check_advance_condition(path, &t.settings)
                    && best.is_none_or(|b| t.settings.priority <= b.settings.priority)
                {
                    best = Some(t);
                }
            }
            best
        }
    }

    fn can_transition_to_next(&self, pb: &mut StateMachinePlayback, next: &Transition) -> bool {
        if std::mem::take(&mut pb.next_request) {
            return true;
        }
        if !pb.fading_from.is_empty() {
            return false;
        }
        if pb.current != START_STATE && next.settings.switch_mode == SwitchMode::AtEnd {
            return pb.current_nti.remain(next.settings.break_loop_at_end)
                <= next.settings.xfade_time + EPS;
        }
        true
    }

    /// Godot's `_transition_to_next_recursive`: follows transitions that are
    /// ready, several in one frame if they take no time. Returns true at End.
    fn transition_to_next(
        &mut self,
        sm: &StateMachine,
        pb: &mut StateMachinePlayback,
        path: &str,
        delta: f32,
        test_only: bool,
    ) -> bool {
        pb.reset_for_fading_from = false;
        let mut visited = vec![pb.current.clone()];
        let mut reached_end = false;
        while let Some(next) = self.find_next(sm, pb, path) {
            if !self.can_transition_to_next(pb, next) {
                break;
            }
            if visited.contains(&next.to) {
                log::warn!(
                    "AnimationTree: looped transitions in one frame at '{}'; check the transitions",
                    next.to
                );
                break;
            }
            visited.push(next.to.clone());
            let s = &next.settings;
            if s.xfade_time > 0.0 {
                pb.fading_from = pb.current.clone();
                pb.fading_time = s.xfade_time;
                pb.fading_pos = 0.0;
            } else {
                if pb.reset_request {
                    let pi = PlaybackInfo {
                        time: 0.0,
                        delta,
                        seeked: true,
                        weight: 0.0,
                        layer: None,
                    };
                    let current = pb.current.clone();
                    self.blend_state(sm, path, &current, pi, test_only);
                }
                let current = pb.current.clone();
                self.clear_fading(pb, path, &current, test_only);
                pb.fading_time = 0.0;
                pb.fading_pos = 0.0;
            }
            if !pb.path.is_empty() {
                pb.path.remove(0);
            }
            let to = next.to.clone();
            self.set_current(pb, path, &to, test_only);
            pb.fade_ease = s.xfade_ease;
            if to == END_STATE {
                reached_end = true;
                break;
            }
            pb.reset_for_fading_from = pb.reset_request;
            pb.reset_request = s.reset;
            pb.fading_from_nti = pb.current_nti;
            if s.switch_mode == SwitchMode::Sync {
                let pi = PlaybackInfo {
                    time: pb.current_nti.position,
                    delta,
                    seeked: true,
                    weight: 0.0,
                    layer: None,
                };
                self.blend_state(sm, path, &to, pi, test_only);
            }
            // Only read the new state's length.
            let pi = PlaybackInfo {
                time: 0.0,
                delta,
                seeked: s.reset,
                weight: 0.0,
                layer: None,
            };
            pb.current_nti = self.blend_state(sm, path, &to, pi, true);
            if pb.fading_time > 0.0 {
                break;
            }
        }
        reached_end
    }

    /// Hands a travel or start request like `"Air/Jump"` to the nested
    /// machine `Air`; returns the state of this machine (`"Air"`).
    fn split_request(
        &mut self,
        sm: &StateMachine,
        path: &str,
        request: &str,
        travel: bool,
    ) -> String {
        let Some((head, rest)) = request.split_once('/') else {
            return request.to_owned();
        };
        if matches!(
            sm.states.get(head).map(|s| &s.node),
            Some(AnimationNode::StateMachine(_))
        ) {
            let child = self.playbacks.entry(join(path, head)).or_default();
            if travel && child.playing {
                child.travel(rest);
            } else {
                child.start(rest, true);
            }
        }
        head.to_owned()
    }

    fn process_state_machine(
        &mut self,
        sm: &StateMachine,
        path: &str,
        pi: PlaybackInfo,
        test_only: bool,
    ) -> TimeInfo {
        let mut pb = self.playbacks.get(path).cloned().unwrap_or_default();
        let nti = self.run_playback(sm, &mut pb, path, pi, test_only);
        if !test_only {
            self.playbacks.insert(path.to_owned(), pb);
        }
        nti
    }

    fn run_playback(
        &mut self,
        sm: &StateMachine,
        pb: &mut StateMachinePlayback,
        path: &str,
        pi: PlaybackInfo,
        test_only: bool,
    ) -> TimeInfo {
        let delta = pi.delta;
        let nested = !path.is_empty();
        // A seek to 0 from the parent restarts (or, nested and running, resets).
        if pi.time.abs() < EPS && pi.seeked {
            if !nested || pb.is_end() || !pb.playing {
                pb.path.clear();
                self.start(pb, path, test_only);
                pb.reset_request = true;
            } else {
                pb.reset_request = true;
                pb.teleport_request = true;
            }
        }
        if pb.stop_request {
            pb.start_request.clear();
            pb.travel_request.clear();
            pb.path.clear();
            pb.playing = false;
            return TimeInfo::default();
        }
        if !pb.start_request.is_empty() {
            pb.path.clear();
            let req = std::mem::take(&mut pb.start_request);
            let state = self.split_request(sm, path, &req, false);
            if sm.has_node(&state) {
                pb.start_request = state;
                self.start(pb, path, test_only);
            } else {
                log::warn!("AnimationTree: no state '{state}' to start");
            }
        }
        if !pb.travel_request.is_empty() {
            let req = std::mem::take(&mut pb.travel_request);
            let target = self.split_request(sm, path, &req, true);
            if !sm.has_node(&target) {
                log::warn!("AnimationTree: no state '{target}' to travel to");
            } else {
                if !pb.playing {
                    self.start(pb, path, test_only);
                }
                let allow_self = !req.contains('/') && sm.allow_transition_to_self;
                let route = if pb.current == target {
                    (!allow_self).then(Vec::new)
                } else {
                    sm.travel_path(&pb.current, &target)
                };
                match route {
                    Some(route) => pb.path = route,
                    None => {
                        // No route: teleport.
                        pb.path.clear();
                        if pb.current != target || pb.reset_request_on_teleport {
                            self.set_current(pb, path, &target, test_only);
                            pb.reset_request = pb.reset_request_on_teleport;
                            pb.teleport_request = true;
                        }
                    }
                }
            }
        }
        if std::mem::take(&mut pb.teleport_request) {
            pb.fading_from.clear();
            pb.fading_from_nti = TimeInfo::default();
            pb.fading_pos = 0.0;
            let current = pb.current.clone();
            let probe = PlaybackInfo {
                time: 0.0,
                delta,
                seeked: true,
                weight: 0.0,
                layer: None,
            };
            pb.current_nti = self.blend_state(sm, path, &current, probe, true);
            self.transition_to_next(sm, pb, path, delta, test_only);
        }
        if !sm.has_node(&pb.current) {
            pb.playing = false;
            pb.current.clear();
            return TimeInfo::default();
        }
        // Cross-fade amount.
        let mut fade = 1.0;
        if pb.fading_time > 0.0 && !pb.fading_from.is_empty() {
            if !sm.has_node(&pb.fading_from) {
                pb.fading_from.clear();
            } else {
                if !pi.seeked {
                    pb.fading_pos += delta.abs();
                }
                fade = (pb.fading_pos / pb.fading_time).min(1.0);
            }
        }
        if pb.fade_ease != 0.0 && pb.fade_ease != 1.0 {
            fade = crate::animation::ease_curve(fade, pb.fade_ease);
        }
        if fade.abs() < EPS {
            fade = EPS;
        }
        // The current state.
        let mut main = PlaybackInfo {
            weight: pi.weight * fade,
            ..pi
        };
        if std::mem::take(&mut pb.reset_request) {
            main.time = 0.0;
            main.seeked = true;
        }
        let current = pb.current.clone();
        pb.current_nti = self.blend_state(sm, path, &current, main, test_only);
        // The state fading out.
        if !pb.fading_from.is_empty() {
            let mut inv = 1.0 - fade;
            if inv.abs() < EPS {
                inv = EPS;
            }
            let mut from = PlaybackInfo {
                weight: pi.weight * inv,
                ..pi
            };
            if std::mem::take(&mut pb.reset_for_fading_from) {
                from.time = 0.0;
                from.seeked = true;
            }
            let fading = pb.fading_from.clone();
            pb.fading_from_nti = self.blend_state(sm, path, &fading, from, test_only);
            if pb.fading_pos >= pb.fading_time - EPS {
                self.clear_fading(pb, path, &fading, test_only);
            }
        }
        let will_end =
            self.transition_to_next(sm, pb, path, delta, test_only) || pb.current == END_STATE;
        let no_way_out = nested && !sm.transitions.iter().any(|t| t.from == pb.current);
        if will_end || no_way_out {
            if !pb.fading_from.is_empty()
                && pb.fading_from_nti.remain(false) > pb.current_nti.remain(false)
            {
                return pb.fading_from_nti;
            }
            return pb.current_nti;
        }
        let mut nti = pb.current_nti;
        if !pb.is_end() {
            nti.is_infinity = true;
        }
        nti
    }
}

/// Godot's 1D weights: the two points around `pos`, or the closest one.
fn weights_1d(b: &BlendSpace1D, pos: f32) -> (Vec<f32>, Option<usize>) {
    let n = b.points.len();
    let mut w = vec![0.0; n];
    if n == 0 {
        return (w, None);
    }
    if b.blend_mode == BlendSpaceMode::Interpolated {
        let (mut lower, mut higher): (Option<usize>, Option<usize>) = (None, None);
        for (i, p) in b.points.iter().enumerate() {
            if p.position <= pos {
                if lower.is_none_or(|l| p.position > b.points[l].position) {
                    lower = Some(i);
                }
            } else if higher.is_none_or(|h| p.position < b.points[h].position) {
                higher = Some(i);
            }
        }
        match (lower, higher) {
            (None, Some(h)) => w[h] = 1.0,
            (Some(l), None) => w[l] = 1.0,
            (Some(l), Some(h)) => {
                let (pl, ph) = (b.points[l].position, b.points[h].position);
                let t = (pos - pl) / (ph - pl);
                w[l] = 1.0 - t;
                w[h] = t;
            }
            (None, None) => {}
        }
        let mut closest = None;
        let mut max = 0.0;
        for (i, &x) in w.iter().enumerate() {
            if x >= max {
                max = x;
                closest = Some(i);
            }
        }
        (w, closest)
    } else {
        let closest = (0..n).min_by(|&a, &c| {
            (b.points[a].position - pos)
                .abs()
                .total_cmp(&(b.points[c].position - pos).abs())
        });
        if let Some(c) = closest {
            w[c] = 1.0;
        }
        (w, closest)
    }
}

/// Godot's `Geometry2D::is_point_in_triangle`.
fn point_in_triangle(s: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let c1 = (b - a).perp_dot(s - a);
    let c2 = (c - b).perp_dot(s - b);
    let c3 = (a - c).perp_dot(s - c);
    (c1 >= 0.0 && c2 >= 0.0 && c3 >= 0.0) || (c1 <= 0.0 && c2 <= 0.0 && c3 <= 0.0)
}

fn closest_on_segment(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = b - a;
    let l2 = ab.length_squared();
    if l2 == 0.0 {
        return a;
    }
    a + ab * ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
}

/// Godot's `_blend_triangle`: barycentric weights of `p`.
fn barycentric(p: Vec2, t: [Vec2; 3]) -> [f32; 3] {
    for (i, v) in t.iter().enumerate() {
        if p.distance_squared(*v) < 1e-10 {
            let mut w = [0.0; 3];
            w[i] = 1.0;
            return w;
        }
    }
    let v0 = t[1] - t[0];
    let v1 = t[2] - t[0];
    let v2 = p - t[0];
    let (d00, d01, d11) = (v0.dot(v0), v0.dot(v1), v1.dot(v1));
    let (d20, d21) = (v2.dot(v0), v2.dot(v1));
    let denom = d00 * d11 - d01 * d01;
    if denom == 0.0 {
        return [1.0, 0.0, 0.0];
    }
    let v = (d11 * d20 - d01 * d21) / denom;
    let w = (d00 * d21 - d01 * d20) / denom;
    [1.0 - v - w, v, w]
}

/// Godot's 2D weights: barycentric inside a triangle, else along the
/// closest triangle edge; or the closest point in the discrete modes.
fn weights_2d(b: &BlendSpace2D, pos: Vec2) -> (Vec<f32>, Option<usize>) {
    let n = b.points.len();
    let mut w = vec![0.0; n];
    if n == 0 {
        return (w, None);
    }
    if b.blend_mode != BlendSpaceMode::Interpolated {
        let closest = (0..n).min_by(|&a, &c| {
            b.points[a]
                .position
                .distance_squared(pos)
                .total_cmp(&b.points[c].position.distance_squared(pos))
        });
        if let Some(c) = closest {
            w[c] = 1.0;
        }
        return (w, closest);
    }
    let tris: Vec<[usize; 3]> = b
        .triangles
        .iter()
        .copied()
        .filter(|t| t.iter().all(|&i| i < n))
        .collect();
    if tris.is_empty() {
        return (w, None);
    }
    let mut best: Option<(usize, [f32; 3])> = None;
    let mut best_dist = f32::MAX;
    for (ti, t) in tris.iter().enumerate() {
        let pts = t.map(|i| b.points[i].position);
        if point_in_triangle(pos, pts[0], pts[1], pts[2]) {
            best = Some((ti, barycentric(pos, pts)));
            break;
        }
        for j in 0..3 {
            let (a, c) = (pts[j], pts[(j + 1) % 3]);
            let q = closest_on_segment(pos, a, c);
            let d = q.distance(pos);
            if d < best_dist {
                best_dist = d;
                let len = a.distance(c);
                let mut bw = [0.0; 3];
                if len == 0.0 {
                    bw[j] = 1.0;
                } else {
                    let k = a.distance(q) / len;
                    bw[j] = 1.0 - k;
                    bw[(j + 1) % 3] = k;
                }
                best = Some((ti, bw));
            }
        }
    }
    let Some((ti, bw)) = best else {
        return (w, None);
    };
    let mut closest = None;
    let mut max = 0.0;
    for k in 0..3 {
        let i = tris[ti][k];
        w[i] = bw[k];
        if bw[k] >= max {
            max = bw[k];
            closest = Some(i);
        }
    }
    (w, closest)
}

/// Delaunay triangulation (Bowyer-Watson, like Godot's `Delaunay2D`).
fn delaunay(points: &[Vec2]) -> Vec<[usize; 3]> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    let (mut min, mut max) = (points[0], points[0]);
    for p in points {
        min = min.min(*p);
        max = max.max(*p);
    }
    let size = (max - min).max_element().max(1e-3);
    let mid = (min + max) * 0.5;
    let mut pts = points.to_vec();
    pts.push(mid + Vec2::new(-20.0 * size, -size));
    pts.push(mid + Vec2::new(0.0, 20.0 * size));
    pts.push(mid + Vec2::new(20.0 * size, -size));
    let circum_contains = |t: &[usize; 3], p: Vec2| {
        let (a, b, c) = (pts[t[0]] - p, pts[t[1]] - p, pts[t[2]] - p);
        let det = (a.length_squared()) * b.perp_dot(c) - (b.length_squared()) * a.perp_dot(c)
            + (c.length_squared()) * a.perp_dot(b);
        let orient = (pts[t[1]] - pts[t[0]]).perp_dot(pts[t[2]] - pts[t[0]]);
        if orient > 0.0 {
            det > 1e-9
        } else {
            det < -1e-9
        }
    };
    let mut tris: Vec<[usize; 3]> = vec![[n, n + 1, n + 2]];
    for (i, &p) in points.iter().enumerate() {
        let (bad, good): (Vec<[usize; 3]>, Vec<[usize; 3]>) =
            tris.into_iter().partition(|t| circum_contains(t, p));
        tris = good;
        let mut edges: Vec<(usize, usize)> = Vec::new();
        for t in &bad {
            for k in 0..3 {
                edges.push((t[k], t[(k + 1) % 3]));
            }
        }
        let shared = |e: &(usize, usize)| {
            edges
                .iter()
                .filter(|f| (f.0 == e.0 && f.1 == e.1) || (f.0 == e.1 && f.1 == e.0))
                .count()
                > 1
        };
        let boundary: Vec<(usize, usize)> = edges.iter().copied().filter(|e| !shared(e)).collect();
        for (a, b) in boundary {
            tris.push([a, b, i]);
        }
    }
    tris.retain(|t| {
        t.iter().all(|&i| i < n)
            && (pts[t[1]] - pts[t[0]])
                .perp_dot(pts[t[2]] - pts[t[0]])
                .abs()
                > 1e-6
    });
    tris
}

// ---------------------------------------------------------------------------
// Blending into nodes
// ---------------------------------------------------------------------------

fn tv_zero(v: TweenValue) -> TweenValue {
    match v {
        TweenValue::Float(_) => TweenValue::Float(0.0),
        TweenValue::Vec2(_) => TweenValue::Vec2(Vec2::ZERO),
        TweenValue::Color(_) => TweenValue::Color(crate::Color::rgba(0.0, 0.0, 0.0, 0.0)),
        TweenValue::Vec3(_) => TweenValue::Vec3(Vec3::ZERO),
        TweenValue::Quat(_) => TweenValue::Quat(Quat::IDENTITY),
    }
}

/// `acc + w × (v − init)`, or `acc` if the kinds differ. For rotations: `acc`
/// and then a part `w` of the turn from `init` to `v`.
fn tv_add_weighted(acc: TweenValue, v: TweenValue, init: TweenValue, w: f32) -> TweenValue {
    match (acc, v, init) {
        (TweenValue::Float(a), TweenValue::Float(v), TweenValue::Float(i)) => {
            TweenValue::Float(a + w * (v - i))
        }
        (TweenValue::Vec2(a), TweenValue::Vec2(v), TweenValue::Vec2(i)) => {
            TweenValue::Vec2(a + w * (v - i))
        }
        (TweenValue::Color(a), TweenValue::Color(v), TweenValue::Color(i)) => {
            TweenValue::Color(crate::Color::rgba(
                a.r + w * (v.r - i.r),
                a.g + w * (v.g - i.g),
                a.b + w * (v.b - i.b),
                a.a + w * (v.a - i.a),
            ))
        }
        (TweenValue::Vec3(a), TweenValue::Vec3(v), TweenValue::Vec3(i)) => {
            TweenValue::Vec3(a + w * (v - i))
        }
        (TweenValue::Quat(a), TweenValue::Quat(v), TweenValue::Quat(i)) => {
            TweenValue::Quat(turned(a, turn_between(i, v) * w))
        }
        _ => acc,
    }
}

/// `init + acc × k`.
fn tv_apply(init: TweenValue, acc: TweenValue, k: f32) -> TweenValue {
    tv_add_weighted(init, acc, tv_zero(acc), k)
}

impl SceneTree {
    pub fn animation_tree(&self, id: NodeId) -> Option<&AnimationTree> {
        match &self.node(id)?.kind {
            NodeKind::AnimationTree(t) => Some(t),
            _ => None,
        }
    }

    pub fn animation_tree_mut(&mut self, id: NodeId) -> Option<&mut AnimationTree> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::AnimationTree(t) => Some(t),
            _ => None,
        }
    }

    /// Advances an `AnimationTree` by `delta` seconds by hand (for
    /// `AnimationProcess::Manual`, or to fast-forward).
    pub fn advance_animation_tree(&mut self, id: NodeId, delta: f32) {
        self.step_animation_tree(id, delta);
    }

    pub(crate) fn update_animation_trees(&mut self, mode: AnimationProcess, delta: f32) {
        let ids: Vec<NodeId> = self
            .nodes_of(Tag::AnimationTree)
            .iter()
            .copied()
            .filter(|&id| {
                self.node(id).is_some_and(|n| {
                    n.is_ready
                        && n.processing
                        && !n.queued_for_free
                        && matches!(&n.kind, NodeKind::AnimationTree(t) if t.process_callback == mode && t.active)
                })
            })
            .collect();
        for id in ids {
            self.step_animation_tree(id, delta);
        }
    }

    /// The node track paths are relative to, and the library in use.
    fn animation_tree_source<'a>(
        &'a self,
        id: NodeId,
        tree: &'a AnimationTree,
    ) -> Option<(NodeId, &'a BTreeMap<String, Animation>)> {
        match &tree.anim_player {
            Some(p) => {
                let pid = self.get_node_from(id, p)?;
                let player = self.animation_player(pid)?;
                let root = self.get_node_from(pid, &player.root_node)?;
                Some((root, &player.animations))
            }
            None => Some((self.get_node_from(id, &tree.root_node)?, &tree.animations)),
        }
    }

    fn build_track_cache(&mut self, root: NodeId, lib: &BTreeMap<String, Animation>) -> TrackCache {
        let mut cache = TrackCache::default();
        let mut index: HashMap<(NodeId, TweenProperty), usize> = HashMap::new();
        let reset = lib.get("RESET");
        for (name, anim) in lib {
            let mut map = Vec::with_capacity(anim.tracks.len());
            for track in &anim.tracks {
                let TrackKind::Value { property, .. } = &track.kind else {
                    map.push(None);
                    continue;
                };
                let Some(target) = self.get_node_from(root, &track.node_path) else {
                    map.push(None);
                    continue;
                };
                let key = (target, *property);
                if let Some(&i) = index.get(&key) {
                    map.push(Some(i));
                    continue;
                }
                let from_reset = reset.and_then(|r| {
                    r.tracks.iter().find_map(|t| match &t.kind {
                        TrackKind::Value {
                            property: p, keys, ..
                        } if t.node_path == track.node_path && p == property => {
                            keys.first().map(|k| k.value)
                        }
                        _ => None,
                    })
                });
                let init = from_reset.or_else(|| self.animated(target, *property));
                let Some(init) = init else {
                    if let Err(e) = self.has_animated(target, *property) {
                        self.warn_not_animated(target, *property, &e);
                    }
                    map.push(None);
                    continue;
                };
                index.insert(key, cache.tracks.len());
                map.push(Some(cache.tracks.len()));
                cache.tracks.push(CachedTrack {
                    target,
                    property: *property,
                    init,
                    acc: tv_zero(init),
                    total: 0.0,
                    continuous: false,
                    dominant: None,
                });
            }
            cache.by_animation.insert(name.clone(), map);
        }
        cache
    }

    fn step_animation_tree(&mut self, id: NodeId, delta: f32) {
        let Some(NodeKind::AnimationTree(slot)) = self.node_mut(id).map(|n| &mut n.kind) else {
            return;
        };
        let mut tree = std::mem::take(&mut **slot);
        let result = self.evaluate_animation_tree(id, &mut tree, delta);
        if let Some(NodeKind::AnimationTree(slot)) = self.node_mut(id).map(|n| &mut n.kind) {
            **slot = tree;
        }
        let Some((writes, calls, signals)) = result else {
            return;
        };
        for (target, property, value) in writes {
            self.set_animated(target, property, value);
        }
        for (target, method, args) in calls {
            self.queue_call(target, &method, args);
        }
        for (name, args) in signals {
            self.emit_signal(id, name, args);
        }
    }

    #[allow(clippy::type_complexity)]
    fn evaluate_animation_tree(
        &mut self,
        id: NodeId,
        tree: &mut AnimationTree,
        delta: f32,
    ) -> Option<(
        Vec<(NodeId, TweenProperty, TweenValue)>,
        Vec<(NodeId, String, Vec<Variant>)>,
        Vec<(&'static str, Vec<Variant>)>,
    )> {
        tree.tree_root.prepare();
        // A player's library lives in another node: copy it out.
        let (root, lib) = {
            let (root, lib) = self.animation_tree_source(id, tree)?;
            (root, tree.anim_player.is_some().then(|| lib.clone()))
        };
        let lib_ref = lib.as_ref().unwrap_or(&tree.animations);
        if tree.cache.is_none() {
            tree.cache = Some(self.build_track_cache(root, lib_ref));
        }
        let first = std::mem::take(&mut tree.started);
        let pi = PlaybackInfo {
            time: 0.0,
            delta,
            seeked: first,
            weight: 1.0,
            layer: None,
        };
        let mut eval = Eval {
            lib: lib_ref,
            params: &mut tree.params,
            instances: &mut tree.instances,
            playbacks: &mut tree.playbacks,
            node_states: &mut tree.node_states,
            rng: &mut tree.rng,
            layers: Vec::new(),
            depth: 0,
            out: Vec::new(),
            signals: Vec::new(),
        };
        eval.process(&tree.tree_root, "", pi, false);
        let Eval {
            out,
            signals,
            layers,
            ..
        } = eval;

        let cache = tree.cache.as_mut()?;
        for t in &mut cache.tracks {
            t.acc = tv_zero(t.init);
            t.total = 0.0;
            t.continuous = false;
            t.dominant = None;
        }
        let mut calls = Vec::new();
        for c in &out {
            let Some(anim) = lib_ref.get(&c.animation) else {
                continue;
            };
            let map = cache.by_animation.get(&c.animation);
            let wrap = anim.loop_mode == LoopMode::Linear;
            for (ti, track) in anim.tracks.iter().enumerate() {
                if !track.enabled {
                    continue;
                }
                let weight = match c.layer {
                    None => c.weight,
                    layer => {
                        c.weight
                            * blend_tree::track_factor(
                                &layers,
                                layer,
                                &track.node_path,
                                &track.property_path,
                            )
                    }
                };
                match &track.kind {
                    TrackKind::Value {
                        keys,
                        interpolation,
                        update,
                        ..
                    } => {
                        let Some(Some(ci)) = map.and_then(|m| m.get(ti)) else {
                            continue;
                        };
                        let Some(v) = crate::animation::sample(
                            keys,
                            *interpolation,
                            *update,
                            c.time,
                            anim.length,
                            wrap,
                        ) else {
                            continue;
                        };
                        let t = &mut cache.tracks[*ci];
                        if *update == UpdateMode::Discrete {
                            if t.dominant.is_none_or(|(w, _)| weight > w) {
                                t.dominant = Some((weight, v));
                            }
                        } else if weight != 0.0 {
                            t.acc = tv_add_weighted(t.acc, v, t.init, weight);
                            t.total += weight;
                            t.continuous = true;
                        }
                    }
                    TrackKind::Method { calls: keys } => {
                        if weight < EPS {
                            continue;
                        }
                        let Some(target) = self.get_node_from(root, &track.node_path) else {
                            continue;
                        };
                        for &(lo, hi, include_lo) in &c.spans {
                            for (t, method, args) in keys {
                                let after = if include_lo { *t >= lo } else { *t > lo };
                                if after && *t <= hi {
                                    calls.push((target, method.clone(), args.clone()));
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut writes = Vec::new();
        for t in &cache.tracks {
            let value = if t.continuous {
                if tree.deterministic {
                    tv_apply(t.init, t.acc, 1.0)
                } else if t.total > EPS {
                    tv_apply(t.init, t.acc, 1.0 / t.total)
                } else {
                    continue;
                }
            } else if let Some((_, v)) = t.dominant {
                v
            } else if tree.deterministic {
                t.init
            } else {
                continue;
            };
            writes.push((t.target, t.property, value));
        }
        Some((writes, calls, signals))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pingpong_matches_godot() {
        assert_eq!(pingpong(0.5, 1.0), 0.5);
        assert!((pingpong(1.25, 1.0) - 0.75).abs() < 1e-6);
        assert!((pingpong(-0.25, 1.0) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn delaunay_square_and_cross() {
        let sq = [
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ];
        assert_eq!(delaunay(&sq).len(), 2);
        let cross = [
            Vec2::ZERO,
            Vec2::new(1.0, 0.0),
            Vec2::new(-1.0, 0.0),
            Vec2::new(0.0, 1.0),
            Vec2::new(0.0, -1.0),
        ];
        let t = delaunay(&cross);
        assert_eq!(t.len(), 4);
        assert!(t.iter().all(|t| t.contains(&0)));
        // Collinear points have no triangle.
        assert!(delaunay(&[Vec2::ZERO, Vec2::X, Vec2::X * 2.0]).is_empty());
    }

    #[test]
    fn travel_route() {
        let sm = StateMachine::new()
            .with_state("A", AnimationNode::animation("a"))
            .with_state("B", AnimationNode::animation("b"))
            .with_state("C", AnimationNode::animation("c"))
            .with_transition("A", "B", StateMachineTransition::new())
            .with_transition("B", "C", StateMachineTransition::new())
            .with_transition("A", "C", StateMachineTransition::new().with_priority(5))
            .with_transition("C", "A", StateMachineTransition::new());
        // Direct edges are taken greedily, like Godot's "prematurely found it".
        assert_eq!(sm.travel_path("A", "C").unwrap(), vec!["C".to_owned()]);
        assert_eq!(
            sm.travel_path("B", "A").unwrap(),
            vec!["C".to_owned(), "A".to_owned()]
        );
        assert!(sm.travel_path("A", "Missing").is_none());
    }
}

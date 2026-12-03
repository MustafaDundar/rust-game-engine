//! Godot's `AnimationNodeBlendTree` and the nodes that live in one: `Blend2`,
//! `Blend3`, `Add2`, `Add3`, `Sub2`, `OneShot`, `TimeScale`, `TimeSeek` and
//! `AnimationNodeTransition`.
//!
//! A blend tree is a graph: each node's inputs are connected to the outputs of
//! other nodes, and one node is connected to the tree's output. Parameters use
//! the node names: `"Slash/request"`, `"Run/blend_amount"`, `"Speed/scale"`.

use std::collections::BTreeMap;

use glam::Vec2;

use super::{AnimationNode, EPS, Eval, Instance, PlaybackInfo, TimeInfo, join};
use crate::Variant;

/// Paths of the tracks a filter selects, relative to the tree's root node:
/// `"Body/Arm:rotation"` selects one property, `"Body/Arm"` every property of
/// that node (Godot's filters).
pub type Filters = Vec<String>;

/// Settings shared by the mixing nodes (`Blend2`, `Blend3`, `Add2`, `Add3`,
/// `Sub2`).
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "scene", serde(default))]
pub struct MixNode {
    /// Keep advancing inputs whose weight is 0 (Godot's `sync`).
    pub sync: bool,
    /// Only the filtered tracks are mixed in; the others come from the main
    /// input alone.
    pub filter_enabled: bool,
    pub filters: Filters,
}

/// How a [`OneShot`] mixes its shot with its main input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum OneShotMixMode {
    /// The shot replaces the main input (fading in and out).
    #[default]
    Blend,
    /// The shot is added on top of the main input.
    Add,
}

/// What to ask a [`OneShot`] to do, through its `request` parameter
/// (`tree.set("Slash/request", OneShotRequest::Fire)`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OneShotRequest {
    #[default]
    None = 0,
    /// Play the shot from the start.
    Fire = 1,
    /// Stop it at once.
    Abort = 2,
    /// Fade it out over `fade_out` seconds.
    FadeOut = 3,
}

impl From<OneShotRequest> for Variant {
    fn from(r: OneShotRequest) -> Self {
        Variant::Int(r as i64)
    }
}

/// Plays its `shot` input once over its `in` input, then returns to `in`
/// (Godot's `AnimationNodeOneShot`): an attack while running, a wave while
/// walking. With a filter only some tracks (the arms) take the shot.
///
/// Parameters: `request` ([`OneShotRequest`]); read-only `active` and
/// `internal_active` (false once fading out). Emits `one_shot_started` and
/// `one_shot_finished` with the node's path.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "scene", serde(default))]
pub struct OneShot {
    /// Seconds to fade the shot in.
    pub fade_in: f32,
    /// Seconds to fade it out before it ends.
    pub fade_out: f32,
    /// Easing of the fade-in, as Godot's `ease()` curve (1 is linear).
    pub fade_in_ease: f32,
    /// Easing of the fade-out.
    pub fade_out_ease: f32,
    pub mix_mode: OneShotMixMode,
    /// Fires again by itself after `auto_restart_delay` (plus up to
    /// `auto_restart_random_delay`) seconds.
    pub auto_restart: bool,
    pub auto_restart_delay: f32,
    pub auto_restart_random_delay: f32,
    /// A looping shot ends at the end of its current cycle.
    pub break_loop_at_end: bool,
    /// Stops the shot when the tree restarts the node.
    pub abort_on_reset: bool,
    pub sync: bool,
    pub filter_enabled: bool,
    pub filters: Filters,
}

impl Default for OneShot {
    fn default() -> Self {
        Self {
            fade_in: 0.0,
            fade_out: 0.0,
            fade_in_ease: 1.0,
            fade_out_ease: 1.0,
            mix_mode: OneShotMixMode::Blend,
            auto_restart: false,
            auto_restart_delay: 1.0,
            auto_restart_random_delay: 0.0,
            break_loop_at_end: false,
            abort_on_reset: false,
            sync: false,
            filter_enabled: false,
            filters: Vec::new(),
        }
    }
}

impl OneShot {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_fades(mut self, fade_in: f32, fade_out: f32) -> Self {
        self.fade_in = fade_in;
        self.fade_out = fade_out;
        self
    }

    pub fn with_mix_mode(mut self, mode: OneShotMixMode) -> Self {
        self.mix_mode = mode;
        self
    }

    pub fn with_auto_restart(mut self, delay: f32, random_delay: f32) -> Self {
        self.auto_restart = true;
        self.auto_restart_delay = delay;
        self.auto_restart_random_delay = random_delay;
        self
    }

    pub fn with_filters<S: Into<String>>(mut self, paths: impl IntoIterator<Item = S>) -> Self {
        self.filter_enabled = true;
        self.filters = paths.into_iter().map(Into::into).collect();
        self
    }
}

/// One input of an [`AnimationNodeTransition`].
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "scene", serde(default))]
pub struct TransitionInput {
    pub name: String,
    /// Moves on to the next input when this one ends.
    pub auto_advance: bool,
    /// With `auto_advance`, a looping input ends at the end of its cycle.
    pub break_loop_at_end: bool,
    /// Plays the input from the start when switching to it.
    pub reset: bool,
}

impl Default for TransitionInput {
    fn default() -> Self {
        Self {
            name: String::new(),
            auto_advance: false,
            break_loop_at_end: false,
            reset: true,
        }
    }
}

/// Switches between its inputs with a cross-fade (Godot's
/// `AnimationNodeTransition`), a simpler state machine without transitions.
///
/// Parameters: `transition_request` (an input name); read-only
/// `current_state` and `current_index`. Emits `state_started` and
/// `state_finished` (input name, node path) like state machines.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "scene", serde(default))]
pub struct AnimationNodeTransition {
    pub inputs: Vec<TransitionInput>,
    pub xfade_time: f32,
    /// Easing of the cross-fade, as Godot's `ease()` curve (1 is linear).
    pub xfade_ease: f32,
    /// Requesting the current input restarts it (if its `reset` is on).
    pub allow_transition_to_self: bool,
    pub sync: bool,
}

impl Default for AnimationNodeTransition {
    fn default() -> Self {
        Self {
            inputs: Vec::new(),
            xfade_time: 0.0,
            xfade_ease: 1.0,
            allow_transition_to_self: false,
            sync: false,
        }
    }
}

impl AnimationNodeTransition {
    /// A transition with an input per name.
    pub fn new<S: Into<String>>(inputs: impl IntoIterator<Item = S>) -> Self {
        Self {
            inputs: inputs
                .into_iter()
                .map(|name| TransitionInput {
                    name: name.into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    pub fn with_xfade(mut self, seconds: f32) -> Self {
        self.xfade_time = seconds;
        self
    }

    /// The index of the input called `name`.
    pub fn find_input(&self, name: &str) -> Option<usize> {
        self.inputs.iter().position(|i| i.name == name)
    }
}

/// A node placed in a [`BlendTree`], with the names of the nodes connected to
/// its inputs.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub struct BlendTreeNode {
    pub node: AnimationNode,
    /// Where the node is drawn in an editor.
    #[cfg_attr(feature = "scene", serde(default, with = "super::serde_vec2"))]
    pub position: Vec2,
    /// For each input, the node connected to it.
    #[cfg_attr(feature = "scene", serde(default))]
    pub inputs: Vec<Option<String>>,
}

/// A graph of animation nodes (Godot's `AnimationNodeBlendTree`).
///
/// ```
/// use rge_core::{AnimationNode, BlendTree, OneShot};
/// let tree = BlendTree::new()
///     .with_node("Run", AnimationNode::animation("run"))
///     .with_node("Attack", AnimationNode::animation("attack"))
///     .with_node("Slash", OneShot::new().with_fades(0.1, 0.2).with_filters(["Arm"]))
///     .with_connection("Slash", 0, "Run")
///     .with_connection("Slash", 1, "Attack")
///     .with_connection("output", 0, "Slash");
/// assert_eq!(tree.output.as_deref(), Some("Slash"));
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "scene", serde(default))]
pub struct BlendTree {
    pub nodes: BTreeMap<String, BlendTreeNode>,
    /// The node connected to the tree's output.
    pub output: Option<String>,
}

impl BlendTree {
    /// The name of the tree's output, for [`BlendTree::connect_node`].
    pub const OUTPUT: &str = "output";

    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `node` as `name` (replacing a node of that name).
    pub fn add_node(&mut self, name: &str, node: impl Into<AnimationNode>, position: Vec2) {
        if name == Self::OUTPUT || name.contains('/') || name.is_empty() {
            log::warn!("blend tree: '{name}' is not a valid node name");
            return;
        }
        let node = node.into();
        let inputs = vec![None; node.input_count()];
        self.nodes.insert(
            name.to_owned(),
            BlendTreeNode {
                node,
                position,
                inputs,
            },
        );
    }

    pub fn with_node(mut self, name: &str, node: impl Into<AnimationNode>) -> Self {
        let at = Vec2::new(self.nodes.len() as f32 * 160.0, 0.0);
        self.add_node(name, node, at);
        self
    }

    pub fn with_node_at(mut self, name: &str, node: impl Into<AnimationNode>, at: Vec2) -> Self {
        self.add_node(name, node, at);
        self
    }

    /// Removes a node and every connection to it.
    pub fn remove_node(&mut self, name: &str) {
        self.nodes.remove(name);
        for n in self.nodes.values_mut() {
            for input in &mut n.inputs {
                if input.as_deref() == Some(name) {
                    *input = None;
                }
            }
        }
        if self.output.as_deref() == Some(name) {
            self.output = None;
        }
    }

    pub fn has_node(&self, name: &str) -> bool {
        self.nodes.contains_key(name)
    }

    pub fn node(&self, name: &str) -> Option<&AnimationNode> {
        self.nodes.get(name).map(|n| &n.node)
    }

    pub fn node_mut(&mut self, name: &str) -> Option<&mut AnimationNode> {
        self.nodes.get_mut(name).map(|n| &mut n.node)
    }

    /// Connects the output of `output_node` to input `input_index` of
    /// `input_node` (or to the tree's output when `input_node` is
    /// `"output"`), like Godot's `connect_node`. Returns false, changing
    /// nothing, when a node or input is missing or the connection would make a
    /// loop.
    pub fn connect_node(
        &mut self,
        input_node: &str,
        input_index: usize,
        output_node: &str,
    ) -> bool {
        if !self.nodes.contains_key(output_node) {
            log::warn!("blend tree: no node '{output_node}'");
            return false;
        }
        if input_node == Self::OUTPUT {
            self.output = Some(output_node.to_owned());
            return true;
        }
        if self.reaches(output_node, input_node) {
            log::warn!("blend tree: connecting '{output_node}' to '{input_node}' makes a loop");
            return false;
        }
        let Some(slot) = self
            .nodes
            .get_mut(input_node)
            .and_then(|n| n.inputs.get_mut(input_index))
        else {
            log::warn!("blend tree: '{input_node}' has no input {input_index}");
            return false;
        };
        *slot = Some(output_node.to_owned());
        true
    }

    pub fn with_connection(
        mut self,
        input_node: &str,
        input_index: usize,
        output_node: &str,
    ) -> Self {
        self.connect_node(input_node, input_index, output_node);
        self
    }

    /// Disconnects input `input_index` of `input_node` (or the output).
    pub fn disconnect_node(&mut self, input_node: &str, input_index: usize) {
        if input_node == Self::OUTPUT {
            self.output = None;
        } else if let Some(slot) = self
            .nodes
            .get_mut(input_node)
            .and_then(|n| n.inputs.get_mut(input_index))
        {
            *slot = None;
        }
    }

    /// Whether `to` is `from` or feeds into it through inputs.
    fn reaches(&self, from: &str, to: &str) -> bool {
        let mut stack = vec![from];
        let mut seen = std::collections::HashSet::new();
        while let Some(n) = stack.pop() {
            if n == to {
                return true;
            }
            if !seen.insert(n) {
                continue;
            }
            if let Some(node) = self.nodes.get(n) {
                stack.extend(node.inputs.iter().flatten().map(String::as_str));
            }
        }
        false
    }
}

impl AnimationNode {
    /// Godot's `AnimationNodeBlend2`: blends input 1 (`blend`) over input 0
    /// (`in`) by the `blend_amount` parameter (0 to 1).
    pub fn blend2() -> Self {
        Self::Blend2(MixNode::default())
    }

    /// Godot's `AnimationNodeBlend3`: `blend_amount` -1 gives input 0
    /// (`-blend`), 0 input 1 (`in`) and 1 input 2 (`+blend`).
    pub fn blend3() -> Self {
        Self::Blend3(MixNode::default())
    }

    /// Godot's `AnimationNodeAdd2`: adds input 1 (`add`) on top of input 0
    /// (`in`), scaled by `add_amount`.
    pub fn add2() -> Self {
        Self::Add2(MixNode::default())
    }

    /// Godot's `AnimationNodeAdd3`: adds input 0 (`-add`) for negative
    /// `add_amount` and input 2 (`+add`) for positive, over input 1 (`in`).
    pub fn add3() -> Self {
        Self::Add3(MixNode::default())
    }

    /// Godot's `AnimationNodeSub2`: subtracts input 1 (`sub`) from input 0
    /// (`in`), scaled by `sub_amount`.
    pub fn sub2() -> Self {
        Self::Sub2(MixNode::default())
    }

    /// Godot's `AnimationNodeTimeScale`: scales its input's speed by the
    /// `scale` parameter (1 by default; negative plays backwards).
    pub fn time_scale() -> Self {
        Self::TimeScale
    }

    /// Godot's `AnimationNodeTimeSeek`: setting `seek_request` to a time jumps
    /// its input there (the parameter goes back to -1).
    pub fn time_seek() -> Self {
        Self::TimeSeek
    }

    /// Mixes only the given tracks (`"Arm:rotation"`, or `"Arm"` for all of a
    /// node's properties), for nodes that have filters.
    pub fn with_filters<S: Into<String>>(mut self, paths: impl IntoIterator<Item = S>) -> Self {
        let paths: Vec<String> = paths.into_iter().map(Into::into).collect();
        match &mut self {
            Self::Blend2(m) | Self::Add2(m) | Self::Add3(m) | Self::Sub2(m) => {
                m.filter_enabled = true;
                m.filters = paths;
            }
            Self::OneShot(o) => {
                o.filter_enabled = true;
                o.filters = paths;
            }
            _ => log::warn!("this animation node has no filters"),
        }
        self
    }

    /// Keeps inputs advancing while their weight is 0 (Godot's `sync`).
    pub fn with_sync(mut self, sync: bool) -> Self {
        match &mut self {
            Self::Blend2(m) | Self::Blend3(m) | Self::Add2(m) | Self::Add3(m) | Self::Sub2(m) => {
                m.sync = sync;
            }
            Self::OneShot(o) => o.sync = sync,
            Self::Transition(t) => t.sync = sync,
            _ => {}
        }
        self
    }

    /// How many inputs the node has in a blend tree.
    pub fn input_count(&self) -> usize {
        match self {
            Self::Blend2(_) | Self::Add2(_) | Self::Sub2(_) | Self::OneShot(_) => 2,
            Self::Blend3(_) | Self::Add3(_) => 3,
            Self::TimeScale | Self::TimeSeek => 1,
            Self::Transition(t) => t.inputs.len(),
            _ => 0,
        }
    }

    /// The names of the node's inputs, as Godot shows them.
    pub fn input_names(&self) -> Vec<String> {
        let names: &[&str] = match self {
            Self::Blend2(_) => &["in", "blend"],
            Self::Blend3(_) => &["-blend", "in", "+blend"],
            Self::Add2(_) => &["in", "add"],
            Self::Add3(_) => &["-add", "in", "+add"],
            Self::Sub2(_) => &["in", "sub"],
            Self::OneShot(_) => &["in", "shot"],
            Self::TimeScale | Self::TimeSeek => &["in"],
            Self::Transition(t) => return t.inputs.iter().map(|i| i.name.clone()).collect(),
            _ => &[],
        };
        names.iter().map(|s| (*s).to_owned()).collect()
    }
}

impl From<OneShot> for AnimationNode {
    fn from(o: OneShot) -> Self {
        Self::OneShot(Box::new(o))
    }
}

impl From<AnimationNodeTransition> for AnimationNode {
    fn from(t: AnimationNodeTransition) -> Self {
        Self::Transition(Box::new(t))
    }
}

impl From<BlendTree> for AnimationNode {
    fn from(b: BlendTree) -> Self {
        Self::BlendTree(Box::new(b))
    }
}

// ---------------------------------------------------------------------------
// Filters
// ---------------------------------------------------------------------------

/// What happens to filtered and other tracks as a filter is applied (Godot's
/// `FilterAction`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FilterAction {
    /// The filter is not used: every track gets the weight.
    Ignore,
    /// Filtered tracks get the weight, the others nothing.
    Pass,
    /// Filtered tracks get the weight, the others pass unchanged.
    Blend,
}

/// One applied filter: a track's weight is multiplied by `inside` if the
/// filter selects it, else by `outside`. Layers chain to their parents.
#[derive(Clone, Debug)]
pub(super) struct FilterLayer {
    parent: Option<u32>,
    filters: Filters,
    inside: f32,
    outside: f32,
}

/// Whether a filter entry selects the track `node_path:property_path`.
fn selects(filter: &str, node_path: &str, property_path: &str) -> bool {
    let node_path = node_path.trim_start_matches("./");
    let filter = filter.trim_start_matches("./");
    match filter.split_once(':') {
        Some((node, prop)) => {
            node == node_path
                && (prop == property_path
                    || property_path
                        .strip_prefix(prop)
                        .is_some_and(|rest| rest.starts_with(':')))
        }
        None => filter == node_path,
    }
}

/// The weight factor of a track under a chain of filter layers.
pub(super) fn track_factor(
    layers: &[FilterLayer],
    mut layer: Option<u32>,
    node_path: &str,
    property_path: &str,
) -> f32 {
    let mut f = 1.0;
    while let Some(i) = layer {
        let l = &layers[i as usize];
        let hit = l
            .filters
            .iter()
            .any(|flt| selects(flt, node_path, property_path));
        f *= if hit { l.inside } else { l.outside };
        layer = l.parent;
    }
    f
}

// ---------------------------------------------------------------------------
// Processing
// ---------------------------------------------------------------------------

/// The node being processed, inside the blend tree at `tree_path`.
#[derive(Clone, Copy)]
pub(super) struct InTree<'a> {
    pub tree: &'a BlendTree,
    pub tree_path: &'a str,
    pub name: &'a str,
}

/// Runtime state of a OneShot (Godot keeps these as parameters).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct OneShotState {
    pub active: bool,
    pub internal_active: bool,
    pub time_to_restart: f32,
    pub fade_in_remaining: f32,
    pub fade_out_remaining: f32,
}

impl Default for OneShotState {
    fn default() -> Self {
        Self {
            active: false,
            internal_active: false,
            time_to_restart: -1.0,
            fade_in_remaining: 0.0,
            fade_out_remaining: 0.0,
        }
    }
}

/// Runtime state of an AnimationNodeTransition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TransitionState {
    pub current: Option<usize>,
    pub prev: Option<usize>,
    pub prev_xfading: f32,
    pub started: bool,
}

impl Default for TransitionState {
    fn default() -> Self {
        Self {
            current: None,
            prev: None,
            prev_xfading: 0.0,
            started: false,
        }
    }
}

/// Runtime state of blend tree nodes, by node path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum NodeState {
    OneShot(OneShotState),
    Transition(TransitionState),
}

fn is_zero(x: f32) -> bool {
    x.abs() < EPS
}

impl Eval<'_> {
    /// Adds a filter layer and returns its index.
    fn push_layer(
        &mut self,
        parent: Option<u32>,
        filters: &Filters,
        inside: f32,
        outside: f32,
    ) -> u32 {
        self.layers.push(FilterLayer {
            parent,
            filters: filters.clone(),
            inside,
            outside,
        });
        (self.layers.len() - 1) as u32
    }

    /// The largest weight any track can have under `pi`.
    pub(super) fn max_weight(&self, pi: &PlaybackInfo) -> f32 {
        // Sub2 uses negative weights.
        let mut w = pi.weight.abs();
        let mut layer = pi.layer;
        while let Some(i) = layer {
            let l = &self.layers[i as usize];
            w *= l.inside.abs().max(l.outside.abs());
            layer = l.parent;
        }
        w
    }

    fn param_f32_or(&self, key: &str, default: f32) -> f32 {
        match self.params.get(key) {
            Some(Variant::Float(f)) => *f as f32,
            Some(Variant::Int(i)) => *i as f32,
            _ => default,
        }
    }

    /// Godot's `blend_input`: processes the node connected to input `index` of
    /// the node `at`, with `weight` and a filter action.
    #[allow(clippy::too_many_arguments)]
    fn blend_input(
        &mut self,
        at: InTree<'_>,
        index: usize,
        pi: PlaybackInfo,
        weight: f32,
        filter: FilterAction,
        filters: Option<&Filters>,
        sync: bool,
        test_only: bool,
    ) -> TimeInfo {
        let source = at
            .tree
            .nodes
            .get(at.name)
            .and_then(|n| n.inputs.get(index))
            .and_then(|s| s.as_deref());
        let Some(source) = source else {
            return TimeInfo::default();
        };
        self.blend_tree_node(
            at.tree,
            at.tree_path,
            source,
            pi,
            weight,
            filter,
            filters,
            sync,
            test_only,
        )
    }

    /// Processes the node `name` of a blend tree with a weight and filter.
    #[allow(clippy::too_many_arguments)]
    fn blend_tree_node(
        &mut self,
        tree: &BlendTree,
        tree_path: &str,
        name: &str,
        pi: PlaybackInfo,
        weight: f32,
        filter: FilterAction,
        filters: Option<&Filters>,
        sync: bool,
        test_only: bool,
    ) -> TimeInfo {
        let Some(entry) = tree.nodes.get(name) else {
            return TimeInfo::default();
        };
        if self.depth > 64 {
            log::warn!("blend tree: nodes nested too deep");
            return TimeInfo::default();
        }
        let mut child = pi;
        match (filter, filters) {
            (FilterAction::Ignore, _) | (_, None) => child.weight = pi.weight * weight,
            (action, Some(filters)) => {
                let (inside, outside) = match action {
                    FilterAction::Pass => (weight, 0.0),
                    _ => (weight, 1.0),
                };
                child.layer = Some(self.push_layer(pi.layer, filters, inside, outside));
            }
        }
        if !child.seeked && !sync && is_zero(self.max_weight(&child)) {
            child.delta = 0.0;
        }
        let path = join(tree_path, name);
        self.depth += 1;
        let nti = self.process_in(
            &entry.node,
            &path,
            child,
            test_only,
            Some(InTree {
                tree,
                tree_path,
                name,
            }),
        );
        self.depth -= 1;
        nti
    }

    pub(super) fn process_blend_tree(
        &mut self,
        tree: &BlendTree,
        path: &str,
        pi: PlaybackInfo,
        test_only: bool,
    ) -> TimeInfo {
        let Some(out) = tree.output.as_deref() else {
            return TimeInfo::default();
        };
        self.blend_tree_node(
            tree,
            path,
            out,
            pi,
            1.0,
            FilterAction::Ignore,
            None,
            true,
            test_only,
        )
    }

    /// The nodes that only make sense inside a blend tree.
    pub(super) fn process_tree_node(
        &mut self,
        node: &AnimationNode,
        path: &str,
        inst: Instance,
        pi: PlaybackInfo,
        test_only: bool,
        at: Option<InTree<'_>>,
    ) -> TimeInfo {
        let Some(at) = at else {
            log::warn!("animation tree: {path} is only useful inside a blend tree");
            return TimeInfo::default();
        };
        let filters_of = |m: &MixNode| m.filter_enabled.then_some(&m.filters).cloned();
        match node {
            AnimationNode::Blend2(m) => {
                let amount = self.param_f32(&join(path, "blend_amount"));
                let f = filters_of(m);
                let f = f.as_ref();
                let n0 = self.blend_input(
                    at,
                    0,
                    pi,
                    1.0 - amount,
                    FilterAction::Blend,
                    f,
                    m.sync,
                    test_only,
                );
                let n1 =
                    self.blend_input(at, 1, pi, amount, FilterAction::Pass, f, m.sync, test_only);
                if amount > 0.5 { n1 } else { n0 }
            }
            AnimationNode::Blend3(m) => {
                let amount = self.param_f32(&join(path, "blend_amount"));
                let n0 = self.blend_input(
                    at,
                    0,
                    pi,
                    (-amount).max(0.0),
                    FilterAction::Ignore,
                    None,
                    m.sync,
                    test_only,
                );
                let n1 = self.blend_input(
                    at,
                    1,
                    pi,
                    1.0 - amount.abs(),
                    FilterAction::Ignore,
                    None,
                    m.sync,
                    test_only,
                );
                let n2 = self.blend_input(
                    at,
                    2,
                    pi,
                    amount.max(0.0),
                    FilterAction::Ignore,
                    None,
                    m.sync,
                    test_only,
                );
                if amount > 0.5 {
                    n2
                } else if amount < -0.5 {
                    n0
                } else {
                    n1
                }
            }
            AnimationNode::Add2(m) => {
                let amount = self.param_f32(&join(path, "add_amount"));
                let f = filters_of(m);
                let nti = self.blend_input(
                    at,
                    0,
                    pi,
                    1.0,
                    FilterAction::Ignore,
                    None,
                    m.sync,
                    test_only,
                );
                self.blend_input(
                    at,
                    1,
                    pi,
                    amount,
                    FilterAction::Pass,
                    f.as_ref(),
                    m.sync,
                    test_only,
                );
                nti
            }
            AnimationNode::Add3(m) => {
                let amount = self.param_f32(&join(path, "add_amount"));
                let f = filters_of(m);
                self.blend_input(
                    at,
                    0,
                    pi,
                    (-amount).max(0.0),
                    FilterAction::Pass,
                    f.as_ref(),
                    m.sync,
                    test_only,
                );
                let nti = self.blend_input(
                    at,
                    1,
                    pi,
                    1.0,
                    FilterAction::Ignore,
                    None,
                    m.sync,
                    test_only,
                );
                self.blend_input(
                    at,
                    2,
                    pi,
                    amount.max(0.0),
                    FilterAction::Pass,
                    f.as_ref(),
                    m.sync,
                    test_only,
                );
                nti
            }
            AnimationNode::Sub2(m) => {
                let amount = self.param_f32(&join(path, "sub_amount"));
                let f = filters_of(m);
                self.blend_input(
                    at,
                    1,
                    pi,
                    -amount,
                    FilterAction::Pass,
                    f.as_ref(),
                    m.sync,
                    test_only,
                );
                self.blend_input(
                    at,
                    0,
                    pi,
                    1.0,
                    FilterAction::Ignore,
                    None,
                    m.sync,
                    test_only,
                )
            }
            AnimationNode::TimeScale => {
                let scale = self.param_f32_or(&join(path, "scale"), 1.0);
                let mut pi = pi;
                if !pi.seeked {
                    pi.delta *= scale;
                }
                self.blend_input(at, 0, pi, 1.0, FilterAction::Ignore, None, true, test_only)
            }
            AnimationNode::TimeSeek => {
                let key = join(path, "seek_request");
                let seek = self.param_f32_or(&key, -1.0);
                let mut pi = pi;
                if seek >= -EPS {
                    pi.time = seek.max(0.0);
                    pi.seeked = true;
                    if !test_only {
                        self.params.insert(key, Variant::Float(-1.0));
                    }
                }
                self.blend_input(at, 0, pi, 1.0, FilterAction::Ignore, None, true, test_only)
            }
            AnimationNode::OneShot(o) => self.process_one_shot(o, path, inst, pi, test_only, at),
            AnimationNode::Transition(t) => self.process_transition(t, path, pi, test_only, at),
            _ => TimeInfo::default(),
        }
    }

    fn one_shot_state(&self, path: &str) -> OneShotState {
        match self.node_states.get(path) {
            Some(NodeState::OneShot(s)) => *s,
            _ => OneShotState::default(),
        }
    }

    /// Godot's `AnimationNodeOneShot::_process`.
    fn process_one_shot(
        &mut self,
        o: &OneShot,
        path: &str,
        inst: Instance,
        pi: PlaybackInfo,
        test_only: bool,
        at: InTree<'_>,
    ) -> TimeInfo {
        let request_key = join(path, "request");
        let request = match self.params.get(&request_key) {
            Some(Variant::Int(i)) => *i,
            Some(Variant::Float(f)) => *f as i64,
            _ => 0,
        };
        if !test_only && request != 0 {
            self.params.remove(&request_key);
        }
        let before = self.one_shot_state(path);
        let mut s = before;
        let mut is_shooting = true;
        let mut is_fading_out = s.active && !s.internal_active;
        let abs_delta = pi.delta.abs();
        let mut do_start = request == OneShotRequest::Fire as i64;
        let mut is_abort = request == OneShotRequest::Abort as i64;
        let is_reset = is_zero(pi.time) && pi.seeked;
        if is_reset {
            if !do_start && (is_fading_out || (o.abort_on_reset && s.active)) {
                is_abort = true;
            }
            if s.internal_active {
                do_start = true;
            }
        }
        if is_abort {
            s.internal_active = false;
            s.active = false;
            s.time_to_restart = -1.0;
            s.fade_out_remaining = 0.0;
            is_fading_out = false;
            is_shooting = false;
        } else if request == OneShotRequest::FadeOut as i64 && !is_fading_out {
            if s.active {
                is_fading_out = true;
                s.fade_out_remaining = o.fade_out;
                s.fade_in_remaining = 0.0;
            } else {
                is_shooting = false;
            }
            s.internal_active = false;
            s.time_to_restart = -1.0;
        } else if !do_start && !s.active {
            if s.time_to_restart >= 0.0 && !pi.seeked {
                s.time_to_restart -= abs_delta;
                if s.time_to_restart < 0.0 {
                    do_start = true;
                }
            }
            if !do_start {
                is_shooting = false;
            }
        }

        if !is_shooting {
            self.finish_one_shot(path, before, s, test_only);
            return self.blend_input(
                at,
                0,
                pi,
                1.0,
                FilterAction::Ignore,
                None,
                o.sync,
                test_only,
            );
        }

        let mut os_seek = pi.seeked;
        if do_start {
            os_seek = true;
            if !s.internal_active {
                s.fade_in_remaining = o.fade_in;
            }
            s.internal_active = true;
            s.active = true;
            is_fading_out = false;
            s.fade_out_remaining = 0.0;
        }

        let mut blend = 1.0;
        let mut use_blend = o.sync;
        if s.fade_in_remaining > EPS {
            if o.fade_in > EPS {
                use_blend = true;
                blend = (o.fade_in - s.fade_in_remaining) / o.fade_in;
                blend = crate::animation::ease_curve(blend, o.fade_in_ease);
            } else {
                blend = 0.0;
            }
        }
        if is_fading_out {
            use_blend = true;
            if o.fade_out > EPS {
                blend = s.fade_out_remaining / o.fade_out;
                blend = 1.0 - crate::animation::ease_curve(1.0 - blend, o.fade_out_ease);
            } else {
                blend = 0.0;
            }
        }

        let filters = o.filter_enabled.then_some(&o.filters);
        let main_nti = if o.mix_mode == OneShotMixMode::Add {
            self.blend_input(
                at,
                0,
                pi,
                1.0,
                FilterAction::Ignore,
                None,
                o.sync,
                test_only,
            )
        } else {
            let mut main = pi;
            main.seeked &= use_blend;
            self.blend_input(
                at,
                0,
                main,
                1.0 - blend,
                FilterAction::Blend,
                filters,
                o.sync,
                test_only,
            )
        };
        let mut shot = pi;
        if do_start {
            shot.time = 0.0;
        } else if os_seek {
            shot.time = inst.position;
        }
        shot.seeked = os_seek;
        let shot_weight = if is_zero(blend) { EPS } else { blend };
        let os_nti = self.blend_input(
            at,
            1,
            shot,
            shot_weight,
            FilterAction::Pass,
            filters,
            true,
            test_only,
        );

        if s.fade_in_remaining <= EPS && !do_start && !is_fading_out {
            let abs_os_delta = os_nti.delta.abs();
            let tscl = if is_zero(abs_delta)
                || is_zero(abs_os_delta)
                || (abs_delta - abs_os_delta).abs() < EPS
            {
                1.0
            } else {
                abs_delta / abs_os_delta
            };
            let os_rem = os_nti.remain(o.break_loop_at_end) * tscl;
            if os_rem <= o.fade_out + EPS {
                is_fading_out = true;
                s.fade_out_remaining = os_rem + abs_delta;
                s.fade_in_remaining = 0.0;
                s.internal_active = false;
            }
        }
        if !pi.seeked {
            if os_nti.remain(o.break_loop_at_end) <= EPS
                || (is_fading_out && s.fade_out_remaining <= EPS)
            {
                s.internal_active = false;
                s.active = false;
                if o.auto_restart {
                    s.time_to_restart =
                        o.auto_restart_delay + self.random() * o.auto_restart_random_delay;
                }
            }
            if !do_start {
                s.fade_in_remaining = (s.fade_in_remaining - abs_delta).max(0.0);
            }
            s.fade_out_remaining = (s.fade_out_remaining - abs_delta).max(0.0);
        }
        self.finish_one_shot(path, before, s, test_only);
        if s.internal_active { os_nti } else { main_nti }
    }

    /// Stores a OneShot's state and emits its signals.
    fn finish_one_shot(
        &mut self,
        path: &str,
        before: OneShotState,
        after: OneShotState,
        test_only: bool,
    ) {
        if test_only {
            return;
        }
        if !before.active && after.active {
            self.signal("one_shot_started", vec![path.into()]);
        } else if before.active && !after.active {
            self.signal("one_shot_finished", vec![path.into()]);
        }
        self.node_states
            .insert(path.to_owned(), NodeState::OneShot(after));
    }

    fn transition_signal(
        &mut self,
        t: &AnimationNodeTransition,
        path: &str,
        index: Option<usize>,
        started: bool,
        test_only: bool,
    ) {
        if test_only {
            return;
        }
        if let Some(input) = index.and_then(|i| t.inputs.get(i)) {
            let name = if started {
                "state_started"
            } else {
                "state_finished"
            };
            self.signal(name, vec![input.name.as_str().into(), path.into()]);
        }
    }

    /// Godot's `AnimationNodeTransition::_process`.
    fn process_transition(
        &mut self,
        t: &AnimationNodeTransition,
        path: &str,
        pi: PlaybackInfo,
        test_only: bool,
        at: InTree<'_>,
    ) -> TimeInfo {
        let n = t.inputs.len();
        let mut s = match self.node_states.get(path) {
            Some(NodeState::Transition(s)) => *s,
            _ => TransitionState::default(),
        };
        if s.current.is_none_or(|c| c >= n) {
            s.current = (n > 0).then_some(0);
            s.prev = None;
        }
        if !s.started {
            s.started = true;
            self.transition_signal(t, path, s.current, true, test_only);
        }
        let mut switched = false;
        let mut restart = false;
        let mut clear_remaining_fade = is_zero(pi.time) && pi.seeked;

        let request_key = join(path, "transition_request");
        let request = match self.params.get(&request_key) {
            Some(Variant::Str(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        };
        if let Some(request) = request {
            if !test_only {
                self.params.remove(&request_key);
            }
            match t.find_input(&request) {
                Some(new) if Some(new) == s.current => {
                    if t.allow_transition_to_self {
                        restart = t.inputs[new].reset;
                        clear_remaining_fade = true;
                    }
                }
                Some(new) => {
                    switched = true;
                    if t.xfade_time <= 0.0 {
                        self.transition_signal(t, path, s.current, false, test_only);
                    }
                    self.transition_signal(t, path, Some(new), true, test_only);
                    s.prev = s.current;
                    s.current = Some(new);
                }
                None => log::warn!("transition {path}: no input '{request}'"),
            }
        }
        if clear_remaining_fade {
            if t.xfade_time > 0.0 && s.prev_xfading > EPS {
                self.transition_signal(t, path, s.prev, false, test_only);
            }
            s.prev_xfading = 0.0;
            s.prev = None;
        }
        let Some(current) = s.current else {
            self.store_transition(path, s, test_only);
            return TimeInfo::default();
        };
        if restart {
            let mut pi = pi;
            pi.time = 0.0;
            pi.seeked = true;
            self.store_transition(path, s, test_only);
            return self.blend_input(
                at,
                current,
                pi,
                1.0,
                FilterAction::Ignore,
                None,
                true,
                test_only,
            );
        }
        if switched {
            s.prev_xfading = t.xfade_time;
        }
        if t.sync {
            for i in 0..n {
                if i != current && Some(i) != s.prev {
                    self.blend_input(at, i, pi, 0.0, FilterAction::Ignore, None, true, test_only);
                }
            }
        }
        let nti = match s.prev {
            None => {
                let nti = self.blend_input(
                    at,
                    current,
                    pi,
                    1.0,
                    FilterAction::Ignore,
                    None,
                    true,
                    test_only,
                );
                let input = &t.inputs[current];
                if input.auto_advance
                    && nti.remain(input.break_loop_at_end) <= t.xfade_time + EPS
                    && !test_only
                {
                    let next = &t.inputs[(current + 1) % n].name;
                    self.params
                        .insert(request_key.clone(), Variant::Str(next.clone()));
                }
                nti
            }
            Some(prev) => {
                let mut blend = 0.0;
                let mut blend_inv = 1.0;
                let mut use_blend = t.sync;
                if t.xfade_time > 0.0 {
                    use_blend = true;
                    blend = s.prev_xfading / t.xfade_time;
                    blend = crate::animation::ease_curve(blend, t.xfade_ease);
                    blend_inv = 1.0 - blend;
                    if is_zero(blend) {
                        blend = EPS;
                    }
                    if is_zero(blend_inv) {
                        blend_inv = EPS;
                    }
                }
                let mut cur_pi = pi;
                if t.inputs[current].reset && !pi.seeked && switched {
                    cur_pi.time = 0.0;
                    cur_pi.seeked = true;
                }
                let nti = self.blend_input(
                    at,
                    current,
                    cur_pi,
                    blend_inv,
                    FilterAction::Ignore,
                    None,
                    true,
                    test_only,
                );
                let mut prev_pi = pi;
                prev_pi.seeked &= use_blend;
                self.blend_input(
                    at,
                    prev,
                    prev_pi,
                    blend,
                    FilterAction::Ignore,
                    None,
                    true,
                    test_only,
                );
                if !pi.seeked {
                    if s.prev_xfading <= EPS {
                        if t.xfade_time > 0.0 {
                            self.transition_signal(t, path, Some(prev), false, test_only);
                        }
                        s.prev = None;
                    }
                    s.prev_xfading -= pi.delta.abs();
                }
                nti
            }
        };
        self.store_transition(path, s, test_only);
        nti
    }

    fn store_transition(&mut self, path: &str, s: TransitionState, test_only: bool) {
        if !test_only {
            self.node_states
                .insert(path.to_owned(), NodeState::Transition(s));
        }
    }

    /// A pseudo-random number in `0..1` for auto-restart delays.
    fn random(&mut self) -> f32 {
        // xorshift64*
        let mut x = *self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        *self.rng = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Read-only values of OneShot and AnimationNodeTransition nodes for `AnimationTree::get`.
pub(super) fn node_state_value(
    state: &NodeState,
    name: &str,
    node: Option<&AnimationNode>,
) -> Option<Variant> {
    match (state, name) {
        (NodeState::OneShot(s), "active") => Some(Variant::Bool(s.active)),
        (NodeState::OneShot(s), "internal_active") => Some(Variant::Bool(s.internal_active)),
        (NodeState::Transition(s), "current_index") => {
            Some(Variant::Int(s.current.map_or(-1, |c| c as i64)))
        }
        (NodeState::Transition(s), "current_state") => {
            let name = match (node, s.current) {
                (Some(AnimationNode::Transition(t)), Some(c)) => {
                    t.inputs.get(c).map_or(String::new(), |i| i.name.clone())
                }
                _ => String::new(),
            };
            Some(Variant::Str(name))
        }
        _ => None,
    }
}

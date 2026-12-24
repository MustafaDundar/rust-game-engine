//! Keyframe animation: Godot's `Animation` resource and `AnimationPlayer` node.
//!
//! An [`Animation`] has tracks. A value track sets one property of one node
//! (`"Body:position:y"`, `"Sprite:modulate"`) from keyframes; a method track calls
//! a script method at given times. Track paths are relative to the player's
//! `root_node`, which is its parent by default (`".."`), as in Godot.

use std::collections::{BTreeMap, VecDeque};

use glam::Vec3;

use crate::lists::Tag;
use crate::transform_3d::{turn_between, turned};
use crate::tween::{TweenProperty, TweenValue};
use crate::{NodeId, NodeKind, SceneTree, Variant};

/// What happens when playback reaches the end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum LoopMode {
    /// Stop at the end and emit `animation_finished`.
    #[default]
    None,
    /// Start again from the beginning.
    Linear,
    /// Play back and forth.
    PingPong,
}

/// How a value track fills the time between keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum Interpolation {
    /// The closest key's value.
    Nearest,
    /// A straight line between keys, shaped by each key's `transition`.
    #[default]
    Linear,
    /// A smooth curve through the keys (Catmull-Rom, like Godot's cubic).
    Cubic,
}

/// When a value track writes its property.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum UpdateMode {
    /// Every frame, interpolated.
    #[default]
    Continuous,
    /// Holds each key's value until the next key (good for colors that snap,
    /// or positions that jump).
    Discrete,
}

/// One keyframe of a value track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyframe {
    pub time: f32,
    pub value: TweenValue,
    /// Easing toward the next key, as Godot's `ease()` curve: 1 is linear,
    /// above 1 eases in, between 0 and 1 eases out, below 0 eases in and out.
    pub transition: f32,
}

impl Keyframe {
    pub fn new(time: f32, value: impl Into<TweenValue>) -> Self {
        Self {
            time,
            value: value.into(),
            transition: 1.0,
        }
    }

    pub fn with_transition(mut self, transition: f32) -> Self {
        self.transition = transition;
        self
    }
}

/// What a [`Track`] does.
///
/// More kinds will come, so a `match` on it needs a `_` arm.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TrackKind {
    Value {
        property: TweenProperty,
        keys: Vec<Keyframe>,
        interpolation: Interpolation,
        update: UpdateMode,
    },
    /// Calls `method` on the node's script (through `on_signal`) at each time.
    Method {
        calls: Vec<(f32, String, Vec<Variant>)>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// Node path relative to the player's `root_node` (`"."` is the root itself).
    pub node_path: String,
    /// The property path, as written in a track path after the node (`"position:y"`).
    /// Empty for method tracks.
    pub property_path: String,
    pub kind: TrackKind,
    pub enabled: bool,
}

/// Keyframed tracks with a length and loop mode (Godot's `Animation` resource).
///
/// ```
/// # use rge_core::*;
/// let bob = Animation::new(1.0)
///     .with_loop(LoopMode::Linear)
///     .value_track("Body:position:y", [(0.0, 0.0), (0.5, -8.0), (1.0, 0.0)])
///     .with_interpolation(Interpolation::Cubic)
///     .method_track(".", [(0.5, "on_bob_top")]);
/// assert_eq!(bob.tracks.len(), 2);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub length: f32,
    pub loop_mode: LoopMode,
    pub tracks: Vec<Track>,
}

/// Splits `"Body/Eye:position:x"` into `("Body/Eye", "position:x")`.
pub(crate) fn split_path(path: &str) -> (&str, &str) {
    match path.split_once(':') {
        Some((node, prop)) => (if node.is_empty() { "." } else { node }, prop),
        None => (path, ""),
    }
}

impl Animation {
    pub fn new(length: f32) -> Self {
        Self {
            length: length.max(0.0),
            loop_mode: LoopMode::None,
            tracks: Vec::new(),
        }
    }

    pub fn with_loop(mut self, loop_mode: LoopMode) -> Self {
        self.loop_mode = loop_mode;
        self
    }

    /// Adds a value track. `path` is `"NodePath:property"`, for example
    /// `"Body:position"`, `"Body:position:y"`, `"Body:rotation"`, `"Body:scale"`,
    /// `"Body:modulate"` or `"Body:modulate:a"` (the same properties tweens animate,
    /// also those of 3D nodes, see [`TweenProperty::In3D`]).
    ///
    /// Which node it is is not known here: if it does not have the property, a
    /// warning says so when the animation plays.
    pub fn value_track<V: Into<TweenValue>>(
        self,
        path: &str,
        keys: impl IntoIterator<Item = (f32, V)>,
    ) -> Self {
        self.value_track_keys(path, keys.into_iter().map(|(t, v)| Keyframe::new(t, v)))
    }

    /// Adds a value track from full [`Keyframe`]s (with per-key transitions).
    pub fn value_track_keys(
        mut self,
        path: &str,
        keys: impl IntoIterator<Item = Keyframe>,
    ) -> Self {
        let (node, prop) = split_path(path);
        let Some(property) = TweenProperty::parse(prop) else {
            log::warn!("Animation: '{prop}' in track '{path}' is not an animatable property");
            return self;
        };
        let mut keys: Vec<Keyframe> = keys.into_iter().collect();
        keys.sort_by(|a, b| a.time.total_cmp(&b.time));
        self.tracks.push(Track {
            node_path: node.to_owned(),
            property_path: prop.to_owned(),
            kind: TrackKind::Value {
                property,
                keys,
                interpolation: Interpolation::Linear,
                update: UpdateMode::Continuous,
            },
            enabled: true,
        });
        self
    }

    /// Adds a method track calling script methods on the node at `path`.
    pub fn method_track<'a>(
        self,
        path: &str,
        calls: impl IntoIterator<Item = (f32, &'a str)>,
    ) -> Self {
        self.method_track_with_args(
            path,
            calls
                .into_iter()
                .map(|(t, m)| (t, m.to_owned(), Vec::new())),
        )
    }

    pub fn method_track_with_args(
        mut self,
        path: &str,
        calls: impl IntoIterator<Item = (f32, String, Vec<Variant>)>,
    ) -> Self {
        let mut calls: Vec<_> = calls.into_iter().collect();
        calls.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.tracks.push(Track {
            node_path: split_path(path).0.to_owned(),
            property_path: String::new(),
            kind: TrackKind::Method { calls },
            enabled: true,
        });
        self
    }

    /// Sets the interpolation of the track added last.
    pub fn with_interpolation(mut self, interpolation: Interpolation) -> Self {
        if let Some(Track {
            kind: TrackKind::Value {
                interpolation: i, ..
            },
            ..
        }) = self.tracks.last_mut()
        {
            *i = interpolation;
        }
        self
    }

    /// Sets the update mode of the track added last.
    pub fn with_update(mut self, update: UpdateMode) -> Self {
        if let Some(Track {
            kind: TrackKind::Value { update: u, .. },
            ..
        }) = self.tracks.last_mut()
        {
            *u = update;
        }
        self
    }
}

/// Godot's `ease(x, curve)`.
pub(crate) fn ease_curve(x: f32, c: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if c > 0.0 {
        if c < 1.0 {
            1.0 - (1.0 - x).powf(1.0 / c)
        } else {
            x.powf(c)
        }
    } else if c < 0.0 {
        if x < 0.5 {
            (x * 2.0).powf(-c) * 0.5
        } else {
            (1.0 - (1.0 - (x - 0.5) * 2.0).powf(-c)) * 0.5 + 0.5
        }
    } else {
        0.0
    }
}

fn cubic(pre: TweenValue, a: TweenValue, b: TweenValue, post: TweenValue, w: f32) -> TweenValue {
    let f = |p: f32, a: f32, b: f32, q: f32| {
        0.5 * ((2.0 * a)
            + (-p + b) * w
            + (2.0 * p - 5.0 * a + 4.0 * b - q) * w * w
            + (-p + 3.0 * a - 3.0 * b + q) * w * w * w)
    };
    let cubic_3d = |p: Vec3, a: Vec3, b: Vec3, q: Vec3| {
        Vec3::from_array([0, 1, 2].map(|i| f(p[i], a[i], b[i], q[i])))
    };
    match (pre, a, b, post) {
        (
            TweenValue::Float(p),
            TweenValue::Float(a),
            TweenValue::Float(b),
            TweenValue::Float(q),
        ) => TweenValue::Float(f(p, a, b, q)),
        (TweenValue::Vec2(p), TweenValue::Vec2(a), TweenValue::Vec2(b), TweenValue::Vec2(q)) => {
            TweenValue::Vec2(glam::Vec2::new(
                f(p.x, a.x, b.x, q.x),
                f(p.y, a.y, b.y, q.y),
            ))
        }
        (
            TweenValue::Color(p),
            TweenValue::Color(a),
            TweenValue::Color(b),
            TweenValue::Color(q),
        ) => TweenValue::Color(crate::Color::rgba(
            f(p.r, a.r, b.r, q.r),
            f(p.g, a.g, b.g, q.g),
            f(p.b, a.b, b.b, q.b),
            f(p.a, a.a, b.a, q.a),
        )),
        (TweenValue::Vec3(p), TweenValue::Vec3(a), TweenValue::Vec3(b), TweenValue::Vec3(q)) => {
            TweenValue::Vec3(cubic_3d(p, a, b, q))
        }
        // The same with turns, counted from `a`.
        (TweenValue::Quat(p), TweenValue::Quat(a), TweenValue::Quat(b), TweenValue::Quat(q)) => {
            let next = turn_between(a, b);
            let after = next + turn_between(b, q);
            let turn = cubic_3d(-turn_between(p, a), Vec3::ZERO, next, after);
            TweenValue::Quat(turned(a, turn))
        }
        _ => a.lerp(b, w),
    }
}

/// A value track's value at time `t` (already inside `0..=length`).
pub(crate) fn sample(
    keys: &[Keyframe],
    interpolation: Interpolation,
    update: UpdateMode,
    t: f32,
    length: f32,
    wrap: bool,
) -> Option<TweenValue> {
    let first = keys.first()?;
    let last = keys.last()?;
    if keys.len() == 1 {
        return Some(first.value);
    }
    // Index of the last key at or before t (None: before the first key).
    let i = keys.iter().rposition(|k| k.time <= t + 1e-6);
    if update == UpdateMode::Discrete {
        return Some(match i {
            Some(i) => keys[i].value,
            None if wrap => last.value,
            None => first.value,
        });
    }
    // The pair of keys around t; across the loop seam when looping.
    let (a, b, span, into) = match i {
        Some(i) if i + 1 < keys.len() => {
            let (a, b) = (&keys[i], &keys[i + 1]);
            (i, i + 1, b.time - a.time, t - a.time)
        }
        Some(i) if wrap => (i, 0, length - last.time + first.time, t - last.time),
        Some(_) => return Some(last.value),
        None if wrap => (
            keys.len() - 1,
            0,
            length - last.time + first.time,
            length - last.time + t,
        ),
        None => return Some(first.value),
    };
    let (ka, kb) = (&keys[a], &keys[b]);
    if span <= 1e-6 {
        return Some(kb.value);
    }
    let w = (into / span).clamp(0.0, 1.0);
    Some(match interpolation {
        Interpolation::Nearest => {
            if w < 0.5 {
                ka.value
            } else {
                kb.value
            }
        }
        Interpolation::Linear => ka.value.lerp(kb.value, ease_curve(w, ka.transition)),
        Interpolation::Cubic => {
            let n = keys.len();
            let pre = if a > 0 {
                keys[a - 1].value
            } else if wrap {
                keys[n - 1].value
            } else {
                ka.value
            };
            let post = if b + 1 < n {
                keys[b + 1].value
            } else if wrap {
                keys[(b + 1) % n].value
            } else {
                kb.value
            };
            cubic(pre, ka.value, kb.value, post, ease_curve(w, ka.transition))
        }
    })
}

/// When an `AnimationPlayer` advances (Godot's `callback_mode_process`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum AnimationProcess {
    /// Every rendered frame, before scripts' `process`.
    #[default]
    Idle,
    /// Every physics frame, before scripts' `physics_process`.
    Physics,
    /// Only when you call `SceneTree::advance_animation`.
    Manual,
}

/// State of an `AnimationPlayer` node: a library of named animations and
/// the playback position. Emits `animation_started`, `animation_finished`,
/// `animation_changed` and `current_animation_changed`, like Godot.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationPlayer {
    pub(crate) animations: BTreeMap<String, Animation>,
    /// Played as soon as the player is processed for the first time.
    pub autoplay: Option<String>,
    pub speed_scale: f32,
    /// Track paths are relative to this node (default: the player's parent).
    pub root_node: String,
    pub process_callback: AnimationProcess,
    next: BTreeMap<String, String>,
    assigned: Option<String>,
    current: bool,
    pos: f32,
    custom_speed: f32,
    playing: bool,
    started: bool,
    queue: VecDeque<String>,
    autoplay_done: bool,
}

impl Default for AnimationPlayer {
    fn default() -> Self {
        Self {
            animations: BTreeMap::new(),
            autoplay: None,
            speed_scale: 1.0,
            root_node: "..".to_owned(),
            process_callback: AnimationProcess::Idle,
            next: BTreeMap::new(),
            assigned: None,
            current: false,
            pos: 0.0,
            custom_speed: 1.0,
            playing: false,
            started: false,
            queue: VecDeque::new(),
            autoplay_done: false,
        }
    }
}

impl AnimationPlayer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_animation(mut self, name: &str, animation: Animation) -> Self {
        self.add_animation(name, animation);
        self
    }

    pub fn with_autoplay(mut self, name: &str) -> Self {
        self.autoplay = Some(name.to_owned());
        self
    }

    pub fn add_animation(&mut self, name: &str, animation: Animation) {
        self.animations.insert(name.to_owned(), animation);
    }

    pub fn remove_animation(&mut self, name: &str) -> Option<Animation> {
        self.animations.remove(name)
    }

    pub fn has_animation(&self, name: &str) -> bool {
        self.animations.contains_key(name)
    }

    pub fn animation(&self, name: &str) -> Option<&Animation> {
        self.animations.get(name)
    }

    pub fn animation_mut(&mut self, name: &str) -> Option<&mut Animation> {
        self.animations.get_mut(name)
    }

    /// Animation names, sorted.
    pub fn animation_names(&self) -> impl Iterator<Item = &str> {
        self.animations.keys().map(String::as_str)
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// The animation being played or paused (Godot's `current_animation`);
    /// `None` once it finished or was stopped.
    pub fn current_animation(&self) -> Option<&str> {
        self.current.then_some(self.assigned.as_deref()).flatten()
    }

    /// The last animation set by `play`, kept after it finishes.
    pub fn assigned_animation(&self) -> Option<&str> {
        self.assigned.as_deref()
    }

    pub fn current_animation_position(&self) -> f32 {
        self.pos
    }

    pub fn current_animation_length(&self) -> f32 {
        self.assigned
            .as_deref()
            .and_then(|a| self.animations.get(a))
            .map_or(0.0, |a| a.length)
    }

    /// Playback speed including `speed_scale` (negative when playing backwards).
    pub fn playing_speed(&self) -> f32 {
        self.speed_scale * self.custom_speed
    }

    /// Plays `name` after the current animation (and those queued before) finish.
    pub fn queue(&mut self, name: &str) {
        self.queue.push_back(name.to_owned());
    }

    pub fn clear_queue(&mut self) {
        self.queue.clear();
    }

    pub fn queued(&self) -> impl Iterator<Item = &str> {
        self.queue.iter().map(String::as_str)
    }

    /// Queues `next` every time `animation` starts (Godot's `animation_set_next`).
    pub fn set_next(&mut self, animation: &str, next: &str) {
        if next.is_empty() {
            self.next.remove(animation);
        } else {
            self.next.insert(animation.to_owned(), next.to_owned());
        }
    }

    pub fn next_of(&self, animation: &str) -> Option<&str> {
        self.next.get(animation).map(String::as_str)
    }
}

/// Times passed while moving from `from` to `to`, split at loop seams, as
/// `(lo, hi, include_lo)` ranges: a method key at `t` fires if `lo < t <= hi`
/// (or `lo <= t` when `include_lo`).
type Span = (f32, f32, bool);

impl SceneTree {
    pub fn animation_player(&self, id: NodeId) -> Option<&AnimationPlayer> {
        match &self.node(id)?.kind {
            NodeKind::AnimationPlayer(p) => Some(p),
            _ => None,
        }
    }

    pub fn animation_player_mut(&mut self, id: NodeId) -> Option<&mut AnimationPlayer> {
        match &mut self.node_mut(id)?.kind {
            NodeKind::AnimationPlayer(p) => Some(p),
            _ => None,
        }
    }

    /// Godot's `AnimationPlayer.play(name, custom_blend, custom_speed, from_end)`
    /// without blending. An empty `name` resumes the assigned animation.
    pub fn animation_play_custom(&mut self, id: NodeId, name: &str, speed: f32, from_end: bool) {
        self.animation_play_internal(id, name, speed, from_end, false);
    }

    /// Plays `name` backwards from its end (Godot's `play_backwards`).
    pub fn animation_play_backwards(&mut self, id: NodeId, name: &str) {
        self.animation_play_custom(id, name, -1.0, true);
    }

    fn animation_play_internal(
        &mut self,
        id: NodeId,
        name: &str,
        speed: f32,
        from_end: bool,
        from_queue: bool,
    ) {
        let Some(p) = self.animation_player_mut(id) else {
            return;
        };
        let name = if name.is_empty() {
            match &p.assigned {
                Some(a) => a.clone(),
                None => {
                    log::warn!("AnimationPlayer: play() with no animation assigned");
                    return;
                }
            }
        } else {
            name.to_owned()
        };
        let Some(length) = p.animations.get(&name).map(|a| a.length) else {
            log::warn!("AnimationPlayer: no animation named '{name}'");
            return;
        };
        if !from_queue {
            p.queue.clear();
        }
        p.current = true;
        p.custom_speed = speed;
        let mut changed = false;
        if p.assigned.as_deref() != Some(&name) {
            p.pos = if from_end { length } else { 0.0 };
            p.assigned = Some(name.clone());
            changed = true;
        } else if from_end && p.pos <= 0.0 {
            p.pos = length;
        } else if !from_end && p.pos >= length {
            p.pos = 0.0;
        } else if p.playing {
            return;
        }
        p.started = true;
        p.playing = true;
        let next = p.next.get(&name).cloned();
        if let Some(next) = &next {
            p.queue.push_back(next.clone());
        }
        if changed {
            self.emit_signal(
                id,
                "current_animation_changed",
                [Variant::from(name.as_str())],
            );
        }
        self.emit_signal(id, "animation_started", [Variant::from(name.as_str())]);
    }

    /// Pauses, keeping the position; `play` with the same name (or `""`) resumes.
    pub fn animation_pause(&mut self, id: NodeId) {
        if let Some(p) = self.animation_player_mut(id) {
            p.playing = false;
            p.queue.clear();
        }
    }

    /// Stops and rewinds to the start. Unless `keep_state`, the nodes are set
    /// to how the animation looks at its start (Godot's `stop(keep_state)`).
    pub fn animation_stop(&mut self, id: NodeId, keep_state: bool) {
        let Some(p) = self.animation_player_mut(id) else {
            return;
        };
        let was_current = std::mem::replace(&mut p.current, false);
        p.playing = false;
        p.queue.clear();
        p.custom_speed = 1.0;
        p.pos = 0.0;
        if !keep_state {
            self.apply_animation(id, 0.0);
        }
        if was_current {
            self.emit_signal(id, "current_animation_changed", [Variant::from("")]);
        }
    }

    /// Jumps to `seconds`. With `update`, the nodes change now; otherwise on the
    /// next processed frame. Method keys in between are skipped.
    pub fn animation_seek(&mut self, id: NodeId, seconds: f32, update: bool) {
        let Some(p) = self.animation_player_mut(id) else {
            return;
        };
        let length = p.current_animation_length();
        p.pos = seconds.clamp(0.0, length);
        p.started = false;
        if update {
            let pos = p.pos;
            self.apply_animation(id, pos);
        }
    }

    /// Advances a player by `delta` seconds by hand (for `AnimationProcess::Manual`,
    /// or to fast-forward any player).
    pub fn advance_animation(&mut self, id: NodeId, delta: f32) {
        self.step_animation_player(id, delta);
    }

    pub(crate) fn update_animation_players(&mut self, mode: AnimationProcess, delta: f32) {
        let ids: Vec<NodeId> = self
            .nodes_of(Tag::AnimationPlayer)
            .iter()
            .copied()
            .filter(|&id| {
                self.node(id).is_some_and(|n| {
                    n.is_ready
                        && n.processing
                        && !n.queued_for_free
                        && matches!(&n.kind, NodeKind::AnimationPlayer(p) if p.process_callback == mode)
                })
            })
            .collect();
        for id in ids {
            self.step_animation_player(id, delta);
        }
    }

    fn step_animation_player(&mut self, id: NodeId, delta: f32) {
        let Some(p) = self.animation_player_mut(id) else {
            return;
        };
        if !p.autoplay_done {
            p.autoplay_done = true;
            if let Some(name) = p.autoplay.clone() {
                self.animation_play_custom(id, &name, 1.0, false);
            }
        }
        let Some(p) = self.animation_player_mut(id) else {
            return;
        };
        if !p.playing {
            return;
        }
        let Some(name) = p.assigned.clone() else {
            return;
        };
        let Some(anim) = p.animations.get(&name) else {
            p.playing = false;
            return;
        };
        let (length, loop_mode) = (anim.length, anim.loop_mode);
        let prev = p.pos;
        let mut spans: Vec<Span> = Vec::new();
        let mut end_reached = false;
        let mut end_notify = false;
        if std::mem::take(&mut p.started) {
            // The first frame applies the start position and fires keys exactly there.
            spans.push((prev, prev, true));
        } else {
            let d = delta * p.speed_scale * p.custom_speed;
            let backwards = d < 0.0;
            let mut next = prev + d;
            match loop_mode {
                LoopMode::None => {
                    if !backwards && next >= length {
                        next = length;
                        end_reached = true;
                        end_notify = prev < length;
                    } else if backwards && next <= 0.0 {
                        next = 0.0;
                        end_reached = true;
                        end_notify = prev > 0.0;
                    }
                    spans.push((prev.min(next), prev.max(next), false));
                }
                LoopMode::Linear if length > 0.0 => {
                    // Like Godot's fposmod, landing exactly on the end wraps to the start.
                    if !backwards && next >= length {
                        spans.push((prev, length, false));
                        next = next.rem_euclid(length);
                        spans.push((0.0, next, true));
                    } else if backwards && next <= 0.0 {
                        spans.push((0.0, prev, true));
                        next = next.rem_euclid(length);
                        spans.push((next, length, false));
                    } else {
                        spans.push((prev.min(next), prev.max(next), false));
                    }
                }
                LoopMode::PingPong if length > 0.0 => {
                    if !backwards && next > length {
                        spans.push((prev, length, false));
                        next = (2.0 * length - next).max(0.0);
                        spans.push((next, length, true));
                        p.custom_speed = -p.custom_speed;
                    } else if backwards && next < 0.0 {
                        spans.push((0.0, prev, true));
                        next = (-next).min(length);
                        spans.push((0.0, next, false));
                        p.custom_speed = -p.custom_speed;
                    } else {
                        spans.push((prev.min(next), prev.max(next), false));
                    }
                }
                _ => {
                    next = 0.0;
                }
            }
            p.pos = next;
        }
        let pos = p.pos;
        let root = p.root_node.clone();
        // Method keys passed this frame.
        let mut calls: Vec<(NodeId, String, Vec<Variant>)> = Vec::new();
        if let Some(anim) = self
            .animation_player(id)
            .and_then(|p| p.animations.get(&name))
        {
            let root_id = self.get_node_from(id, &root);
            for track in anim.tracks.iter().filter(|t| t.enabled) {
                let TrackKind::Method { calls: keys } = &track.kind else {
                    continue;
                };
                let Some(target) = root_id.and_then(|r| self.get_node_from(r, &track.node_path))
                else {
                    continue;
                };
                for &(lo, hi, include_lo) in &spans {
                    for (t, method, args) in keys {
                        let after_lo = if include_lo { *t >= lo } else { *t > lo };
                        if after_lo && *t <= hi {
                            calls.push((target, method.clone(), args.clone()));
                        }
                    }
                }
            }
        }
        for (target, method, args) in calls {
            self.queue_call(target, &method, args);
        }
        self.apply_animation(id, pos);

        if end_reached {
            let Some(p) = self.animation_player_mut(id) else {
                return;
            };
            if let Some(next) = p.queue.pop_front() {
                if end_notify {
                    self.emit_signal(id, "animation_finished", [Variant::from(name.as_str())]);
                }
                self.animation_play_internal(id, &next, 1.0, false, true);
                if end_notify {
                    self.emit_signal(
                        id,
                        "animation_changed",
                        [Variant::from(name.as_str()), Variant::from(next.as_str())],
                    );
                }
            } else {
                p.playing = false;
                p.current = false;
                if end_notify {
                    self.emit_signal(id, "animation_finished", [Variant::from(name.as_str())]);
                    self.emit_signal(id, "current_animation_changed", [Variant::from("")]);
                }
            }
        }
    }

    /// Writes every value track of the assigned animation at time `pos`.
    fn apply_animation(&mut self, id: NodeId, pos: f32) {
        let Some(p) = self.animation_player(id) else {
            return;
        };
        let Some(anim) = p.assigned.as_deref().and_then(|a| p.animations.get(a)) else {
            return;
        };
        let Some(root_id) = self.get_node_from(id, &p.root_node) else {
            return;
        };
        let wrap = anim.loop_mode == LoopMode::Linear;
        let mut writes: Vec<(NodeId, TweenProperty, TweenValue)> = Vec::new();
        for track in anim.tracks.iter().filter(|t| t.enabled) {
            let TrackKind::Value {
                property,
                keys,
                interpolation,
                update,
            } = &track.kind
            else {
                continue;
            };
            let Some(target) = self.get_node_from(root_id, &track.node_path) else {
                continue;
            };
            if let Some(v) = sample(keys, *interpolation, *update, pos, anim.length, wrap) {
                writes.push((target, *property, v));
            }
        }
        for (target, property, value) in writes {
            self.set_animated(target, property, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn godot_ease_curve() {
        assert_eq!(ease_curve(0.5, 1.0), 0.5);
        assert!((ease_curve(0.5, 2.0) - 0.25).abs() < 1e-6); // ease in
        assert!((ease_curve(0.5, 0.5) - 0.75).abs() < 1e-6); // ease out
        assert!((ease_curve(0.25, -2.0) - 0.125).abs() < 1e-6); // in-out
        assert_eq!(ease_curve(0.5, 0.0), 0.0);
    }

    #[test]
    fn sampling_between_keys() {
        let keys = [
            Keyframe::new(0.0, 0.0),
            Keyframe::new(1.0, 10.0),
            Keyframe::new(2.0, 0.0),
        ];
        let at = |i, u, t, wrap| match sample(&keys, i, u, t, 3.0, wrap) {
            Some(TweenValue::Float(v)) => v,
            other => panic!("{other:?}"),
        };
        let (lin, cont) = (Interpolation::Linear, UpdateMode::Continuous);
        assert_eq!(at(lin, cont, 0.5, false), 5.0);
        assert_eq!(at(lin, cont, 1.5, false), 5.0);
        assert_eq!(at(lin, cont, 2.5, false), 0.0);
        assert_eq!(at(Interpolation::Nearest, cont, 0.6, false), 10.0);
        assert_eq!(at(lin, UpdateMode::Discrete, 0.9, false), 0.0);
        assert_eq!(at(lin, UpdateMode::Discrete, 1.0, false), 10.0);
        // Cubic passes through the keys and overshoots smoothly between them.
        assert_eq!(at(Interpolation::Cubic, cont, 1.0, false), 10.0);
        assert!(at(Interpolation::Cubic, cont, 0.5, false) > 5.0);
        // Looping wraps from the last key (2.0) back to the first (3.0 = 0.0).
        let keys2 = [Keyframe::new(0.5, 0.0), Keyframe::new(2.0, 10.0)];
        let v = sample(&keys2, lin, cont, 2.75, 3.0, true);
        assert_eq!(v, Some(TweenValue::Float(5.0)));
        let v = sample(&keys2, lin, cont, 0.2, 3.0, true);
        assert!(
            matches!(v, Some(TweenValue::Float(x)) if (x - 2.0).abs() < 1e-5),
            "{v:?}"
        );
    }
}

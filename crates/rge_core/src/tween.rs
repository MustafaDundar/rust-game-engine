//! Property animation via script, modelled on Godot 4's `Tween`.
//!
//! ```
//! use rge_core::prelude::*;
//! # let mut tree = SceneTree::new();
//! # let coin = tree.add_child(tree.root(), Node::circle("Coin", 8.0, Color::YELLOW));
//! tree.create_tween(coin)
//!     .tween_property(coin, "scale", Vec2::splat(1.5), 0.2)
//!     .with_trans(Trans::Back)
//!     .with_ease(Ease::Out)
//!     .parallel()
//!     .tween_property(coin, "modulate:a", 0.0, 0.2)
//!     .tween_callback(coin, "on_collected");
//! ```

use glam::{Quat, Vec2, Vec3};

use crate::properties_3d::PropertyPath3D;
use crate::transform_3d::{turn_between, turned, unit};
use crate::{Color, NodeData, NodeId, NodeKind, SceneTree, Variant};

/// Transition curve shape (Godot's `TransitionType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Trans {
    #[default]
    Linear,
    Sine,
    Quint,
    Quart,
    Quad,
    Expo,
    Elastic,
    Cubic,
    Circ,
    Bounce,
    Back,
    Spring,
}

/// Which end of the curve the transition applies to (Godot's `EaseType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Ease {
    In,
    Out,
    #[default]
    InOut,
    OutIn,
}

// Easing curves: Robert Penner's equations, normalized to t, b = 0, c = 1, d = 1,
// following Godot's `scene/animation/easing_equations.h` (MIT).
fn ease_in(trans: Trans, t: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    match trans {
        Trans::Linear => t,
        Trans::Sine => 1.0 - (t * PI / 2.0).cos(),
        Trans::Quint => t.powi(5),
        Trans::Quart => t.powi(4),
        Trans::Quad => t * t,
        Trans::Expo => {
            if t == 0.0 {
                0.0
            } else {
                2f32.powf(10.0 * (t - 1.0)) - 0.001
            }
        }
        Trans::Elastic => {
            if t == 0.0 || t == 1.0 {
                return t;
            }
            let t = t - 1.0;
            let p = 0.3;
            let s = p / 4.0;
            -(2f32.powf(10.0 * t) * ((t - s) * TAU / p).sin())
        }
        Trans::Cubic => t * t * t,
        Trans::Circ => -((1.0 - t * t).max(0.0).sqrt() - 1.0),
        Trans::Bounce => 1.0 - ease_out(Trans::Bounce, 1.0 - t),
        Trans::Back => {
            let s = 1.70158;
            t * t * ((s + 1.0) * t - s)
        }
        Trans::Spring => 1.0 - ease_out(Trans::Spring, 1.0 - t),
    }
}

fn ease_out(trans: Trans, t: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    match trans {
        Trans::Linear => t,
        Trans::Sine => (t * PI / 2.0).sin(),
        Trans::Quint => (t - 1.0).powi(5) + 1.0,
        Trans::Quart => 1.0 - (t - 1.0).powi(4),
        Trans::Quad => -t * (t - 2.0),
        Trans::Expo => {
            if t == 1.0 {
                1.0
            } else {
                1.001 * (1.0 - 2f32.powf(-10.0 * t))
            }
        }
        Trans::Elastic => {
            if t == 0.0 || t == 1.0 {
                return t;
            }
            let p = 0.3;
            let s = p / 4.0;
            2f32.powf(-10.0 * t) * ((t - s) * TAU / p).sin() + 1.0
        }
        Trans::Cubic => (t - 1.0).powi(3) + 1.0,
        Trans::Circ => (1.0 - (t - 1.0) * (t - 1.0)).max(0.0).sqrt(),
        Trans::Bounce => {
            if t < 1.0 / 2.75 {
                7.5625 * t * t
            } else if t < 2.0 / 2.75 {
                let t = t - 1.5 / 2.75;
                7.5625 * t * t + 0.75
            } else if t < 2.5 / 2.75 {
                let t = t - 2.25 / 2.75;
                7.5625 * t * t + 0.9375
            } else {
                let t = t - 2.625 / 2.75;
                7.5625 * t * t + 0.984375
            }
        }
        Trans::Back => {
            let s = 1.70158;
            let t = t - 1.0;
            t * t * ((s + 1.0) * t + s) + 1.0
        }
        Trans::Spring => {
            let s = 1.0 - t;
            ((t * PI * (0.2 + 2.5 * t * t * t)).sin() * s.powf(2.2) + t) * (1.0 + 1.2 * s)
        }
    }
}

/// Maps linear progress `t` in `0..=1` through a Godot-compatible easing curve.
pub fn ease(trans: Trans, ease: Ease, t: f32) -> f32 {
    use std::f32::consts::TAU;
    let t = t.clamp(0.0, 1.0);
    match ease {
        Ease::In => ease_in(trans, t),
        Ease::Out => ease_out(trans, t),
        Ease::InOut => match trans {
            // Back and Elastic use their own in-out constants in Godot.
            Trans::Back => {
                let s = 1.70158 * 1.525;
                let t = t * 2.0;
                if t < 1.0 {
                    0.5 * (t * t * ((s + 1.0) * t - s))
                } else {
                    let t = t - 2.0;
                    0.5 * (t * t * ((s + 1.0) * t + s) + 2.0)
                }
            }
            Trans::Elastic => {
                if t == 0.0 || t == 1.0 {
                    return t;
                }
                let t = t * 2.0;
                let p = 0.3 * 1.5;
                let s = p / 4.0;
                if t < 1.0 {
                    let t = t - 1.0;
                    -0.5 * (2f32.powf(10.0 * t) * ((t - s) * TAU / p).sin())
                } else {
                    let t = t - 1.0;
                    2f32.powf(-10.0 * t) * ((t - s) * TAU / p).sin() * 0.5 + 1.0
                }
            }
            _ if t < 0.5 => ease_in(trans, t * 2.0) * 0.5,
            _ => 0.5 + ease_out(trans, t * 2.0 - 1.0) * 0.5,
        },
        Ease::OutIn => {
            if t < 0.5 {
                ease_out(trans, t * 2.0) * 0.5
            } else {
                0.5 + ease_in(trans, t * 2.0 - 1.0) * 0.5
            }
        }
    }
}

/// A value a tween can animate.
///
/// More types will come, so a `match` on it needs a `_` arm.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum TweenValue {
    Float(f32),
    Vec2(Vec2),
    Color(Color),
    Vec3(Vec3),
    /// A rotation in 3D. It turns the short way, at an even speed.
    Quat(Quat),
}

impl From<f32> for TweenValue {
    fn from(v: f32) -> Self {
        TweenValue::Float(v)
    }
}

impl From<Vec2> for TweenValue {
    fn from(v: Vec2) -> Self {
        TweenValue::Vec2(v)
    }
}

impl From<Color> for TweenValue {
    fn from(v: Color) -> Self {
        TweenValue::Color(v)
    }
}

impl From<Vec3> for TweenValue {
    fn from(v: Vec3) -> Self {
        TweenValue::Vec3(v)
    }
}

impl From<Quat> for TweenValue {
    fn from(v: Quat) -> Self {
        TweenValue::Quat(v)
    }
}

impl TweenValue {
    /// The value of a property of a 3D node.
    fn from_variant(v: &Variant) -> Option<Self> {
        match v {
            Variant::Float(v) => Some((*v as f32).into()),
            Variant::Vec3(v) => Some((*v).into()),
            Variant::Quat(v) => Some((*v).into()),
            Variant::Color(v) => Some((*v).into()),
            _ => None,
        }
    }

    fn to_variant(self) -> Variant {
        match self {
            TweenValue::Float(v) => v.into(),
            TweenValue::Vec2(v) => v.into(),
            TweenValue::Vec3(v) => v.into(),
            TweenValue::Quat(v) => v.into(),
            TweenValue::Color(v) => v.into(),
        }
    }

    /// `w` may be outside of 0 to 1.
    pub(crate) fn lerp(self, to: TweenValue, w: f32) -> TweenValue {
        match (self, to) {
            (TweenValue::Float(a), TweenValue::Float(b)) => TweenValue::Float(a + (b - a) * w),
            (TweenValue::Vec2(a), TweenValue::Vec2(b)) => TweenValue::Vec2(a + (b - a) * w),
            (TweenValue::Color(a), TweenValue::Color(b)) => TweenValue::Color(Color::rgba(
                a.r + (b.r - a.r) * w,
                a.g + (b.g - a.g) * w,
                a.b + (b.b - a.b) * w,
                a.a + (b.a - a.a) * w,
            )),
            (TweenValue::Vec3(a), TweenValue::Vec3(b)) => TweenValue::Vec3(a + (b - a) * w),
            // Not number by number, and not by `slerp`, which stops at 0 and 1.
            (TweenValue::Quat(a), TweenValue::Quat(b)) => {
                TweenValue::Quat(turned(a, turn_between(a, b) * w))
            }
            _ => to,
        }
    }

    fn add(self, other: TweenValue) -> TweenValue {
        match (self, other) {
            (TweenValue::Float(a), TweenValue::Float(b)) => TweenValue::Float(a + b),
            (TweenValue::Vec2(a), TweenValue::Vec2(b)) => TweenValue::Vec2(a + b),
            (TweenValue::Color(a), TweenValue::Color(b)) => {
                TweenValue::Color(Color::rgba(a.r + b.r, a.g + b.g, a.b + b.b, a.a + b.a))
            }
            (TweenValue::Vec3(a), TweenValue::Vec3(b)) => TweenValue::Vec3(a + b),
            // First as before, then the turn around its own axes.
            (TweenValue::Quat(a), TweenValue::Quat(b)) => TweenValue::Quat(unit(a * b)),
            _ => other,
        }
    }
}

/// Animatable node properties, named like Godot's property paths.
///
/// For a 3D node, those that it has too are the ones of its 3D transform:
/// `"position"` and `"scale"` (Vec3), `"position:x"`, and `"rotation"` (Vec3,
/// radians).
///
/// More will come, so a `match` on it needs a `_` arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TweenProperty {
    /// `"position"` (Vec2)
    Position,
    /// `"position:x"` (float)
    PositionX,
    /// `"position:y"` (float)
    PositionY,
    /// `"rotation"` (float, radians)
    Rotation,
    /// `"scale"` (Vec2)
    Scale,
    /// `"modulate"` (Color): the color of sprites, rects, circles, labels and buttons
    Modulate,
    /// `"modulate:a"` (float): opacity only
    ModulateAlpha,
    /// `"progress"` (float): pixels along the path, for a `PathFollow2D`
    Progress,
    /// `"energy"` (float): brightness of a `PointLight2D` or `DirectionalLight2D`
    Energy,
    /// `"progress_ratio"` (float): 0..1 along the path, for a `PathFollow2D`
    ProgressRatio,
    /// `"visible_characters"` (float, rounded down): characters shown by a `RichTextLabel`
    VisibleCharacters,
    /// `"visible_ratio"` (float): 0..1 of a `RichTextLabel`'s text shown (a typewriter)
    VisibleRatio,
    /// `"frame"` (float, rounded down): the frame of an `AnimatedSprite2D`. With no
    /// current animation it is the sheet cell, for frame-by-frame keyframe animation.
    Frame,
    /// Any other number, rotation or color of 3D nodes, by its name in scene
    /// files: `"position:z"`, `"rotation_degrees"`, `"rotation_degrees:y"`,
    /// `"fov"` or `"light_color"` (see [`node_types_3d`](crate::node_types_3d)),
    /// and `"quaternion"` (Quat).
    In3D(PropertyPath3D),
}

impl TweenProperty {
    pub fn parse(path: &str) -> Option<Self> {
        Some(match path {
            "position" => Self::Position,
            "position:x" => Self::PositionX,
            "position:y" => Self::PositionY,
            "rotation" => Self::Rotation,
            "scale" => Self::Scale,
            "modulate" | "color" => Self::Modulate,
            "modulate:a" | "color:a" => Self::ModulateAlpha,
            "progress" => Self::Progress,
            "energy" => Self::Energy,
            "progress_ratio" => Self::ProgressRatio,
            "visible_characters" => Self::VisibleCharacters,
            "visible_ratio" => Self::VisibleRatio,
            "frame" => Self::Frame,
            _ => {
                let path = PropertyPath3D::parse(path)?;
                return path.is_animatable().then_some(Self::In3D(path));
            }
        })
    }

    /// What it is for a 3D node.
    fn path_3d(self) -> Option<PropertyPath3D> {
        Some(match self {
            Self::Position => PropertyPath3D::new("position", None),
            Self::PositionX => PropertyPath3D::new("position", Some(0)),
            Self::PositionY => PropertyPath3D::new("position", Some(1)),
            Self::Rotation => PropertyPath3D::new("rotation", None),
            Self::Scale => PropertyPath3D::new("scale", None),
            Self::In3D(path) => path,
            _ => return None,
        })
    }

    fn color_mut(node: &mut NodeData) -> Option<&mut Color> {
        match &mut node.kind {
            NodeKind::Sprite2D { modulate, .. } => Some(modulate),
            NodeKind::AnimatedSprite2D(s) => Some(&mut s.modulate),
            NodeKind::ColorRect { color, .. }
            | NodeKind::Circle2D { color, .. }
            | NodeKind::Label { color, .. } => Some(color),
            NodeKind::Button(b) => Some(&mut b.modulate),
            NodeKind::TileMapLayer(t) => Some(&mut t.modulate),
            NodeKind::Polygon2D(p) => Some(&mut p.color),
            NodeKind::CanvasModulate { color } => Some(color),
            NodeKind::PointLight2D(l) => Some(&mut l.color),
            NodeKind::DirectionalLight2D(l) => Some(&mut l.color),
            NodeKind::Line2D(l) => Some(&mut l.default_color),
            _ => None,
        }
    }

    /// For nodes that are not 3D.
    fn get(self, node: &mut NodeData) -> Option<TweenValue> {
        let t = &node.transform;
        Some(match self {
            Self::Position => t.position.into(),
            Self::PositionX => t.position.x.into(),
            Self::PositionY => t.position.y.into(),
            Self::Rotation => t.rotation.into(),
            Self::Scale => t.scale.into(),
            Self::Modulate => (*Self::color_mut(node)?).into(),
            Self::ModulateAlpha => Self::color_mut(node)?.a.into(),
            Self::Energy => match &node.kind {
                NodeKind::PointLight2D(l) => l.energy.into(),
                NodeKind::DirectionalLight2D(l) => l.energy.into(),
                _ => return None,
            },
            Self::Frame => match &node.kind {
                NodeKind::AnimatedSprite2D(s) => (s.frame as f32).into(),
                _ => return None,
            },
            Self::VisibleCharacters | Self::VisibleRatio => {
                let NodeKind::RichTextLabel(l) = &node.kind else {
                    return None;
                };
                if self == Self::VisibleRatio {
                    l.visible_ratio().into()
                } else if l.visible_characters() < 0 {
                    (l.total_character_count() as f32).into()
                } else {
                    (l.visible_characters() as f32).into()
                }
            }
            Self::Progress | Self::ProgressRatio => {
                let NodeKind::PathFollow2D(f) = &node.kind else {
                    return None;
                };
                if self == Self::Progress {
                    f.progress().into()
                } else {
                    f.progress_ratio().into()
                }
            }
            Self::In3D(_) => return None,
        })
    }

    /// For nodes that are not 3D.
    fn set(self, node: &mut NodeData, value: TweenValue) {
        let t = &mut node.transform;
        match (self, value) {
            (Self::Position, TweenValue::Vec2(v)) => t.position = v,
            (Self::PositionX, TweenValue::Float(v)) => t.position.x = v,
            (Self::PositionY, TweenValue::Float(v)) => t.position.y = v,
            (Self::Rotation, TweenValue::Float(v)) => t.rotation = v,
            (Self::Scale, TweenValue::Vec2(v)) => t.scale = v,
            (Self::Modulate, TweenValue::Color(c)) => {
                if let Some(color) = Self::color_mut(node) {
                    *color = c;
                }
            }
            (Self::ModulateAlpha, TweenValue::Float(a)) => {
                if let Some(color) = Self::color_mut(node) {
                    color.a = a;
                }
            }
            (Self::Frame, TweenValue::Float(v)) => {
                if let NodeKind::AnimatedSprite2D(s) = &mut node.kind {
                    s.frame = v.max(0.0).floor() as usize;
                }
            }
            (Self::Energy, TweenValue::Float(v)) => match &mut node.kind {
                NodeKind::PointLight2D(l) => l.energy = v,
                NodeKind::DirectionalLight2D(l) => l.energy = v,
                _ => {}
            },
            (Self::Progress, TweenValue::Float(v)) => {
                if let NodeKind::PathFollow2D(f) = &mut node.kind {
                    f.set_progress(v);
                }
            }
            (Self::ProgressRatio, TweenValue::Float(v)) => {
                if let NodeKind::PathFollow2D(f) = &mut node.kind {
                    f.set_progress_ratio(v);
                }
            }
            (Self::VisibleCharacters, TweenValue::Float(v)) => {
                if let NodeKind::RichTextLabel(l) = &mut node.kind {
                    l.set_visible_characters(v.floor() as i32);
                }
            }
            (Self::VisibleRatio, TweenValue::Float(v)) => {
                if let NodeKind::RichTextLabel(l) = &mut node.kind {
                    l.set_visible_ratio(v);
                }
            }
            (prop, value) => log::warn!("tween: {value:?} does not fit property {prop:?}"),
        }
    }
}

/// Handle to a running tween.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TweenId(u64);

#[derive(Clone, Debug)]
enum Action {
    Property {
        node: NodeId,
        property: TweenProperty,
        to: TweenValue,
        from: Option<TweenValue>,
        relative: bool,
        start: Option<TweenValue>,
    },
    Interval,
    Callback {
        node: NodeId,
        method: String,
        args: Vec<Variant>,
    },
}

#[derive(Clone, Debug)]
struct Tweener {
    action: Action,
    duration: f32,
    delay: f32,
    trans: Trans,
    ease: Ease,
    elapsed: f32,
    started: bool,
}

impl Tweener {
    fn end(&self) -> f32 {
        self.delay + self.duration
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Tween {
    id: TweenId,
    bound: NodeId,
    /// Each step is a group of tweeners running in parallel.
    steps: Vec<Vec<Tweener>>,
    step: usize,
    /// Total runs; 0 = forever.
    loops: u32,
    loops_done: u32,
    default_trans: Trans,
    default_ease: Ease,
    parallel_default: bool,
    next_parallel: bool,
    speed_scale: f32,
    on_finished: Vec<(NodeId, String)>,
}

impl Tween {
    fn push(&mut self, tweener: Tweener) {
        let parallel = (self.next_parallel || self.parallel_default) && !self.steps.is_empty();
        self.next_parallel = false;
        if parallel {
            self.steps.last_mut().expect("checked").push(tweener);
        } else {
            self.steps.push(vec![tweener]);
        }
    }

    fn last(&mut self) -> Option<&mut Tweener> {
        self.steps.last_mut().and_then(|s| s.last_mut())
    }
}

/// Chainable builder returned by [`SceneTree::create_tween`] and [`SceneTree::tween`].
///
/// `set_*` methods change the tween (like Godot's `Tween.set_trans`), `with_*`
/// methods change the tweener added last (like `PropertyTweener.set_trans`).
pub struct TweenBuilder<'a> {
    tree: &'a mut SceneTree,
    id: TweenId,
}

impl TweenBuilder<'_> {
    fn tween(&mut self) -> &mut Tween {
        self.tree
            .tweens
            .iter_mut()
            .find(|t| t.id == self.id)
            .expect("builder always refers to a live tween")
    }

    fn add(mut self, action: Action, duration: f32) -> Self {
        let tween = self.tween();
        let (trans, ease) = (tween.default_trans, tween.default_ease);
        tween.push(Tweener {
            action,
            duration: duration.max(0.0),
            delay: 0.0,
            trans,
            ease,
            elapsed: 0.0,
            started: false,
        });
        self
    }

    pub fn id(&self) -> TweenId {
        self.id
    }

    /// Animates `property` (`"position"`, `"position:x"`, `"rotation"`, `"scale"`,
    /// `"modulate"`, `"modulate:a"`) of `node` to `to` over `duration` seconds.
    ///
    /// Of a 3D node, every number and rotation (see [`TweenProperty::In3D`]):
    ///
    /// ```
    /// use rge_core::prelude::*;
    /// let mut tree = SceneTree::new();
    /// let door = tree.add_child(tree.root(), Node::node3d("Door"));
    /// tree.create_tween(door)
    ///     .tween_property(door, "rotation_degrees:y", 90.0, 0.5)
    ///     .tween_property(door, "position", vec3(0.0, 2.0, 0.0), 1.0)
    ///     .tween_property(door, "quaternion", Quat::IDENTITY, 0.5);
    /// for _ in 0..8 {
    ///     tree.process_step(0.25);
    /// }
    /// let t = tree.transform_3d(door).unwrap();
    /// assert_eq!((t.position, t.rotation), (vec3(0.0, 2.0, 0.0), Quat::IDENTITY));
    /// ```
    pub fn tween_property(
        self,
        node: NodeId,
        property: &str,
        to: impl Into<TweenValue>,
        duration: f32,
    ) -> Self {
        let to = to.into();
        let is_3d = self.tree.has_properties_3d(node);
        let parsed = TweenProperty::parse(property)
            .filter(|p| is_3d || !matches!(p, TweenProperty::In3D(_)));
        let Some(parsed) = parsed else {
            log::warn!("tween_property: unknown property '{property}'");
            return self;
        };
        if is_3d && let Err(e) = self.tree.check_animated_3d(node, parsed, to) {
            let path = self.tree.path_of(node);
            log::warn!("tween_property: '{path}': {e}");
            return self;
        }
        self.add(
            Action::Property {
                node,
                property: parsed,
                to,
                from: None,
                relative: false,
                start: None,
            },
            duration,
        )
    }

    /// Waits `seconds` before the next step.
    pub fn tween_interval(self, seconds: f32) -> Self {
        self.add(Action::Interval, seconds)
    }

    /// Calls `method` on `node`'s script (via `on_signal`) when this step is reached.
    pub fn tween_callback(self, node: NodeId, method: &str) -> Self {
        self.tween_callback_with(node, method, Vec::new())
    }

    pub fn tween_callback_with(self, node: NodeId, method: &str, args: Vec<Variant>) -> Self {
        self.add(
            Action::Callback {
                node,
                method: method.to_owned(),
                args,
            },
            0.0,
        )
    }

    /// The next tweener runs together with the previous one.
    pub fn parallel(mut self) -> Self {
        self.tween().next_parallel = true;
        self
    }

    /// Makes every following tweener run in parallel (until `chain`).
    pub fn set_parallel(mut self, parallel: bool) -> Self {
        self.tween().parallel_default = parallel;
        self
    }

    /// After `set_parallel(true)`, starts a new sequential step.
    pub fn chain(mut self) -> Self {
        let tween = self.tween();
        tween.next_parallel = false;
        // An empty group forces the next tweener into a new step.
        if tween.parallel_default {
            tween.steps.push(Vec::new());
        }
        self
    }

    /// Runs the whole sequence `loops` times; 0 repeats forever.
    pub fn set_loops(mut self, loops: u32) -> Self {
        self.tween().loops = loops;
        self
    }

    /// Default transition for tweeners added after this call.
    pub fn set_trans(mut self, trans: Trans) -> Self {
        self.tween().default_trans = trans;
        self
    }

    /// Default ease for tweeners added after this call.
    pub fn set_ease(mut self, ease: Ease) -> Self {
        self.tween().default_ease = ease;
        self
    }

    pub fn set_speed_scale(mut self, speed: f32) -> Self {
        self.tween().speed_scale = speed;
        self
    }

    /// Transition of the last added tweener.
    pub fn with_trans(mut self, trans: Trans) -> Self {
        if let Some(t) = self.tween().last() {
            t.trans = trans;
        }
        self
    }

    /// Ease of the last added tweener.
    pub fn with_ease(mut self, ease: Ease) -> Self {
        if let Some(t) = self.tween().last() {
            t.ease = ease;
        }
        self
    }

    /// Delay before the last added tweener starts.
    pub fn with_delay(mut self, seconds: f32) -> Self {
        if let Some(t) = self.tween().last() {
            t.delay = seconds.max(0.0);
        }
        self
    }

    /// Start value of the last property tweener (default: the value when it starts).
    pub fn from(mut self, value: impl Into<TweenValue>) -> Self {
        let value = value.into();
        if let Some(Tweener {
            action: Action::Property { from, .. },
            ..
        }) = self.tween().last()
        {
            *from = Some(value);
        }
        self
    }

    /// Treats the last property tweener's target as an offset from its start value.
    pub fn as_relative(mut self) -> Self {
        if let Some(Tweener {
            action: Action::Property { relative, .. },
            ..
        }) = self.tween().last()
        {
            *relative = true;
        }
        self
    }

    /// Calls `method` on `node`'s script when the tween finishes (not for infinite loops).
    pub fn on_finished(mut self, node: NodeId, method: &str) -> Self {
        self.tween().on_finished.push((node, method.to_owned()));
        self
    }
}

impl SceneTree {
    /// Creates a tween bound to `node`: it stops when that node is freed.
    pub fn create_tween(&mut self, node: NodeId) -> TweenBuilder<'_> {
        self.next_tween_id += 1;
        let id = TweenId(self.next_tween_id);
        self.tweens.push(Tween {
            id,
            bound: node,
            steps: Vec::new(),
            step: 0,
            loops: 1,
            loops_done: 0,
            default_trans: Trans::default(),
            default_ease: Ease::default(),
            parallel_default: false,
            next_parallel: false,
            speed_scale: 1.0,
            on_finished: Vec::new(),
        });
        TweenBuilder { tree: self, id }
    }

    /// Continues configuring an existing tween.
    pub fn tween(&mut self, id: TweenId) -> Option<TweenBuilder<'_>> {
        self.tweens
            .iter()
            .any(|t| t.id == id)
            .then_some(TweenBuilder { tree: self, id })
    }

    pub fn is_tween_running(&self, id: TweenId) -> bool {
        self.tweens.iter().any(|t| t.id == id)
    }

    /// Stops a tween immediately, leaving properties where they are.
    pub fn kill_tween(&mut self, id: TweenId) {
        self.tweens.retain(|t| t.id != id);
    }

    /// Stops every tween bound to `node`.
    pub fn kill_tweens_of(&mut self, node: NodeId) {
        self.tweens.retain(|t| t.bound != node);
    }

    /// Whether its properties are those that `node_types_3d` lists.
    fn has_properties_3d(&self, id: NodeId) -> bool {
        self.node(id).is_some_and(|n| n.kind.has_properties_3d())
    }

    /// A property that tweens and animations change. `None` if the node has none
    /// of that name.
    pub(crate) fn animated(&mut self, id: NodeId, property: TweenProperty) -> Option<TweenValue> {
        if let Some(path) = property.path_3d()
            && self.has_properties_3d(id)
        {
            return TweenValue::from_variant(&self.read_3d(id, path).ok()?);
        }
        property.get(self.node_mut(id)?)
    }

    /// Whether a property of a 3D node can become this value.
    fn check_animated_3d(
        &self,
        id: NodeId,
        property: TweenProperty,
        value: TweenValue,
    ) -> Result<(PropertyPath3D, Variant), String> {
        let path = property.path_3d();
        let path = path.ok_or_else(|| format!("no 3D node has a property {property:?}"))?;
        let fits = self.check_3d(id, path, &value.to_variant())?;
        // Files write colors as three numbers too, but between the two there is
        // nothing.
        if fits.as_color().is_some() && !matches!(value, TweenValue::Color(_)) {
            return Err(format!("'{path}' takes a Color, not {value:?}"));
        }
        Ok((path, fits))
    }

    pub(crate) fn set_animated(&mut self, id: NodeId, property: TweenProperty, value: TweenValue) {
        let Some(node) = self.node(id) else { return };
        let is_3d = node.kind.has_properties_3d();
        if !is_3d && !matches!(property, TweenProperty::In3D(_)) {
            if let Some(n) = self.node_mut(id) {
                property.set(n, value);
            }
            return;
        }
        let result = if is_3d {
            let checked = self.check_animated_3d(id, property, value);
            checked.and_then(|(path, value)| self.write_3d(id, path, &value))
        } else {
            self.has_animated(id, property)
        };
        if let Err(e) = result {
            self.warn_not_animated(id, property, &e);
        }
    }

    /// An error if the node has no such property, for those that only 3D nodes
    /// can have.
    pub(crate) fn has_animated(&self, id: NodeId, property: TweenProperty) -> Result<(), String> {
        match (property, self.node(id)) {
            (TweenProperty::In3D(path), Some(n)) => path.of(&n.kind).map(|_| ()),
            _ => Ok(()),
        }
    }

    /// Not again in every frame: once for each type and property.
    pub(crate) fn warn_not_animated(&mut self, id: NodeId, property: TweenProperty, e: &str) {
        let type_name = self.node(id).map_or("", |n| n.kind.class_name());
        if self.not_animated.insert((type_name, property)) {
            log::warn!("animation: '{}': {e}", self.path_of(id));
        }
    }

    pub(crate) fn update_tweens(&mut self, delta: f32) {
        let mut tweens = std::mem::take(&mut self.tweens);
        tweens.retain_mut(|tween| {
            if !self.is_alive(tween.bound) {
                return false;
            }
            !self.advance_tween(tween, delta * tween.speed_scale)
        });
        // Keep tweens created by callbacks during this update.
        tweens.append(&mut self.tweens);
        self.tweens = tweens;
    }

    /// Returns true when the tween has finished.
    fn advance_tween(&mut self, tween: &mut Tween, delta: f32) -> bool {
        let mut remaining = delta;
        // Guards against infinite loops made only of zero-length steps.
        for _ in 0..10_000 {
            if tween.step >= tween.steps.len() {
                tween.loops_done += 1;
                let has_time = tween.steps.iter().flatten().any(|t| t.end() > 0.0);
                if (tween.loops == 0 && has_time) || tween.loops_done < tween.loops {
                    tween.step = 0;
                    for t in tween.steps.iter_mut().flatten() {
                        t.elapsed = 0.0;
                        t.started = false;
                    }
                    if tween.loops == 0 && remaining <= 0.0 {
                        return false;
                    }
                    continue;
                }
                for (node, method) in &tween.on_finished {
                    self.queue_call(*node, method, Vec::new());
                }
                return true;
            }

            let mut step_done = true;
            let mut leftover = f32::INFINITY;
            let step = tween.step;
            for tweener in &mut tween.steps[step] {
                tweener.elapsed += remaining;
                let local = tweener.elapsed - tweener.delay;
                if local < 0.0 {
                    step_done = false;
                    continue;
                }
                self.apply_tweener(tweener, local);
                if local < tweener.duration {
                    step_done = false;
                } else {
                    leftover = leftover.min(local - tweener.duration);
                }
            }
            if !step_done {
                return false;
            }
            remaining = if leftover.is_finite() { leftover } else { 0.0 };
            tween.step += 1;
        }
        false
    }

    fn apply_tweener(&mut self, tweener: &mut Tweener, local: f32) {
        let first = !tweener.started;
        tweener.started = true;
        match &mut tweener.action {
            Action::Interval => {}
            Action::Callback { node, method, args } => {
                if first {
                    let (node, method, args) = (*node, method.clone(), args.clone());
                    self.queue_call(node, &method, args);
                }
            }
            Action::Property {
                node,
                property,
                to,
                from,
                relative,
                start,
            } => {
                if first {
                    *start = from.or_else(|| self.animated(*node, *property));
                }
                let Some(begin) = *start else { return };
                let target = if *relative { begin.add(*to) } else { *to };
                let w = if tweener.duration > 0.0 {
                    ease(tweener.trans, tweener.ease, local / tweener.duration)
                } else {
                    1.0
                };
                let value = if local >= tweener.duration {
                    target
                } else {
                    begin.lerp(target, w)
                };
                self.set_animated(*node, *property, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_TRANS: [Trans; 12] = [
        Trans::Linear,
        Trans::Sine,
        Trans::Quint,
        Trans::Quart,
        Trans::Quad,
        Trans::Expo,
        Trans::Elastic,
        Trans::Cubic,
        Trans::Circ,
        Trans::Bounce,
        Trans::Back,
        Trans::Spring,
    ];

    #[test]
    fn every_curve_starts_at_0_and_ends_at_1() {
        for trans in ALL_TRANS {
            for e in [Ease::In, Ease::Out, Ease::InOut, Ease::OutIn] {
                let (a, b) = (ease(trans, e, 0.0), ease(trans, e, 1.0));
                assert!(a.abs() < 2e-3, "{trans:?}/{e:?} starts at {a}");
                assert!((b - 1.0).abs() < 2e-3, "{trans:?}/{e:?} ends at {b}");
            }
        }
    }

    #[test]
    fn known_values() {
        assert_eq!(ease(Trans::Quad, Ease::In, 0.5), 0.25);
        assert_eq!(ease(Trans::Quad, Ease::Out, 0.5), 0.75);
        assert!((ease(Trans::Sine, Ease::InOut, 0.5) - 0.5).abs() < 1e-6);
        // Back overshoots past 1 when easing out.
        assert!(
            (0..100)
                .map(|i| ease(Trans::Back, Ease::Out, i as f32 / 100.0))
                .any(|v| v > 1.05)
        );
        // Bounce out touches 1 at the end of its first fall (t = 1/2.75), then bounces.
        assert!((ease(Trans::Bounce, Ease::Out, 1.0 / 2.75) - 1.0).abs() < 1e-4);
        assert!(ease(Trans::Bounce, Ease::Out, 1.5 / 2.75) < 0.8);
    }
}

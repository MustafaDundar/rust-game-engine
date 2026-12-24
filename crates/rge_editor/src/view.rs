//! The scene view: which part of the canvas it shows, and moving nodes in it.
//!
//! Together with [`crate::gizmos`] this is all the editor knows about 2D.

use std::collections::HashSet;

use rge::rge_core::{CanvasView, INSTANCE_OVERRIDES, node_type};
use rge::{Affine2, NodeId, NodeKind, Rect2, Vec2};

use crate::document::{Document, FieldChange};
use crate::gizmos::Outline;
use crate::literal::{number, vec2};
use crate::refs::{Instances, type_name};
use crate::scene_panel::shown_name;
use crate::stage::Stage;
use crate::text::{NodeText, NodeUid};

pub const MIN_ZOOM: f32 = 0.05;
pub const MAX_ZOOM: f32 = 32.0;

/// The part of the canvas in the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The size of the picture.
    pub size: Vec2,
    /// Pixels of the window for each of its units.
    pub scale: f32,
    /// The canvas position in the middle.
    pub center: Vec2,
    pub zoom: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            size: Vec2::ONE,
            scale: 1.0,
            center: Vec2::ZERO,
            zoom: 1.0,
        }
    }
}

impl View {
    pub fn canvas_view(&self) -> CanvasView {
        CanvasView {
            size: self.size,
            scale: self.scale,
            center: self.center,
            zoom: self.zoom,
        }
    }

    /// From a position in the picture to one on the canvas.
    pub fn to_canvas(&self, picture: Vec2) -> Vec2 {
        self.center + (picture - self.size * 0.5) / self.zoom
    }

    pub fn to_picture(&self, canvas: Vec2) -> Vec2 {
        (canvas - self.center) * self.zoom + self.size * 0.5
    }

    /// The middle of the pixel at `v`, where thin lines are sharp.
    pub fn snap(&self, v: f32) -> f32 {
        ((v * self.scale).floor() + 0.5) / self.scale
    }

    /// Zooms so that the canvas stays where it is at a point of the picture.
    pub fn zoom_at(&mut self, picture: Vec2, zoom: f32) {
        let at = self.to_canvas(picture);
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.center += at - self.to_canvas(picture);
    }

    pub fn pan(&mut self, by: Vec2) {
        let center = self.center - by / self.zoom;
        if center.is_finite() {
            self.center = center.clamp(Vec2::splat(-1e7), Vec2::splat(1e7));
        }
    }

    /// Shows a rectangle of the canvas with some space around it, but not
    /// larger than `most`.
    pub fn frame(&mut self, area: Rect2, most: f32) {
        if !(area.position.is_finite() && area.size.is_finite()) {
            return;
        }
        let room = (self.size - 48.0).max(self.size * 0.5).max(Vec2::ONE);
        let zoom = (room / area.size.max(Vec2::splat(1e-3))).min_element();
        self.zoom = zoom.min(most).clamp(MIN_ZOOM, MAX_ZOOM);
        self.center = area.center().clamp(Vec2::splat(-1e7), Vec2::splat(1e7));
    }
}

/// Whether a node has a 2D place of its own that can be set.
fn has_position(node: &NodeText, instances: &Instances) -> bool {
    has_field(node, "position", instances)
}

/// Fields for the 2D place of a node, which 3D nodes do not have.
pub(crate) const PLACE_2D: [&str; 4] = ["position", "rotation_degrees", "scale", "anchor"];

/// Whether an instance whose file cannot be read must be a 2D node: the scene
/// gives it a place in 2D.
fn looks_2d(node: &NodeText) -> bool {
    PLACE_2D.iter().any(|f| node.field(f).is_some()) && node.field("properties").is_none()
}

/// Whether a field means something for a node.
pub(crate) fn has_field(node: &NodeText, field: &str, instances: &Instances) -> bool {
    if node.desc().instance.is_none() {
        return match node_type(type_name(node)) {
            Some(info) => info.property(field).is_some(),
            None => node.field(field).is_some(),
        };
    }
    // The file of the instance is only read if that makes a difference.
    match INSTANCE_OVERRIDES.contains(&field) {
        true if field == "visible" => true,
        true => match instances.is_3d(node) {
            Some(false) => field != "properties",
            Some(true) => {
                let info = instances.type_of(node);
                info.is_some_and(|t| node_type(&t).is_some_and(|t| t.property(field).is_some()))
            }
            None if looks_2d(node) => field != "properties",
            None if field == "properties" || PLACE_2D.contains(&field) => {
                node.field(field).is_some()
            }
            None => true,
        },
        false => false,
    }
}

/// The selected nodes without those that are inside of others, the one whose
/// properties are shown first.
pub fn topmost(document: &Document) -> Vec<NodeUid> {
    let scene = document.scene();
    let selected: HashSet<NodeUid> = document.selection().iter().copied().collect();
    // Inside of a selected node.
    let mut inside = HashSet::new();
    let mut stack = vec![(scene.root(), false)];
    while let Some((node, below)) = stack.pop() {
        if below {
            inside.insert(node.uid());
        }
        let below = below || selected.contains(&node.uid());
        stack.extend(node.children().map(|c| (c, below)));
    }
    let selection = document.selection().iter().rev().copied();
    selection.filter(|n| !inside.contains(n)).collect()
}

/// Nodes that are moved together.
pub struct Moving {
    nodes: Vec<Moved>,
}

struct Moved {
    uid: NodeUid,
    id: NodeId,
    /// Its place on the canvas.
    origin: Vec2,
    /// Its `position` before and now.
    start: Vec2,
    now: Vec2,
    /// From directions on the canvas to those of its `position`, and back.
    to_local: Affine2,
    to_canvas: Affine2,
}

/// To what positions are rounded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// The lines of a grid on the canvas.
    Grid(f32),
    /// Multiples of this in the file.
    Round(f32),
    /// Only what can be read well.
    Fine,
}

fn round(v: Vec2, step: f32) -> Vec2 {
    // Dividing by whole numbers gives short ones, such as 0.07.
    match step < 1.0 {
        true => (v * (1.0 / step).round()).round() / (1.0 / step).round(),
        false => (v / step).round() * step,
    }
}

impl Moving {
    /// The selected nodes. An error says why none of them can be moved.
    pub fn new(document: &Document, stage: &mut Stage) -> Result<Self, String> {
        let instances = Instances::new(document.base_dir());
        let mut nodes = Vec::new();
        let mut reason = None;
        for uid in topmost(document) {
            let Some(text) = document.scene().node(uid) else {
                continue;
            };
            if !has_position(text, &instances) {
                let name = instances.type_of(text);
                let name = name.as_deref().unwrap_or(type_name(text));
                reason = reason.or(Some(match instances.is_3d(text) {
                    Some(true) => format!("A {name} is moved with the numbers of its position"),
                    _ => format!("A {name} has no position"),
                }));
                continue;
            }
            if let Some(placer) = stage.placed_by(uid) {
                reason = reason.or(Some(format!("Placed by {placer}")));
                continue;
            }
            let to_canvas = stage.parent_transform(uid);
            let to_local = to_canvas.inverse();
            let Some(id) = stage.node(uid).filter(|_| to_local.is_finite()) else {
                reason = reason.or(Some("It has no place on the canvas".to_owned()));
                continue;
            };
            let Some(live) = stage.tree().node(id) else {
                continue;
            };
            nodes.push(Moved {
                uid,
                id,
                origin: stage.transform(uid).translation,
                start: live.transform.position,
                now: live.transform.position,
                to_local,
                to_canvas,
            });
        }
        match nodes.is_empty() {
            true => Err(reason.unwrap_or("Nothing is selected".to_owned())),
            false => Ok(Self { nodes }),
        }
    }

    /// Moves the live nodes by `by` on the canvas from where they were. The
    /// first one is rounded, the others keep their distance to it.
    pub fn to(&mut self, stage: &mut Stage, by: Vec2, step: Step) {
        let first = &self.nodes[0];
        let by = match step {
            _ if by == Vec2::ZERO => by,
            Step::Grid(grid) => {
                let to = round(first.origin + by, grid) - first.origin;
                // An axis that does not move stays off the grid.
                Vec2::select(by.cmpeq(Vec2::ZERO), Vec2::ZERO, to)
            }
            Step::Round(unit) => {
                let to = round(first.start + first.to_local.transform_vector2(by), unit);
                first.to_canvas.transform_vector2(to - first.start)
            }
            Step::Fine => by,
        };
        for n in &mut self.nodes {
            let to = n.start + n.to_local.transform_vector2(by);
            n.now = if by == Vec2::ZERO {
                n.start
            } else {
                round(to, 0.01)
            };
            if let Some(live) = stage.tree_mut().node_mut(n.id) {
                live.transform.position = n.now;
            }
        }
        stage.refresh();
    }

    /// The new positions, of the nodes that have one.
    pub fn changes(&self) -> Vec<FieldChange> {
        let moved = self.nodes.iter().filter(|n| n.now != n.start);
        moved
            .map(|n| FieldChange::new(n.uid, "position", vec2(n.now)))
            .collect()
    }

    /// The position of the first node.
    pub fn position(&self) -> Vec2 {
        self.nodes[0].now
    }
}

/// How to see a node on the canvas. `None` if it has no place there.
pub fn outline(stage: &mut Stage, node: NodeUid) -> Option<Outline> {
    if let Some(corners) = stage.outline(node) {
        return Some(Outline::Corners(corners));
    }
    let id = stage.node(node)?;
    let at = stage.tree().global_transform(id).translation;
    let placed = stage.tree().node(id)?.kind.is_2d();
    (placed && at.is_finite()).then_some(Outline::Marker(at))
}

/// The rectangle around nodes on the canvas.
pub fn area(stage: &mut Stage, nodes: impl IntoIterator<Item = NodeUid>) -> Option<Rect2> {
    let mut points = Vec::new();
    for node in nodes {
        match outline(stage, node) {
            Some(Outline::Corners(c)) => points.extend(c),
            Some(Outline::Marker(at)) => points.push(at),
            None => {}
        }
    }
    let first = *points.first()?;
    let grow = |(lo, hi): (Vec2, Vec2), p: &Vec2| (lo.min(*p), hi.max(*p));
    let (lo, hi) = points.iter().fold((first, first), grow);
    Some(Rect2::new(lo, hi - lo))
}

/// The changes that keep nodes where they are on the canvas when they become
/// children of `parent`, and what to say about nodes that move all the same.
pub fn keep_place(
    document: &Document,
    stage: &mut Stage,
    nodes: &[NodeUid],
    parent: NodeUid,
) -> (Vec<FieldChange>, Option<String>) {
    let instances = Instances::new(document.base_dir());
    let mut changes = Vec::new();
    let mut note = None;
    let is_container = |stage: &Stage, uid: NodeUid| {
        let kind = stage.node(uid).and_then(|id| stage.tree().node(id));
        kind.is_some_and(|n| matches!(n.kind, NodeKind::Container(_)))
    };
    let to = stage.transform(parent);
    for &uid in nodes {
        let scene = document.scene();
        let same = scene.parent(uid).is_none_or(|(p, _)| p.uid() == parent);
        let Some(node) = scene.node(uid).filter(|_| !same) else {
            continue;
        };
        if instances.is_3d(node) == Some(true) {
            let name = shown_name(node);
            note = Some(format!("{name} keeps its numbers: it is in 3D"));
            continue;
        }
        if is_container(stage, parent) {
            continue;
        }
        if !has_position(node, &instances) {
            // Whether its place is one in 2D is not known.
            if node.desc().instance.is_some() && instances.is_3d(node).is_none() {
                let name = shown_name(node);
                note = Some(format!(
                    "{name} keeps its numbers: its scene cannot be read"
                ));
            }
            continue;
        }
        let name = node.desc().name.clone();
        if node.desc().anchor.is_some() {
            note = Some(format!("{name} keeps its numbers: it has an anchor"));
            continue;
        }
        let local = to.inverse() * stage.transform(uid);
        let (scale, angle, position) = local.to_scale_angle_translation();
        let again = Affine2::from_scale_angle_translation(scale, angle, position);
        // A turned node in a parent scaled in one direction would be sheared.
        let size = 1.0 + local.matrix2.to_cols_array().iter().sum::<f32>().abs();
        if !local.is_finite() || !again.abs_diff_eq(local, size * 1e-3) {
            note = Some(format!(
                "{name} keeps its numbers: its place cannot be written there"
            ));
            continue;
        }
        let Some(live) = stage.node(uid).and_then(|id| stage.tree().node(id)) else {
            continue;
        };
        let old = live.transform;
        let mut set = |field: &str, changed: bool, value: String| {
            if changed {
                changes.push(FieldChange::new(uid, field, value));
            }
        };
        let near = |a: Vec2, b: Vec2, by: f32| (a - b).abs().max_element() <= by;
        set(
            "position",
            !near(position, old.position, 1e-3),
            vec2(round(position, 0.01)),
        );
        let turned = (angle - old.rotation).sin_cos();
        set(
            "rotation_degrees",
            turned.0.abs() > 1e-4 || turned.1 < 0.0,
            number(round(Vec2::splat(angle.to_degrees()), 0.01).x),
        );
        set(
            "scale",
            !near(scale, old.scale, 1e-4),
            vec2(round(scale, 0.0001)),
        );
    }
    (changes, note)
}

/// The rectangle between two points.
pub fn between(a: Vec2, b: Vec2) -> Rect2 {
    Rect2::new(a.min(b), (a - b).abs())
}

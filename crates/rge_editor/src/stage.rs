//! The edited scene as nodes that are only looked at.
//!
//! They live in a [`SceneTree`] of their own that never takes a step: no
//! script, timer, animation, sound, physics or input of the scene does
//! anything, and its cameras, lights and themes end at the picture.

use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rge::rge_core::scene_file::NodeDesc;
use rge::rge_core::{CanvasView, SceneError};
use rge::{Affine2, NodeId, NodeKind, PackedScene, Rect2, SceneTree, Shape2D, TextureId, Vec2};

use crate::text::{NodeText, NodeUid, SceneText};

/// After so many rebuilds the tree is replaced, with everything that it keeps.
const MAX_REBUILDS: u32 = 200;
/// What is not larger than this on the canvas gets a marker, such as the
/// single pixel of a sprite whose picture is missing.
const SPECK: f32 = 4.0;

/// What it took to show a changed scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sync {
    /// Nothing changed.
    Same,
    /// Some nodes were moved, turned, scaled, hidden or shown.
    Patch,
    /// All nodes were made again.
    Rebuild,
    /// The files were read again as well.
    Fresh,
}

/// Shows a scene without running it.
pub struct Stage {
    tree: SceneTree,
    /// The size of the game's window, which anchored nodes depend on.
    window: Vec2,
    /// What is shown, and the folder of its paths.
    shown: Option<(SceneText, PathBuf)>,
    root: Option<NodeId>,
    nodes: HashMap<NodeUid, NodeId>,
    /// The node of the file for each live one. Nodes inside an instance belong
    /// to the instance.
    owners: HashMap<NodeId, NodeUid>,
    problems: Vec<(NodeUid, String)>,
    error: Option<String>,
    rebuilds: u32,
    stale: bool,
    /// Draw the scene with its lights and tints.
    pub lights: bool,
    /// Draw the shapes of bodies and areas.
    pub shapes: bool,
}

impl Stage {
    /// `window` is the size of the game's window.
    pub fn new(window: Vec2) -> Self {
        Self {
            tree: new_tree(window),
            window,
            shown: None,
            root: None,
            nodes: HashMap::new(),
            owners: HashMap::new(),
            problems: Vec::new(),
            error: None,
            rebuilds: 0,
            stale: false,
            lights: true,
            shapes: false,
        }
    }

    /// Another size of the game's window.
    pub fn set_window(&mut self, window: Vec2) {
        if self.window != window {
            self.window = window;
            self.tree.set_viewport_size(window);
            self.refresh();
        }
    }

    /// Reads all files again in the next [`Self::sync`]: one of them changed.
    pub fn files_changed(&mut self) {
        self.stale = true;
    }

    /// Shows a scene whose paths start in `folder`.
    pub fn sync(&mut self, scene: &SceneText, folder: &Path) -> Sync {
        let mut how = Sync::Fresh;
        if let Some((old, old_folder)) = &self.shown
            && !self.stale
            && old_folder == folder
            && old.root().uid() == scene.root().uid()
        {
            how = compare(old.root(), scene.root());
        }
        if how == Sync::Same {
            return how;
        }
        // What went wrong before may go well with the changed scene, but not
        // with nodes that are not there.
        if self.root.is_none() {
            how = Sync::Fresh;
        }
        // A 3D node does not take a 2D place: building says so.
        let wrong = |n: &Rc<NodeText>| {
            let live = self.node(n.uid()).and_then(|id| self.tree.node(id));
            let d = n.desc();
            live.is_some_and(|n| n.kind.has_properties_3d())
                && (d.position.is_some() || d.rotation_degrees.is_some() || d.scale.is_some())
        };
        if how == Sync::Patch && scene.nodes().any(wrong) {
            how = Sync::Rebuild;
        }
        if how == Sync::Rebuild && self.rebuilds >= MAX_REBUILDS {
            how = Sync::Fresh;
        }
        self.stale = false;
        self.error = None;
        self.shown = Some((scene.clone(), folder.to_path_buf()));
        self.guard(|stage| match how {
            Sync::Patch => stage.patch(scene),
            _ => stage.build(scene, folder, how == Sync::Fresh),
        });
        how
    }

    /// Runs something that a scene may make panic. Then there is nothing to see
    /// until the scene changes.
    fn guard<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        match catch_unwind(AssertUnwindSafe(|| f(self))) {
            Ok(result) => Some(result),
            Err(panic) => {
                let text = panic.downcast_ref::<String>().map(String::as_str);
                let text = text.or_else(|| panic.downcast_ref::<&str>().copied());
                self.error = Some(text.unwrap_or("the engine failed").to_owned());
                self.clear();
                None
            }
        }
    }

    /// Starts again with an empty tree.
    fn clear(&mut self) {
        self.tree = new_tree(self.window);
        self.root = None;
        self.nodes.clear();
        self.owners.clear();
        self.problems.clear();
        self.rebuilds = 0;
    }

    fn build(&mut self, scene: &SceneText, folder: &Path, fresh: bool) {
        if fresh {
            self.clear();
        } else if let Some(old) = self.root.take() {
            self.tree.queue_free(old);
            self.tree.refresh();
        }
        self.rebuilds += 1;
        let packed = PackedScene {
            root: without_life(scene.desc()),
            base_dir: folder.to_path_buf(),
        };
        let (node, problems) = packed.instantiate_lenient(&mut self.tree);
        self.problems = problems
            .into_iter()
            // Nobody registers scripts here.
            .filter(|p| !matches!(p.error, SceneError::UnknownScript { .. }))
            .filter_map(|p| Some((scene.at(&p.path)?.uid(), p.error.to_string())))
            .collect();
        let root = self.tree.add_child(self.tree.root(), node);
        self.root = Some(root);
        self.nodes.clear();
        self.owners.clear();
        self.map(scene.root(), root);
        self.tree.refresh();
        // What an edit left behind would stay with the tree.
        self.tree.remove_unused_resources_3d();
    }

    /// Finds the live nodes of a node and its children.
    fn map(&mut self, node: &NodeText, id: NodeId) {
        self.nodes.insert(node.uid(), id);
        self.owners.insert(id, node.uid());
        let children = match self.tree.node(id) {
            Some(n) => n.children().to_vec(),
            None => return,
        };
        // What an instance brings comes first.
        let (inside, own) = children.split_at(children.len() - node.child_count());
        for (child, &id) in node.children().zip(own) {
            self.map(child, id);
        }
        let mut inside = inside.to_vec();
        while let Some(id) = inside.pop() {
            self.owners.insert(id, node.uid());
            if let Some(n) = self.tree.node(id) {
                inside.extend(n.children());
            }
        }
    }

    /// Moves live nodes to where the scene has them.
    fn patch(&mut self, scene: &SceneText) {
        for node in scene.nodes() {
            let desc = node.desc();
            let Some(live) = self
                .nodes
                .get(&node.uid())
                .and_then(|&id| self.tree.node_mut(id))
            else {
                continue;
            };
            if let Some((x, y)) = desc.position {
                live.transform.position = Vec2::new(x, y);
            }
            if let Some(degrees) = desc.rotation_degrees {
                live.transform.rotation = degrees.to_radians();
            }
            if let Some((x, y)) = desc.scale {
                live.transform.scale = Vec2::new(x, y);
            }
            if let Some(z) = desc.z_index {
                live.z_index = z;
            }
            if let Some(visible) = desc.visible {
                live.visible = visible;
            }
        }
        self.tree.refresh();
    }

    /// Lays the scene out again, after nodes of [`Self::tree_mut`] were moved.
    pub fn refresh(&mut self) {
        self.guard(|stage| stage.tree.refresh());
    }

    /// Draws the scene into a texture of `to`. `false` if there is nothing to
    /// draw.
    pub fn draw(&mut self, to: &mut SceneTree, texture: TextureId, view: CanvasView) -> bool {
        self.tree.debug.unshaded = !self.lights;
        self.tree.debug.show_collision = self.shapes;
        self.root.is_some()
            && self
                .guard(|stage| to.draw_scene(texture, &mut stage.tree, view))
                .is_some()
    }

    /// Why the scene cannot be shown at all.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// What is wrong with single nodes, such as missing files.
    pub fn problems(&self) -> &[(NodeUid, String)] {
        &self.problems
    }

    pub fn tree(&self) -> &SceneTree {
        &self.tree
    }

    /// The live nodes, to move them while they are dragged. Never let them take
    /// a step.
    pub fn tree_mut(&mut self) -> &mut SceneTree {
        &mut self.tree
    }

    /// The live node of a node of the file.
    pub fn node(&self, uid: NodeUid) -> Option<NodeId> {
        self.nodes.get(&uid).copied()
    }

    /// Puts live nodes that were moved back to where the file has them.
    pub fn reset(&mut self) {
        if let Some((scene, folder)) = self.shown.clone()
            && self.root.is_some()
        {
            // Not a patch: a node may have no position in the file.
            self.guard(|stage| stage.build(&scene, &folder, false));
        }
    }
}

fn new_tree(window: Vec2) -> SceneTree {
    let mut tree = SceneTree::new();
    tree.debug.hotkeys = false;
    tree.disable_3d = true;
    tree.set_viewport_size(window);
    tree
}

/// Leaves out what has no meaning here and would only fill the log.
fn without_life(mut desc: NodeDesc) -> NodeDesc {
    desc.script = None;
    desc.connections.clear();
    desc.children = desc.children.into_iter().map(without_life).collect();
    desc
}

/// How to come from one scene to another.
fn compare(old: &Rc<NodeText>, new: &Rc<NodeText>) -> Sync {
    if Rc::ptr_eq(old, new) {
        return Sync::Same;
    }
    let (a, b) = (old.desc(), new.desc());
    let mut how = Sync::Same;
    // Descriptions are shared until they change.
    if !std::ptr::eq(a, b) && a != b {
        how = Sync::Rebuild;
        // A field that is no longer set differs here: what its default is, the
        // instance decides.
        let unpatched = NodeDesc {
            position: b.position.and(a.position),
            rotation_degrees: b.rotation_degrees.and(a.rotation_degrees),
            scale: b.scale.and(a.scale),
            z_index: b.z_index.and(a.z_index),
            visible: b.visible.and(a.visible),
            ..b.clone()
        };
        if unpatched == *a {
            how = Sync::Patch;
        }
        // Normal maps and shaders stay with the tree.
        let shader = |d: &NodeDesc| d.material.as_ref().and_then(|m| m.shader.clone());
        if a.normal_map != b.normal_map || shader(a) != shader(b) {
            return Sync::Fresh;
        }
    }
    let same_children = old.child_count() == new.child_count()
        && old
            .children()
            .zip(new.children())
            .all(|(a, b)| a.uid() == b.uid());
    if !same_children {
        // A normal map may have come or gone with a node.
        let normal_maps = |n: &Rc<NodeText>| {
            let mut found = Vec::new();
            each(n, &mut |d| found.extend(d.normal_map.clone()));
            found.sort();
            found
        };
        return match normal_maps(old) == normal_maps(new) {
            true => Sync::Rebuild,
            false => Sync::Fresh,
        };
    }
    for (a, b) in old.children().zip(new.children()) {
        how = match (how, compare(a, b)) {
            (_, Sync::Fresh) => return Sync::Fresh,
            (Sync::Rebuild, _) | (_, Sync::Rebuild) => Sync::Rebuild,
            (Sync::Patch, _) | (_, Sync::Patch) => Sync::Patch,
            _ => Sync::Same,
        };
    }
    how
}

fn each(node: &NodeText, f: &mut impl FnMut(&NodeDesc)) {
    f(node.desc());
    node.children().for_each(|c| each(c, f));
}

// ---------------------------------------------------------------------------
// Where things are
// ---------------------------------------------------------------------------

/// How a node is found at a point.
enum Extent {
    /// In its rectangle.
    Rect(Rect2),
    Circle(f32),
    /// In one of these outlines.
    Outlines(Vec<Vec<Vec2>>),
    /// Near a line of this width.
    Line(Vec<Vec2>, f32),
    Tiles,
    /// Near its origin.
    Marker,
    Nothing,
}

impl Stage {
    /// The transform that the position of a node's children is in: that of the
    /// canvas for nodes below a plain `Node`.
    pub fn transform(&self, uid: NodeUid) -> Affine2 {
        self.node(uid)
            .map_or(Affine2::IDENTITY, |id| self.tree.global_transform(id))
    }

    /// The transform that a node's own position is in.
    pub fn parent_transform(&self, uid: NodeUid) -> Affine2 {
        let id = self.node(uid).and_then(|id| self.tree.node(id)?.parent());
        id.map_or(Affine2::IDENTITY, |p| self.tree.global_transform(p))
    }

    /// The type of what decides where a node is, if its own position does not: a
    /// container or `PathFollow2D`.
    pub fn placed_by(&mut self, uid: NodeUid) -> Option<&'static str> {
        let id = self.node(uid)?;
        let node = self.tree.node(id)?;
        let parent = self.tree.node(node.parent()?)?;
        let placer = match (&node.kind, &parent.kind) {
            (kind @ NodeKind::PathFollow2D(_), NodeKind::Path2D(_)) => kind,
            (_, kind @ NodeKind::Container(_)) => kind,
            _ => return None,
        }
        .class_name();
        // Containers place controls that are shown. See if this is one.
        let old = node.transform;
        let moved = old.position + Vec2::ONE;
        self.tree.node_mut(id)?.transform.position = moved;
        self.refresh();
        let stayed = self.tree.node(id)?.transform.position == moved;
        self.tree.node_mut(id)?.transform = old;
        self.refresh();
        (!stayed).then_some(placer)
    }

    /// The corners of the rectangle around a node or a whole instance, in order.
    /// `None` for a node without a size, or with next to none.
    pub fn outline(&mut self, uid: NodeUid) -> Option<[Vec2; 4]> {
        let id = self.node(uid)?;
        let to_local = self.tree.global_transform(id).inverse();
        let mut points = Vec::new();
        for part in self.parts(uid) {
            let Some(rect) = self.tree.item_rect(part) else {
                continue;
            };
            let to_node = match part == id {
                true => Affine2::IDENTITY,
                false => to_local * self.tree.global_transform(part),
            };
            points.extend(corners(rect).map(|p| to_node.transform_point2(p)));
        }
        points.retain(|p| p.is_finite());
        let first = *points.first()?;
        let (lo, hi) = points
            .iter()
            .fold((first, first), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let to_canvas = self.tree.global_transform(id);
        let rect = Rect2::new(lo, hi - lo);
        (!is_speck(rect.size, to_canvas))
            .then(|| corners(rect).map(|p| to_canvas.transform_point2(p)))
    }

    /// The live nodes of a node: more than one for an instance.
    fn parts(&self, uid: NodeUid) -> Vec<NodeId> {
        let mut found: Vec<NodeId> = self.node(uid).into_iter().collect();
        let mut next = 0;
        while let Some(node) = found.get(next).and_then(|&id| self.tree.node(id)) {
            let own = |id: &&NodeId| self.owners.get(id) == Some(&uid);
            found.extend(node.children().iter().filter(own));
            next += 1;
        }
        found
    }

    /// Whether a node has no size and is shown by a marker at its origin.
    pub fn has_marker(&mut self, uid: NodeUid) -> bool {
        self.node(uid).is_some_and(|id| {
            matches!(self.extent(id), Extent::Marker) && self.outline(uid).is_none()
        })
    }

    /// The nodes at a point of the canvas, the topmost first. What is drawn or
    /// has a marker comes before shapes that are not seen, such as those of
    /// bodies. `reach` is how near is near enough for markers and thin lines.
    pub fn pick(&mut self, at: Vec2, reach: f32) -> Vec<NodeUid> {
        let mut found: Vec<((bool, i32, i32, usize), NodeUid)> = Vec::new();
        for (order, (id, layer, z)) in self.visible_nodes().into_iter().enumerate() {
            let Some(&uid) = self.owners.get(&id) else {
                continue;
            };
            let to_canvas = self.tree.global_transform(id);
            let extent = self.extent(id);
            if self.hits(id, &extent, to_canvas, at, reach) {
                let seen = matches!(extent, Extent::Marker)
                    || self.tree.node(id).is_some_and(|n| draws(&n.kind));
                found.push(((seen, layer, z, order), uid));
            }
        }
        found.sort_by_key(|(key, _)| std::cmp::Reverse(*key));
        let mut listed = HashSet::new();
        found.retain(|(_, uid)| listed.insert(*uid));
        found.into_iter().map(|(_, uid)| uid).collect()
    }

    /// The nodes that lie completely in a rectangle of the canvas, or have their
    /// marker there, in the order of the scene.
    pub fn pick_in(&mut self, area: Rect2) -> Vec<NodeUid> {
        let mut found = Vec::new();
        let mut listed = HashSet::new();
        let end = area.position + area.size;
        let is_in = |p: &Vec2| p.cmpge(area.position).all() && p.cmple(end).all();
        for (id, ..) in self.visible_nodes() {
            let Some(&uid) = self.owners.get(&id) else {
                continue;
            };
            if !listed.insert(uid) {
                continue;
            }
            let inside = match self.outline(uid) {
                Some(corners) => corners.iter().all(is_in),
                None if self.has_marker(uid) => is_in(&self.tree.global_transform(id).translation),
                None => false,
            };
            if inside {
                found.push(uid);
            }
        }
        found
    }

    /// Every visible node with its canvas layer and z index, as they are drawn.
    fn visible_nodes(&self) -> Vec<(NodeId, i32, i32)> {
        let mut out = Vec::new();
        let mut stack: Vec<_> = self.root.iter().map(|&id| (id, 0, 0)).collect();
        while let Some((id, layer, z)) = stack.pop() {
            let Some(n) = self.tree.node(id).filter(|n| n.visible) else {
                continue;
            };
            let (layer, z) = match n.kind {
                NodeKind::CanvasLayer { layer, .. } => (layer, 0),
                _ => (layer, i32::saturating_add(z, n.z_index)),
            };
            out.push((id, layer, z));
            stack.extend(n.children().iter().rev().map(|&c| (c, layer, z)));
        }
        out
    }

    fn extent(&mut self, id: NodeId) -> Extent {
        let to_canvas = self.tree.global_transform(id);
        let Some(node) = self.tree.node_mut(id) else {
            return Extent::Nothing;
        };
        let shape = |s: &Shape2D| match s {
            _ if s.is_empty() => Extent::Marker,
            Shape2D::Circle { radius } => Extent::Circle(*radius),
            Shape2D::Convex(c) => Extent::Outlines(vec![c.points().to_vec()]),
            Shape2D::Rect { size } => Extent::Rect(Rect2::new(*size * -0.5, *size)),
        };
        match &mut node.kind {
            // Its place is not one on the canvas.
            kind if kind.is_3d() => Extent::Nothing,
            NodeKind::Node
            | NodeKind::WorldEnvironment(_)
            | NodeKind::Timer { .. }
            | NodeKind::AudioStreamPlayer { spatial: None, .. }
            | NodeKind::AnimationPlayer(_)
            | NodeKind::AnimationTree(_)
            | NodeKind::NavigationAgent2D(_)
            | NodeKind::CanvasLayer { .. }
            | NodeKind::CanvasModulate { .. } => Extent::Nothing,
            NodeKind::Circle2D { radius, .. } => Extent::Circle(*radius),
            NodeKind::TouchJoystick(j) => Extent::Circle(j.radius),
            NodeKind::Area2D { shape: s, .. } | NodeKind::StaticBody2D { shape: s, .. } => shape(s),
            NodeKind::CharacterBody2D(b) => shape(&b.shape),
            NodeKind::RigidBody2D(b) => shape(&b.shape),
            NodeKind::Polygon2D(p) => {
                let points = p.polygon.iter().map(|v| *v + p.offset);
                Extent::Outlines(vec![points.collect()])
            }
            NodeKind::CollisionPolygon2D(c) => Extent::Outlines(vec![c.polygon().to_vec()]),
            NodeKind::NavigationRegion2D(r) => {
                Extent::Outlines(r.navigation_polygon.outlines().to_vec())
            }
            NodeKind::NavigationObstacle2D(o) if o.vertices.is_empty() && o.radius > 0.0 => {
                Extent::Circle(o.radius)
            }
            NodeKind::NavigationObstacle2D(o) => Extent::Outlines(vec![o.vertices.clone()]),
            NodeKind::LightOccluder2D(o) if o.closed => Extent::Outlines(vec![o.polygon.clone()]),
            NodeKind::LightOccluder2D(o) => Extent::Line(o.polygon.clone(), 0.0),
            NodeKind::Line2D(l) => {
                let mut points = l.points.clone();
                if l.closed {
                    points.extend(l.points.first());
                }
                Extent::Line(points, l.width)
            }
            NodeKind::Path2D(c) => Extent::Line(c.baked_points().to_vec(), 0.0),
            NodeKind::RayCast2D(r) => Extent::Line(vec![Vec2::ZERO, r.target_position], 0.0),
            NodeKind::TileMapLayer(t) if t.cell_count() > 0 => Extent::Tiles,
            _ => match self.tree.item_rect(id) {
                Some(rect) if rect.size.min_element() > 0.0 && !is_speck(rect.size, to_canvas) => {
                    Extent::Rect(rect)
                }
                _ => Extent::Marker,
            },
        }
    }

    fn hits(&self, id: NodeId, extent: &Extent, m: Affine2, at: Vec2, reach: f32) -> bool {
        let near = |p: Vec2, reach: f32| m.transform_point2(p).distance(at) <= reach;
        let local = m.inverse().transform_point2(at);
        // Scaled to nothing: only its place is left.
        if !local.is_finite() {
            return !matches!(extent, Extent::Nothing) && near(Vec2::ZERO, reach);
        }
        match extent {
            Extent::Nothing => false,
            Extent::Marker => near(Vec2::ZERO, reach),
            Extent::Rect(r) => {
                // Thin ones are not easy to meet.
                let thin = lengths(r.size, m).min_element() < reach;
                let nearest = local.clamp(r.position, r.end());
                r.has_point(local) || (thin && near(nearest, reach))
            }
            Extent::Circle(radius) => local.length() <= *radius,
            Extent::Outlines(outlines) => {
                // A hole is an outline in another.
                let around = outlines.iter().filter(|o| has_point(o, local)).count();
                match outlines.iter().all(|o| o.len() < 3) {
                    true => near(Vec2::ZERO, reach),
                    false => around % 2 == 1,
                }
            }
            Extent::Line(points, width) => {
                let on_line = points.windows(2).any(|p| {
                    let nearest = nearest(p[0], p[1], local);
                    nearest.distance(local) <= width * 0.5 || near(nearest, reach)
                });
                on_line || (points.len() < 2 && near(Vec2::ZERO, reach))
            }
            Extent::Tiles => self
                .tree
                .tilemap(id)
                .is_some_and(|t| t.get_cell(t.local_to_map(local)).is_some()),
        }
    }
}

/// Whether a node with a size draws something there.
fn draws(kind: &NodeKind) -> bool {
    !matches!(
        kind,
        NodeKind::Area2D { .. }
            | NodeKind::StaticBody2D { .. }
            | NodeKind::CharacterBody2D(_)
            | NodeKind::RigidBody2D(_)
            | NodeKind::CollisionPolygon2D(_)
            | NodeKind::NavigationRegion2D(_)
            | NodeKind::NavigationObstacle2D(_)
            | NodeKind::LightOccluder2D(_)
            | NodeKind::RayCast2D(_)
            | NodeKind::Path2D(_)
    )
}

/// Width and height on the canvas.
fn lengths(size: Vec2, m: Affine2) -> Vec2 {
    let across = m.transform_vector2(Vec2::new(size.x, 0.0));
    let down = m.transform_vector2(Vec2::new(0.0, size.y));
    Vec2::new(across.length(), down.length())
}

fn is_speck(size: Vec2, m: Affine2) -> bool {
    lengths(size, m).max_element() <= SPECK
}

fn corners(r: Rect2) -> [Vec2; 4] {
    let (a, b) = (r.position, r.position + r.size);
    [a, Vec2::new(b.x, a.y), b, Vec2::new(a.x, b.y)]
}

/// Whether a point is in a polygon.
fn has_point(polygon: &[Vec2], p: Vec2) -> bool {
    let mut inside = false;
    for (i, a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

/// The point of a line from `a` to `b` that is nearest to `p`.
fn nearest(a: Vec2, b: Vec2, p: Vec2) -> Vec2 {
    let along = b - a;
    let t = (p - a).dot(along) / along.length_squared();
    match t.is_finite() {
        true => a + along * t.clamp(0.0, 1.0),
        false => a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_ends_at_the_stage() {
        let scene = SceneText::parse("(name: \"A\")").expect("a scene");
        let folder = Path::new("");
        let mut stage = Stage::new(Vec2::splat(100.0));
        stage.sync(&scene, folder);
        stage.guard(|_| panic!("too {}", "much"));
        assert_eq!(stage.error(), Some("too much"));
        let mut to = SceneTree::new();
        let texture = to.textures.create_rgba(1, 1, vec![0; 4], true);
        let view = CanvasView {
            size: Vec2::splat(10.0),
            scale: 1.0,
            center: Vec2::ZERO,
            zoom: 1.0,
        };
        // The same scene is not tried again, another one is.
        assert_eq!(stage.sync(&scene, folder), Sync::Same);
        assert!(stage.error().is_some());
        assert!(!stage.draw(&mut to, texture, view));
        assert!(stage.pick(Vec2::ZERO, 5.0).is_empty());
        stage.refresh();
        stage.reset();
        let mut other = scene.clone();
        let uid = other.root().uid();
        other.set_field(uid, "z_index", Some("1")).expect("works");
        assert_eq!(stage.sync(&other, folder), Sync::Fresh);
        assert_eq!(stage.error(), None);
        assert!(stage.draw(&mut to, texture, view));
        assert_eq!(stage.pick(Vec2::ZERO, 5.0), [uid]);
    }
}

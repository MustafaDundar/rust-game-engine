use std::collections::{HashMap, HashSet, VecDeque};

use glam::{Affine2, Vec2};

use crate::physics::WorldShape;
use crate::script::downcast_mut;
use crate::{
    Color, Ctx, DrawItem, DrawList, DrawShape, Input, Node, NodeData, NodeKind, Script, Textures,
    Transform2D, Variant,
};

/// Handle to a node. Stays safe to use after the node is freed: lookups just return `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId {
    index: u32,
    generation: u32,
}

struct Slot {
    generation: u32,
    node: Option<NodeData>,
    script: Option<Box<dyn Script>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Connection {
    target: NodeId,
    method: String,
}

struct PendingCall {
    target: NodeId,
    method: String,
    args: Vec<Variant>,
}

/// Safety valve against signal handlers that endlessly re-emit.
const MAX_SIGNALS_PER_FLUSH: usize = 100_000;

/// Owns all nodes and runs the game loop callbacks, like Godot's `SceneTree`.
///
/// Signals are *deferred*: `emit_signal` queues the call, and handlers run
/// right after the current batch of callbacks. Freed nodes are removed at the
/// end of the current step.
pub struct SceneTree {
    slots: Vec<Slot>,
    free_slots: Vec<u32>,
    root: NodeId,
    connections: HashMap<(NodeId, String), Vec<Connection>>,
    signal_queue: VecDeque<PendingCall>,
    ready_queue: Vec<NodeId>,
    free_queue: Vec<NodeId>,
    overlaps: HashSet<(NodeId, NodeId)>,
    pub input: Input,
    pub textures: Textures,
    /// Background color of the window.
    pub clear_color: Color,
    viewport_size: Vec2,
    time: f64,
    quit_requested: bool,
    window_title: Option<String>,
}

impl Default for SceneTree {
    fn default() -> Self {
        Self::new()
    }
}

impl SceneTree {
    pub fn new() -> Self {
        let root_data = NodeData {
            name: "root".into(),
            kind: NodeKind::Node,
            transform: Transform2D::IDENTITY,
            visible: true,
            z_index: 0,
            groups: Vec::new(),
            processing: true,
            parent: None,
            children: Vec::new(),
            global: Affine2::IDENTITY,
            is_ready: true,
            queued_for_free: false,
        };
        Self {
            slots: vec![Slot {
                generation: 0,
                node: Some(root_data),
                script: None,
            }],
            free_slots: Vec::new(),
            root: NodeId {
                index: 0,
                generation: 0,
            },
            connections: HashMap::new(),
            signal_queue: VecDeque::new(),
            ready_queue: Vec::new(),
            free_queue: Vec::new(),
            overlaps: HashSet::new(),
            input: Input::default(),
            textures: Textures::default(),
            clear_color: Color::hex(0x1e1e24),
            viewport_size: Vec2::new(1280.0, 720.0),
            time: 0.0,
            quit_requested: false,
            window_title: None,
        }
    }

    // ------------------------------------------------------------------
    // Node access
    // ------------------------------------------------------------------

    pub fn root(&self) -> NodeId {
        self.root
    }

    fn slot(&self, id: NodeId) -> Option<&Slot> {
        self.slots
            .get(id.index as usize)
            .filter(|s| s.generation == id.generation && s.node.is_some())
    }

    fn slot_mut(&mut self, id: NodeId) -> Option<&mut Slot> {
        self.slots
            .get_mut(id.index as usize)
            .filter(|s| s.generation == id.generation && s.node.is_some())
    }

    pub fn is_alive(&self, id: NodeId) -> bool {
        self.slot(id).is_some()
    }

    pub fn node(&self, id: NodeId) -> Option<&NodeData> {
        self.slot(id).and_then(|s| s.node.as_ref())
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut NodeData> {
        self.slot_mut(id).and_then(|s| s.node.as_mut())
    }

    /// Number of nodes in the tree, including the root.
    pub fn node_count(&self) -> usize {
        self.slots.iter().filter(|s| s.node.is_some()).count()
    }

    /// Borrows a node's script as its concrete type.
    pub fn script_mut<T: Script>(&mut self, id: NodeId) -> Option<&mut T> {
        let script = self.slot_mut(id)?.script.as_deref_mut()?;
        downcast_mut::<T>(script)
    }

    /// Attaches (or replaces) a script. `ready` is not called again.
    pub fn set_script(&mut self, id: NodeId, script: impl Script) {
        if let Some(slot) = self.slot_mut(id) {
            slot.script = Some(Box::new(script));
        }
    }

    // ------------------------------------------------------------------
    // Building the tree
    // ------------------------------------------------------------------

    /// Instantiates `node` (and its children) under `parent`.
    ///
    /// `ready` callbacks run children-first at the next step, or immediately
    /// with [`SceneTree::flush_ready`].
    ///
    /// # Panics
    /// Panics if `parent` is not alive.
    pub fn add_child(&mut self, parent: NodeId, node: Node) -> NodeId {
        assert!(self.is_alive(parent), "add_child: parent node is not alive");
        let id = self.instantiate(parent, node);
        self.refresh_globals(id);
        id
    }

    fn instantiate(&mut self, parent: NodeId, spec: Node) -> NodeId {
        let Node {
            name,
            kind,
            transform,
            visible,
            z_index,
            groups,
            script,
            children,
            connections,
        } = spec;
        let name = self.unique_child_name(parent, name);
        let data = NodeData {
            name,
            kind,
            transform,
            visible,
            z_index,
            groups,
            processing: true,
            parent: Some(parent),
            children: Vec::new(),
            global: Affine2::IDENTITY,
            is_ready: false,
            queued_for_free: false,
        };
        let id = self.alloc(data, script);
        self.node_mut(parent)
            .expect("parent checked alive")
            .children
            .push(id);
        for child in children {
            self.instantiate(id, child);
        }
        for (path, signal, method) in connections {
            match self.get_node_from(id, &path) {
                Some(source) => self.connect(source, &signal, id, &method),
                None => log::warn!(
                    "with_connection: no node at '{path}' from '{}'",
                    self.path_of(id)
                ),
            }
        }
        // Children were pushed first, so `ready` runs bottom-up like in Godot.
        self.ready_queue.push(id);
        id
    }

    fn alloc(&mut self, data: NodeData, script: Option<Box<dyn Script>>) -> NodeId {
        if let Some(index) = self.free_slots.pop() {
            let slot = &mut self.slots[index as usize];
            slot.node = Some(data);
            slot.script = script;
            NodeId {
                index,
                generation: slot.generation,
            }
        } else {
            self.slots.push(Slot {
                generation: 0,
                node: Some(data),
                script,
            });
            NodeId {
                index: (self.slots.len() - 1) as u32,
                generation: 0,
            }
        }
    }

    /// Godot-style unique names: a second "Coin" becomes "Coin2".
    fn unique_child_name(&self, parent: NodeId, name: String) -> String {
        let taken = |n: &str| {
            self.node(parent)
                .map(|p| {
                    p.children
                        .iter()
                        .any(|&c| self.node(c).is_some_and(|d| d.name == n))
                })
                .unwrap_or(false)
        };
        if !taken(&name) {
            return name;
        }
        (2..)
            .map(|i| format!("{name}{i}"))
            .find(|candidate| !taken(candidate))
            .expect("an unused name always exists")
    }

    /// Moves a node under a new parent, keeping its local transform.
    pub fn reparent(&mut self, id: NodeId, new_parent: NodeId) {
        if id == self.root || !self.is_alive(id) || !self.is_alive(new_parent) {
            return;
        }
        if self.is_ancestor_of(id, new_parent) || id == new_parent {
            log::warn!("reparent: cannot move a node under itself");
            return;
        }
        let old_parent = self.node(id).and_then(|n| n.parent);
        if let Some(p) = old_parent.and_then(|p| self.node_mut(p)) {
            p.children.retain(|&c| c != id);
        }
        self.node_mut(new_parent).unwrap().children.push(id);
        self.node_mut(id).unwrap().parent = Some(new_parent);
        self.refresh_globals(id);
    }

    /// True if `ancestor` is a (grand)parent of `id`.
    pub fn is_ancestor_of(&self, ancestor: NodeId, id: NodeId) -> bool {
        let mut cur = self.node(id).and_then(|n| n.parent);
        while let Some(p) = cur {
            if p == ancestor {
                return true;
            }
            cur = self.node(p).and_then(|n| n.parent);
        }
        false
    }

    /// Removes `id` and its children at the end of the current step.
    pub fn queue_free(&mut self, id: NodeId) {
        if id == self.root || !self.is_alive(id) {
            return;
        }
        let mut subtree = Vec::new();
        self.collect_subtree(id, &mut subtree);
        for n in subtree {
            if let Some(d) = self.node_mut(n) {
                d.queued_for_free = true;
            }
        }
        self.free_queue.push(id);
    }

    // ------------------------------------------------------------------
    // Paths, names and groups
    // ------------------------------------------------------------------

    /// Finds a node by path from the root, e.g. `"Main/Player"` or `"/root/Main/Player"`.
    pub fn get_node(&self, path: &str) -> Option<NodeId> {
        self.get_node_from(self.root, path)
    }

    /// Resolves `path` relative to `from`. Supports `.`, `..` and absolute `/root/...` paths.
    pub fn get_node_from(&self, from: NodeId, path: &str) -> Option<NodeId> {
        let mut cur = from;
        let mut segments = path.split('/').peekable();
        if path.starts_with('/') {
            segments.next(); // empty segment before the leading '/'
            let root_name = &self.node(self.root)?.name;
            if segments.next()? != root_name {
                return None;
            }
            cur = self.root;
        }
        for seg in segments {
            match seg {
                "" | "." => {}
                ".." => cur = self.node(cur)?.parent?,
                name => {
                    let node = self.node(cur)?;
                    cur = *node
                        .children
                        .iter()
                        .find(|&&c| self.node(c).is_some_and(|d| d.name == name))?;
                }
            }
        }
        self.is_alive(cur).then_some(cur)
    }

    /// Absolute path such as `/root/Main/Player`.
    pub fn path_of(&self, id: NodeId) -> String {
        let mut names = Vec::new();
        let mut cur = Some(id);
        while let Some(c) = cur {
            match self.node(c) {
                Some(n) => {
                    names.push(n.name.clone());
                    cur = n.parent;
                }
                None => break,
            }
        }
        names.reverse();
        format!("/{}", names.join("/"))
    }

    /// All live nodes in `group`, in tree order.
    pub fn get_nodes_in_group(&self, group: &str) -> Vec<NodeId> {
        self.tree_order()
            .into_iter()
            .filter(|&id| {
                self.node(id)
                    .is_some_and(|n| n.is_in_group(group) && !n.queued_for_free)
            })
            .collect()
    }

    /// Every node in pre-order (parent before children), starting at the root.
    pub fn tree_order(&self) -> Vec<NodeId> {
        let mut out = Vec::with_capacity(self.slots.len());
        self.collect_subtree(self.root, &mut out);
        out
    }

    fn collect_subtree(&self, id: NodeId, out: &mut Vec<NodeId>) {
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            if let Some(d) = self.node(n) {
                out.push(n);
                stack.extend(d.children.iter().rev().copied());
            }
        }
    }

    // ------------------------------------------------------------------
    // Transforms
    // ------------------------------------------------------------------

    /// Computes the up-to-date global transform by walking up the tree.
    pub fn global_transform(&self, id: NodeId) -> Affine2 {
        let Some(node) = self.node(id) else {
            return Affine2::IDENTITY;
        };
        if !node.kind.is_2d() {
            return Affine2::IDENTITY;
        }
        let parent = node
            .parent
            .map(|p| self.global_transform(p))
            .unwrap_or(Affine2::IDENTITY);
        parent * node.transform.to_affine()
    }

    /// Recomputes cached global transforms for `id` and its subtree.
    fn refresh_globals(&mut self, id: NodeId) {
        let parent_global = self
            .node(id)
            .and_then(|n| n.parent)
            .and_then(|p| self.node(p))
            .map(|p| p.global)
            .unwrap_or(Affine2::IDENTITY);
        let mut stack = vec![(id, parent_global)];
        while let Some((n, parent_global)) = stack.pop() {
            let Some(d) = self.node_mut(n) else { continue };
            d.global = if d.kind.is_2d() {
                parent_global * d.transform.to_affine()
            } else {
                Affine2::IDENTITY
            };
            let g = d.global;
            let children = d.children.clone();
            stack.extend(children.into_iter().map(|c| (c, g)));
        }
    }

    /// Updates every cached global transform. Called automatically each step.
    pub fn update_transforms(&mut self) {
        self.refresh_globals(self.root);
    }

    // ------------------------------------------------------------------
    // Signals
    // ------------------------------------------------------------------

    /// Connects `signal` emitted by `source` to `method` on `target`'s script.
    pub fn connect(&mut self, source: NodeId, signal: &str, target: NodeId, method: &str) {
        let list = self
            .connections
            .entry((source, signal.to_owned()))
            .or_default();
        let conn = Connection {
            target,
            method: method.to_owned(),
        };
        if !list.contains(&conn) {
            list.push(conn);
        }
    }

    pub fn disconnect(&mut self, source: NodeId, signal: &str, target: NodeId, method: &str) {
        if let Some(list) = self.connections.get_mut(&(source, signal.to_owned())) {
            list.retain(|c| !(c.target == target && c.method == method));
        }
    }

    pub fn is_connected(&self, source: NodeId, signal: &str, target: NodeId, method: &str) -> bool {
        self.connections
            .get(&(source, signal.to_owned()))
            .is_some_and(|l| l.iter().any(|c| c.target == target && c.method == method))
    }

    /// Queues `signal` for every connected handler.
    pub fn emit_signal(&mut self, source: NodeId, signal: &str, args: impl Into<Vec<Variant>>) {
        let Some(list) = self.connections.get(&(source, signal.to_owned())) else {
            return;
        };
        let args = args.into();
        for c in list {
            self.signal_queue.push_back(PendingCall {
                target: c.target,
                method: c.method.clone(),
                args: args.clone(),
            });
        }
    }

    /// Delivers all queued signals (including ones emitted by handlers).
    pub fn flush_signals(&mut self) {
        let mut delivered = 0;
        while let Some(call) = self.signal_queue.pop_front() {
            delivered += 1;
            if delivered > MAX_SIGNALS_PER_FLUSH {
                log::error!(
                    "signal storm: more than {MAX_SIGNALS_PER_FLUSH} signals in one flush, dropping the rest"
                );
                self.signal_queue.clear();
                break;
            }
            if !self.node(call.target).is_some_and(|n| !n.queued_for_free) {
                continue;
            }
            self.call_script(call.target, |script, ctx| {
                script.on_signal(ctx, &call.method, &call.args)
            });
        }
    }

    // ------------------------------------------------------------------
    // Game loop
    // ------------------------------------------------------------------

    /// Runs `f` with the node's script detached, then re-attaches it.
    fn call_script(&mut self, id: NodeId, f: impl FnOnce(&mut dyn Script, &mut Ctx)) {
        let Some(mut script) = self.slot_mut(id).and_then(|s| s.script.take()) else {
            return;
        };
        {
            let mut ctx = Ctx { tree: self, id };
            f(script.as_mut(), &mut ctx);
        }
        if let Some(slot) = self.slot_mut(id) {
            // A script may have replaced itself via set_script; keep the new one.
            if slot.script.is_none() {
                slot.script = Some(script);
            }
        }
    }

    /// Calls `ready` on newly added nodes, children first.
    pub fn flush_ready(&mut self) {
        while !self.ready_queue.is_empty() {
            let batch = std::mem::take(&mut self.ready_queue);
            for id in batch {
                let Some(node) = self.node_mut(id) else {
                    continue;
                };
                if node.is_ready {
                    continue;
                }
                node.is_ready = true;
                if let NodeKind::Timer {
                    wait_time,
                    autostart: true,
                    time_left,
                    running,
                    ..
                } = &mut node.kind
                {
                    *time_left = *wait_time;
                    *running = true;
                }
                self.call_script(id, |s, ctx| s.ready(ctx));
            }
        }
    }

    fn active_nodes(&self) -> Vec<NodeId> {
        self.tree_order()
            .into_iter()
            .filter(|&id| {
                self.node(id)
                    .is_some_and(|n| n.processing && n.is_ready && !n.queued_for_free)
            })
            .collect()
    }

    /// One fixed-rate physics step: scripts, transforms, area overlaps.
    pub fn physics_step(&mut self, delta: f32) {
        self.flush_ready();
        for id in self.active_nodes() {
            if self.node(id).is_some_and(|n| !n.queued_for_free) {
                self.call_script(id, |s, ctx| s.physics_process(ctx, delta));
            }
        }
        self.flush_signals();
        self.update_transforms();
        self.detect_overlaps();
        self.flush_signals();
        self.flush_ready();
        self.flush_free();
    }

    /// One rendered frame: timers and `process` callbacks.
    pub fn process_step(&mut self, delta: f32) {
        self.flush_ready();
        self.update_timers(delta);
        self.flush_signals();
        for id in self.active_nodes() {
            if self.node(id).is_some_and(|n| !n.queued_for_free) {
                self.call_script(id, |s, ctx| s.process(ctx, delta));
            }
        }
        self.flush_signals();
        self.flush_ready();
        self.flush_free();
        self.update_transforms();
        self.time += delta as f64;
    }

    fn flush_free(&mut self) {
        while !self.free_queue.is_empty() {
            for id in std::mem::take(&mut self.free_queue) {
                self.free_now(id);
            }
        }
    }

    fn free_now(&mut self, id: NodeId) {
        if !self.is_alive(id) {
            return;
        }
        let mut subtree = Vec::new();
        self.collect_subtree(id, &mut subtree);
        // exit_tree: children before parents.
        for &n in subtree.iter().rev() {
            self.call_script(n, |s, ctx| s.exit_tree(ctx));
        }
        if let Some(parent) = self.node(id).and_then(|n| n.parent)
            && let Some(p) = self.node_mut(parent)
        {
            p.children.retain(|&c| c != id);
        }
        let dead: HashSet<NodeId> = subtree.iter().copied().collect();
        for n in subtree {
            let slot = &mut self.slots[n.index as usize];
            slot.node = None;
            slot.script = None;
            slot.generation = slot.generation.wrapping_add(1);
            self.free_slots.push(n.index);
        }
        self.connections.retain(|(src, _), list| {
            list.retain(|c| !dead.contains(&c.target));
            !dead.contains(src) && !list.is_empty()
        });
        self.overlaps
            .retain(|(a, b)| !dead.contains(a) && !dead.contains(b));
    }

    // ------------------------------------------------------------------
    // Timers
    // ------------------------------------------------------------------

    /// Starts (or restarts) a Timer node. `wait_time` overrides the node's value when given.
    pub fn start_timer(&mut self, id: NodeId, wait_time: Option<f32>) {
        if let Some(NodeKind::Timer {
            wait_time: wt,
            time_left,
            running,
            ..
        }) = self.node_mut(id).map(|n| &mut n.kind)
        {
            if let Some(w) = wait_time {
                *wt = w;
            }
            *time_left = *wt;
            *running = true;
        }
    }

    pub fn stop_timer(&mut self, id: NodeId) {
        if let Some(NodeKind::Timer { running, .. }) = self.node_mut(id).map(|n| &mut n.kind) {
            *running = false;
        }
    }

    fn update_timers(&mut self, delta: f32) {
        for id in self.active_nodes() {
            let mut fired = false;
            if let Some(NodeKind::Timer {
                wait_time,
                one_shot,
                time_left,
                running: running @ true,
                ..
            }) = self.node_mut(id).map(|n| &mut n.kind)
            {
                *time_left -= delta;
                if *time_left <= 0.0 {
                    fired = true;
                    if *one_shot || *wait_time <= 0.0 {
                        *running = false;
                        *time_left = 0.0;
                    } else {
                        *time_left = (*time_left + *wait_time).max(0.0);
                    }
                }
            }
            if fired {
                self.emit_signal(id, "timeout", []);
            }
        }
    }

    // ------------------------------------------------------------------
    // Areas
    // ------------------------------------------------------------------

    fn detect_overlaps(&mut self) {
        let areas: Vec<(NodeId, WorldShape)> = self
            .tree_order()
            .into_iter()
            .filter_map(|id| {
                let n = self.node(id)?;
                match n.kind {
                    NodeKind::Area2D {
                        shape,
                        monitoring: true,
                    } if n.is_ready && !n.queued_for_free => {
                        Some((id, WorldShape::new(shape, &n.global)))
                    }
                    _ => None,
                }
            })
            .collect();

        let mut current = HashSet::new();
        for (i, (a, sa)) in areas.iter().enumerate() {
            for (b, sb) in &areas[i + 1..] {
                if sa.overlaps(sb) {
                    current.insert(ordered(*a, *b));
                }
            }
        }
        let mut entered: Vec<_> = current.difference(&self.overlaps).copied().collect();
        let mut exited: Vec<_> = self.overlaps.difference(&current).copied().collect();
        // Deterministic signal order regardless of hash iteration order.
        entered.sort();
        exited.sort();
        for (a, b) in entered {
            self.emit_signal(a, "area_entered", [Variant::Node(b)]);
            self.emit_signal(b, "area_entered", [Variant::Node(a)]);
        }
        for (a, b) in exited {
            self.emit_signal(a, "area_exited", [Variant::Node(b)]);
            self.emit_signal(b, "area_exited", [Variant::Node(a)]);
        }
        self.overlaps = current;
    }

    /// Areas currently overlapping `area`.
    pub fn get_overlapping_areas(&self, area: NodeId) -> Vec<NodeId> {
        let mut out: Vec<NodeId> = self
            .overlaps
            .iter()
            .filter_map(|&(a, b)| {
                if a == area {
                    Some(b)
                } else if b == area {
                    Some(a)
                } else {
                    None
                }
            })
            .collect();
        out.sort();
        out
    }

    // ------------------------------------------------------------------
    // Rendering
    // ------------------------------------------------------------------

    /// The active camera, if any: the first `Camera2D` with `current == true` in tree order.
    pub fn current_camera(&self) -> Option<NodeId> {
        self.tree_order().into_iter().find(|&id| {
            matches!(
                self.node(id).map(|n| &n.kind),
                Some(NodeKind::Camera2D { current: true, .. })
            )
        })
    }

    fn camera_view(&self) -> (Vec2, Vec2) {
        match self.current_camera().and_then(|c| self.node(c)) {
            Some(cam) => {
                let zoom = match cam.kind {
                    NodeKind::Camera2D { zoom, .. } => zoom.max(Vec2::splat(1e-4)),
                    _ => Vec2::ONE,
                };
                (cam.global.translation, zoom)
            }
            // No camera: world origin is the top-left corner of the window, like Godot.
            None => (self.viewport_size * 0.5, Vec2::ONE),
        }
    }

    /// Converts window coordinates (e.g. the mouse position) to world coordinates.
    pub fn screen_to_world(&self, screen: Vec2) -> Vec2 {
        let (center, zoom) = self.camera_view();
        center + (screen - self.viewport_size * 0.5) / zoom
    }

    /// The mouse position in world coordinates.
    pub fn global_mouse_position(&self) -> Vec2 {
        self.screen_to_world(self.input.mouse_position())
    }

    /// Builds the list of quads to draw this frame, sorted back to front.
    pub fn draw_list(&self) -> DrawList {
        let (camera_center, camera_zoom) = self.camera_view();
        let mut items = Vec::new();
        // (node, inherited z) — invisible nodes hide their whole subtree.
        let mut stack = vec![(self.root, 0)];
        while let Some((id, parent_z)) = stack.pop() {
            let Some(n) = self.node(id) else { continue };
            if !n.visible || n.queued_for_free {
                continue;
            }
            let z = parent_z + n.z_index;
            let quad = |size: Vec2, offset: Vec2| {
                n.global * Affine2::from_scale_angle_translation(size, 0.0, offset)
            };
            let item = match n.kind {
                NodeKind::Sprite2D {
                    texture,
                    size,
                    modulate,
                    centered,
                    uv_rect,
                } => Some(DrawItem {
                    transform: quad(size, if centered { -size * 0.5 } else { Vec2::ZERO }),
                    color: modulate,
                    texture,
                    shape: DrawShape::Rect,
                    uv: uv_rect,
                    z,
                }),
                NodeKind::ColorRect { size, color } => Some(DrawItem {
                    transform: quad(size, Vec2::ZERO),
                    color,
                    texture: crate::TextureId::WHITE,
                    shape: DrawShape::Rect,
                    uv: [0.0, 0.0, 1.0, 1.0],
                    z,
                }),
                NodeKind::Circle2D { radius, color } => Some(DrawItem {
                    transform: quad(Vec2::splat(radius * 2.0), Vec2::splat(-radius)),
                    color,
                    texture: crate::TextureId::WHITE,
                    shape: DrawShape::Circle,
                    uv: [0.0, 0.0, 1.0, 1.0],
                    z,
                }),
                _ => None,
            };
            items.extend(item);
            stack.extend(n.children.iter().rev().map(|&c| (c, z)));
        }
        // Stable sort keeps tree order for equal z.
        items.sort_by_key(|i| i.z);
        DrawList {
            clear_color: self.clear_color,
            camera_center,
            camera_zoom,
            viewport: self.viewport_size,
            items,
        }
    }

    // ------------------------------------------------------------------
    // Misc
    // ------------------------------------------------------------------

    /// Seconds of game time elapsed (sum of `process_step` deltas).
    pub fn time(&self) -> f64 {
        self.time
    }

    pub fn viewport_size(&self) -> Vec2 {
        self.viewport_size
    }

    /// Set by the platform layer when the window is resized.
    pub fn set_viewport_size(&mut self, size: Vec2) {
        self.viewport_size = size;
    }

    /// Asks the app to close at the end of the frame.
    pub fn quit(&mut self) {
        self.quit_requested = true;
    }

    pub fn is_quit_requested(&self) -> bool {
        self.quit_requested
    }

    pub fn set_window_title(&mut self, title: impl Into<String>) {
        self.window_title = Some(title.into());
    }

    /// Used by the platform layer to apply a pending title change.
    pub fn take_window_title(&mut self) -> Option<String> {
        self.window_title.take()
    }

    /// Prints the tree like Godot's `print_tree_pretty()`.
    pub fn tree_string(&self) -> String {
        fn walk(
            tree: &SceneTree,
            id: NodeId,
            prefix: &str,
            last: bool,
            out: &mut String,
            is_root: bool,
        ) {
            let Some(n) = tree.node(id) else { return };
            if is_root {
                out.push_str(&format!("{} ({})\n", n.name, n.kind.class_name()));
            } else {
                let branch = if last { "└─ " } else { "├─ " };
                out.push_str(&format!(
                    "{prefix}{branch}{} ({})\n",
                    n.name,
                    n.kind.class_name()
                ));
            }
            let child_prefix = if is_root {
                String::new()
            } else {
                format!("{prefix}{}", if last { "   " } else { "│  " })
            };
            let count = n.children.len();
            for (i, &c) in n.children.iter().enumerate() {
                walk(tree, c, &child_prefix, i + 1 == count, out, false);
            }
        }
        let mut out = String::new();
        walk(self, self.root, "", true, &mut out, true);
        out
    }
}

fn ordered(a: NodeId, b: NodeId) -> (NodeId, NodeId) {
    if a <= b { (a, b) } else { (b, a) }
}

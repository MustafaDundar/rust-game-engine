use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use glam::{Affine2, Vec2};

use crate::boxes::Bounds;
use crate::connections::{Connection, Connections};
use crate::lists::{Kinds, Lists, Tag};
use crate::names::Names;
use crate::node::Shrinking;
use crate::order::Order;
use crate::pass::Pass;
use crate::physics::WorldShape;
use crate::script::downcast_mut;
use crate::space2d::{Found, Space2D};
use crate::touched::{LISTS, MOVED, NAMES, SPACE, TRANSFORMS, Touched};
use crate::transforms::{Area, Areas, Role, Transforms};
use crate::transforms_3d::Transforms3D;
use crate::{
    Audio, Color, Ctx, DrawItem, DrawList, DrawShape, Fonts, Input, Node, NodeData, NodeKind,
    Script, Textures, Transform2D, Variant,
};

/// Handle to a node. Stays safe to use after the node is freed: lookups just return `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId {
    pub(crate) index: u32,
    generation: u32,
}

struct Slot {
    generation: u32,
    node: Option<NodeData>,
    script: Option<Box<dyn Script>>,
    /// Whether the node ever got a script (which is detached while it runs).
    had_script: bool,
}

struct PendingCall {
    target: NodeId,
    method: String,
    args: Vec<Variant>,
    /// The `Tree` and cell an `item_edited` is about.
    edited: Option<(NodeId, (crate::TreeItemId, usize))>,
}

/// Safety valve against signal handlers that endlessly re-emit.
const MAX_SIGNALS_PER_FLUSH: usize = 100_000;
/// Outline drawn behind the control that has keyboard/gamepad focus.
pub(crate) const FOCUS_COLOR: Color = Color::rgba(1.0, 0.85, 0.35, 0.95);

/// Pushes a frame of thickness `t` around a box of `size` at the origin.
fn outline(
    rect: &mut impl FnMut(Vec2, Vec2, Color, crate::render_list::DrawShape),
    size: Vec2,
    t: f32,
    color: Color,
) {
    use crate::render_list::DrawShape::Rect;
    rect(Vec2::new(size.x, t), Vec2::ZERO, color, Rect);
    rect(
        Vec2::new(size.x, t),
        Vec2::new(0.0, size.y - t),
        color,
        Rect,
    );
    rect(
        Vec2::new(t, size.y - 2.0 * t),
        Vec2::new(0.0, t),
        color,
        Rect,
    );
    rect(
        Vec2::new(t, size.y - 2.0 * t),
        Vec2::new(size.x - t, t),
        color,
        Rect,
    );
}

/// Owns all nodes and runs the game loop callbacks, like Godot's `SceneTree`.
///
/// Signals are *deferred*: `emit_signal` queues the call, and handlers run
/// right after the current batch of callbacks. Freed nodes are removed at the
/// end of the current step.
pub struct SceneTree {
    slots: Vec<Slot>,
    free_slots: Vec<u32>,
    root: NodeId,
    pub(crate) order: Order,
    pub(crate) touched: Touched,
    pub(crate) lists: RefCell<Lists>,
    names: RefCell<Names>,
    pub(crate) pass: Pass,
    pub(crate) transforms: Transforms,
    pub(crate) transforms_3d: Transforms3D,
    pub(crate) space: RefCell<Space2D>,
    pub(crate) space_3d: RefCell<crate::space_3d::Space3D>,
    connections: Connections,
    signal_queue: VecDeque<PendingCall>,
    /// Connections from `Node::with_connection`, resolved at the end of `add_child`.
    pending_connections: Vec<(NodeId, String, String, String)>,
    ready_queue: Vec<NodeId>,
    free_queue: Vec<NodeId>,
    /// Queued nodes are being freed.
    flushing: bool,
    /// Nodes were freed since the last `finish_freeing`.
    freeing: bool,
    /// Nodes with `freed_children`.
    bereft: Vec<NodeId>,
    overlaps: HashSet<(NodeId, NodeId)>,
    /// (area, body) pairs currently overlapping.
    body_overlaps: HashSet<(NodeId, NodeId)>,
    pub input: Input,
    pub textures: Textures,
    pub fonts: Fonts,
    /// Shaders and materials (Godot's `CanvasItemMaterial` / `ShaderMaterial`).
    pub materials: crate::Materials,
    /// What `MeshInstance3D` nodes show (Godot's `Mesh` resources).
    pub meshes: crate::Meshes,
    /// How the surfaces of meshes look (Godot's `StandardMaterial3D`).
    pub materials_3d: crate::Materials3D,
    /// Draws nothing 3D, whatever cameras there are (Godot's
    /// `Viewport.disable_3d`).
    pub disable_3d: bool,
    /// Smooth edges in 3D (Godot's `Viewport.msaa_3d`, which is off there). It
    /// can change at any time. A picture of [`Self::draw_scene`] has that of its
    /// own tree.
    ///
    /// What is 2D and the inside of textures are not smoothed, and the edges of
    /// things much brighter than white stay hard. It costs graphics memory (up
    /// to 56 bytes in place of 12 for each pixel) and time, most of all on
    /// phones: `Msaa::Disabled` is the first thing to try where a game is slow.
    pub msaa_3d: crate::Msaa,
    /// The width and height in pixels of the picture that all shadows of a
    /// `DirectionalLight3D` share, from 256 to 8192, rounded down to a power of
    /// two. Half as much is much faster and has coarser edges. By default 4096, and 2048 on phones and in
    /// browsers.
    pub directional_shadow_size: u32,
    /// The same for the shadows of all lamps in view.
    pub positional_shadow_size: u32,
    pub(crate) drawn_3d: crate::render_3d::Drawn3D,
    /// The meshes and 3D materials that instances of the same file share.
    #[cfg(feature = "scene")]
    pub(crate) resources_of_files: crate::resources_of_files::MadeOfFiles,
    /// The meshes, materials and textures that instances of the same glTF share.
    #[cfg(feature = "gltf")]
    pub(crate) gltf_resources: crate::gltf::GltfCache,
    /// Themes for controls (see [`crate::Theme`]).
    pub themes: crate::Themes,
    /// The navigation map built from `NavigationRegion2D` nodes.
    pub navigation: crate::NavigationServer,
    pub(crate) default_theme: Option<crate::ThemeId>,
    pub(crate) theme_dirty: bool,
    pub(crate) theme_version: u64,
    pub audio: Audio,
    /// Script types that scene files can refer to by name.
    pub scripts: crate::ScriptRegistry,
    /// FPS counter and collision shape display (F3 / F4).
    pub debug: crate::DebugOverlay,
    /// Types of nodes with properties that were to be animated in vain: what
    /// was warned about.
    pub(crate) not_animated: HashSet<(&'static str, crate::TweenProperty)>,
    pub(crate) tweens: Vec<crate::tween::Tween>,
    pub(crate) next_tween_id: u64,
    /// Background color of the window.
    pub clear_color: Color,
    viewport_size: Vec2,
    content_scale: crate::ContentScale,
    stretch: crate::Stretch,
    window_px: Vec2,
    /// The safe area in physical window pixels (`None`: all of it).
    window_safe_area: Option<crate::Rect2>,
    dpi_scale: f32,
    /// Last mouse position reported by the OS, in physical window pixels.
    window_mouse: Option<Vec2>,
    /// The finger that currently emulates the left mouse button.
    pub(crate) mouse_finger: Option<u64>,
    /// Actions held by touch controls, released if the node disappears.
    pub(crate) touch_held: Vec<(NodeId, String)>,
    /// Touch controls already ran this frame (before physics).
    touch_controls_done: bool,
    /// Static bodies' last position and measured velocity (moving platforms).
    pub(crate) body_motion: HashMap<NodeId, (Vec2, Vec2)>,
    /// The current press turned into a scroll drag: releasing it clicks nothing.
    pub(crate) scroll_dragging: bool,
    /// This frame's mouse press went to an option button's popup.
    pub(crate) press_consumed: bool,
    pub(crate) clipboard: String,
    pub(crate) clipboard_changed: bool,
    /// What `take_copied_text_update` returned last.
    pub(crate) copied_text_key: Option<crate::text_edit::CopyKey>,
    /// An item list scrolled with this frame's wheel (scroll containers don't).
    pub(crate) wheel_consumed: bool,
    /// The item list whose scroll bar is being dragged.
    pub(crate) dragged_list: Option<NodeId>,
    /// The control with keyboard/gamepad focus.
    pub(crate) focused: Option<NodeId>,
    /// The branch that alone gets the mouse and focus (see `set_modal`).
    modal: Option<NodeId>,
    /// Gravity, damping and solver settings for rigid bodies.
    pub(crate) physics: crate::PhysicsSettings,
    pub(crate) physics_3d: crate::PhysicsSettings3D,
    pub(crate) kept_3d: crate::rigid_3d::Kept3D,
    pub(crate) motions_3d: crate::character_3d::Motions3D,
    /// Contact impulses from the last step, to warm-start the solver.
    #[allow(clippy::type_complexity)]
    pub(crate) rigid_cache: HashMap<((NodeId, u32), (NodeId, u32), u32), (f32, f32)>,
    last_camera: Option<NodeId>,
    time: f64,
    quit_requested: bool,
    auto_accept_quit: bool,
    close_requested: bool,
    /// Tells scene trees apart (see [`crate::SceneTexture::source`]).
    source: u64,
    /// What to draw instead of the current camera's view, during `draw_list_in`.
    canvas_view: Option<crate::CanvasView>,
    /// Pictures of other scenes for the next frame.
    scene_textures: Vec<crate::SceneTexture>,
    window_title: Option<String>,
    render_errors: Vec<String>,
    screenshot_requests: Vec<std::path::PathBuf>,
    /// Work done so far (see [`crate::Counters`]).
    pub(crate) totals: crate::counters::Totals,
}

impl Default for SceneTree {
    fn default() -> Self {
        Self::new()
    }
}

/// Of the pictures for shadows, see [`SceneTree::directional_shadow_size`].
const SHADOW_SIZE: u32 = if cfg!(any(
    target_family = "wasm",
    target_os = "android",
    target_os = "ios"
)) {
    2048
} else {
    4096
};

impl SceneTree {
    pub fn new() -> Self {
        let root_data = NodeData {
            name: "root".into(),
            kind: NodeKind::Node,
            transform: Transform2D::IDENTITY,
            visible: true,
            z_index: 0,
            groups: Vec::new(),
            material: crate::MaterialId::NONE,
            use_parent_material: false,
            theme: None,
            theme_base: None,
            processing: true,
            anchor: None,
            meta: Default::default(),
            parent: None,
            children: Vec::new(),
            freed_children: None,
            global: Affine2::IDENTITY,
            role: Role::Unknown,
            below: Area::Whole,
            is_ready: true,
            queued_for_free: false,
        };
        static TREES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mut tree = Self {
            source: TREES.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            canvas_view: None,
            scene_textures: Vec::new(),
            slots: vec![Slot {
                generation: 0,
                node: Some(root_data),
                script: None,
                had_script: false,
            }],
            free_slots: Vec::new(),
            root: NodeId {
                index: 0,
                generation: 0,
            },
            order: Order::new(),
            touched: Touched::default(),
            lists: RefCell::default(),
            names: RefCell::default(),
            pass: Pass::default(),
            transforms: Transforms::default(),
            transforms_3d: Transforms3D::default(),
            space: RefCell::default(),
            space_3d: RefCell::default(),
            connections: Connections::default(),
            signal_queue: VecDeque::new(),
            pending_connections: Vec::new(),
            ready_queue: Vec::new(),
            free_queue: Vec::new(),
            flushing: false,
            freeing: false,
            bereft: Vec::new(),
            overlaps: HashSet::new(),
            body_overlaps: HashSet::new(),
            input: Input::default(),
            textures: Textures::default(),
            fonts: Fonts::default(),
            materials: crate::Materials::default(),
            meshes: crate::Meshes::default(),
            materials_3d: crate::Materials3D::default(),
            disable_3d: false,
            msaa_3d: Default::default(),
            directional_shadow_size: SHADOW_SIZE,
            positional_shadow_size: SHADOW_SIZE,
            drawn_3d: Default::default(),
            #[cfg(feature = "scene")]
            resources_of_files: Default::default(),
            #[cfg(feature = "gltf")]
            gltf_resources: Default::default(),
            themes: crate::Themes::default(),
            navigation: crate::NavigationServer::default(),
            default_theme: None,
            theme_dirty: false,
            theme_version: 0,
            audio: Audio::default(),
            scripts: crate::ScriptRegistry::default(),
            debug: crate::DebugOverlay::default(),
            not_animated: HashSet::new(),
            tweens: Vec::new(),
            next_tween_id: 0,
            clear_color: Color::hex(0x1e1e24),
            viewport_size: Vec2::new(1280.0, 720.0),
            content_scale: crate::ContentScale::default(),
            stretch: crate::ContentScale::default().compute(Vec2::new(1280.0, 720.0), 1.0),
            window_px: Vec2::new(1280.0, 720.0),
            window_safe_area: None,
            dpi_scale: 1.0,
            window_mouse: None,
            mouse_finger: None,
            touch_held: Vec::new(),
            touch_controls_done: false,
            body_motion: HashMap::new(),
            scroll_dragging: false,
            copied_text_key: None,
            press_consumed: false,
            clipboard: String::new(),
            clipboard_changed: false,
            wheel_consumed: false,
            dragged_list: None,
            focused: None,
            modal: None,
            physics: crate::PhysicsSettings::default(),
            physics_3d: crate::PhysicsSettings3D::default(),
            kept_3d: Default::default(),
            motions_3d: Default::default(),
            rigid_cache: HashMap::new(),
            last_camera: None,
            time: 0.0,
            quit_requested: false,
            auto_accept_quit: true,
            close_requested: false,
            window_title: None,
            render_errors: Vec::new(),
            screenshot_requests: Vec::new(),
            totals: Default::default(),
        };
        tree.touch(tree.root, LISTS);
        tree.update_transforms();
        tree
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
        self.remember_active(id);
        // The caller may change the kind, the groups, the name or the place.
        self.note_space_3d(id);
        self.touch(id, LISTS | NAMES | TRANSFORMS | SPACE);
        self.untouched_mut(id)
    }

    /// The node may change in a way that matters to `who`.
    fn touch(&mut self, id: NodeId, mut who: u8) {
        if !self.names.get_mut().is_used() {
            who &= !NAMES;
        }
        let new = self.touched.add(id.index, who);
        if new & LISTS != 0 {
            self.lists.get_mut().touch(id.index);
        }
        if new & NAMES != 0 {
            self.names.get_mut().touch(id.index);
        }
        if new & TRANSFORMS != 0 {
            // The slot is noted, even if `id` is a node that had it before.
            let node = self.node_at(id.index);
            let has_children = node.is_some_and(|(_, n)| !n.children.is_empty());
            self.transforms.touch(id.index, has_children);
        }
        if new & SPACE != 0 {
            self.space.get_mut().note(id.index);
        }
    }

    /// `node_mut` for changes that nothing kept depends on: anything but the
    /// kind (its fields may change, except those that move nodes,
    /// `follow_safe_area` and `spatial`, and those that say where bodies and
    /// areas are: shapes and the polygons of `CollisionPolygon2D`), the groups, the name, `processing`,
    /// `is_ready`, `transform` and `anchor`.
    pub(crate) fn untouched_mut(&mut self, id: NodeId) -> Option<&mut NodeData> {
        self.slot_mut(id).and_then(|s| s.node.as_mut())
    }

    /// The node in a slot, if there is one.
    pub(crate) fn node_at(&self, index: u32) -> Option<(NodeId, &NodeData)> {
        let slot = self.slots.get(index as usize)?;
        let generation = slot.generation;
        Some((NodeId { index, generation }, slot.node.as_ref()?))
    }

    /// Whether the node has or had a script.
    pub(crate) fn was_given_script(&self, id: NodeId) -> bool {
        self.slot(id).is_some_and(|s| s.had_script)
    }

    /// Number of nodes in the tree, including the root.
    pub fn node_count(&self) -> usize {
        self.slots.len() - self.free_slots.len()
    }

    /// Borrows a node's script as its concrete type.
    pub fn script_mut<T: Script>(&mut self, id: NodeId) -> Option<&mut T> {
        let script = self.slot_mut(id)?.script.as_deref_mut()?;
        downcast_mut::<T>(script)
    }

    /// The script attached to a node, if any.
    pub fn script(&self, id: NodeId) -> Option<&dyn Script> {
        self.slot(id)?.script.as_deref()
    }

    /// All signal connections whose source is `source`: (signal, target, method).
    pub fn connections_from(&self, source: NodeId) -> Vec<(String, NodeId, String)> {
        let mut out: Vec<_> = self
            .connections
            .of(source)
            .map(|(signal, c)| (signal.to_owned(), c.target, c.method.clone()))
            .collect();
        out.sort_by(|a, b| (&a.0, &a.2).cmp(&(&b.0, &b.2)));
        out
    }

    /// Attaches (or replaces) a script. `ready` is not called again.
    pub fn set_script(&mut self, id: NodeId, script: impl Script) {
        if let Some(slot) = self.slot_mut(id) {
            slot.script = Some(Box::new(script));
            if !std::mem::replace(&mut slot.had_script, true) {
                self.touch(id, LISTS);
                self.join_pass(id);
            }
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
        for (target, path, signal, method) in std::mem::take(&mut self.pending_connections) {
            match self.get_node_from(target, &path) {
                Some(source) => self.connect(source, &signal, target, &method),
                None => log::warn!(
                    "with_connection: no node at '{path}' from '{}'",
                    self.path_of(target)
                ),
            }
        }
        self.refresh_globals(id);
        id
    }

    fn instantiate(&mut self, parent: NodeId, spec: Node) -> NodeId {
        let Node {
            anchor,
            meta,
            name,
            kind,
            transform,
            transform_3d,
            visible,
            z_index,
            groups,
            material,
            use_parent_material,
            theme,
            script,
            children,
            connections,
        } = spec;
        if theme.is_some() || !self.themes.is_empty() {
            self.theme_dirty = true;
        }
        let name = self.unique_child_name(parent, name);
        let is_3d = kind.is_3d();
        let data = NodeData {
            name,
            kind,
            transform,
            visible,
            z_index,
            groups,
            material,
            use_parent_material,
            theme,
            theme_base: None,
            processing: true,
            anchor,
            meta,
            parent: Some(parent),
            children: Vec::new(),
            freed_children: None,
            global: Affine2::IDENTITY,
            role: Role::Unknown,
            below: Area::Whole,
            is_ready: false,
            queued_for_free: false,
        };
        let after = self.last_below(parent);
        let id = self.alloc(data, script);
        self.pass.added(id.index);
        self.put_in_order(id, after);
        self.push_child(parent, id);
        if let Some(local) = transform_3d {
            self.transforms_3d.set_local(id.index, *local);
        }
        if is_3d {
            self.note_3d(id);
        }
        for child in children {
            self.instantiate(id, child);
        }
        // Resolved once the whole scene exists, so paths may point at later siblings.
        for (path, signal, method) in connections {
            self.pending_connections.push((id, path, signal, method));
        }
        // Children were pushed first, so `ready` runs bottom-up like in Godot.
        self.ready_queue.push(id);
        id
    }

    /// The last node of the subtree of `id` in tree order.
    pub(crate) fn last_below(&self, id: NodeId) -> NodeId {
        let mut last = id;
        let mut looked = 0;
        while let Some(&child) = self.node(last).and_then(|n| {
            let mut children = n.children().iter().rev();
            children.find(|&&c| {
                looked += 1;
                self.is_alive(c)
            })
        }) {
            last = child;
        }
        self.totals.add_nodes(looked);
        last
    }

    /// Gives a node its place in the tree order and in the lists.
    fn put_in_order(&mut self, id: NodeId, after: NodeId) {
        if !self.order.has_room(after.index) {
            self.make_room();
        }
        self.order.insert(id.index, after.index);
        self.note_space_3d(id);
        self.touch(id, LISTS | SPACE);
    }

    pub(crate) fn make_room(&mut self) {
        self.pass.keep_order(&self.order);
        self.order.make_room();
        self.totals.add_nodes(self.slots.len());
        self.names.get_mut().clear();
    }

    /// Takes a node out of the tree order and the lists.
    fn take_out(&mut self, id: NodeId) {
        self.note_space_3d(id);
        self.order.remove(id.index);
        self.lists.get_mut().forget(id.index);
        self.names.get_mut().forget(id.index);
        self.space.get_mut().forget(id.index);
    }

    /// Adds a node that has its place already to its parent's children.
    fn push_child(&mut self, parent: NodeId, id: NodeId) {
        if let Some(p) = self.untouched_mut(parent) {
            p.children.push(id);
            if let Some(freed) = &mut p.freed_children {
                freed.added(id);
            }
            if p.children.len() == 1 && self.touched.has(parent.index, TRANSFORMS) {
                self.transforms.has_grown = true;
            }
        }
        let name = self.slots[id.index as usize].node.as_ref();
        let name = name.map_or("", |n| &n.name);
        let names = self.names.get_mut();
        names.added(&self.order, parent, id, name);
    }

    fn alloc(&mut self, data: NodeData, script: Option<Box<dyn Script>>) -> NodeId {
        let had_script = script.is_some();
        if let Some(index) = self.free_slots.pop() {
            let slot = &mut self.slots[index as usize];
            slot.node = Some(data);
            slot.script = script;
            slot.had_script = had_script;
            NodeId {
                index,
                generation: slot.generation,
            }
        } else {
            self.slots.push(Slot {
                generation: 0,
                node: Some(data),
                script,
                had_script,
            });
            NodeId {
                index: (self.slots.len() - 1) as u32,
                generation: 0,
            }
        }
    }

    /// Godot-style unique names: a second "Coin" becomes "Coin2".
    fn unique_child_name(&self, parent: NodeId, name: String) -> String {
        let children = self.node(parent).map_or(0, |p| p.children.len());
        if children > crate::names::FEW {
            return self.names.borrow_mut().free_name(self, parent, name);
        }
        let taken = |n: &str| {
            let Some(p) = self.node(parent) else {
                return false;
            };
            let found = p
                .children
                .iter()
                .position(|&c| self.node(c).is_some_and(|d| d.name == n));
            self.totals
                .add_nodes(found.map_or(p.children.len(), |i| i + 1));
            found.is_some()
        };
        if !taken(&name) {
            return name;
        }
        (2..)
            .map(|i| format!("{name}{i}"))
            .find(|candidate| !taken(candidate))
            .expect("an unused name always exists")
    }

    /// The first child called `name`.
    fn child_named(&self, parent: NodeId, name: &str) -> Option<NodeId> {
        let children = &self.node(parent)?.children;
        if children.len() > crate::names::FEW {
            self.totals.add_nodes(1);
            return self.names.borrow_mut().find(self, parent, name);
        }
        let mut children = children.iter().copied();
        children.find(|&c| self.node(c).is_some_and(|d| d.name == name))
    }

    /// Moves a node under a new parent, keeping its local transform. A node that
    /// was to be freed only because its parent is stays alive this way.
    pub fn reparent(&mut self, id: NodeId, new_parent: NodeId) {
        if id == self.root || !self.is_alive(id) || !self.is_alive(new_parent) {
            return;
        }
        if self.is_ancestor_of(id, new_parent) || id == new_parent {
            log::warn!("reparent: cannot move a node under itself");
            return;
        }
        self.pass.keep_order(&self.order);
        self.forget_name(id);
        let old_parent = self.node(id).and_then(|n| n.parent);
        if let Some(p) = old_parent.and_then(|p| self.untouched_mut(p)) {
            let mut children = Shrinking::from(std::mem::take(&mut p.children));
            let looked = children.remove(id);
            p.children = children.into_vec();
            if let Some(freed) = &mut p.freed_children {
                freed.moved_away(id);
            }
            self.totals.add_nodes(looked);
        }
        let subtree = self.subtree(id);
        self.save_from_freeing(id, &subtree, new_parent);
        for &n in &subtree {
            self.take_out(n);
        }
        let mut after = self.last_below(new_parent);
        let may_be_3d = !self.transforms_3d.is_empty();
        for n in subtree {
            self.put_in_order(n, after);
            after = n;
            // All of them: outside the tree, updates forget what was noted.
            if may_be_3d && self.node(n).is_some_and(|n| n.kind.is_3d()) {
                self.note_3d(n);
            }
        }
        self.untouched_mut(id).unwrap().parent = Some(new_parent);
        self.push_child(new_parent, id);
        self.refresh_globals(id);
    }

    /// `subtree`, the nodes from `id` on, moves away from a parent that may be
    /// about to be freed: it stays, unless it was queued itself.
    fn save_from_freeing(&mut self, id: NodeId, subtree: &[NodeId], new_parent: NodeId) {
        let is_queued = |tree: &Self, id| tree.node(id).is_some_and(|n| n.queued_for_free);
        if self.flushing || !is_queued(self, id) {
            return;
        }
        let queued: HashSet<NodeId> = self.free_queue.iter().copied().collect();
        for &n in subtree {
            let parent = match self.node(n).and_then(|d| d.parent) {
                Some(p) if n != id => p,
                _ => new_parent,
            };
            let stays_queued = queued.contains(&n) || is_queued(self, parent);
            if let Some(d) = self.untouched_mut(n) {
                d.queued_for_free = stays_queued;
            }
        }
    }

    /// Moves a node among its siblings, to `index` (Godot's `move_child`):
    /// later ones are drawn on top. Negative indexes count from the end.
    pub fn move_child(&mut self, id: NodeId, index: i32) {
        let Some(parent) = self.node(id).and_then(|n| n.parent) else {
            return;
        };
        let mut siblings = self.node(parent).map_or(vec![], |p| p.children().to_vec());
        let count = siblings.len() as i32;
        let to = if index < 0 { index + count } else { index };
        if to < 0 || to >= count {
            log::warn!(
                "move_child: index {index} is out of range (0 to {})",
                count - 1
            );
            return;
        }
        let to = to as usize;
        let from = siblings.iter().position(|&c| c == id);
        let Some(from) = from.filter(|&from| from != to) else {
            return;
        };
        self.totals.add_nodes(siblings.len());
        siblings.remove(from);
        siblings.insert(to, id);
        self.pass.keep_order(&self.order);
        self.names.get_mut().forget(parent.index);
        let subtree = self.subtree(id);
        for &n in &subtree {
            self.take_out(n);
        }
        let mut after = match to {
            0 => parent,
            _ => self.last_below(siblings[to - 1]),
        };
        for n in subtree {
            self.put_in_order(n, after);
            after = n;
        }
        if let Some(p) = self.untouched_mut(parent) {
            if let Some(freed) = &mut p.freed_children {
                freed.reordered(&siblings);
            }
            p.children = siblings;
        }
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
        for n in self.subtree(id) {
            if let Some(d) = self.untouched_mut(n) {
                d.queued_for_free = true;
                self.note_space_3d(n);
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
                name => cur = self.child_named(cur, name)?,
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
        let ids = self.lists.borrow_mut().in_group(self, group);
        self.totals.add_nodes(ids.len());
        ids.iter()
            .copied()
            .filter(|&id| self.node(id).is_some_and(|n| !n.queued_for_free))
            .collect()
    }

    /// Every node in pre-order (parent before children), starting at the root.
    pub fn tree_order(&self) -> Vec<NodeId> {
        self.nodes_from(self.root, None)
    }

    /// The nodes of some kinds (`Tag::Timer`, `[Tag::Path2D, Tag::Line2D]` or
    /// `Kinds::SCRIPTED`), in tree order. Looks only at those.
    ///
    /// Like `tree_order`, it is not affected by what happens to the nodes later.
    /// Callers check the kind again: it may have changed, and a test hands them
    /// all nodes to see whether they forgot to ask for a kind.
    pub(crate) fn nodes_of(&self, kinds: impl Into<Kinds>) -> Rc<Vec<NodeId>> {
        let ids = self.lists.borrow_mut().of(self, kinds.into());
        self.totals.add_nodes(ids.len());
        ids
    }

    /// `id` and everything below it, in tree order.
    fn subtree(&self, id: NodeId) -> Vec<NodeId> {
        self.nodes_from(id, Some(self.last_below(id)))
    }

    /// The nodes from `first` to `last`, or to the end of the tree.
    fn nodes_from(&self, first: NodeId, last: Option<NodeId>) -> Vec<NodeId> {
        let mut out = Vec::new();
        if last.is_none() {
            out.reserve_exact(self.node_count());
        }
        let mut at = Some(first.index);
        while let Some((id, _)) = at.and_then(|i| self.node_at(i)) {
            out.push(id);
            if Some(id) == last {
                break;
            }
            at = self.order.next(id.index);
        }
        self.totals.add_nodes(out.len());
        out
    }

    // ------------------------------------------------------------------
    // Transforms
    // ------------------------------------------------------------------

    /// The up-to-date global transform, with all changes so far: the stored one
    /// if nothing changed on the way up to the root, else computed on that way.
    pub fn global_transform(&self, id: NodeId) -> Affine2 {
        let Some(node) = self.node(id).filter(|n| n.kind.is_2d()) else {
            return Affine2::IDENTITY;
        };
        let areas = self.areas();
        if self.is_settled(id, &areas) {
            #[cfg(test)]
            assert!(
                crate::transforms::is_same(node.global, self.walk_up(id, &areas)),
                "{}: {} is stored, not {}",
                self.path_of(id),
                node.global,
                self.walk_up(id, &areas)
            );
            return node.global;
        }
        self.totals.add_walk();
        self.walk_up(id, &areas)
    }

    fn walk_up(&self, id: NodeId, areas: &Areas) -> Affine2 {
        let Some(node) = self.node(id) else {
            return Affine2::IDENTITY;
        };
        if !node.kind.is_2d() {
            return Affine2::IDENTITY;
        }
        let local = node.local_affine(areas.rect(self.area_of(id)));
        if matches!(node.kind, NodeKind::CanvasLayer { .. }) {
            return local;
        }
        let parent = node
            .parent
            .map(|p| self.walk_up(p, areas))
            .unwrap_or(Affine2::IDENTITY);
        parent * local
    }

    /// Recomputes the stored global transforms of `id` and its subtree now, from
    /// what is stored in its parent. The next update corrects them if that is
    /// out of date.
    pub(crate) fn refresh_globals(&mut self, id: NodeId) {
        let parent = self.node(id).and_then(|n| n.parent);
        let areas = self.areas();
        let is_settled = match parent {
            Some(p) => self.is_settled(p, &areas),
            None => areas == self.transforms.areas,
        };
        let area = if is_settled {
            debug_assert_eq!(self.area_below(parent), self.area_of(id));
            self.area_below(parent)
        } else {
            self.area_of(id)
        };
        self.place_branch(id, area, areas, false);
        if !is_settled && let Some(n) = self.untouched_mut(id) {
            // The area is the one of this moment. If it changes back until the
            // next update, nothing else would tell.
            n.role = Role::Unknown;
            self.touch(id, TRANSFORMS);
        }
    }

    /// Computes and stores the global transforms of `top`, which is placed in
    /// `area`, and of all nodes below it. An update tells so, and need not look
    /// at them again.
    fn place_branch(&mut self, top: NodeId, area: Area, areas: Areas, is_update: bool) {
        let place = |tree: &mut Self, id, above, area| {
            let Some(has_children) = tree.store_place(id, above, area, &areas, false) else {
                return 0;
            };
            if has_children {
                tree.transforms.stack.push(id);
            }
            if is_update {
                tree.touched.remove(id.index, TRANSFORMS);
            }
            1
        };
        let parent = self.node(top).and_then(|n| n.parent);
        let parent = parent.and_then(|p| self.node(p));
        let above = parent.map_or(Affine2::IDENTITY, |p| p.global);
        let mut placed = place(self, top, above, area);
        while let Some(id) = self.transforms.stack.pop() {
            let Some(n) = self.untouched_mut(id) else {
                continue;
            };
            let (above, area) = (n.global, n.below);
            // They are put back right away.
            let children = std::mem::take(&mut n.children);
            for &child in &children {
                placed += place(self, child, above, area);
            }
            if let Some(n) = self.untouched_mut(id) {
                n.children = children;
            }
        }
        self.totals.add_nodes(placed);
        self.totals.add_transforms(placed);
    }

    /// Stores the place of one node. `is_moved`: it is known to be pending.
    /// Returns whether it has children, `None` if it is gone.
    ///
    /// Inline because this is most of what an update does for each node.
    #[inline(always)]
    fn store_place(
        &mut self,
        id: NodeId,
        above: Affine2,
        area: Area,
        areas: &Areas,
        is_moved: bool,
    ) -> Option<bool> {
        let slot = self.slots.get_mut(id.index as usize);
        let slot = slot.filter(|s| s.generation == id.generation)?;
        let node = slot.node.as_mut()?;
        let (before, after) = (node.role, Role::of(&node.kind));
        if is_moved || self.transforms.is_pending_as(after, id.index, node) {
            self.touched.add(id.index, MOVED);
        }
        self.transforms
            .place(after, id.index, node, above, area, areas);
        let has_children = !node.children.is_empty();
        // From `Unknown` to 2D there is nothing to say: such a node was just added
        // or moved, and all 3D nodes below it were noted then.
        if before != after && (before == Role::Spatial3D || after == Role::Spatial3D) {
            self.note_new_role_3d(id);
        }
        Some(has_children)
    }

    /// Whether what is stored for `id` holds now: nothing that places it has
    /// changed since the last update, neither its own nor further up.
    fn is_settled(&self, id: NodeId, areas: &Areas) -> bool {
        if *areas != self.transforms.areas {
            return false;
        }
        let has_insets = areas.has_insets();
        let mut at = Some(id);
        let mut from_layer = false;
        while let Some(id) = at {
            // Outside the tree, one further up is gone.
            let Some(n) = self.node(id) else { return false };
            let is_touched = self.touched.has(id.index, TRANSFORMS);
            if n.role == Role::Unknown || is_touched && self.transforms.is_pending(id.index, n) {
                return false;
            }
            // A layer is stored where it is in the whole viewport, but
            // `global_transform` places it like other nodes.
            if from_layer && has_insets && n.below != Area::Whole {
                return false;
            }
            from_layer = n.role.is_layer();
            at = n.parent;
        }
        debug_assert!(self.order.is_in_tree(id.index), "{}", self.path_of(id));
        true
    }

    pub(crate) fn areas(&self) -> Areas {
        Areas {
            whole: self.viewport_rect(),
            safe: self.viewport_safe_area(),
        }
    }

    /// The area for the children of `parent`, as it is stored.
    fn area_below(&self, parent: Option<NodeId>) -> Area {
        let parent = parent.and_then(|p| self.node(p));
        parent.map_or(Area::Whole, |p| p.below)
    }

    /// The area that `id` is placed and anchored in: the safe area when its
    /// nearest `CanvasLayer` ancestor follows it, otherwise the whole viewport.
    /// Only a layer's direct children are moved to the area's corner.
    fn area_of(&self, id: NodeId) -> Area {
        let mut cur = self.node(id).and_then(|n| n.parent);
        let mut direct = true;
        while let Some(p) = cur {
            let Some(n) = self.node(p) else { break };
            if let NodeKind::CanvasLayer {
                follow_safe_area, ..
            } = n.kind
            {
                return match (follow_safe_area, direct) {
                    (true, true) => Area::Safe,
                    (true, false) => Area::InSafe,
                    _ => Area::Whole,
                };
            }
            direct = false;
            cur = n.parent;
        }
        Area::Whole
    }

    pub(crate) fn anchor_area(&self, id: NodeId) -> crate::Rect2 {
        self.areas().rect(self.area_of(id))
    }

    /// The node in a slot, if it is in the tree and what is stored for it is out
    /// of date.
    fn pending_at(&self, slot: u32) -> Option<(NodeId, &NodeData)> {
        let (id, n) = self.node_at(slot)?;
        (self.transforms.is_pending(slot, n) && self.order.is_in_tree(slot)).then_some((id, n))
    }

    /// Updates every cached global transform. Called automatically each step.
    pub fn update_transforms(&mut self) {
        let areas = self.areas();
        if areas != self.transforms.areas {
            self.transforms.areas = areas;
            self.place_branch(self.root, Area::Whole, areas, true);
        }
        // Parents first, so that no node is placed twice.
        let mut branches = std::mem::take(&mut self.transforms.branches);
        let mut leaves = std::mem::take(&mut self.transforms.leaves);
        let mut sorted = std::mem::take(&mut self.transforms.sorted);
        if std::mem::take(&mut self.transforms.has_grown) {
            leaves.retain(|&slot| {
                let node = self.node_at(slot);
                let is_leaf = node.is_none_or(|(_, n)| n.children.is_empty());
                if !is_leaf {
                    branches.push(slot);
                }
                is_leaf
            });
        }
        self.totals.add_nodes(branches.len() + leaves.len());
        for slot in branches.drain(..) {
            if self.pending_at(slot).is_some() {
                sorted.push((self.order.key(slot), slot));
            } else {
                self.touched.remove(slot, TRANSFORMS);
            }
        }
        sorted.sort_unstable();
        for (_, slot) in sorted.drain(..) {
            // Unless it was below one of the others.
            if let Some((id, n)) = self.node_at(slot)
                && self.touched.has(slot, TRANSFORMS)
            {
                self.place_branch(id, self.area_below(n.parent), areas, true);
            }
        }
        let mut placed = 0;
        for slot in leaves.drain(..) {
            if !self.touched.remove(slot, TRANSFORMS) {
                continue;
            }
            let Some((id, n)) = self.pending_at(slot) else {
                continue;
            };
            let parent = n.parent.and_then(|p| self.node(p));
            let (above, area) =
                parent.map_or((Affine2::IDENTITY, Area::Whole), |p| (p.global, p.below));
            if n.children.is_empty() {
                self.store_place(id, above, area, &areas, true);
                placed += 1;
            } else {
                // Not a leaf after all. That may cost time, but must not leave
                // the nodes below where they were.
                self.place_branch(id, area, areas, true);
            }
        }
        self.totals.add_nodes(placed);
        self.totals.add_transforms(placed);
        self.transforms.branches = branches;
        self.transforms.leaves = leaves;
        self.transforms.sorted = sorted;
        self.update_transforms_3d();
        #[cfg(test)]
        self.check_transforms();
        #[cfg(test)]
        self.check_transforms_3d();
    }

    /// Computes all global transforms anew and compares them with the stored ones.
    /// Only in unit tests: this is most of what a step of a debug build takes.
    #[cfg(test)]
    fn check_transforms(&self) {
        let (full, safe) = (self.viewport_rect(), self.viewport_safe_area());
        let mut stack = vec![(self.root, Affine2::IDENTITY, full)];
        while let Some((id, parent_global, area)) = stack.pop() {
            let Some(d) = self.node(id) else { continue };
            let global = match d.kind {
                NodeKind::CanvasLayer { .. } => d.local_affine(full),
                _ if d.kind.is_2d() => parent_global * d.local_affine(area),
                _ => Affine2::IDENTITY,
            };
            let path = || self.path_of(id);
            assert!(
                crate::transforms::is_same(d.global, global),
                "{}: {} is stored, not {global}",
                path(),
                d.global
            );
            let is_pending = self.transforms.is_pending(id.index, d);
            let is_touched = self.touched.has(id.index, TRANSFORMS);
            assert!(!is_pending && !is_touched, "{} is still pending", path());
            assert!(self.order.is_in_tree(id.index), "{} has no place", path());
            let child_area = match d.kind {
                NodeKind::CanvasLayer {
                    follow_safe_area: true,
                    ..
                } => safe,
                NodeKind::CanvasLayer { .. } => full,
                _ => crate::Rect2::new(Vec2::ZERO, area.size),
            };
            stack.extend(d.children.iter().map(|&c| (c, global, child_area)));
        }
    }

    // ------------------------------------------------------------------
    // Signals
    // ------------------------------------------------------------------

    /// Connects `signal` emitted by `source` to `method` on `target`'s script.
    pub fn connect(&mut self, source: NodeId, signal: &str, target: NodeId, method: &str) {
        let method = method.to_owned();
        self.connections
            .add(source, signal, Connection { target, method });
    }

    pub fn disconnect(&mut self, source: NodeId, signal: &str, target: NodeId, method: &str) {
        let method = method.to_owned();
        self.connections
            .remove(source, signal, &Connection { target, method });
    }

    pub fn is_connected(&self, source: NodeId, signal: &str, target: NodeId, method: &str) -> bool {
        self.connections
            .of_signal(source, signal)
            .any(|c| c.target == target && c.method == method)
    }

    /// Queues `signal` for every connected handler.
    pub fn emit_signal(&mut self, source: NodeId, signal: &str, args: impl Into<Vec<Variant>>) {
        let mut list = self.connections.of_signal(source, signal).peekable();
        if list.peek().is_none() {
            return;
        }
        let args = args.into();
        for c in list {
            self.signal_queue.push_back(PendingCall {
                target: c.target,
                method: c.method.clone(),
                args: args.clone(),
                edited: None,
            });
        }
    }

    /// Emits `item_edited` of a `Tree`. Like Godot's it has no arguments, so
    /// `Tree::edited` names the cell while each of these is delivered.
    pub(crate) fn emit_item_edited(&mut self, source: NodeId, cell: (crate::TreeItemId, usize)) {
        let before = self.signal_queue.len();
        self.emit_signal(source, "item_edited", []);
        for call in self.signal_queue.iter_mut().skip(before) {
            call.edited = Some((source, cell));
        }
    }

    fn set_reported_edit(&mut self, id: NodeId, cell: Option<(crate::TreeItemId, usize)>) {
        if let Some(t) = self.tree_view_mut(id) {
            t.reported_edit = cell;
        }
    }

    /// Queues a call to `method` on `target`'s script, delivered like a signal.
    pub fn call_deferred(&mut self, target: NodeId, method: &str, args: Vec<Variant>) {
        self.queue_call(target, method, args);
    }

    pub(crate) fn queue_call(&mut self, target: NodeId, method: &str, args: Vec<Variant>) {
        self.signal_queue.push_back(PendingCall {
            target,
            method: method.to_owned(),
            args,
            edited: None,
        });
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
            if let Some((tree, cell)) = call.edited {
                self.set_reported_edit(tree, Some(cell));
            }
            self.call_script(call.target, |script, ctx| {
                script.on_signal(ctx, &call.method, &call.args)
            });
            if let Some((tree, _)) = call.edited {
                self.set_reported_edit(tree, None);
            }
        }
    }

    // ------------------------------------------------------------------
    // Game loop
    // ------------------------------------------------------------------

    /// Runs `f` with the node's script detached, then re-attaches it.
    pub(crate) fn call_script(&mut self, id: NodeId, f: impl FnOnce(&mut dyn Script, &mut Ctx)) {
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
                if matches!(
                    node.kind,
                    NodeKind::AudioStreamPlayer { autoplay: true, .. }
                ) {
                    self.play_audio(id);
                }
                self.call_script(id, |s, ctx| s.ready(ctx));
            }
        }
    }

    /// The nodes of some kinds that are processed.
    fn active_nodes(&self, kinds: impl Into<Kinds>) -> Vec<NodeId> {
        self.nodes_of(kinds)
            .iter()
            .copied()
            .filter(|&id| {
                self.node(id)
                    .is_some_and(|n| n.processing && n.is_ready && !n.queued_for_free)
            })
            .collect()
    }

    /// One fixed-rate physics step: scripts, transforms, area overlaps.
    pub fn physics_step(&mut self, delta: f32) {
        self.input.in_physics = true;
        self.finish_freeing();
        self.flush_ready();
        self.update_transforms();
        self.measure_body_motion(delta);
        self.measure_body_motion_3d(delta);
        // Touch controls press their actions before the first physics tick of
        // the frame, so `physics_process` sees them without a frame of delay.
        if !self.touch_controls_done {
            self.update_touch_controls();
            self.touch_controls_done = true;
        }
        // Like Godot, rays update before `physics_process` reads them.
        self.update_raycasts();
        self.update_animation_players(crate::AnimationProcess::Physics, delta);
        self.update_animation_trees(crate::AnimationProcess::Physics, delta);
        self.run_scripts(|s, ctx| s.physics_process(ctx, delta));
        self.flush_signals();
        self.update_navigation(delta);
        self.flush_signals();
        self.update_path_follows();
        self.update_transforms();
        self.step_rigid_bodies(delta);
        self.step_rigid_bodies_3d(delta);
        self.update_transforms();
        self.detect_overlaps();
        self.flush_signals();
        self.flush_ready();
        self.flush_free();
        self.input.in_physics = false;
        self.input.end_physics_step();
    }

    /// One rendered frame: timers and `process` callbacks.
    pub fn process_step(&mut self, delta: f32) {
        self.debug.record_frame(delta);
        self.handle_debug_hotkeys();
        self.finish_freeing();
        self.flush_ready();
        self.update_themes();
        self.update_timers(delta);
        self.update_animations(delta);
        self.update_particles(delta);
        self.update_option_buttons();
        self.update_tab_containers();
        self.update_item_lists();
        self.update_trees();
        self.update_text_edit_mouse(delta);
        self.update_rich_texts(delta);
        self.update_scroll_containers(delta);
        self.update_line_edits();
        self.update_tree_editor();
        self.update_text_edits();
        self.update_buttons();
        self.update_sliders();
        self.update_focus();
        if !self.touch_controls_done {
            self.update_touch_controls();
        }
        self.touch_controls_done = false;
        self.update_animation_players(crate::AnimationProcess::Idle, delta);
        self.update_animation_trees(crate::AnimationProcess::Idle, delta);
        self.flush_signals();
        self.run_scripts(|s, ctx| s.process(ctx, delta));
        // Like Godot, tweens advance after the nodes' `process`.
        self.update_tweens(delta);
        self.flush_signals();
        self.flush_ready();
        self.flush_free();
        self.update_layout();
        self.update_path_follows();
        self.update_transforms();
        self.update_cameras(delta);
        self.update_audio_2d();
        self.time += delta as f64;
    }

    pub(crate) fn flush_free(&mut self) {
        let outer = std::mem::replace(&mut self.flushing, true);
        while !self.free_queue.is_empty() {
            for id in std::mem::take(&mut self.free_queue) {
                self.free_now(id);
            }
        }
        self.finish_freeing();
        self.flushing = outer;
    }

    fn free_now(&mut self, id: NodeId) {
        if !self.is_alive(id) {
            return;
        }
        let subtree = self.subtree(id);
        // exit_tree: children before parents.
        let mut called = false;
        for &n in subtree.iter().rev() {
            if self.script(n).is_some() {
                self.call_script(n, |s, ctx| s.exit_tree(ctx));
                called = true;
            }
        }
        for &n in &subtree {
            if let Some(NodeKind::AudioStreamPlayer { playing: true, .. }) =
                self.node(n).map(|d| &d.kind)
            {
                self.audio.push(crate::AudioCommand::Stop { player: n });
            }
        }
        if called {
            self.sort_out_moved(id, &subtree);
        }
        self.leave_parent(id);
        self.freeing = true;
        for n in subtree {
            if !self.is_alive(n) {
                continue; // `exit_tree` ran a step, which freed it.
            }
            self.take_out(n);
            self.transforms_3d.free(n.index);
            self.connections.free(n);
            let slot = &mut self.slots[n.index as usize];
            slot.node = None;
            slot.script = None;
            slot.generation = slot.generation.wrapping_add(1);
            self.free_slots.push(n.index);
        }
    }

    /// `exit_tree` moved or added nodes while `subtree`, the nodes below `id`,
    /// is being freed: that goes on, wherever they are now, and new nodes
    /// below them stay alive outside the tree.
    fn sort_out_moved(&mut self, id: NodeId, subtree: &[NodeId]) {
        let freed: HashSet<NodeId> = subtree.iter().copied().collect();
        for &n in subtree {
            let Some(node) = self.node(n) else { continue };
            let children = node.children().iter().copied();
            let strangers: Vec<_> = children.filter(|c| !freed.contains(c)).collect();
            if n != id && node.parent.is_some_and(|p| !freed.contains(&p)) {
                self.leave_parent(n);
            }
            for s in strangers {
                for m in self.subtree(s) {
                    self.take_out(m);
                    if !self.order.has_room_outside() {
                        self.make_room();
                    }
                    self.order.insert_outside(m.index);
                }
            }
        }
    }

    /// Tells the parent of `id` that it is being freed.
    fn leave_parent(&mut self, id: NodeId) {
        self.forget_name(id);
        let Some(parent) = self.node(id).and_then(|n| n.parent) else {
            return;
        };
        if let Some(p) = self.untouched_mut(parent) {
            let is_first = p.freed_children.is_none();
            p.freed_children.get_or_insert_default().freed(id);
            if is_first {
                self.bereft.push(parent);
            }
        }
    }

    /// `id` is about to leave its parent: its name is free again.
    fn forget_name(&mut self, id: NodeId) {
        let parent = self.node(id).and_then(|n| n.parent);
        if let Some(p) = parent.filter(|&p| self.is_alive(p)) {
            self.names.get_mut().removed(&self.order, p, id);
        }
    }

    /// Removes freed nodes from where they are still mentioned, all at once.
    /// Steps begin with it too, since `exit_tree` may run one.
    fn finish_freeing(&mut self) {
        if !std::mem::take(&mut self.freeing) {
            return;
        }
        for parent in std::mem::take(&mut self.bereft) {
            let Some(p) = self.untouched_mut(parent) else {
                continue;
            };
            if let Some(freed) = p.freed_children.take() {
                let (children, looked) = freed.finish(std::mem::take(&mut p.children));
                p.children = children;
                self.totals.add_nodes(looked);
            }
        }
        self.connections.finish();
        let (mut areas, mut bodies) = (
            std::mem::take(&mut self.overlaps),
            std::mem::take(&mut self.body_overlaps),
        );
        areas.retain(|&(a, b)| self.is_alive(a) && self.is_alive(b));
        bodies.retain(|&(a, b)| self.is_alive(a) && self.is_alive(b));
        (self.overlaps, self.body_overlaps) = (areas, bodies);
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
        for id in self.active_nodes(Tag::Timer) {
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

    /// The pairs of areas that overlap, and of areas with the bodies in them.
    /// Only for right after an update: own shapes and tiles are taken from where
    /// that has stored their nodes.
    fn find_overlaps(&self) -> (Pairs, Pairs) {
        let (mut areas_now, mut bodies_now) = (HashSet::new(), HashSet::new());
        let tile_maps = self.nodes_of(Tag::TileMapLayer);
        let maps: Vec<_> = tile_maps
            .iter()
            .filter_map(|&id| self.node(id).map(|n| (id, n)))
            .filter_map(|(id, n)| match &n.kind {
                NodeKind::TileMapLayer(t) if t.collision_enabled => Some((id, t, n.global)),
                _ => None,
            })
            .collect();
        // What is below a layer in the safe area is stored elsewhere than
        // `global_transform` and the boxes have it.
        let is_elsewhere = self.areas().has_insets()
            && self.nodes_of(Tag::CanvasLayer).iter().any(|&id| {
                let parent = self.node(id).and_then(|n| n.parent);
                self.area_below(parent) != Area::Whole
            });

        let shape_of = |found: &Found| -> Option<WorldShape> {
            if let Some(polygon) = found.polygon {
                return self.polygon_piece(polygon, found.piece);
            }
            let n = self.node(found.collider)?;
            let shape = match &n.kind {
                NodeKind::Area2D { shape, .. } | NodeKind::StaticBody2D { shape, .. } => *shape,
                NodeKind::CharacterBody2D(b) => b.shape,
                NodeKind::RigidBody2D(b) => b.shape,
                _ => return None,
            };
            Some(WorldShape::new(shape, &n.global)).filter(|s| !s.is_empty())
        };
        // Of two shapes, the first one asks the other: tiles come first, then the
        // own shapes of all nodes, then the pieces of polygons.
        let place = |found: &Found| (found.polygon.is_some(), self.rank_of(found));

        let mut tested = 0;
        for &a in self.nodes_of(Tag::Area2D).iter() {
            let Some(&NodeKind::Area2D {
                monitoring: true,
                collision_layer,
                collision_mask,
                ..
            }) = self.active(a)
            else {
                continue;
            };
            let own = Found {
                collider: a,
                polygon: None,
                piece: 0,
            };
            let mut parts = vec![own];
            for &c in self.node(a).map_or(&[][..], |n| n.children()) {
                let count = self.enabled_polygon(c).map_or(0, |p| p.pieces().len());
                parts.extend((0..count as u32).map(|piece| Found {
                    polygon: Some(c),
                    piece,
                    ..own
                }));
            }
            for part in &parts {
                let Some(shape) = shape_of(part) else {
                    continue;
                };
                let reach = shape.overlap_reach();
                let misses = |b: &Bounds| !is_elsewhere && reach.is_apart(b);
                let own_place = place(part);
                for (id, map, g) in &maps {
                    if collision_mask & map.collision_layer != 0 {
                        self.tiles_near((*id, map, g), misses, |_, _, tile| {
                            tested += 1;
                            if tile.overlaps(&shape) {
                                bodies_now.insert((a, *id));
                            }
                        });
                    }
                }
                self.near(misses, |found| {
                    let b = found.collider;
                    if a == b {
                        return;
                    }
                    let is_first = own_place < place(&found);
                    // Layer and mask; bodies look for nothing.
                    let (is_area, layer, mask) = match self.active(b) {
                        Some(&NodeKind::Area2D {
                            monitoring: true,
                            collision_layer,
                            collision_mask,
                            ..
                        }) => (true, collision_layer, collision_mask),
                        Some(NodeKind::StaticBody2D {
                            collision_layer, ..
                        }) => (false, *collision_layer, 0),
                        Some(NodeKind::CharacterBody2D(b)) => (false, b.collision_layer, 0),
                        Some(NodeKind::RigidBody2D(b)) => (false, b.collision_layer, 0),
                        _ => return,
                    };
                    // The other area finds this one, too; once is enough.
                    let fits = collision_mask & layer != 0 || mask & collision_layer != 0;
                    if !fits || is_area && !is_first {
                        return;
                    }
                    let Some(other) = shape_of(&found) else {
                        return;
                    };
                    tested += 1;
                    let (first, second) = match is_first {
                        true => (&shape, &other),
                        false => (&other, &shape),
                    };
                    if !first.overlaps(second) {
                        return;
                    }
                    if is_area {
                        areas_now.insert(ordered(a, b));
                    } else {
                        bodies_now.insert((a, b));
                    }
                });
            }
        }
        self.totals.add_pairs(tested);
        (areas_now, bodies_now)
    }

    fn detect_overlaps(&mut self) {
        let (areas_now, bodies_now) = self.find_overlaps();
        #[cfg(test)]
        self.check_answer(|| {
            let (areas, bodies) = self.find_overlaps();
            assert!(areas == areas_now && bodies == bodies_now);
        });

        let sorted = |set: Vec<(NodeId, NodeId)>| {
            let mut v = set;
            v.sort();
            v
        };
        // Deterministic signal order regardless of hash iteration order.
        for (a, b) in sorted(areas_now.difference(&self.overlaps).copied().collect()) {
            self.emit_signal(a, "area_entered", [Variant::Node(b)]);
            self.emit_signal(b, "area_entered", [Variant::Node(a)]);
        }
        for (a, b) in sorted(self.overlaps.difference(&areas_now).copied().collect()) {
            self.emit_signal(a, "area_exited", [Variant::Node(b)]);
            self.emit_signal(b, "area_exited", [Variant::Node(a)]);
        }
        for (area, body) in sorted(
            bodies_now
                .difference(&self.body_overlaps)
                .copied()
                .collect(),
        ) {
            self.emit_signal(area, "body_entered", [Variant::Node(body)]);
        }
        for (area, body) in sorted(
            self.body_overlaps
                .difference(&bodies_now)
                .copied()
                .collect(),
        ) {
            self.emit_signal(area, "body_exited", [Variant::Node(body)]);
        }
        self.overlaps = areas_now;
        self.body_overlaps = bodies_now;
    }

    /// Bodies currently inside `area`.
    pub fn get_overlapping_bodies(&self, area: NodeId) -> Vec<NodeId> {
        let mut out: Vec<NodeId> = self
            .body_overlaps
            .iter()
            .filter(|(a, _)| *a == area)
            .map(|(_, b)| *b)
            .filter(|&b| self.is_alive(area) && self.is_alive(b))
            .collect();
        out.sort();
        out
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
            .filter(|&b| self.is_alive(area) && self.is_alive(b))
            .collect();
        out.sort();
        out
    }

    // ------------------------------------------------------------------
    // Rendering
    // ------------------------------------------------------------------

    /// The active camera, if any: the first `Camera2D` with `current == true` in tree order.
    pub fn current_camera(&self) -> Option<NodeId> {
        self.nodes_of(Tag::Camera2D).iter().copied().find(|&id| {
            matches!(self.node(id).map(|n| &n.kind), Some(NodeKind::Camera2D(c)) if c.current)
        })
    }

    /// Borrows a `Camera2D`'s settings.
    pub fn camera_mut(&mut self, id: NodeId) -> Option<&mut crate::Camera> {
        match self.node_mut(id).map(|n| &mut n.kind) {
            Some(NodeKind::Camera2D(c)) => Some(c),
            _ => None,
        }
    }

    /// Shakes the current camera by up to `strength` pixels for `duration` seconds.
    pub fn shake_camera(&mut self, strength: f32, duration: f32) {
        if let Some(id) = self.current_camera()
            && let Some(c) = self.camera_mut(id)
        {
            c.shake(strength, duration);
        }
    }

    fn update_cameras(&mut self, delta: f32) {
        let current = self.current_camera();
        if current != self.last_camera {
            // A newly activated camera starts at its target instead of gliding in.
            if let Some(c) = current.and_then(|id| self.camera_mut(id)) {
                c.reset_smoothing();
            }
            self.last_camera = current;
        }
        let Some(id) = current else { return };
        let target = self
            .node(id)
            .map(|n| n.global.translation)
            .unwrap_or_default();
        let viewport = self.viewport_size;
        if let Some(c) = self.camera_mut(id) {
            c.update(target, viewport, delta);
        }
    }

    fn camera_view(&self) -> (Vec2, Vec2) {
        if let Some(view) = self.canvas_view {
            return (view.center, Vec2::splat(view.zoom));
        }
        let cam = self.current_camera().and_then(|id| self.node(id));
        match cam.map(|n| (&n.kind, n.global.translation)) {
            Some((NodeKind::Camera2D(c), pos)) => (
                c.screen_center().unwrap_or(pos + c.offset),
                c.zoom.max(Vec2::splat(1e-4)),
            ),
            // No camera: world origin is the top-left corner of the window, like Godot.
            _ => (self.viewport_size * 0.5, Vec2::ONE),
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

    /// Applies themes, lays out containers, places path followers and updates
    /// transforms, and removes nodes queued for it, without running anything:
    /// no scripts, timers, animations or physics. For scenes that are only
    /// shown, with [`Self::draw_scene`].
    pub fn refresh(&mut self) {
        self.flush_free();
        self.update_themes();
        self.update_layout();
        self.update_path_follows();
        self.update_transforms();
    }

    /// Draws another scene into `texture`, for example of a `Sprite2D`, which
    /// keeps the picture until it is drawn again. Nothing of the scene runs or
    /// acts here, and this one's camera and lights do not affect the picture.
    /// The texture (one of `self.textures`) takes the picture's size.
    ///
    /// Pictures of still other scenes in that scene are not drawn.
    /// In browsers with WebGPU, 3D shadows and normal maps are missing from the
    /// first few pictures: there, draw a 3D scene that stays as it is for a
    /// second instead of once.
    pub fn draw_scene(
        &mut self,
        texture: crate::TextureId,
        scene: &mut SceneTree,
        view: crate::CanvasView,
    ) {
        let list = scene.draw_list_in(view);
        let mut uploads = scene.textures.take_pending();
        // This tree changes only from here on, so a panic above does it no harm.
        let source = scene.source;
        if let Some(i) = self
            .scene_textures
            .iter()
            .position(|s| s.texture == texture)
        {
            // Never drawn, but what it would have uploaded is still needed.
            let old = self.scene_textures.remove(i);
            if old.source == source {
                let superseded = |id| uploads.iter().any(|u| u.id == id);
                let mut all = old.uploads;
                all.retain(|u| !superseded(u.id));
                all.append(&mut uploads);
                uploads = all;
            }
        }
        let size = (view.size * view.scale).round().max(Vec2::ONE);
        let size = (size.x as u32, size.y as u32);
        self.textures.set_size(texture, size.0, size.1);
        self.scene_textures.push(crate::SceneTexture {
            texture,
            size,
            source,
            list,
            uploads,
        });
    }

    /// Like [`Self::draw_list`], for a chosen part of the scene rather than
    /// what its camera shows in the window. Canvas layers move and zoom with
    /// the world.
    pub fn draw_list_in(&mut self, view: crate::CanvasView) -> DrawList {
        let window = (self.viewport_size, self.stretch);
        self.viewport_size = view.size;
        self.stretch = crate::ContentScale::default().compute(view.size * view.scale, view.scale);
        self.canvas_view = Some(view);
        let mut list = self.draw_list();
        self.canvas_view = None;
        (self.viewport_size, self.stretch) = window;
        let to_picture = view.transform();
        for item in list.items.iter_mut().filter(|i| i.screen_space) {
            item.transform = to_picture * item.transform;
            if let Some([left, top, right, bottom]) = item.clip {
                let a = to_picture.transform_point2(Vec2::new(left, top));
                let b = to_picture.transform_point2(Vec2::new(right, bottom));
                item.clip = Some([a.x, a.y, b.x, b.y]);
            }
        }
        list
    }

    /// Builds the list of quads to draw this frame, sorted back to front.
    ///
    /// Takes `&mut self` because text glyphs are rasterized into the font
    /// atlas the first time they are drawn.
    pub fn draw_list(&mut self) -> DrawList {
        self.update_themes();
        self.fonts.begin_frame();
        #[derive(Clone, Copy)]
        struct Ctx2 {
            z: i32,
            layer: i32,
            screen: bool,
            /// Clip rectangle in viewport coordinates (inside a ScrollContainer).
            clip: Option<[f32; 4]>,
            /// The node's material (its own, or its parent's with `use_parent_material`).
            material: crate::MaterialId,
        }
        struct TextJob {
            order: usize,
            global: Affine2,
            ctx: Ctx2,
            text: String,
            font: crate::FontId,
            size: f32,
            color: Color,
            align: crate::HAlign,
            /// Center the text vertically inside a box of this size (buttons);
            /// horizontally by `align`, `inset` from the left or right edge.
            center_in: Option<Vec2>,
            inset: f32,
        }

        let (camera_center, camera_zoom) = self.camera_view();
        // Polygons are triangulated once and again only when they change;
        // paths are baked (the F4 overlay draws them).
        for &id in self
            .nodes_of([Tag::Polygon2D, Tag::Path2D, Tag::Tree])
            .iter()
        {
            match self.node_mut(id).map(|n| &mut n.kind) {
                Some(NodeKind::Polygon2D(p)) => {
                    p.triangles();
                }
                Some(NodeKind::Path2D(c)) => {
                    c.baked_points();
                }
                Some(NodeKind::Tree(_)) => self.measure_tree(id),
                _ => {}
            }
        }
        // Line edits (also those in trees) need the font to find their visible text and caret.
        let line_views: std::collections::HashMap<NodeId, crate::ui::LineView> = self
            .nodes_of([Tag::LineEdit, Tag::Tree])
            .iter()
            .filter_map(|&id| Some((id, self.line_edit_view(id)?)))
            .collect();
        // (sort key, item). The key is (layer, z, tree order) so ties keep tree order.
        let mut items: Vec<((i32, i32, usize), DrawItem)> = Vec::new();
        let mut texts = Vec::new();
        // Rich text labels: laid out after the walk, which only reads the tree.
        let mut rich_jobs: Vec<(NodeId, usize, Affine2, Ctx2)> = Vec::new();
        // The same for the insides of text edits.
        let mut text_edit_jobs: Vec<(NodeId, usize, Affine2, Ctx2)> = Vec::new();
        let mut found_3d = crate::render_3d::Found3D::default();
        let mut order = 0usize;
        // (node, context, after its children): the last is a marker that
        // comes back to a scroll container to draw its bars on top.
        let mut stack = vec![(
            self.root,
            Ctx2 {
                z: 0,
                layer: 0,
                screen: false,
                clip: None,
                material: crate::MaterialId::NONE,
            },
            false,
        )];
        let viewport = self.viewport_size();
        let to_viewport = |p: Vec2, screen: bool| {
            if screen {
                p
            } else {
                (p - camera_center) * camera_zoom + viewport * 0.5
            }
        };
        let mut visited = 0;
        while let Some((id, parent, after_children)) = stack.pop() {
            visited += 1;
            let Some(n) = self.node(id) else { continue };
            if !n.visible || n.queued_for_free {
                continue;
            }
            order += 1;
            if after_children {
                if let NodeKind::Container(c) = &n.kind {
                    for axis in 0..2 {
                        let Some(((tp, ts), (gp, gs))) = c.bar_rects(axis) else {
                            continue;
                        };
                        for (pos, size, color) in [
                            (tp, ts, Color::rgba(1.0, 1.0, 1.0, 0.08)),
                            (gp, gs, Color::rgba(1.0, 1.0, 1.0, 0.45)),
                        ] {
                            // Thinner than its track, centered in it.
                            let inset = if axis == 0 {
                                Vec2::new(0.0, 2.0)
                            } else {
                                Vec2::new(2.0, 0.0)
                            };
                            items.push((
                                (parent.layer, parent.z, order),
                                DrawItem {
                                    transform: n.global
                                        * Affine2::from_scale_angle_translation(
                                            size - inset * 2.0,
                                            0.0,
                                            pos + inset,
                                        ),
                                    color,
                                    texture: crate::TextureId::WHITE,
                                    shape: DrawShape::Rect,
                                    uv: [0.0, 0.0, 1.0, 1.0],
                                    z: parent.z,
                                    layer: parent.layer,
                                    screen_space: parent.screen,
                                    clip: parent.clip,
                                    material: crate::MaterialId::NONE,
                                },
                            ));
                        }
                    }
                }
                continue;
            }
            let ctx = match n.kind {
                // A CanvasLayer starts a fresh screen-space context.
                NodeKind::CanvasLayer { layer, .. } => Ctx2 {
                    z: 0,
                    layer,
                    screen: true,
                    clip: None,
                    material: crate::MaterialId::NONE,
                },
                _ => Ctx2 {
                    z: parent.z.saturating_add(n.z_index),
                    material: if n.use_parent_material {
                        parent.material
                    } else {
                        n.material
                    },
                    ..parent
                },
            };
            let quad = |size: Vec2, offset: Vec2| {
                n.global * Affine2::from_scale_angle_translation(size, 0.0, offset)
            };
            let item = |transform, color, texture, shape, uv| DrawItem {
                transform,
                color,
                texture,
                shape,
                uv,
                z: ctx.z,
                layer: ctx.layer,
                screen_space: ctx.screen,
                clip: ctx.clip,
                material: ctx.material,
            };
            // A style box's quads (rounded corners, border, shadow).
            let styled_tinted = |sb: &crate::StyleBox, size: Vec2, offset: Vec2, tint: Color| {
                sb.quads(size, offset, tint)
                    .into_iter()
                    .map(|(s, o, c, shape, params)| {
                        item(quad(s, o), c, crate::TextureId::WHITE, shape, params)
                    })
                    .collect::<Vec<DrawItem>>()
            };
            let styled = |sb: &crate::StyleBox, size: Vec2, offset: Vec2| -> Vec<DrawItem> {
                sb.quads(size, offset, Color::WHITE)
                    .into_iter()
                    .map(|(s, o, c, shape, params)| {
                        item(quad(s, o), c, crate::TextureId::WHITE, shape, params)
                    })
                    .collect()
            };
            // A focus ring that follows a rounded box.
            let focus_ring = |sb: &crate::StyleBox, size: Vec2| -> Vec<DrawItem> {
                let ring = crate::StyleBox::empty()
                    .with_corner_radius(sb.corner_radius + 3.0)
                    .with_border(2.0, FOCUS_COLOR);
                styled(&ring, size + Vec2::splat(6.0), Vec2::splat(-3.0))
            };
            let drawn = match &n.kind {
                NodeKind::Sprite2D {
                    texture,
                    size,
                    modulate,
                    centered,
                    uv_rect,
                } => Some(item(
                    quad(*size, if *centered { -*size * 0.5 } else { Vec2::ZERO }),
                    *modulate,
                    *texture,
                    DrawShape::Rect,
                    *uv_rect,
                )),
                NodeKind::AnimatedSprite2D(s) => Some(item(
                    quad(
                        s.size,
                        if s.centered {
                            -s.size * 0.5
                        } else {
                            Vec2::ZERO
                        },
                    ),
                    s.modulate,
                    s.texture,
                    DrawShape::Rect,
                    s.frame_uv(),
                )),
                NodeKind::ColorRect { size, color } => Some(item(
                    quad(*size, Vec2::ZERO),
                    *color,
                    crate::TextureId::WHITE,
                    DrawShape::Rect,
                    [0.0, 0.0, 1.0, 1.0],
                )),
                NodeKind::Circle2D { radius, color } => Some(item(
                    quad(Vec2::splat(radius * 2.0), Vec2::splat(-radius)),
                    *color,
                    crate::TextureId::WHITE,
                    DrawShape::Circle,
                    [0.0, 0.0, 1.0, 1.0],
                )),
                NodeKind::Label {
                    text,
                    font,
                    font_size,
                    color,
                    align,
                } => {
                    texts.push(TextJob {
                        order,
                        global: n.global,
                        ctx: Ctx2 { ..ctx },
                        text: text.clone(),
                        font: *font,
                        size: *font_size,
                        color: *color,
                        align: *align,
                        center_in: None,
                        inset: 0.0,
                    });
                    None
                }
                NodeKind::TileMapLayer(t) => {
                    let ts = &t.tile_set;
                    let size = t.tile_size();
                    // Only draw cells inside the visible rectangle.
                    let (vmin, vmax) = if ctx.screen && self.canvas_view.is_none() {
                        (Vec2::ZERO, self.viewport_size)
                    } else {
                        let half = self.viewport_size * 0.5 / camera_zoom;
                        (camera_center - half, camera_center + half)
                    };
                    let inv = n.global.inverse();
                    let corners = [
                        vmin,
                        Vec2::new(vmax.x, vmin.y),
                        Vec2::new(vmin.x, vmax.y),
                        vmax,
                    ]
                    .map(|p| inv.transform_point2(p));
                    let lo = corners.iter().fold(Vec2::INFINITY, |a, p| a.min(*p));
                    let hi = corners.iter().fold(Vec2::NEG_INFINITY, |a, p| a.max(*p));
                    let (c0, c1) = (t.local_to_map(lo), t.local_to_map(hi));
                    let span = |a: i32, b: i32| i64::from(b) - i64::from(a) + 1;
                    let visible_area = span(c0.0, c1.0).saturating_mul(span(c0.1, c1.1));
                    let mut cells: Vec<(crate::Cell, crate::AtlasCoords)> =
                        if visible_area <= t.cell_count() as i64 * 2 {
                            (c0.1..=c1.1)
                                .flat_map(|y| (c0.0..=c1.0).map(move |x| (x, y)))
                                .filter_map(|c| t.get_cell(c).map(|a| (c, a)))
                                .collect()
                        } else {
                            t.used_cells()
                                .into_iter()
                                .filter(|&(x, y)| x >= c0.0 && x <= c1.0 && y >= c0.1 && y <= c1.1)
                                .filter_map(|c| t.get_cell(c).map(|a| (c, a)))
                                .collect()
                        };
                    cells.sort_by_key(|&((x, y), _)| (y, x));
                    let seed = ((id.index as u64) << 32) | id.generation as u64;
                    for ((x, y), atlas) in cells {
                        let atlas = if ts.animations.is_empty() {
                            atlas
                        } else {
                            t.cell_frame_atlas((x, y), self.time, seed).unwrap_or(atlas)
                        };
                        let offset = Vec2::new(x as f32 * size.x, y as f32 * size.y);
                        items.push((
                            (ctx.layer, ctx.z, order),
                            item(
                                quad(size, offset),
                                t.modulate,
                                ts.texture,
                                DrawShape::Rect,
                                ts.uv(atlas),
                            ),
                        ));
                    }
                    None
                }
                NodeKind::CpuParticles2D(p) => {
                    let (texture, shape) = match p.texture {
                        Some(t) => (t, DrawShape::Rect),
                        None => (crate::TextureId::WHITE, DrawShape::Circle),
                    };
                    for (transform, color) in p.quads(&n.global) {
                        items.push((
                            (ctx.layer, ctx.z, order),
                            item(transform, color, texture, shape, [0.0, 0.0, 1.0, 1.0]),
                        ));
                    }
                    None
                }
                NodeKind::TouchScreenButton(b) => {
                    if !self.touch_control_visible(b.visibility) {
                        None
                    } else {
                        let (min, size) = b.bounds();
                        if !b.text.is_empty() {
                            texts.push(TextJob {
                                order,
                                global: n.global * Affine2::from_translation(min),
                                ctx: Ctx2 { ..ctx },
                                text: b.text.clone(),
                                font: b.font,
                                size: b.font_size,
                                color: b.text_color,
                                align: crate::HAlign::Center,
                                center_in: Some(size),
                                inset: 0.0,
                            });
                        }
                        let texture = if b.is_pressed() {
                            b.texture_pressed.or(b.texture)
                        } else {
                            b.texture
                        };
                        let shape = match (texture, b.shape) {
                            (None, crate::Shape2D::Circle { .. }) => DrawShape::Circle,
                            _ => DrawShape::Rect,
                        };
                        let color = match (texture, b.is_pressed()) {
                            (Some(_), _) => Color::WHITE,
                            (None, true) => b.pressed_color,
                            (None, false) => b.color,
                        };
                        Some(item(
                            quad(size, min),
                            color,
                            texture.unwrap_or(crate::TextureId::WHITE),
                            shape,
                            [0.0, 0.0, 1.0, 1.0],
                        ))
                    }
                }
                NodeKind::TouchJoystick(j) => {
                    if !self.touch_control_visible(j.visibility) {
                        None
                    } else {
                        items.push((
                            (ctx.layer, ctx.z, order),
                            item(
                                quad(Vec2::splat(j.radius * 2.0), Vec2::splat(-j.radius)),
                                j.base_color,
                                crate::TextureId::WHITE,
                                DrawShape::Circle,
                                [0.0, 0.0, 1.0, 1.0],
                            ),
                        ));
                        let k = j.knob_radius;
                        Some(item(
                            quad(Vec2::splat(k * 2.0), j.knob_offset() - Vec2::splat(k)),
                            j.knob_color,
                            crate::TextureId::WHITE,
                            DrawShape::Circle,
                            [0.0, 0.0, 1.0, 1.0],
                        ))
                    }
                }
                NodeKind::Container(c) if c.kind == crate::ContainerKind::Tabs => {
                    let key = (ctx.layer, ctx.z, order);
                    let bar = c.tab_bar_height();
                    let rect = |size: Vec2, offset: Vec2, color: Color| {
                        item(
                            quad(size, offset),
                            color,
                            crate::TextureId::WHITE,
                            DrawShape::Rect,
                            [0.0, 0.0, 1.0, 1.0],
                        )
                    };
                    if c.color.is_some() || !c.stylebox.is_plain() {
                        let tl = c.top_left() + Vec2::new(0.0, bar);
                        let sb = c.stylebox.filled(c.color.unwrap_or(Color::TRANSPARENT));
                        for d in styled(&sb, c.size() - Vec2::new(0.0, bar), tl) {
                            items.push((key, d));
                        }
                    }
                    if c.tabs_visible {
                        let titles = self.tab_titles(id);
                        for (i, title) in titles.into_iter().enumerate() {
                            let Some((pos, size)) = c.tab_rect(i) else {
                                continue;
                            };
                            let current = i as i32 == c.current_tab;
                            let color = if current {
                                c.tab_selected_color
                            } else if i as i32 == c.tab_hovered {
                                c.tab_hover_color
                            } else {
                                c.tab_color
                            };
                            items.push((key, rect(size, pos, color)));
                            if current && self.focused == Some(id) {
                                let mut push = |s: Vec2, off: Vec2, col: Color, sh: DrawShape| {
                                    items.push((
                                        key,
                                        item(
                                            quad(s, off + pos),
                                            col,
                                            crate::TextureId::WHITE,
                                            sh,
                                            [0.0, 0.0, 1.0, 1.0],
                                        ),
                                    ));
                                };
                                outline(&mut push, size, 2.0, FOCUS_COLOR);
                            }
                            texts.push(TextJob {
                                order,
                                global: n.global * Affine2::from_translation(pos),
                                ctx: Ctx2 { ..ctx },
                                text: title,
                                font: c.tab_font,
                                size: c.tab_font_size,
                                color: if current {
                                    c.tab_font_selected_color
                                } else {
                                    c.tab_font_color
                                },
                                align: crate::HAlign::Center,
                                center_in: Some(size),
                                inset: 0.0,
                            });
                        }
                    }
                    None
                }
                NodeKind::Container(c) => {
                    if c.color.is_some() || !c.stylebox.is_plain() {
                        let sb = c.stylebox.filled(c.color.unwrap_or(Color::TRANSPARENT));
                        for d in styled(&sb, c.size(), c.top_left()) {
                            items.push(((ctx.layer, ctx.z, order), d));
                        }
                    }
                    None
                }
                NodeKind::RichTextLabel(l) => {
                    // Clipped to its rectangle unless it grows to fit its text.
                    let mut job_ctx = ctx;
                    if !l.fit_content {
                        let a = to_viewport(n.global.transform_point2(Vec2::ZERO), ctx.screen);
                        let b = to_viewport(n.global.transform_point2(l.size), ctx.screen);
                        let mut r = [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)];
                        if let Some(p) = ctx.clip {
                            r = [
                                r[0].max(p[0]),
                                r[1].max(p[1]),
                                r[2].min(p[2]),
                                r[3].min(p[3]),
                            ];
                        }
                        job_ctx.clip = Some(r);
                    }
                    rich_jobs.push((id, order, n.global, job_ctx));
                    None
                }
                NodeKind::ItemList(l) => {
                    let key = (ctx.layer, ctx.z, order);
                    // Items and their text are clipped to the list.
                    let a = to_viewport(n.global.transform_point2(Vec2::ZERO), ctx.screen);
                    let b = to_viewport(n.global.transform_point2(l.size), ctx.screen);
                    let mut r = [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)];
                    if let Some(p) = ctx.clip {
                        r = [
                            r[0].max(p[0]),
                            r[1].max(p[1]),
                            r[2].min(p[2]),
                            r[3].min(p[3]),
                        ];
                    }
                    let inner = Ctx2 {
                        clip: Some(r),
                        ..ctx
                    };
                    let clipped = |size: Vec2, offset: Vec2, color: Color| DrawItem {
                        clip: inner.clip,
                        ..item(
                            quad(size, offset),
                            color,
                            crate::TextureId::WHITE,
                            DrawShape::Rect,
                            [0.0, 0.0, 1.0, 1.0],
                        )
                    };
                    for d in styled(&l.stylebox.filled(l.color), l.size, Vec2::ZERO) {
                        items.push((
                            key,
                            DrawItem {
                                clip: inner.clip,
                                ..d
                            },
                        ));
                    }
                    let h = l.item_height();
                    for (i, it) in l.items.iter().enumerate() {
                        let (pos, size) = l.item_rect(i);
                        if pos.y + h < 0.0 || pos.y > l.size.y {
                            continue;
                        }
                        if it.selected {
                            items.push((key, clipped(size, pos, l.selected_color)));
                        } else if i as i32 == l.hovered && !it.disabled {
                            items.push((key, clipped(size, pos, l.hover_color)));
                        }
                        if i as i32 == l.current && self.focused == Some(id) {
                            let mut push = |s: Vec2, off: Vec2, col: Color, _sh: DrawShape| {
                                items.push((key, clipped(s, off + pos, col)));
                            };
                            outline(&mut push, size, 2.0, FOCUS_COLOR);
                        }
                        texts.push(TextJob {
                            order,
                            global: n.global * Affine2::from_translation(pos),
                            ctx: inner,
                            text: it.text.clone(),
                            font: l.font,
                            size: l.font_size,
                            color: if it.disabled {
                                l.text_color * Color::rgba(1.0, 1.0, 1.0, 0.4)
                            } else {
                                l.text_color
                            },
                            align: crate::HAlign::Left,
                            center_in: Some(size),
                            inset: 10.0,
                        });
                    }
                    if let Some(((tp, ts), (gp, gs))) = l.bar_rects() {
                        items.push((key, clipped(ts, tp, Color::rgba(1.0, 1.0, 1.0, 0.08))));
                        let inset = Vec2::new(2.0, 0.0);
                        items.push((
                            key,
                            clipped(
                                gs - inset * 2.0,
                                gp + inset,
                                Color::rgba(1.0, 1.0, 1.0, 0.45),
                            ),
                        ));
                    }
                    if self.focused == Some(id) && l.current < 0 {
                        let mut push = |s: Vec2, off: Vec2, col: Color, _sh: DrawShape| {
                            items.push((key, clipped(s, off, col)));
                        };
                        outline(&mut push, l.size, 2.0, FOCUS_COLOR);
                    }
                    None
                }
                NodeKind::Tree(t) => {
                    use crate::tree_view::TreeShape;
                    let key = (ctx.layer, ctx.z, order);
                    for piece in t.pieces(self.focused == Some(id), line_views.get(&id)) {
                        let clip = piece.clip.map_or(ctx.clip, |r| {
                            let a = n.global.transform_point2(r.position);
                            let b = n.global.transform_point2(r.end());
                            let (a, b) = (to_viewport(a, ctx.screen), to_viewport(b, ctx.screen));
                            let r = [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)];
                            Some(ctx.clip.map_or(r, |p| {
                                [
                                    r[0].max(p[0]),
                                    r[1].max(p[1]),
                                    r[2].min(p[2]),
                                    r[3].min(p[3]),
                                ]
                            }))
                        });
                        let mut push = |d: DrawItem| items.push((key, DrawItem { clip, ..d }));
                        let full = [0.0, 0.0, 1.0, 1.0];
                        let white = crate::TextureId::WHITE;
                        match piece.shape {
                            TreeShape::Box(sb, r) => {
                                styled(&sb, r.size, r.position).into_iter().for_each(push);
                            }
                            TreeShape::Rect(r, color) => {
                                let t = quad(r.size, r.position);
                                push(item(t, color, white, DrawShape::Rect, full));
                            }
                            TreeShape::Image(r, texture, uv, color) => {
                                let t = quad(r.size, r.position);
                                push(item(t, color, texture, DrawShape::Rect, uv));
                            }
                            TreeShape::Triangle([a, b, c], color) => {
                                let t = n.global * DrawItem::triangle_transform(a, b, c);
                                push(item(t, color, white, DrawShape::Triangle, full));
                            }
                            TreeShape::Stroke(a, b, width, color) => {
                                // Half a width longer, so that strokes join up.
                                let e = b - a;
                                let along = e.normalize_or_zero();
                                let t = n.global
                                    * Affine2::from_scale_angle_translation(
                                        Vec2::new(e.length() + width * 0.5, width),
                                        e.y.atan2(e.x),
                                        a - along.perp() * width * 0.5 - along * width * 0.25,
                                    );
                                push(item(t, color, white, DrawShape::Rect, full));
                            }
                            TreeShape::Text {
                                rect,
                                text,
                                font,
                                size,
                                color,
                                align,
                            } => texts.push(TextJob {
                                order,
                                global: n.global * Affine2::from_translation(rect.position),
                                ctx: Ctx2 { clip, ..ctx },
                                text,
                                font,
                                size,
                                color,
                                align,
                                center_in: Some(rect.size),
                                inset: 0.0,
                            }),
                        }
                    }
                    None
                }
                NodeKind::Slider(s) => {
                    let key = (ctx.layer, ctx.z, order);
                    let h = s.size.y;
                    let track_h = (h * 0.25).max(2.0);
                    let track_y = (h - track_h) * 0.5;
                    let x = s.ratio() * s.size.x;
                    if self.focused == Some(id) {
                        items.push((
                            key,
                            item(
                                quad(s.size + Vec2::splat(6.0), Vec2::splat(-3.0)),
                                FOCUS_COLOR,
                                crate::TextureId::WHITE,
                                DrawShape::Rect,
                                [0.0, 0.0, 1.0, 1.0],
                            ),
                        ));
                    }
                    for (size, offset, color) in [
                        (
                            Vec2::new(s.size.x, track_h),
                            Vec2::new(0.0, track_y),
                            s.track_color,
                        ),
                        (Vec2::new(x, track_h), Vec2::new(0.0, track_y), s.fill_color),
                    ] {
                        items.push((
                            key,
                            item(
                                quad(size, offset),
                                color,
                                crate::TextureId::WHITE,
                                DrawShape::Rect,
                                [0.0, 0.0, 1.0, 1.0],
                            ),
                        ));
                    }
                    let r = h * 0.45;
                    Some(item(
                        quad(Vec2::splat(r * 2.0), Vec2::new(x - r, h * 0.5 - r)),
                        s.grabber_color,
                        crate::TextureId::WHITE,
                        DrawShape::Circle,
                        [0.0, 0.0, 1.0, 1.0],
                    ))
                }
                NodeKind::Button(b) if b.style != crate::ButtonStyle::Normal => {
                    let key = (ctx.layer, ctx.z, order);
                    let mut rect = |size: Vec2, offset: Vec2, color: Color, shape: DrawShape| {
                        items.push((
                            key,
                            item(
                                quad(size, offset),
                                color,
                                crate::TextureId::WHITE,
                                shape,
                                [0.0, 0.0, 1.0, 1.0],
                            ),
                        ));
                    };
                    let tint = if b.disabled {
                        Color::rgba(1.0, 1.0, 1.0, 0.45)
                    } else {
                        Color::WHITE
                    } * b.modulate;
                    let accent = Color::hex(0x2a9d8f) * tint;
                    let light = Color::hex(0xe9f5f3) * tint;
                    let dim = Color::hex(0x5a607f) * tint;
                    let on = b.button_pressed;
                    // Hover/press highlight behind everything.
                    rect(b.size, Vec2::ZERO, b.current_color(), DrawShape::Rect);
                    if self.focused == Some(id) {
                        outline(&mut rect, b.size, 2.0, FOCUS_COLOR);
                    }
                    let mid = b.size.y * 0.5;
                    let text_x = match b.style {
                        crate::ButtonStyle::CheckBox => {
                            let s = (b.size.y - 8.0).clamp(12.0, 22.0);
                            let at = Vec2::new(4.0, (mid - s * 0.5).round());
                            rect(
                                Vec2::splat(s),
                                at,
                                if on { accent } else { dim },
                                DrawShape::Rect,
                            );
                            if on {
                                // A check mark from two bars.
                                let p = |x: f32, y: f32| at + Vec2::new(x, y) * s;
                                for (a, c) in
                                    [(p(0.2, 0.52), p(0.42, 0.74)), (p(0.42, 0.74), p(0.8, 0.28))]
                                {
                                    let e = c - a;
                                    let t = (s * 0.14).max(2.0);
                                    items.push((
                                        key,
                                        item(
                                            n.global
                                                * Affine2::from_scale_angle_translation(
                                                    Vec2::new(e.length() + t * 0.5, t),
                                                    e.y.atan2(e.x),
                                                    a - e.perp().normalize_or_zero() * t * 0.5
                                                        - e.normalize_or_zero() * t * 0.25,
                                                ),
                                            light,
                                            crate::TextureId::WHITE,
                                            DrawShape::Rect,
                                            [0.0, 0.0, 1.0, 1.0],
                                        ),
                                    ));
                                }
                            } else {
                                let inner = (s - 4.0).max(1.0);
                                rect(
                                    Vec2::splat(inner),
                                    at + Vec2::splat(2.0),
                                    Color::hex(0x1d2033) * tint,
                                    DrawShape::Rect,
                                );
                            }
                            4.0 + s + 8.0
                        }
                        _ => {
                            // A switch at the right: a rounded track and a knob.
                            let h = (b.size.y - 10.0).clamp(14.0, 24.0);
                            let w = h * 1.9;
                            let at = Vec2::new(b.size.x - w - 6.0, (mid - h * 0.5).round());
                            let track = if on { accent } else { dim };
                            rect(
                                Vec2::new(w - h, h),
                                at + Vec2::new(h * 0.5, 0.0),
                                track,
                                DrawShape::Rect,
                            );
                            rect(Vec2::splat(h), at, track, DrawShape::Circle);
                            rect(
                                Vec2::splat(h),
                                at + Vec2::new(w - h, 0.0),
                                track,
                                DrawShape::Circle,
                            );
                            let k = h - 6.0;
                            let kx = if on { w - h + 3.0 } else { 3.0 };
                            rect(
                                Vec2::splat(k),
                                at + Vec2::new(kx, 3.0),
                                light,
                                DrawShape::Circle,
                            );
                            6.0
                        }
                    };
                    texts.push(TextJob {
                        order,
                        global: n.global,
                        ctx: Ctx2 { ..ctx },
                        text: b.text.clone(),
                        font: b.font,
                        size: b.font_size,
                        color: b.text_color * tint,
                        align: crate::HAlign::Left,
                        center_in: Some(b.size),
                        inset: text_x,
                    });
                    None
                }
                NodeKind::OptionButton(o) => {
                    let key = (ctx.layer, ctx.z, order);
                    let tint = if o.disabled {
                        Color::rgba(1.0, 1.0, 1.0, 0.45)
                    } else {
                        Color::WHITE
                    };
                    let base = if o.hovered || o.open {
                        o.hover_color
                    } else {
                        o.color
                    };
                    for d in styled(&o.stylebox.filled(base * tint), o.size, Vec2::ZERO) {
                        items.push((key, d));
                    }
                    if self.focused == Some(id) && !o.stylebox.is_plain() {
                        for d in focus_ring(&o.stylebox, o.size) {
                            items.push((key, d));
                        }
                    } else if self.focused == Some(id) {
                        let mut rect = |s: Vec2, off: Vec2, c: Color, sh: DrawShape| {
                            items.push((
                                key,
                                item(
                                    quad(s, off),
                                    c,
                                    crate::TextureId::WHITE,
                                    sh,
                                    [0.0, 0.0, 1.0, 1.0],
                                ),
                            ));
                        };
                        outline(&mut rect, o.size, 2.0, FOCUS_COLOR);
                    }
                    // A small down arrow at the right.
                    let a = (o.size.y * 0.18).max(4.0);
                    let c = Vec2::new(o.size.x - o.size.y * 0.5, o.size.y * 0.5 + a * 0.3);
                    items.push((
                        key,
                        item(
                            n.global
                                * DrawItem::triangle_transform(
                                    c + Vec2::new(-a, -a),
                                    c + Vec2::new(a, -a),
                                    c + Vec2::new(0.0, a * 0.7),
                                ),
                            o.text_color * tint,
                            crate::TextureId::WHITE,
                            DrawShape::Triangle,
                            [0.0, 0.0, 1.0, 1.0],
                        ),
                    ));
                    texts.push(TextJob {
                        order,
                        global: n.global,
                        ctx: Ctx2 { ..ctx },
                        text: o.selected_text().unwrap_or("").to_owned(),
                        font: o.font,
                        size: o.font_size,
                        color: o.text_color * tint,
                        align: crate::HAlign::Left,
                        center_in: Some(o.size),
                        inset: 10.0,
                    });
                    if o.open {
                        // The list pops up over everything, unclipped.
                        let popup = Ctx2 {
                            layer: i32::MAX - 2,
                            z: 0,
                            clip: None,
                            ..ctx
                        };
                        let pkey = (popup.layer, 0, order);
                        let popup_item = |t: Affine2, color: Color, shape: DrawShape| DrawItem {
                            transform: t,
                            color,
                            texture: crate::TextureId::WHITE,
                            shape,
                            uv: [0.0, 0.0, 1.0, 1.0],
                            z: 0,
                            layer: popup.layer,
                            screen_space: popup.screen,
                            clip: None,
                            material: crate::MaterialId::NONE,
                        };
                        let (at, panel) = o.popup_rect();
                        items.push((
                            pkey,
                            popup_item(quad(panel, at), o.popup_color, DrawShape::Rect),
                        ));
                        for (i, (pos, size)) in o.item_rects().enumerate() {
                            if i as i32 == o.highlighted {
                                items.push((
                                    pkey,
                                    popup_item(quad(size, pos), o.highlight_color, DrawShape::Rect),
                                ));
                            }
                            if i as i32 == o.selected {
                                let r = (size.y * 0.12).max(3.0);
                                let at = pos + Vec2::new(10.0, size.y * 0.5 - r);
                                items.push((
                                    pkey,
                                    popup_item(
                                        quad(Vec2::splat(r * 2.0), at),
                                        o.text_color,
                                        DrawShape::Circle,
                                    ),
                                ));
                            }
                            texts.push(TextJob {
                                order,
                                global: n.global * Affine2::from_translation(pos),
                                ctx: popup,
                                text: o.items[i].clone(),
                                font: o.font,
                                size: o.font_size,
                                color: o.text_color,
                                align: crate::HAlign::Left,
                                center_in: Some(size),
                                inset: 26.0,
                            });
                        }
                    }
                    None
                }
                NodeKind::LineEdit(e) => {
                    let key = (ctx.layer, ctx.z, order);
                    if !e.stylebox.is_plain() {
                        // A themed box: its own border, recolored while editing.
                        let mut sb = e.stylebox.filled(e.color);
                        if e.editing {
                            sb = sb.with_border(sb.border_width.max(2.0), e.caret_color);
                        }
                        for d in styled(&sb, e.size, Vec2::ZERO) {
                            items.push((key, d));
                        }
                        if self.focused == Some(id) && !e.editing {
                            for d in focus_ring(&e.stylebox, e.size) {
                                items.push((key, d));
                            }
                        }
                    }
                    let mut rect = |size: Vec2, offset: Vec2, color: Color| {
                        items.push((
                            key,
                            item(
                                quad(size, offset),
                                color,
                                crate::TextureId::WHITE,
                                DrawShape::Rect,
                                [0.0, 0.0, 1.0, 1.0],
                            ),
                        ));
                    };
                    let alpha = if e.editable { 1.0 } else { 0.6 };
                    if e.stylebox.is_plain() {
                        rect(e.size, Vec2::ZERO, e.color);
                        let mut frame = |size: Vec2, t: f32, color: Color| {
                            outline(&mut |s, o, c, _| rect(s, o, c), size, t, color)
                        };
                        if e.editing {
                            frame(e.size, 2.0, Color::hex(0x2a9d8f));
                        } else if self.focused == Some(id) {
                            frame(e.size, 2.0, FOCUS_COLOR);
                        } else {
                            frame(e.size, 1.0, Color::hex(0x3a3f5c));
                        }
                    }
                    let (visible, caret_x, selection) =
                        line_views.get(&id).cloned().unwrap_or_default();
                    // Where the selection and the caret start: with the text,
                    // which only MSDF fonts put between pixels.
                    let msdf = self.fonts.is_msdf(e.font);
                    let top = |h: f32| {
                        let y = (e.size.y - h) * 0.5;
                        if msdf { y } else { y.round() }
                    };
                    if let Some((a, b)) = selection.filter(|_| e.editing) {
                        let h = (e.font_size * 1.25).min(e.size.y - 4.0);
                        rect(
                            Vec2::new(b - a, h),
                            Vec2::new(crate::ui::LINE_EDIT_PAD + a, top(h)),
                            e.selection_color,
                        );
                    }
                    let (text, color) = if e.text.is_empty() {
                        (e.placeholder.clone(), e.placeholder_color)
                    } else {
                        (visible, e.text_color)
                    };
                    texts.push(TextJob {
                        order,
                        global: n.global,
                        ctx: Ctx2 { ..ctx },
                        text,
                        font: e.font,
                        size: e.font_size,
                        color: color.with_alpha(color.a * alpha),
                        align: crate::HAlign::Left,
                        center_in: Some(e.size),
                        inset: crate::ui::LINE_EDIT_PAD,
                    });
                    if e.editing {
                        let h = (e.font_size * 1.15).min(e.size.y - 4.0);
                        rect(
                            Vec2::new(2.0, h),
                            Vec2::new(crate::ui::LINE_EDIT_PAD + caret_x, top(h)),
                            e.caret_color,
                        );
                    }
                    None
                }
                NodeKind::TextEdit(e) => {
                    let key = (ctx.layer, ctx.z, order);
                    let focused = self.focused == Some(id);
                    let mut sb = e.stylebox.filled(e.color);
                    if !sb.is_plain() && e.editing {
                        // A themed box: its own border, recolored while editing.
                        sb = sb.with_border(sb.border_width.max(2.0), e.caret_color);
                    }
                    items.extend(
                        styled(&sb, e.size, Vec2::ZERO)
                            .into_iter()
                            .map(|d| (key, d)),
                    );
                    if e.stylebox.is_plain() {
                        let (width, color) = if e.editing {
                            (2.0, Color::hex(0x2a9d8f))
                        } else if focused {
                            (2.0, FOCUS_COLOR)
                        } else {
                            (1.0, Color::hex(0x3a3f5c))
                        };
                        let mut push =
                            |size: Vec2, offset: Vec2, color: Color, shape: DrawShape| {
                                items.push((
                                    key,
                                    item(
                                        quad(size, offset),
                                        color,
                                        crate::TextureId::WHITE,
                                        shape,
                                        [0.0, 0.0, 1.0, 1.0],
                                    ),
                                ));
                            };
                        outline(&mut push, e.size, width, color);
                    } else if focused && !e.editing {
                        let ring = focus_ring(&e.stylebox, e.size);
                        items.extend(ring.into_iter().map(|d| (key, d)));
                    }
                    text_edit_jobs.push((id, order, n.global, ctx));
                    None
                }
                NodeKind::Polygon2D(p) => {
                    if let Some((pts, tris)) = &p.cache {
                        for t in tris {
                            let [a, b, c] = t.map(|i| pts[i] + p.offset);
                            items.push((
                                (ctx.layer, ctx.z, order),
                                item(
                                    n.global * DrawItem::triangle_transform(a, b, c),
                                    p.color,
                                    crate::TextureId::WHITE,
                                    DrawShape::Triangle,
                                    [0.0, 0.0, 1.0, 1.0],
                                ),
                            ));
                        }
                    }
                    None
                }
                NodeKind::Line2D(l) => {
                    for (t, shape) in l.pieces() {
                        items.push((
                            (ctx.layer, ctx.z, order),
                            item(
                                n.global * t,
                                l.default_color,
                                crate::TextureId::WHITE,
                                shape,
                                [0.0, 0.0, 1.0, 1.0],
                            ),
                        ));
                    }
                    None
                }
                NodeKind::ProgressBar(p) => {
                    for d in styled(&p.stylebox.filled(p.color), p.size, Vec2::ZERO) {
                        items.push(((ctx.layer, ctx.z, order), d));
                    }
                    if p.show_percentage {
                        texts.push(TextJob {
                            order,
                            global: n.global,
                            ctx: Ctx2 { ..ctx },
                            text: p.percentage_text(),
                            font: p.font,
                            size: p.font_size,
                            color: p.text_color,
                            align: crate::HAlign::Center,
                            center_in: Some(p.size),
                            inset: 0.0,
                        });
                    }
                    let (offset, size) = p.fill_rect();
                    // The fill takes the background's corners, inside its border.
                    let b = p.stylebox.border_width;
                    let fill = crate::StyleBox::flat(p.fill_color)
                        .with_corner_radius((p.stylebox.corner_radius - b).max(0.0));
                    let inner = (size - Vec2::splat(2.0 * b)).max(Vec2::ZERO);
                    for d in styled(&fill, inner, offset + Vec2::splat(b)) {
                        items.push(((ctx.layer, ctx.z, order), d));
                    }
                    None
                }
                NodeKind::Button(b) if !b.stylebox.is_plain() => {
                    let key = (ctx.layer, ctx.z, order);
                    let sb = b.stylebox.filled(b.state_color());
                    for d in styled_tinted(&sb, b.size, Vec2::ZERO, b.modulate) {
                        items.push((key, d));
                    }
                    if self.focused == Some(id) {
                        for d in focus_ring(&b.stylebox, b.size) {
                            items.push((key, d));
                        }
                    }
                    texts.push(TextJob {
                        order,
                        global: n.global,
                        ctx: Ctx2 { ..ctx },
                        text: b.text.clone(),
                        font: b.font,
                        size: b.font_size,
                        color: b.text_color * b.modulate,
                        align: crate::HAlign::Center,
                        center_in: Some(b.size),
                        inset: 0.0,
                    });
                    None
                }
                NodeKind::Button(b) => {
                    if self.focused == Some(id) {
                        items.push((
                            (ctx.layer, ctx.z, order),
                            item(
                                quad(b.size + Vec2::splat(6.0), Vec2::splat(-3.0)),
                                FOCUS_COLOR,
                                crate::TextureId::WHITE,
                                DrawShape::Rect,
                                [0.0, 0.0, 1.0, 1.0],
                            ),
                        ));
                    }
                    texts.push(TextJob {
                        order,
                        global: n.global,
                        ctx: Ctx2 { ..ctx },
                        text: b.text.clone(),
                        font: b.font,
                        size: b.font_size,
                        color: b.text_color * b.modulate,
                        align: crate::HAlign::Center,
                        center_in: Some(b.size),
                        inset: 0.0,
                    });
                    Some(item(
                        quad(b.size, Vec2::ZERO),
                        b.current_color(),
                        crate::TextureId::WHITE,
                        DrawShape::Rect,
                        [0.0, 0.0, 1.0, 1.0],
                    ))
                }
                NodeKind::MeshInstance3D(m) => {
                    if m.mesh != crate::MeshId::NONE {
                        found_3d.meshes.push((id, m.clone()));
                    }
                    None
                }
                NodeKind::DirectionalLight3D(_) => {
                    found_3d.has_more_suns |= found_3d.sun.is_some();
                    found_3d.sun.get_or_insert(id);
                    None
                }
                NodeKind::OmniLight3D(_) | NodeKind::SpotLight3D(_) => {
                    found_3d.lights.push(id);
                    None
                }
                NodeKind::WorldEnvironment(_) => {
                    found_3d.environment.get_or_insert(id);
                    None
                }
                _ => None,
            };
            if let Some(d) = drawn {
                items.push(((ctx.layer, ctx.z, order), d));
            }
            // A ScrollContainer clips its content to its own rectangle.
            let mut child_ctx = ctx;
            if let NodeKind::Container(c) = &n.kind
                && c.kind == crate::ContainerKind::Scroll
            {
                let a = to_viewport(n.global.transform_point2(c.top_left()), ctx.screen);
                let b = to_viewport(
                    n.global.transform_point2(c.top_left() + c.size()),
                    ctx.screen,
                );
                let mut r = [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)];
                if let Some(p) = ctx.clip {
                    r = [
                        r[0].max(p[0]),
                        r[1].max(p[1]),
                        r[2].min(p[2]),
                        r[3].min(p[3]),
                    ];
                }
                child_ctx.clip = Some(r);
                stack.push((id, ctx, true));
            }
            stack.extend(n.children.iter().rev().map(|&c| (c, child_ctx, false)));
        }
        self.totals.add_nodes(visited);

        if !rich_jobs.is_empty() {
            let oversample = self.text_oversampling();
            for (id, order, global, ctx) in rich_jobs {
                let Some(NodeKind::RichTextLabel(l)) = self.node(id).map(|n| &n.kind) else {
                    continue;
                };
                let l = (**l).clone();
                let key = (ctx.layer, ctx.z, order);
                let (drawn, links, height) = self.draw_rich_text(&l, global, oversample);
                for mut d in drawn {
                    d.z = ctx.z;
                    d.material = ctx.material;
                    d.layer = ctx.layer;
                    d.screen_space = ctx.screen;
                    d.clip = ctx.clip;
                    items.push((key, d));
                }
                if let Some(NodeKind::RichTextLabel(l)) = self.node_mut(id).map(|n| &mut n.kind) {
                    l.links = links;
                    l.content_height = height;
                }
            }
            if texts.is_empty() {
                self.fonts.flush(&mut self.textures);
            }
        }
        if !texts.is_empty() {
            let oversample = self.text_oversampling();
            for job in texts {
                let offset = match job.center_in {
                    Some(size) => {
                        let text = self.fonts.measure(job.font, &job.text, job.size);
                        let x = match job.align {
                            crate::HAlign::Left => job.inset,
                            crate::HAlign::Center => size.x * 0.5,
                            crate::HAlign::Right => size.x - job.inset,
                        };
                        let y = (size.y - text.y) * 0.5;
                        // MSDF text moves smoothly, other text by whole pixels.
                        let msdf = self.fonts.is_msdf(job.font);
                        Vec2::new(x, if msdf { y } else { y.round() })
                    }
                    None => Vec2::ZERO,
                };
                for g in self
                    .fonts
                    .layout_scaled(job.font, &job.text, job.size, job.align, oversample)
                {
                    let (texture, shape) = self.fonts.glyph_source(&g, &mut self.textures);
                    items.push((
                        (job.ctx.layer, job.ctx.z, job.order),
                        DrawItem {
                            transform: job.global
                                * Affine2::from_scale_angle_translation(
                                    g.size,
                                    0.0,
                                    g.position + offset,
                                ),
                            color: job.color,
                            texture,
                            shape,
                            uv: g.uv,
                            z: job.ctx.z,
                            layer: job.ctx.layer,
                            screen_space: job.ctx.screen,
                            clip: job.ctx.clip,
                            material: job.ctx.material,
                        },
                    ));
                }
            }
            self.fonts.flush(&mut self.textures);
        }

        if !text_edit_jobs.is_empty() {
            let oversample = self.text_oversampling();
            for (id, order, global, ctx) in text_edit_jobs {
                let pieces = self.text_edit_pieces(id, oversample);
                for p in pieces {
                    let ((texture, shape), uv) = match &p.glyph {
                        Some(g) => (self.fonts.glyph_source(g, &mut self.textures), g.uv),
                        None => (
                            (crate::TextureId::WHITE, DrawShape::Rect),
                            [0.0, 0.0, 1.0, 1.0],
                        ),
                    };
                    items.push((
                        (ctx.layer, ctx.z, order),
                        DrawItem {
                            transform: global
                                * Affine2::from_scale_angle_translation(p.size, 0.0, p.offset),
                            color: p.color,
                            texture,
                            shape,
                            uv,
                            z: ctx.z,
                            layer: ctx.layer,
                            screen_space: ctx.screen,
                            clip: ctx.clip,
                            material: ctx.material,
                        },
                    ));
                }
            }
            self.fonts.flush(&mut self.textures);
        }

        // Stable sort: glyphs of one label keep their order.
        items.sort_by_key(|(key, _)| *key);
        let mut items: Vec<DrawItem> = items.into_iter().map(|(_, i)| i).collect();
        self.debug.last_draw_count = items.len();
        items.extend(self.debug_items(camera_zoom));
        self.totals.add_draw_items(items.len());
        DrawList {
            clear_color: self.clear_color,
            camera_center,
            camera_zoom,
            viewport: self.viewport_size,
            stretch: self.stretch,
            items,
            lighting: match self.debug.unshaded {
                true => None,
                false => self.lighting({
                    let half = self.viewport_size * 0.5 / camera_zoom;
                    (camera_center - half, camera_center + half)
                }),
            },
            materials: self.materials.snapshot(),
            time: self.time as f32,
            scene_textures: std::mem::take(&mut self.scene_textures),
            scene_3d: self.render_scene_3d(found_3d),
        }
    }

    /// Size of `text` drawn with `font` at `size` pixels.
    pub fn measure_text(&mut self, font: crate::FontId, text: &str, size: f32) -> Vec2 {
        self.fonts.measure(font, text, size)
    }

    // ------------------------------------------------------------------
    // UI
    // ------------------------------------------------------------------

    /// True if the node and all its ancestors are visible.
    pub fn is_visible_in_tree(&self, id: NodeId) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            match self.node(c) {
                Some(n) if n.visible => cur = n.parent,
                _ => return false,
            }
        }
        true
    }

    /// Lets only the controls in the branch at `id` get the mouse and keyboard
    /// focus, for a dialog over the rest of the interface (Godot's exclusive
    /// windows). Text editing, focus and open lists elsewhere end. `None`, or
    /// freeing the branch, gives everything back.
    pub fn set_modal(&mut self, id: Option<NodeId>) {
        self.modal = id.filter(|&id| self.is_alive(id));
        if self.modal.is_none() {
            return;
        }
        if let Some(focused) = self.focused
            && self.is_behind_modal(focused)
        {
            self.unedit_line(focused);
            self.unedit_text(focused);
            self.focused = None;
        }
        for &id in self.nodes_of([Tag::OptionButton, Tag::Slider]).iter() {
            if !self.is_behind_modal(id) {
                continue;
            }
            match self.node_mut(id).map(|n| &mut n.kind) {
                Some(NodeKind::OptionButton(o)) => o.open = false,
                Some(NodeKind::Slider(s)) => s.dragging = false,
                _ => {}
            }
        }
        if self.dragged_list.is_some_and(|id| self.is_behind_modal(id)) {
            self.dragged_list = None;
        }
    }

    /// The branch set with [`Self::set_modal`].
    pub fn modal(&self) -> Option<NodeId> {
        self.modal.filter(|&id| self.is_alive(id))
    }

    /// Whether a modal branch keeps the mouse and focus from `id`.
    pub(crate) fn is_behind_modal(&self, id: NodeId) -> bool {
        self.modal()
            .is_some_and(|m| m != id && !self.is_ancestor_of(m, id))
    }

    /// True if the node is drawn in screen space (inside a `CanvasLayer`).
    pub fn is_in_canvas_layer(&self, id: NodeId) -> bool {
        let mut cur = self.node(id).and_then(|n| n.parent);
        while let Some(c) = cur {
            let Some(n) = self.node(c) else { return false };
            if matches!(n.kind, NodeKind::CanvasLayer { .. }) {
                return true;
            }
            cur = n.parent;
        }
        false
    }

    fn update_buttons(&mut self) {
        use crate::MouseButton;
        let screen = self.input.mouse_position();
        let world = self.screen_to_world(screen);
        let down =
            self.input.is_mouse_button_just_pressed(MouseButton::Left) && !self.press_consumed;
        let up = self.input.is_mouse_button_just_released(MouseButton::Left);
        for &id in self.nodes_of(Tag::Button).iter() {
            let Some(NodeKind::Button(b)) = self.node(id).map(|n| &n.kind) else {
                continue;
            };
            let size = b.size;
            let disabled = b.disabled;
            let active = !disabled && self.is_visible_in_tree(id);
            let mouse = if self.is_in_canvas_layer(id) {
                screen
            } else {
                world
            };
            let local = self.global_transform(id).inverse().transform_point2(mouse);
            let inside = active
                && local.x >= 0.0
                && local.y >= 0.0
                && local.x <= size.x
                && local.y <= size.y
                && self.visible_at(id, mouse);

            let mut signals = Vec::new();
            if let Some(NodeKind::Button(b)) = self.node_mut(id).map(|n| &mut n.kind) {
                if inside != b.hovered {
                    b.hovered = inside;
                    signals.push(if inside {
                        "mouse_entered"
                    } else {
                        "mouse_exited"
                    });
                }
                if down && inside {
                    b.held = true;
                    signals.push("button_down");
                }
                if (up || !active) && b.held {
                    b.held = false;
                    signals.push("button_up");
                    // A press that became a scroll drag is not a click.
                    if inside && up && !self.scroll_dragging {
                        signals.push("activate");
                    }
                }
            }
            // Clicking a button gives it focus, like Godot's FOCUS_ALL.
            if down && inside {
                self.focused = Some(id);
            }
            for signal in signals {
                if signal == "activate" {
                    self.activate_button(id);
                } else {
                    self.emit_signal(id, signal, []);
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Animation and audio
    // ------------------------------------------------------------------

    fn update_particles(&mut self, delta: f32) {
        for id in self.active_nodes(Tag::CpuParticles2D) {
            let global = self.global_transform(id);
            let finished = match self.node_mut(id).map(|n| &mut n.kind) {
                Some(NodeKind::CpuParticles2D(p)) => p.update(delta, &global),
                _ => false,
            };
            if finished {
                self.emit_signal(id, "finished", []);
            }
        }
    }

    /// Borrows a `TileMapLayer` to read or edit cells.
    pub fn tilemap_mut(&mut self, id: NodeId) -> Option<&mut crate::TileMapLayer> {
        match self.node_mut(id).map(|n| &mut n.kind) {
            Some(NodeKind::TileMapLayer(t)) => Some(t),
            _ => None,
        }
    }

    pub fn tilemap(&self, id: NodeId) -> Option<&crate::TileMapLayer> {
        match self.node(id).map(|n| &n.kind) {
            Some(NodeKind::TileMapLayer(t)) => Some(t),
            _ => None,
        }
    }

    /// Restarts a `CPUParticles2D` (e.g. to replay a one-shot burst).
    pub fn restart_particles(&mut self, id: NodeId) {
        if let Some(NodeKind::CpuParticles2D(p)) = self.node_mut(id).map(|n| &mut n.kind) {
            p.restart();
        }
    }

    fn update_animations(&mut self, delta: f32) {
        for id in self.active_nodes(Tag::AnimatedSprite2D) {
            let finished = match self.node_mut(id).map(|n| &mut n.kind) {
                Some(NodeKind::AnimatedSprite2D(s)) => s.advance(delta),
                _ => false,
            };
            if finished {
                self.emit_signal(id, "animation_finished", []);
            }
        }
    }

    /// Plays animation `name` on an `AnimatedSprite2D` from its first frame, or
    /// on an `AnimationPlayer` (Godot's `play(name)`). Does nothing if that
    /// animation is already playing.
    pub fn play_animation(&mut self, id: NodeId, name: &str) {
        if self.animation_player(id).is_some() {
            self.animation_play_custom(id, name, 1.0, false);
            return;
        }
        if let Some(NodeKind::AnimatedSprite2D(s)) = self.node_mut(id).map(|n| &mut n.kind) {
            if s.playing && s.animation == name {
                return;
            }
            if !s.animations.iter().any(|(n, _)| n == name) {
                log::warn!("play_animation: no animation named '{name}'");
                return;
            }
            s.animation = name.to_owned();
            s.frame = 0;
            s.elapsed = 0.0;
            s.playing = true;
        }
    }

    /// Stops an `AnimatedSprite2D`, or stops and rewinds an `AnimationPlayer`.
    pub fn stop_animation(&mut self, id: NodeId) {
        if self.animation_player(id).is_some() {
            self.animation_stop(id, false);
            return;
        }
        if let Some(NodeKind::AnimatedSprite2D(s)) = self.node_mut(id).map(|n| &mut n.kind) {
            s.playing = false;
        }
    }

    /// Starts an `AudioStreamPlayer` (or `AudioStreamPlayer2D`).
    pub fn play_audio(&mut self, id: NodeId) {
        let mix = self.audio_mix_2d(id);
        let Some(NodeKind::AudioStreamPlayer {
            stream: Some(sound),
            volume_db,
            pitch_scale,
            playing,
            bus,
            ..
        }) = self.node_mut(id).map(|n| &mut n.kind)
        else {
            return;
        };
        *playing = true;
        let (volume_db, panning) = mix.unwrap_or((*volume_db, 0.0));
        let command = crate::AudioCommand::Play {
            sound: *sound,
            volume_db,
            pitch: *pitch_scale,
            player: Some(id),
            bus: bus.clone(),
            panning,
        };
        if mix.is_some() {
            self.audio.last_mix.insert(id, (volume_db, panning));
        }
        self.audio.push(command);
    }

    /// Where positional sounds are heard from: the current `AudioListener2D`
    /// (position, rotation) or the screen center, and the canvas zoom.
    pub fn audio_listener_2d(&self) -> (Vec2, f32, Vec2, bool) {
        let (center, zoom) = self.camera_view();
        let listeners = self.nodes_of(Tag::AudioListener2D);
        let listener = listeners.iter().copied().find(|&id| {
            matches!(
                self.node(id).map(|n| (&n.kind, n.is_ready)),
                Some((NodeKind::AudioListener2D { current: true }, true))
            )
        });
        match listener {
            Some(l) => {
                let g = self.global_transform(l);
                let angle = g.matrix2.x_axis.y.atan2(g.matrix2.x_axis.x);
                (g.translation, angle, zoom, true)
            }
            None => (center, 0.0, zoom, false),
        }
    }

    /// Makes `id` the current `AudioListener2D` (Godot's `make_current`).
    pub fn make_audio_listener_current(&mut self, id: NodeId) {
        for &other in self.nodes_of(Tag::AudioListener2D).iter() {
            if let Some(NodeKind::AudioListener2D { current }) =
                self.node_mut(other).map(|n| &mut n.kind)
            {
                *current = other == id;
            }
        }
    }

    /// The volume (dB) and panning a positional player is heard with now;
    /// `None` for non-positional players.
    pub fn audio_mix_2d(&self, id: NodeId) -> Option<(f32, f32)> {
        let n = self.node(id)?;
        let NodeKind::AudioStreamPlayer {
            spatial: Some(spatial),
            volume_db,
            ..
        } = &n.kind
        else {
            return None;
        };
        let pos = self.global_transform(id).translation;
        let (listener, angle, zoom, _) = self.audio_listener_2d();
        let rel = Vec2::from_angle(-angle).rotate(pos - listener) * zoom;
        let (gain, pan) = spatial.mix(
            pos.distance(listener),
            rel.x,
            self.viewport_size.x,
            self.audio.panning_strength_2d,
        );
        let db = if gain <= 0.0 {
            crate::audio::SILENT_DB
        } else {
            (volume_db + crate::linear_to_db(gain)).max(crate::audio::SILENT_DB)
        };
        Some((db, pan))
    }

    /// Sends new mixes for positional players that moved (each frame).
    pub(crate) fn update_audio_2d(&mut self) {
        if self.audio.last_mix.is_empty() {
            return;
        }
        let players: Vec<NodeId> = self.audio.last_mix.keys().copied().collect();
        for id in players {
            let playing = matches!(
                self.node(id).map(|n| &n.kind),
                Some(NodeKind::AudioStreamPlayer { playing: true, .. })
            );
            let mix = if playing { self.audio_mix_2d(id) } else { None };
            let Some((db, pan)) = mix else {
                self.audio.last_mix.remove(&id);
                continue;
            };
            let (last_db, last_pan) = self.audio.last_mix[&id];
            if (db - last_db).abs() > 0.05 || (pan - last_pan).abs() > 0.002 {
                self.audio.last_mix.insert(id, (db, pan));
                self.audio.push(crate::AudioCommand::SetMix {
                    player: id,
                    volume_db: db,
                    panning: pan,
                });
            }
        }
    }

    pub fn stop_audio(&mut self, id: NodeId) {
        if let Some(NodeKind::AudioStreamPlayer { playing, .. }) =
            self.node_mut(id).map(|n| &mut n.kind)
        {
            *playing = false;
            self.audio.push(crate::AudioCommand::Stop { player: id });
        }
    }

    /// Called by the audio backend when a player's sound ends; emits `finished`.
    pub fn notify_audio_finished(&mut self, id: NodeId) {
        if let Some(NodeKind::AudioStreamPlayer { playing, .. }) =
            self.node_mut(id).map(|n| &mut n.kind)
        {
            *playing = false;
            self.emit_signal(id, "finished", []);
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

    /// The whole viewport, from the origin to [`Self::viewport_size`].
    pub fn viewport_rect(&self) -> crate::Rect2 {
        crate::Rect2::new(Vec2::ZERO, self.viewport_size)
    }

    /// Called by the platform layer: the part of the window, in physical
    /// pixels, that no notch, rounded corner or home indicator covers. `None`
    /// means the whole window is safe.
    pub fn set_window_safe_area(&mut self, safe: Option<crate::Rect2>) {
        if self.window_safe_area != safe {
            self.window_safe_area = safe;
            self.update_transforms();
        }
    }

    /// The safe area of the display in window pixels (Godot's
    /// `DisplayServer.get_display_safe_area()`): where UI can go without being
    /// hidden by a notch, rounded corners or the home indicator. The whole window
    /// on desktops.
    pub fn display_safe_area(&self) -> crate::Rect2 {
        let window = crate::Rect2::new(Vec2::ZERO, self.window_px);
        self.window_safe_area
            .map_or(window, |s| s.intersection(&window))
    }

    /// [`Self::display_safe_area`] in viewport coordinates, clipped to the
    /// viewport. Anchors inside a `CanvasLayer` with `follow_safe_area` use this.
    pub fn viewport_safe_area(&self) -> crate::Rect2 {
        let full = self.viewport_rect();
        let Some(safe) = self.window_safe_area else {
            return full;
        };
        let a = self.stretch.window_to_viewport(safe.position);
        let b = self.stretch.window_to_viewport(safe.end());
        crate::Rect2::new(a.min(b), (b - a).abs()).intersection(&full)
    }

    /// Sets the window size in logical pixels (with an OS scale factor of 1).
    /// Handy in headless tests; the app calls [`Self::set_window_size`].
    pub fn set_viewport_size(&mut self, size: Vec2) {
        self.set_window_size(size, 1.0);
    }

    /// Called by the platform layer: window size in physical pixels and the OS
    /// scale factor (2.0 on most HiDPI screens).
    pub fn set_window_size(&mut self, physical: Vec2, dpi_scale: f32) {
        if physical.x < 1.0 || physical.y < 1.0 {
            return; // minimized
        }
        self.window_px = physical;
        self.dpi_scale = dpi_scale;
        self.update_stretch();
    }

    /// The stretch settings (Godot's `display/window/stretch/*`).
    pub fn content_scale(&self) -> crate::ContentScale {
        self.content_scale
    }

    /// Changes how the game fills the window; see [`crate::ContentScale`].
    pub fn set_content_scale(&mut self, content_scale: crate::ContentScale) {
        self.content_scale = content_scale;
        self.update_stretch();
    }

    /// Where the viewport currently sits in the window.
    pub fn stretch(&self) -> crate::Stretch {
        self.stretch
    }

    /// Converts a window position in physical pixels (e.g. from the OS) into
    /// viewport coordinates, accounting for stretching and black bars.
    pub fn window_to_viewport(&self, physical: Vec2) -> Vec2 {
        self.stretch.window_to_viewport(physical)
    }

    /// How many screen pixels one game unit covers, rounded to quarter steps so
    /// that resizing the window does not rasterize every size in between.
    pub(crate) fn text_oversampling(&self) -> f32 {
        if self.stretch.render_size.is_some() {
            return 1.0; // viewport mode renders at the base size
        }
        let scale = self.stretch.screen_size / self.stretch.viewport.max(Vec2::ONE);
        let scale = scale.x.min(scale.y);
        if let Some(view) = self.canvas_view {
            // Zooming has more steps to go through: each is half as many
            // pixels more, and glyphs are drawn a little larger or smaller.
            let steps = ((scale * view.zoom).max(1e-3).log2() * 2.0).round();
            return (steps * 0.5).exp2().clamp(0.25, 4.0);
        }
        ((scale * 4.0).round() / 4.0).clamp(0.5, 4.0)
    }

    /// Called by the platform layer with the mouse position in physical window
    /// pixels; updates [`Input::mouse_position`](crate::Input::mouse_position)
    /// in viewport coordinates (and keeps it right when the stretch changes).
    pub fn set_mouse_window_position(&mut self, physical: Vec2) {
        self.window_mouse = Some(physical);
        self.input
            .set_mouse_position(self.stretch.window_to_viewport(physical));
    }

    fn update_stretch(&mut self) {
        self.stretch = self.content_scale.compute(self.window_px, self.dpi_scale);
        self.viewport_size = self.stretch.viewport;
        if let Some(mouse) = self.window_mouse {
            self.input
                .set_mouse_position(self.stretch.window_to_viewport(mouse));
        }
    }

    /// Asks the app to close at the end of the frame.
    pub fn quit(&mut self) {
        self.quit_requested = true;
    }

    pub fn is_quit_requested(&self) -> bool {
        self.quit_requested
    }

    /// Whether the window's close button ends the app (it does unless turned
    /// off), like Godot's `auto_accept_quit`. Without it, ask
    /// [`Self::take_close_request`] every frame, for example to offer to save,
    /// and call [`Self::quit`].
    pub fn set_auto_accept_quit(&mut self, on: bool) {
        self.auto_accept_quit = on;
    }

    /// Whether the player wanted to close the window since the last call. Only
    /// with [`Self::set_auto_accept_quit`] off.
    pub fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.close_requested)
    }

    /// Called by the platform layer when the window is asked to close.
    pub fn request_close(&mut self) {
        if self.auto_accept_quit {
            self.quit();
        } else {
            self.close_requested = true;
        }
    }

    pub fn set_window_title(&mut self, title: impl Into<String>) {
        self.window_title = Some(title.into());
    }

    /// Used by the platform layer to apply a pending title change.
    pub fn take_window_title(&mut self) -> Option<String> {
        self.window_title.take()
    }

    /// What the renderer could not draw as asked, such as a shader that does not
    /// compile (also in the log). A tool can show it; the last few are kept.
    pub fn take_render_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.render_errors)
    }

    /// Used by the platform layer to pass on what the renderer reported.
    pub fn add_render_errors(&mut self, errors: Vec<String>) {
        const KEPT: usize = 20;
        self.render_errors.extend(errors);
        let extra = self.render_errors.len().saturating_sub(KEPT);
        self.render_errors.drain(..extra);
    }

    /// Saves the next frame as a PNG file (`user://` paths work), like Godot's
    /// `get_viewport().get_texture().get_image().save_png(path)`. The whole
    /// window is captured, black bars included. Not available in browsers.
    pub fn save_screenshot(&mut self, path: impl Into<std::path::PathBuf>) {
        self.screenshot_requests.push(path.into());
    }

    /// Used by the platform layer: where to save the frame being drawn.
    pub fn take_screenshot_requests(&mut self) -> Vec<std::path::PathBuf> {
        std::mem::take(&mut self.screenshot_requests)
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
            let count = n.children().len();
            for (i, &c) in n.children().iter().enumerate() {
                walk(tree, c, &child_prefix, i + 1 == count, out, false);
            }
        }
        let mut out = String::new();
        walk(self, self.root, "", true, &mut out, true);
        out
    }
}

type Pairs = HashSet<(NodeId, NodeId)>;

fn ordered(a: NodeId, b: NodeId) -> (NodeId, NodeId) {
    if a <= b { (a, b) } else { (b, a) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every node pays for these, whatever it is. The numbers were noted before
    /// there were 3D nodes (commit 2ecbd03), which must not make others larger.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn nodes_stay_as_small_as_they_were() {
        let sizes = [
            size_of::<NodeData>(),
            size_of::<NodeKind>(),
            size_of::<Slot>(),
        ];
        assert_eq!(sizes, [304, 88, 336]);
    }
}

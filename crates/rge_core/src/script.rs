use std::any::Any;

use glam::Vec2;

use crate::{CharacterBody, Input, Node, NodeData, NodeId, NodeKind, SceneTree, SoundId, Variant};

/// Game logic attached to a node, like a GDScript.
///
/// Every method has an empty default, so implement only what you need.
/// The script is temporarily detached while one of its callbacks runs, so a
/// script can freely use `ctx.tree` to reach other nodes.
pub trait Script: Any {
    /// Called once when the node and all of its children have entered the tree.
    fn ready(&mut self, _ctx: &mut Ctx) {}

    /// Called every rendered frame with the frame time in seconds.
    fn process(&mut self, _ctx: &mut Ctx, _delta: f32) {}

    /// Called at a fixed rate (60 Hz by default). Use for movement and physics.
    fn physics_process(&mut self, _ctx: &mut Ctx, _delta: f32) {}

    /// Called when a connected signal fires. `method` is the name given to `connect`.
    fn on_signal(&mut self, _ctx: &mut Ctx, _method: &str, _args: &[Variant]) {}

    /// Called just before the node is removed from the tree.
    fn exit_tree(&mut self, _ctx: &mut Ctx) {}
}

/// Access to the scene tree from inside a script callback.
pub struct Ctx<'a> {
    pub tree: &'a mut SceneTree,
    /// The node this script is attached to.
    pub id: NodeId,
}

impl<'a> Ctx<'a> {
    /// This node's data.
    pub fn node(&mut self) -> &mut NodeData {
        self.tree
            .node_mut(self.id)
            .expect("a script's own node is alive while its callback runs")
    }

    pub fn name(&self) -> &str {
        self.tree
            .node(self.id)
            .map(|n| n.name.as_str())
            .unwrap_or("")
    }

    pub fn position(&mut self) -> Vec2 {
        // Not `self.node()`, which notes a change.
        self.tree
            .node(self.id)
            .expect("a script's own node is alive while its callback runs")
            .transform
            .position
    }

    pub fn set_position(&mut self, position: Vec2) {
        self.node().transform.position = position;
    }

    /// Moves the node by `offset`.
    pub fn translate(&mut self, offset: Vec2) {
        self.node().transform.position += offset;
    }

    pub fn rotate(&mut self, radians: f32) {
        self.node().transform.rotation += radians;
    }

    /// Up-to-date global position, including changes made this frame.
    pub fn global_position(&self) -> Vec2 {
        self.tree.global_transform(self.id).translation
    }

    pub fn input(&self) -> &Input {
        &self.tree.input
    }

    /// Finds a node by path relative to this node (`"Child"`, `"../Sibling"`, `"/root/Main"`).
    pub fn get_node(&self, path: &str) -> Option<NodeId> {
        self.tree.get_node_from(self.id, path)
    }

    /// Adds a child scene under this node. `ready` runs at the end of the current step.
    pub fn add_child(&mut self, node: Node) -> NodeId {
        self.tree.add_child(self.id, node)
    }

    /// Removes this node (and its children) at the end of the frame.
    pub fn queue_free(&mut self) {
        self.tree.queue_free(self.id);
    }

    /// Emits a signal from this node.
    pub fn emit_signal(&mut self, signal: &str, args: impl Into<Vec<Variant>>) {
        self.tree.emit_signal(self.id, signal, args);
    }

    /// Connects `signal` of `source` to `method` on this node.
    pub fn connect(&mut self, source: NodeId, signal: &str, method: &str) {
        self.tree.connect(source, signal, self.id, method);
    }

    /// Borrows another node's script as its concrete type.
    pub fn script_of<T: Script>(&mut self, id: NodeId) -> Option<&mut T> {
        self.tree.script_mut::<T>(id)
    }

    /// The `RayCast2D` at `path` (relative to this node), like Godot's
    /// `$Wall.is_colliding()`: `ctx.raycast("Wall").is_some_and(|r| r.is_colliding())`.
    pub fn raycast(&self, path: &str) -> Option<&crate::RayCast> {
        self.tree.raycast(self.get_node(path)?)
    }

    /// This node's `CharacterBody2D` state (velocity, `is_on_floor`, ...).
    ///
    /// # Panics
    /// Panics if this node is not a `CharacterBody2D`.
    pub fn body(&mut self) -> &mut CharacterBody {
        self.tree
            .body_mut(self.id)
            .expect("Ctx::body() called on a node that is not a CharacterBody2D")
    }

    /// Moves this `CharacterBody2D` with its velocity, sliding along collisions.
    pub fn move_and_slide(&mut self, delta: f32) -> bool {
        self.tree.move_and_slide(self.id, delta)
    }

    /// Creates a tween bound to this node (it stops if this node is freed).
    pub fn create_tween(&mut self) -> crate::TweenBuilder<'_> {
        self.tree.create_tween(self.id)
    }

    /// Reads this node's metadata (e.g. a setting from its scene file).
    pub fn meta(&self, key: &str) -> Option<&Variant> {
        self.tree.node(self.id).and_then(|n| n.meta.get(key))
    }

    /// Reads a numeric metadata value, or `default` if missing.
    pub fn meta_f32(&self, key: &str, default: f32) -> f32 {
        self.meta(key)
            .and_then(Variant::as_float)
            .map_or(default, |v| v as f32)
    }

    /// Plays a one-shot sound effect.
    pub fn play_sound(&mut self, sound: SoundId) {
        self.tree.audio.play(sound);
    }

    /// Plays animation `name` on the `AnimatedSprite2D` or `AnimationPlayer`
    /// at `path` (`"."` for this node).
    pub fn play_animation(&mut self, path: &str, name: &str) {
        if let Some(id) = self.get_node(path) {
            self.tree.play_animation(id, name);
        }
    }

    /// Changes the text of a `Label` at `path` (`"."` for this node).
    pub fn set_text(&mut self, path: &str, text: impl Into<String>) {
        if let Some(NodeKind::Label { text: t, .. }) = self
            .get_node(path)
            .and_then(|id| self.tree.node_mut(id))
            .map(|n| &mut n.kind)
        {
            *t = text.into();
        }
    }

    /// Elapsed game time in seconds.
    pub fn time(&self) -> f64 {
        self.tree.time()
    }
}

type Factory = Box<dyn Fn() -> Box<dyn Script>>;

/// Maps script names used in scene files to Rust types.
///
/// ```
/// use rge_core::prelude::*;
/// #[derive(Default)]
/// struct Player;
/// impl Script for Player {}
///
/// let mut tree = SceneTree::new();
/// tree.scripts.register::<Player>("Player");
/// ```
#[derive(Default)]
pub struct ScriptRegistry {
    factories: std::collections::HashMap<String, Factory>,
    names: std::collections::HashMap<std::any::TypeId, String>,
}

impl ScriptRegistry {
    /// Registers `T` under `name`, created with `T::default()`.
    pub fn register<T: Script + Default>(&mut self, name: &str) {
        self.register_with(name, T::default);
    }

    /// Registers `T` under `name` with a custom constructor.
    pub fn register_with<T: Script>(&mut self, name: &str, make: impl Fn() -> T + 'static) {
        self.factories
            .insert(name.to_owned(), Box::new(move || Box::new(make())));
        self.names
            .insert(std::any::TypeId::of::<T>(), name.to_owned());
    }

    pub fn create(&self, name: &str) -> Option<Box<dyn Script>> {
        self.factories.get(name).map(|f| f())
    }

    pub fn contains(&self, name: &str) -> bool {
        self.factories.contains_key(name)
    }

    /// The registered name of a script instance's type.
    pub fn name_of(&self, script: &dyn Script) -> Option<&str> {
        let id = (script as &dyn Any).type_id();
        self.names.get(&id).map(String::as_str)
    }
}

impl std::fmt::Debug for ScriptRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut names: Vec<_> = self.factories.keys().collect();
        names.sort();
        f.debug_struct("ScriptRegistry")
            .field("scripts", &names)
            .finish()
    }
}

pub(crate) fn downcast_mut<T: Script>(script: &mut dyn Script) -> Option<&mut T> {
    (script as &mut dyn Any).downcast_mut::<T>()
}

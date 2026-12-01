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
        self.node().transform.position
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

    /// Plays a one-shot sound effect.
    pub fn play_sound(&mut self, sound: SoundId) {
        self.tree.audio.play(sound);
    }

    /// Plays an animation on this node, or on its `AnimatedSprite2D` at `path`
    /// when this node is not one itself.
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

pub(crate) fn downcast_mut<T: Script>(script: &mut dyn Script) -> Option<&mut T> {
    (script as &mut dyn Any).downcast_mut::<T>()
}

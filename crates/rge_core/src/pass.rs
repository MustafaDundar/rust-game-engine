//! Calling `process` or `physics_process` on every node.
//!
//! A pass is for the nodes that are active when it begins, in the order they
//! have then, whatever the scripts change on the way. Only nodes with scripts
//! are visited, so a script that another one attaches during the pass needs
//! care: that node still has its turn, if it was active and comes later.

use std::collections::BTreeMap;

use crate::lists::Kinds;
use crate::order::Order;
use crate::{Ctx, NodeId, SceneTree, Script};

#[derive(Default)]
pub(crate) struct Pass {
    running: bool,
    /// Counts the passes.
    number: u32,
    /// By slot: a pass, and whether the node was active when it began. Only
    /// set when that may have changed since.
    was_active: Vec<(u32, bool)>,
    /// The order of the nodes when the pass began, if it changed since.
    old_keys: Option<Vec<u64>>,
    /// The place of the node whose script runs.
    current: u64,
    /// Nodes that got their first script in this pass and come later, by place.
    late: BTreeMap<u64, NodeId>,
}

impl Pass {
    /// Nodes are about to move.
    pub fn keep_order(&mut self, order: &Order) {
        if self.running && self.old_keys.is_none() {
            self.old_keys = Some(order.keys());
        }
    }

    /// The place a node had when the pass began.
    fn key(&self, order: &Order, id: NodeId) -> u64 {
        match &self.old_keys {
            Some(keys) => keys.get(id.index as usize).copied().unwrap_or(u64::MAX),
            None => order.key(id.index),
        }
    }

    /// This slot has a new node, which was not there when the pass began.
    pub fn added(&mut self, slot: u32) {
        if self.running {
            self.remember(slot, false);
            self.was_active[slot as usize].1 = false;
        }
    }

    /// The node in this slot may become active or inactive.
    fn remember(&mut self, slot: u32, is_active: bool) {
        if !self.running {
            return;
        }
        let i = slot as usize;
        if self.was_active.len() <= i {
            self.was_active.resize(i + 1, (0, false));
        }
        if self.was_active[i].0 != self.number {
            self.was_active[i] = (self.number, is_active);
        }
    }
}

impl SceneTree {
    fn is_active(&self, id: NodeId) -> bool {
        self.node(id).is_some_and(|n| n.processing && n.is_ready)
    }

    /// Before a change to a node: keeps whether it was active.
    pub(crate) fn remember_active(&mut self, id: NodeId) {
        if self.pass.running && self.is_alive(id) {
            self.pass.remember(id.index, self.is_active(id));
        }
    }

    fn was_active(&self, id: NodeId) -> bool {
        match self.pass.was_active.get(id.index as usize) {
            Some(&(number, was)) if number == self.pass.number => was,
            _ => self.is_active(id),
        }
    }

    /// `id` got its first script. If a pass is running, it may have a turn.
    pub(crate) fn join_pass(&mut self, id: NodeId) {
        if !self.pass.running || !self.was_active(id) {
            return;
        }
        let own = self.pass.key(&self.order, id);
        if own > self.pass.current && own < Order::END_OF_TREE {
            self.pass.late.insert(own, id);
            self.totals.add_nodes(1);
        }
    }

    /// Calls `f` for the script of every active node, in tree order.
    pub(crate) fn run_scripts(&mut self, f: impl Fn(&mut dyn Script, &mut Ctx)) {
        let can_run = |tree: &Self, id| {
            tree.node(id)
                .is_some_and(|n: &crate::NodeData| !n.queued_for_free)
        };
        if self.pass.running {
            // A script runs a step by itself. That is rare, so this pass may
            // look at every node, and the outer one keeps its notes.
            let mut ids = self.tree_order();
            ids.retain(|&id| self.is_active(id) && can_run(self, id));
            for id in ids {
                if can_run(self, id) {
                    self.call_script(id, &f);
                }
            }
            return;
        }
        self.pass.running = true;
        self.pass.number = self.pass.number.wrapping_add(1);
        let scripted = self.nodes_of(Kinds::SCRIPTED);
        let mut scripted = scripted.iter().copied().peekable();
        loop {
            // Freed nodes have no place any more.
            while scripted.next_if(|&id| !self.is_alive(id)).is_some() {}
            let next = scripted.peek();
            let next = next.map(|&id| (self.pass.key(&self.order, id), id));
            let late = self.pass.late.first_key_value().map(|(&k, &id)| (k, id));
            let is_late = late.is_some_and(|(l, _)| next.is_none_or(|(n, _)| l < n));
            let Some((place, id)) = (if is_late { late } else { next }) else {
                break;
            };
            self.pass.current = place;
            if is_late {
                self.pass.late.pop_first();
            } else {
                scripted.next();
            }
            if can_run(self, id) && self.was_active(id) {
                self.call_script(id, &f);
            }
        }
        self.pass.running = false;
        self.pass.old_keys = None;
        self.pass.late.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::Node;

    #[test]
    fn new_scripts_have_their_turn_after_make_room() {
        type Log = Rc<RefCell<Vec<String>>>;
        struct Says(Log);
        impl Script for Says {
            fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
                self.0.borrow_mut().push(ctx.name().to_owned());
            }
        }
        /// Changes the key of every node, then gives some a script.
        struct Starts(Log, Vec<NodeId>);
        impl Script for Starts {
            fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
                let before = ctx.tree.order.keys();
                ctx.tree.make_room();
                assert!(ctx.tree.order.keys() != before);
                for &id in &self.1 {
                    ctx.tree.set_script(id, Says(self.0.clone()));
                }
            }
        }
        let mut tree = SceneTree::new();
        let root = tree.root();
        let names = ["Passed", "Starts", "Early", "Last", "Later"];
        let [passed, starts, early, last, later] =
            names.map(|n| tree.add_child(root, Node::node2d(n)));
        tree.flush_ready();
        let log = Log::default();
        tree.set_script(last, Says(log.clone()));
        tree.set_script(starts, Starts(log.clone(), vec![later, passed, early]));
        tree.process_step(0.1);
        assert_eq!(*log.borrow(), ["Early", "Last", "Later"]);
    }
}

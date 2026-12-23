//! Where 3D nodes are. Their transforms are not in `NodeData`: they change only
//! through the methods here, so nodes that rest cost nothing, and 2D nodes do
//! not carry them.
//!
//! Only a parent that is 3D itself moves a 3D node. A change *notes* the node
//! that it was made to: it sets the bit `PLACE_3D` and puts the slot into
//! `Transforms3D::noted`. The next update places that node and all 3D nodes
//! below it. For the others in the tree, what is stored holds.

use glam::{Affine3, Affine3A};

use crate::touched::PLACE_3D;
use crate::transforms::Role;
use crate::{NodeId, SceneTree, Transform3D};

/// All that a 3D node has of its own to say where it is.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Local3D {
    pub transform: Transform3D,
}

#[derive(Clone, Copy, Default)]
struct Place {
    local: Local3D,
    global: Affine3A,
}

/// In `Transforms3D::index`: no place.
const NONE: u32 = u32::MAX;

/// The transforms of all nodes that are or were 3D.
#[derive(Default)]
pub(crate) struct Transforms3D {
    /// By slot: where in `places`. Empty until there is a 3D node.
    index: Vec<u32>,
    places: Vec<Place>,
    /// Those of `places` that no node has.
    free: Vec<u32>,
    /// Slots whose bit `PLACE_3D` was set since the last update.
    noted: Vec<u32>,
    /// Empty between uses; kept for its memory.
    stack: Vec<NodeId>,
}

impl Transforms3D {
    /// Whether there never was a 3D node.
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    fn get(&self, slot: u32) -> Option<&Place> {
        let i = *self.index.get(slot as usize)?;
        self.places.get(i as usize)
    }

    /// The place of a node. One that became 3D only now gets one.
    fn entry(&mut self, slot: u32) -> &mut Place {
        let slot = slot as usize;
        if self.index.len() <= slot {
            self.index.resize(slot + 1, NONE);
        }
        if self.index[slot] == NONE {
            let i = self.free.pop().unwrap_or(self.places.len() as u32);
            if i as usize == self.places.len() {
                self.places.push(Place::default());
            } else {
                self.places[i as usize] = Place::default();
            }
            self.index[slot] = i;
        }
        &mut self.places[self.index[slot] as usize]
    }

    pub fn set_local(&mut self, slot: u32, local: Local3D) {
        self.entry(slot).local = local;
    }

    fn local(&self, slot: u32) -> Local3D {
        self.get(slot).map_or(Local3D::default(), |p| p.local)
    }

    /// The only function that changes a stored global transform.
    fn store(&mut self, slot: u32, global: Affine3A) {
        self.entry(slot).global = global;
    }

    /// The node in this slot is gone for good.
    pub fn free(&mut self, slot: u32) {
        if let Some(i) = self.index.get_mut(slot as usize)
            && *i != NONE
        {
            self.free.push(std::mem::replace(i, NONE));
        }
    }
}

/// Whether two transforms have the same bits; NaN is NaN.
#[cfg(test)]
fn is_same(a: Affine3A, b: Affine3A) -> bool {
    let (a, b) = (a.to_cols_array(), b.to_cols_array());
    let mut numbers = a.into_iter().zip(b);
    numbers.all(|(a, b)| a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan())
}

impl SceneTree {
    fn is_3d(&self, id: NodeId) -> bool {
        self.node(id).is_some_and(|n| n.kind.is_3d())
    }

    /// The parent, if it moves its 3D children.
    fn parent_3d(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.node(id).and_then(|n| n.parent);
        parent.filter(|&p| self.is_3d(p))
    }

    /// The transform of a 3D node relative to its parent, if that is 3D too,
    /// else to the world. `None` for other nodes.
    pub fn transform_3d(&self, id: NodeId) -> Option<Transform3D> {
        let local = || self.transforms_3d.local(id.index);
        self.is_3d(id).then(|| local().transform)
    }

    /// Like [`Self::transform_3d`], to change it.
    ///
    /// ```
    /// use rge_core::prelude::*;
    /// let mut tree = SceneTree::new();
    /// let root = tree.root();
    /// let id = tree.add_child(root, Node::node3d("Crate"));
    /// tree.transform_3d_mut(id).unwrap().position.y += 2.0;
    /// assert_eq!(tree.global_transform_3d(id).translation, vec3(0.0, 2.0, 0.0));
    /// ```
    pub fn transform_3d_mut(&mut self, id: NodeId) -> Option<&mut Transform3D> {
        if !self.is_3d(id) {
            return None;
        }
        self.note_3d(id);
        Some(&mut self.transforms_3d.entry(id.index).local.transform)
    }

    /// Sets the transform of a 3D node, relative to its parent. The same one
    /// again costs nothing.
    pub fn set_transform_3d(&mut self, id: NodeId, transform: Transform3D) {
        match self.transform_3d(id) {
            Some(old) if old.is_same(&transform) => {}
            Some(_) => *self.transform_3d_mut(id).expect("it is 3D") = transform,
            None => self.warn_not_3d("set_transform_3d", id),
        }
    }

    fn warn_not_3d(&self, method: &str, id: NodeId) {
        match self.node(id) {
            Some(n) => log::warn!(
                "{method}: '{}' is a {}, not a 3D node",
                self.path_of(id),
                n.kind.class_name()
            ),
            None => log::warn!("{method}: the node was freed"),
        }
    }

    /// The up-to-date global transform of a 3D node, with all changes so far:
    /// the stored one if nothing changed above it, else computed. Only 3D
    /// parents count; below any other node it starts at the origin. The identity
    /// for nodes that are not 3D.
    pub fn global_transform_3d(&self, id: NodeId) -> Affine3 {
        self.global_3d(id).into()
    }

    fn global_3d(&self, id: NodeId) -> Affine3A {
        if !self.is_3d(id) {
            return Affine3A::IDENTITY;
        }
        if let Some(stored) = self.settled_3d(id) {
            #[cfg(test)]
            assert!(
                is_same(stored, self.compute_3d(id)),
                "{}: {stored} is stored, not {}",
                self.path_of(id),
                self.compute_3d(id)
            );
            return stored;
        }
        self.totals.add_walk();
        self.compute_3d(id)
    }

    /// Multiplies in the same order as an update, for the same bits.
    fn compute_3d(&self, id: NodeId) -> Affine3A {
        let mut chain = vec![id];
        while let Some(parent) = self.parent_3d(chain[chain.len() - 1]) {
            chain.push(parent);
        }
        let local = |id: &NodeId| self.transforms_3d.local(id.index).transform.matrix();
        let locals = chain.iter().rev().map(local);
        locals.reduce(|above, m| above * m).expect("one at least")
    }

    /// What is stored for a 3D node, if it holds now: nothing above it changed
    /// since the last update.
    fn settled_3d(&self, id: NodeId) -> Option<Affine3A> {
        if !self.order.is_in_tree(id.index) {
            return None;
        }
        let mut at = Some(id);
        while let Some(id) = at {
            let n = self.node(id)?;
            // As of the last time that the node was looked at in 2D, which is
            // when a change of its kind is noticed.
            if !n.kind.is_3d() {
                let was_other = !matches!(n.role, Role::Spatial3D | Role::Unknown);
                was_other.then_some(())?;
                break;
            }
            let is_noted = self.touched.has(id.index, PLACE_3D);
            if n.role != Role::Spatial3D || is_noted {
                return None;
            }
            at = n.parent;
        }
        self.transforms_3d.get(id.index).map(|p| p.global)
    }

    /// The next update places this node and the 3D nodes below it anew.
    pub(crate) fn note_3d(&mut self, id: NodeId) {
        if self.touched.add(id.index, PLACE_3D) != 0 {
            self.transforms_3d.noted.push(id.index);
        }
    }

    /// The node has become 3D, or is no longer: it and its children start at
    /// another place.
    pub(crate) fn note_new_role_3d(&mut self, id: NodeId) {
        if self.is_3d(id) {
            self.note_3d(id);
        }
        let children = self.node(id).map_or(0, |n| n.children.len());
        for i in 0..children {
            let child = self.node(id).map(|n| n.children[i]);
            if let Some(child) = child.filter(|&c| self.is_3d(c)) {
                self.note_3d(child);
            }
        }
    }

    /// Updates the stored global transforms of the 3D nodes that were noted and
    /// of those below them. Kinds that changed must be noted already.
    pub(crate) fn update_transforms_3d(&mut self) {
        if self.transforms_3d.noted.is_empty() {
            return;
        }
        let mut table = std::mem::take(&mut self.transforms_3d);
        let mut noted = std::mem::take(&mut table.noted);
        let mut placed = 0;
        for &slot in &noted {
            // Unless it was below one of the others.
            if !self.touched.has(slot, PLACE_3D) {
                continue;
            }
            // Another node may have the slot by now.
            let node = self.node_at(slot).filter(|(_, n)| n.kind.is_3d());
            let Some((id, _)) = node.filter(|_| self.order.is_in_tree(slot)) else {
                self.touched.remove(slot, PLACE_3D);
                continue;
            };
            placed += self.place_branch_3d(self.highest_noted(id), &mut table);
        }
        self.totals.add_nodes(noted.len() + placed);
        self.totals.add_transforms(placed);
        noted.clear();
        table.noted = noted;
        self.transforms_3d = table;
    }

    /// The last noted node on the way up from `id`, a noted one, through 3D
    /// parents: no node is placed twice when that one goes first.
    fn highest_noted(&self, id: NodeId) -> NodeId {
        let (mut highest, mut at) = (id, id);
        while let Some(parent) = self.parent_3d(at) {
            if self.touched.has(parent.index, PLACE_3D) {
                highest = parent;
            }
            at = parent;
        }
        highest
    }

    /// Places `top` and all nodes reached from it through 3D children. Returns
    /// how many.
    fn place_branch_3d(&self, top: NodeId, table: &mut Transforms3D) -> usize {
        let mut placed = 0;
        let mut place = |table: &mut Transforms3D, id: NodeId, above: Option<Affine3A>| {
            let Some(n) = self.node(id).filter(|n| n.kind.is_3d()) else {
                return;
            };
            let local = table.entry(id.index).local.transform.matrix();
            table.store(id.index, above.map_or(local, |above| above * local));
            self.touched.remove(id.index, PLACE_3D);
            if !n.children.is_empty() {
                table.stack.push(id);
            }
            placed += 1;
        };
        let above = self.parent_3d(top).map(|p| table.entry(p.index).global);
        place(table, top, above);
        while let Some(id) = table.stack.pop() {
            let above = table.entry(id.index).global;
            for &child in self.node(id).map_or(&[][..], |n| &n.children) {
                place(table, child, Some(above));
            }
        }
        placed
    }

    /// Computes the global transforms of all 3D nodes anew, from the root down,
    /// and compares them with the stored ones. Only in unit tests.
    #[cfg(test)]
    pub(crate) fn check_transforms_3d(&self) {
        assert!(self.transforms_3d.noted.is_empty());
        let mut stack = vec![(self.root(), None)];
        while let Some((id, above)) = stack.pop() {
            let Some(n) = self.node(id) else { continue };
            let global = n.kind.is_3d().then(|| {
                let local = self.transforms_3d.local(id.index).transform.matrix();
                above.map_or(local, |above: Affine3A| above * local)
            });
            if let Some(global) = global {
                let path = self.path_of(id);
                let stored = self.transforms_3d.get(id.index).expect(&path).global;
                assert!(
                    is_same(stored, global),
                    "{path}: {stored} is stored, not {global}"
                );
            }
            assert!(!self.touched.has(id.index, PLACE_3D));
            stack.extend(n.children.iter().map(|&c| (c, global)));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::mixed_3d;

    /// With `check_transforms_3d` after each update.
    #[test]
    fn random_trees_are_stored_right() {
        for seed in 1000..1012 {
            mixed_3d::play(seed);
        }
    }
}

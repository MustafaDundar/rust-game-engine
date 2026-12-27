//! Where 3D nodes are. Their transforms are not in `NodeData`: they change only
//! through the methods here, so nodes that rest cost nothing, and 2D nodes do
//! not carry them.
//!
//! Only a parent that is 3D itself moves a 3D node. A change *notes* the node
//! that it was made to: it sets the bit `PLACE_3D` and puts the slot into
//! `Transforms3D::noted`. The next update places that node and all 3D nodes
//! below it. For the others in the tree, what is stored holds.

use glam::{Affine3, Affine3A, Mat3, Quat, Vec3};

use crate::touched::{CLEAR_3D, PLACE_3D};
use crate::transform_3d::is_same_rotation;
use crate::transforms::Role;
use crate::{NodeId, SceneTree, Transform3D};

/// All that a 3D node has of its own to say where it is.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Local3D {
    pub transform: Transform3D,
    /// The angles in degrees that were last given for its rotation, which does
    /// not tell 270 from -90, nor yaw from roll when it looks straight up.
    angles: Vec3,
}

impl Local3D {
    /// The angles that were given, as long as the rotation is the one that they
    /// make; else some that make it.
    pub fn rotation_degrees(&self) -> Vec3 {
        if is_same_rotation(turn(self.angles), self.transform.rotation) {
            self.angles
        } else {
            self.transform.euler().map(f32::to_degrees)
        }
    }

    pub fn set_rotation_degrees(&mut self, degrees: Vec3) {
        self.angles = degrees;
        self.transform.rotation = turn(degrees);
    }
}

pub(crate) fn turn(degrees: Vec3) -> Quat {
    Transform3D::from_euler(Vec3::ZERO, degrees.map(f32::to_radians)).rotation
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
    /// Slots whose bit `CLEAR_3D` is set. Empty between uses, like `stack`; kept
    /// for their memory.
    clear: Vec<u32>,
    stack: Vec<NodeId>,
}

impl Transforms3D {
    /// Whether there never was a 3D node.
    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Whether there is or was a 3D node, or one that was only just noted.
    pub fn was_used(&self) -> bool {
        !self.is_empty() || self.has_noted()
    }

    /// Whether something changed since the last update.
    pub fn has_noted(&self) -> bool {
        !self.noted.is_empty()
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

/// The axis that points along `direction` the least.
fn least_along(direction: Vec3) -> Vec3 {
    let d = direction.abs();
    if d.x <= d.y && d.x <= d.z {
        Vec3::X
    } else if d.y <= d.z {
        Vec3::Y
    } else {
        Vec3::Z
    }
}

/// Up to this part of the largest number that went into it, a difference of two
/// places may be nothing but rounding.
const ROUNDING: f32 = 2e-6;

/// Whether the axes of a matrix lie in one plane, as well as can be told: turned
/// after it was scaled to nothing, its determinant is not exactly 0.
fn is_flat(m: &Mat3) -> bool {
    let axes = [m.x_axis, m.y_axis, m.z_axis].map(|a| a.try_normalize());
    let [Some(x), Some(y), Some(z)] = axes else {
        return true;
    };
    x.cross(y).dot(z).abs() <= FLAT
}

/// The volume between three axes of length 1 that may come from rounding.
const FLAT: f32 = 5e-6;

/// Whether two transforms have the same bits; NaN is NaN.
#[cfg(test)]
fn is_same(a: Affine3A, b: Affine3A) -> bool {
    let (a, b) = (a.to_cols_array(), b.to_cols_array());
    let mut numbers = a.into_iter().zip(b);
    numbers.all(|(a, b)| a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan())
}

impl SceneTree {
    pub(crate) fn is_3d(&self, id: NodeId) -> bool {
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

    /// The rotation of a 3D node in degrees: `y` (yaw), then `x` (pitch), then
    /// `z` (roll), as in Godot. These are the angles that were set, also those
    /// beyond a half turn, unless the rotation was changed in another way since.
    pub fn rotation_degrees_3d(&self, id: NodeId) -> Vec3 {
        if !self.is_3d(id) {
            return Vec3::ZERO;
        }
        self.transforms_3d.local(id.index).rotation_degrees()
    }

    pub fn set_rotation_degrees_3d(&mut self, id: NodeId, degrees: Vec3) {
        if !self.is_3d(id) {
            return self.warn_not_3d("set_rotation_degrees_3d", id);
        }
        let mut local = self.transforms_3d.local(id.index);
        local.set_rotation_degrees(degrees);
        self.set_local_3d(id, local);
    }

    pub(crate) fn local_3d(&self, id: NodeId) -> Option<Local3D> {
        self.is_3d(id).then(|| self.transforms_3d.local(id.index))
    }

    /// Like [`Self::set_transform_3d`], with the angles. The node is 3D.
    pub(crate) fn set_local_3d(&mut self, id: NodeId, local: Local3D) {
        self.set_transform_3d(id, local.transform);
        self.transforms_3d.set_local(id.index, local);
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

    /// The up-to-date global position of a 3D node.
    pub fn global_position_3d(&self, id: NodeId) -> Vec3 {
        self.global_3d(id).translation.into()
    }

    /// The up-to-date global rotation of a 3D node. Below parents that mirror or
    /// skew it no rotation tells how it is turned: use
    /// [`Self::global_forward_3d`] for where it looks.
    pub fn global_rotation_3d(&self, id: NodeId) -> Quat {
        Transform3D::from_affine(&self.global_transform_3d(id)).rotation
    }

    /// Where -Z of a 3D node points in the world (length 1).
    pub fn global_forward_3d(&self, id: NodeId) -> Vec3 {
        let global = self.global_transform_3d(id);
        let forward = global.transform_vector3(Vec3::NEG_Z).try_normalize();
        forward.unwrap_or_else(|| Transform3D::from_affine(&global).forward())
    }

    /// Moves, turns and scales a 3D node so that its global transform is
    /// `global`. Skew is lost: a node has none of its own. Returns false, and
    /// changes nothing, if a parent is scaled to nothing.
    ///
    /// [`Self::reparent`] keeps the local transform. To keep the global one:
    ///
    /// ```
    /// use rge_core::prelude::*;
    /// let mut tree = SceneTree::new();
    /// let root = tree.root();
    /// let hand = tree.add_child(root, Node::node3d("Hand").with_position_3d(vec3(1.0, 2.0, 0.0)));
    /// let cup = tree.add_child(root, Node::node3d("Cup").with_position_3d(vec3(1.0, 2.5, 0.0)));
    /// let global = tree.global_transform_3d(cup);
    /// tree.reparent(cup, hand);
    /// tree.set_global_transform_3d(cup, global);
    /// assert_eq!(tree.transform_3d(cup).unwrap().position, vec3(0.0, 0.5, 0.0));
    /// ```
    pub fn set_global_transform_3d(&mut self, id: NodeId, global: Affine3) -> bool {
        let Some(to_parent) = self.to_parent_3d("set_global_transform_3d", id) else {
            return false;
        };
        let local = to_parent.map_or(global, |m| m * global);
        self.set_transform_3d(id, Transform3D::from_affine(&local));
        true
    }

    /// Moves a 3D node so that its global position is `position`. Returns false,
    /// and changes nothing, if a parent is scaled to nothing.
    pub fn set_global_position_3d(&mut self, id: NodeId, position: Vec3) -> bool {
        let Some(to_parent) = self.to_parent_3d("set_global_position_3d", id) else {
            return false;
        };
        let mut t = self.transforms_3d.local(id.index).transform;
        t.position = to_parent.map_or(position, |m| m.transform_point3(position));
        self.set_transform_3d(id, t);
        true
    }

    /// From the space of a 3D node to the world.
    pub fn to_global_3d(&self, id: NodeId, local: Vec3) -> Vec3 {
        self.global_transform_3d(id).transform_point3(local)
    }

    /// From the world to the space of a 3D node. Not finite if the node or a
    /// parent is scaled to nothing.
    pub fn to_local_3d(&self, id: NodeId, global: Vec3) -> Vec3 {
        let to_local = self.global_transform_3d(id).inverse();
        to_local.transform_point3(global)
    }

    /// Turns a 3D node so that its -Z points at `target`, a global position, and
    /// its Y as far to `up` as it can (mostly `Vec3::Y`). It keeps its position
    /// and scale. Holds below parents that are scaled or mirrored, too.
    ///
    /// Returns false, and changes nothing, if `target` is where the node is (or
    /// so near that the numbers cannot tell), if a parent is scaled to nothing
    /// or if a number is not finite. If `up` is
    /// zero or along the way to the target, another direction replaces it.
    pub fn look_at_3d(&mut self, id: NodeId, target: Vec3, up: Vec3) -> bool {
        // In the parent's space, where the rotation counts.
        let Some(to_parent) = self.to_parent_3d("look_at_3d", id) else {
            return false;
        };
        let to_parent = to_parent.unwrap_or(Affine3::IDENTITY);
        let mut t = self.transforms_3d.local(id.index).transform;
        // The way is measured in the world, where the target was given.
        let from = self.global_position_3d(id);
        let way = target - from;
        let parent = self.parent_3d(id).map(|p| self.global_position_3d(p));
        let terms = [target, from, parent.unwrap_or_default()];
        let largest = terms.map(|v| v.abs().max_element()).into_iter();
        let is_there = way.abs().max_element() <= largest.fold(0.0, f32::max) * ROUNDING;
        let back = to_parent.transform_vector3(-way).try_normalize();
        let Some(back) = back.filter(|_| !is_there && up.is_finite()) else {
            let path = self.path_of(id);
            log::warn!("look_at_3d: no direction from '{path}' to {target} with {up} as up");
            return false;
        };
        let up = to_parent.transform_vector3(up).try_normalize();
        let right = up.map(|up| up.cross(back));
        let right = right.filter(|r| r.length_squared() > 1e-10);
        let right = right.unwrap_or_else(|| {
            let path = self.path_of(id);
            log::warn!("look_at_3d: up is zero or along the direction of '{path}'");
            least_along(back).cross(back)
        });
        let right = right.normalize();
        let axes = Mat3::from_cols(right, back.cross(right), back);
        // A negative scale turns axes around: they must point the other way
        // before. Two of them, or none, or it would be no rotation.
        let [y, z] = [t.scale.y, t.scale.z].map(|s| if s < 0.0 { -1.0 } else { 1.0 });
        let axes = axes * Mat3::from_diagonal(Vec3::new(y * z, y, z));
        t.rotation = Quat::from_mat3(&axes);
        self.set_transform_3d(id, t);
        true
    }

    /// From the world to the space that the transform of a 3D node is in: its
    /// parent's, or `Some(None)` if that is the world. A warning and `None` if
    /// there is no way back, or if the node is not 3D.
    fn to_parent_3d(&self, method: &str, id: NodeId) -> Option<Option<Affine3>> {
        if !self.is_3d(id) {
            self.warn_not_3d(method, id);
            return None;
        }
        let Some(parent) = self.parent_3d(id) else {
            return Some(None);
        };
        let global = self.global_transform_3d(parent);
        let inverse = global.inverse();
        if is_flat(&global.matrix3) || !inverse.is_finite() {
            let path = self.path_of(parent);
            log::warn!("{method}: '{path}' is scaled to nothing, or not finite");
            return None;
        }
        Some(Some(inverse))
    }

    /// The global transform as of the last update, if there was one since the
    /// node was added.
    pub(crate) fn stored_3d(&self, id: NodeId) -> Option<Affine3A> {
        self.transforms_3d.get(id.index).map(|p| p.global)
    }

    pub(crate) fn global_3d(&self, id: NodeId) -> Affine3A {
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
        self.note_space_3d(id);
        if self.touched.add(id.index, PLACE_3D) != 0 {
            self.transforms_3d.noted.push(id.index);
        }
    }

    /// The node has become 3D, or is no longer: it and its children start at
    /// another place. Cold, so that placing 2D nodes stays as quick as it was.
    #[cold]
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
            placed += self.place_branch_3d(self.highest_noted(id, &mut table.clear), &mut table);
        }
        self.totals
            .add_nodes(noted.len() + placed + table.clear.len());
        self.totals.add_transforms(placed);
        for slot in table.clear.drain(..) {
            self.touched.remove(slot, CLEAR_3D);
        }
        noted.clear();
        table.noted = noted;
        self.transforms_3d = table;
    }

    /// The last noted node on the way up from `id`, a noted one, through 3D
    /// parents: no node is placed twice when that one goes first.
    ///
    /// Those above it get the bit `CLEAR_3D` and go into `clear`, so that in one
    /// update no node is climbed over twice: up to the highest noted one all are
    /// placed right after this.
    fn highest_noted(&self, id: NodeId, clear: &mut Vec<u32>) -> NodeId {
        let (mut highest, mut at) = (id, id);
        let before = clear.len();
        while let Some(parent) = self.parent_3d(at) {
            if self.touched.has(parent.index, CLEAR_3D) {
                break;
            }
            if self.touched.has(parent.index, PLACE_3D) {
                highest = parent;
                clear.truncate(before);
            } else {
                clear.push(parent.index);
            }
            at = parent;
        }
        for &slot in &clear[before..] {
            self.touched.put(slot, CLEAR_3D);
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
            assert!(!self.touched.has(id.index, PLACE_3D | CLEAR_3D));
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

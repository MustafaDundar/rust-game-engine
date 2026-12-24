//! What the stored global transforms were computed from, and which nodes may
//! have changed since. The functions that compute them are in `scene.rs`.
//!
//! Every node in the tree is *pending* or placed. Placed means that
//! `NodeData::global` and `below` follow from those stored in its parent, from
//! its own `role` and `Transforms::inputs`, and from `Transforms::areas`.
//! Pending nodes are in `Transforms::branches` or `leaves`; the next update
//! places them.

use crate::node::Space;
use crate::{Affine2, NodeData, NodeId, NodeKind, Rect2, Transform2D, Vec2};

/// What a node's kind means for its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Pending, whatever else is stored.
    Unknown,
    /// At the origin, wherever its parent is.
    Plain,
    Spatial,
    /// The same as `Plain`: its place is in 3D (see `transforms_3d.rs`).
    Spatial3D,
    Layer,
    /// A layer that follows the safe area.
    SafeLayer,
}

impl Role {
    pub fn of(kind: &NodeKind) -> Self {
        match kind {
            NodeKind::CanvasLayer {
                follow_safe_area: true,
                ..
            } => Role::SafeLayer,
            NodeKind::CanvasLayer { .. } => Role::Layer,
            _ => match kind.space() {
                Space::Canvas => Role::Spatial,
                Space::World3D => Role::Spatial3D,
                Space::None => Role::Plain,
            },
        }
    }

    pub fn is_layer(self) -> bool {
        matches!(self, Role::Layer | Role::SafeLayer)
    }

    /// The area for the children of a node that is itself in `area`.
    pub fn below(self, area: Area) -> Area {
        match (self, area) {
            (Role::SafeLayer, _) => Area::Safe,
            (Role::Layer, _) | (_, Area::Whole) => Area::Whole,
            // They are inside already, through their parents.
            (_, Area::Safe | Area::InSafe) => Area::InSafe,
        }
    }
}

/// What nodes are placed and anchored in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Area {
    /// The whole viewport.
    Whole,
    Safe,
    /// As large as the safe area, but at the origin.
    InSafe,
}

/// All of a node's own that its global transform depends on, besides its role.
/// Equal means the same bits: 0 and -0 differ, and NaN is itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Inputs {
    transform: Transform2D,
    anchor: Vec2,
}

impl Inputs {
    fn of(node: &NodeData) -> Self {
        Self {
            transform: node.transform,
            anchor: node.anchor.unwrap_or(Vec2::ZERO),
        }
    }
}

impl PartialEq for Inputs {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (&self.transform, &other.transform);
        let pairs = [
            (a.position.x, b.position.x),
            (a.position.y, b.position.y),
            (a.rotation, b.rotation),
            (a.scale.x, b.scale.x),
            (a.scale.y, b.scale.y),
            (self.anchor.x, other.anchor.x),
            (self.anchor.y, other.anchor.y),
        ];
        pairs.iter().all(|(a, b)| a.to_bits() == b.to_bits())
    }
}

/// The viewport and its safe area. Equal means the same bits.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Areas {
    pub whole: Rect2,
    pub safe: Rect2,
}

impl Areas {
    pub fn rect(&self, area: Area) -> Rect2 {
        match area {
            Area::Whole => self.whole,
            Area::Safe => self.safe,
            Area::InSafe => Rect2::new(Vec2::ZERO, self.safe.size),
        }
    }

    /// Whether the safe area is not the whole viewport.
    pub fn has_insets(&self) -> bool {
        bits(self.whole) != bits(self.safe)
    }
}

impl PartialEq for Areas {
    fn eq(&self, other: &Self) -> bool {
        bits(self.whole) == bits(other.whole) && bits(self.safe) == bits(other.safe)
    }
}

fn bits(r: Rect2) -> [u32; 4] {
    [r.position.x, r.position.y, r.size.x, r.size.y].map(f32::to_bits)
}

/// Whether two transforms have the same bits; NaN is NaN.
#[cfg(test)]
pub(crate) fn is_same(a: Affine2, b: Affine2) -> bool {
    let numbers = a.to_cols_array().into_iter().zip(b.to_cols_array());
    let mut numbers = numbers.into_iter();
    numbers.all(|(a, b)| a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan())
}

#[derive(Default)]
pub(crate) struct Transforms {
    /// The slots of nodes that may have changed since the last update: those
    /// that had children when they were noted, and the others. An update that is
    /// done with one takes it out of `SceneTree::touched` first.
    pub branches: Vec<u32>,
    pub leaves: Vec<u32>,
    /// Some of the `leaves` may have children by now.
    pub has_grown: bool,
    /// By slot: what the stored transform was computed from. Only updates need
    /// it, and nodes are quicker to draw without it in between.
    inputs: Vec<Inputs>,
    /// As they were at the last update.
    pub areas: Areas,
    /// Empty between uses, like `sorted`; kept for their memory.
    pub stack: Vec<NodeId>,
    /// Keys of the tree order, with the slots.
    pub sorted: Vec<(u64, u32)>,
}

impl Transforms {
    /// Whether the stored global transform is not the one for the node as it is.
    pub fn is_pending(&self, slot: u32, node: &NodeData) -> bool {
        self.is_pending_as(Role::of(&node.kind), slot, node)
    }

    /// The same for a node whose kind has this role.
    pub fn is_pending_as(&self, role: Role, slot: u32, node: &NodeData) -> bool {
        node.role != role || self.inputs.get(slot as usize) != Some(&Inputs::of(node))
    }

    /// Computes and stores the node's global transform, from the parent's
    /// (`above`) and the area that the parent has for its children. `role` is that
    /// of its kind.
    pub fn place(
        &mut self,
        role: Role,
        slot: u32,
        node: &mut NodeData,
        above: Affine2,
        area: Area,
        areas: &Areas,
    ) {
        let i = slot as usize;
        if self.inputs.len() <= i {
            let none = Inputs {
                transform: Transform2D::IDENTITY,
                anchor: Vec2::ZERO,
            };
            self.inputs.resize(i + 1, none);
        }
        self.inputs[i] = Inputs::of(node);
        node.role = role;
        node.below = node.role.below(area);
        node.global = match node.role {
            Role::Layer | Role::SafeLayer => node.local_affine(areas.whole),
            Role::Spatial => above * node.local_affine(areas.rect(area)),
            Role::Plain | Role::Spatial3D | Role::Unknown => Affine2::IDENTITY,
        };
    }

    /// The node in this slot may change in a way that matters here. It is in
    /// neither list yet.
    pub fn touch(&mut self, slot: u32, has_children: bool) {
        match has_children {
            true => self.branches.push(slot),
            false => self.leaves.push(slot),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::touched::TRANSFORMS;
    use crate::{Node, SceneTree};

    #[test]
    fn only_children_of_a_layer_are_moved_to_the_corner() {
        let plain = Role::Spatial;
        for area in [Area::Whole, Area::Safe, Area::InSafe] {
            assert_eq!(Role::SafeLayer.below(area), Area::Safe);
            assert_eq!(Role::Layer.below(area), Area::Whole);
            assert_eq!(plain.below(area), Role::Plain.below(area));
            assert_eq!(plain.below(area), Role::Spatial3D.below(area));
        }
        assert_eq!(plain.below(Area::Whole), Area::Whole);
        assert_eq!(plain.below(Area::Safe), Area::InSafe);
        assert_eq!(plain.below(Area::InSafe), Area::InSafe);
    }

    #[test]
    fn areas_compare_bits() {
        let rect = |x| Rect2::new(Vec2::new(x, 0.0), Vec2::ONE);
        let areas = |x| Areas {
            whole: rect(0.0),
            safe: rect(x),
        };
        assert!(areas(0.0) == areas(0.0) && !areas(0.0).has_insets());
        assert!(areas(0.0) != areas(-0.0));
        assert!(areas(f32::NAN) == areas(f32::NAN));
        assert!(areas(5.0).has_insets());
        let inside = areas(5.0).rect(Area::InSafe);
        assert_eq!(inside, rect(0.0));
    }

    #[test]
    fn a_slot_is_noted_once() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let mut ids = Vec::new();
        for i in 0..100 {
            // Never updated, and most slots are used again and again.
            let id = tree.add_child(root, Node::node2d("N"));
            tree.node_mut(id).unwrap().transform.position.x = 1.0;
            tree.node_mut(id).unwrap().transform.position.y = 1.0;
            ids.push(id);
            if i % 10 != 0 {
                tree.queue_free(id);
                tree.flush_free();
            }
        }
        let touched = |t: &SceneTree| t.transforms.branches.len() + t.transforms.leaves.len();
        assert_eq!(touched(&tree), 11);
        tree.update_transforms();
        assert_eq!(touched(&tree), 0);
        let is_noted = |id: &NodeId| tree.touched.has(id.index, TRANSFORMS);
        assert!(!ids.iter().any(is_noted));
        // Handles to nodes that are gone, and of another tree.
        for &id in &ids {
            SceneTree::new().node_mut(id);
            tree.node_mut(id);
        }
        tree.update_transforms();
        assert_eq!(touched(&tree), 0);
    }

    /// A parent that was moved without `node_mut` knowing, and its child.
    fn missed_change() -> (SceneTree, NodeId) {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let parent = tree.add_child(root, Node::node2d("Parent"));
        let child = tree.add_child(parent, Node::node2d("Child"));
        tree.update_transforms();
        tree.untouched_mut(parent).unwrap().transform.position.x = 1.0;
        (tree, child)
    }

    #[test]
    #[should_panic = "/root/Parent"]
    fn an_update_notices_a_missed_change() {
        let (mut tree, _) = missed_change();
        tree.update_transforms();
    }

    #[test]
    #[should_panic = "/root/Parent/Child"]
    fn a_read_notices_a_missed_change() {
        let (tree, child) = missed_change();
        tree.global_transform(child);
    }
}

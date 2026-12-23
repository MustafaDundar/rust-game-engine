//! Counts of the work the engine does, for benchmarks and tests.
//!
//! Timings vary from machine to machine; these numbers do not, so tests can
//! hold them to a limit.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Work done by a [`crate::SceneTree`] since it was created. Take the value
/// before and after some frames and compare them with [`Counters::since`].
///
/// ```
/// # use rge_core::*;
/// let mut tree = SceneTree::new();
/// let before = tree.counters();
/// tree.process_step(1.0 / 60.0);
/// let frame = tree.counters().since(before);
/// assert!(frame.nodes_visited > 0);
/// assert_eq!(frame.pairs_tested, 0);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Nodes looked at by each system: every node by the few that walk the
    /// whole tree, else the nodes of some kinds, in a group or with a script.
    /// Also those looked at to keep such lists up to date, to find a child by
    /// its name, and to add, move or free a node.
    pub nodes_visited: u64,
    /// Global transforms computed and stored, in 2D and 3D.
    pub transforms_updated: u64,
    /// Calls of [`crate::SceneTree::global_transform`] and
    /// [`crate::SceneTree::global_transform_3d`], also by the engine, that
    /// computed the transform on the way up the tree instead of returning the
    /// stored one. The others look at each node up to the root too, to see that
    /// nothing changed; no counter tells how many those are.
    pub transforms_walked: u64,
    /// Pairs of shapes compared to find collisions, whether or not they touch:
    /// bodies, areas, ray casts and `move_and_slide`. Only shapes that may be
    /// near each other, on layers that fit, are compared, and no two rigid
    /// bodies that sleep.
    pub pairs_tested: u64,
    /// Boxes looked at to find what is near enough to be compared.
    pub boxes_tested: u64,
    /// Items put into draw lists.
    pub draw_items: u64,
}

impl Counters {
    /// What was counted after `earlier` was read.
    pub fn since(self, earlier: Counters) -> Counters {
        Counters {
            nodes_visited: self.nodes_visited.wrapping_sub(earlier.nodes_visited),
            transforms_updated: self
                .transforms_updated
                .wrapping_sub(earlier.transforms_updated),
            transforms_walked: self
                .transforms_walked
                .wrapping_sub(earlier.transforms_walked),
            pairs_tested: self.pairs_tested.wrapping_sub(earlier.pairs_tested),
            boxes_tested: self.boxes_tested.wrapping_sub(earlier.boxes_tested),
            draw_items: self.draw_items.wrapping_sub(earlier.draw_items),
        }
    }
}

/// The running totals. Atomic because walks and ray casts borrow the tree
/// immutably; loops add their total once at the end, so counting costs nothing
/// that can be measured.
#[derive(Debug, Default)]
pub(crate) struct Totals {
    nodes_visited: AtomicU64,
    transforms_updated: AtomicU64,
    transforms_walked: AtomicU64,
    pairs_tested: AtomicU64,
    boxes_tested: AtomicU64,
    draw_items: AtomicU64,
}

impl Totals {
    /// For checks, which must not count.
    #[cfg(test)]
    pub(crate) fn set(&self, to: Counters) {
        self.nodes_visited.store(to.nodes_visited, Relaxed);
        self.transforms_updated
            .store(to.transforms_updated, Relaxed);
        self.transforms_walked.store(to.transforms_walked, Relaxed);
        self.pairs_tested.store(to.pairs_tested, Relaxed);
        self.boxes_tested.store(to.boxes_tested, Relaxed);
        self.draw_items.store(to.draw_items, Relaxed);
    }

    pub(crate) fn add_nodes(&self, n: usize) {
        self.nodes_visited.fetch_add(n as u64, Relaxed);
    }

    pub(crate) fn add_transforms(&self, n: usize) {
        self.transforms_updated.fetch_add(n as u64, Relaxed);
    }

    pub(crate) fn add_walk(&self) {
        self.transforms_walked.fetch_add(1, Relaxed);
    }

    pub(crate) fn add_pairs(&self, n: usize) {
        self.pairs_tested.fetch_add(n as u64, Relaxed);
    }

    pub(crate) fn add_boxes(&self, n: usize) {
        self.boxes_tested.fetch_add(n as u64, Relaxed);
    }

    pub(crate) fn add_draw_items(&self, n: usize) {
        self.draw_items.fetch_add(n as u64, Relaxed);
    }
}

impl crate::SceneTree {
    /// How much work this tree has done so far (see [`Counters`]).
    pub fn counters(&self) -> Counters {
        Counters {
            nodes_visited: self.totals.nodes_visited.load(Relaxed),
            transforms_updated: self.totals.transforms_updated.load(Relaxed),
            transforms_walked: self.totals.transforms_walked.load(Relaxed),
            pairs_tested: self.totals.pairs_tested.load(Relaxed),
            boxes_tested: self.totals.boxes_tested.load(Relaxed),
            draw_items: self.totals.draw_items.load(Relaxed),
        }
    }
}

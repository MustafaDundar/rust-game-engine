//! Which nodes were noted because they may have changed, and by whom.

use std::cell::Cell;

/// Who follows changes: each keeps its own list of the nodes to look at again.
pub(crate) const LISTS: u8 = 1;
pub(crate) const NAMES: u8 = 2;
pub(crate) const TRANSFORMS: u8 = 4;
pub(crate) const SPACE: u8 = 8;
/// Not a list: what `Space2D` knows below this node may come from another place
/// of it than the stored one, or than the one before.
pub(crate) const MOVED: u8 = 16;
/// Nodes whose global transform in 3D is out of date, and that of all below.
pub(crate) const PLACE_3D: u8 = 32;
/// Only during an update in 3D: neither this node nor any above it has
/// `PLACE_3D`.
pub(crate) const CLEAR_3D: u8 = 64;
/// A 3D query needs the latest shape and place, even between transform updates.
pub(crate) const SPACE_3D: u8 = 128;

/// By slot: those that have the node on their list. All in one place, since
/// `SceneTree::node_mut` asks each time.
#[derive(Default)]
pub(crate) struct Touched(Vec<Cell<u8>>);

impl Touched {
    /// Returns those of `who` that must put the node on their list now.
    pub fn add(&mut self, slot: u32, who: u8) -> u8 {
        let i = slot as usize;
        if self.0.len() <= i {
            self.0.resize(i + 1, Cell::new(0));
        }
        let by = self.0[i].get_mut();
        let new = who & !*by;
        *by |= who;
        new
    }

    /// Sets bits of a slot that was added before.
    pub fn put(&self, slot: u32, who: u8) {
        if let Some(by) = self.0.get(slot as usize) {
            by.set(by.get() | who);
        }
    }

    /// The node is off that list. Returns whether it was on it.
    pub fn remove(&self, slot: u32, who: u8) -> bool {
        let Some(by) = self.0.get(slot as usize) else {
            return false;
        };
        by.replace(by.get() & !who) & who != 0
    }

    pub fn has(&self, slot: u32, who: u8) -> bool {
        self.0
            .get(slot as usize)
            .is_some_and(|by| by.get() & who != 0)
    }
}

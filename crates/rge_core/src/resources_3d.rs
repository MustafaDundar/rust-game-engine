//! What the registries of meshes and 3D materials have in common: ids that are
//! never given twice, and a number for each state that something was in.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// A number that was never given before in this program. All that tells states
/// apart takes its numbers here, so equal numbers mean the same content, also
/// when one renderer draws several trees.
pub(crate) fn next_version() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Relaxed) + 1
}

#[derive(Debug)]
pub(crate) struct Entry<T> {
    pub value: T,
    /// Another one after each `get_mut`.
    pub version: u64,
}

#[derive(Debug)]
pub(crate) struct Registry<T> {
    entries: HashMap<u32, Entry<T>>,
    /// The id that was given last. 0 is none.
    last: u32,
    /// Another one whenever something was added, changed or removed.
    pub changed: u64,
}

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            last: 0,
            changed: 0,
        }
    }
}

impl<T> Registry<T> {
    fn change(&mut self) -> u64 {
        self.changed = next_version();
        self.changed
    }

    pub fn add(&mut self, value: T) -> u32 {
        let entry = Entry {
            value,
            version: self.change(),
        };
        self.last += 1;
        self.entries.insert(self.last, entry);
        self.last
    }

    pub fn get(&self, id: u32) -> Option<&Entry<T>> {
        self.entries.get(&id)
    }

    /// To change it: it gets another version.
    pub fn get_mut(&mut self, id: u32) -> Option<&mut T> {
        if !self.entries.contains_key(&id) {
            return None;
        }
        let version = self.change();
        let entry = self.entries.get_mut(&id)?;
        entry.version = version;
        Some(&mut entry.value)
    }

    /// Like `get_mut`, for what does not count as a change.
    pub fn untouched_mut(&mut self, id: u32) -> Option<&mut Entry<T>> {
        self.entries.get_mut(&id)
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let was_there = self.entries.remove(&id).is_some();
        if was_there {
            self.change();
        }
        was_there
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_versions_are_given_once() {
        let (mut a, mut b) = (Registry::default(), Registry::default());
        assert_eq!((a.add('a'), b.add('b'), a.add('c')), (1, 1, 2));
        let version = |r: &Registry<char>, id| r.get(id).unwrap().version;
        assert_ne!(version(&a, 1), version(&b, 1), "also between two trees");
        let before = (version(&a, 1), version(&a, 2), a.changed);
        *a.get_mut(1).unwrap() = 'd';
        assert!(version(&a, 1) > before.0 && a.changed > before.2);
        assert_eq!(version(&a, 2), before.1);

        assert!(a.remove(2) && !a.remove(2));
        assert_eq!(a.add('e'), 3);
        let changed = a.changed;
        assert!(a.get(2).is_none() && a.get_mut(2).is_none() && a.get(0).is_none());
        assert!(a.untouched_mut(1).is_some());
        assert_eq!(a.changed, changed);
    }
}

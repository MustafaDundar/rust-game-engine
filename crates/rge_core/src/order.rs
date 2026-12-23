//! The tree order: every node after its parent and its earlier siblings.
//!
//! It is a linked list with room between the keys of neighbours, so adding,
//! moving or removing a node changes that node only, and comparing the places
//! of two nodes is comparing two numbers.

/// The link that ends the tree. Nodes after it are alive but in no tree: they
/// were added to a node while `exit_tree` announced its end.
const END: u32 = 0;
/// The root's link. The link of a slot is at its index + 1.
const ROOT: u32 = 1;
/// How far apart nodes are put where there is room.
const STEP: u64 = 1 << 32;

#[derive(Clone, Copy)]
struct Link {
    key: u64,
    prev: u32,
    next: u32,
}

const UNUSED: Link = Link {
    key: u64::MAX,
    prev: END,
    next: END,
};

/// Slots are given by their index in `SceneTree::slots`.
pub(crate) struct Order {
    /// A ring: the root, the tree, `END`, nodes outside the tree, the root.
    links: Vec<Link>,
    /// The link that was inserted last.
    newest: u32,
}

impl Order {
    /// Keys from here on are outside the tree.
    pub const END_OF_TREE: u64 = 1 << 63;

    /// A tree of only the root, in slot 0.
    pub fn new() -> Self {
        let link = |key, other| Link {
            key,
            prev: other,
            next: other,
        };
        Self {
            links: vec![link(Self::END_OF_TREE, ROOT), link(0, END)],
            newest: ROOT,
        }
    }

    /// A number that is higher for nodes later in the tree. It stays the same
    /// until the node is moved, or until `make_room`.
    pub fn key(&self, slot: u32) -> u64 {
        self.links
            .get(slot as usize + 1)
            .map_or(UNUSED.key, |l| l.key)
    }

    pub fn is_in_tree(&self, slot: u32) -> bool {
        self.key(slot) < Self::END_OF_TREE
    }

    /// The node after `slot`, or `None` at the end of the tree.
    pub fn next(&self, slot: u32) -> Option<u32> {
        match self.links[slot as usize + 1].next {
            END | ROOT => None,
            next => Some(next - 1),
        }
    }

    /// The last link: that of a node outside the tree, else `END`.
    fn end_of_ring(&self) -> u32 {
        self.links[ROOT as usize].prev
    }

    /// The gap after a link.
    fn gap(&self, link: u32) -> u64 {
        let Link { key, next, .. } = self.links[link as usize];
        let end = match next {
            ROOT => u64::MAX,
            next => self.links[next as usize].key,
        };
        end - key
    }

    /// Whether a node fits after `slot` without `make_room`.
    pub fn has_room(&self, slot: u32) -> bool {
        self.gap(slot + 1) > 1
    }

    /// The same for the next `insert_outside`.
    pub fn has_room_outside(&self) -> bool {
        self.gap(self.end_of_ring()) > 1
    }

    /// Puts a slot that has no place after another one, which `has_room`.
    pub fn insert(&mut self, slot: u32, after: u32) {
        self.insert_link(slot + 1, after + 1);
    }

    /// Puts a slot that has no place outside the tree.
    pub fn insert_outside(&mut self, slot: u32) {
        self.insert_link(slot + 1, self.end_of_ring());
    }

    fn insert_link(&mut self, link: u32, after: u32) {
        if self.links.len() <= link as usize {
            self.links.resize(link as usize + 1, UNUSED);
        }
        let gap = self.gap(after);
        debug_assert!(gap > 1, "no room after {after}");
        // The next node will likely go after this one, or else before it, as
        // the last one did. So it goes near one end of the gap, where its
        // neighbors are closest already, and leaves the rest free.
        let Link { key, prev, next } = self.links[after as usize];
        let little = (gap / 256).clamp(1, STEP);
        let goes_on = after == self.newest
            || [after, next].contains(&ROOT)
            || key - self.links[prev as usize].key <= self.gap(next);
        let key = key + if goes_on { little } else { gap - little };
        self.newest = link;
        self.links[link as usize] = Link {
            key,
            prev: after,
            next,
        };
        self.links[after as usize].next = link;
        self.links[next as usize].prev = link;
    }

    /// Takes a slot out.
    pub fn remove(&mut self, slot: u32) {
        let Link { prev, next, .. } = std::mem::replace(&mut self.links[slot as usize + 1], UNUSED);
        self.links[prev as usize].next = next;
        self.links[next as usize].prev = prev;
    }

    /// Gives every node a new key, evenly spread, without changing the order.
    pub fn make_room(&mut self) {
        let step = Self::END_OF_TREE / 2 / self.links.len() as u64;
        let (mut link, mut key) = (ROOT, 0);
        loop {
            if link == END {
                key = Self::END_OF_TREE;
            }
            self.links[link as usize].key = key;
            key += step;
            link = self.links[link as usize].next;
            if link == ROOT {
                break;
            }
        }
    }

    /// The keys of all slots as they are now, for `key_in`.
    pub fn keys(&self) -> Vec<u64> {
        self.links[ROOT as usize..].iter().map(|l| l.key).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slots in the tree, checking the keys and links on the way.
    fn check(order: &Order) -> Vec<u32> {
        let mut out = vec![0];
        while let Some(next) = order.next(*out.last().unwrap()) {
            assert!(order.key(next) > order.key(*out.last().unwrap()));
            assert!(order.is_in_tree(next));
            out.push(next);
        }
        for w in order.links.iter().filter(|l| l.key != UNUSED.key) {
            assert!(w.next == ROOT || order.links[w.next as usize].key > w.key);
        }
        out
    }

    #[test]
    fn nodes_fit_between_others_again_and_again() {
        let mut order = Order::new();
        order.insert(1, 0);
        order.insert(2, 1);
        order.insert_outside(3);
        // Always in the smaller half of the last gap, the worst that can happen.
        let (mut expected, mut at) = (vec![0, 1, 2], 1);
        let mut made_room = 0;
        for slot in 4..5000 {
            let after = expected[at];
            if !order.has_room(after) {
                order.make_room();
                made_room += 1;
            }
            order.insert(slot, after);
            expected.insert(at + 1, slot);
            if order.gap(slot + 1) < order.gap(after + 1) {
                at += 1;
            }
        }
        assert_eq!(check(&order), expected);
        assert!((1..1300).contains(&made_room), "{made_room}");
        assert!(!order.is_in_tree(3));
        order.remove(1);
        order.remove(3);
        expected.remove(1);
        assert_eq!(check(&order), expected);
        assert!(!order.is_in_tree(1));
    }

    #[test]
    fn a_run_backwards_rarely_needs_room() {
        // Three nodes at a time, always before the last ones: one after slot 1
        // and two more after that one.
        let mut order = Order::new();
        order.insert(1, 0);
        order.insert(2, 1);
        for _ in 0..3000 {
            let slot = order.links.len() as u32 - 1;
            order.insert(slot, 2);
        }
        let mut expected = Vec::new();
        let mut made_room = 0;
        for _ in 0..3000 {
            let slot = order.links.len() as u32 - 1;
            for (slot, after) in [(slot, 1), (slot + 1, slot), (slot + 2, slot + 1)] {
                if !order.has_room(after) {
                    order.make_room();
                    made_room += 1;
                }
                order.insert(slot, after);
            }
            expected.splice(0..0, [slot, slot + 1, slot + 2]);
        }
        assert_eq!(check(&order)[2..9002], expected);
        assert!(made_room < 10, "{made_room}");
    }

    #[test]
    fn random_places_rarely_need_room() {
        let mut order = Order::new();
        let mut random = 0x2545_f491_4f6c_dd1d_u64;
        let mut made_room = 0;
        for slot in 1..50_000 {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            let after = (random >> 33) as u32 % slot;
            if !order.has_room(after) {
                order.make_room();
                made_room += 1;
            }
            order.insert(slot, after);
        }
        assert_eq!(check(&order).len(), 50_000);
        assert!(made_room < 20, "{made_room}");
    }

    #[test]
    fn a_growing_run_rarely_needs_room() {
        let mut order = Order::new();
        order.insert(1, 0);
        order.insert(2, 1);
        let mut last = 1;
        let mut made_room = 0;
        for slot in 3..100_000 {
            if !order.has_room(last) {
                order.make_room();
                made_room += 1;
            }
            order.insert(slot, last);
            last = slot;
        }
        assert_eq!(check(&order).len(), 100_000);
        assert!(made_room < 20, "{made_room}");
    }
}

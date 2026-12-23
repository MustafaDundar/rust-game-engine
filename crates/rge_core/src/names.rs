//! Finds children by name, and free names, where a node has many children.

use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher, Hasher};

use crate::order::Order;
use crate::{NodeId, SceneTree};

/// With up to this many children, comparing with each is as fast.
pub(crate) const FEW: usize = 16;

/// An index of the children of each node that has many. It is made when a name
/// is first looked for.
#[derive(Default)]
pub(crate) struct Names {
    /// By the parent's slot.
    parents: HashMap<u32, Siblings>,
    /// By slot: the hash of the name that a node is listed under.
    listed: Vec<u64>,
    /// Slots whose name may have changed since.
    touched: Vec<u32>,
    is_touched: Vec<bool>,
}

#[derive(Default)]
struct Siblings {
    count: usize,
    /// By the hash of the name; whoever uses it compares the names too.
    by_name: HashMap<u64, Same, BuildHasherDefault<Hashed>>,
    /// For names that were taken: where to look for a free number.
    numbers: HashMap<String, Numbers>,
}

/// The slots of the children with one name. `add_child` never makes two, but
/// games can rename nodes as they like.
enum Same {
    One(u32),
    /// With their `Order` keys, so that the first child comes first.
    Many(BTreeSet<(u64, u32)>),
}

/// Every number from 2 up to `next` is taken, except for some in `free`.
struct Numbers {
    next: u32,
    free: BTreeSet<u32>,
}

/// Passes on keys that are hashes already.
#[derive(Default)]
struct Hashed(u64);

impl Hasher for Hashed {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!("only used for u64 keys")
    }
    fn write_u64(&mut self, hash: u64) {
        self.0 = hash;
    }
}

fn hash(name: &str) -> u64 {
    BuildHasherDefault::<DefaultHasher>::default().hash_one(name)
}

impl Siblings {
    fn insert(&mut self, order: &Order, name: u64, child: u32) {
        self.count += 1;
        match self.by_name.entry(name) {
            Entry::Vacant(e) => {
                e.insert(Same::One(child));
            }
            Entry::Occupied(mut e) => {
                let keyed = |slot| (order.key(slot), slot);
                match e.get_mut() {
                    Same::Many(all) => {
                        all.insert(keyed(child));
                    }
                    Same::One(other) => {
                        let all = BTreeSet::from([keyed(*other), keyed(child)]);
                        e.insert(Same::Many(all));
                    }
                }
            }
        }
    }

    fn remove(&mut self, order: &Order, name: u64, child: u32) {
        let Entry::Occupied(mut e) = self.by_name.entry(name) else {
            return;
        };
        let last = match e.get_mut() {
            Same::One(_) => true,
            Same::Many(all) => {
                all.remove(&(order.key(child), child));
                all.is_empty()
            }
        };
        if last {
            e.remove();
        }
        self.count -= 1;
    }

    fn find(&self, tree: &SceneTree, name: &str) -> Option<NodeId> {
        let is_it = |&slot: &u32| tree.node_at(slot).is_some_and(|(_, n)| n.name == name);
        let slot = match self.by_name.get(&hash(name))? {
            Same::One(slot) => Some(*slot).filter(is_it),
            Same::Many(all) => all.iter().map(|&(_, slot)| slot).find(is_it),
        };
        tree.node_at(slot?).map(|(id, _)| id)
    }

    /// "Coin12" is free again: as a number of "Coin" and of "Coin1".
    fn release(&mut self, name: &str) {
        if self.numbers.is_empty() {
            return;
        }
        let digits = name.bytes().rev().take_while(u8::is_ascii_digit).count();
        for at in name.len() - digits..name.len() {
            let (base, number) = name.split_at(at);
            let Ok(number) = number.parse() else { continue };
            // Numbers are written without zeros in front.
            if name.as_bytes()[at] == b'0' || number < 2 {
                continue;
            }
            let Some(n) = self.numbers.get_mut(base) else {
                continue;
            };
            if number < n.next {
                n.free.insert(number);
                // Starting over is quicker than remembering so many.
                if n.free.len() > self.count {
                    self.numbers.remove(base);
                }
            }
        }
    }
}

impl Names {
    /// The name of the node in this slot may change.
    pub fn touch(&mut self, slot: u32) {
        if self.parents.is_empty() {
            return;
        }
        let i = slot as usize;
        if self.is_touched.len() <= i {
            self.is_touched.resize(i + 1, false);
        }
        if !std::mem::replace(&mut self.is_touched[i], true) {
            self.touched.push(slot);
        }
    }

    /// Lists touched nodes under their new names.
    fn catch_up(&mut self, tree: &SceneTree) {
        for slot in std::mem::take(&mut self.touched) {
            self.is_touched[slot as usize] = false;
            let Some((_, node)) = tree.node_at(slot) else {
                continue;
            };
            let parent = node.parent.filter(|&p| tree.is_alive(p));
            let Some(siblings) = parent.and_then(|p| self.parents.get_mut(&p.index)) else {
                continue;
            };
            let old = self.listed[slot as usize];
            let new = hash(&node.name);
            if old != new {
                siblings.remove(&tree.order, old, slot);
                siblings.insert(&tree.order, new, slot);
                self.listed[slot as usize] = new;
                // The old name may have been a number that is free now.
                siblings.numbers.clear();
            }
        }
    }

    /// The up-to-date index of a node's children.
    fn siblings(&mut self, tree: &SceneTree, parent: NodeId) -> &mut Siblings {
        self.catch_up(tree);
        let listed = &mut self.listed;
        self.parents.entry(parent.index).or_insert_with(|| {
            let mut siblings = Siblings::default();
            let children = tree.node(parent).map_or(&[][..], |n| &n.children);
            for &c in children {
                let Some(node) = tree.node(c) else { continue };
                let name = hash(&node.name);
                list(listed, c.index, name);
                siblings.insert(&tree.order, name, c.index);
            }
            siblings
        })
    }

    /// The first child of that name.
    pub fn find(&mut self, tree: &SceneTree, parent: NodeId, name: &str) -> Option<NodeId> {
        self.siblings(tree, parent).find(tree, name)
    }

    /// `name`, or if a child has it, the first of `name2`, `name3`... that is
    /// free.
    pub fn free_name(&mut self, tree: &SceneTree, parent: NodeId, name: String) -> String {
        let siblings = self.siblings(tree, parent);
        let mut looked = 1;
        if siblings.find(tree, &name).is_none() {
            tree.totals.add_nodes(looked);
            return name;
        }
        if siblings.numbers.len() > siblings.count {
            siblings.numbers.clear();
        }
        let mut numbers = siblings.numbers.remove(&name).unwrap_or(Numbers {
            next: 2,
            free: BTreeSet::new(),
        });
        let free = loop {
            let number = numbers.free.pop_first().unwrap_or_else(|| {
                numbers.next += 1;
                numbers.next - 1
            });
            let candidate = format!("{name}{number}");
            looked += 1;
            if siblings.find(tree, &candidate).is_none() {
                break candidate;
            }
        };
        siblings.numbers.insert(name, numbers);
        tree.totals.add_nodes(looked);
        free
    }

    /// `child` got a parent.
    pub fn added(&mut self, order: &Order, parent: NodeId, child: NodeId, name: &str) {
        if let Some(siblings) = self.parents.get_mut(&parent.index) {
            let name = hash(name);
            siblings.insert(order, name, child.index);
            list(&mut self.listed, child.index, name);
        }
    }

    /// `child` is about to leave its parent.
    pub fn removed(&mut self, order: &Order, parent: NodeId, child: NodeId, name: &str) {
        let Some(siblings) = self.parents.get_mut(&parent.index) else {
            return;
        };
        let listed = self.listed[child.index as usize];
        siblings.remove(order, listed, child.index);
        if siblings.count < FEW / 2 {
            self.parents.remove(&parent.index);
        } else if hash(name) == listed {
            siblings.release(name);
        } else {
            siblings.numbers.clear();
        }
    }

    /// The node in this slot is about to be freed or moved: its children get
    /// other keys.
    pub fn forget(&mut self, parent: u32) {
        if !self.parents.is_empty() {
            self.parents.remove(&parent);
        }
    }

    /// Every node is about to get another key.
    pub fn clear(&mut self) {
        self.parents.clear();
    }
}

fn list(listed: &mut Vec<u64>, slot: u32, name: u64) {
    if listed.len() <= slot as usize {
        listed.resize(slot as usize + 1, 0);
    }
    listed[slot as usize] = name;
}

//! Which signals are connected to what.

use std::collections::{HashMap, HashSet};

use crate::NodeId;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Connection {
    pub target: NodeId,
    pub method: String,
}

/// Connections by source, with a way back from the targets, so that freeing a
/// node looks only at connections it is part of.
#[derive(Default)]
pub(crate) struct Connections {
    /// The connections of each source, by signal.
    from: HashMap<NodeId, Vec<(String, Vec<Connection>)>>,
    /// The sources connected to each target.
    to: HashMap<NodeId, HashSet<NodeId>>,
    /// Freed targets that are still in the lists of these sources. They are
    /// taken out together, since one source can have thousands.
    freed: HashMap<NodeId, HashSet<NodeId>>,
}

impl Connections {
    /// All connections of a source: (signal, connection).
    pub fn of(&self, source: NodeId) -> impl Iterator<Item = (&str, &Connection)> {
        let freed = self.freed.get(&source);
        let signals = self.from.get(&source).into_iter().flatten();
        signals
            .flat_map(|(signal, list)| list.iter().map(move |c| (signal.as_str(), c)))
            .filter(move |(_, c)| freed.is_none_or(|f| !f.contains(&c.target)))
    }

    /// The connections of one signal, in the order they were made.
    pub fn of_signal(&self, source: NodeId, signal: &str) -> impl Iterator<Item = &Connection> {
        let freed = self.freed.get(&source);
        let signals = self.from.get(&source).into_iter().flatten();
        signals
            .filter(move |(s, _)| s == signal)
            .flat_map(|(_, list)| list)
            .filter(move |c| freed.is_none_or(|f| !f.contains(&c.target)))
    }

    pub fn add(&mut self, source: NodeId, signal: &str, connection: Connection) {
        self.remove_freed(source);
        self.to.entry(connection.target).or_default().insert(source);
        let signals = self.from.entry(source).or_default();
        match signals.iter_mut().find(|(s, _)| s == signal) {
            Some((_, list)) if list.contains(&connection) => {}
            Some((_, list)) => list.push(connection),
            None => signals.push((signal.to_owned(), vec![connection])),
        }
    }

    pub fn remove(&mut self, source: NodeId, signal: &str, connection: &Connection) {
        let Some(signals) = self.from.get_mut(&source) else {
            return;
        };
        for (_, list) in signals.iter_mut().filter(|(s, _)| s == signal) {
            list.retain(|c| c != connection);
        }
        signals.retain(|(_, list)| !list.is_empty());
        let target = connection.target;
        if !signals
            .iter()
            .flat_map(|(_, l)| l)
            .any(|c| c.target == target)
        {
            self.forget_source(source, target);
        }
    }

    fn forget_source(&mut self, source: NodeId, target: NodeId) {
        if let Some(sources) = self.to.get_mut(&target) {
            sources.remove(&source);
            if sources.is_empty() {
                self.to.remove(&target);
            }
        }
    }

    /// Removes the connections from and to a node. `finish` completes it.
    pub fn free(&mut self, node: NodeId) {
        self.freed.remove(&node);
        for (_, list) in self.from.remove(&node).into_iter().flatten() {
            for c in list {
                self.forget_source(node, c.target);
            }
        }
        for source in self.to.remove(&node).into_iter().flatten() {
            self.freed.entry(source).or_default().insert(node);
        }
    }

    /// Takes freed targets out of the lists.
    pub fn finish(&mut self) {
        let sources: Vec<NodeId> = self.freed.keys().copied().collect();
        for source in sources {
            self.remove_freed(source);
        }
    }

    fn remove_freed(&mut self, source: NodeId) {
        let Some(freed) = self.freed.remove(&source) else {
            return;
        };
        if let Some(signals) = self.from.get_mut(&source) {
            for (_, list) in signals.iter_mut() {
                list.retain(|c| !freed.contains(&c.target));
            }
            signals.retain(|(_, list)| !list.is_empty());
            if signals.is_empty() {
                self.from.remove(&source);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Node, SceneTree};

    #[test]
    fn edits_match_a_plain_list() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let nodes: Vec<NodeId> = (0..300)
            .map(|_| tree.add_child(root, Node::node2d("N")))
            .collect();
        let mut random = 0x2545_f491_4f6c_dd1d_u64;
        let mut below = |n: usize| {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            (random >> 33) as usize % n
        };
        let mut connections = Connections::default();
        let mut plain: Vec<(NodeId, &str, Connection)> = Vec::new();
        // A few nodes at a time, so that they are connected in many ways.
        let mut alive = 0;
        for _ in 0..6000 {
            let some = &nodes[alive..alive + 6];
            let (source, signal) = (some[below(6)], ["a", "b"][below(2)]);
            let connection = Connection {
                target: some[below(6)],
                method: ["f", "g"][below(2)].to_owned(),
            };
            let entry = (source, signal, connection.clone());
            match below(40) {
                0 if alive + 6 < nodes.len() => {
                    let freed = nodes[alive];
                    connections.free(freed);
                    plain.retain(|(s, _, c)| *s != freed && c.target != freed);
                    alive += 1;
                }
                1 | 2 => connections.finish(),
                3..15 => {
                    connections.remove(source, signal, &connection);
                    plain.retain(|p| *p != entry);
                }
                _ => {
                    connections.add(source, signal, connection);
                    if !plain.contains(&entry) {
                        plain.push(entry);
                    }
                }
            }
            for &source in &nodes[alive.saturating_sub(1)..alive + 6] {
                let own = plain.iter().filter(|(s, _, _)| *s == source);
                assert_eq!(connections.of(source).count(), own.clone().count());
                for signal in ["a", "b"] {
                    let expected = own.clone().filter(|(_, s, _)| *s == signal);
                    let expected: Vec<_> = expected.map(|(_, _, c)| c).collect();
                    let found: Vec<_> = connections.of_signal(source, signal).collect();
                    assert_eq!(found, expected);
                }
            }
        }
        for &node in &nodes {
            connections.free(node);
        }
        connections.finish();
        assert!(connections.from.is_empty() && connections.to.is_empty());
    }
}

//! Paths from one node of a scene to another, such as a joint's `node_a`, the
//! `from` of a connection or the tracks of an animation. They are kept right
//! when nodes are renamed or moved.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use rge::rge_core::{PropertyKind, node_type, node_types};

use crate::literal::{quote, unquote};
use crate::text::{Key, NodeText, NodeUid, SceneText, each_value, replace_ranges};

/// A path in the file.
struct Reference {
    node: NodeUid,
    field: String,
    /// Where it is in the field's value. `None`: the field is not in the file
    /// and this is its default.
    range: Option<Range<usize>>,
    /// The path itself, and what follows it (`:scale` in a track).
    path: String,
    rest: String,
    from: From,
}

/// Where a path starts.
#[derive(Clone, Copy, PartialEq)]
enum From {
    Node,
    /// At the `root_node` of the node.
    RootNode,
}

/// Where a path leads.
#[derive(Clone, Debug, PartialEq)]
enum Target {
    /// To a node of the file, or into the instance there.
    Node(NodeUid, Vec<String>),
    /// Out of the scene, which only the game knows.
    Outside,
    Nowhere,
}

/// The nodes of a scene with the names the engine gives them.
struct Names<'a> {
    nodes: HashMap<NodeUid, &'a NodeText>,
    parents: HashMap<NodeUid, NodeUid>,
    /// `None` for an instance without a name of its own.
    names: HashMap<NodeUid, Option<String>>,
}

impl<'a> Names<'a> {
    fn new(scene: &'a SceneText) -> Self {
        let mut out = Self {
            nodes: HashMap::new(),
            parents: HashMap::new(),
            names: HashMap::new(),
        };
        for n in scene.nodes() {
            out.nodes.insert(n.uid(), n);
            let mut taken = HashSet::new();
            for c in n.children() {
                out.parents.insert(c.uid(), n.uid());
                let name = own_name(c).map(|name| {
                    // As `add_child` does it with a second "Coin".
                    let mut free = name.to_owned();
                    let mut i = 2;
                    while !taken.insert(free.clone()) {
                        free = format!("{name}{i}");
                        i += 1;
                    }
                    free
                });
                out.names.insert(c.uid(), name);
            }
        }
        out
    }

    fn resolve(&self, from: NodeUid, path: &str) -> Target {
        let mut at = from;
        // The way inside an instance.
        let mut inside: Vec<String> = Vec::new();
        if path.starts_with('/') {
            return Target::Outside;
        }
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." if inside.pop().is_some() => {}
                ".." => match self.parents.get(&at) {
                    Some(&parent) => at = parent,
                    None => return Target::Outside,
                },
                name if !inside.is_empty() => inside.push(name.to_owned()),
                name => {
                    let node = self.nodes[&at];
                    let child = node
                        .children()
                        .find(|c| self.names[&c.uid()].as_deref() == Some(name));
                    match child {
                        Some(c) => at = c.uid(),
                        None if node.desc().instance.is_some() => inside.push(name.to_owned()),
                        None => return Target::Nowhere,
                    }
                }
            }
        }
        Target::Node(at, inside)
    }

    fn above(&self, node: NodeUid) -> Vec<NodeUid> {
        std::iter::successors(Some(node), |n| self.parents.get(n).copied()).collect()
    }

    /// The path from one node to a target.
    fn path(&self, from: NodeUid, to: NodeUid, inside: &[String]) -> Option<String> {
        let (up, down) = (self.above(from), self.above(to));
        let common = up.iter().position(|n| down.contains(n))?;
        let below = down.iter().position(|n| *n == up[common])?;
        let mut parts = vec!["..".to_owned(); common];
        for n in down[..below].iter().rev() {
            parts.push(self.names[n].clone()?);
        }
        parts.extend_from_slice(inside);
        if parts.is_empty() {
            return Some(".".to_owned());
        }
        Some(parts.join("/"))
    }
}

/// The name a node asks for. `None` for that of an instance's root, which the
/// file does not say.
pub(crate) fn own_name(node: &NodeText) -> Option<&str> {
    match &*node.desc().name {
        "" if node.desc().instance.is_some() => None,
        "" => Some("Node"),
        name => Some(name),
    }
}

/// Whether some type has a node path in this field.
fn is_path_field(name: &str) -> bool {
    node_types().iter().any(|t| {
        t.property(name)
            .is_some_and(|p| p.kind == PropertyKind::NodePath)
    })
}

/// All paths a node has.
fn references(node: &NodeText) -> Vec<Reference> {
    let mut out = Vec::new();
    let mut add = |field: &str, range: Option<Range<usize>>, path: String, from: From| {
        let mut path = path;
        let mut rest = String::new();
        if from == From::RootNode
            && let Some(i) = path.find(':')
        {
            rest = path.split_off(i);
        }
        if !path.is_empty() {
            out.push(Reference {
                node: node.uid(),
                field: field.to_owned(),
                range,
                path,
                rest,
                from,
            });
        }
    };
    for field in node.field_names() {
        let text = node.field(field).unwrap_or_default();
        let is_path = is_path_field(field);
        if !is_path && !matches!(field, "connections" | "library") {
            continue;
        }
        // The engine has read it, so there are no errors.
        let _ = each_value(text, &mut |way, range| {
            let from = match (field, way) {
                ("connections", [Key::Index(_), Key::Field("from")]) => From::Node,
                (
                    "library",
                    [
                        Key::Entry(_),
                        Key::Field("tracks"),
                        Key::Index(_),
                        Key::Field("path"),
                    ],
                ) => From::RootNode,
                (_, []) if is_path => From::Node,
                _ => return,
            };
            if let Some(path) = unquote(&text[range.clone()]) {
                add(field, Some(range), path, from);
            }
        });
    }
    // Tracks depend on where `root_node` leads, also when nobody wrote it down.
    if node.field("library").is_some() && node.field("root_node").is_none() {
        add("root_node", None, default_root(node), From::Node);
    }
    out
}

fn default_root(node: &NodeText) -> String {
    let info = node_type(type_name(node)).and_then(|t| t.property("root_node"));
    let default = info.and_then(|p| p.default).and_then(unquote);
    default.unwrap_or_else(|| "..".to_owned())
}

/// The type of a node, or that of nodes that do not name one.
pub(crate) fn type_name(node: &NodeText) -> &str {
    node.desc().type_name.as_deref().unwrap_or("Node2D")
}

impl Reference {
    /// The node that the path starts at.
    fn start(&self, node: &NodeText, names: &Names) -> Option<NodeUid> {
        if self.from == From::Node {
            return Some(self.node);
        }
        let root = node.desc().root_node.clone();
        let root = root.unwrap_or_else(|| default_root(node));
        match names.resolve(self.node, &root) {
            Target::Node(n, inside) if inside.is_empty() => Some(n),
            _ => None,
        }
    }
}

/// Changes the paths of `new` that led somewhere in `old`, so that they lead
/// there again. Returns what it could not do.
pub(crate) fn follow(
    old: &SceneText,
    new: &mut SceneText,
) -> Result<Vec<(NodeUid, String)>, String> {
    let before = Names::new(old);
    let now = new.clone();
    let after = Names::new(&now);
    let mut warnings = Vec::new();
    for node in now.nodes() {
        let uid = node.uid();
        let Some(old_node) = before.nodes.get(&uid) else {
            continue;
        };
        let mut changes: HashMap<String, Vec<(Range<usize>, String)>> = HashMap::new();
        for r in references(node) {
            // Where it starts does not change either: `root_node` is itself a
            // path that is kept right.
            let Some(start) = r.start(old_node, &before) else {
                continue;
            };
            let Target::Node(to, inside) = before.resolve(start, &r.path) else {
                continue;
            };
            let there = after.nodes.contains_key(&start) && after.nodes.contains_key(&to);
            if !there || after.resolve(start, &r.path) == Target::Node(to, inside.clone()) {
                continue;
            }
            let path = after.path(start, to, &inside);
            let path = path.filter(|p| after.resolve(start, p) == Target::Node(to, inside.clone()));
            let Some(path) = path else {
                warnings.push((uid, format!("no path leads to \"{}\" any more", r.path)));
                continue;
            };
            let value = quote(&format!("{path}{}", r.rest));
            match r.range {
                Some(range) => changes.entry(r.field).or_default().push((range, value)),
                None => new.set_field(uid, &r.field, Some(&value))?,
            }
        }
        for (field, changes) in changes {
            let old = node.field(&field).unwrap_or_default();
            new.set_field(uid, &field, Some(&replace_ranges(old, &changes)))?;
        }
    }
    Ok(warnings)
}

/// Paths that lead to no node of the scene, with the node that has them and
/// what to say about it.
pub fn dangling(scene: &SceneText) -> Vec<(NodeUid, String)> {
    let names = Names::new(scene);
    let mut out = Vec::new();
    for node in scene.nodes() {
        for r in references(node) {
            let Some(start) = r.start(node, &names) else {
                continue;
            };
            if names.resolve(start, &r.path) == Target::Nowhere {
                let text = format!("{}: there is no node at \"{}\"", r.field, r.path);
                out.push((r.node, text));
            }
        }
    }
    out
}

//! Paths from one node of a scene to another, such as a joint's `node_a`, the
//! `from` of a connection or the tracks of an animation. They are kept right
//! when nodes are renamed or moved.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use rge::PackedScene;
use rge::rge_core::scene_file::{PropertyValue, is_model};
use rge::rge_core::{PropertyKind, node_type, node_type_3d, node_types};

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
    /// Out of the scene, which only the game knows: so many levels above its
    /// root, and down from there.
    Above(usize, Vec<String>),
    /// From the root of the game, or perhaps to an instance whose file cannot be
    /// read.
    Unknown,
    Nowhere,
}

/// What the files of instanced scenes say about their roots. Each is looked at
/// once.
pub(crate) struct Instances {
    base: PathBuf,
    known: RefCell<HashMap<PathBuf, Option<Rc<Root>>>>,
}

struct Root {
    name: String,
    type_name: String,
    /// What the file says of a 3D node.
    properties: BTreeMap<String, PropertyValue>,
    /// The types of those that are meshes or materials.
    resource_types: BTreeMap<String, String>,
}

/// The root of a scene file alone.
struct FileRoot {
    base_dir: PathBuf,
    name: String,
    type_name: Option<String>,
    instance: Option<String>,
    properties: BTreeMap<String, PropertyValue>,
    resource_types: BTreeMap<String, String>,
}

/// The time and size of a file, which change with it.
type Stamp = (SystemTime, u64);

thread_local! {
    /// The roots of files that did not change since. Each edit of an instance
    /// asks for its file again, and reading a large one takes a while.
    static ROOTS: RefCell<HashMap<PathBuf, (Stamp, Rc<FileRoot>)>> = RefCell::default();
}

/// Reads the root of a scene file. `None` if that is not possible.
fn file_root(path: &Path) -> Option<Rc<FileRoot>> {
    let stamp = std::fs::metadata(path).ok();
    let stamp = stamp.and_then(|m| Some((m.modified().ok()?, m.len())));
    let known = ROOTS.with_borrow(|roots| {
        let (old, root) = roots.get(path)?;
        (Some(*old) == stamp).then(|| root.clone())
    });
    if known.is_some() {
        return known;
    }
    if is_model(path) {
        // Reading all of it takes long, and its root is always such a node.
        let name = path.file_stem().filter(|_| path.is_file())?;
        return Some(Rc::new(FileRoot {
            base_dir: PathBuf::new(),
            name: name.to_string_lossy().into_owned(),
            type_name: Some("Node3D".into()),
            instance: None,
            properties: BTreeMap::new(),
            resource_types: BTreeMap::new(),
        }));
    }
    let scene = PackedScene::load(path).ok()?;
    // What `"#name"` is, only this file knows.
    let types = scene.root.properties.iter().filter_map(|(name, value)| {
        let desc = match value {
            PropertyValue::Map(desc) => Some(desc),
            PropertyValue::Str(text) => scene.root.resources.get(text.strip_prefix('#')?),
            _ => None,
        };
        match desc?.get("type")? {
            PropertyValue::Str(type_name) => Some((name.clone(), type_name.clone())),
            _ => None,
        }
    });
    let resource_types = types.collect();
    let root = Rc::new(FileRoot {
        base_dir: scene.base_dir,
        name: scene.root.name,
        type_name: scene.root.type_name,
        instance: scene.root.instance,
        properties: scene.root.properties,
        resource_types,
    });
    // Just after a file was written, it may change again at the same time.
    let old = |time: &SystemTime| time.elapsed().is_ok_and(|t| t > Duration::from_secs(2));
    if let Some(stamp) = stamp.filter(|s| old(&s.0)) {
        ROOTS.with_borrow_mut(|roots| roots.insert(path.to_path_buf(), (stamp, root.clone())));
    }
    Some(root)
}

impl Instances {
    /// `base` is the folder that paths in the scene start from.
    pub(crate) fn new(base: &Path) -> Self {
        Self {
            base: base.to_path_buf(),
            known: RefCell::default(),
        }
    }

    fn root(&self, path: PathBuf, depth: usize) -> Option<Rc<Root>> {
        if let Some(known) = self.known.borrow().get(&path) {
            return known.clone();
        }
        let read = || {
            let file = file_root(&path)?;
            let mut properties = file.properties.clone();
            let mut resource_types = file.resource_types.clone();
            let Some(instance) = &file.instance else {
                let type_name = file.type_name.as_deref();
                return Some(Rc::new(Root {
                    name: non_empty(&file.name).unwrap_or("Node").to_owned(),
                    type_name: type_name.unwrap_or("Node2D").to_owned(),
                    properties,
                    resource_types,
                }));
            };
            // An instance itself. They cannot go round in circles.
            let next = (depth < 32).then(|| self.root(file.base_dir.join(instance), depth + 1));
            let inner = next??;
            // Both say how it is turned.
            let turns = ["quaternion", "rotation_degrees"];
            let is_turned = turns.iter().any(|t| properties.contains_key(*t));
            for (name, value) in &inner.resource_types {
                if !properties.contains_key(name) {
                    resource_types.insert(name.clone(), value.clone());
                }
            }
            for (name, value) in &inner.properties {
                if !(is_turned && turns.contains(&&**name)) {
                    let entry = properties.entry(name.clone());
                    entry.or_insert_with(|| value.clone());
                }
            }
            Some(Rc::new(Root {
                name: non_empty(&file.name).unwrap_or(&inner.name).to_owned(),
                type_name: inner.type_name.clone(),
                properties,
                resource_types,
            }))
        };
        let found = read();
        self.known.borrow_mut().insert(path, found.clone());
        found
    }

    fn of(&self, node: &NodeText) -> Option<Rc<Root>> {
        let file = node.desc().instance.as_ref()?;
        self.root(self.base.join(file), 0)
    }

    /// The name a node asks for: its own, or that of the instanced scene's
    /// root. `None`: nobody knows.
    pub(crate) fn name(&self, node: &NodeText) -> Option<String> {
        match own_name(node) {
            Some(name) => Some(name.to_owned()),
            None => self.of(node).map(|r| r.name.clone()),
        }
    }

    /// The type of a node. That of an instance is the one of its root. `None`:
    /// its file cannot be read.
    pub(crate) fn type_of(&self, node: &NodeText) -> Option<String> {
        match node.desc().instance {
            Some(_) => self.of(node).map(|r| r.type_name.clone()),
            None => Some(type_name(node).to_owned()),
        }
    }

    /// A value in the `properties` of the root of an instanced scene, in RON.
    pub(crate) fn property(&self, node: &NodeText, name: &str) -> Option<String> {
        ron::to_string(self.of(node)?.properties.get(name)?).ok()
    }

    /// The type of a mesh or a material that the root of an instanced scene has.
    pub(crate) fn resource_type(&self, node: &NodeText, name: &str) -> Option<String> {
        self.of(node)?.resource_types.get(name).cloned()
    }

    /// The type of the root of a scene file.
    pub(crate) fn root_type(&self, file: &Path) -> Option<String> {
        let root = self.root(self.base.join(file), 0)?;
        Some(root.type_name.clone())
    }

    /// Whether a node has the `properties` of a 3D node. `None`: nobody knows its
    /// type.
    pub(crate) fn is_3d(&self, node: &NodeText) -> Option<bool> {
        let name = self.type_of(node)?;
        node_type(&name)?;
        Some(node_type_3d(&name).is_some())
    }

    /// Whether a node has a place in the 3D world. A `WorldEnvironment` has none.
    pub(crate) fn has_place_3d(&self, node: &NodeText) -> bool {
        let info = self.type_of(node).and_then(|t| node_type_3d(&t));
        info.is_some_and(|t| t.property("position").is_some())
    }

    /// Whether a node is laid out by containers.
    fn is_control(&self, node: &NodeText) -> bool {
        let info = self.type_of(node);
        info.is_some_and(|t| node_type(&t).is_some_and(|t| t.is_control()))
    }

    /// The pages of a tab container.
    pub(crate) fn pages(&self, node: &NodeText) -> Vec<NodeUid> {
        let pages = node.children().filter(|c| self.is_control(c));
        pages.map(|c| c.uid()).collect()
    }

    /// The children of a node but for `except`, with the names the engine gives
    /// them. A second "Coin" is "Coin2", as `add_child` does it.
    pub(crate) fn child_names(
        &self,
        node: &NodeText,
        except: &[NodeUid],
    ) -> Vec<(NodeUid, Option<String>)> {
        let mut taken = HashSet::new();
        let mut free_name = |name: String| {
            let mut free = name.clone();
            let mut i = 2;
            while !taken.insert(free.clone()) {
                free = format!("{name}{i}");
                i += 1;
            }
            free
        };
        let children = node.children().filter(|c| !except.contains(&c.uid()));
        children
            .map(|c| (c.uid(), self.name(c).map(&mut free_name)))
            .collect()
    }
}

fn non_empty(text: &str) -> Option<&str> {
    Some(text).filter(|t| !t.is_empty())
}

/// The nodes of a scene with the names the engine gives them.
struct Names<'a> {
    nodes: HashMap<NodeUid, &'a NodeText>,
    parents: HashMap<NodeUid, NodeUid>,
    /// `None` if nobody knows it.
    names: HashMap<NodeUid, Option<String>>,
}

impl<'a> Names<'a> {
    fn new(scene: &'a SceneText, instances: &Instances) -> Self {
        let mut out = Self {
            nodes: HashMap::new(),
            parents: HashMap::new(),
            names: HashMap::new(),
        };
        for n in scene.nodes() {
            out.nodes.insert(n.uid(), n);
            for (child, name) in instances.child_names(n, &[]) {
                out.parents.insert(child, n.uid());
                out.names.insert(child, name);
            }
        }
        out
    }

    fn resolve(&self, from: NodeUid, path: &str) -> Target {
        let mut at = from;
        // The way inside an instance.
        let mut inside: Vec<String> = Vec::new();
        // How far above the root, and the way down from there.
        let mut above = 0;
        let mut below: Vec<String> = Vec::new();
        if path.starts_with('/') {
            return Target::Unknown;
        }
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." if above > 0 => {
                    if below.pop().is_none() {
                        above += 1;
                    }
                }
                name if above > 0 => below.push(name.to_owned()),
                ".." if inside.pop().is_some() => {}
                ".." => match self.parents.get(&at) {
                    Some(&parent) => at = parent,
                    None => above = 1,
                },
                name if !inside.is_empty() => inside.push(name.to_owned()),
                name => {
                    let node = self.nodes[&at];
                    let mut unknown = false;
                    let child = node.children().find(|c| {
                        let found = self.names[&c.uid()].as_deref();
                        unknown |= found.is_none();
                        found == Some(name)
                    });
                    match child {
                        Some(c) => at = c.uid(),
                        None if node.desc().instance.is_some() => inside.push(name.to_owned()),
                        None if unknown => return Target::Unknown,
                        None => return Target::Nowhere,
                    }
                }
            }
        }
        match above {
            0 => Target::Node(at, inside),
            _ => Target::Above(above, below),
        }
    }

    fn above(&self, node: NodeUid) -> Vec<NodeUid> {
        std::iter::successors(Some(node), |n| self.parents.get(n).copied()).collect()
    }

    /// The path from one node to a target.
    fn path(&self, from: NodeUid, to: &Target) -> Option<String> {
        let (to, inside) = match to {
            Target::Node(to, inside) => (*to, inside),
            Target::Above(up, below) => {
                let up = self.above(from).len() - 1 + up;
                let mut parts = vec!["..".to_owned(); up];
                parts.extend_from_slice(below);
                return Some(parts.join("/"));
            }
            Target::Unknown | Target::Nowhere => return None,
        };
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

/// The name a node asks for. `None` for an instance that keeps the name of its
/// root.
pub(crate) fn own_name(node: &NodeText) -> Option<&str> {
    match &*node.desc().name {
        "" if node.desc().instance.is_some() => None,
        "" => Some("Node"),
        name => Some(name),
    }
}

/// Whether some type has a node path in this field.
fn is_path_field(name: &str) -> bool {
    static FIELDS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
        let sections = node_types().iter().flat_map(|t| t.sections);
        let properties = sections.flat_map(|s| s.properties);
        let paths = properties.filter(|p| p.kind == PropertyKind::NodePath);
        paths.map(|p| p.name).collect()
    });
    FIELDS.contains(name)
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

/// The nodes of a scene that have paths.
fn with_paths(scene: &SceneText) -> Vec<(&NodeText, Vec<Reference>)> {
    let nodes = scene.nodes().map(|n| (&**n, references(n)));
    nodes.filter(|(_, r)| !r.is_empty()).collect()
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
    instances: &Instances,
) -> Result<Vec<(NodeUid, String)>, String> {
    let now = new.clone();
    let mut warnings = Vec::new();
    let with_paths = with_paths(&now);
    if with_paths.is_empty() {
        return Ok(warnings);
    }
    let before = Names::new(old, instances);
    let after = Names::new(&now, instances);
    for (node, references) in with_paths {
        let uid = node.uid();
        let Some(old_node) = before.nodes.get(&uid) else {
            continue;
        };
        let mut changes: HashMap<String, Vec<(Range<usize>, String)>> = HashMap::new();
        for r in references {
            // Where it starts does not change either: `root_node` is itself a
            // path that is kept right.
            let Some(start) = r.start(old_node, &before) else {
                continue;
            };
            let target = before.resolve(start, &r.path);
            if matches!(target, Target::Unknown | Target::Nowhere)
                || !after.nodes.contains_key(&start)
            {
                continue;
            }
            let found = after.resolve(start, &r.path);
            if found == target {
                continue;
            }
            if let Target::Node(to, _) = target
                && !after.nodes.contains_key(&to)
            {
                // `dangling` tells of paths to nowhere.
                if let Target::Node(..) = found {
                    let text = format!("{}: \"{}\" now leads to another node", r.field, r.path);
                    warnings.push((uid, text));
                }
                continue;
            }
            let path = after.path(start, &target);
            let path = path.filter(|p| after.resolve(start, p) == target);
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
/// what to say about it. `base` is the folder that files in the scene are
/// relative to.
pub fn dangling(scene: &SceneText, base: &Path) -> Vec<(NodeUid, String)> {
    dangling_with(scene, &Instances::new(base))
}

pub(crate) fn dangling_with(scene: &SceneText, instances: &Instances) -> Vec<(NodeUid, String)> {
    let mut out = Vec::new();
    let with_paths = with_paths(scene);
    if with_paths.is_empty() {
        return out;
    }
    let names = Names::new(scene, instances);
    for (node, references) in with_paths {
        for r in references {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The root of a file is kept, but not longer than the file stays.
    #[test]
    fn files_are_read_again_when_they_changed() {
        let path = std::env::temp_dir().join(format!("rge_refs_{}.ron", std::process::id()));
        let write = |type_name: &str, seconds: u64| {
            std::fs::write(&path, format!("(name: \"A\", type: \"{type_name}\")")).unwrap();
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            let time = SystemTime::now() - Duration::from_secs(seconds);
            file.set_modified(time).unwrap();
        };
        let type_name = || file_root(&path).and_then(|r| r.type_name.clone());
        write("Node3D", 100);
        assert_eq!(type_name().as_deref(), Some("Node3D"));
        let (first, second) = (file_root(&path), file_root(&path));
        assert!(Rc::ptr_eq(&first.unwrap(), &second.unwrap()), "it is kept");
        write("Node2D", 50);
        assert_eq!(type_name().as_deref(), Some("Node2D"));
        // Of the same time and size: the first is too new to be kept.
        let now = SystemTime::now();
        for name in ["Node3D", "Node2D"] {
            write(name, 0);
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(now).unwrap();
            assert_eq!(type_name().as_deref(), Some(name));
        }
        std::fs::remove_file(&path).unwrap();
        assert_eq!(type_name(), None);
    }
}

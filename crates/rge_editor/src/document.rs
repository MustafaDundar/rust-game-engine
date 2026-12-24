//! A scene being edited: the one place where it changes, with undo and redo.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rge::rge_core::{INSTANCE_OVERRIDES, Property3DKind, PropertyKind, node_type, node_type_3d};

use crate::literal::{check, check_3d, check_finite, check_resource, quote, without_position};
use crate::refs::{Instances, dangling_with, follow, own_name, type_name};
use crate::resources::{
    Entries, Merge, check_name, check_resources, check_value, property_at, split_field, split_line,
    type_in,
};
use crate::text::{NodeText, NodeUid, SceneText, read_scene, single_value};
use crate::view::{PLACE_2D, has_field};

/// Edits with the same key follow each other this closely to become one step.
const MERGE_SECONDS: f64 = 0.8;

/// A scene file being edited.
pub struct Document {
    pub(crate) path: Option<PathBuf>,
    pub(crate) now: State,
    /// The scene as it was saved or opened. `None`: it is not in any file.
    pub(crate) saved: Option<Rc<NodeText>>,
    /// The text of the file when it was read or written last.
    pub(crate) on_disk: Option<String>,
    /// The file was deleted, so this is all there is of the scene.
    pub(crate) gone: bool,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// What undo goes back to. Copies share almost everything.
#[derive(Clone)]
pub(crate) struct State {
    pub(crate) scene: SceneText,
    pub(crate) selection: Vec<NodeUid>,
}

struct Step {
    label: String,
    before: State,
    after: State,
    merge: Option<MergeKey>,
    at: f64,
}

/// Edits with equal keys in quick succession become one step, such as nudging
/// the same nodes again and again.
#[derive(Clone, Debug, PartialEq)]
pub struct MergeKey {
    pub what: String,
    pub nodes: Vec<NodeUid>,
}

/// A new value of a field, in RON. `None` takes it out of the file: the
/// default.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldChange {
    pub node: NodeUid,
    pub field: String,
    pub value: Option<String>,
}

impl FieldChange {
    pub fn new(node: NodeUid, field: &str, value: impl Into<String>) -> Self {
        Self {
            node,
            field: field.to_owned(),
            value: Some(value.into()),
        }
    }
}

/// A change of the scene.
#[derive(Clone, Debug)]
pub enum Edit {
    Set(Vec<FieldChange>),
    Rename {
        node: NodeUid,
        name: String,
    },
    /// Adds nodes given as RON: new, pasted, duplicated ones or an instance. The
    /// first becomes child number `index`.
    Add {
        parent: NodeUid,
        index: usize,
        text: String,
    },
    Remove(Vec<NodeUid>),
    /// Moves nodes between the children of `parent`: before the one that is
    /// number `index` now. `changes` belong to the same step, such as positions
    /// that keep the nodes where they are on the screen.
    Move {
        nodes: Vec<NodeUid>,
        parent: NodeUid,
        index: usize,
        changes: Vec<FieldChange>,
    },
}

/// Something the user should know about an edit that was done.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub node: Option<NodeUid>,
    pub text: String,
}

/// Why an edit was refused. The scene is as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct EditError {
    pub node: Option<NodeUid>,
    /// The field with the value that was refused.
    pub field: Option<String>,
    pub message: String,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.field {
            Some(field) => write!(f, "{field}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for EditError {}

impl From<String> for EditError {
    fn from(message: String) -> Self {
        Self {
            node: None,
            field: None,
            message,
        }
    }
}

impl From<&str> for EditError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

impl Document {
    /// A new scene with one node, in no file yet.
    pub fn new(root_type: &str) -> Self {
        let text = format!(
            "(\n    name: \"Scene\",\n    type: {},\n)\n",
            quote(root_type)
        );
        let mut scene = SceneText::parse(&text).expect("a valid scene");
        raise_format(&mut scene).expect("a valid scene");
        let mut document = Self::with_scene(scene);
        // Nothing would be lost yet.
        document.saved = Some(document.now.scene.root().clone());
        document
    }

    pub(crate) fn with_scene(scene: SceneText) -> Self {
        Self {
            path: None,
            now: State {
                scene,
                selection: Vec::new(),
            },
            saved: None,
            on_disk: None,
            gone: false,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn scene(&self) -> &SceneText {
        &self.now.scene
    }

    /// The file it is saved to.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The folder that paths in the scene are relative to. Empty without a file.
    pub fn base_dir(&self) -> &Path {
        self.path().and_then(Path::parent).unwrap_or(Path::new(""))
    }

    /// Whether there is something to lose.
    pub fn is_modified(&self) -> bool {
        let root = self.now.scene.root();
        self.gone || !self.saved.as_ref().is_some_and(|s| Rc::ptr_eq(s, root))
    }

    /// The selected nodes. The last one is the one whose properties are shown.
    pub fn selection(&self) -> &[NodeUid] {
        &self.now.selection
    }

    /// Selects nodes. This is not an edit, but undo selects what was selected.
    pub fn select(&mut self, nodes: impl IntoIterator<Item = NodeUid>) {
        let mut seen = HashSet::new();
        self.now.selection = nodes.into_iter().filter(|&n| seen.insert(n)).collect();
        self.now.selection = existing(&self.now.scene, &self.now.selection);
    }

    /// The label of the step that undo takes back.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|s| &*s.label)
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|s| &*s.label)
    }

    /// Takes the last step back. `false` if there is none.
    pub fn undo(&mut self) -> bool {
        let Some(step) = self.undo.pop() else {
            return false;
        };
        self.now = step.before.clone();
        self.redo.push(step);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(step) = self.redo.pop() else {
            return false;
        };
        self.now = step.after.clone();
        self.undo.push(step);
        true
    }

    /// The scene is in the file as it is now.
    pub(crate) fn mark_saved(&mut self) {
        self.saved = Some(self.now.scene.root().clone());
        self.gone = false;
        // The next edit is a step of its own, so that undo comes by here.
        if let Some(step) = self.undo.last_mut() {
            step.merge = None;
        }
    }

    /// Puts another scene in place of this one, as a step to undo.
    pub(crate) fn replace(&mut self, state: State, label: &str) {
        let after = state.clone();
        let before = std::mem::replace(&mut self.now, state);
        self.redo.clear();
        self.undo.push(Step {
            label: label.to_owned(),
            before,
            after,
            merge: None,
            at: 0.0,
        });
    }

    /// The scene now and in all steps.
    pub(crate) fn states_mut(&mut self) -> Vec<&mut State> {
        let steps = self.undo.iter_mut().chain(&mut self.redo);
        let states = steps.flat_map(|s| [&mut s.before, &mut s.after]);
        std::iter::once(&mut self.now).chain(states).collect()
    }

    /// Does an edit, or nothing at all if it cannot be done. `now` is the time in
    /// seconds.
    pub fn apply(
        &mut self,
        edit: Edit,
        label: &str,
        merge: Option<MergeKey>,
        now: f64,
    ) -> Result<Vec<Note>, EditError> {
        let old = &self.now.scene;
        let mut work = Work {
            old,
            instances: Instances::new(self.base_dir()),
            scene: old.clone(),
            selection: self.now.selection.clone(),
            notes: Vec::new(),
        };
        let structure = !matches!(edit, Edit::Set(_));
        match edit {
            Edit::Set(changes) => work.set(changes)?,
            Edit::Rename { node, name } => work.rename(node, &name)?,
            Edit::Add {
                parent,
                index,
                text,
            } => work.add(parent, index, &text)?,
            Edit::Remove(nodes) => work.remove(&nodes)?,
            Edit::Move {
                nodes,
                parent,
                index,
                changes,
            } => {
                work.relocate(&nodes, parent, index)?;
                work.set(changes)?;
            }
        }
        let Work {
            mut scene,
            selection,
            notes,
            ..
        } = work;
        let mut text = scene.print();
        if text == old.print() {
            return Ok(notes);
        }
        if raise_format(&mut scene)? {
            text = scene.print();
        }
        if structure {
            let read = read_scene(&text).map_err(|e| {
                format!(
                    "the scene could not be read again: {}",
                    without_position(&e)
                )
            })?;
            if !same(&read, &scene.desc()) {
                return Err("the scene would be another one after saving".into());
            }
        }

        let selection = existing(&scene, &selection);
        let after = State { scene, selection };
        let before = std::mem::replace(&mut self.now, after.clone());
        self.redo.clear();
        if let Some(last) = self.undo.last_mut()
            && merge.is_some()
            && last.merge == merge
            && (0.0..MERGE_SECONDS).contains(&(now - last.at))
        {
            last.after = after;
            last.at = now;
        } else {
            self.undo.push(Step {
                label: label.to_owned(),
                before,
                after,
                merge,
                at: now,
            });
        }
        Ok(notes)
    }
}

/// Gives the scene the version of the format that its nodes need, unless it has a
/// higher one. Returns whether that changed it.
fn raise_format(scene: &mut SceneText) -> Result<bool, String> {
    let needed = scene.nodes().filter_map(|n| n.desc().needed_format()).max();
    let root = scene.root();
    let Some(needed) = needed.filter(|_| needed > root.desc().format) else {
        return Ok(false);
    };
    scene.set_field(root.uid(), "format", Some(&needed.to_string()))?;
    Ok(true)
}

/// Whether two descriptions are the same. `NaN` is the same as `NaN`.
pub(crate) fn same<T: PartialEq + std::fmt::Debug>(a: &T, b: &T) -> bool {
    a == b || format!("{a:?}") == format!("{b:?}")
}

fn existing(scene: &SceneText, nodes: &[NodeUid]) -> Vec<NodeUid> {
    if nodes.is_empty() {
        return Vec::new();
    }
    let all: HashSet<NodeUid> = scene.nodes().map(|n| n.uid()).collect();
    nodes.iter().copied().filter(|n| all.contains(n)).collect()
}

/// A free name like `name`.
fn free_name(name: &str, taken: &HashSet<String>) -> String {
    let mut names = free_names(name);
    let free = names.find(|n| !taken.contains(n));
    free.expect("a free name exists")
}

/// A name and what to call others like it: "Coin2" after "Coin", "Coin3" after
/// "Coin2".
pub(crate) fn free_names(name: &str) -> impl Iterator<Item = String> {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let (stem, first) = match name[stem.len()..].parse::<u32>() {
        Ok(n) if !stem.is_empty() && n < u32::MAX => (stem, n + 1),
        _ => (name, 2),
    };
    let numbered = (u64::from(first)..).map(move |i| format!("{stem}{i}"));
    std::iter::once(name.to_owned()).chain(numbered)
}

/// An edit on its way. `old` stays as it is.
struct Work<'a> {
    old: &'a SceneText,
    instances: Instances,
    scene: SceneText,
    selection: Vec<NodeUid>,
    notes: Vec<Note>,
}

type Done = Result<(), EditError>;

impl Work<'_> {
    fn node(&self, uid: NodeUid) -> Result<Rc<NodeText>, EditError> {
        let node = self.scene.node(uid).cloned();
        node.ok_or_else(|| "the node is not there any more".into())
    }

    fn note(&mut self, node: NodeUid, text: String) {
        let node = Some(node);
        self.notes.push(Note { node, text });
    }

    fn set(&mut self, changes: Vec<FieldChange>) -> Done {
        // Nodes that become others, as they are now.
        let mut others = Vec::new();
        for c in &changes {
            if matches!(&*c.field, "type" | "instance") {
                others.push(self.node(c.node)?);
            }
        }
        for c in changes {
            let node = self.node(c.node)?;
            let error = |message: String| EditError {
                node: Some(c.node),
                field: Some(c.field.clone()),
                message,
            };
            if matches!(&*c.field, "name" | "children" | "format")
                || (c.field == "properties" && c.value.is_some())
            {
                return Err(error("is not changed this way".to_owned()));
            }
            if let Some((field, way)) = split_field(&c.field) {
                let set = self.set_inside(&node, field, &way, c.value.as_deref());
                set.map_err(|e| error(without_position(&e).to_owned()))?;
                continue;
            }
            let mut value = c.value.clone();
            if let Some(v) = &c.value {
                let v = single_value(v).map_err(error)?;
                if node.desc().instance.is_some()
                    && !matches!(&*c.field, "instance" | "resources")
                    && !INSTANCE_OVERRIDES.contains(&&*c.field)
                {
                    return Err(error("cannot be changed on an instanced scene".to_owned()));
                }
                if PLACE_2D.contains(&&*c.field)
                    && self.instances.is_3d(&node) == Some(true)
                    && !has_field(&node, &c.field, &self.instances)
                {
                    return Err(error(no_place(&node, &self.instances)));
                }
                if c.field == "type" && !unquoted_type_exists(v) {
                    return Err(error(format!("there is no node type {v}")));
                }
                value = Some(self.checked(&node, &c.field, v).map_err(error)?);
            }
            let set = self.scene.set_field(c.node, &c.field, value.as_deref());
            set.map_err(|e| error(without_position(&e).to_owned()))?;
            if c.field == "resources" {
                self.note_missing_resources();
            }
        }
        // Not if the file had such a mistake before.
        for old in others {
            if check_fit(&old, &self.instances).is_ok() {
                let node = self.node(old.uid())?;
                check_fit(&node, &self.instances).map_err(|e| EditError {
                    node: Some(old.uid()),
                    ..e
                })?;
            }
        }
        Ok(())
    }

    /// Sets one of the `properties` of a 3D node or of the `resources` of the root
    /// or something inside of them, or takes it away. `way` has the names.
    fn set_inside(
        &mut self,
        node: &NodeText,
        field: &str,
        way: &[&str],
        value: Option<&str>,
    ) -> Result<(), String> {
        let uid = node.uid();
        let is_shared = field == "resources";
        if is_shared && uid != self.scene.root().uid() {
            return Err(ONLY_ROOT.to_owned());
        }
        let Some(value) = value else {
            return self.scene.set_in_entry(uid, field, way, None);
        };
        let mut value = single_value(value)?.to_owned();
        check_finite(&value)?;
        let type_name = match is_shared {
            true => None,
            false => self.instances.type_of(node),
        };
        if !is_shared && self.instances.is_3d(node) == Some(false) {
            let type_name = type_name.unwrap_or_default();
            return Err(format!("is for 3D nodes, and this is a {type_name}"));
        }
        let kind = match way {
            [name] if is_shared => {
                check_name(name)?;
                let own = type_in(&value).ok_or("needs a \"type\" of a mesh or material")?;
                Some(Property3DKind::Resource(own.of))
            }
            // Of a type that nobody knows, the engine says what it can read.
            _ if !is_shared && self.instances.is_3d(node).is_none() => None,
            _ => {
                let type_name = type_name.as_deref();
                let property = property_at(type_name, field, node.field(field), way)?;
                if let Some(other) = check_3d(property, &value)? {
                    self.note_range(uid, way[way.len() - 1], &value, &other);
                    value = other;
                }
                Some(property.kind)
            }
        };
        if let (true, [name], Some(Property3DKind::Resource(of))) = (is_shared, way, kind)
            && let Some(other) = check_resource(of, &value)?
        {
            self.note_range(uid, name, &value, &other);
            value = other;
        }
        self.scene.set_in_entry(uid, field, way, Some(&value))?;
        if let Some(kind) = kind {
            // Afterwards, since an entry that changes may name itself.
            check_value(&self.scene, kind, &value)?;
        }
        // Both say how it is turned.
        let other = match way {
            ["quaternion"] => Some("rotation_degrees"),
            ["rotation_degrees"] => Some("quaternion"),
            _ => None,
        };
        let Some(other) = other.filter(|_| !is_shared) else {
            return Ok(());
        };
        self.scene.set_entry(uid, field, other, None)
    }

    fn note_range(&mut self, node: NodeUid, name: &str, value: &str, other: &str) {
        let text = match value.starts_with('{') {
            true => format!("{name}: a number in it is out of range, the nearest one is used"),
            false => format!("{name}: {value} is out of range, {other} is used"),
        };
        self.note(node, text);
    }

    /// Tells which nodes use a mesh or material that is not there any more.
    fn note_missing_resources(&mut self) {
        let scene = self.scene.clone();
        let (old, new) = (Entries::of(self.old), Entries::of(&scene));
        for node in scene.nodes() {
            let text = node.field("properties").unwrap_or_default();
            if let Err(e) = new.check_names("properties", text)
                && old.check_names("properties", text).is_ok()
            {
                self.note(node.uid(), e);
            }
        }
    }

    /// A value for a field, moved into the range of its property.
    fn checked(&mut self, node: &NodeText, field: &str, value: &str) -> Result<String, String> {
        check_finite(value)?;
        if field == "resources" {
            if node.uid() != self.scene.root().uid() {
                return Err(ONLY_ROOT.to_owned());
            }
            let other = check_resources(value)?;
            if let Some(other) = &other {
                self.note_range(node.uid(), field, value, other);
            }
            return Ok(other.unwrap_or_else(|| value.to_owned()));
        }
        let info = node_type(type_name(node)).and_then(|t| t.property(field));
        let Some(info) = info else {
            return Ok(value.to_owned());
        };
        match check(info, value)? {
            None => Ok(value.to_owned()),
            Some(other) => {
                let text = format!("{field}: {value} is out of range, {other} is used");
                self.note(node.uid(), text);
                Ok(other)
            }
        }
    }

    /// The names of the children of a node.
    fn names(&self, parent: NodeUid, except: &[NodeUid]) -> HashSet<String> {
        let parent = self.scene.node(parent);
        let children = parent.map(|p| self.instances.child_names(p, except));
        let names = children.into_iter().flatten();
        names.filter_map(|(_, name)| name).collect()
    }

    /// Gives a node a name that none of its siblings has.
    fn name(&mut self, node: NodeUid, name: &str) -> Done {
        let free = match self.scene.parent(node) {
            Some((parent, _)) => free_name(name, &self.names(parent.uid(), &[node])),
            None => name.to_owned(),
        };
        if free != name {
            self.note(
                node,
                format!("\"{name}\" is taken: it is called \"{free}\""),
            );
        }
        if self.node(node)?.desc().name != free {
            self.scene.set_field(node, "name", Some(&quote(&free)))?;
        }
        Ok(())
    }

    fn rename(&mut self, node: NodeUid, name: &str) -> Done {
        self.node(node)?;
        let name = name.trim();
        let error = |message: &str| EditError {
            node: Some(node),
            field: Some("name".to_owned()),
            message: message.to_owned(),
        };
        if matches!(name, "" | "." | "..") {
            return Err(error("a node needs a name"));
        }
        if name.contains(['/', ':']) {
            return Err(error("a name cannot have \"/\" or \":\""));
        }
        self.name(node, name)?;
        self.follow()
    }

    /// Keeps the paths to nodes with a new name or place right.
    fn follow(&mut self) -> Done {
        for (node, text) in follow(self.old, &mut self.scene, &self.instances)? {
            self.note(node, text);
        }
        Ok(())
    }

    /// Keeps what a tab container knows by the number of its page with the page.
    fn follow_pages(&mut self) -> Done {
        let uses = |n: &NodeText| n.field("tab_titles").or(n.field("current_tab")).is_some();
        let now = self.scene.clone();
        for node in now.nodes().filter(|n| uses(n)) {
            let uid = node.uid();
            let Some(old) = self.old.node(uid) else {
                continue;
            };
            let (before, after) = (self.instances.pages(old), self.instances.pages(node));
            if before == after {
                continue;
            }
            let place = |i: usize| match before.get(i) {
                Some(page) => after.iter().position(|p| p == page),
                // Of pages that are not there.
                None => Some(i - before.len() + after.len()),
            };
            let desc = node.desc();
            let mut titles = BTreeMap::new();
            for (&i, title) in &desc.tab_titles {
                if let Some(i) = place(i) {
                    titles.insert(i, title);
                } else if self.scene.node(before[i]).is_some() {
                    self.note(before[i], format!("its tab title \"{title}\" is gone"));
                }
            }
            if !titles.iter().map(|(i, t)| (i, *t)).eq(&desc.tab_titles) {
                let items = titles.iter().map(|(i, t)| format!("{i}: {}", quote(t)));
                let items: Vec<String> = items.collect();
                let value = format!("{{{}}}", items.join(", "));
                let value = (!titles.is_empty()).then_some(&*value);
                self.scene.set_field(uid, "tab_titles", value)?;
            }
            let current = desc.current_tab.and_then(|i| usize::try_from(i).ok());
            if let Some(old) = current
                && let Some(new) = place(old).filter(|&new| new != old)
            {
                let value = new.to_string();
                self.scene.set_field(uid, "current_tab", Some(&value))?;
            }
        }
        Ok(())
    }

    fn add(&mut self, parent: NodeUid, index: usize, text: &str) -> Done {
        self.node(parent)?;
        let (copied, text) = split_line(text);
        let pieces = self
            .scene
            .pieces(text)
            .map_err(|e| format!("this is no node: {}", without_position(&e)))?;
        self.selection.clear();
        // What came with nodes, and how: once for all that bring the same.
        let mut merged: Option<(String, Merge)> = None;
        let mut entries = Entries::of(&self.scene);
        for (i, piece) in pieces.into_iter().enumerate() {
            let uid = piece.uid();
            // The root of another scene has its own.
            let own = piece.node().field("resources").map(str::to_owned);
            self.scene.insert(parent, index + i, piece)?;
            self.selection.push(uid);
            if own.is_some() {
                self.scene.set_field(uid, "resources", None)?;
            }
            if let Some(brought) = own.as_ref().or(copied.as_ref()) {
                if merged.as_ref().is_none_or(|(of, _)| of != brought) {
                    merged = Some((brought.clone(), self.add_resources(uid, brought)?));
                    entries = Entries::of(&self.scene);
                }
                if let Some((_, merge)) = &merged {
                    self.rename_resources(uid, merge)?;
                }
            }
            let node = self.node(uid)?;
            check_new(&node, &self.instances, &entries)?;
            let desc = node.desc();
            let file = desc.instance.as_ref().map(Path::new);
            let name = match (&*desc.name, file.and_then(Path::file_stem)) {
                ("", Some(stem)) => self
                    .instances
                    .name(&node)
                    .unwrap_or_else(|| stem.to_string_lossy().into_owned()),
                ("", None) => type_name(&node).to_owned(),
                (name, _) => name.to_owned(),
            };
            self.name(uid, &name.replace(['/', ':'], ""))?;
        }
        self.follow()?;
        self.follow_pages()
    }

    /// Puts the meshes and materials that copied nodes use into the `resources`
    /// of the root. Notes about it belong to the node `new`.
    fn add_resources(&mut self, new: NodeUid, copied: &str) -> Result<Merge, EditError> {
        let root = self.scene.root().clone();
        let merge = Merge::new(root.field("resources"), copied)?;
        let scene = &mut self.scene;
        scene.add_entries(root.uid(), "resources", &merge.add)?;
        let mut names: Vec<_> = merge.names.iter().collect();
        names.sort();
        // Once for those that are new, not for each node.
        names.retain(|(_, new)| merge.add.iter().any(|(name, _)| name == *new));
        for (old, new_name) in names {
            let text = format!("\"#{old}\" is another one here: it is called \"#{new_name}\"");
            self.note(new, text);
        }
        Ok(merge)
    }

    /// Gives a new node and those inside of it the names that what they use has
    /// here.
    fn rename_resources(&mut self, new: NodeUid, merge: &Merge) -> Done {
        if merge.names.is_empty() {
            return Ok(());
        }
        let mut next = vec![self.node(new)?];
        while let Some(node) = next.pop() {
            next.extend(node.children().cloned());
            let properties = node.field("properties").unwrap_or_default();
            if let Some(text) = merge.renamed_properties(properties) {
                self.scene
                    .set_field(node.uid(), "properties", Some(&text))?;
            }
        }
        Ok(())
    }

    /// `nodes` without those inside of others, in the order of the scene.
    fn topmost(&self, nodes: &[NodeUid]) -> Result<Vec<NodeUid>, EditError> {
        let mut paths = Vec::new();
        for &n in nodes {
            let path = self.scene.path(n);
            paths.push((path.ok_or("the node is not there any more")?, n));
        }
        paths.sort();
        paths.dedup();
        let mut out: Vec<(Vec<usize>, NodeUid)> = Vec::new();
        for (path, n) in paths {
            if !out.last().is_some_and(|(above, _)| path.starts_with(above)) {
                out.push((path, n));
            }
        }
        Ok(out.into_iter().map(|(_, n)| n).collect())
    }

    fn remove(&mut self, nodes: &[NodeUid]) -> Done {
        let nodes = self.topmost(nodes)?;
        if nodes.contains(&self.scene.root().uid()) {
            return Err("the root of the scene cannot be deleted".into());
        }
        let mut comments = 0;
        for &n in &nodes {
            comments += self.scene.remove(n)?.comment_count();
        }
        if comments > 0 {
            let s = if comments == 1 { "" } else { "s" };
            self.notes.push(Note {
                node: None,
                text: format!("{comments} comment{s} beside it went too"),
            });
        }
        self.follow()?;
        self.follow_pages()?;
        let before = dangling_with(self.old, &self.instances);
        for problem in dangling_with(&self.scene, &self.instances) {
            if !before.contains(&problem) {
                self.note(problem.0, problem.1);
            }
        }
        Ok(())
    }

    fn relocate(&mut self, nodes: &[NodeUid], parent: NodeUid, index: usize) -> Done {
        let nodes = self.topmost(nodes)?;
        let to = self.node(parent)?;
        if nodes.contains(&self.scene.root().uid()) {
            return Err("the root of the scene cannot be moved".into());
        }
        if nodes.iter().any(|&n| self.scene.is_inside(parent, n)) {
            return Err("a node cannot go inside itself".into());
        }
        let children: Vec<NodeUid> = to.children().map(|c| c.uid()).collect();
        let (left, right) = children.split_at(index.min(children.len()));
        let stays = |list: &[NodeUid]| -> Vec<NodeUid> {
            let stays = list.iter().copied().filter(|n| !nodes.contains(n));
            stays.collect()
        };
        let (left, right) = (stays(left), stays(right));
        let order = [&left[..], &nodes, &right].concat();
        if order == children {
            return Ok(());
        }
        let mut pieces = Vec::new();
        for &n in &nodes {
            pieces.push(self.scene.remove(n)?);
        }
        for (i, piece) in pieces.into_iter().enumerate() {
            let node = piece.uid();
            self.scene.insert(parent, left.len() + i, piece)?;
            // Names that the file has twice stay as they are.
            let came = !children.contains(&node);
            if came && let Some(name) = own_name(&*self.node(node)?) {
                self.name(node, name)?;
            }
        }
        self.follow()?;
        self.follow_pages()
    }
}

/// Fields that start with this are entries in the `properties` of 3D nodes.
pub(crate) const PROPERTIES: &str = "properties/";

const ONLY_ROOT: &str = "belongs into the root of the scene";

/// Checks a value of a property as scene files have it. Returns another value
/// to use if this one is out of range.
fn check_property(type_name: &str, name: &str, value: &str) -> Result<Option<String>, String> {
    let property = node_type_3d(type_name).and_then(|t| t.property(name));
    let property = property.filter(|p| p.in_files);
    check_3d(
        property.ok_or_else(|| format!("a {type_name} does not have it"))?,
        value,
    )
}

/// Checks an added node and those inside of it. Numbers that nobody could type
/// here may have come from a file, where the engine takes them.
fn check_new(node: &NodeText, instances: &Instances, entries: &Entries) -> Done {
    for field in node.field_names() {
        let value = node.field(field).unwrap_or_default();
        let info = node_type(type_name(node)).and_then(|t| t.property(field));
        if let Some(info) = info
            && matches!(info.kind, PropertyKind::Color | PropertyKind::Choice(_))
        {
            check(info, value).map_err(|message| EditError {
                node: None,
                field: Some(field.to_owned()),
                message,
            })?;
        }
    }
    check_fit(node, instances)?;
    if node.field("resources").is_some() {
        return Err(format!("resources: {ONLY_ROOT}").into());
    }
    let properties = node.field("properties").unwrap_or_default();
    entries.check_names("properties", properties)?;
    let mut children = node.children();
    children.try_for_each(|c| check_new(c, instances, entries))
}

/// Whether the engine loads a node with what it has: a 3D node cannot have what
/// is for 2D nodes or for other 3D nodes. An instance is what its root is.
fn check_fit(node: &NodeText, instances: &Instances) -> Done {
    let places = PLACE_2D.iter().find(|f| node.field(f).is_some());
    let entries = node.entries("properties");
    let wrong = |field: &str, message: String| {
        Err(EditError {
            node: None,
            field: Some(field.to_owned()),
            message,
        })
    };
    let has = |name: &str| entries.iter().any(|(k, _)| k == name);
    if has("quaternion") && has("rotation_degrees") {
        let message = "is there beside quaternion: one of them is enough";
        return wrong("properties/rotation_degrees", message.to_owned());
    }
    // The file of an instance is only read if that makes a difference.
    if places.is_none() && entries.is_empty() && node.desc().instance.is_some() {
        return Ok(());
    }
    let Some(is_3d) = instances.is_3d(node) else {
        return Ok(());
    };
    let name = instances.type_of(node).unwrap_or_default();
    if let Some(field) = places.filter(|_| is_3d) {
        return wrong(field, no_place(node, instances));
    }
    for (key, value) in entries {
        if !is_3d {
            let message = format!("is for 3D nodes, and this is a {name}");
            return wrong("properties", message);
        }
        if let Err(message) = check_property(&name, &key, value) {
            return wrong(&format!("{PROPERTIES}{key}"), message);
        }
    }
    Ok(())
}

/// Why a node cannot have a field for the 2D place of a node.
fn no_place(node: &NodeText, instances: &Instances) -> String {
    let name = instances.type_of(node).unwrap_or_default();
    match instances.has_place_3d(node) {
        true => format!("is for 2D nodes, and this is a {name}"),
        false => format!("is not for a {name}: it has no place"),
    }
}

fn unquoted_type_exists(value: &str) -> bool {
    crate::literal::unquote(value).is_some_and(|t| node_type(&t).is_some())
}

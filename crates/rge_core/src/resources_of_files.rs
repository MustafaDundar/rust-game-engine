//! Meshes and 3D materials of scene files. They are made when a node asks for
//! them, shared by the instances of a file, and described again when a tree is
//! saved.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::lists::Tag;
use crate::properties_3d::Resource3D;
use crate::resources_3d::next_version;
use crate::scene_file::{Building, NEWER, PropertyValue, relative_asset, ron_options};
use crate::{
    Material3DId, Mesh, MeshId, NodeId, NodeKind, Property3D, Property3DKind, ResourceKind3D,
    SceneError, SceneTree, TextureId, Variant, resource_type_3d,
};

/// A mesh or material as a file has it: `{"type": "BoxMesh", "size": (1, 2, 3)}`.
pub(crate) type ResourceDesc = BTreeMap<String, PropertyValue>;

/// Where a scene is from. All that is built from the same origin shares its
/// meshes and materials. It says nothing about the content, so two are always
/// equal.
///
/// The default is for one that was made in code, where only one build shares.
#[derive(Clone, Debug, Default)]
pub struct SceneOrigin(Option<Arc<Origin>>);

#[derive(Debug, PartialEq, Eq, Hash)]
enum Origin {
    File(PathBuf),
    /// A text that was parsed, or a tree that was packed.
    Number(u64),
}

impl PartialEq for SceneOrigin {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl SceneOrigin {
    pub(crate) fn file(path: &Path) -> Self {
        Self(Some(Arc::new(Origin::File(crate::fs::normalize(path)))))
    }

    /// Of its own, for as long as the program runs.
    pub(crate) fn new() -> Self {
        Self(Some(Arc::new(Origin::Number(next_version()))))
    }
}

type ResourceId = (ResourceKind3D, u32);

/// A resource of a file: where the file is from, where in it, and its text.
#[derive(Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    origin: Arc<Origin>,
    place: String,
    text: String,
}

/// What was made of it last.
#[derive(Debug)]
pub(crate) struct Made {
    id: ResourceId,
    /// That of the resource when it was made.
    version: u64,
    /// The textures and materials inside.
    inner: Vec<u32>,
    /// A node that used it when that was last asked, so that the next one who
    /// asks need not look for one.
    user: Option<NodeId>,
}

pub(crate) type MadeOfFiles = HashMap<Key, Made>;

/// The file that is being built.
#[derive(Default)]
pub(crate) struct FileState {
    /// Whether it says which format it has. Then it may be from an engine that
    /// knows more.
    pub has_format: bool,
    origin: Option<Arc<Origin>>,
    /// Child indexes from the root of this file to the node being built.
    pub place: Vec<usize>,
    /// The entries of `resources` that were made already.
    made: HashMap<String, ResourceId>,
}

impl FileState {
    pub fn new(root: &crate::scene_file::NodeDesc) -> Self {
        Self {
            has_format: root.format.is_some(),
            origin: root.origin.0.clone(),
            ..Self::default()
        }
    }
}

/// Whether `#name` can stand for an entry of `resources`. The rest is for names
/// that lead into other files.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
    match name.is_empty() || name.contains(['/', '#', ':']) {
        true => Err(format!(
            "'{name}' cannot be a name in 'resources': it is empty, or has a '/', '#' or ':'"
        )),
        false => Ok(()),
    }
}

/// Which property of which resource is read.
struct At {
    /// For [`Key`].
    place: String,
    /// For messages.
    shown: String,
}

/// Turns what is in the `properties` of a node into what the node has.
pub(crate) struct Reader<'a> {
    pub tree: &'a mut SceneTree,
    pub base: &'a Path,
    /// The entries of the file's root.
    pub resources: &'a BTreeMap<String, ResourceDesc>,
    pub state: &'a mut Building,
    /// The name of the node, for messages.
    pub node: &'a str,
}

impl Reader<'_> {
    /// The value of a property of the node, with ids in place of descriptions.
    /// `None` if it is wrong and that was only noted.
    pub fn value(
        &mut self,
        property: &Property3D,
        value: &PropertyValue,
    ) -> Result<Option<Variant>, SceneError> {
        let has_ids = matches!(
            property.kind,
            Property3DKind::Texture | Property3DKind::Resource(_)
        );
        if !has_ids && !matches!(value, PropertyValue::Map(_)) {
            return Ok(Some(value.into()));
        }
        let place: Vec<String> = self.state.file.place.iter().map(usize::to_string).collect();
        let at = At {
            place: format!("{}:{}", place.join("/"), property.name),
            shown: format!("'{}'", property.name),
        };
        self.resolve(property.kind, value, at)
    }

    fn bad<T>(&mut self, message: String) -> Result<Option<T>, SceneError> {
        self.state.report(SceneError::Parse {
            path: PathBuf::from(self.node),
            message,
        })?;
        Ok(None)
    }

    /// Like [`Self::bad`], for a name that a newer version may have.
    fn unknown<T>(&mut self, mut message: String) -> Result<Option<T>, SceneError> {
        if self.state.file.has_format {
            message.push_str(NEWER);
        }
        self.bad(message)
    }

    fn resolve(
        &mut self,
        kind: Property3DKind,
        value: &PropertyValue,
        at: At,
    ) -> Result<Option<Variant>, SceneError> {
        let shown = &at.shown;
        match (kind, value) {
            (Property3DKind::Texture, PropertyValue::Str(file)) => self.texture(file),
            (Property3DKind::Texture, _) => {
                self.bad(format!("{shown}: write the path of a picture in quotes"))
            }
            (Property3DKind::Resource(of), value) => {
                let id = match value {
                    PropertyValue::Map(desc) => self.make(of, desc, &at)?,
                    PropertyValue::Str(name) if name.starts_with('#') => {
                        self.named(of, &name[1..], &at)?
                    }
                    _ => {
                        let instead = "write \"#name\" or {\"type\": ...}";
                        return self.bad(format!("{shown}: {instead}"));
                    }
                };
                Ok(id.map(|(of, id)| match of {
                    ResourceKind3D::Mesh => MeshId(id).into(),
                    ResourceKind3D::Material => Material3DId(id).into(),
                }))
            }
            (_, PropertyValue::Map(_)) => self.bad(format!("{shown} does not take a map")),
            (_, value) => Ok(Some(value.into())),
        }
    }

    /// Always with crisp pixels, the default of 2D nodes: the first one who loads
    /// a file decides for all, and in 3D the material says how it is drawn.
    fn texture(&mut self, file: &str) -> Result<Option<Variant>, SceneError> {
        let path = self.base.join(file);
        match crate::scene_file::load_texture(self.tree, &path, true) {
            Ok(id) => Ok(Some(id.into())),
            Err(e) => self.state.report(e).map(|()| None),
        }
    }

    /// An entry of the file's `resources`.
    fn named(
        &mut self,
        of: ResourceKind3D,
        name: &str,
        at: &At,
    ) -> Result<Option<ResourceId>, SceneError> {
        let shown = &at.shown;
        let Some(desc) = self.resources.get(name) else {
            return self.bad(format!(
                "{shown}: there is no \"{name}\" in the 'resources' of the file's root"
            ));
        };
        // Before anything is made of it: a mesh that names itself as its material
        // would never end.
        let own = match desc.get("type") {
            Some(PropertyValue::Str(t)) => resource_type_3d(t).map(|t| t.of),
            _ => None,
        };
        if own.is_some_and(|own| own != of) {
            return self.bad(format!("{shown}: '#{name}' is no {}", of.name()));
        }
        if let Some(made) = self.state.file.made.get(name) {
            return Ok(Some(*made));
        }
        let entry = At {
            place: format!("#{name}"),
            shown: format!("{shown}: '#{name}'"),
        };
        // One that cannot be made is not noted, so that each node says why.
        let Some(made) = self.make(of, desc, &entry)? else {
            return Ok(None);
        };
        if let Some((_, known)) = self.tree.resource_file_mut(made) {
            name.clone_into(known);
        }
        self.state.file.made.insert(name.to_owned(), made);
        Ok(Some(made))
    }

    /// The mesh or material that `desc` says: the one that was made of it before
    /// if that is still right, else a new one.
    fn make(
        &mut self,
        of: ResourceKind3D,
        desc: &ResourceDesc,
        at: &At,
    ) -> Result<Option<ResourceId>, SceneError> {
        let shown = &at.shown;
        let Some(PropertyValue::Str(type_name)) = desc.get("type") else {
            return self.bad(format!("{shown}: it needs a \"type\", such as \"BoxMesh\""));
        };
        let Some(resource_type) = resource_type_3d(type_name) else {
            return self.unknown(format!("{shown}: unknown type '{type_name}'"));
        };
        if resource_type.of != of {
            return self.bad(format!("{shown}: a {type_name} is no {}", of.name()));
        }
        let (mut values, mut inner) = (Vec::new(), Vec::new());
        for (name, value) in desc.iter().filter(|(name, _)| *name != "type") {
            let Some(property) = resource_type.property(name) else {
                let message = format!("{shown}: a {type_name} has no property '{name}'");
                self.unknown::<()>(message)?;
                continue;
            };
            let below = At {
                place: format!("{}.{name}", at.place),
                shown: format!("{shown}: '{name}'"),
            };
            let Some(value) = self.resolve(property.kind, value, below)? else {
                continue;
            };
            match property.accept(&value) {
                Ok(value) => {
                    inner.extend(id_in(&value));
                    values.push((property, value));
                }
                Err(e) => {
                    self.bad::<()>(format!("{shown}: {e}"))?;
                }
            }
        }
        let key = self.state.file.origin.clone().map(|origin| Key {
            origin,
            place: at.place.clone(),
            text: ron_options().to_string(desc).unwrap_or_default(),
        });
        if let Some(id) = key.as_ref().and_then(|key| self.tree.made_of(key, &inner)) {
            return Ok(Some(id));
        }
        let made = self.tree.add_from_file(resource_type.build(&values), inner);
        let id = made.id;
        if let Some(key) = key {
            self.tree.resources_of_files.insert(key, made);
        }
        Ok(Some(id))
    }
}

/// The id of a texture, a mesh or a material.
fn id_in(value: &Variant) -> Option<u32> {
    match value {
        Variant::Texture(TextureId(id))
        | Variant::Mesh(MeshId(id))
        | Variant::Material3D(Material3DId(id)) => Some(*id),
        _ => None,
    }
}

impl SceneTree {
    fn add_from_file(&mut self, resource: Resource3D, inner: Vec<u32>) -> Made {
        let id = match resource {
            Resource3D::Mesh(m) => (ResourceKind3D::Mesh, self.meshes.add(m).0),
            Resource3D::Material(m) => (ResourceKind3D::Material, self.materials_3d.add(m).0),
        };
        if let Some((from_file, _)) = self.resource_file_mut(id) {
            *from_file = true;
        }
        Made {
            id,
            version: self.resource_version(id).unwrap_or_default(),
            inner,
            user: None,
        }
    }

    /// `None` if it was removed.
    fn resource_version(&self, (of, id): ResourceId) -> Option<u64> {
        match of {
            ResourceKind3D::Mesh => self.meshes.all.get(id).map(|e| e.version),
            ResourceKind3D::Material => self.materials_3d.all.get(id).map(|e| e.version),
        }
    }

    /// The name that it had in its file. Empty without one.
    fn resource_name(&self, (of, id): ResourceId) -> Option<&str> {
        match of {
            ResourceKind3D::Mesh => self.meshes.all.get(id).map(|e| &*e.name),
            ResourceKind3D::Material => self.materials_3d.all.get(id).map(|e| &*e.name),
        }
    }

    /// Whether it is from a file, and its name there.
    fn resource_file_mut(&mut self, (of, id): ResourceId) -> Option<(&mut bool, &mut String)> {
        match of {
            ResourceKind3D::Mesh => {
                let entry = self.meshes.all.untouched_mut(id)?;
                Some((&mut entry.from_file, &mut entry.name))
            }
            ResourceKind3D::Material => {
                let entry = self.materials_3d.all.untouched_mut(id)?;
                Some((&mut entry.from_file, &mut entry.name))
            }
        }
    }

    /// What was made of a part of a file, if it is still as the file says, or if
    /// code changed it and a node shows it: like in Godot, where a resource stays
    /// for as long as somebody has it.
    fn made_of(&mut self, key: &Key, inner: &[u32]) -> Option<ResourceId> {
        let made = self.resources_of_files.get(key)?;
        let (id, user) = (made.id, made.user);
        let version = self.resource_version(id)?;
        if made.inner != inner {
            return None;
        }
        if version != made.version {
            let known = user.filter(|&node| self.is_shown_by(node, id));
            let user = known.or_else(|| {
                let nodes = self.nodes_of(Tag::MeshInstance3D);
                nodes.iter().copied().find(|&n| self.is_shown_by(n, id))
            })?;
            self.resources_of_files.get_mut(key)?.user = Some(user);
        }
        Some(id)
    }

    /// Whether a node has it that is not about to be freed.
    fn is_shown_by(&self, node: NodeId, id: ResourceId) -> bool {
        let node = self.node(node).filter(|n| !n.queued_for_free);
        node.is_some_and(|n| self.has_resource(&n.kind, id))
    }

    /// Whether a node of this kind shows a mesh, or has a material as its own or
    /// in its mesh.
    fn has_resource(&self, kind: &NodeKind, (of, id): ResourceId) -> bool {
        let NodeKind::MeshInstance3D(m) = kind else {
            return false;
        };
        match of {
            ResourceKind3D::Mesh => m.mesh.0 == id,
            ResourceKind3D::Material => {
                let mesh = self.meshes.get(m.mesh).into_iter();
                let mut inside = mesh.flat_map(Mesh::materials);
                m.material_override.0 == id || inside.any(|m| m.0 == id)
            }
        }
    }

    /// Forgets the files of what is not there any more.
    pub(crate) fn forget_removed_resources(&mut self) {
        let mut all = std::mem::take(&mut self.resources_of_files);
        all.retain(|_, made| self.resource_version(made.id).is_some());
        self.resources_of_files = all;
    }
}

/// How the meshes and materials of some nodes are saved: those that several
/// places use, and those with a name in the file they are from, by name.
pub(crate) struct Writer<'a> {
    tree: &'a SceneTree,
    nodes: &'a [NodeId],
    base: &'a Path,
    names: HashMap<ResourceId, String>,
}

impl<'a> Writer<'a> {
    /// For these nodes, in the order of the tree.
    pub fn new(tree: &'a SceneTree, nodes: &'a [NodeId], base: &'a Path) -> Self {
        let mut writer = Self {
            tree,
            nodes,
            base,
            names: HashMap::new(),
        };
        // In the order in which they are met.
        let mut met: Vec<(ResourceId, usize)> = Vec::new();
        let mut index = HashMap::new();
        // Whether it was not met before.
        let mut meet = |id: ResourceId| {
            if tree.resource_version(id).is_none() {
                return false;
            }
            let i = *index.entry(id).or_insert(met.len());
            if i == met.len() {
                met.push((id, 0));
            }
            met[i].1 += 1;
            met[i].1 == 1
        };
        for node in nodes.iter().filter_map(|&id| tree.node(id)) {
            let NodeKind::MeshInstance3D(m) = &node.kind else {
                continue;
            };
            let is_new = meet((ResourceKind3D::Mesh, m.mesh.0));
            match tree.meshes.get(m.mesh) {
                // Each node loses it, so each one is told.
                Some(Mesh::Array(_)) => log::warn!(
                    "pack: the mesh of '{}' was made by code and will not be saved",
                    node.name
                ),
                Some(mesh) if is_new => mesh.materials().for_each(|m| {
                    meet((ResourceKind3D::Material, m.0));
                }),
                _ => {}
            }
            meet((ResourceKind3D::Material, m.material_override.0));
        }
        let known = |id| tree.resource_name(id).unwrap_or_default();
        let shared = met.iter().filter_map(|&(id, count)| {
            let of = writer.resource(id)?.resource_type()?;
            let named = !known(id).is_empty();
            (named || count > 1).then_some((id, if named { known(id) } else { of.name }))
        });
        // Who has a name first keeps it.
        let (mut names, mut rest, mut taken) = (HashMap::new(), Vec::new(), HashSet::new());
        for (id, name) in shared {
            match !known(id).is_empty() && taken.insert(name.to_owned()) {
                true => _ = names.insert(id, name.to_owned()),
                false => rest.push((id, name)),
            }
        }
        for (id, name) in rest {
            let numbered = (2..).map(|i| format!("{name}{i}"));
            let mut free = std::iter::once(name.to_owned()).chain(numbered);
            let name = free.find(|n| taken.insert(n.clone()));
            names.extend(name.map(|name| (id, name)));
        }
        writer.names = names;
        writer
    }

    /// `None` if it was removed.
    fn resource(&self, (of, id): ResourceId) -> Option<Resource3D> {
        match of {
            ResourceKind3D::Mesh => {
                let mesh = self.tree.meshes.get(MeshId(id));
                mesh.cloned().map(Resource3D::Mesh)
            }
            ResourceKind3D::Material => {
                let material = self.tree.materials_3d.get(Material3DId(id));
                material.cloned().map(Resource3D::Material)
            }
        }
    }

    /// The `resources` of the root.
    pub fn resources(&self) -> BTreeMap<String, ResourceDesc> {
        // By name, so that warnings come in the same order each time.
        let all: BTreeMap<&String, ResourceId> =
            self.names.iter().map(|(id, name)| (name, *id)).collect();
        all.into_iter()
            .filter_map(|(name, id)| Some((name.clone(), self.describe(id)?)))
            .collect()
    }

    fn describe(&self, id: ResourceId) -> Option<ResourceDesc> {
        let resource = self.resource(id)?;
        let type_name = resource.resource_type()?.name;
        let values = resource.values_for_file();
        for (name, value) in &values {
            let Variant::Texture(texture) = value else {
                continue;
            };
            if *texture == TextureId::WHITE || self.path(*texture).is_some() {
                continue;
            }
            let nodes = self.nodes.iter().filter_map(|&n| self.tree.node(n));
            for node in nodes.filter(|n| self.tree.has_resource(&n.kind, id)) {
                log::warn!(
                    "pack: the {name} in a material of '{}' was not loaded from a file and will \
                     not be saved",
                    node.name
                );
            }
        }
        let mut desc = self.values(values);
        desc.insert("type".into(), PropertyValue::Str(type_name.into()));
        Some(desc)
    }

    /// `None` for a texture that was made by code, and for the white one.
    fn path(&self, texture: TextureId) -> Option<String> {
        relative_asset(self.tree.textures.path_of(texture), self.base)
    }

    /// Values as files have them. What cannot be saved is left out.
    pub fn values(&self, values: Vec<(&'static str, Variant)>) -> ResourceDesc {
        let values = values.into_iter();
        values
            .filter_map(|(name, value)| Some((name.to_owned(), self.value(&value)?)))
            .collect()
    }

    fn value(&self, value: &Variant) -> Option<PropertyValue> {
        let id = match value {
            Variant::Texture(id) => return self.path(*id).map(PropertyValue::Str),
            Variant::Mesh(id) => (ResourceKind3D::Mesh, id.0),
            Variant::Material3D(id) => (ResourceKind3D::Material, id.0),
            other => return PropertyValue::from_variant(other),
        };
        match self.names.get(&id) {
            Some(name) => Some(PropertyValue::Str(format!("#{name}"))),
            None => self.describe(id).map(PropertyValue::Map),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PackedScene;

    #[test]
    fn what_was_removed_is_forgotten() {
        let mut tree = SceneTree::new();
        for i in 1..4 {
            let text = format!(
                "(format: 3, type: \"MeshInstance3D\", properties: {{\"mesh\": \
                 {{\"type\": \"SphereMesh\", \"radius\": {i}, \"material\": \
                 {{\"type\": \"StandardMaterial3D\"}}}}}})"
            );
            let scene = PackedScene::parse(&text, Path::new("")).unwrap();
            let root = tree.root();
            let node = tree.instantiate_scene(root, &scene).unwrap();
            assert_eq!(tree.resources_of_files.len(), 2);
            tree.queue_free(node);
            assert_eq!(tree.remove_unused_resources_3d(), 2);
            assert!(tree.resources_of_files.is_empty());
        }
    }
}

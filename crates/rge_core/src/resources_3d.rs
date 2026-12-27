//! What the registries of meshes and 3D materials have in common: ids that are
//! never given twice, and a number for each state that something was in.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

#[cfg(feature = "gltf")]
use crate::lists::Tag;
#[cfg(any(feature = "scene", feature = "gltf"))]
use crate::{Mesh, NodeId, ResourceKind3D};
use crate::{NodeKind, SceneTree};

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
    /// It was made for a node from a scene file, not by code.
    pub from_file: bool,
    /// The name in the `resources` of that file. Empty without one.
    #[cfg(feature = "scene")]
    pub name: String,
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
            from_file: false,
            #[cfg(feature = "scene")]
            name: String::new(),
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

impl<T> Registry<T> {
    /// Removes those from scene files that are not in `used`. Returns how many.
    fn remove_unused(&mut self, used: &HashSet<u32>) -> usize {
        let before = self.entries.len();
        self.entries
            .retain(|id, e| !e.from_file || used.contains(id));
        let removed = before - self.entries.len();
        if removed > 0 {
            self.change();
        }
        removed
    }
}

impl SceneTree {
    /// Removes the meshes and 3D materials that were made from scene files and
    /// that no node in the tree uses: for after a change of level. Those that
    /// code added stay. Returns how many it removed.
    ///
    /// Nodes that are queued to be freed do not count, so it can be called right
    /// after [`Self::queue_free`]. An id that only a script or a node outside the
    /// tree has goes too.
    pub fn remove_unused_resources_3d(&mut self) -> usize {
        let (mut meshes, mut materials) = (HashSet::new(), HashSet::new());
        for id in self.tree_order() {
            if let Some(n) = self.node(id).filter(|n| !n.queued_for_free)
                && let NodeKind::MeshInstance3D(m) = &n.kind
            {
                meshes.insert(m.mesh.0);
                materials.insert(m.material_override.0);
            }
        }
        let removed = self.meshes.all.remove_unused(&meshes);
        for mesh in self.meshes.all.entries.values() {
            materials.extend(mesh.value.mesh.materials().map(|m| m.0));
        }
        let removed = removed + self.materials_3d.all.remove_unused(&materials);
        #[cfg(feature = "scene")]
        self.forget_removed_resources();
        #[cfg(feature = "gltf")]
        self.forget_removed_gltf_resources();
        removed
    }

    /// `None` if the mesh or material was removed.
    #[cfg(any(feature = "scene", feature = "gltf"))]
    pub(crate) fn resource_version(&self, (of, id): (ResourceKind3D, u32)) -> Option<u64> {
        match of {
            ResourceKind3D::Mesh => self.meshes.all.get(id).map(|e| e.version),
            ResourceKind3D::Material => self.materials_3d.all.get(id).map(|e| e.version),
        }
    }

    /// Whether a node has this mesh or material and is not queued for free.
    #[cfg(any(feature = "scene", feature = "gltf"))]
    pub(crate) fn is_shown_by(&self, node: NodeId, id: (ResourceKind3D, u32)) -> bool {
        let node = self.node(node).filter(|n| !n.queued_for_free);
        node.is_some_and(|n| self.has_resource(&n.kind, id))
    }

    /// Whether any live (not queued for free) node in the tree shows this mesh
    /// or material.
    #[cfg(feature = "gltf")]
    pub(crate) fn is_resource_shown(&self, id: (ResourceKind3D, u32)) -> bool {
        self.nodes_of(Tag::MeshInstance3D)
            .iter()
            .copied()
            .any(|n| self.is_shown_by(n, id))
    }

    /// Whether a node of this kind shows a mesh, or has a material as its own or
    /// in its mesh.
    #[cfg(any(feature = "scene", feature = "gltf"))]
    pub(crate) fn has_resource(&self, kind: &NodeKind, (of, id): (ResourceKind3D, u32)) -> bool {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoxMesh, Material3DId, MeshId, Node, StandardMaterial3D};

    #[test]
    fn what_no_node_uses_goes_if_it_is_from_a_file() {
        let mut tree = SceneTree::new();
        let from_file = |tree: &mut SceneTree| {
            let material = tree.materials_3d.add(StandardMaterial3D::default());
            let mesh = tree.meshes.add(BoxMesh {
                material,
                ..Default::default()
            });
            tree.meshes.all.untouched_mut(mesh.0).unwrap().from_file = true;
            let entry = tree.materials_3d.all.untouched_mut(material.0);
            entry.unwrap().from_file = true;
            (mesh, material)
        };
        let [shown, freed, unused] = [(); 3].map(|_| from_file(&mut tree));
        let by_code = tree.meshes.duplicate(unused.0);
        let root = tree.root();
        let node = Node::mesh_instance_3d("Shown", shown.0);
        let other = tree.materials_3d.duplicate(shown.1);
        let entry = tree.materials_3d.all.untouched_mut(other.0);
        entry.unwrap().from_file = true;
        let id = tree.add_child(root, node.with_material_override(other));
        let level = tree.add_child(root, Node::mesh_instance_3d("Level", freed.0));
        tree.queue_free(level);
        assert_eq!(tree.remove_unused_resources_3d(), 3);
        let meshes = |t: &SceneTree, ids: &[MeshId]| ids.iter().all(|&m| t.meshes.get(m).is_some());
        assert!(meshes(&tree, &[shown.0, by_code]));
        assert!(!meshes(&tree, &[freed.0]) && !meshes(&tree, &[unused.0]));
        let has = |t: &SceneTree, m: Material3DId| t.materials_3d.get(m).is_some();
        // The copy that code made of a mesh still has the material of the file.
        assert!(has(&tree, shown.1) && has(&tree, other) && has(&tree, unused.1));
        assert!(!has(&tree, freed.1));
        assert_eq!(tree.remove_unused_resources_3d(), 0);
        tree.mesh_instance_3d_mut(id).unwrap().material_override = Material3DId::NONE;
        assert_eq!(tree.remove_unused_resources_3d(), 1);
    }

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

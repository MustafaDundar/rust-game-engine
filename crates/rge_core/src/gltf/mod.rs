//! 3D models from glTF 2.0 files (`.glb`, `.gltf`), as Blender and others export
//! them.

mod decode;
mod json;
mod model;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::fs::FileStamp;
use crate::resources_3d::next_version;
use crate::{
    ArrayMesh, Material3DId, MeshId, Node, NodeId, ResourceKind3D, SceneTree, StandardMaterial3D,
    TextureId, Transform3D,
};

use self::decode::{is_glb, parse_glb};
use self::model::{
    DecodedNode, Fingerprint, ParsedScene, extract_dependencies, parse_document, sanitize_node_name,
};

/// Why a model cannot be loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct GltfError {
    pub path: PathBuf,
    pub message: String,
}

impl std::fmt::Display for GltfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.message)
    }
}

impl std::error::Error for GltfError {}

/// Identifies a loaded glTF model in a [`SceneTree`]'s resource cache.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum GltfKey {
    /// From a file: normalized path plus content fingerprint of all read files.
    File {
        path: PathBuf,
        fingerprint: [u64; 2],
        total_len: u64,
    },
    /// From [`Gltf::parse`]: unique per parse call, shared across clones.
    Parsed(u64),
}

#[derive(Debug)]
struct GltfData {
    key: GltfKey,
    root_name: String,
    scene: ParsedScene,
}

#[derive(Clone, Copy, Debug)]
struct CachedId<Id> {
    id: Id,
    version: u64,
}

#[derive(Debug)]
struct CachedFile {
    model: Gltf,
    stamps: Vec<(PathBuf, FileStamp)>,
}

/// Per-tree cache of meshes, materials, textures, and recently loaded models.
#[derive(Debug, Default)]
pub(crate) struct GltfCache {
    entries: HashMap<GltfKey, CachedGltf>,
    files: HashMap<PathBuf, CachedFile>,
}

#[derive(Debug, Default)]
struct CachedGltf {
    textures: Vec<Option<TextureId>>,
    materials: Vec<Option<CachedId<Material3DId>>>,
    default_material: Option<CachedId<Material3DId>>,
    meshes: Vec<Option<CachedId<MeshId>>>,
}

impl CachedGltf {
    fn has_live_meshes_or_materials(&self) -> bool {
        self.meshes.iter().any(Option::is_some)
            || self.materials.iter().any(Option::is_some)
            || self.default_material.is_some()
    }
}

/// A model from a glTF file, like the scene that Godot imports one as.
///
/// ```no_run
/// # use rge_core::prelude::*;
/// # let mut tree = SceneTree::new();
/// # let root = tree.root();
/// // Once:
/// let house = tree.load_gltf(root, "assets/house.glb").unwrap();
/// // Often, with the same meshes, materials and pictures:
/// let tree_model = rge_core::Gltf::load("assets/tree.glb").unwrap();
/// for x in 0..10 {
///     let node = tree_model.instantiate(&mut tree);
///     tree.add_child(root, node.with_position_3d(vec3(x as f32, 0.0, 0.0)));
/// }
/// ```
#[derive(Clone, Debug)]
pub struct Gltf {
    data: Arc<GltfData>,
}

impl Gltf {
    /// Reads a file and all that it refers to (also embedded ones, see
    /// [`crate::fs`]).
    pub fn load(path: impl AsRef<Path>) -> Result<Self, GltfError> {
        let path = path.as_ref();
        let bytes = crate::fs::read(path).map_err(|e| GltfError {
            path: path.to_path_buf(),
            message: format!("could not read file: {e}"),
        })?;
        let base_dir = parent_dir(path);
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let root_name = sanitize_node_name(stem, "Model");
        Self::from_bytes(&bytes, &base_dir, path, Some(path), root_name)
    }

    /// Reads the bytes of a `.glb` or `.gltf` file. What it refers to is looked
    /// for in `base_dir`.
    pub fn parse(bytes: &[u8], base_dir: impl Into<PathBuf>) -> Result<Self, GltfError> {
        let base_dir = base_dir.into();
        Self::from_bytes(bytes, &base_dir, &base_dir, None, "Model".into())
    }

    fn from_bytes(
        bytes: &[u8],
        base_dir: &Path,
        display_path: &Path,
        source_file: Option<&Path>,
        root_name: String,
    ) -> Result<Self, GltfError> {
        let mut fingerprint = Fingerprint::new();
        fingerprint.update(b'M', bytes);

        let (json_bytes, bin_chunk) = if is_glb(bytes) {
            let glb = parse_glb(bytes).map_err(|message| GltfError {
                path: display_path.to_path_buf(),
                message,
            })?;
            (glb.json, glb.bin)
        } else {
            (bytes, None)
        };

        let root_json = json::parse_bytes(json_bytes).map_err(|message| GltfError {
            path: display_path.to_path_buf(),
            message,
        })?;

        let mut scene = parse_document(
            &root_json,
            bin_chunk,
            base_dir,
            display_path,
            &mut fingerprint,
        )
        .map_err(|(path, message)| GltfError { path, message })?;

        if let Some(file) = source_file {
            scene.dependencies.push(file.to_path_buf());
        }
        scene.dependencies.sort();
        scene.dependencies.dedup();

        let key = match source_file {
            Some(file) => {
                let (fp, total_len) = fingerprint.finish();
                GltfKey::File {
                    path: crate::fs::normalize(file),
                    fingerprint: fp,
                    total_len,
                }
            }
            None => GltfKey::Parsed(next_version()),
        };

        Ok(Self {
            data: Arc::new(GltfData {
                key,
                root_name,
                scene,
            }),
        })
    }

    /// The nodes of the model, for `SceneTree::add_child`. All that are made from
    /// one model, or from the same file, share their meshes, materials and
    /// pictures.
    pub fn instantiate(&self, tree: &mut SceneTree) -> Node {
        let data = &self.data;
        let scene = &data.scene;

        let mut cached = tree
            .gltf_resources
            .entries
            .remove(&data.key)
            .unwrap_or_default();
        cached.textures.resize(scene.images.len(), None);
        cached.materials.resize(scene.materials.len(), None);
        cached.meshes.resize(scene.meshes.len(), None);

        // Ensure materials (and their textures) are live in `tree`.
        // Those that are made again leave their old id here.
        let mut replaced = Vec::new();
        for (i, mat_def) in scene.materials.iter().enumerate() {
            if !scene.used_materials[i] {
                continue;
            }
            if material_alive(tree, cached.materials[i]) {
                continue;
            }
            let mut mat = mat_def.material.clone();
            if let Some(img) = mat_def.albedo_image {
                mat.albedo_texture = ensure_texture(tree, &mut cached.textures, scene, img);
            }
            if let Some(img) = mat_def.metallic_roughness_image {
                let tid = ensure_texture(tree, &mut cached.textures, scene, img);
                mat.metallic_texture = tid;
                mat.roughness_texture = tid;
            }
            if let Some(img) = mat_def.normal_image {
                mat.normal_texture = ensure_texture(tree, &mut cached.textures, scene, img);
            }
            if let Some(img) = mat_def.emission_image {
                mat.emission_texture = ensure_texture(tree, &mut cached.textures, scene, img);
            }
            let id = tree.materials_3d.add(mat);
            let version = tree.materials_3d.all.get(id.0).map_or(0, |e| e.version);
            if let Some(entry) = tree.materials_3d.all.untouched_mut(id.0) {
                entry.from_file = true;
            }
            let old = cached.materials[i].replace(CachedId { id, version });
            replaced.extend(old.map(|c| c.id));
        }

        // Ensure default glTF material if any used surface has no material index.
        if scene.used_default_material && !material_alive(tree, cached.default_material) {
            let mat = StandardMaterial3D {
                metallic: 1.0,
                roughness: 1.0,
                vertex_color_use_as_albedo: scene.default_material_vertex_colors,
                ..StandardMaterial3D::default()
            };
            let id = tree.materials_3d.add(mat);
            let version = tree.materials_3d.all.get(id.0).map_or(0, |e| e.version);
            if let Some(entry) = tree.materials_3d.all.untouched_mut(id.0) {
                entry.from_file = true;
            }
            let old = cached.default_material.replace(CachedId { id, version });
            replaced.extend(old.map(|c| c.id));
        }

        // Ensure meshes are live and point to live materials.
        for (i, mesh_def) in scene.meshes.iter().enumerate() {
            if !scene.used_meshes[i] {
                continue;
            }
            // Asks the mesh and not the file: code may have given it others.
            let is_current = |id: Material3DId| {
                id == Material3DId::NONE
                    || !replaced.contains(&id) && tree.materials_3d.get(id).is_some()
            };
            if mesh_alive(tree, cached.meshes[i])
                && let Some(mesh) = cached.meshes[i].and_then(|c| tree.meshes.get(c.id))
                && mesh.materials().all(is_current)
            {
                continue;
            }
            let surfaces = mesh_def
                .surfaces
                .iter()
                .map(|s| {
                    let mut surf = s.surface.clone();
                    surf.material = match s.material_index {
                        Some(m) => cached.materials[m].map_or(Material3DId::NONE, |c| c.id),
                        None => cached.default_material.map_or(Material3DId::NONE, |c| c.id),
                    };
                    surf
                })
                .collect();
            let id = tree.meshes.add(ArrayMesh::new(surfaces));
            let version = tree.meshes.all.get(id.0).map_or(0, |e| e.version);
            if let Some(entry) = tree.meshes.all.untouched_mut(id.0) {
                entry.from_file = true;
            }
            cached.meshes[i] = Some(CachedId { id, version });
        }

        let mesh_ids: Vec<Option<MeshId>> = cached.meshes.iter().map(|s| s.map(|c| c.id)).collect();
        if cached.has_live_meshes_or_materials() {
            tree.gltf_resources.entries.insert(data.key.clone(), cached);
        }

        let children = scene.root_children.iter().map(|n| build_node(n, &mesh_ids));
        Node::node3d(&data.root_name).with_children(children)
    }

    /// Every file that it was read from.
    pub fn dependencies(&self) -> Vec<PathBuf> {
        self.data.scene.dependencies.clone()
    }
}

/// Lists the model file itself and any relative buffer/image URIs in its JSON,
/// without reading or decoding external files or image payloads.
pub(crate) fn file_dependencies(path: &Path) -> Vec<PathBuf> {
    let mut deps = vec![path.to_path_buf()];
    let Some(json_bytes) = read_json_only(path) else {
        return deps;
    };
    let Ok(root_json) = json::parse_bytes(&json_bytes) else {
        return deps;
    };
    let base_dir = parent_dir(path);
    deps.extend(extract_dependencies(&root_json, &base_dir));
    deps.sort();
    deps.dedup();
    deps
}

fn read_json_only(path: &Path) -> Option<Vec<u8>> {
    // For regular disk files, read only the GLB header + JSON chunk when it is
    // a `.glb`, so large BIN chunks are never touched.
    #[cfg(not(target_arch = "wasm32"))]
    if !crate::fs::is_user_path(path) && !crate::fs::is_embedded(path) {
        use std::io::Read;
        let mut file = std::fs::File::open(path).ok()?;
        let file_len = file.metadata().ok()?.len();
        let mut hdr = [0u8; 20];
        if file_len >= 20 && file.read_exact(&mut hdr).is_ok() && &hdr[..4] == b"glTF" {
            let version = u32::from_le_bytes(hdr[4..8].try_into().unwrap());
            let chunk_len = u32::from_le_bytes(hdr[12..16].try_into().unwrap()) as u64;
            let chunk_type = u32::from_le_bytes(hdr[16..20].try_into().unwrap());
            if version == 2 && chunk_type == 0x4E4F_534A && chunk_len <= file_len - 20 {
                let mut json = vec![0u8; chunk_len as usize];
                file.read_exact(&mut json).ok()?;
                return Some(json);
            }
            return None;
        }
        return std::fs::read(path).ok();
    }

    let bytes = crate::fs::read(path).ok()?;
    if is_glb(&bytes) {
        parse_glb(&bytes).ok().map(|g| g.json.to_vec())
    } else {
        Some(bytes.into_owned())
    }
}

fn material_alive(tree: &SceneTree, slot: Option<CachedId<Material3DId>>) -> bool {
    let Some(cached) = slot else {
        return false;
    };
    let res = (ResourceKind3D::Material, cached.id.0);
    let Some(version) = tree.resource_version(res) else {
        return false;
    };
    version == cached.version || tree.is_resource_shown(res)
}

fn mesh_alive(tree: &SceneTree, slot: Option<CachedId<MeshId>>) -> bool {
    let Some(cached) = slot else {
        return false;
    };
    let res = (ResourceKind3D::Mesh, cached.id.0);
    let Some(version) = tree.resource_version(res) else {
        return false;
    };
    version == cached.version || tree.is_resource_shown(res)
}

impl SceneTree {
    /// Loads a model and adds it under `parent`.
    pub fn load_gltf(
        &mut self,
        parent: NodeId,
        path: impl AsRef<Path>,
    ) -> Result<NodeId, GltfError> {
        let path = path.as_ref();
        let normalized = crate::fs::normalize(path);
        let model = self.load_gltf_cached(path, &normalized)?;
        let node = model.instantiate(self);
        Ok(self.add_child(parent, node))
    }

    /// Returns the last loaded [`Gltf`] for `normalized` if none of its files
    /// changed, otherwise loads it fresh and caches it when its file stamps are
    /// safe to keep.
    pub(crate) fn load_gltf_cached(
        &mut self,
        path: &Path,
        normalized: &Path,
    ) -> Result<Gltf, GltfError> {
        self.load_gltf_cached_with(path, normalized, |path| Gltf::load(path))
    }

    fn load_gltf_cached_with(
        &mut self,
        path: &Path,
        normalized: &Path,
        load: impl FnOnce(&Path) -> Result<Gltf, GltfError>,
    ) -> Result<Gltf, GltfError> {
        if let Some(cached) = self.gltf_resources.files.get(normalized)
            && cached
                .stamps
                .iter()
                .all(|(p, old)| crate::fs::file_stamp(p).as_ref() == Some(old))
        {
            return Ok(cached.model.clone());
        }

        // Before reading: a file that is replaced meanwhile must not pass for
        // what was read.
        let before: HashMap<PathBuf, FileStamp> = file_dependencies(path)
            .into_iter()
            .filter_map(|dep| {
                let stamp = crate::fs::file_stamp(&dep)?;
                stamp.is_cacheable().then_some((dep, stamp))
            })
            .collect();

        let model = match load(path) {
            Ok(model) => model,
            Err(e) => {
                self.gltf_resources.files.remove(normalized);
                return Err(e);
            }
        };

        let stamps: Option<Vec<(PathBuf, FileStamp)>> = model
            .data
            .scene
            .dependencies
            .iter()
            .map(|dep| Some((dep.clone(), before.get(dep)?.clone())))
            .collect();

        if let Some(stamps) = stamps {
            self.gltf_resources.files.insert(
                normalized.to_path_buf(),
                CachedFile {
                    model: model.clone(),
                    stamps,
                },
            );
        } else {
            self.gltf_resources.files.remove(normalized);
        }

        Ok(model)
    }

    /// Forgets the meshes and materials of models that were removed, and drops
    /// cached decoded models that no node uses. Textures cannot be removed, so
    /// their ids are kept for the next time.
    pub(crate) fn forget_removed_gltf_resources(&mut self) {
        let mut entries = std::mem::take(&mut self.gltf_resources.entries);
        entries.retain(|_, cached| {
            let mut any_alive = cached.textures.iter().any(Option::is_some);
            for slot in &mut cached.meshes {
                if let Some(c) = *slot {
                    if self.meshes.get(c.id).is_some() {
                        any_alive = true;
                    } else {
                        *slot = None;
                    }
                }
            }
            for slot in &mut cached.materials {
                if let Some(c) = *slot {
                    if self.materials_3d.get(c.id).is_some() {
                        any_alive = true;
                    } else {
                        *slot = None;
                    }
                }
            }
            if let Some(c) = cached.default_material {
                if self.materials_3d.get(c.id).is_some() {
                    any_alive = true;
                } else {
                    cached.default_material = None;
                }
            }
            any_alive
        });
        self.gltf_resources.files.retain(|_, cached_file| {
            entries
                .get(&cached_file.model.data.key)
                .is_some_and(CachedGltf::has_live_meshes_or_materials)
        });
        self.gltf_resources.entries = entries;
    }
}

fn ensure_texture(
    tree: &mut SceneTree,
    textures: &mut [Option<TextureId>],
    scene: &ParsedScene,
    img_idx: usize,
) -> TextureId {
    if let Some(id) = textures[img_idx] {
        return id;
    }
    let Some(img) = &scene.images[img_idx] else {
        return TextureId::WHITE;
    };
    let id = if img.is_color {
        tree.textures
            .create_rgba(img.width, img.height, img.rgba.clone(), false)
    } else {
        tree.textures
            .create_linear(img.width, img.height, img.rgba.clone(), false)
    };
    textures[img_idx] = Some(id);
    id
}

fn build_node(decoded: &DecodedNode, mesh_ids: &[Option<MeshId>]) -> Node {
    let mut node = match decoded.mesh.and_then(|m| mesh_ids[m]) {
        Some(mesh_id) => Node::mesh_instance_3d(&decoded.name, mesh_id),
        None => Node::node3d(&decoded.name),
    };
    if decoded.transform != Transform3D::IDENTITY {
        node = node.with_transform_3d(decoded.transform);
    }
    if !decoded.children.is_empty() {
        node = node.with_children(decoded.children.iter().map(|c| build_node(c, mesh_ids)));
    }
    node
}

fn parent_dir(path: &Path) -> PathBuf {
    if let Some(s) = path.to_str()
        && let Some(rest) = s.strip_prefix(crate::fs::USER_PREFIX)
    {
        return match rest.rfind('/') {
            Some(pos) => PathBuf::from(format!("{}{}", crate::fs::USER_PREFIX, &rest[..pos])),
            None => PathBuf::from(crate::fs::USER_PREFIX),
        };
    }
    path.parent().map(Path::to_path_buf).unwrap_or_default()
}

#[cfg(all(test, feature = "scene"))]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::PackedScene;

    fn tiny_glb(width: f32) -> Vec<u8> {
        let mut bin = Vec::new();
        for f in [0.0f32, 0.0, 0.0, width, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"nodes":[{{"name":"M","mesh":0}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{}}}],"buffers":[{{"byteLength":{}}}]}}"#,
            bin.len(),
            bin.len()
        );
        let mut jp = json.into_bytes();
        while !jp.len().is_multiple_of(4) {
            jp.push(b' ');
        }
        let mut bp = bin;
        while !bp.len().is_multiple_of(4) {
            bp.push(0);
        }
        let total = 12 + 8 + jp.len() + 8 + bp.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(jp.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&jp);
        glb.extend_from_slice(&(bp.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&bp);
        glb
    }

    fn write_with_age(path: &Path, bytes: &[u8], seconds: u64) {
        std::fs::write(path, bytes).unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(seconds))
            .unwrap();
    }

    #[test]
    fn a_file_that_is_replaced_while_it_is_read_is_read_again() {
        let dir = std::env::temp_dir().join(format!("rge_gltf_race_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tri.glb");
        write_with_age(&path, &tiny_glb(1.0), 60);

        let width = |model: &Gltf| {
            let vertices = &model.data.scene.meshes[0].surfaces[0].surface.vertices;
            vertices.iter().map(|v| v.x).fold(0.0, f32::max)
        };
        let normalized = crate::fs::normalize(&path);
        let mut tree = SceneTree::new();
        // The new file keeps an old time, as copies often do.
        let first = tree.load_gltf_cached_with(&path, &normalized, |path| {
            let model = Gltf::load(path);
            write_with_age(path, &tiny_glb(5.0), 30);
            model
        });
        assert_eq!(width(&first.unwrap()), 1.0);
        let second = tree.load_gltf_cached(&path, &normalized).unwrap();
        assert_eq!(width(&second), 5.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_unused_resources_3d_drops_kept_gltf_files() {
        let dir = std::env::temp_dir().join(format!("rge_gltf_drop_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tri.glb");
        std::fs::write(&path, tiny_glb(1.0)).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(60))
            .unwrap();

        let scene = PackedScene::parse(r#"(name: "A", instance: "tri.glb")"#, &dir).unwrap();
        let mut tree = SceneTree::new();
        let root = tree.root();
        let n1 = tree.instantiate_scene(root, &scene).unwrap();
        assert_eq!(tree.gltf_resources.files.len(), 1);
        let first_ptr = Arc::as_ptr(
            &tree
                .gltf_resources
                .files
                .values()
                .next()
                .unwrap()
                .model
                .data,
        );

        // Second instantiate reuses the exact same kept Gltf without re-decoding.
        let n2 = tree.instantiate_scene(root, &scene).unwrap();
        let second_ptr = Arc::as_ptr(
            &tree
                .gltf_resources
                .files
                .values()
                .next()
                .unwrap()
                .model
                .data,
        );
        assert_eq!(first_ptr, second_ptr);

        // Still in use -> kept across remove_unused_resources_3d.
        assert_eq!(tree.remove_unused_resources_3d(), 0);
        assert_eq!(tree.gltf_resources.files.len(), 1);

        // Once all nodes using it are freed, remove_unused_resources_3d drops the kept Gltf.
        tree.queue_free(n1);
        tree.queue_free(n2);
        assert!(tree.remove_unused_resources_3d() > 0);
        assert!(tree.gltf_resources.files.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

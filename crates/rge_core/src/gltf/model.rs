//! Parsing of glTF materials, images, samplers, meshes, and node hierarchies.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use glam::{Affine3, Quat, Vec3};

use super::decode::{
    Accessor, BufferView, DecodedPrimitive, DecodedSurface, UriKind, decode_data_uri,
    decode_primitive, linear_rgba_to_color, parse_uri, percent_decode, primitive_budget_cost,
    uri_relative_path, uri_scheme,
};
use super::json::JsonValue;
use crate::transform_3d::unit;
use crate::{
    CullMode3D, EmissionOperator, ShadingMode, StandardMaterial3D, TextureChannel, TextureFilter3D,
    Transform3D, Transparency,
};

/// Maximum allowed nesting depth in the glTF node tree.
const MAX_NODE_DEPTH: usize = 128;

/// Maximum total decoded vertices plus indices across all primitives of one model.
const MAX_MODEL_MESH_ELEMENTS: usize = 64 * 1024 * 1024;

/// Maximum total decoded RGBA image bytes across all used images of one model.
const MAX_MODEL_IMAGE_BYTES: u64 = 1024 * 1024 * 1024;

/// Extensions this loader understands when listed in `extensionsRequired`.
const SUPPORTED_EXTENSIONS: &[&str] = &[
    "KHR_materials_unlit",
    "KHR_materials_emissive_strength",
    "KHR_texture_transform",
    "KHR_mesh_quantization",
];

#[derive(Clone, Debug)]
pub(crate) struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// True if referenced as an sRGB color texture (albedo or emission).
    pub is_color: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct DecodedMaterial {
    pub material: StandardMaterial3D,
    pub albedo_image: Option<usize>,
    pub metallic_roughness_image: Option<usize>,
    pub normal_image: Option<usize>,
    pub emission_image: Option<usize>,
}

#[derive(Clone, Debug)]
pub(crate) struct DecodedMesh {
    pub surfaces: Vec<DecodedSurface>,
}

#[derive(Clone, Debug)]
pub(crate) struct DecodedNode {
    pub name: String,
    pub transform: Transform3D,
    pub mesh: Option<usize>,
    pub children: Vec<DecodedNode>,
}

/// Complete parsed model ready for cheap cloning and repeated instantiation.
#[derive(Clone, Debug)]
pub(crate) struct ParsedScene {
    pub images: Vec<Option<DecodedImage>>,
    pub materials: Vec<DecodedMaterial>,
    pub default_material_vertex_colors: bool,
    pub meshes: Vec<DecodedMesh>,
    pub root_children: Vec<DecodedNode>,
    pub dependencies: Vec<PathBuf>,
    pub used_meshes: Vec<bool>,
    pub used_materials: Vec<bool>,
    pub used_default_material: bool,
}

/// Lists external buffer and image paths referenced by `root` JSON without
/// reading or decoding any of them.
pub(crate) fn extract_dependencies(root: &JsonValue, base_dir: &Path) -> Vec<PathBuf> {
    let mut deps = Vec::new();
    let Some(doc) = root.as_object() else {
        return deps;
    };
    for key in ["buffers", "images"] {
        let Some(arr) = doc.get(key).and_then(JsonValue::as_array) else {
            continue;
        };
        for item in arr {
            let Some(uri) = item
                .as_object()
                .and_then(|o| o.get("uri"))
                .and_then(JsonValue::as_str)
            else {
                continue;
            };
            if let Ok(Some(rel)) = uri_relative_path(uri) {
                deps.push(base_dir.join(rel));
            }
        }
    }
    deps
}

/// Tracks external bytes read during loading so file changes invalidate caches.
pub(crate) struct Fingerprint {
    h1: u64,
    h2: u64,
    total_len: u64,
}

impl Fingerprint {
    pub fn new() -> Self {
        Self {
            h1: 0xcbf2_9ce4_8422_2325,
            h2: 0x1000_0000_01b3_9d3b,
            total_len: 0,
        }
    }

    pub fn update(&mut self, tag: u8, bytes: &[u8]) {
        self.total_len = self.total_len.wrapping_add(bytes.len() as u64);
        self.mix_byte(tag);
        for &b in &(bytes.len() as u64).to_le_bytes() {
            self.mix_byte(b);
        }
        for &b in bytes {
            self.mix_byte(b);
        }
    }

    fn mix_byte(&mut self, b: u8) {
        self.h1 ^= u64::from(b);
        self.h1 = self.h1.wrapping_mul(0x0000_0100_0000_01b3);
        self.h2 = self.h2.rotate_left(7) ^ u64::from(b).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        self.h2 = self.h2.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    }

    pub fn finish(&self) -> ([u64; 2], u64) {
        ([self.h1, self.h2], self.total_len)
    }
}

pub(crate) fn parse_document(
    root: &JsonValue,
    bin_chunk: Option<&[u8]>,
    base_dir: &Path,
    display_path: &Path,
    fingerprint: &mut Fingerprint,
) -> Result<ParsedScene, (PathBuf, String)> {
    let err_here = |msg: String| (display_path.to_path_buf(), msg);

    let doc = root
        .as_object()
        .ok_or_else(|| err_here("glTF root must be a JSON object".into()))?;

    check_asset(doc).map_err(err_here)?;
    check_required_extensions(doc).map_err(err_here)?;
    warn_ignored_features(doc, display_path);

    let mut dependencies = Vec::new();

    // 1. Buffers
    let buffers = load_buffers(
        doc,
        bin_chunk,
        base_dir,
        display_path,
        &mut dependencies,
        fingerprint,
    )?;
    let buffer_lens: Vec<usize> = buffers.iter().map(Vec::len).collect();

    // 2. BufferViews
    let views = parse_array_of_objects(doc, "bufferViews")
        .map_err(err_here)?
        .into_iter()
        .map(|obj| BufferView::parse(obj, &buffer_lens))
        .collect::<Result<Vec<_>, _>>()
        .map_err(err_here)?;

    // 3. Accessors
    let accessors = parse_array_of_objects(doc, "accessors")
        .map_err(err_here)?
        .into_iter()
        .map(|obj| Accessor::parse(obj, &views))
        .collect::<Result<Vec<_>, _>>()
        .map_err(err_here)?;

    // 4. Samplers
    let samplers = parse_samplers(doc).map_err(err_here)?;

    // 5. Image sources (validated now; decoded lazily only for used materials)
    let image_sources =
        parse_image_sources(doc, &views, base_dir, display_path, &mut dependencies)?;

    // 6. Textures
    let textures = parse_textures(doc, image_sources.len(), samplers.len()).map_err(err_here)?;

    // 7. Raw material entries (count needed for mesh validation)
    let raw_materials = parse_array_of_objects(doc, "materials").map_err(err_here)?;

    // 8. Meshes (with total vertices + indices budget checked before allocating)
    let (meshes, needs_default_material, default_material_vertex_colors, material_vertex_colors) =
        parse_meshes(
            doc,
            &accessors,
            &views,
            &buffers,
            raw_materials.len(),
            display_path,
        )
        .map_err(err_here)?;

    // 9. Nodes & Scenes
    let root_children = parse_nodes_and_scenes(doc, meshes.len()).map_err(err_here)?;

    // 10. Determine which meshes and materials are used in the active scene
    let mut used_meshes = vec![false; meshes.len()];
    mark_used_meshes(&root_children, &mut used_meshes);

    let mut used_materials = vec![false; raw_materials.len()];
    let mut used_default = false;
    for (mesh_i, &used) in used_meshes.iter().enumerate() {
        if !used {
            continue;
        }
        for surf in &meshes[mesh_i].surfaces {
            match surf.material_index {
                Some(m) => used_materials[m] = true,
                None => used_default = true,
            }
        }
    }
    let used_default_material = used_default && needs_default_material;

    // 11. Materials (decodes only images needed by used materials, once per source)
    let mut image_loader = ImageLoader::new(
        &image_sources,
        &views,
        &buffers,
        display_path,
        fingerprint,
        MAX_MODEL_IMAGE_BYTES,
    );
    let materials = parse_materials(
        &raw_materials,
        &used_materials,
        &material_vertex_colors,
        &textures,
        &samplers,
        &mut image_loader,
        display_path,
    )
    .map_err(err_here)?;
    let images = image_loader.into_images();

    Ok(ParsedScene {
        images,
        materials,
        default_material_vertex_colors,
        meshes,
        root_children,
        dependencies,
        used_meshes,
        used_materials,
        used_default_material,
    })
}

fn mark_used_meshes(nodes: &[DecodedNode], used: &mut [bool]) {
    for node in nodes {
        if let Some(m) = node.mesh {
            used[m] = true;
        }
        mark_used_meshes(&node.children, used);
    }
}

fn check_asset(doc: &BTreeMap<String, JsonValue>) -> Result<(), String> {
    let asset = doc
        .get("asset")
        .and_then(JsonValue::as_object)
        .ok_or("glTF is missing 'asset' object")?;
    let version = asset
        .get("version")
        .and_then(JsonValue::as_str)
        .ok_or("glTF 'asset' is missing 'version' string")?;
    let (major, _minor) = parse_version(version)?;
    if major != 2 {
        return Err(format!(
            "unsupported glTF version '{version}', expected 2.x"
        ));
    }
    if let Some(min_v) = asset.get("minVersion") {
        let min_str = min_v
            .as_str()
            .ok_or("glTF 'asset.minVersion' must be a string")?;
        let (min_major, min_minor) = parse_version(min_str)?;
        if (min_major, min_minor) > (2, 0) {
            return Err(format!(
                "glTF requires minimum version '{min_str}', this loader supports 2.0"
            ));
        }
    }
    Ok(())
}

fn parse_version(s: &str) -> Result<(u32, u32), String> {
    let (maj, min) = s
        .split_once('.')
        .ok_or_else(|| format!("invalid glTF version '{s}'"))?;
    let major: u32 = maj
        .parse()
        .map_err(|_| format!("invalid glTF version '{s}'"))?;
    let minor: u32 = min
        .parse()
        .map_err(|_| format!("invalid glTF version '{s}'"))?;
    Ok((major, minor))
}

fn check_required_extensions(doc: &BTreeMap<String, JsonValue>) -> Result<(), String> {
    let Some(req) = doc.get("extensionsRequired") else {
        return Ok(());
    };
    let arr = req
        .as_array()
        .ok_or("'extensionsRequired' must be an array")?;
    for item in arr {
        let ext = item
            .as_str()
            .ok_or("entries in 'extensionsRequired' must be strings")?;
        if !SUPPORTED_EXTENSIONS.contains(&ext) {
            return Err(format!("unsupported required glTF extension '{ext}'"));
        }
    }
    Ok(())
}

fn warn_ignored_features(doc: &BTreeMap<String, JsonValue>, display_path: &Path) {
    let has_non_empty = |key: &str| {
        doc.get(key)
            .and_then(JsonValue::as_array)
            .is_some_and(|a| !a.is_empty())
    };
    let nodes = doc
        .get("nodes")
        .and_then(JsonValue::as_array)
        .unwrap_or(&[]);

    let has_skins = has_non_empty("skins")
        || nodes
            .iter()
            .any(|n| n.as_object().is_some_and(|o| o.contains_key("skin")));
    let has_animations = has_non_empty("animations");
    let has_cameras = has_non_empty("cameras")
        || nodes
            .iter()
            .any(|n| n.as_object().is_some_and(|o| o.contains_key("camera")));
    let has_lights = doc
        .get("extensions")
        .and_then(JsonValue::as_object)
        .and_then(|e| e.get("KHR_lights_punctual"))
        .and_then(JsonValue::as_object)
        .and_then(|l| l.get("lights"))
        .and_then(JsonValue::as_array)
        .is_some_and(|a| !a.is_empty())
        || nodes.iter().any(|n| {
            n.as_object()
                .and_then(|o| o.get("extensions"))
                .and_then(JsonValue::as_object)
                .is_some_and(|e| e.contains_key("KHR_lights_punctual"))
        });

    let mut ignored = Vec::new();
    if has_skins {
        ignored.push("skins");
    }
    if has_animations {
        ignored.push("animations");
    }
    if has_cameras {
        ignored.push("cameras");
    }
    if has_lights {
        ignored.push("lights");
    }
    if !ignored.is_empty() {
        log::warn!(
            "glTF '{}': ignored unsupported features: {}",
            display_path.display(),
            ignored.join(", ")
        );
    }
}

fn parse_array_of_objects<'a>(
    doc: &'a BTreeMap<String, JsonValue>,
    key: &str,
) -> Result<Vec<&'a BTreeMap<String, JsonValue>>, String> {
    let Some(val) = doc.get(key) else {
        return Ok(Vec::new());
    };
    let arr = val
        .as_array()
        .ok_or_else(|| format!("'{key}' must be an array"))?;
    arr.iter()
        .enumerate()
        .map(|(i, item)| {
            item.as_object()
                .ok_or_else(|| format!("'{key}[{i}]' must be an object"))
        })
        .collect()
}

fn load_buffers(
    doc: &BTreeMap<String, JsonValue>,
    bin_chunk: Option<&[u8]>,
    base_dir: &Path,
    display_path: &Path,
    dependencies: &mut Vec<PathBuf>,
    fingerprint: &mut Fingerprint,
) -> Result<Vec<Vec<u8>>, (PathBuf, String)> {
    let err_here = |msg: String| (display_path.to_path_buf(), msg);
    let raw_buffers = parse_array_of_objects(doc, "buffers").map_err(err_here)?;
    let mut out = Vec::with_capacity(raw_buffers.len());

    for (idx, obj) in raw_buffers.into_iter().enumerate() {
        let byte_length = obj
            .get("byteLength")
            .and_then(JsonValue::as_usize)
            .ok_or_else(|| err_here(format!("buffer {idx} is missing integer 'byteLength'")))?;
        let data = match obj.get("uri") {
            Some(uri_val) => {
                let uri = uri_val
                    .as_str()
                    .ok_or_else(|| err_here(format!("buffer {idx} 'uri' must be a string")))?;
                match parse_uri(uri).map_err(err_here)? {
                    UriKind::Data(bytes) => bytes,
                    UriKind::Path(rel) => {
                        let path = base_dir.join(rel);
                        dependencies.push(path.clone());
                        let bytes = crate::fs::read(&path)
                            .map_err(|e| (path.clone(), format!("could not read buffer: {e}")))?
                            .into_owned();
                        fingerprint.update(b'B', &bytes);
                        bytes
                    }
                }
            }
            None => {
                if idx != 0 {
                    return Err(err_here(format!(
                        "buffer {idx} has no 'uri' (only buffer 0 may use the GLB BIN chunk)"
                    )));
                }
                let bin = bin_chunk
                    .ok_or_else(|| err_here("buffer 0 has no 'uri' and no GLB BIN chunk".into()))?;
                bin.to_vec()
            }
        };
        if data.len() < byte_length {
            return Err(err_here(format!(
                "buffer {idx} has {} bytes, fewer than declared byteLength {byte_length}",
                data.len()
            )));
        }
        // Truncate any GLB 4-byte alignment padding past `byteLength`.
        let mut data = data;
        data.truncate(byte_length);
        out.push(data);
    }
    Ok(out)
}

fn parse_samplers(doc: &BTreeMap<String, JsonValue>) -> Result<Vec<TextureFilter3D>, String> {
    let raw = parse_array_of_objects(doc, "samplers")?;
    let mut out = Vec::with_capacity(raw.len());
    for obj in raw {
        let mag = match obj.get("magFilter") {
            Some(v) => Some(v.as_u32().ok_or("invalid sampler 'magFilter'")?),
            None => None,
        };
        let min = match obj.get("minFilter") {
            Some(v) => Some(v.as_u32().ok_or("invalid sampler 'minFilter'")?),
            None => None,
        };
        out.push(sampler_filter(mag, min));
    }
    Ok(out)
}

fn sampler_filter(mag: Option<u32>, min: Option<u32>) -> TextureFilter3D {
    let mipmaps = !matches!(min, Some(9728 | 9729));
    let nearest = match mag {
        Some(9728) => true,
        Some(9729) => false,
        _ => matches!(min, Some(9728 | 9984 | 9986)),
    };
    match (nearest, mipmaps) {
        (true, false) => TextureFilter3D::Nearest,
        (false, false) => TextureFilter3D::Linear,
        (true, true) => TextureFilter3D::NearestWithMipmaps,
        (false, true) => TextureFilter3D::LinearWithMipmaps,
    }
}

enum ImageSource {
    Data(String),
    File { path: PathBuf, normalized: PathBuf },
    BufferView(usize),
    Invalid(String),
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ImageDedupKey {
    File(PathBuf),
    BufferView {
        buffer: usize,
        byte_offset: usize,
        byte_length: usize,
    },
}

fn parse_image_sources(
    doc: &BTreeMap<String, JsonValue>,
    views: &[BufferView],
    base_dir: &Path,
    display_path: &Path,
    dependencies: &mut Vec<PathBuf>,
) -> Result<Vec<ImageSource>, (PathBuf, String)> {
    let err_here = |msg: String| (display_path.to_path_buf(), msg);
    let raw_images = parse_array_of_objects(doc, "images").map_err(err_here)?;
    let mut out = Vec::with_capacity(raw_images.len());

    for (idx, obj) in raw_images.into_iter().enumerate() {
        if let Some(uri_val) = obj.get("uri") {
            let uri = uri_val
                .as_str()
                .ok_or_else(|| err_here(format!("image {idx} 'uri' must be a string")))?;
            if uri
                .get(..5)
                .is_some_and(|p| p.eq_ignore_ascii_case("data:"))
            {
                out.push(ImageSource::Data(uri.to_owned()));
            } else if let Some(scheme) = uri_scheme(uri) {
                return Err(err_here(format!(
                    "unsupported URI scheme '{scheme}' in '{uri}'"
                )));
            } else {
                match percent_decode(uri) {
                    Ok(rel) => {
                        let path = base_dir.join(rel);
                        dependencies.push(path.clone());
                        let normalized = crate::fs::normalize(&path);
                        out.push(ImageSource::File { path, normalized });
                    }
                    Err(e) => out.push(ImageSource::Invalid(e)),
                }
            }
        } else if let Some(bv_val) = obj.get("bufferView") {
            let bv_idx = bv_val
                .as_usize()
                .ok_or_else(|| err_here(format!("image {idx} has invalid 'bufferView'")))?;
            if bv_idx >= views.len() {
                return Err(err_here(format!(
                    "image {idx} references unknown bufferView {bv_idx}"
                )));
            }
            out.push(ImageSource::BufferView(bv_idx));
        } else {
            out.push(ImageSource::Missing);
        }
    }
    Ok(out)
}

/// Decodes images on demand for used materials, once per file or bufferView,
/// within a total RGBA byte budget.
struct ImageLoader<'a> {
    sources: &'a [ImageSource],
    views: &'a [BufferView],
    buffers: &'a [Vec<u8>],
    display_path: &'a Path,
    fingerprint: &'a mut Fingerprint,
    remaining_bytes: u64,
    images: Vec<Option<DecodedImage>>,
    /// Per `images` entry: `None` if not yet attempted, `Some(canon_idx)` once resolved.
    resolved: Vec<Option<Option<usize>>>,
    dedup: HashMap<ImageDedupKey, Option<usize>>,
}

impl<'a> ImageLoader<'a> {
    fn new(
        sources: &'a [ImageSource],
        views: &'a [BufferView],
        buffers: &'a [Vec<u8>],
        display_path: &'a Path,
        fingerprint: &'a mut Fingerprint,
        budget_bytes: u64,
    ) -> Self {
        let len = sources.len();
        Self {
            sources,
            views,
            buffers,
            display_path,
            fingerprint,
            remaining_bytes: budget_bytes,
            images: vec![None; len],
            resolved: vec![None; len],
            dedup: HashMap::new(),
        }
    }

    fn get_or_decode(&mut self, idx: usize) -> Option<usize> {
        if let Some(cached) = self.resolved[idx] {
            return cached;
        }
        let result = match &self.sources[idx] {
            ImageSource::Invalid(e) => {
                log::warn!(
                    "glTF '{}': skipping image {idx}: {e}",
                    self.display_path.display()
                );
                None
            }
            ImageSource::Missing => {
                log::warn!(
                    "glTF '{}': skipping image {idx} with neither 'uri' nor 'bufferView'",
                    self.display_path.display()
                );
                None
            }
            ImageSource::Data(uri) => match decode_data_uri(&uri[5..]) {
                Ok(bytes) => {
                    decode_image_or_warn(&bytes, self.display_path, idx, &mut self.remaining_bytes)
                        .map(|img| {
                            self.images[idx] = Some(img);
                            idx
                        })
                }
                Err(e) => {
                    log::warn!(
                        "glTF '{}': skipping image {idx}: {e}",
                        self.display_path.display()
                    );
                    None
                }
            },
            ImageSource::File { path, normalized } => {
                let key = ImageDedupKey::File(normalized.clone());
                if let Some(&existing) = self.dedup.get(&key) {
                    existing
                } else {
                    let res = match crate::fs::read(path) {
                        Ok(bytes) => {
                            self.fingerprint.update(b'I', &bytes);
                            decode_image_or_warn(&bytes, path, idx, &mut self.remaining_bytes).map(
                                |img| {
                                    self.images[idx] = Some(img);
                                    idx
                                },
                            )
                        }
                        Err(e) => {
                            log::warn!(
                                "glTF '{}': could not read image '{}': {e}",
                                self.display_path.display(),
                                path.display()
                            );
                            None
                        }
                    };
                    self.dedup.insert(key, res);
                    res
                }
            }
            ImageSource::BufferView(bv_idx) => {
                let bv = &self.views[*bv_idx];
                let key = ImageDedupKey::BufferView {
                    buffer: bv.buffer,
                    byte_offset: bv.byte_offset,
                    byte_length: bv.byte_length,
                };
                if let Some(&existing) = self.dedup.get(&key) {
                    existing
                } else {
                    let bytes = bv.slice(self.buffers);
                    let res = decode_image_or_warn(
                        bytes,
                        self.display_path,
                        idx,
                        &mut self.remaining_bytes,
                    )
                    .map(|img| {
                        self.images[idx] = Some(img);
                        idx
                    });
                    self.dedup.insert(key, res);
                    res
                }
            }
        };
        self.resolved[idx] = Some(result);
        result
    }

    fn mark_color(&mut self, canon_idx: usize) {
        if let Some(decoded) = &mut self.images[canon_idx] {
            decoded.is_color = true;
        }
    }

    fn into_images(self) -> Vec<Option<DecodedImage>> {
        self.images
    }
}

fn decode_image_or_warn(
    bytes: &[u8],
    path: &Path,
    idx: usize,
    remaining_bytes: &mut u64,
) -> Option<DecodedImage> {
    match decode_image(bytes, remaining_bytes) {
        Ok(img) => Some(img),
        Err(e) => {
            log::warn!(
                "glTF '{}': could not decode image {idx}: {e}",
                path.display()
            );
            None
        }
    }
}

fn decode_image(bytes: &[u8], remaining_bytes: &mut u64) -> Result<DecodedImage, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    reader.limits(image::Limits::default());
    let decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (width, height) = image::ImageDecoder::dimensions(&decoder);
    if width == 0 || height == 0 {
        return Err("image has zero dimensions".into());
    }
    let rgba_bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "image RGBA size overflow".to_string())?;
    if rgba_bytes > *remaining_bytes {
        return Err(format!(
            "image ({width}x{height}, {rgba_bytes} bytes RGBA) exceeds remaining model image budget"
        ));
    }
    // `ImageReader::decode` checks this too, `from_decoder` does not. A picture
    // with 16 bits per channel needs twice as much as its RGBA.
    image::Limits::default()
        .reserve(image::ImageDecoder::total_bytes(&decoder))
        .map_err(|e| e.to_string())?;
    let rgba = image::DynamicImage::from_decoder(decoder)
        .map_err(|e| e.to_string())?
        .to_rgba8();
    *remaining_bytes -= rgba_bytes;
    Ok(DecodedImage {
        width,
        height,
        rgba: rgba.into_raw(),
        is_color: false,
    })
}

#[derive(Clone, Copy, Debug)]
struct TextureDef {
    source: Option<usize>,
    sampler: Option<usize>,
}

fn parse_textures(
    doc: &BTreeMap<String, JsonValue>,
    image_count: usize,
    sampler_count: usize,
) -> Result<Vec<TextureDef>, String> {
    let raw = parse_array_of_objects(doc, "textures")?;
    let mut out = Vec::with_capacity(raw.len());
    for (i, obj) in raw.into_iter().enumerate() {
        let source = match obj.get("source") {
            Some(v) => {
                let idx = v.as_usize().ok_or("invalid texture 'source'")?;
                if idx >= image_count {
                    return Err(format!("texture {i} references unknown image {idx}"));
                }
                Some(idx)
            }
            None => None,
        };
        let sampler = match obj.get("sampler") {
            Some(v) => {
                let idx = v.as_usize().ok_or("invalid texture 'sampler'")?;
                if idx >= sampler_count {
                    return Err(format!("texture {i} references unknown sampler {idx}"));
                }
                Some(idx)
            }
            None => None,
        };
        out.push(TextureDef { source, sampler });
    }
    Ok(out)
}

struct TextureTransform {
    offset: [f32; 2],
    scale: [f32; 2],
}

struct TextureRef {
    image: Option<usize>,
    filter: Option<TextureFilter3D>,
    transform: Option<TextureTransform>,
}

fn parse_texture_ref(
    info: &BTreeMap<String, JsonValue>,
    textures: &[TextureDef],
    samplers: &[TextureFilter3D],
    image_loader: &mut ImageLoader<'_>,
    decode_image: bool,
    display_path: &Path,
    slot_name: &str,
) -> Result<TextureRef, String> {
    let index = info
        .get("index")
        .and_then(JsonValue::as_usize)
        .ok_or_else(|| format!("{slot_name} is missing integer 'index'"))?;
    let tex = textures
        .get(index)
        .ok_or_else(|| format!("{slot_name} references unknown texture {index}"))?;

    let mut tex_coord = match info.get("texCoord") {
        Some(v) => v
            .as_u32()
            .ok_or_else(|| format!("{slot_name} has invalid 'texCoord'"))?,
        None => 0,
    };

    let mut rotation = 0.0f32;
    let transform = match info
        .get("extensions")
        .and_then(JsonValue::as_object)
        .and_then(|e| e.get("KHR_texture_transform"))
    {
        Some(val) => {
            let ext = val
                .as_object()
                .ok_or("KHR_texture_transform must be an object")?;
            let offset = match ext.get("offset") {
                Some(v) => parse_f32_array::<2>(v, "KHR_texture_transform.offset")?,
                None => [0.0, 0.0],
            };
            let scale = match ext.get("scale") {
                Some(v) => parse_f32_array::<2>(v, "KHR_texture_transform.scale")?,
                None => [1.0, 1.0],
            };
            rotation = match ext.get("rotation") {
                Some(v) => v.as_f32().ok_or("invalid KHR_texture_transform.rotation")?,
                None => 0.0,
            };
            let tc_override = match ext.get("texCoord") {
                Some(v) => Some(v.as_u32().ok_or("invalid KHR_texture_transform.texCoord")?),
                None => None,
            };
            if let Some(tc) = tc_override {
                tex_coord = tc;
            }
            Some(TextureTransform { offset, scale })
        }
        None => None,
    };

    if !decode_image {
        return Ok(TextureRef {
            image: None,
            filter: None,
            transform: None,
        });
    }

    if tex_coord != 0 {
        log::warn!(
            "glTF '{}': skipping {slot_name} using texCoord {tex_coord} (only TEXCOORD_0 is supported)",
            display_path.display()
        );
        return Ok(TextureRef {
            image: None,
            filter: None,
            transform: None,
        });
    }

    if rotation != 0.0 {
        log::warn!(
            "glTF '{}': KHR_texture_transform rotation ({rotation}) on {slot_name} is not supported",
            display_path.display()
        );
    }

    let filter = tex.sampler.map(|s| samplers[s]);
    let image = match tex.source {
        Some(img_idx) => image_loader.get_or_decode(img_idx),
        None => {
            log::warn!(
                "glTF '{}': skipping {slot_name} because texture {index} has no image source",
                display_path.display()
            );
            None
        }
    };
    Ok(TextureRef {
        image,
        filter,
        transform,
    })
}

fn parse_materials(
    raw: &[&BTreeMap<String, JsonValue>],
    used_materials: &[bool],
    material_vertex_colors: &[bool],
    textures: &[TextureDef],
    samplers: &[TextureFilter3D],
    image_loader: &mut ImageLoader<'_>,
    display_path: &Path,
) -> Result<Vec<DecodedMaterial>, String> {
    let mut out = Vec::with_capacity(raw.len());

    for (mat_i, obj) in raw.iter().enumerate() {
        let is_used = used_materials[mat_i];
        let mut mat = StandardMaterial3D {
            metallic: 1.0,
            roughness: 1.0,
            vertex_color_use_as_albedo: material_vertex_colors[mat_i],
            ..StandardMaterial3D::default()
        };
        let mut albedo_image = None;
        let mut metallic_roughness_image = None;
        let mut normal_image = None;
        let mut emission_image = None;
        let mut chosen_filter: Option<TextureFilter3D> = None;
        let mut chosen_transform: Option<([f32; 2], [f32; 2])> = None;
        let mut warned_transform_diff = false;

        let mut apply_transform = |tr: Option<&TextureTransform>, mat: &mut StandardMaterial3D| {
            let current = match tr {
                Some(t) => (t.offset, t.scale),
                None => ([0.0, 0.0], [1.0, 1.0]),
            };
            match chosen_transform {
                None => {
                    chosen_transform = Some(current);
                    mat.uv1_offset = Vec3::new(current.0[0], current.0[1], 0.0);
                    mat.uv1_scale = Vec3::new(current.1[0], current.1[1], 1.0);
                }
                Some(first) if first != current && !warned_transform_diff => {
                    warned_transform_diff = true;
                    log::warn!(
                        "glTF '{}': material {mat_i} has textures with different KHR_texture_transform; using the first texture's transform for all",
                        display_path.display()
                    );
                }
                _ => {}
            }
        };

        if let Some(pbr_val) = obj.get("pbrMetallicRoughness") {
            let pbr = pbr_val
                .as_object()
                .ok_or("'pbrMetallicRoughness' must be an object")?;
            if let Some(v) = pbr.get("baseColorFactor") {
                let c = parse_f32_array::<4>(v, "baseColorFactor")?;
                mat.albedo_color = linear_rgba_to_color(c[0], c[1], c[2], c[3]);
            }
            if let Some(v) = pbr.get("metallicFactor") {
                mat.metallic = v.as_f32().ok_or("invalid 'metallicFactor'")?;
            }
            if let Some(v) = pbr.get("roughnessFactor") {
                mat.roughness = v.as_f32().ok_or("invalid 'roughnessFactor'")?;
            }
            if let Some(v) = pbr.get("baseColorTexture") {
                let info = v
                    .as_object()
                    .ok_or("'baseColorTexture' must be an object")?;
                let tref = parse_texture_ref(
                    info,
                    textures,
                    samplers,
                    image_loader,
                    is_used,
                    display_path,
                    "baseColorTexture",
                )?;
                if let Some(img) = tref.image {
                    albedo_image = Some(img);
                    image_loader.mark_color(img);
                    if chosen_filter.is_none() {
                        chosen_filter = tref.filter;
                    }
                    apply_transform(tref.transform.as_ref(), &mut mat);
                }
            }
            if let Some(v) = pbr.get("metallicRoughnessTexture") {
                let info = v
                    .as_object()
                    .ok_or("'metallicRoughnessTexture' must be an object")?;
                let tref = parse_texture_ref(
                    info,
                    textures,
                    samplers,
                    image_loader,
                    is_used,
                    display_path,
                    "metallicRoughnessTexture",
                )?;
                if let Some(img) = tref.image {
                    metallic_roughness_image = Some(img);
                    mat.roughness_texture_channel = TextureChannel::Green;
                    mat.metallic_texture_channel = TextureChannel::Blue;
                    if chosen_filter.is_none() {
                        chosen_filter = tref.filter;
                    }
                    apply_transform(tref.transform.as_ref(), &mut mat);
                }
            }
        }

        if let Some(v) = obj.get("normalTexture") {
            let info = v.as_object().ok_or("'normalTexture' must be an object")?;
            let scale = match info.get("scale") {
                Some(s) => s.as_f32().ok_or("invalid normalTexture 'scale'")?,
                None => 1.0,
            };
            let tref = parse_texture_ref(
                info,
                textures,
                samplers,
                image_loader,
                is_used,
                display_path,
                "normalTexture",
            )?;
            if let Some(img) = tref.image {
                normal_image = Some(img);
                mat.normal_enabled = true;
                mat.normal_scale = scale;
                if chosen_filter.is_none() {
                    chosen_filter = tref.filter;
                }
                apply_transform(tref.transform.as_ref(), &mut mat);
            }
        }

        let emissive_factor = match obj.get("emissiveFactor") {
            Some(v) => parse_f32_array::<3>(v, "emissiveFactor")?,
            None => [0.0, 0.0, 0.0],
        };
        let factor_not_black =
            emissive_factor[0] > 0.0 || emissive_factor[1] > 0.0 || emissive_factor[2] > 0.0;
        let emissive_ref = match obj.get("emissiveTexture") {
            Some(v) => {
                let info = v.as_object().ok_or("'emissiveTexture' must be an object")?;
                Some(parse_texture_ref(
                    info,
                    textures,
                    samplers,
                    image_loader,
                    is_used && factor_not_black,
                    display_path,
                    "emissiveTexture",
                )?)
            }
            None => None,
        };

        let extensions = obj.get("extensions").and_then(JsonValue::as_object);
        let emissive_strength =
            match extensions.and_then(|e| e.get("KHR_materials_emissive_strength")) {
                Some(v) => {
                    let ext = v
                        .as_object()
                        .ok_or("KHR_materials_emissive_strength must be an object")?;
                    match ext.get("emissiveStrength") {
                        Some(s) => {
                            let val = s.as_f32().ok_or(
                                "invalid KHR_materials_emissive_strength.emissiveStrength",
                            )?;
                            if val < 0.0 {
                                return Err("emissiveStrength must be non-negative".into());
                            }
                            val
                        }
                        None => 1.0,
                    }
                }
                None => 1.0,
            };

        // In glTF, emissive = emissiveFactor * emissiveTexture * emissiveStrength.
        // A black emissiveFactor or an unusable emissiveTexture turns emission off.
        let has_emission =
            factor_not_black && emissive_ref.as_ref().is_none_or(|t| t.image.is_some());
        if has_emission {
            mat.emission_enabled = true;
            mat.emission = linear_rgba_to_color(
                emissive_factor[0],
                emissive_factor[1],
                emissive_factor[2],
                1.0,
            );
            mat.emission_operator = EmissionOperator::Multiply;
            mat.emission_energy_multiplier = emissive_strength;
            if let Some(tref) = emissive_ref
                && let Some(img) = tref.image
            {
                emission_image = Some(img);
                image_loader.mark_color(img);
                if chosen_filter.is_none() {
                    chosen_filter = tref.filter;
                }
                apply_transform(tref.transform.as_ref(), &mut mat);
            }
        }

        if let Some(mode_val) = obj.get("alphaMode") {
            let mode = mode_val
                .as_str()
                .ok_or("material 'alphaMode' must be a string")?;
            match mode {
                "OPAQUE" => mat.transparency = Transparency::Disabled,
                "MASK" => {
                    mat.transparency = Transparency::AlphaScissor;
                    mat.alpha_scissor_threshold = match obj.get("alphaCutoff") {
                        Some(v) => v.as_f32().ok_or("invalid material 'alphaCutoff'")?,
                        None => 0.5,
                    };
                }
                "BLEND" => mat.transparency = Transparency::Alpha,
                other => return Err(format!("unknown material alphaMode '{other}'")),
            }
        }

        if let Some(ds_val) = obj.get("doubleSided") {
            let ds = ds_val
                .as_bool()
                .ok_or("material 'doubleSided' must be a boolean")?;
            mat.cull_mode = if ds {
                CullMode3D::Disabled
            } else {
                CullMode3D::Back
            };
        }

        if extensions.is_some_and(|e| e.contains_key("KHR_materials_unlit")) {
            mat.shading_mode = ShadingMode::Unshaded;
        }

        if let Some(filter) = chosen_filter {
            mat.texture_filter = filter;
        }

        out.push(DecodedMaterial {
            material: mat,
            albedo_image,
            metallic_roughness_image,
            normal_image,
            emission_image,
        });
    }

    Ok(out)
}

fn parse_meshes(
    doc: &BTreeMap<String, JsonValue>,
    accessors: &[Accessor],
    views: &[BufferView],
    buffers: &[Vec<u8>],
    material_count: usize,
    display_path: &Path,
) -> Result<(Vec<DecodedMesh>, bool, bool, Vec<bool>), String> {
    let raw = parse_array_of_objects(doc, "meshes")?;

    // Check total vertices + indices budget across all primitives before allocating.
    let mut remaining_budget = MAX_MODEL_MESH_ELEMENTS;
    for (mesh_i, obj) in raw.iter().enumerate() {
        let prims = obj
            .get("primitives")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| format!("mesh {mesh_i} is missing 'primitives' array"))?;
        for (prim_i, prim_val) in prims.iter().enumerate() {
            let prim = prim_val
                .as_object()
                .ok_or_else(|| format!("mesh {mesh_i} primitive {prim_i} must be an object"))?;
            let cost = primitive_budget_cost(prim, accessors)?;
            remaining_budget = remaining_budget.checked_sub(cost).ok_or_else(|| {
                format!(
                    "model decoded vertices and indices exceed limit of {MAX_MODEL_MESH_ELEMENTS}"
                )
            })?;
        }
    }

    let mut out = Vec::with_capacity(raw.len());
    let mut skipped_non_triangles = 0usize;
    let mut skipped_missing_position = 0usize;
    let mut needs_default_material = false;
    let mut default_material_vertex_colors = false;
    let mut material_vertex_colors = vec![false; material_count];

    for (mesh_i, obj) in raw.into_iter().enumerate() {
        let prims = obj
            .get("primitives")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| format!("mesh {mesh_i} is missing 'primitives' array"))?;
        let mut surfaces = Vec::new();
        for (prim_i, prim_val) in prims.iter().enumerate() {
            let prim = prim_val
                .as_object()
                .ok_or_else(|| format!("mesh {mesh_i} primitive {prim_i} must be an object"))?;
            match decode_primitive(prim, accessors, views, buffers, material_count)? {
                DecodedPrimitive::Surface(surf) => {
                    match surf.material_index {
                        Some(m_idx) => {
                            if surf.has_vertex_colors {
                                material_vertex_colors[m_idx] = true;
                            }
                        }
                        None => {
                            needs_default_material = true;
                            if surf.has_vertex_colors {
                                default_material_vertex_colors = true;
                            }
                        }
                    }
                    surfaces.push(surf);
                }
                DecodedPrimitive::NonTriangle => {
                    skipped_non_triangles += 1;
                }
                DecodedPrimitive::MissingPosition => {
                    skipped_missing_position += 1;
                }
                DecodedPrimitive::Empty => {}
            }
        }
        out.push(DecodedMesh { surfaces });
    }

    if skipped_non_triangles > 0 {
        log::warn!(
            "glTF '{}': skipped {skipped_non_triangles} point/line primitive(s)",
            display_path.display()
        );
    }
    if skipped_missing_position > 0 {
        log::warn!(
            "glTF '{}': skipped {skipped_missing_position} primitive(s) without POSITION",
            display_path.display()
        );
    }

    Ok((
        out,
        needs_default_material,
        default_material_vertex_colors,
        material_vertex_colors,
    ))
}

struct RawNode {
    name: String,
    transform: Transform3D,
    mesh: Option<usize>,
    children: Vec<usize>,
}

fn parse_nodes_and_scenes(
    doc: &BTreeMap<String, JsonValue>,
    mesh_count: usize,
) -> Result<Vec<DecodedNode>, String> {
    let raw_nodes = parse_array_of_objects(doc, "nodes")?;
    let node_count = raw_nodes.len();
    let mut nodes = Vec::with_capacity(node_count);

    for (i, obj) in raw_nodes.into_iter().enumerate() {
        let name = match obj.get("name") {
            Some(v) => v
                .as_str()
                .ok_or_else(|| format!("node {i} 'name' must be a string"))?
                .to_owned(),
            None => String::new(),
        };
        let mesh = match obj.get("mesh") {
            Some(v) => {
                let idx = v
                    .as_usize()
                    .ok_or_else(|| format!("node {i} has invalid 'mesh' index"))?;
                if idx >= mesh_count {
                    return Err(format!("node {i} references unknown mesh {idx}"));
                }
                Some(idx)
            }
            None => None,
        };
        let children = match obj.get("children") {
            Some(v) => {
                let arr = v
                    .as_array()
                    .ok_or_else(|| format!("node {i} 'children' must be an array"))?;
                let mut cs = Vec::with_capacity(arr.len());
                for c in arr {
                    let idx = c
                        .as_usize()
                        .ok_or_else(|| format!("node {i} has invalid child index"))?;
                    if idx >= node_count {
                        return Err(format!("node {i} references unknown child node {idx}"));
                    }
                    cs.push(idx);
                }
                cs
            }
            None => Vec::new(),
        };
        let transform = parse_node_transform(obj, i)?;
        nodes.push(RawNode {
            name,
            transform,
            mesh,
            children,
        });
    }

    // Verify single-parent invariant across all nodes.
    let mut parent_of: Vec<Option<usize>> = vec![None; node_count];
    for (p, node) in nodes.iter().enumerate() {
        for &c in &node.children {
            if parent_of[c].is_some() {
                return Err(format!("node {c} has more than one parent"));
            }
            parent_of[c] = Some(p);
        }
    }

    // Iterative cycle detection and depth check across the entire node graph.
    validate_node_graph(&nodes)?;

    // Determine root nodes of the selected scene.
    let raw_scenes = parse_array_of_objects(doc, "scenes")?;
    let root_indices: Vec<usize> = if let Some(scene_val) = doc.get("scene") {
        let scene_idx = scene_val.as_usize().ok_or("invalid 'scene' index")?;
        let scene_obj = raw_scenes
            .get(scene_idx)
            .ok_or_else(|| format!("default scene {scene_idx} does not exist"))?;
        parse_scene_roots(scene_obj, node_count)?
    } else if !raw_scenes.is_empty() {
        parse_scene_roots(raw_scenes[0], node_count)?
    } else {
        (0..node_count)
            .filter(|&i| parent_of[i].is_none())
            .collect()
    };

    // Ensure no scene root appears twice or already has a parent node.
    let mut seen_roots = HashSet::with_capacity(root_indices.len());
    for &r in &root_indices {
        if !seen_roots.insert(r) || parent_of[r].is_some() {
            return Err(format!("node {r} has more than one parent"));
        }
    }

    Ok(build_sibling_nodes(&nodes, &root_indices))
}

fn parse_scene_roots(
    scene_obj: &BTreeMap<String, JsonValue>,
    node_count: usize,
) -> Result<Vec<usize>, String> {
    let Some(val) = scene_obj.get("nodes") else {
        return Ok(Vec::new());
    };
    let arr = val.as_array().ok_or("scene 'nodes' must be an array")?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let idx = item.as_usize().ok_or("invalid node index in scene")?;
        if idx >= node_count {
            return Err(format!("scene references unknown node {idx}"));
        }
        out.push(idx);
    }
    Ok(out)
}

fn parse_node_transform(
    obj: &BTreeMap<String, JsonValue>,
    node_idx: usize,
) -> Result<Transform3D, String> {
    let has_matrix = obj.contains_key("matrix");
    let has_trs = obj.contains_key("translation")
        || obj.contains_key("rotation")
        || obj.contains_key("scale");
    if has_matrix && has_trs {
        return Err(format!(
            "node {node_idx} defines both 'matrix' and TRS properties"
        ));
    }
    if let Some(v) = obj.get("matrix") {
        let m = parse_f32_array::<16>(v, "matrix")?;
        let affine = Affine3::from_cols(
            Vec3::new(m[0], m[1], m[2]),
            Vec3::new(m[4], m[5], m[6]),
            Vec3::new(m[8], m[9], m[10]),
            Vec3::new(m[12], m[13], m[14]),
        );
        return Ok(Transform3D::from_affine(&affine));
    }
    let position = match obj.get("translation") {
        Some(v) => Vec3::from_array(parse_f32_array::<3>(v, "translation")?),
        None => Vec3::ZERO,
    };
    let rotation = match obj.get("rotation") {
        Some(v) => {
            let r = parse_f32_array::<4>(v, "rotation")?;
            unit(Quat::from_xyzw(r[0], r[1], r[2], r[3]))
        }
        None => Quat::IDENTITY,
    };
    let scale = match obj.get("scale") {
        Some(v) => Vec3::from_array(parse_f32_array::<3>(v, "scale")?),
        None => Vec3::ONE,
    };
    Ok(Transform3D {
        position,
        rotation,
        scale,
    })
}

/// Checks the entire node graph iteratively for cycles and excessive depth.
fn validate_node_graph(nodes: &[RawNode]) -> Result<(), String> {
    // 0 = unvisited, 1 = on current DFS stack, 2 = finished (height computed)
    let mut state = vec![0u8; nodes.len()];
    let mut height = vec![0usize; nodes.len()];

    for start in 0..nodes.len() {
        if state[start] != 0 {
            continue;
        }
        // Stack entries: (node_index, next_child_pos)
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        state[start] = 1;

        while let Some((node, child_pos)) = stack.last_mut() {
            let node_idx = *node;
            if *child_pos < nodes[node_idx].children.len() {
                let child = nodes[node_idx].children[*child_pos];
                *child_pos += 1;
                match state[child] {
                    1 => return Err(format!("cycle detected in node hierarchy at node {child}")),
                    0 => {
                        if stack.len() >= MAX_NODE_DEPTH {
                            return Err(format!(
                                "node hierarchy exceeds maximum depth of {MAX_NODE_DEPTH}"
                            ));
                        }
                        state[child] = 1;
                        stack.push((child, 0));
                    }
                    _ => {
                        let candidate = height[child] + 1;
                        if candidate > height[node_idx] {
                            height[node_idx] = candidate;
                        }
                        if stack.len() + height[child] > MAX_NODE_DEPTH {
                            return Err(format!(
                                "node hierarchy exceeds maximum depth of {MAX_NODE_DEPTH}"
                            ));
                        }
                    }
                }
            } else {
                let finished_height = height[node_idx];
                state[node_idx] = 2;
                stack.pop();
                if let Some(&(parent, _)) = stack.last()
                    && finished_height + 1 > height[parent]
                {
                    height[parent] = finished_height + 1;
                }
            }
        }
    }
    Ok(())
}

fn build_sibling_nodes(nodes: &[RawNode], indices: &[usize]) -> Vec<DecodedNode> {
    let mut taken = HashSet::with_capacity(indices.len());
    let mut next_suffix = HashMap::new();
    let mut out = Vec::with_capacity(indices.len());
    for &idx in indices {
        let raw = &nodes[idx];
        let base = sanitize_node_name(&raw.name, "Node");
        let name = make_unique_name(base, &mut taken, &mut next_suffix);
        let children = build_sibling_nodes(nodes, &raw.children);
        out.push(DecodedNode {
            name,
            transform: raw.transform,
            mesh: raw.mesh,
            children,
        });
    }
    out
}

/// Sanitizes a node name so it works in node paths (`get_node` and track paths).
pub(crate) fn sanitize_node_name(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c == '/' || c == ':' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    match cleaned.as_str() {
        "" => fallback.to_owned(),
        "." => "_".to_owned(),
        ".." => "__".to_owned(),
        _ => cleaned,
    }
}

/// Makes `base` unique among siblings using RGE's `name`, `name2`, `name3` scheme.
fn make_unique_name(
    base: String,
    taken: &mut HashSet<String>,
    next_suffix: &mut HashMap<String, u32>,
) -> String {
    if taken.insert(base.clone()) {
        return base;
    }
    let start = *next_suffix.get(&base).unwrap_or(&2);
    for n in start.. {
        let candidate = format!("{base}{n}");
        if taken.insert(candidate.clone()) {
            next_suffix.insert(base, n + 1);
            return candidate;
        }
    }
    unreachable!()
}

fn parse_f32_array<const N: usize>(val: &JsonValue, name: &str) -> Result<[f32; N], String> {
    let arr = val
        .as_array()
        .ok_or_else(|| format!("'{name}' must be an array of {N} numbers"))?;
    if arr.len() != N {
        return Err(format!("'{name}' must have {N} numbers, got {}", arr.len()));
    }
    let mut out = [0.0f32; N];
    for (i, item) in arr.iter().enumerate() {
        out[i] = item
            .as_f32()
            .ok_or_else(|| format!("'{name}[{i}]' must be a finite number"))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    #[test]
    fn decode_image_enforces_cumulative_rgba_budget() {
        let img = image::GrayImage::from_pixel(20, 20, image::Luma([128]));
        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();

        // 20x20 RGBA = 1600 bytes (even though the source PNG is 1-channel grayscale).
        let mut budget = 2000u64;
        let first = decode_image(&png, &mut budget).unwrap();
        assert_eq!((first.width, first.height), (20, 20));
        assert_eq!(budget, 400);

        let err = decode_image(&png, &mut budget).unwrap_err();
        assert!(err.contains("budget"), "{err}");
        assert_eq!(budget, 400);
    }

    /// A PNG with 16 bits per channel and no pixels.
    fn png_header_rgba16(width: u32, height: u32) -> Vec<u8> {
        let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let mut header = [width.to_be_bytes(), height.to_be_bytes()].concat();
        header.extend_from_slice(&[16, 6, 0, 0, 0]);
        for (tag, data) in [(b"IHDR", header), (b"IDAT", vec![]), (b"IEND", vec![])] {
            let chunk = [tag.as_slice(), &data].concat();
            let crc = !chunk.iter().fold(u32::MAX, |crc, &b| {
                (0..8).fold(crc ^ u32::from(b), |c, _| {
                    (c >> 1) ^ (0xedb8_8320 * (c & 1))
                })
            });
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(&chunk);
            out.extend_from_slice(&crc.to_be_bytes());
        }
        out
    }

    #[test]
    fn pictures_that_need_too_much_memory_to_decode_are_refused() {
        // 269 MiB of RGBA are within the budget, but decoding needs 538 MiB.
        let mut left = 1 << 30;
        let e = decode_image(&png_header_rgba16(8400, 8400), &mut left).unwrap_err();
        assert!(e.to_lowercase().contains("limit"), "{e}");
        assert_eq!(left, 1 << 30);
        // A small one gets as far as its missing pixels.
        let e = decode_image(&png_header_rgba16(8, 8), &mut left).unwrap_err();
        assert!(!e.to_lowercase().contains("limit"), "{e}");
    }
}

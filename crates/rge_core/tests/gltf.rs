//! Tests for loading 3D models from glTF 2.0 (`.glb` and `.gltf`).
#![cfg(feature = "gltf")]

use std::io::Cursor;
use std::path::{Path, PathBuf};

use rge_core::prelude::*;
use rge_core::{EmissionOperator, Gltf, TextureChannel};

/// Packs JSON text and an optional BIN chunk (plus any extra custom chunks) into a GLB v2 buffer.
fn make_glb(json: &str, bin: Option<&[u8]>, extra_chunks: &[([u8; 4], &[u8])]) -> Vec<u8> {
    fn pad4(bytes: &[u8], pad: u8) -> Vec<u8> {
        let mut out = bytes.to_vec();
        while !out.len().is_multiple_of(4) {
            out.push(pad);
        }
        out
    }

    let json_padded = pad4(json.as_bytes(), b' ');
    let mut chunks: Vec<([u8; 4], Vec<u8>)> = vec![(*b"JSON", json_padded)];
    if let Some(b) = bin {
        chunks.push((*b"BIN\0", pad4(b, 0)));
    }
    for &(tag, data) in extra_chunks {
        chunks.push((tag, pad4(data, 0)));
    }

    let total: usize = 12 + chunks.iter().map(|(_, d)| 8 + d.len()).sum::<usize>();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    for (tag, data) in chunks {
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&tag);
        out.extend_from_slice(&data);
    }
    out
}

fn push_f32s(buf: &mut Vec<u8>, vals: &[f32]) -> (usize, usize) {
    let offset = buf.len();
    for &v in vals {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    (offset, buf.len() - offset)
}

fn encode_png(width: u32, height: u32, rgba: Vec<u8>) -> Vec<u8> {
    let img = image::RgbaImage::from_raw(width, height, rgba).unwrap();
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn encode_jpeg(width: u32, height: u32, rgb: Vec<u8>) -> Vec<u8> {
    let img = image::RgbImage::from_raw(width, height, rgb).unwrap();
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Jpeg)
        .unwrap();
    out
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 3) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Minimal valid GLB containing one triangle facing +Z (CCW in glTF).
fn minimal_triangle_glb() -> Vec<u8> {
    let mut bin = Vec::new();
    // CCW from +Z: (-1,0,0) -> (1,0,0) -> (0,1,0)
    let (pos_off, pos_len) = push_f32s(&mut bin, &[-1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "scenes": [{{"nodes": [0]}}],
            "nodes": [{{"name": "Tri", "mesh": 0}}],
            "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}}}]}}],
            "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}],
            "bufferViews": [{{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}}],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
        bin.len()
    );
    make_glb(&json, Some(&bin), &[])
}

fn add_gltf(tree: &mut SceneTree, parent: NodeId, model: &Gltf) -> NodeId {
    let node = model.instantiate(tree);
    tree.add_child(parent, node)
}

fn first_surface(tree: &SceneTree, id: NodeId) -> MeshSurface {
    let mi = tree.mesh_instance_3d(id).expect("MeshInstance3D");
    let Some(Mesh::Array(am)) = tree.meshes.get(mi.mesh) else {
        panic!("expected ArrayMesh");
    };
    am.surfaces[0].clone()
}

#[test]
fn glb_triangle_reverses_winding_and_computes_flat_normals() {
    let glb = minimal_triangle_glb();
    let model = Gltf::parse(&glb, "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);

    assert_eq!(tree.node(inst).unwrap().name, "Model");
    let tri_id = tree.get_node_from(inst, "Tri").unwrap();
    let surf = first_surface(&tree, tri_id);
    surf.check().unwrap();
    // CW from +Z: v0(-1,0,0), v2(0,1,0), v1(1,0,0)
    assert_eq!(
        surf.vertices,
        vec![
            vec3(-1.0, 0.0, 0.0),
            vec3(0.0, 1.0, 0.0),
            vec3(1.0, 0.0, 0.0),
        ]
    );
    for n in &surf.normals {
        assert!(n.abs_diff_eq(Vec3::Z, 1e-5), "got normal {n}");
    }
    // Default glTF material has metallic 1, roughness 1.
    let mat = tree.materials_3d.get(surf.material).unwrap();
    assert_eq!(mat.metallic, 1.0);
    assert_eq!(mat.roughness, 1.0);
    assert_eq!(mat.albedo_color, Color::WHITE);
}

#[test]
fn flat_normals_unweld_shared_vertices() {
    // Two perpendicular faces sharing an edge, indexed, without NORMAL.
    // Face 1 in XY plane (+Z normal), Face 2 in YZ plane (+X normal).
    let mut bin = Vec::new();
    let (pos_off, pos_len) = push_f32s(
        &mut bin,
        &[
            0.0, 0.0, 0.0, // 0
            1.0, 0.0, 0.0, // 1
            0.0, 1.0, 0.0, // 2
            0.0, 0.0, -1.0, // 3
        ],
    );
    let idx_off = bin.len();
    // Face 1 CCW from +Z: (0, 1, 2)
    // Face 2 CCW from +X: (0, 2, 3) -> (2-0)x(3-0) = (0,1,0)x(0,0,-1) = (-1,0,0),
    // so (0, 3, 2) has +X normal: (0,0,-1)x(0,1,0) = (1,0,0) = +X.
    for i in [0u16, 1, 2, 0, 3, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let idx_len = bin.len() - idx_off;
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"name": "Corner", "mesh": 0}}],
            "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "indices": 1}}]}}],
            "accessors": [
                {{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3"}},
                {{"bufferView": 1, "componentType": 5123, "count": 6, "type": "SCALAR"}}
            ],
            "bufferViews": [
                {{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}},
                {{"buffer": 0, "byteOffset": {idx_off}, "byteLength": {idx_len}}}
            ],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
        bin.len()
    );
    let glb = make_glb(&json, Some(&bin), &[]);
    let model = Gltf::parse(&glb, "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    let corner = tree.get_node_from(inst, "Corner").unwrap();
    let surf = first_surface(&tree, corner);
    surf.check().unwrap();
    // Unwelded: 6 vertices, distinct flat normals on each triangle.
    assert_eq!(surf.vertices.len(), 6);
    assert!(surf.indices.is_empty());
    for n in &surf.normals[0..3] {
        assert!(n.abs_diff_eq(Vec3::Z, 1e-5), "{n}");
    }
    for n in &surf.normals[3..6] {
        assert!(n.abs_diff_eq(Vec3::X, 1e-5), "{n}");
    }
}

#[test]
fn glb_skips_unknown_chunks_and_rejects_wrong_version() {
    let mut bin = Vec::new();
    let (pos_off, pos_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"name": "A", "mesh": 0}}],
            "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}}}]}}],
            "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}],
            "bufferViews": [{{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}}],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
        bin.len()
    );
    let mut glb = make_glb(&json, Some(&bin), &[(*b"JUNK", b"ignored payload")]);
    assert!(Gltf::parse(&glb, "").is_ok());

    // Patch GLB version from 2 to 1.
    glb[4..8].copy_from_slice(&1u32.to_le_bytes());
    let err = Gltf::parse(&glb, "").unwrap_err();
    assert!(err.message.contains("version"), "{err}");
}

#[test]
fn strips_fans_and_skipped_points_lines() {
    // 4 vertices forming a unit square in XY facing +Z.
    // Strip order: (0,0,0), (1,0,0), (0,1,0), (1,1,0) -> 2 triangles both facing +Z.
    // Fan order:   (0,0,0), (1,0,0), (1,1,0), (0,1,0) -> 2 triangles both facing +Z.
    let mut bin = Vec::new();
    let (s_off, s_len) = push_f32s(
        &mut bin,
        &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0],
    );
    let (f_off, f_len) = push_f32s(
        &mut bin,
        &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0],
    );
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"name": "Shapes", "mesh": 0}}],
            "meshes": [{{
                "primitives": [
                    {{"mode": 0, "attributes": {{"POSITION": 0}}}},
                    {{"mode": 1, "attributes": {{"POSITION": 0}}}},
                    {{"mode": 2, "attributes": {{"POSITION": 0}}}},
                    {{"mode": 3, "attributes": {{"POSITION": 0}}}},
                    {{"mode": 5, "attributes": {{"POSITION": 0}}}},
                    {{"mode": 6, "attributes": {{"POSITION": 1}}}}
                ]
            }}],
            "accessors": [
                {{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3"}},
                {{"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"}}
            ],
            "bufferViews": [
                {{"buffer": 0, "byteOffset": {s_off}, "byteLength": {s_len}}},
                {{"buffer": 0, "byteOffset": {f_off}, "byteLength": {f_len}}}
            ],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
        bin.len()
    );
    let glb = make_glb(&json, Some(&bin), &[]);
    let model = Gltf::parse(&glb, "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    let id = tree.get_node_from(inst, "Shapes").unwrap();
    let mi = tree.mesh_instance_3d(id).unwrap();
    let Mesh::Array(am) = tree.meshes.get(mi.mesh).unwrap() else {
        panic!("expected ArrayMesh");
    };
    // Points and lines skipped; strip and fan kept.
    assert_eq!(am.surfaces.len(), 2);
    for surf in &am.surfaces {
        surf.check().unwrap();
        assert_eq!(surf.vertices.len(), 6);
        for n in &surf.normals {
            assert!(n.abs_diff_eq(Vec3::Z, 1e-5), "wrong winding normal {n}");
        }
    }
}

#[test]
fn accessors_component_types_normalized_strides_sparse_and_bufferless() {
    // Interleaved vertex buffer (stride 32):
    //   0..12:  POSITION (f32x3)
    //  12..16:  NORMAL   (i8x3 normalized + 1 pad byte)
    //  16..20:  TEXCOORD_0 (u16x2 normalized)
    //  20..24:  COLOR_0  (u8x4 normalized)
    //  24..32:  padding
    let mut bin = Vec::new();
    let verts = [
        (
            [-1.0f32, 0.0, 0.0],
            [0i8, 0, 127],
            [0u16, 0],
            [255u8, 128, 0, 128],
        ),
        ([1.0, 0.0, 0.0], [0, 0, 127], [65535, 0], [0, 255, 0, 255]),
        (
            [0.0, 1.0, 0.0],
            [-128, 0, 0],
            [32768, 65535],
            [0, 0, 255, 255],
        ),
    ];
    for (p, n, uv, c) in verts {
        for f in p {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        bin.extend_from_slice(&[n[0] as u8, n[1] as u8, n[2] as u8, 0]);
        for u in uv {
            bin.extend_from_slice(&u.to_le_bytes());
        }
        bin.extend_from_slice(&c);
        bin.extend_from_slice(&[0u8; 8]);
    }
    let interleaved_len = bin.len(); // 96 bytes

    // Sparse override for vertex 2 position -> (0, 2, 0) using u8 index and f32x3 value.
    let sparse_idx_off = bin.len();
    bin.push(2u8);
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let (sparse_val_off, sparse_val_len) = push_f32s(&mut bin, &[0.0, 2.0, 0.0]);

    // Indices as u8: [0, 1, 2]
    let idx_off = bin.len();
    bin.extend_from_slice(&[0u8, 1, 2]);
    let idx_len = 3;
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }

    // Also test a second primitive whose POSITION is bufferless (all zeros) with a sparse override
    // and i16 normalized / u32 index accessor!
    let sparse2_idx_off = bin.len();
    bin.extend_from_slice(&1u16.to_le_bytes());
    bin.extend_from_slice(&2u16.to_le_bytes());
    let (sparse2_val_off, sparse2_val_len) = push_f32s(&mut bin, &[1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let u32_idx_off = bin.len();
    for i in [0u32, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let u32_idx_len = bin.len() - u32_idx_off;

    // i16 normalized VEC3 color for primitive 2
    let col2_off = bin.len();
    for c in [32767i16, 0, -32768, 0, 32767, 0, 0, 0, 32767] {
        bin.extend_from_slice(&c.to_le_bytes());
    }
    let col2_len = bin.len() - col2_off;

    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"name": "M", "mesh": 0}}],
            "materials": [{{}}],
            "meshes": [{{
                "primitives": [
                    {{
                        "attributes": {{
                            "POSITION": 0,
                            "NORMAL": 1,
                            "TEXCOORD_0": 2,
                            "COLOR_0": 3
                        }},
                        "indices": 4,
                        "material": 0
                    }},
                    {{
                        "attributes": {{
                            "POSITION": 5,
                            "COLOR_0": 7
                        }},
                        "indices": 6
                    }}
                ]
            }}],
            "accessors": [
                {{
                    "bufferView": 0, "byteOffset": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                    "sparse": {{
                        "count": 1,
                        "indices": {{"bufferView": 1, "byteOffset": 0, "componentType": 5121}},
                        "values": {{"bufferView": 2, "byteOffset": 0}}
                    }}
                }},
                {{"bufferView": 0, "byteOffset": 12, "componentType": 5120, "normalized": true, "count": 3, "type": "VEC3"}},
                {{"bufferView": 0, "byteOffset": 16, "componentType": 5123, "normalized": true, "count": 3, "type": "VEC2"}},
                {{"bufferView": 0, "byteOffset": 20, "componentType": 5121, "normalized": true, "count": 3, "type": "VEC4"}},
                {{"bufferView": 3, "componentType": 5121, "count": 3, "type": "SCALAR"}},
                {{
                    "componentType": 5126, "count": 3, "type": "VEC3",
                    "sparse": {{
                        "count": 2,
                        "indices": {{"bufferView": 4, "componentType": 5123}},
                        "values": {{"bufferView": 5}}
                    }}
                }},
                {{"bufferView": 6, "componentType": 5125, "count": 3, "type": "SCALAR"}},
                {{"bufferView": 7, "componentType": 5122, "normalized": true, "count": 3, "type": "VEC3"}}
            ],
            "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": {interleaved_len}, "byteStride": 32}},
                {{"buffer": 0, "byteOffset": {sparse_idx_off}, "byteLength": 1}},
                {{"buffer": 0, "byteOffset": {sparse_val_off}, "byteLength": {sparse_val_len}}},
                {{"buffer": 0, "byteOffset": {idx_off}, "byteLength": {idx_len}}},
                {{"buffer": 0, "byteOffset": {sparse2_idx_off}, "byteLength": 4}},
                {{"buffer": 0, "byteOffset": {sparse2_val_off}, "byteLength": {sparse2_val_len}}},
                {{"buffer": 0, "byteOffset": {u32_idx_off}, "byteLength": {u32_idx_len}}},
                {{"buffer": 0, "byteOffset": {col2_off}, "byteLength": {col2_len}}}
            ],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
        bin.len()
    );
    let glb = make_glb(&json, Some(&bin), &[]);
    let model = Gltf::parse(&glb, "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    let id = tree.get_node_from(inst, "M").unwrap();
    let mi = tree.mesh_instance_3d(id).unwrap();
    let Mesh::Array(am) = tree.meshes.get(mi.mesh).unwrap() else {
        panic!("expected ArrayMesh");
    };
    assert_eq!(am.surfaces.len(), 2);

    // Primitive 0 checks:
    let s0 = &am.surfaces[0];
    s0.check().unwrap();
    assert_eq!(
        s0.vertices[2],
        vec3(0.0, 2.0, 0.0),
        "sparse override applied"
    );
    assert!(s0.normals[0].abs_diff_eq(Vec3::Z, 1e-5));
    assert!(
        s0.normals[2].abs_diff_eq(Vec3::NEG_X, 1e-5),
        "i8 -128 -> -1.0"
    );
    assert!(s0.uvs[1].abs_diff_eq(vec2(1.0, 0.0), 1e-5));
    assert!(s0.uvs[2].abs_diff_eq(vec2(32768.0 / 65535.0, 1.0), 1e-5));
    // Vertex color linear->sRGB round-trip check!
    let lin0 = s0.colors[0].to_linear();
    assert!((lin0[0] - 1.0).abs() < 1e-4);
    assert!(
        (lin0[1] - 128.0 / 255.0).abs() < 1e-4,
        "linear green {lin0:?}"
    );
    assert!(lin0[2].abs() < 1e-4);
    assert!((lin0[3] - 128.0 / 255.0).abs() < 1e-4, "alpha stays linear");
    // sRGB green should be brighter than linear 0.502 (~0.737)
    assert!(s0.colors[0].g > 0.7 && s0.colors[0].g < 0.76);
    assert_eq!(s0.indices, vec![0, 2, 1]);
    let mat0 = tree.materials_3d.get(s0.material).unwrap();
    assert!(mat0.vertex_color_use_as_albedo);

    // Primitive 1 checks (bufferless base zeros + sparse + VEC3 color -> alpha 1.0):
    let s1 = &am.surfaces[1];
    s1.check().unwrap();
    assert_eq!(
        s1.vertices[0],
        Vec3::ZERO,
        "vertex 0 came from bufferless zeros"
    );
    assert_eq!(s1.vertices[1], vec3(0.0, 1.0, 0.0));
    assert_eq!(s1.vertices[2], vec3(1.0, 0.0, 0.0));
    assert_eq!(s1.colors[0].a, 1.0);
    let mat_default = tree.materials_3d.get(s1.material).unwrap();
    assert!(mat_default.vertex_color_use_as_albedo);
}

#[test]
fn materials_textures_samplers_and_extensions() {
    let png_albedo = encode_png(
        2,
        2,
        vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ],
    );
    let jpeg_mr = encode_jpeg(
        2,
        2,
        vec![0, 128, 255, 0, 128, 255, 0, 128, 255, 0, 128, 255],
    );
    let png_norm = encode_png(1, 1, vec![128, 128, 255, 255]);
    let png_emit = encode_png(1, 1, vec![255, 200, 100, 255]);

    let mut bin = Vec::new();
    let (pos_off, pos_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let img0_off = bin.len();
    bin.extend_from_slice(&png_albedo);
    let img0_len = png_albedo.len();
    let img1_off = bin.len();
    bin.extend_from_slice(&jpeg_mr);
    let img1_len = jpeg_mr.len();
    let img2_off = bin.len();
    bin.extend_from_slice(&png_norm);
    let img2_len = png_norm.len();
    let img3_off = bin.len();
    bin.extend_from_slice(&png_emit);
    let img3_len = png_emit.len();

    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "extensionsRequired": [
                "KHR_materials_unlit",
                "KHR_materials_emissive_strength",
                "KHR_texture_transform"
            ],
            "nodes": [
                {{"name": "A", "mesh": 0}},
                {{"name": "B", "mesh": 1}},
                {{"name": "C", "mesh": 2}},
                {{"name": "D", "mesh": 3}},
                {{"name": "E", "mesh": 4}}
            ],
            "meshes": [
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}},
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 1}}]}},
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 2}}]}},
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 3}}]}},
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}}
            ],
            "materials": [
                {{
                    "pbrMetallicRoughness": {{
                        "baseColorFactor": [0.5, 0.25, 0.125, 0.8],
                        "baseColorTexture": {{
                            "index": 0,
                            "extensions": {{
                                "KHR_texture_transform": {{
                                    "offset": [0.25, 0.5],
                                    "scale": [2.0, 3.0]
                                }}
                            }}
                        }},
                        "metallicFactor": 0.4,
                        "roughnessFactor": 0.7,
                        "metallicRoughnessTexture": {{"index": 1}}
                    }},
                    "normalTexture": {{"index": 2, "scale": 1.5}},
                    "emissiveFactor": [0.2, 0.4, 0.8],
                    "emissiveTexture": {{"index": 3}},
                    "extensions": {{
                        "KHR_materials_emissive_strength": {{"emissiveStrength": 3.5}}
                    }},
                    "alphaMode": "MASK",
                    "alphaCutoff": 0.35,
                    "doubleSided": true
                }},
                {{
                    "pbrMetallicRoughness": {{
                        "baseColorTexture": {{"index": 4}}
                    }},
                    "emissiveFactor": [0.0, 0.0, 0.0],
                    "emissiveTexture": {{"index": 3}},
                    "alphaMode": "BLEND",
                    "extensions": {{
                        "KHR_materials_unlit": {{}}
                    }}
                }},
                {{
                    "pbrMetallicRoughness": {{
                        "baseColorTexture": {{"index": 5}}
                    }}
                }},
                {{
                    "pbrMetallicRoughness": {{
                        "baseColorTexture": {{"index": 6, "texCoord": 1}}
                    }}
                }}
            ],
            "samplers": [
                {{"magFilter": 9728, "minFilter": 9728}},
                {{"magFilter": 9729, "minFilter": 9729}},
                {{"magFilter": 9728, "minFilter": 9984}},
                {{"magFilter": 9729, "minFilter": 9987}}
            ],
            "textures": [
                {{"source": 0, "sampler": 0}},
                {{"source": 1, "sampler": 3}},
                {{"source": 2}},
                {{"source": 3}},
                {{"source": 0, "sampler": 1}},
                {{"source": 0, "sampler": 2}},
                {{"source": 0, "sampler": 3}}
            ],
            "images": [
                {{"bufferView": 1, "mimeType": "image/png"}},
                {{"bufferView": 2, "mimeType": "image/jpeg"}},
                {{"bufferView": 3, "mimeType": "image/png"}},
                {{"bufferView": 4, "mimeType": "image/png"}}
            ],
            "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}],
            "bufferViews": [
                {{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}},
                {{"buffer": 0, "byteOffset": {img0_off}, "byteLength": {img0_len}}},
                {{"buffer": 0, "byteOffset": {img1_off}, "byteLength": {img1_len}}},
                {{"buffer": 0, "byteOffset": {img2_off}, "byteLength": {img2_len}}},
                {{"buffer": 0, "byteOffset": {img3_off}, "byteLength": {img3_len}}}
            ],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
        bin.len()
    );
    let glb = make_glb(&json, Some(&bin), &[]);
    let model = Gltf::parse(&glb, "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);

    let s_a = first_surface(&tree, tree.get_node_from(inst, "A").unwrap());
    let s_b = first_surface(&tree, tree.get_node_from(inst, "B").unwrap());
    let s_c = first_surface(&tree, tree.get_node_from(inst, "C").unwrap());
    let s_d = first_surface(&tree, tree.get_node_from(inst, "D").unwrap());
    let s_e = first_surface(&tree, tree.get_node_from(inst, "E").unwrap());

    // One material is one resource: A and E share material 0.
    assert_eq!(s_a.material, s_e.material);

    let m0 = tree.materials_3d.get(s_a.material).unwrap();
    let lin = m0.albedo_color.to_linear();
    assert!((lin[0] - 0.5).abs() < 1e-4);
    assert!((lin[1] - 0.25).abs() < 1e-4);
    assert!((lin[2] - 0.125).abs() < 1e-4);
    assert!((lin[3] - 0.8).abs() < 1e-4);
    assert_ne!(m0.albedo_texture, TextureId::WHITE);
    assert_eq!(tree.textures.size(m0.albedo_texture), Some((2, 2)));
    assert_eq!(m0.uv1_offset, vec3(0.25, 0.5, 0.0));
    assert_eq!(m0.uv1_scale, vec3(2.0, 3.0, 1.0));
    assert_eq!(m0.metallic, 0.4);
    assert_eq!(m0.roughness, 0.7);
    assert_ne!(m0.metallic_texture, TextureId::WHITE);
    assert_eq!(m0.metallic_texture, m0.roughness_texture);
    assert_eq!(m0.roughness_texture_channel, TextureChannel::Green);
    assert_eq!(m0.metallic_texture_channel, TextureChannel::Blue);
    assert!(m0.normal_enabled);
    assert_eq!(m0.normal_scale, 1.5);
    assert_ne!(m0.normal_texture, TextureId::WHITE);
    assert!(m0.emission_enabled);
    assert_eq!(m0.emission_operator, EmissionOperator::Multiply);
    assert_eq!(m0.emission_energy_multiplier, 3.5);
    assert_ne!(m0.emission_texture, TextureId::WHITE);
    let e_lin = m0.emission.to_linear();
    assert!((e_lin[0] - 0.2).abs() < 1e-4);
    assert!((e_lin[1] - 0.4).abs() < 1e-4);
    assert!((e_lin[2] - 0.8).abs() < 1e-4);
    assert_eq!(m0.transparency, Transparency::AlphaScissor);
    assert_eq!(m0.alpha_scissor_threshold, 0.35);
    assert_eq!(m0.cull_mode, CullMode3D::Disabled);
    assert_eq!(m0.texture_filter, TextureFilter3D::Nearest);

    // Material 1: black emissiveFactor -> no emission; BLEND; unlit; Linear; shares image 0!
    let m1 = tree.materials_3d.get(s_b.material).unwrap();
    assert!(!m1.emission_enabled);
    assert_eq!(m1.emission_texture, TextureId::WHITE);
    assert_eq!(m1.transparency, Transparency::Alpha);
    assert_eq!(m1.shading_mode, ShadingMode::Unshaded);
    assert_eq!(m1.cull_mode, CullMode3D::Back);
    assert_eq!(m1.texture_filter, TextureFilter3D::Linear);
    assert_eq!(
        m1.albedo_texture, m0.albedo_texture,
        "one picture is one texture"
    );

    // Material 2: NearestWithMipmaps, still shares image 0!
    let m2 = tree.materials_3d.get(s_c.material).unwrap();
    assert_eq!(m2.texture_filter, TextureFilter3D::NearestWithMipmaps);
    assert_eq!(m2.albedo_texture, m0.albedo_texture);

    // Material 3: texCoord 1 is left out -> TextureId::WHITE, default LinearWithMipmaps.
    let m3 = tree.materials_3d.get(s_d.material).unwrap();
    assert_eq!(m3.albedo_texture, TextureId::WHITE);
    assert_eq!(m3.texture_filter, TextureFilter3D::LinearWithMipmaps);
}

#[test]
fn external_gltf_files_percent_encoding_data_uris_and_dependencies() {
    let dir = std::env::temp_dir().join(format!("rge_gltf_ext_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut bin = Vec::new();
    let (pos_off, pos_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let bin_path = dir.join("my mesh.bin");
    std::fs::write(&bin_path, &bin).unwrap();

    let png = encode_png(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]);
    let img_path = dir.join("my pic.png");
    std::fs::write(&img_path, &png).unwrap();

    let data_png_uri = format!("data:image/png;base64,{}", encode_base64(&png));
    let data_buf_uri = format!(
        "data:application/octet-stream;base64,{}",
        encode_base64(&bin)
    );

    let gltf_path = dir.join("house.gltf");
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"name": "Wall", "mesh": 0}}],
            "meshes": [{{
                "primitives": [
                    {{"attributes": {{"POSITION": 0}}, "material": 0}},
                    {{"attributes": {{"POSITION": 1}}, "material": 1}}
                ]
            }}],
            "materials": [
                {{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}},
                {{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 1}}}}}}
            ],
            "textures": [{{"source": 0}}, {{"source": 1}}],
            "images": [
                {{"uri": "my%20pic.png"}},
                {{"uri": "{data_png_uri}"}}
            ],
            "accessors": [
                {{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
                {{"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"}}
            ],
            "bufferViews": [
                {{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}},
                {{"buffer": 1, "byteOffset": {pos_off}, "byteLength": {pos_len}}}
            ],
            "buffers": [
                {{"byteLength": {}, "uri": "my%20mesh.bin"}},
                {{"byteLength": {}, "uri": "{data_buf_uri}"}}
            ]
        }}"#,
        bin.len(),
        bin.len()
    );
    std::fs::write(&gltf_path, &json).unwrap();

    let model = Gltf::load(&gltf_path).unwrap();
    let mut expected_deps = vec![gltf_path.clone(), bin_path.clone(), img_path.clone()];
    expected_deps.sort();
    assert_eq!(model.dependencies(), expected_deps);

    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    assert_eq!(tree.node(inst).unwrap().name, "house");
    let wall = tree.get_node_from(inst, "Wall").unwrap();
    let mi = tree.mesh_instance_3d(wall).unwrap();
    let Mesh::Array(am) = tree.meshes.get(mi.mesh).unwrap() else {
        panic!("expected ArrayMesh");
    };
    assert_eq!(am.surfaces.len(), 2);
    for s in &am.surfaces {
        let mat = tree.materials_3d.get(s.material).unwrap();
        assert_eq!(tree.textures.size(mat.albedo_texture), Some((2, 1)));
    }

    // `parse` has no self file in dependencies, only external files relative to base_dir.
    let parsed = Gltf::parse(json.as_bytes(), &dir).unwrap();
    let mut parsed_deps = vec![bin_path, img_path];
    parsed_deps.sort();
    assert_eq!(parsed.dependencies(), parsed_deps);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn refuses_http_and_other_uri_schemes() {
    for uri in [
        "http://example.com/a.bin",
        "https://example.com/a.bin",
        "file:///etc/passwd",
        "ftp://host/a.bin",
    ] {
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":12,"uri":"{uri}"}}]}}"#
        );
        let err = Gltf::parse(json.as_bytes(), "").unwrap_err();
        assert!(err.message.contains("scheme"), "{uri} -> {err}");

        let img_json = format!(r#"{{"asset":{{"version":"2.0"}},"images":[{{"uri":"{uri}"}}]}}"#);
        let err = Gltf::parse(img_json.as_bytes(), "").unwrap_err();
        assert!(err.message.contains("scheme"), "{uri} -> {err}");
    }
}

#[test]
fn unreadable_image_continues_without_texture() {
    let json = r#"{
        "asset": {"version": "2.0"},
        "nodes": [{"name": "Box", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0}],
        "images": [{"uri": "does_not_exist.png"}],
        "accessors": [{"componentType": 5126, "count": 3, "type": "VEC3"}]
    }"#;
    let model = Gltf::parse(json.as_bytes(), Path::new("missing_dir")).unwrap();
    assert_eq!(
        model.dependencies(),
        vec![PathBuf::from("missing_dir/does_not_exist.png")]
    );
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    let surf = first_surface(&tree, tree.get_node_from(inst, "Box").unwrap());
    let mat = tree.materials_3d.get(surf.material).unwrap();
    assert_eq!(mat.albedo_texture, TextureId::WHITE);
}

#[test]
fn scenes_transforms_matrix_and_node_names() {
    // Default scene selection, TRS, matrix with shear, duplicate & invalid names.
    let trs_t = Transform3D {
        position: vec3(1.0, 2.0, 3.0),
        rotation: Quat::from_rotation_y(0.5),
        scale: vec3(2.0, -1.0, 0.5),
    };
    let q = trs_t.rotation;
    // Sheared matrix (column-major): col0=(2,0,0,0), col1=(1,3,0,0), col2=(0,0,4,0), col3=(5,6,7,1)
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "scene": 1,
            "scenes": [
                {{"nodes": [0]}},
                {{"nodes": [1, 2, 3, 4, 5, 6]}}
            ],
            "nodes": [
                {{"name": "UnusedSceneNode"}},
                {{
                    "name": "TRS",
                    "translation": [1.0, 2.0, 3.0],
                    "rotation": [{}, {}, {}, {}],
                    "scale": [2.0, -1.0, 0.5]
                }},
                {{
                    "name": "Mat",
                    "matrix": [2,0,0,0, 1,3,0,0, 0,0,4,0, 5,6,7,1]
                }},
                {{"name": "a/b:c"}},
                {{"name": ".."}},
                {{"name": "Dup"}},
                {{"name": "Dup"}}
            ]
        }}"#,
        q.x, q.y, q.z, q.w
    );
    let model = Gltf::parse(json.as_bytes(), "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);

    // Only scene 1 nodes were instantiated.
    assert!(tree.get_node_from(inst, "UnusedSceneNode").is_none());

    let trs_id = tree.get_node_from(inst, "TRS").unwrap();
    let got_trs = tree.transform_3d(trs_id).unwrap();
    assert!(got_trs.position.abs_diff_eq(trs_t.position, 1e-5));
    assert!(got_trs.rotation.abs_diff_eq(trs_t.rotation, 1e-5));
    assert!(got_trs.scale.abs_diff_eq(trs_t.scale, 1e-5));

    let mat_id = tree.get_node_from(inst, "Mat").unwrap();
    let got_mat = tree.transform_3d(mat_id).unwrap();
    assert!(got_mat.position.abs_diff_eq(vec3(5.0, 6.0, 7.0), 1e-5));
    assert!(got_mat.rotation.is_normalized());
    assert!(got_mat.scale.z.abs() > 3.9);

    // Every child is reachable by its own name via get_node_from!
    let children = tree.node(inst).unwrap().children().to_vec();
    assert_eq!(children.len(), 6);
    for child in &children {
        let name = tree.node(*child).unwrap().name.clone();
        assert!(!name.contains('/') && !name.contains(':'), "{name}");
        assert_ne!(name, ".");
        assert_ne!(name, "..");
        assert_eq!(tree.get_node_from(inst, &name), Some(*child));
    }
    assert!(tree.get_node_from(inst, "a_b_c").is_some());
    assert!(tree.get_node_from(inst, "Dup").is_some());
    assert!(tree.get_node_from(inst, "Dup2").is_some());
}

#[test]
fn scene_fallback_first_scene_and_no_scenes() {
    // 1. Multiple scenes without default `scene` -> picks scenes[0].
    let json = r#"{
        "asset": {"version": "2.0"},
        "scenes": [{"nodes": [0]}, {"nodes": [1]}],
        "nodes": [{"name": "First"}, {"name": "Second"}]
    }"#;
    let model = Gltf::parse(json.as_bytes(), "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    assert!(tree.get_node_from(inst, "First").is_some());
    assert!(tree.get_node_from(inst, "Second").is_none());

    // 2. No `scenes` -> picks all root nodes (nodes without a parent).
    let json_no_scenes = r#"{
        "asset": {"version": "2.0"},
        "nodes": [
            {"name": "Parent", "children": [1]},
            {"name": "Child"},
            {"name": "OtherRoot"}
        ]
    }"#;
    let model2 = Gltf::parse(json_no_scenes.as_bytes(), "").unwrap();
    let inst2 = add_gltf(&mut tree, root, &model2);
    assert!(tree.get_node_from(inst2, "Parent/Child").is_some());
    assert!(tree.get_node_from(inst2, "OtherRoot").is_some());
    assert!(tree.get_node_from(inst2, "Child").is_none());
}

#[test]
fn rejects_cycles_multi_parent_deep_nesting_and_unknown_required_ext() {
    // Cycle: 0 -> 1 -> 0
    let cycle = r#"{
        "asset": {"version": "2.0"},
        "nodes": [{"children": [1]}, {"children": [0]}]
    }"#;
    assert!(Gltf::parse(cycle.as_bytes(), "").is_err());

    // Two parents: 0 -> 2 and 1 -> 2
    let multi = r#"{
        "asset": {"version": "2.0"},
        "nodes": [{"children": [2]}, {"children": [2]}, {}]
    }"#;
    assert!(Gltf::parse(multi.as_bytes(), "").is_err());

    // Too deep nesting: 150-node chain
    let mut nodes = Vec::new();
    for i in 0..150 {
        if i + 1 < 150 {
            nodes.push(format!(r#"{{"children": [{}]}}"#, i + 1));
        } else {
            nodes.push("{}".to_string());
        }
    }
    let deep = format!(
        r#"{{"asset": {{"version": "2.0"}}, "nodes": [{}]}}"#,
        nodes.join(",")
    );
    assert!(Gltf::parse(deep.as_bytes(), "").is_err());

    // Unknown required extension names it in error.
    let ext = r#"{
        "asset": {"version": "2.0"},
        "extensionsRequired": ["KHR_draco_mesh_compression"]
    }"#;
    let err = Gltf::parse(ext.as_bytes(), "").unwrap_err();
    assert!(err.message.contains("KHR_draco_mesh_compression"), "{err}");
}

#[test]
fn sharing_cloning_hot_reload_and_remove_unused_resources() {
    let dir = std::env::temp_dir().join(format!("rge_gltf_cache_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("box.glb");

    let build_glb_with_color = |r: f32, tex_byte: u8| {
        let mut bin = Vec::new();
        let (pos_off, pos_len) =
            push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        let png = encode_png(1, 1, vec![tex_byte, 0, 0, 255]);
        let img_off = bin.len();
        bin.extend_from_slice(&png);
        let img_len = png.len();
        let json = format!(
            r#"{{
                "asset": {{"version": "2.0"}},
                "nodes": [{{"name": "M", "mesh": 0}}],
                "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}}],
                "materials": [{{
                    "pbrMetallicRoughness": {{
                        "baseColorFactor": [{r:.3}, 0.0, 0.0, 1.0],
                        "baseColorTexture": {{"index": 0}}
                    }}
                }}],
                "textures": [{{"source": 0}}],
                "images": [{{"bufferView": 1, "mimeType": "image/png"}}],
                "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}],
                "bufferViews": [
                    {{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}},
                    {{"buffer": 0, "byteOffset": {img_off}, "byteLength": {img_len}}}
                ],
                "buffers": [{{"byteLength": {}}}]
            }}"#,
            bin.len()
        );
        make_glb(&json, Some(&bin), &[])
    };

    std::fs::write(&path, build_glb_with_color(0.25, 10)).unwrap();

    let mut tree = SceneTree::new();
    let root = tree.root();

    // 1. One Gltf, its clone, and loading the unchanged file again all share resources.
    let m1 = Gltf::load(&path).unwrap();
    let m1_clone = m1.clone();
    let m2 = Gltf::load(&path).unwrap();

    let n1 = add_gltf(&mut tree, root, &m1);
    let n2 = add_gltf(&mut tree, root, &m1_clone);
    let n3 = add_gltf(&mut tree, root, &m2);
    let n4 = tree.load_gltf(root, &path).unwrap();

    let ids = |tree: &SceneTree, inst: NodeId| {
        let child = tree.get_node_from(inst, "M").unwrap();
        let mesh = tree.mesh_instance_3d(child).unwrap().mesh;
        let mat = tree.active_material_3d(child, 0);
        let tex = tree.materials_3d.get(mat).unwrap().albedo_texture;
        (mesh, mat, tex)
    };
    let r1 = ids(&tree, n1);
    assert_eq!(ids(&tree, n2), r1);
    assert_eq!(ids(&tree, n3), r1);
    assert_eq!(ids(&tree, n4), r1);
    // Nothing unused while nodes exist.
    assert_eq!(tree.remove_unused_resources_3d(), 0);

    // 2. Changing the file on disk (same byte length, same millisecond) gives new resources.
    std::fs::write(&path, build_glb_with_color(0.75, 200)).unwrap();
    let m_new = Gltf::load(&path).unwrap();
    let n_new = add_gltf(&mut tree, root, &m_new);
    let r_new = ids(&tree, n_new);
    assert_ne!(r_new.0, r1.0, "new mesh after file changed");
    assert_ne!(r_new.1, r1.1, "new material after file changed");
    assert_ne!(r_new.2, r1.2, "new texture after file changed");

    // 3. Freeing all instances of the old model lets remove_unused_resources_3d reclaim them.
    for n in [n1, n2, n3, n4] {
        tree.queue_free(n);
    }
    assert_eq!(tree.remove_unused_resources_3d(), 2); // 1 mesh + 1 material
    assert!(tree.meshes.get(r1.0).is_none());
    assert!(tree.materials_3d.get(r1.1).is_none());
    // New model's resources stay alive!
    assert!(tree.meshes.get(r_new.0).is_some());
    assert!(tree.materials_3d.get(r_new.1).is_some());

    // 4. Instancing the old Gltf again after reclamation creates fresh live resources.
    let n_again = add_gltf(&mut tree, root, &m1);
    let r_again = ids(&tree, n_again);
    assert_ne!(r_again.0, r1.0);
    assert_ne!(r_again.1, r1.1);
    assert!(tree.meshes.get(r_again.0).is_some());
    assert!(tree.materials_3d.get(r_again.1).is_some());
    assert_eq!(r_again.2, r1.2, "textures stay, so they are used again");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn embedded_files_work_with_gltf_load() {
    static EMBED_BIN: &[u8] = &[
        // 3 vertices of a triangle: (0,0,0), (1,0,0), (0,1,0)
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 63, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        128, 63, 0, 0, 0, 0,
    ];
    static EMBED_GLTF: &[u8] = br#"{
        "asset": {"version": "2.0"},
        "nodes": [{"name": "Tri", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}],
        "buffers": [{"byteLength": 36, "uri": "embed_tri.bin"}]
    }"#;
    rge_core::fs::embed("virtual_gltf/embed_tri.gltf", EMBED_GLTF);
    rge_core::fs::embed("virtual_gltf/embed_tri.bin", EMBED_BIN);

    let model = Gltf::load("virtual_gltf/embed_tri.gltf").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let id = add_gltf(&mut tree, root, &model);
    assert_eq!(tree.node(id).unwrap().name, "embed_tri");
    assert!(tree.get_node_from(id, "Tri").is_some());
}

#[cfg(feature = "scene")]
#[test]
fn a_scene_file_instances_a_model() {
    let dir = std::env::temp_dir().join(format!("rge_gltf_scene_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tri.glb"), minimal_triangle_glb()).unwrap();
    let text = r#"(name: "Level", type: "Node3D", children: [
        (instance: "tri.glb"),
        (name: "Second", instance: "tri.glb", properties: {"position": (0, 0, -5)}, children: [
            (name: "Lamp", type: "OmniLight3D"),
        ]),
    ])"#;
    let scene = rge_core::PackedScene::parse(text, &dir).unwrap();
    assert_eq!(scene.dependencies(), [dir.join("tri.glb")]);

    let mut tree = SceneTree::new();
    let root = tree.root();
    let level = tree.instantiate_scene(root, &scene).unwrap();
    let second = tree.get_node_from(level, "Second").unwrap();
    assert!(tree.get_node_from(level, "tri").is_some());
    assert!(tree.get_node_from(second, "Lamp").is_some());
    assert_eq!(
        tree.global_transform_3d(second).translation,
        vec3(0.0, 0.0, -5.0)
    );
    let nodes = tree.tree_order();
    let shown = nodes
        .iter()
        .filter_map(|&n| Some(tree.mesh_instance_3d(n)?.mesh));
    let shown: Vec<_> = shown.collect();
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0], shown[1], "both show the same mesh");

    std::fs::write(dir.join("bad.glb"), b"glTF").unwrap();
    for file in ["bad.glb", "gone.glb"] {
        let text = format!("(name: \"A\", instance: \"{file}\")");
        let scene = rge_core::PackedScene::parse(&text, &dir).unwrap();
        let error = scene.instantiate(&mut tree).err().unwrap().to_string();
        assert!(error.contains(file), "{error}");
        let (_, problems) = scene.instantiate_lenient(&mut tree);
        assert_eq!(problems.len(), 1);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn khr_mesh_quantization_with_strided_i16_position() {
    // Interleaved stride-12 vertex buffer: 3x i16 POSITION (6 bytes) + 2 bytes pad + 2x u16 UV (4 bytes).
    let mut bin = Vec::new();
    let verts: [([i16; 3], [u16; 2]); 3] = [
        ([0, 0, 0], [0, 0]),
        ([100, 0, 0], [65535, 0]),
        ([0, 200, 0], [0, 65535]),
    ];
    for (pos, uv) in verts {
        for c in pos {
            bin.extend_from_slice(&c.to_le_bytes());
        }
        bin.extend_from_slice(&[0u8; 2]);
        for c in uv {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let pos_len = bin.len();
    let png = encode_png(1, 1, vec![128, 128, 255, 255]);
    let img_off = bin.len();
    bin.extend_from_slice(&png);
    let img_len = png.len();

    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "extensionsRequired": ["KHR_mesh_quantization", "KHR_texture_transform"],
            "nodes": [{{"name": "Q", "mesh": 0}}],
            "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0, "TEXCOORD_0": 1}}, "material": 0}}]}}],
            "materials": [{{
                "normalTexture": {{
                    "index": 0,
                    "extensions": {{"KHR_texture_transform": {{"offset": [0.5, 0.25], "scale": [8.0, 4.0]}}}}
                }}
            }}],
            "textures": [{{"source": 0}}],
            "images": [{{"bufferView": 1, "mimeType": "image/png"}}],
            "accessors": [
                {{"bufferView": 0, "byteOffset": 0, "componentType": 5122, "count": 3, "type": "VEC3"}},
                {{"bufferView": 0, "byteOffset": 8, "componentType": 5123, "normalized": true, "count": 3, "type": "VEC2"}}
            ],
            "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": {pos_len}, "byteStride": 12}},
                {{"buffer": 0, "byteOffset": {img_off}, "byteLength": {img_len}}}
            ],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
        bin.len()
    );

    let glb = make_glb(&json, Some(&bin), &[]);
    let model = Gltf::parse(&glb, "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    let surf = first_surface(&tree, tree.get_node_from(inst, "Q").unwrap());
    // CW reversed from CCW (0,1,2) -> (0,2,1)
    assert_eq!(
        surf.vertices,
        vec![
            vec3(0.0, 0.0, 0.0),
            vec3(0.0, 200.0, 0.0),
            vec3(100.0, 0.0, 0.0)
        ]
    );
    let mat = tree.materials_3d.get(surf.material).unwrap();
    assert!(mat.normal_enabled);
    assert_eq!(mat.uv1_offset, vec3(0.5, 0.25, 0.0));
    assert_eq!(mat.uv1_scale, vec3(8.0, 4.0, 1.0));
}

#[test]
fn emission_disabled_when_emissive_texture_cannot_be_used() {
    let png = encode_png(1, 1, vec![255, 255, 255, 255]);
    let data_uri = format!("data:image/png;base64,{}", encode_base64(&png));
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [
                {{"name": "TexCoord1", "mesh": 0}},
                {{"name": "NoSource", "mesh": 1}},
                {{"name": "MissingImg", "mesh": 2}},
                {{"name": "FactorOnly", "mesh": 3}}
            ],
            "meshes": [
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}},
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 1}}]}},
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 2}}]}},
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 3}}]}}
            ],
            "materials": [
                {{
                    "emissiveFactor": [1, 1, 1],
                    "emissiveTexture": {{"index": 0, "texCoord": 1}}
                }},
                {{
                    "emissiveFactor": [1, 1, 1],
                    "emissiveTexture": {{"index": 1}}
                }},
                {{
                    "emissiveFactor": [1, 1, 1],
                    "emissiveTexture": {{"index": 2}}
                }},
                {{
                    "emissiveFactor": [1, 0.5, 0.25]
                }}
            ],
            "textures": [
                {{"source": 0}},
                {{}},
                {{"source": 1}}
            ],
            "images": [
                {{"uri": "{data_uri}"}},
                {{"uri": "no_such_emission.png"}}
            ],
            "accessors": [{{"componentType": 5126, "count": 3, "type": "VEC3"}}]
        }}"#
    );

    let model = Gltf::parse(json.as_bytes(), "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);

    for name in ["TexCoord1", "NoSource", "MissingImg"] {
        let surf = first_surface(&tree, tree.get_node_from(inst, name).unwrap());
        let mat = tree.materials_3d.get(surf.material).unwrap();
        assert!(
            !mat.emission_enabled,
            "{name} should have emission off when its emissiveTexture cannot be used"
        );
    }

    let surf = first_surface(&tree, tree.get_node_from(inst, "FactorOnly").unwrap());
    let mat = tree.materials_3d.get(surf.material).unwrap();
    assert!(mat.emission_enabled);
    assert_eq!(mat.emission_texture, TextureId::WHITE);
}

#[test]
fn khr_texture_transform_uses_first_usable_texture_in_priority_order() {
    let png = encode_png(1, 1, vec![255, 255, 255, 255]);
    let data_uri = format!("data:image/png;base64,{}", encode_base64(&png));
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "extensionsRequired": ["KHR_texture_transform"],
            "nodes": [
                {{"name": "NormalOnly", "mesh": 0}},
                {{"name": "MrBeforeNormal", "mesh": 1}},
                {{"name": "EmissiveOnly", "mesh": 2}}
            ],
            "meshes": [
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}},
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 1}}]}},
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 2}}]}}
            ],
            "materials": [
                {{
                    "pbrMetallicRoughness": {{"baseColorFactor": [0.8, 0.8, 0.8, 1.0]}},
                    "normalTexture": {{
                        "index": 0,
                        "extensions": {{"KHR_texture_transform": {{"scale": [8, 8], "offset": [0.1, 0.2]}}}}
                    }}
                }},
                {{
                    "pbrMetallicRoughness": {{
                        "metallicRoughnessTexture": {{
                            "index": 0,
                            "extensions": {{"KHR_texture_transform": {{"scale": [4, 4]}}}}
                        }}
                    }},
                    "normalTexture": {{
                        "index": 0,
                        "extensions": {{"KHR_texture_transform": {{"scale": [2, 2]}}}}
                    }}
                }},
                {{
                    "emissiveFactor": [1, 1, 1],
                    "emissiveTexture": {{
                        "index": 0,
                        "extensions": {{"KHR_texture_transform": {{"scale": [3, 5]}}}}
                    }}
                }}
            ],
            "textures": [{{"source": 0}}],
            "images": [{{"uri": "{data_uri}"}}],
            "accessors": [{{"componentType": 5126, "count": 3, "type": "VEC3"}}]
        }}"#
    );

    let model = Gltf::parse(json.as_bytes(), "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);

    let m0 = tree
        .materials_3d
        .get(first_surface(&tree, tree.get_node_from(inst, "NormalOnly").unwrap()).material)
        .unwrap();
    assert_eq!(m0.uv1_scale, vec3(8.0, 8.0, 1.0));
    assert_eq!(m0.uv1_offset, vec3(0.1, 0.2, 0.0));

    let m1 = tree
        .materials_3d
        .get(first_surface(&tree, tree.get_node_from(inst, "MrBeforeNormal").unwrap()).material)
        .unwrap();
    assert_eq!(m1.uv1_scale, vec3(4.0, 4.0, 1.0));

    let m2 = tree
        .materials_3d
        .get(first_surface(&tree, tree.get_node_from(inst, "EmissiveOnly").unwrap()).material)
        .unwrap();
    assert_eq!(m2.uv1_scale, vec3(3.0, 5.0, 1.0));
}

#[test]
fn loads_8k_rgb_texture() {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};

    let pixels = vec![128u8; 8192 * 8192 * 3];
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::NoFilter)
        .write_image(&pixels, 8192, 8192, image::ExtendedColorType::Rgb8)
        .unwrap();

    let mut bin = Vec::new();
    let (pos_off, pos_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let img_off = bin.len();
    bin.extend_from_slice(&png);
    let img_len = png.len();

    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"name": "Big", "mesh": 0}}],
            "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}}],
            "materials": [{{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}}],
            "textures": [{{"source": 0}}],
            "images": [{{"bufferView": 1, "mimeType": "image/png"}}],
            "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}],
            "bufferViews": [
                {{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}},
                {{"buffer": 0, "byteOffset": {img_off}, "byteLength": {img_len}}}
            ],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
        bin.len()
    );
    let glb = make_glb(&json, Some(&bin), &[]);
    let model = Gltf::parse(&glb, "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    let surf = first_surface(&tree, tree.get_node_from(inst, "Big").unwrap());
    let mat = tree.materials_3d.get(surf.material).unwrap();
    assert_ne!(mat.albedo_texture, TextureId::WHITE);
    assert_eq!(tree.textures.size(mat.albedo_texture), Some((8192, 8192)));
}

#[test]
fn skips_primitive_without_position_and_rejects_bad_position() {
    let json = r#"{
        "asset": {"version": "2.0"},
        "nodes": [{"name": "M", "mesh": 0}],
        "meshes": [{
            "primitives": [
                {"attributes": {"POSITION": 0}},
                {"attributes": {}}
            ]
        }],
        "accessors": [{"componentType": 5126, "count": 3, "type": "VEC3"}]
    }"#;
    let model = Gltf::parse(json.as_bytes(), "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    let mi = tree
        .mesh_instance_3d(tree.get_node_from(inst, "M").unwrap())
        .unwrap();
    let Mesh::Array(am) = tree.meshes.get(mi.mesh).unwrap() else {
        panic!("expected ArrayMesh");
    };
    assert_eq!(am.surfaces.len(), 1);

    let bad_index = r#"{
        "asset": {"version": "2.0"},
        "nodes": [{"name": "M", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 99}}]}],
        "accessors": [{"componentType": 5126, "count": 3, "type": "VEC3"}]
    }"#;
    assert!(Gltf::parse(bad_index.as_bytes(), "").is_err());

    let bad_type = r#"{
        "asset": {"version": "2.0"},
        "nodes": [{"name": "M", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": "nope"}}]}],
        "accessors": [{"componentType": 5126, "count": 3, "type": "VEC3"}]
    }"#;
    assert!(Gltf::parse(bad_type.as_bytes(), "").is_err());
}

#[test]
fn non_ascii_uri_does_not_panic() {
    let dir = std::env::temp_dir().join(format!("rge_gltf_utf8_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut bin = Vec::new();
    let (pos_off, pos_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let bin_path = dir.join("ağaç.bin");
    std::fs::write(&bin_path, &bin).unwrap();

    let png = encode_png(2, 2, vec![255; 16]);
    let img_path = dir.join("ağaç.png");
    std::fs::write(&img_path, &png).unwrap();

    let gltf_path = dir.join("tree.gltf");
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"name": "Tree", "mesh": 0}}],
            "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}}],
            "materials": [{{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}}],
            "textures": [{{"source": 0}}],
            "images": [{{"uri": "ağaç.png"}}],
            "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}],
            "bufferViews": [{{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}}],
            "buffers": [{{"byteLength": {}, "uri": "ağaç.bin"}}]
        }}"#,
        bin.len()
    );
    std::fs::write(&gltf_path, &json).unwrap();

    let model = Gltf::load(&gltf_path).unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    let surf = first_surface(&tree, tree.get_node_from(inst, "Tree").unwrap());
    let mat = tree.materials_3d.get(surf.material).unwrap();
    assert_eq!(tree.textures.size(mat.albedo_texture), Some((2, 2)));

    #[cfg(feature = "scene")]
    {
        let scene =
            rge_core::PackedScene::parse(r#"(name: "A", instance: "tree.gltf")"#, &dir).unwrap();
        let deps = scene.dependencies();
        assert!(deps.contains(&gltf_path));
        assert!(deps.contains(&bin_path));
        assert!(deps.contains(&img_path));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn many_unnamed_sibling_nodes_are_named_linearly() {
    let n = 10_000usize;
    let nodes = vec!["{}"; n].join(",");
    let json = format!(r#"{{"asset": {{"version": "2.0"}}, "nodes": [{nodes}]}}"#);
    let start = std::time::Instant::now();
    let model = Gltf::parse(json.as_bytes(), "").unwrap();
    assert!(
        start.elapsed() < std::time::Duration::from_secs(2),
        "naming {n} siblings took too long: {:?}",
        start.elapsed()
    );
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    assert_eq!(tree.node(inst).unwrap().children().len(), n);
    assert!(tree.get_node_from(inst, "Node").is_some());
    assert!(tree.get_node_from(inst, "Node2").is_some());
    assert!(tree.get_node_from(inst, "Node10000").is_some());

    // Explicit "Node2" collides properly with unnamed siblings.
    let mix = r#"{
        "asset": {"version": "2.0"},
        "nodes": [{"name": "Node"}, {"name": "Node2"}, {}, {}]
    }"#;
    let model2 = Gltf::parse(mix.as_bytes(), "").unwrap();
    let inst2 = add_gltf(&mut tree, root, &model2);
    let names: Vec<String> = tree
        .node(inst2)
        .unwrap()
        .children()
        .iter()
        .map(|&c| tree.node(c).unwrap().name.clone())
        .collect();
    assert_eq!(names, vec!["Node", "Node2", "Node3", "Node4"]);
}

#[test]
fn deduplicates_images_and_skips_unused_images() {
    // 1. 30 images entries pointing to the same 4096x4096 bufferView:
    //    30 * 64 MiB = 1.92 GiB > 1 GiB, yet decodes only once (64 MiB) and shares one TextureId.
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let pixels = vec![200u8; 4096 * 4096];
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::NoFilter)
        .write_image(&pixels, 4096, 4096, image::ExtendedColorType::L8)
        .unwrap();

    // Also include an unused 20000x20000 header-only PNG (1.6 GiB if decoded) that must be skipped.
    let mut bin = Vec::new();
    let (pos_off, pos_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let img_off = bin.len();
    bin.extend_from_slice(&png);
    let img_len = png.len();

    let count = 30usize;
    let nodes: Vec<String> = (0..count)
        .map(|i| format!(r#"{{"name":"N{i}","mesh":{i}}}"#))
        .collect();
    let meshes: Vec<String> = (0..count)
        .map(|i| format!(r#"{{"primitives":[{{"attributes":{{"POSITION":0}},"material":{i}}}]}}"#))
        .collect();
    let mut materials: Vec<String> = (0..count)
        .map(|i| format!(r#"{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":{i}}}}}}}"#))
        .collect();
    // Material 30 is unused and points to texture 30 / image 30 (corrupt data URI).
    materials.push(r#"{"pbrMetallicRoughness":{"baseColorTexture":{"index":30}}}"#.into());
    let mut textures: Vec<String> = (0..count).map(|i| format!(r#"{{"source":{i}}}"#)).collect();
    textures.push(r#"{"source":30}"#.into());
    let mut images: Vec<String> = (0..count)
        .map(|_| r#"{"bufferView":1,"mimeType":"image/png"}"#.to_string())
        .collect();
    images.push(r#"{"uri":"data:image/png;base64,bm90IGEgcG5n"}"#.into());

    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{}],
            "meshes": [{}],
            "materials": [{}],
            "textures": [{}],
            "images": [{}],
            "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}],
            "bufferViews": [
                {{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}},
                {{"buffer": 0, "byteOffset": {img_off}, "byteLength": {img_len}}}
            ],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
        nodes.join(","),
        meshes.join(","),
        materials.join(","),
        textures.join(","),
        images.join(","),
        bin.len()
    );

    let glb = make_glb(&json, Some(&bin), &[]);
    let model = Gltf::parse(&glb, "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let inst = add_gltf(&mut tree, root, &model);
    let first_tex = tree
        .materials_3d
        .get(first_surface(&tree, tree.get_node_from(inst, "N0").unwrap()).material)
        .unwrap()
        .albedo_texture;
    assert_ne!(first_tex, TextureId::WHITE);
    assert_eq!(tree.textures.size(first_tex), Some((4096, 4096)));
    for i in 1..count {
        let tex = tree
            .materials_3d
            .get(first_surface(&tree, tree.get_node_from(inst, &format!("N{i}")).unwrap()).material)
            .unwrap()
            .albedo_texture;
        assert_eq!(
            tex, first_tex,
            "duplicate bufferView image should share one texture"
        );
    }

    // 2. Two images entries naming the same external file share one decoded texture.
    let dir = std::env::temp_dir().join(format!("rge_gltf_dedup_file_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shared.png"), encode_png(2, 2, vec![255; 16])).unwrap();
    let ext_json = r#"{
        "asset": {"version": "2.0"},
        "nodes": [{"name": "A", "mesh": 0}, {"name": "B", "mesh": 1}],
        "meshes": [
            {"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]},
            {"primitives": [{"attributes": {"POSITION": 0}, "material": 1}]}
        ],
        "materials": [
            {"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}},
            {"pbrMetallicRoughness": {"baseColorTexture": {"index": 1}}}
        ],
        "textures": [{"source": 0}, {"source": 1}],
        "images": [{"uri": "shared.png"}, {"uri": "./shared.png"}],
        "accessors": [{"componentType": 5126, "count": 3, "type": "VEC3"}]
    }"#;
    let model2 = Gltf::parse(ext_json.as_bytes(), &dir).unwrap();
    let inst2 = add_gltf(&mut tree, root, &model2);
    let ta = tree
        .materials_3d
        .get(first_surface(&tree, tree.get_node_from(inst2, "A").unwrap()).material)
        .unwrap()
        .albedo_texture;
    let tb = tree
        .materials_3d
        .get(first_surface(&tree, tree.get_node_from(inst2, "B").unwrap()).material)
        .unwrap()
        .albedo_texture;
    assert_ne!(ta, TextureId::WHITE);
    assert_eq!(ta, tb);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "scene")]
#[test]
fn scene_dependencies_reads_only_json_and_keeps_missing_bin() {
    let dir = std::env::temp_dir().join(format!("rge_gltf_missing_bin_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut bin = Vec::new();
    let (pos_off, pos_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let gltf_path = dir.join("deneme.gltf");
    let bin_path = dir.join("deneme.bin");
    let img_path = dir.join("tex.png");
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"name": "M", "mesh": 0}}],
            "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}}],
            "materials": [{{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}}],
            "textures": [{{"source": 0}}],
            "images": [{{"uri": "tex.png"}}],
            "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}],
            "bufferViews": [{{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}}],
            "buffers": [{{"byteLength": {}, "uri": "deneme.bin"}}]
        }}"#,
        bin.len()
    );
    std::fs::write(&gltf_path, &json).unwrap();

    let scene =
        rge_core::PackedScene::parse(r#"(name: "Level", instance: "deneme.gltf")"#, &dir).unwrap();

    // While deneme.bin is missing, dependencies() still includes it.
    let deps = scene.dependencies();
    assert!(deps.contains(&gltf_path), "{deps:?}");
    assert!(deps.contains(&bin_path), "{deps:?}");
    assert!(deps.contains(&img_path), "{deps:?}");

    let mut watcher = rge_core::FileWatcher::new(deps.clone());
    assert!(watcher.check_now().is_empty());

    // Writing the missing deneme.bin is noticed by FileWatcher and loading succeeds.
    std::fs::write(&bin_path, &bin).unwrap();
    let changed = watcher.check_now();
    assert_eq!(changed, vec![bin_path.clone()]);

    let mut tree = SceneTree::new();
    let root = tree.root();
    assert!(tree.instantiate_scene(root, &scene).is_ok());

    // Half-written deneme.bin also stays in dependencies().
    std::fs::write(&bin_path, [0u8; 4]).unwrap();
    assert!(scene.dependencies().contains(&bin_path));

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "scene")]
#[test]
fn scene_caches_gltf_and_reloads_when_files_change_even_within_one_second() {
    use std::time::{Duration, SystemTime};

    let dir = std::env::temp_dir().join(format!("rge_gltf_same_sec_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let glb_path = dir.join("prop.glb");

    let build_glb = |r: f32| {
        let mut bin = Vec::new();
        let (pos_off, pos_len) =
            push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        let json = format!(
            r#"{{
                "asset": {{"version": "2.0"}},
                "nodes": [{{"name": "M", "mesh": 0}}],
                "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}}],
                "materials": [{{"pbrMetallicRoughness": {{"baseColorFactor": [{r:.3}, 0.0, 0.0, 1.0]}}}}],
                "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}],
                "bufferViews": [{{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}}],
                "buffers": [{{"byteLength": {}}}]
            }}"#,
            bin.len()
        );
        make_glb(&json, Some(&bin), &[])
    };

    let red_of = |tree: &SceneTree, inst: NodeId| {
        let child = tree.get_node_from(inst, "M").unwrap();
        let mat = tree.active_material_3d(child, 0);
        tree.materials_3d.get(mat).unwrap().albedo_color.to_linear()[0]
    };

    let scene = rge_core::PackedScene::parse(r#"(name: "A", instance: "prop.glb")"#, &dir).unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();

    // 1. Old file (> 2s) is cached and reused.
    let bytes_a = build_glb(0.200);
    let bytes_b = build_glb(0.800);
    assert_eq!(bytes_a.len(), bytes_b.len());

    std::fs::write(&glb_path, &bytes_a).unwrap();
    let f = std::fs::File::options()
        .write(true)
        .open(&glb_path)
        .unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(60))
        .unwrap();
    let n1 = tree.instantiate_scene(root, &scene).unwrap();
    assert!((red_of(&tree, n1) - 0.2).abs() < 1e-3);

    // 2. Two writes within one second with the exact same mtime and byte length both show up.
    let now = SystemTime::now();
    std::fs::write(&glb_path, &bytes_b).unwrap();
    let f = std::fs::File::options()
        .write(true)
        .open(&glb_path)
        .unwrap();
    f.set_modified(now).unwrap();
    let n2 = tree.instantiate_scene(root, &scene).unwrap();
    assert!((red_of(&tree, n2) - 0.8).abs() < 1e-3);

    std::fs::write(&glb_path, &bytes_a).unwrap();
    let f = std::fs::File::options()
        .write(true)
        .open(&glb_path)
        .unwrap();
    f.set_modified(now).unwrap();
    let n3 = tree.instantiate_scene(root, &scene).unwrap();
    assert!(
        (red_of(&tree, n3) - 0.2).abs() < 1e-3,
        "fresh file written twice in one second must not serve stale cache"
    );

    // 3. user:// file changes are picked up immediately too.
    rge_core::fs::write("user://gltf_cache_test/prop.glb", &bytes_a).unwrap();
    let user_scene = rge_core::PackedScene::parse(
        r#"(name: "U", instance: "prop.glb")"#,
        Path::new("user://gltf_cache_test"),
    )
    .unwrap();
    let u1 = tree.instantiate_scene(root, &user_scene).unwrap();
    assert!((red_of(&tree, u1) - 0.2).abs() < 1e-3);
    rge_core::fs::write("user://gltf_cache_test/prop.glb", &bytes_b).unwrap();
    let u2 = tree.instantiate_scene(root, &user_scene).unwrap();
    assert!((red_of(&tree, u2) - 0.8).abs() < 1e-3);
    let _ = rge_core::fs::remove("user://gltf_cache_test/prop.glb");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mutated_gltf_material_and_mesh_reset_after_nodes_are_freed() {
    // 1. Explicit material & mesh mutation.
    let mut bin = Vec::new();
    let (pos_off, pos_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"name": "M", "mesh": 0}}, {{"name": "Def", "mesh": 1}}],
            "meshes": [
                {{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}},
                {{"primitives": [{{"attributes": {{"POSITION": 0}}}}]}}
            ],
            "materials": [{{"pbrMetallicRoughness": {{"baseColorFactor": [1, 1, 1, 1]}}}}],
            "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}],
            "bufferViews": [{{"buffer": 0, "byteOffset": {pos_off}, "byteLength": {pos_len}}}],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
        bin.len()
    );
    let glb = make_glb(&json, Some(&bin), &[]);
    let model = Gltf::parse(&glb, "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();

    let inst1 = add_gltf(&mut tree, root, &model);
    let m_node1 = tree.get_node_from(inst1, "M").unwrap();
    let def_node1 = tree.get_node_from(inst1, "Def").unwrap();
    let mat1 = tree.active_material_3d(m_node1, 0);
    let def_mat1 = tree.active_material_3d(def_node1, 0);
    let mesh1 = tree.mesh_instance_3d(m_node1).unwrap().mesh;

    // Mutate explicit material, default material, and mesh.
    let magenta = Color::rgb(1.0, 0.0, 1.0);
    tree.materials_3d.get_mut(mat1).unwrap().albedo_color = magenta;
    tree.materials_3d.get_mut(def_mat1).unwrap().albedo_color = magenta;
    if let Some(Mesh::Array(am)) = tree.meshes.get_mut(mesh1) {
        am.surfaces[0].vertices[0] = vec3(9.0, 9.0, 9.0);
    }

    // While inst1 is alive, a second instance shares the mutated resources.
    let inst2 = add_gltf(&mut tree, root, &model);
    let m_node2 = tree.get_node_from(inst2, "M").unwrap();
    let def_node2 = tree.get_node_from(inst2, "Def").unwrap();
    assert_eq!(tree.active_material_3d(m_node2, 0), mat1);
    assert_eq!(tree.active_material_3d(def_node2, 0), def_mat1);
    assert_eq!(tree.mesh_instance_3d(m_node2).unwrap().mesh, mesh1);

    // Free all instances and take a step (without calling remove_unused_resources_3d).
    tree.queue_free(inst1);
    tree.queue_free(inst2);
    tree.process_step(0.016);

    // Instancing again must return fresh original materials and mesh.
    let inst3 = add_gltf(&mut tree, root, &model);
    let m_node3 = tree.get_node_from(inst3, "M").unwrap();
    let def_node3 = tree.get_node_from(inst3, "Def").unwrap();
    let mat3 = tree.active_material_3d(m_node3, 0);
    let def_mat3 = tree.active_material_3d(def_node3, 0);
    let mesh3 = tree.mesh_instance_3d(m_node3).unwrap().mesh;
    assert_ne!(mat3, mat1);
    assert_ne!(def_mat3, def_mat1);
    assert_ne!(mesh3, mesh1);
    assert_eq!(
        tree.materials_3d.get(mat3).unwrap().albedo_color,
        Color::WHITE
    );
    assert_eq!(
        tree.materials_3d.get(def_mat3).unwrap().albedo_color,
        Color::WHITE
    );
    assert_eq!(
        first_surface(&tree, m_node3).vertices[0],
        vec3(0.0, 0.0, 0.0)
    );
}

#[test]
fn a_changed_mesh_stays_shared_when_its_old_material_was_changed_too() {
    let model = Gltf::parse(&minimal_triangle_glb(), "").unwrap();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let mesh_of = |tree: &SceneTree, instance: NodeId| {
        let node = tree.get_node_from(instance, "Tri").unwrap();
        (node, tree.mesh_instance_3d(node).unwrap().mesh)
    };
    let first = add_gltf(&mut tree, root, &model);
    let (node, mesh) = mesh_of(&tree, first);
    let old = tree.active_material_3d(node, 0);
    tree.materials_3d.get_mut(old).unwrap().roughness = 0.1;
    let red = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::RED,
        ..StandardMaterial3D::default()
    });
    let Some(Mesh::Array(array)) = tree.meshes.get_mut(mesh) else {
        panic!("not an ArrayMesh");
    };
    array.surfaces[0].material = red;

    // The first one still shows the changed mesh.
    let second = add_gltf(&mut tree, root, &model);
    let (node, shared) = mesh_of(&tree, second);
    assert_eq!(shared, mesh);
    assert_eq!(tree.active_material_3d(node, 0), red);

    // Without a node that shows it, the model is as in its file again.
    tree.queue_free(first);
    tree.queue_free(second);
    tree.process_step(0.016);
    let third = add_gltf(&mut tree, root, &model);
    let (node, fresh) = mesh_of(&tree, third);
    assert_ne!(fresh, mesh);
    let material = tree.active_material_3d(node, 0);
    assert_ne!(material, red);
    assert_eq!(tree.materials_3d.get(material).unwrap().roughness, 1.0);
}

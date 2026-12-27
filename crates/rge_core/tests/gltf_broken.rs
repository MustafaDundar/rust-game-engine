//! Broken, truncated, and randomly corrupted glTF / GLB inputs must never panic
//! or make huge allocations.
#![cfg(feature = "gltf")]

use std::io::Cursor;

use rge_core::Gltf;
use rge_core::prelude::*;

fn make_sample_glb() -> (String, Vec<u8>) {
    let mut bin = Vec::new();
    for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    let idx_off = bin.len();
    for i in [0u16, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let img_off = bin.len();
    let img = image::RgbaImage::from_raw(1, 1, vec![255, 128, 64, 255]).unwrap();
    let mut png = Vec::new();
    img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    bin.extend_from_slice(&png);
    let img_len = png.len();

    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "scenes": [{{"nodes": [0]}}],
            "nodes": [{{"name": "Root", "mesh": 0, "translation": [1, 2, 3]}}],
            "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "indices": 1, "material": 0}}]}}],
            "materials": [{{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}}],
            "textures": [{{"source": 0}}],
            "images": [{{"bufferView": 2, "mimeType": "image/png"}}],
            "accessors": [
                {{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
                {{"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}}
            ],
            "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                {{"buffer": 0, "byteOffset": {idx_off}, "byteLength": 6}},
                {{"buffer": 0, "byteOffset": {img_off}, "byteLength": {img_len}}}
            ],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
        bin.len()
    );

    let mut json_padded = json.as_bytes().to_vec();
    while !json_padded.len().is_multiple_of(4) {
        json_padded.push(b' ');
    }
    let mut bin_padded = bin;
    while !bin_padded.len().is_multiple_of(4) {
        bin_padded.push(0);
    }
    let total = 12 + 8 + json_padded.len() + 8 + bin_padded.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json_padded.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_padded);
    glb.extend_from_slice(&(bin_padded.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin_padded);

    (json, glb)
}

#[test]
fn truncated_at_every_byte_never_panics() {
    let (json, glb) = make_sample_glb();
    assert!(Gltf::parse(&glb, "").is_ok());

    for len in 0..glb.len() {
        let _ = Gltf::parse(&glb[..len], "");
    }
    let json_bytes = json.as_bytes();
    for len in 0..json_bytes.len() {
        let _ = Gltf::parse(&json_bytes[..len], "");
    }
}

#[test]
fn random_mutations_with_fixed_seed_never_panic() {
    let (_json, glb) = make_sample_glb();
    let mut seed: u64 = 0x5EED_CAFE_BABE_1234;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    for _ in 0..400 {
        let mut mutated = glb.clone();
        let edits = (next() % 6 + 1) as usize;
        for _ in 0..edits {
            let idx = (next() as usize) % mutated.len();
            mutated[idx] = (next() & 0xff) as u8;
        }
        if let Ok(model) = Gltf::parse(&mutated, "") {
            let mut tree = SceneTree::new();
            let root = tree.root();
            let node = model.instantiate(&mut tree);
            let _ = tree.add_child(root, node);
        }
    }
}

#[test]
fn adversarial_json_and_overflow_inputs_are_rejected_safely() {
    let deep_arrays = format!("{}{}", "[".repeat(500), "]".repeat(500));
    let deep_objects = format!("{}{}", r#"{"a":"#.repeat(500), "}".repeat(500));

    let bad_inputs: &[&[u8]] = &[
        b"",
        b"   ",
        b"\xff\xfe\xfd",
        b"glTF",
        b"glTF\x02\x00\x00\x00\xff\xff\xff\xff",
        deep_arrays.as_bytes(),
        deep_objects.as_bytes(),
        // Huge bufferless accessor count (must not reserve gigabytes!)
        br#"{"asset":{"version":"2.0"},"nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"componentType":5126,"count":999999999,"type":"VEC3"}]}"#,
        // Huge byteOffset overflow
        br#"{"asset":{"version":"2.0"},"accessors":[{"bufferView":0,"byteOffset":9007199254740991,"componentType":5126,"count":10,"type":"VEC3"}],"bufferViews":[{"buffer":0,"byteLength":12}],"buffers":[{"byteLength":12,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAA"}]}"#,
        // Zero byteStride
        br#"{"asset":{"version":"2.0"},"bufferViews":[{"buffer":0,"byteLength":12,"byteStride":0}],"buffers":[{"byteLength":12,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAA"}]}"#,
        // byteStride smaller than element size (VEC3 f32 = 12 bytes, stride = 4)
        br#"{"asset":{"version":"2.0"},"accessors":[{"bufferView":0,"componentType":5126,"count":1,"type":"VEC3"}],"bufferViews":[{"buffer":0,"byteLength":12,"byteStride":4}],"buffers":[{"byteLength":12,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAA"}]}"#,
        // Sparse count > accessor count
        br#"{"asset":{"version":"2.0"},"accessors":[{"componentType":5126,"count":2,"type":"VEC3","sparse":{"count":5,"indices":{"bufferView":0,"componentType":5121},"values":{"bufferView":0}}}],"bufferViews":[{"buffer":0,"byteLength":12}],"buffers":[{"byteLength":12,"uri":"data:application/octet-stream;base64,AAAAAAAAAAAAAAAA"}]}"#,
        // Invalid JSON numbers & strings
        br#"{"asset":{"version":"2.0"},"scene":01}"#,
        br#"{"asset":{"version":"2.0","generator":"\uD800"}}"#,
        br#"{"asset":{"version":"2.0","generator":"\uDC00"}}"#,
        br#"{"asset":{"version":"2.0"}} trailing"#,
        // glTF version 1.0
        br#"{"asset":{"version":"1.0"}}"#,
        // glTF minVersion 2.1
        br#"{"asset":{"version":"2.0","minVersion":"2.1"}}"#,
        // Both matrix and TRS on a node
        br#"{"asset":{"version":"2.0"},"nodes":[{"matrix":[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1],"translation":[1,0,0]}]}"#,
        // Non-finite POSITION (NaN encoded in base64: 00 00 c0 7f repeated)
        br#"{"asset":{"version":"2.0"},"nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"bufferView":0,"componentType":5126,"count":1,"type":"VEC3"}],"bufferViews":[{"buffer":0,"byteLength":12}],"buffers":[{"byteLength":12,"uri":"data:application/octet-stream;base64,AADAf5AAwH+QAMB/"}]}"#,
        // Bad base64
        br#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":3,"uri":"data:application/octet-stream;base64,!!!"}]}"#,
    ];

    for (i, input) in bad_inputs.iter().enumerate() {
        assert!(
            Gltf::parse(input, "").is_err(),
            "case {i} unexpectedly succeeded"
        );
    }
}

#[test]
fn rejects_excessive_total_vertices_and_indices_quickly() {
    // 60 primitives sharing two bufferless accessors of 1,048,575 elements each:
    // exceeds the 64 Mi total vertices+indices budget without allocating gigabytes.
    let prims = vec![r#"{"attributes":{"POSITION":0,"COLOR_0":1}}"#; 60].join(",");
    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"mesh": 0}}],
            "meshes": [{{"primitives": [{prims}]}}],
            "accessors": [
                {{"componentType": 5126, "count": 1048575, "type": "VEC3"}},
                {{"componentType": 5126, "count": 1048575, "type": "VEC4"}}
            ]
        }}"#
    );
    let start = std::time::Instant::now();
    let err = Gltf::parse(json.as_bytes(), "").unwrap_err();
    assert!(
        start.elapsed() < std::time::Duration::from_secs(1),
        "budget rejection took too long: {:?}",
        start.elapsed()
    );
    assert!(err.message.contains("limit"), "{err}");

    // 1,000 primitives (tiny file) also rejected instantaneously.
    let prims_1000 = vec![r#"{"attributes":{"POSITION":0}}"#; 1000].join(",");
    let json_1000 = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "meshes": [{{"primitives": [{prims_1000}]}}],
            "accessors": [{{"componentType": 5126, "count": 1048575, "type": "VEC3"}}]
        }}"#
    );
    let start2 = std::time::Instant::now();
    assert!(Gltf::parse(json_1000.as_bytes(), "").is_err());
    assert!(start2.elapsed() < std::time::Duration::from_secs(1));
}

/// Builds a minimal valid PNG header with arbitrary dimensions (for testing pre-decode
/// budget rejection without allocating gigabytes of pixel data).
fn png_header_only(width: u32, height: u32) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]); // 8-bit grayscale
    push_chunk(&mut out, b"IHDR", &ihdr);
    push_chunk(&mut out, b"IDAT", &[]);
    push_chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn rejects_over_budget_image_before_decoding() {
    // 20000x20000 grayscale PNG -> 1.6 GiB RGBA (> 1 GiB model budget).
    let png = png_header_only(20_000, 20_000);
    let mut bin = Vec::new();
    for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    let pos_len = bin.len();
    let img_off = bin.len();
    bin.extend_from_slice(&png);
    let img_len = png.len();

    let json = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"name": "M", "mesh": 0}}],
            "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}}],
            "materials": [{{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}}],
            "textures": [{{"source": 0}}],
            "images": [{{"bufferView": 1, "mimeType": "image/png"}}],
            "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}}],
            "bufferViews": [
                {{"buffer": 0, "byteOffset": 0, "byteLength": {pos_len}}},
                {{"buffer": 0, "byteOffset": {img_off}, "byteLength": {img_len}}}
            ],
            "buffers": [{{"byteLength": {}}}]
        }}"#,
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

    let start = std::time::Instant::now();
    let model = Gltf::parse(&glb, "").unwrap();
    assert!(
        start.elapsed() < std::time::Duration::from_secs(1),
        "over-budget image rejection took too long: {:?}",
        start.elapsed()
    );

    let mut tree = SceneTree::new();
    let root = tree.root();
    let node = model.instantiate(&mut tree);
    let inst = tree.add_child(root, node);
    let m = tree.get_node_from(inst, "M").unwrap();
    let mat = tree.active_material_3d(m, 0);
    assert_eq!(
        tree.materials_3d.get(mat).unwrap().albedo_texture,
        TextureId::WHITE
    );
}

//! Verifies log messages emitted for ignored or unsupported glTF features.
#![cfg(feature = "gltf")]

use std::sync::Mutex;

use rge_core::Gltf;

static LOGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        LOGS.lock().unwrap().push(record.args().to_string());
    }

    fn flush(&self) {}
}

#[test]
fn logs_ignored_features_non_triangles_texcoord_rotation_and_bad_images() {
    let _ = log::set_logger(&Capture);
    log::set_max_level(log::LevelFilter::Warn);
    LOGS.lock().unwrap().clear();

    // Contains: skins, animations, cameras, KHR_lights_punctual,
    // points + lines primitives, texCoord != 0, KHR_texture_transform rotation,
    // and an unreadable image.
    let json = r#"{
        "asset": {"version": "2.0"},
        "extensionsUsed": ["KHR_lights_punctual", "KHR_texture_transform"],
        "extensions": {
            "KHR_lights_punctual": {
                "lights": [{"type": "point", "color": [1, 1, 1]}]
            }
        },
        "skins": [{"joints": [0]}],
        "animations": [{"channels": [], "samplers": []}],
        "cameras": [{"type": "perspective", "perspective": {"yfov": 0.7, "znear": 0.1}}],
        "nodes": [{"name": "N", "mesh": 0, "camera": 0}],
        "meshes": [{
            "primitives": [
                {"mode": 0, "attributes": {"POSITION": 0}},
                {"mode": 1, "attributes": {"POSITION": 0}},
                {"mode": 4, "attributes": {"POSITION": 0}, "material": 0}
            ]
        }],
        "materials": [{
            "pbrMetallicRoughness": {
                "baseColorTexture": {
                    "index": 0,
                    "extensions": {
                        "KHR_texture_transform": {"rotation": 0.5}
                    }
                },
                "metallicRoughnessTexture": {"index": 0, "texCoord": 1}
            }
        }],
        "textures": [{"source": 0}],
        "images": [{"uri": "data:image/png;base64,bm90IGEgcG5n"}],
        "accessors": [{"componentType": 5126, "count": 3, "type": "VEC3"}]
    }"#;

    let _model = Gltf::parse(json.as_bytes(), "").unwrap();
    let lines = LOGS.lock().unwrap().clone();

    let ignored_lines: Vec<_> = lines
        .iter()
        .filter(|l| {
            l.contains("skins")
                && l.contains("animations")
                && l.contains("cameras")
                && l.contains("lights")
        })
        .collect();
    assert_eq!(
        ignored_lines.len(),
        1,
        "expected one log line for ignored features: {lines:?}"
    );

    let prim_lines: Vec<_> = lines.iter().filter(|l| l.contains("point/line")).collect();
    assert_eq!(
        prim_lines.len(),
        1,
        "expected one log line for points/lines: {lines:?}"
    );

    assert!(
        lines.iter().any(|l| l.contains("texCoord")),
        "expected log for texCoord != 0: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("rotation")),
        "expected log for KHR_texture_transform rotation: {lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("image")),
        "expected log for unreadable image: {lines:?}"
    );

    // Additional warnings: missing POSITION, texture without source, differing KHR_texture_transform
    // (one warning per material), rotation on normalTexture, and packing a 3D model mesh.
    LOGS.lock().unwrap().clear();

    let mut png = Vec::new();
    image::RgbaImage::from_raw(1, 1, vec![255, 255, 255, 255])
        .unwrap()
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let b64 = {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in png.chunks(3) {
            let (b0, b1, b2) = (c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0));
            s.push(T[(b0 >> 2) as usize] as char);
            s.push(T[(((b0 & 3) << 4) | (b1 >> 4)) as usize] as char);
            s.push(if c.len() > 1 {
                T[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char
            } else {
                '='
            });
            s.push(if c.len() > 2 {
                T[(b2 & 0x3f) as usize] as char
            } else {
                '='
            });
        }
        s
    };

    let json2 = format!(
        r#"{{
            "asset": {{"version": "2.0"}},
            "nodes": [{{"name": "M", "mesh": 0}}, {{"name": "NoSrc", "mesh": 1}}],
            "meshes": [
                {{"primitives": [
                    {{"attributes": {{"POSITION": 0}}, "material": 0}},
                    {{"attributes": {{}}}}
                ]}},
                {{"primitives": [
                    {{"attributes": {{"POSITION": 0}}, "material": 1}}
                ]}}
            ],
            "materials": [
                {{
                    "pbrMetallicRoughness": {{
                        "baseColorTexture": {{
                            "index": 0,
                            "extensions": {{"KHR_texture_transform": {{"scale": [8, 8]}}}}
                        }},
                        "metallicRoughnessTexture": {{"index": 0}}
                    }},
                    "normalTexture": {{
                        "index": 0,
                        "extensions": {{"KHR_texture_transform": {{"scale": [4, 4], "rotation": 0.25}}}}
                    }}
                }},
                {{
                    "emissiveFactor": [1, 1, 1],
                    "emissiveTexture": {{"index": 1}}
                }}
            ],
            "textures": [{{"source": 0}}, {{}}],
            "images": [{{"uri": "data:image/png;base64,{b64}"}}],
            "accessors": [{{"componentType": 5126, "count": 3, "type": "VEC3"}}]
        }}"#
    );

    let _model2 = Gltf::parse(json2.as_bytes(), "").unwrap();
    let lines2 = LOGS.lock().unwrap().clone();

    let missing_pos: Vec<_> = lines2
        .iter()
        .filter(|l| l.contains("without POSITION"))
        .collect();
    assert_eq!(
        missing_pos.len(),
        1,
        "expected one missing POSITION warning: {lines2:?}"
    );

    let diff_transform: Vec<_> = lines2
        .iter()
        .filter(|l| l.contains("different KHR_texture_transform"))
        .collect();
    assert_eq!(
        diff_transform.len(),
        1,
        "expected exactly one differing KHR_texture_transform warning per material: {lines2:?}"
    );

    assert!(
        lines2
            .iter()
            .any(|l| l.contains("rotation") && l.contains("normalTexture")),
        "expected rotation warning for normalTexture: {lines2:?}"
    );
    assert!(
        lines2.iter().any(|l| l.contains("no image source")),
        "expected warning for texture without source: {lines2:?}"
    );

    #[cfg(feature = "scene")]
    {
        LOGS.lock().unwrap().clear();
        let mut tree = rge_core::SceneTree::new();
        let root = tree.root();
        let node = _model2.instantiate(&mut tree);
        let inst = tree.add_child(root, node);
        let _packed = rge_core::PackedScene::pack(&tree, inst, "").unwrap();
        let pack_lines = LOGS.lock().unwrap().clone();
        assert!(
            pack_lines
                .iter()
                .any(|l| l.contains("3D model") && l.contains("instance")),
            "expected 3D model pack warning: {pack_lines:?}"
        );
        assert!(
            !pack_lines.iter().any(|l| l.contains("made by code")),
            "model mesh should not say 'made by code': {pack_lines:?}"
        );
    }
}

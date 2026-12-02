//! Materials: blend and light modes, shaders with parameters, inheritance.

use rge_core::prelude::*;
use rge_core::{BlendMode, LightMode, Material, MaterialId};

const FLASH: &str = "uniform flash: f32 = 0.0;
uniform tint: vec4<f32> = vec4(1.0, 1.0, 1.0, 1.0);

fn fragment(f: Fragment) -> vec4<f32> {
    let c = f.color * u.tint;
    return vec4(mix(c.rgb, vec3(1.0), u.flash), c.a);
}
";

#[test]
fn items_carry_their_material() {
    let mut tree = SceneTree::new();
    let glow = tree
        .materials
        .add(Material::canvas_item(BlendMode::Add, LightMode::Unshaded));
    let root = tree.root();
    tree.add_child(
        root,
        Node::rect("Parent", vec2(10.0, 10.0), Color::WHITE)
            .with_material(glow)
            .with_children([
                Node::rect("Own", vec2(5.0, 5.0), Color::WHITE),
                Node::rect("Inherits", vec2(5.0, 5.0), Color::WHITE).with_parent_material(true),
                Node::label("Text", "Hi", 16.0, Color::WHITE).with_parent_material(true),
            ]),
    );
    tree.process_step(0.25);
    let list = tree.draw_list();
    let materials: Vec<MaterialId> = list.items.iter().map(|i| i.material).collect();
    // Parent, own child (none), inheriting child, then the two glyphs of "Hi".
    assert_eq!(materials, [glow, MaterialId::NONE, glow, glow, glow]);
    let m = list.materials.get(glow).unwrap();
    assert_eq!(
        (m.blend_mode, m.light_mode),
        (BlendMode::Add, LightMode::Unshaded)
    );
    assert_eq!(list.time, 0.25);
}

#[test]
fn shader_parameters() {
    let mut tree = SceneTree::new();
    let shader = tree.materials.add_shader(FLASH).unwrap();
    let mat = tree.materials.add(Material::shader(shader));
    assert_eq!(
        tree.materials.get_shader_parameter(mat, "flash"),
        Some([0.0; 4])
    );
    tree.materials.set_shader_parameter(mat, "flash", 0.75);
    tree.materials
        .set_shader_parameter(mat, "tint", Color::rgb(1.0, 0.5, 0.0));
    let list = tree.draw_list();
    let block = list.materials.uniform_block(mat);
    assert_eq!(block[0], [0.75, 0.0, 0.0, 0.0]);
    assert_eq!(block[1], [1.0, 0.5, 0.0, 1.0]);
    // Bad shaders are refused with a reason.
    let err = tree
        .materials
        .add_shader("uniform x: bool;\nfn fragment(f: Fragment) -> vec4<f32> { return f.color; }");
    assert!(err.unwrap_err().contains("unsupported uniform type"));
}

#[cfg(feature = "scene")]
#[test]
fn materials_in_scene_files() {
    use rge_core::PackedScene;
    let dir = std::env::temp_dir().join("rge_material_scene");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("flash.wgsl"), FLASH).unwrap();
    let text = r#"(
        name: "Hero", type: "ColorRect", size: (16, 16),
        material: (shader: "flash.wgsl", params: {"flash": [0.5], "tint": [1, 0, 0, 1]}),
        children: [
            (name: "Glow", type: "Circle2D", radius: 8,
             material: (blend_mode: Add, light_mode: Unshaded)),
            (name: "Sword", type: "ColorRect", size: (4, 12), use_parent_material: true),
        ],
    )"#;
    let scene = PackedScene::parse(text, &dir).unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let hero = tree.add_child(root, node);
    let mat = tree.node(hero).unwrap().material;
    assert_eq!(
        tree.materials.get_shader_parameter(mat, "flash"),
        Some([0.5, 0.0, 0.0, 0.0])
    );
    let glow = tree.get_node_from(hero, "Glow").unwrap();
    let gm = tree
        .materials
        .get(tree.node(glow).unwrap().material)
        .unwrap();
    assert_eq!(gm.blend_mode, BlendMode::Add);
    let saved = PackedScene::pack(&tree, hero, &dir)
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "shader: \"flash.wgsl\"",
        "\"flash\": [",
        "blend_mode: Add",
        "light_mode: Unshaded",
        "use_parent_material: true",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
    assert!(scene.dependencies().contains(&dir.join("flash.wgsl")));
}

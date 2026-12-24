//! What the log says of 3D scenes that show less than their author expects.

use std::sync::Mutex;

use rge_core::ShadingMode;
use rge_core::prelude::*;

static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Keep;

impl log::Log for Keep {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        LOG.lock().unwrap().push(record.args().to_string());
    }

    fn flush(&self) {}
}

/// What two frames say.
fn draw(tree: &mut SceneTree) -> Vec<String> {
    tree.draw_list();
    tree.process_step(0.1);
    tree.draw_list();
    std::mem::take(&mut *LOG.lock().unwrap())
}

const CAMERA: &str = "3D nodes are only drawn with a Camera3D";
const LIGHT: &str = "the 3D scene has no light: add a DirectionalLight3D or a WorldEnvironment";
const SUNS: &str = "only the first visible DirectionalLight3D gives light";

/// One test, since there is one log.
#[test]
fn each_warning_comes_once() {
    log::set_logger(&Keep).unwrap();
    log::set_max_level(log::LevelFilter::Warn);

    let mut tree = SceneTree::new();
    let root = tree.root();
    let mesh = tree.meshes.add(BoxMesh::default());
    tree.add_child(root, Node::node3d("Empty"));
    assert!(draw(&mut tree).is_empty());
    let shown = tree.add_child(root, Node::mesh_instance_3d("Mesh", mesh));
    tree.disable_3d = true;
    assert!(draw(&mut tree).is_empty());
    tree.disable_3d = false;
    assert_eq!(draw(&mut tree), [CAMERA]);

    let glowing = tree.materials_3d.add(StandardMaterial3D {
        shading_mode: ShadingMode::Unshaded,
        ..Default::default()
    });
    tree.mesh_instance_3d_mut(shown).unwrap().material_override = glowing;
    tree.add_child(root, Node::camera_3d("Camera", Camera3D::default()));
    assert!(draw(&mut tree).is_empty(), "it needs no light");
    tree.debug.unshaded = true;
    tree.mesh_instance_3d_mut(shown).unwrap().material_override = Material3DId::NONE;
    assert!(draw(&mut tree).is_empty());
    tree.debug.unshaded = false;
    let world = Node::world_environment("World", Environment::default());
    let world = tree.add_child(root, world);
    assert!(
        draw(&mut tree).is_empty(),
        "it is as bright as the background"
    );
    tree.node_mut(world).unwrap().visible = false;
    assert_eq!(draw(&mut tree), [LIGHT]);

    for _ in 0..3 {
        let light = DirectionalLight3D::default();
        let sun = tree.add_child(root, Node::directional_light_3d("Sun", light));
        let expected = if tree.get_node("Sun2") == Some(sun) {
            &[SUNS][..]
        } else {
            &[]
        };
        assert_eq!(draw(&mut tree), expected);
    }

    // Once for each version of a mesh, whatever is drawn.
    let wrong = MeshSurface {
        vertices: vec![Vec3::ZERO; 4],
        ..Default::default()
    };
    let wrong = tree.meshes.add(ArrayMesh {
        surfaces: vec![wrong],
    });
    tree.mesh_instance_3d_mut(shown).unwrap().mesh = wrong;
    let log = draw(&mut tree);
    assert!(
        log.len() == 1 && log[0].starts_with("surface 0 of mesh 2 is not drawn"),
        "{log:?}"
    );
    tree.meshes.get_mut(wrong).unwrap();
    assert_eq!(draw(&mut tree).len(), 1);

    #[cfg(feature = "scene")]
    saving_names_each_node_that_loses_something();
}

#[cfg(feature = "scene")]
fn saving_names_each_node_that_loses_something() {
    let mut tree = SceneTree::new();
    let sail = tree.meshes.add(ArrayMesh::default());
    let painted = tree.textures.create_rgba(1, 1, vec![255; 4], true);
    let painted = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: painted,
        ..Default::default()
    });
    let cube = tree.meshes.add(BoxMesh {
        material: painted,
        ..Default::default()
    });
    let ball = tree.meshes.add(SphereMesh::default());
    let top = tree.add_child(tree.root(), Node::node3d("Top"));
    for node in [
        Node::mesh_instance_3d("A", sail),
        Node::mesh_instance_3d("B", sail),
        Node::mesh_instance_3d("C", cube),
        Node::mesh_instance_3d("D", cube),
        Node::mesh_instance_3d("E", ball).with_material_override(painted),
        Node::mesh_instance_3d("F", ball),
    ] {
        tree.add_child(top, node);
    }
    rge_core::PackedScene::pack(&tree, top, "").unwrap();
    let log = std::mem::take(&mut *LOG.lock().unwrap());
    let mesh = |n| format!("pack: the mesh of '{n}' was made by code and will not be saved");
    let texture = |n| {
        format!(
            "pack: the albedo_texture in a material of '{n}' was not loaded from a file and will \
             not be saved"
        )
    };
    let expected = [
        mesh("A"),
        mesh("B"),
        texture("C"),
        texture("D"),
        texture("E"),
    ];
    assert_eq!(log, expected);
}

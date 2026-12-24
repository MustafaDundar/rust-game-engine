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
}

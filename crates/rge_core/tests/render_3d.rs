//! What a draw list says about 3D.

use std::sync::Arc;

use rge_core::prelude::*;
use rge_core::{
    Affine3A, AmbientLightSource, BackgroundMode, Batches3D, CanvasView, Counters, Frustum3D,
    Particles, RenderScene3D, ShadingMode, Transparency,
};

/// A camera at (0, 0, 10), and nothing to see.
fn empty() -> SceneTree {
    let mut tree = SceneTree::new();
    let camera =
        Node::camera_3d("Camera", Camera3D::default()).with_position_3d(vec3(0.0, 0.0, 10.0));
    tree.add_child(tree.root(), camera);
    tree
}

fn add(tree: &mut SceneTree, node: Node) -> NodeId {
    tree.add_child(tree.root(), node)
}

fn scene(tree: &mut SceneTree) -> RenderScene3D {
    tree.draw_list().scene_3d.expect("there is a camera")
}

fn cube(tree: &mut SceneTree) -> MeshId {
    tree.meshes.add(BoxMesh::default())
}

fn colored(tree: &mut SceneTree, color: Color) -> Material3DId {
    tree.materials_3d.add(StandardMaterial3D {
        albedo_color: color,
        ..Default::default()
    })
}

/// Where the instances are.
fn places(scene: &RenderScene3D) -> Vec<Vec3> {
    let instances = scene.world.instances.iter();
    instances.map(|i| i.transform.translation.into()).collect()
}

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-5
}

#[test]
fn without_a_camera_there_is_no_3d() {
    let mut tree = SceneTree::new();
    let mesh = cube(&mut tree);
    add(&mut tree, Node::mesh_instance_3d("Mesh", mesh));
    assert!(tree.draw_list().scene_3d.is_none());
    // Without an update in between.
    let camera = add(&mut tree, Node::camera_3d("Camera", Camera3D::default()));
    assert_eq!(scene(&mut tree).world.instances.len(), 1);
    tree.disable_3d = true;
    assert!(tree.draw_list().scene_3d.is_none());
    tree.disable_3d = false;
    assert_eq!(scene(&mut tree).world.instances[0].mesh, mesh);
    tree.queue_free(camera);
    tree.process_step(0.0);
    assert!(tree.draw_list().scene_3d.is_none());
    // A node that was something else a moment ago.
    let other = add(&mut tree, Node::node2d("Other"));
    tree.process_step(0.0);
    tree.node_mut(other).unwrap().kind = NodeKind::Camera3D(Camera3D::default());
    assert_eq!(scene(&mut tree).world.instances.len(), 1);
    let mut alone = SceneTree::new();
    let other = add(&mut alone, Node::node2d("Other"));
    alone.process_step(0.0);
    alone.node_mut(other).unwrap().kind = NodeKind::Camera3D(Camera3D::default());
    assert!(scene(&mut alone).world.instances.is_empty());
}

#[test]
fn only_what_is_visible_is_drawn() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let parent = add(&mut tree, Node::node3d("Parent"));
    let at = |x: f32| Node::mesh_instance_3d("Mesh", mesh).with_position_3d(vec3(x, 0.0, 0.0));
    let first = tree.add_child(parent, at(1.0));
    let below = tree.add_child(first, at(1.0));
    add(&mut tree, at(3.0));
    add(&mut tree, Node::mesh_instance_3d("Nothing", MeshId::NONE));
    let x =
        |tree: &mut SceneTree| -> Vec<f32> { places(&scene(tree)).iter().map(|p| p.x).collect() };
    assert_eq!(x(&mut tree), [1.0, 2.0, 3.0]);
    tree.node_mut(parent).unwrap().visible = false;
    assert_eq!(x(&mut tree), [3.0]);
    tree.node_mut(parent).unwrap().visible = true;
    tree.node_mut(below).unwrap().visible = false;
    assert_eq!(x(&mut tree), [1.0, 3.0]);
    // Until the end of the frame it is still there, but not seen.
    tree.queue_free(parent);
    assert!(tree.is_alive(first));
    assert_eq!(x(&mut tree), [3.0]);
}

#[test]
fn the_first_visible_light_and_environment_count() {
    let mut tree = empty();
    tree.clear_color = Color::rgb(0.5, 0.5, 0.5);
    let grey = Vec3::splat(tree.clear_color.to_linear()[0]);
    let s = scene(&mut tree);
    assert_eq!((s.background, s.ambient, s.sun), (grey, Vec3::ZERO, None));

    let hidden = Node::node3d("Hidden").with_visible(false).with_children([
        Node::directional_light_3d("Sun", DirectionalLight3D::default()),
        Node::world_environment("World", Environment::default()),
    ]);
    let hidden = add(&mut tree, hidden);
    let light = DirectionalLight3D {
        light_color: Color::rgb(1.0, 0.5, 0.0),
        light_energy: 0.5,
    };
    // Straight down.
    let sun = Node::directional_light_3d("Sun", light)
        .with_rotation_degrees_3d(vec3(-90.0, 0.0, 0.0))
        .with_position_3d(vec3(9.0, 9.0, 9.0));
    let sun = add(&mut tree, sun);
    let environment = Environment {
        background_mode: BackgroundMode::Color,
        background_color: Color::RED,
        ambient_light_color: Color::rgb(0.0, 0.5, 0.0),
        ambient_light_energy: 2.0,
        ..Default::default()
    };
    let world = add(&mut tree, Node::world_environment("World", environment));
    add(
        &mut tree,
        Node::directional_light_3d("Moon", DirectionalLight3D::default()),
    );
    add(
        &mut tree,
        Node::world_environment("Other", Environment::default()),
    );

    let s = scene(&mut tree);
    let got = s.sun.unwrap();
    assert!(near(got.toward, Vec3::Y), "to the light: {}", got.toward);
    // The energy comes after the way into linear space.
    assert!(near(got.light, vec3(0.5, grey.x / 2.0, 0.0)));
    assert_eq!(s.background, vec3(1.0, 0.0, 0.0));
    assert_eq!(s.ambient, s.background);
    let mut ambient = |source, energy| {
        let e = tree.environment_mut(world).unwrap();
        e.ambient_light_source = source;
        e.ambient_light_energy = energy;
        scene(&mut tree).ambient
    };
    let green = vec3(0.0, grey.x * 2.0, 0.0);
    assert!(near(ambient(AmbientLightSource::Color, 2.0), green));
    assert_eq!(ambient(AmbientLightSource::Disabled, 2.0), Vec3::ZERO);
    assert_eq!(ambient(AmbientLightSource::Color, -1.0), Vec3::ZERO);
    assert_eq!(ambient(AmbientLightSource::Color, f32::NAN), Vec3::ZERO);

    tree.directional_light_3d_mut(sun).unwrap().light_energy = f32::INFINITY;
    assert_eq!(scene(&mut tree).sun.unwrap().light, Vec3::ZERO);
    tree.transform_3d_mut(sun).unwrap().rotation.x = f32::NAN;
    assert!(scene(&mut tree).sun.unwrap().toward.is_normalized());
    // Now the hidden ones are first.
    tree.node_mut(hidden).unwrap().visible = true;
    let s = scene(&mut tree);
    let got = s.sun.unwrap();
    assert!(near(got.toward, Vec3::Z) && near(got.light, Vec3::ONE));
    assert_eq!((s.background, s.ambient), (grey, grey));
    tree.debug.unshaded = true;
    assert!(!s.unshaded && scene(&mut tree).unshaded);
}

#[test]
fn numbers_tell_what_changed() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let red = colored(&mut tree, Color::RED);
    let node = Node::mesh_instance_3d("Mesh", mesh).with_material_override(red);
    let id = add(&mut tree, node);
    tree.process_step(0.1);
    let mut last = scene(&mut tree);
    // Whether the revision and the layout are other ones than before.
    let mut changed = |tree: &mut SceneTree| {
        let now = scene(tree);
        let (a, b) = (&last.world, &now.world);
        let changed = (a.revision != b.revision, a.layout != b.layout);
        assert_eq!(!changed.0, Arc::ptr_eq(a, b));
        last = now;
        changed
    };
    assert_eq!(changed(&mut tree), (false, false));
    tree.process_step(0.1);
    assert_eq!(changed(&mut tree), (false, false));
    tree.transform_3d_mut(id).unwrap().position.x = 1.0;
    assert_eq!(changed(&mut tree), (true, false));
    tree.process_step(0.1);
    assert_eq!(changed(&mut tree), (false, false));
    // The camera and the light are not part of the world.
    let camera = tree.current_camera_3d().unwrap();
    tree.transform_3d_mut(camera).unwrap().position.x = 1.0;
    add(
        &mut tree,
        Node::directional_light_3d("Sun", DirectionalLight3D::default()),
    );
    assert_eq!(changed(&mut tree), (false, false));

    // A color changes no order; what decides about it does.
    tree.materials_3d.get_mut(red).unwrap().albedo_color = Color::GREEN;
    assert_eq!(changed(&mut tree), (true, false));
    tree.materials_3d.get_mut(red).unwrap().cull_mode = CullMode3D::Front;
    assert_eq!(changed(&mut tree), (true, true));
    tree.materials_3d.get_mut(red).unwrap().shading_mode = ShadingMode::Unshaded;
    assert_eq!(changed(&mut tree), (true, true));
    tree.materials_3d.get_mut(red).unwrap().transparency = Transparency::Alpha;
    assert_eq!(changed(&mut tree), (true, true));
    if let Some(Mesh::Box(m)) = tree.meshes.get_mut(mesh) {
        m.size.y = 3.0;
    }
    assert_eq!(changed(&mut tree), (true, true));
    tree.mesh_instance_3d_mut(id).unwrap().material_override = Material3DId::NONE;
    assert_eq!(changed(&mut tree), (true, true));
    tree.mesh_instance_3d_mut(id).unwrap().mesh = tree.meshes.duplicate(mesh);
    assert_eq!(changed(&mut tree), (true, true));
    tree.transform_3d_mut(id).unwrap().scale.x = -1.0;
    assert_eq!(changed(&mut tree), (true, true), "mirrored");
    let blue = colored(&mut tree, Color::BLUE);
    tree.mesh_instance_3d_mut(id).unwrap().material_override = blue;
    assert_eq!(changed(&mut tree), (true, true));
    tree.materials_3d.remove(blue);
    assert_eq!(changed(&mut tree), (true, true), "removed");
    // Nothing that is shown.
    let other = cube(&mut tree);
    assert_eq!(changed(&mut tree), (false, false));
    tree.meshes.remove(other);
    assert_eq!(changed(&mut tree), (false, false));

    // Changes while nothing is drawn.
    tree.disable_3d = true;
    tree.materials_3d.get_mut(red).unwrap().albedo_color = Color::BLUE;
    tree.draw_list();
    tree.disable_3d = false;
    assert_eq!(changed(&mut tree), (true, false));
    assert_eq!(last.world.materials[&red].1.albedo_color, Color::BLUE);
    let size = |m: MeshId| last.world.meshes[&m].data.surfaces[0].aabb.size;
    assert_eq!(size(mesh), vec3(1.0, 3.0, 1.0));
}

/// Another tree has the same small ids, but no version of the one is one of the
/// other.
#[test]
fn numbers_of_two_trees_are_never_the_same() {
    let worlds = [Color::RED, Color::BLUE].map(|color| {
        let mut tree = empty();
        let mesh = cube(&mut tree);
        let material = colored(&mut tree, color);
        let node = Node::mesh_instance_3d("Mesh", mesh).with_material_override(material);
        add(&mut tree, node);
        (scene(&mut tree).world, mesh, material)
    });
    let [(a, mesh, material), (b, mesh_b, material_b)] = worlds;
    assert_eq!((mesh, material), (mesh_b, material_b));
    assert_ne!(a.revision, b.revision);
    assert_ne!(a.layout, b.layout);
    assert_ne!(a.meshes[&mesh].version, b.meshes[&mesh].version);
    assert_ne!(a.materials[&material].0, b.materials[&material].0);
}

/// After each edit, a tree that lived through all of them shows the same as one
/// that begins in that state.
#[test]
fn nothing_stays_behind() {
    let new = || {
        let mut tree = empty();
        let mesh = cube(&mut tree);
        let red = colored(&mut tree, Color::RED);
        let a = Node::mesh_instance_3d("A", mesh).with_position_3d(vec3(1.0, 0.0, 0.0));
        let b = Node::mesh_instance_3d("B", mesh)
            .with_position_3d(vec3(0.0, 2.0, 0.0))
            .with_material_override(red);
        let a = add(&mut tree, a);
        add(&mut tree, Node::node3d("Middle"));
        add(&mut tree, b);
        let c = Node::mesh_instance_3d("C", mesh).with_position_3d(vec3(0.0, 0.0, 3.0));
        tree.add_child(a, c);
        tree
    };
    type Edit = fn(&mut SceneTree);
    fn id(tree: &SceneTree, path: &str) -> NodeId {
        tree.get_node(path).unwrap()
    }
    fn show(tree: &mut SceneTree, path: &str, visible: bool) {
        let id = id(tree, path);
        tree.node_mut(id).unwrap().visible = visible;
    }
    let edits: [(&str, Edit, usize); 8] = [
        ("hidden", |t| show(t, "A", false), 1),
        ("shown again", |t| show(t, "A", true), 3),
        ("moved", |t| t.reparent(id(t, "B"), id(t, "A")), 3),
        (
            "another parent",
            |t| {
                let a = id(t, "A");
                t.node_mut(a).unwrap().kind = NodeKind::Node;
            },
            2,
        ),
        (
            "another kind",
            |t| {
                let b = id(t, "A/B");
                t.node_mut(b).unwrap().kind = NodeKind::Node3D;
            },
            1,
        ),
        (
            "and back",
            |t| {
                let (b, mesh) = (id(t, "A/B"), MeshId(1));
                let kind = Node::mesh_instance_3d("", mesh);
                let kind = tree_kind(kind);
                t.node_mut(b).unwrap().kind = kind;
            },
            2,
        ),
        (
            "freed",
            |t| {
                t.queue_free(id(t, "A/C"));
                t.process_step(0.0);
            },
            1,
        ),
        (
            "all freed",
            |t| {
                t.queue_free(id(t, "A"));
                t.process_step(0.0);
            },
            0,
        ),
    ];
    for update in [false, true] {
        let mut old = new();
        scene(&mut old);
        for (i, (name, edit, count)) in edits.iter().enumerate() {
            edit(&mut old);
            if update {
                old.process_step(0.0);
            }
            let mut fresh = new();
            for (_, edit, _) in &edits[..=i] {
                edit(&mut fresh);
            }
            let (a, b) = (scene(&mut old).world, scene(&mut fresh).world);
            assert_eq!(a.instances, b.instances, "{name}");
            assert_eq!(a.instances.len(), *count, "{name}");
            for i in &a.instances {
                assert_eq!(a.meshes[&i.mesh].data, b.meshes[&i.mesh].data, "{name}");
                let material = |w: &rge_core::RenderWorld3D| {
                    let known = w.materials.get(&i.material_override);
                    known.map(|(_, m)| m.clone())
                };
                assert_eq!(material(&a), material(&b), "{name}");
            }
        }
    }
}

fn tree_kind(node: Node) -> NodeKind {
    let mut tree = SceneTree::new();
    let id = add(&mut tree, node);
    tree.node(id).unwrap().kind.clone()
}

/// Where it is right after a kind was changed, before any update.
#[test]
fn a_new_kind_has_its_place_at_once() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let kind = tree_kind(Node::mesh_instance_3d("", mesh));
    let parent = Node::node3d("Parent").with_position_3d(vec3(5.0, 0.0, 0.0));
    let child = Node::mesh_instance_3d("Child", mesh).with_position_3d(vec3(1.0, 0.0, 0.0));
    let parent = add(&mut tree, parent.with_child(child));
    let flat = add(&mut tree, Node::node2d("Flat"));
    tree.process_step(0.1);
    assert_eq!(places(&scene(&mut tree)), [vec3(6.0, 0.0, 0.0)]);
    for (new, expected) in [
        (NodeKind::Node, vec![vec3(1.0, 0.0, 0.0)]),
        (NodeKind::Node3D, vec![vec3(6.0, 0.0, 0.0)]),
        (kind.clone(), vec![vec3(5.0, 0.0, 0.0), vec3(6.0, 0.0, 0.0)]),
        (NodeKind::Node2D, vec![vec3(1.0, 0.0, 0.0)]),
    ] {
        tree.node_mut(parent).unwrap().kind = new;
        assert_eq!(places(&scene(&mut tree)), expected);
        if expected.len() == 2 {
            tree.process_step(0.1);
        }
        assert_eq!(places(&scene(&mut tree)), expected);
    }
    tree.process_step(0.1);
    // One that never had a place.
    tree.node_mut(flat).unwrap().kind = kind;
    assert_eq!(places(&scene(&mut tree)), [vec3(1.0, 0.0, 0.0), Vec3::ZERO]);
}

#[test]
fn a_list_that_is_kept_stays_as_it_is() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let red = colored(&mut tree, Color::RED);
    let node = || Node::mesh_instance_3d("Mesh", mesh).with_material_override(red);
    let id = add(&mut tree, node());
    let kept = scene(&mut tree);
    let moved = vec3(4.0, 0.0, 0.0);
    tree.transform_3d_mut(id).unwrap().position = moved;
    // Not looked at by anybody.
    drop(tree.draw_list());
    tree.materials_3d.get_mut(red).unwrap().albedo_color = Color::BLUE;
    if let Some(Mesh::Box(m)) = tree.meshes.get_mut(mesh) {
        m.size.x = 2.0;
    }
    add(&mut tree, node());
    drop(tree.draw_list());
    let last = scene(&mut tree);

    let look = |s: &RenderScene3D| {
        let size = s.world.meshes[&mesh].data.surfaces[0].aabb.size.x;
        (places(s), size, s.world.materials[&red].1.albedo_color)
    };
    assert_eq!(look(&kept), (vec![Vec3::ZERO], 1.0, Color::RED));
    assert_eq!(look(&last), (vec![moved, Vec3::ZERO], 2.0, Color::BLUE));
    let batches = |s: &RenderScene3D| {
        let mut out = Batches3D::default();
        s.world.batches(&s.camera.frustum(), &mut out);
        out.instances.len()
    };
    assert_eq!((batches(&kept), batches(&last)), (1, 2));
}

#[test]
fn what_is_removed_is_not_drawn() {
    let mut tree = empty();
    let [red, green] = [Color::RED, Color::GREEN].map(|c| colored(&mut tree, c));
    let mesh = tree.meshes.add(BoxMesh {
        material: green,
        ..Default::default()
    });
    let node = Node::mesh_instance_3d("Mesh", mesh).with_material_override(red);
    add(&mut tree, node);
    let mut out = Batches3D::default();
    let mut material = |tree: &mut SceneTree| {
        let s = scene(tree);
        s.world.batches(&s.camera.frustum(), &mut out);
        assert_eq!(s.world.materials.len(), {
            let all = [red, green].into_iter();
            all.filter(|&id| tree.materials_3d.get(id).is_some())
                .count()
        });
        out.opaque.first().map(|b| b.material)
    };
    assert_eq!(material(&mut tree), Some(red));
    tree.materials_3d.remove(red);
    assert_eq!(material(&mut tree), Some(green));
    tree.materials_3d.remove(green);
    assert_eq!(material(&mut tree), Some(Material3DId::NONE));
    tree.meshes.remove(mesh);
    assert_eq!(material(&mut tree), None);
    assert!(scene(&mut tree).world.meshes.is_empty());
}

#[test]
fn a_place_that_is_no_number_is_not_drawn() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let ids = [1.0, 2.0, 3.0].map(|x| {
        let node = Node::mesh_instance_3d("Mesh", mesh).with_position_3d(vec3(x, 0.0, 0.0));
        add(&mut tree, node)
    });
    tree.transform_3d_mut(ids[1]).unwrap().scale.y = f32::NAN;
    let s = scene(&mut tree);
    assert_eq!(
        places(&s),
        [vec3(1.0, 0.0, 0.0), vec3(3.0, 0.0, 0.0)],
        "the others are"
    );
    // Flat is not mirrored, and turned around twice neither.
    for (scale, mirrored) in [
        (vec3(1.0, 0.0, 1.0), false),
        (vec3(-1.0, 1.0, 1.0), true),
        (vec3(-1.0, 1.0, -2.0), false),
        (vec3(-1.0, -1.0, -1.0), true),
    ] {
        tree.transform_3d_mut(ids[0]).unwrap().scale = scale;
        assert_eq!(scene(&mut tree).world.instances[0].mirrored, mirrored);
    }
}

/// The instances of batches, in the order in which they are drawn.
fn drawn(scene: &RenderScene3D, view: &Frustum3D, out: &mut Batches3D) -> [Vec<u32>; 2] {
    scene.world.batches(view, out);
    let all = out.opaque.iter().chain(&out.transparent);
    for (i, b) in all.enumerate() {
        assert_eq!((b.first, b.count), (i as u32, 1));
        let instance = scene.world.instances[out.instances[i] as usize];
        assert_eq!((b.mesh, b.mirrored), (instance.mesh, instance.mirrored));
    }
    let (opaque, transparent) = out.instances.split_at(out.opaque.len());
    [opaque.to_vec(), transparent.to_vec()]
}

#[test]
fn opaque_ones_go_by_material_and_transparent_ones_by_depth() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let glass = StandardMaterial3D {
        albedo_color: Color::rgba(1.0, 1.0, 1.0, 0.5),
        transparency: Transparency::Alpha,
        ..Default::default()
    };
    // The first one, but it needs another pipeline.
    let two_sided = tree.materials_3d.add(StandardMaterial3D {
        cull_mode: rge_core::CullMode3D::Disabled,
        ..Default::default()
    });
    let [red, blue] = [Color::RED, Color::BLUE].map(|c| colored(&mut tree, c));
    let glass = tree.materials_3d.add(glass);
    let at = |tree: &mut SceneTree, material, z: f32| {
        let node = Node::mesh_instance_3d("Mesh", mesh)
            .with_material_override(material)
            .with_position_3d(vec3(0.0, 0.0, z));
        add(tree, node)
    };
    // By index: 0 to 8.
    for (material, z) in [
        (glass, -1.0),
        (blue, 0.0),
        (two_sided, 0.0),
        (red, 1.0),
        (glass, 3.0),
        (blue, 2.0),
        (Material3DId::NONE, 0.0),
        (glass, -5.0),
        (glass, 3.0),
    ] {
        at(&mut tree, material, z);
    }
    let s = scene(&mut tree);
    let mut out = Batches3D::default();
    // The camera is at z = 10 and looks along -Z.
    let front = s.camera.frustum();
    let opaque = vec![6, 3, 1, 5, 2];
    let expected = [opaque.clone(), vec![7, 0, 4, 8]];
    assert_eq!(drawn(&s, &front, &mut out), expected);
    assert_eq!(drawn(&s, &front, &mut out), expected);

    // The same world, seen from the other side.
    let from_behind = Node::camera_3d("Camera", Camera3D::default())
        .with_position_3d(vec3(0.0, 0.0, -10.0))
        .with_rotation_degrees_3d(vec3(0.0, 180.0, 0.0));
    let from_behind = add(&mut tree, from_behind);
    let back = tree.camera_3d_view(from_behind).unwrap().frustum();
    let turned = [opaque.clone(), vec![4, 8, 0, 7]];
    assert_eq!(drawn(&s, &back, &mut out), turned);
    assert_eq!(drawn(&s, &front, &mut out), expected);

    // Only the camera moved, or only a mesh: the kept order takes part.
    let camera = tree.get_node("Camera").unwrap();
    tree.set_transform_3d(camera, tree.transform_3d(from_behind).unwrap());
    let s = scene(&mut tree);
    assert_eq!(drawn(&s, &s.camera.frustum(), &mut out), turned);
    let first = tree.get_node("Mesh").unwrap();
    tree.transform_3d_mut(first).unwrap().position.z = 7.0;
    let s = scene(&mut tree);
    let moved = [opaque, vec![0, 4, 8, 7]];
    assert_eq!(drawn(&s, &s.camera.frustum(), &mut out), moved);

    // A material that becomes transparent.
    tree.materials_3d.get_mut(red).unwrap().transparency = Transparency::Alpha;
    let s = scene(&mut tree);
    let changed = [vec![6, 1, 5, 2], vec![0, 4, 8, 3, 7]];
    assert_eq!(drawn(&s, &s.camera.frustum(), &mut out), changed);
}

/// So each one is bound once.
#[test]
fn opaque_ones_go_by_mesh_within_a_material() {
    let mut tree = empty();
    let meshes = [cube(&mut tree), cube(&mut tree)];
    let materials = [Color::RED, Color::BLUE].map(|c| colored(&mut tree, c));
    // By index: 0 to 7.
    for (mesh, material) in [(1, 1), (0, 1), (1, 0), (0, 0)].repeat(2) {
        let node = Node::mesh_instance_3d("Mesh", meshes[mesh]);
        add(&mut tree, node.with_material_override(materials[material]));
    }
    let s = scene(&mut tree);
    let [opaque, _] = drawn(&s, &s.camera.frustum(), &mut Batches3D::default());
    assert_eq!(opaque, [3, 7, 2, 6, 1, 5, 0, 4]);
}

/// It is the box of the surface that counts, not where the node is.
#[test]
fn surfaces_are_sorted_by_their_middle() {
    let mut tree = empty();
    let glass = tree.materials_3d.add(StandardMaterial3D {
        transparency: Transparency::Alpha,
        ..Default::default()
    });
    let red = colored(&mut tree, Color::RED);
    let square = |z: f32, material| MeshSurface {
        vertices: vec![vec3(0.0, 0.0, z), vec3(0.0, 1.0, z), vec3(1.0, 0.0, z)],
        material,
        ..Default::default()
    };
    let mesh = tree.meshes.add(ArrayMesh {
        surfaces: vec![square(2.0, glass), square(0.0, red), square(-2.0, glass)],
    });
    add(&mut tree, Node::mesh_instance_3d("Mesh", mesh));
    let s = scene(&mut tree);
    let mut out = Batches3D::default();
    s.world.batches(&s.camera.frustum(), &mut out);
    let surfaces = |list: &[rge_core::Batch3D]| -> Vec<(u32, Material3DId)> {
        list.iter().map(|b| (b.surface, b.material)).collect()
    };
    assert_eq!(surfaces(&out.opaque), [(1, red)]);
    assert_eq!(surfaces(&out.transparent), [(2, glass), (0, glass)]);
    // Turned around by its node.
    let id = tree.get_node("Mesh").unwrap();
    tree.set_rotation_degrees_3d(id, vec3(0.0, 180.0, 0.0));
    let s = scene(&mut tree);
    s.world.batches(&s.camera.frustum(), &mut out);
    assert_eq!(surfaces(&out.transparent), [(0, glass), (2, glass)]);
}

#[test]
fn depth_is_measured_along_the_view() {
    for projection in [Projection::Perspective, Projection::Orthogonal] {
        let camera = Camera3D {
            projection,
            ..Default::default()
        };
        let turned = Transform3D::from_euler(vec3(1.0, 2.0, 3.0), vec3(0.3, 0.7, 0.2));
        let view = rge_core::CameraView3D::new(&camera, turned.to_affine(), vec2(640.0, 360.0));
        let frustum = view.frustum();
        for depth in [-2.0, 0.0, 0.5, 100.0] {
            let point = view.project_position(vec2(70.0, 300.0), depth);
            assert!((frustum.depth(point) - depth).abs() < 1e-4);
        }
    }
}

/// `draw_list_in` and `draw_scene`: the camera has the shape of the picture.
#[test]
fn a_picture_of_a_scene_has_its_own_view() {
    let mut inner = empty();
    let mesh = cube(&mut inner);
    add(&mut inner, Node::mesh_instance_3d("Mesh", mesh));
    let whole = scene(&mut inner);
    let view = CanvasView {
        size: vec2(100.0, 400.0),
        scale: 1.0,
        center: vec2(77.0, 0.0),
        zoom: 3.0,
    };
    let part = inner.draw_list_in(view).scene_3d.unwrap();
    assert_eq!(
        part.camera.unproject_position(Vec3::ZERO),
        vec2(50.0, 200.0)
    );
    assert_ne!(part.camera, whole.camera);
    assert!(Arc::ptr_eq(&part.world, &whole.world));
    assert_eq!(scene(&mut inner).camera, whole.camera);

    let mut outer = SceneTree::new();
    let texture = outer.textures.checkerboard(4, 2, [0; 4], [255; 4]);
    outer.draw_scene(texture, &mut inner, view);
    let list = outer.draw_list();
    assert!(list.scene_3d.is_none());
    assert_eq!(
        list.scene_textures[0]
            .list
            .scene_3d
            .as_ref()
            .unwrap()
            .camera,
        part.camera
    );
}

/// A game without 3D pays nothing for it.
#[test]
fn a_2d_scene_takes_the_work_it_always_took() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let circle = Shape2D::Circle { radius: 4.0 };
    let world = Node::node2d("World").with_children([
        Node::rect("Rect", vec2(20.0, 10.0), Color::RED),
        Node::circle("Circle", 8.0, Color::GREEN).with_position(vec2(40.0, 30.0)),
        Node::static_body(
            "Floor",
            Shape2D::Rect {
                size: vec2(200.0, 10.0),
            },
        )
        .with_position(vec2(0.0, 60.0)),
        Node::rigid_body("Ball", circle).with_position(vec2(5.0, 40.0)),
        Node::area("Area", circle).with_position(vec2(0.0, 50.0)),
        Node::camera("Camera").with_position(vec2(10.0, 10.0)),
        Node::particles("Sparks", Particles::default()),
    ]);
    let hud = Node::canvas_layer("Hud", 1).with_children([
        Node::label("Score", "Score: 10", 16.0, Color::WHITE),
        Node::button("Pause", "Pause", vec2(60.0, 20.0)),
        Node::timer("Timer", 1.0, false, true),
    ]);
    tree.add_child(root, world);
    tree.add_child(root, hud);
    let before = tree.counters();
    for i in 0..10 {
        tree.physics_step(1.0 / 60.0);
        let rect = tree.get_node("World/Rect").unwrap();
        tree.node_mut(rect).unwrap().transform.position.x = i as f32;
        tree.process_step(1.0 / 60.0);
        assert!(tree.draw_list().scene_3d.is_none());
        tree.input.end_frame();
    }
    // Written down before there was anything 3D to draw.
    let expected = Counters {
        nodes_visited: 892,
        transforms_updated: 19,
        transforms_walked: 0,
        pairs_tested: 9,
        boxes_tested: 60,
        draw_items: 173,
    };
    assert_eq!(tree.counters().since(before), expected);
}

/// Frames in which nothing happens cost no node more than the walk.
#[test]
fn places_that_rest_are_not_computed_again() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    for _ in 0..100 {
        add(&mut tree, Node::mesh_instance_3d("Mesh", mesh));
    }
    tree.process_step(0.1);
    scene(&mut tree);
    let before = tree.counters();
    let world = scene(&mut tree).world;
    assert_eq!(world.instances.len(), 100);
    let work = tree.counters().since(before);
    assert_eq!((work.transforms_updated, work.transforms_walked), (0, 0));
}

#[test]
fn an_environment_has_no_place() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let child = Node::mesh_instance_3d("Mesh", mesh).with_position_3d(vec3(1.0, 2.0, 3.0));
    let world = Node::world_environment("World", Environment::default()).with_child(child);
    let moved = Node::node3d("Moved")
        .with_position_3d(vec3(9.0, 9.0, 9.0))
        .with_child(world);
    add(&mut tree, moved);
    let world = tree.get_node("Moved/World").unwrap();
    let kind = &tree.node(world).unwrap().kind;
    assert!(!kind.is_3d() && !kind.is_2d() && kind.has_properties_3d());
    assert_eq!(kind.class_name(), "WorldEnvironment");
    assert_eq!(tree.transform_3d(world), None);
    assert_eq!(places(&scene(&mut tree)), [vec3(1.0, 2.0, 3.0)]);
    tree.process_step(0.1);
    assert_eq!(places(&scene(&mut tree)), [vec3(1.0, 2.0, 3.0)]);
}

#[test]
fn settings_are_those_of_the_right_kind() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let shown = add(&mut tree, Node::mesh_instance_3d("Mesh", mesh));
    let sun = add(
        &mut tree,
        Node::directional_light_3d("Sun", DirectionalLight3D::default()),
    );
    let world = add(
        &mut tree,
        Node::world_environment("World", Environment::default()),
    );
    for id in [shown, sun, world, tree.root()] {
        assert_eq!(tree.mesh_instance_3d(id).is_some(), id == shown);
        assert_eq!(tree.mesh_instance_3d_mut(id).is_some(), id == shown);
        assert_eq!(tree.directional_light_3d(id).is_some(), id == sun);
        assert_eq!(tree.directional_light_3d_mut(id).is_some(), id == sun);
        assert_eq!(tree.environment(id).is_some(), id == world);
        assert_eq!(tree.environment_mut(id).is_some(), id == world);
    }
    let material = StandardMaterial3D::default();
    assert_eq!(material.shading_mode, ShadingMode::PerPixel);
    assert_eq!(material.albedo_texture, TextureId::WHITE);
    let world = scene(&mut tree).world;
    assert_eq!(world.instances[0].transform, Affine3A::IDENTITY);
}

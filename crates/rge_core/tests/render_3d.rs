//! What a draw list says about 3D.

use std::sync::Arc;

use rge_core::prelude::*;
use rge_core::{
    Aabb, Affine3A, AmbientLightSource, BackgroundMode, Batch3D, Batches3D, CameraView3D,
    CanvasView, Counters, Frustum3D, MAX_LIGHTS_3D, Particles, RenderScene3D, RenderTonemap,
    ShadingMode, Transparency,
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
        ..Default::default()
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

/// The numbers of each curve, worked out apart from the code.
#[test]
fn tonemapping_is_prepared_once() {
    let of = |tonemap_mode, tonemap_white, tonemap_agx_white, tonemap_agx_contrast| {
        RenderTonemap::new(&Environment {
            tonemap_mode,
            tonemap_white,
            tonemap_agx_white,
            tonemap_agx_contrast,
            ..Default::default()
        })
    };
    let (agx_white, contrast) = (16.29, 1.25);
    let agx = [1.25, 0.534112, 1.025, 324.415];
    use ToneMapper::{Aces, Agx, Filmic, Linear, Reinhardt};
    for (mode, white, agx_white, contrast, expected) in [
        (Linear, 6.0, agx_white, contrast, [0.0; 4]),
        (Reinhardt, 4.0, agx_white, contrast, [16.0, 0.0, 0.0, 0.0]),
        (Filmic, 6.0, agx_white, contrast, [0.873345, 0.0, 0.0, 0.0]),
        (Aces, 6.0, agx_white, contrast, [0.977011, 0.0, 0.0, 0.0]),
        (Agx, 6.0, agx_white, contrast, agx),
        // Outside of the range, and no numbers at all.
        (Reinhardt, 0.0, agx_white, contrast, [1.0, 0.0, 0.0, 0.0]),
        (Reinhardt, 2000.0, agx_white, contrast, [1e6, 0.0, 0.0, 0.0]),
        (
            Reinhardt,
            f32::NAN,
            agx_white,
            contrast,
            [1.0, 0.0, 0.0, 0.0],
        ),
        (
            Reinhardt,
            f32::INFINITY,
            agx_white,
            contrast,
            [1.0, 0.0, 0.0, 0.0],
        ),
        (Filmic, 0.0, agx_white, contrast, [0.578355, 0.0, 0.0, 0.0]),
        (Agx, 1.0, f32::NAN, f32::INFINITY, agx),
        (Agx, 1.0, f32::NEG_INFINITY, f32::NAN, agx),
        (Agx, 1.0, 0.0, 1.0, [1.0, 0.82, 0.82, 3.3124]),
    ] {
        let got = of(mode, white, agx_white, contrast);
        assert_eq!((got.mode, got.exposure), (mode, 1.0));
        let near = |(a, b): (&f32, f32)| (a - b).abs() <= 1e-4 * b.abs().max(0.01);
        let is_near = got.params.iter().zip(expected).all(near);
        assert!(is_near, "{mode:?}, {white}: {:?}, {expected:?}", got.params);
    }
    for (white, contrast) in [(0.0, 0.0), (1e9, 1e9), (1e9, -1.0)] {
        let got = of(Agx, 1.0, white, contrast);
        assert!(got.params.iter().all(|p| p.is_finite() && *p > 0.0));
    }
    for (exposure, expected) in [
        (0.0, 0.0),
        (0.25, 0.25),
        (1000.0, 1000.0),
        (-1.0, 0.0),
        (1e9, 1000.0),
        (f32::NAN, 1.0),
        (f32::INFINITY, 1.0),
    ] {
        let environment = Environment {
            tonemap_exposure: exposure,
            ..Default::default()
        };
        assert_eq!(RenderTonemap::new(&environment).exposure, expected);
    }
}

#[test]
fn a_scene_has_its_tonemapping_and_its_msaa() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    add(&mut tree, Node::mesh_instance_3d("Mesh", mesh));
    let default = RenderTonemap::new(&Environment::default());
    let first = scene(&mut tree);
    assert_eq!((first.msaa, first.tonemap), (Msaa::X4, default));
    assert_eq!((default.mode, default.exposure), (ToneMapper::Linear, 1.0));

    let environment = Environment {
        tonemap_mode: ToneMapper::Filmic,
        tonemap_exposure: 0.5,
        tonemap_white: 6.0,
        ..Default::default()
    };
    let expected = RenderTonemap::new(&environment);
    let world = add(&mut tree, Node::world_environment("World", environment));
    tree.msaa_3d = Msaa::Disabled;
    let second = scene(&mut tree);
    assert_eq!((second.msaa, second.tonemap), (Msaa::Disabled, expected));
    tree.environment_mut(world).unwrap().tonemap_exposure = 2.0;
    let third = scene(&mut tree);
    assert_eq!(third.tonemap.exposure, 2.0);
    // Nothing that is drawn is another one.
    for s in [&second, &third] {
        let numbers = |s: &RenderScene3D| (s.world.revision, s.world.layout);
        assert_eq!(numbers(s), numbers(&first));
    }
}

/// Colors that are no numbers would spread over the whole picture.
#[test]
fn light_is_always_a_number() {
    let mut tree = empty();
    let light = DirectionalLight3D {
        light_color: Color::rgb(f32::NAN, -3.0, f32::INFINITY),
        light_energy: 1.0,
        ..Default::default()
    };
    let sun = add(&mut tree, Node::directional_light_3d("Sun", light));
    tree.clear_color = Color::rgb(f32::NEG_INFINITY, 1.0, f32::NAN);
    let s = scene(&mut tree);
    assert_eq!(s.sun.unwrap().light, Vec3::ZERO);
    assert_eq!(s.background, Vec3::Y);
    *tree.directional_light_3d_mut(sun).unwrap() = DirectionalLight3D {
        light_color: Color::rgb(f32::MAX, 1.0, 1e9),
        light_energy: f32::MAX,
        ..Default::default()
    };
    let light = scene(&mut tree).sun.unwrap().light;
    assert!(light.is_finite() && (light * light).is_finite(), "{light}");
    // Sun specular is cleaned up too.
    for (specular, expected) in [
        (0.5, 0.5),
        (-2.0, 0.0),
        (1e9, 1e4),
        (f32::NAN, 0.0),
        (f32::INFINITY, 0.0),
        (f32::NEG_INFINITY, 0.0),
    ] {
        tree.directional_light_3d_mut(sun).unwrap().light_specular = specular;
        assert_eq!(scene(&mut tree).sun.unwrap().specular, expected);
    }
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
    tree.materials_3d.get_mut(red).unwrap().metallic = 0.8;
    tree.materials_3d.get_mut(red).unwrap().roughness = 0.2;
    tree.materials_3d.get_mut(red).unwrap().metallic_specular = 0.3;
    assert_eq!(changed(&mut tree), (true, false));
    tree.materials_3d.get_mut(red).unwrap().emission_enabled = true;
    tree.materials_3d.get_mut(red).unwrap().emission = Color::RED;
    assert_eq!(changed(&mut tree), (true, true));
    tree.materials_3d.get_mut(red).unwrap().emission = Color::GREEN;
    assert_eq!(changed(&mut tree), (true, false));
    tree.materials_3d.get_mut(red).unwrap().emission_enabled = false;
    assert_eq!(changed(&mut tree), (true, true));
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
    let mut next = 0;
    for list in [&out.opaque, &out.transparent] {
        let mut last = None;
        for b in list {
            assert!(b.first == next && b.count > 0, "one after the other");
            next += b.count;
            for &i in &out.instances[b.first as usize..next as usize] {
                let instance = scene.world.instances[i as usize];
                assert_eq!((b.mesh, b.mirrored), (instance.mesh, instance.mirrored));
            }
            let what = Some((b.mesh, b.surface, b.material, b.mirrored));
            assert_ne!(what, last, "neighbours that are alike are one");
            last = what;
        }
    }
    assert_eq!(out.instances.len(), next as usize);
    let opaque: u32 = out.opaque.iter().map(|b| b.count).sum();
    let (opaque, transparent) = out.instances.split_at(opaque as usize);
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

/// What needs the same things on the GPU is drawn at once.
#[test]
fn equal_ones_share_a_batch() {
    let mut tree = empty();
    let glass = StandardMaterial3D {
        transparency: Transparency::Alpha,
        ..Default::default()
    };
    let [red, blue] = [Color::RED, Color::BLUE].map(|c| colored(&mut tree, c));
    let glass = tree.materials_3d.add(glass);
    let mesh = cube(&mut tree);
    for i in 0..100 {
        let node = Node::mesh_instance_3d("Crate", mesh)
            .with_material_override([red, blue][i % 2])
            .with_position_3d(vec3((i % 10) as f32 - 5.0, (i / 10) as f32 - 5.0, -5.0));
        add(&mut tree, node);
    }
    let mut out = Batches3D::default();
    let batches = |tree: &mut SceneTree, out: &mut Batches3D| {
        let s = scene(tree);
        drawn(&s, &s.camera.frustum(), out);
        let of = |list: &[Batch3D]| -> Vec<_> {
            let all = list.iter();
            all.map(|b| (b.material, b.mirrored, b.count)).collect()
        };
        (of(&out.opaque), of(&out.transparent))
    };
    let two = vec![(red, false, 50), (blue, false, 50)];
    assert_eq!(batches(&mut tree, &mut out), (two.clone(), vec![]));
    // In the order of the tree, and each only once.
    let evens = (0..100).step_by(2);
    let expected: Vec<u32> = evens.clone().chain(evens.map(|i| i + 1)).collect();
    assert_eq!(out.instances, expected);

    // Mirrored ones go around the other way.
    let ids = tree.node(tree.root()).unwrap().children().to_vec();
    for id in &ids[11..15] {
        tree.transform_3d_mut(*id).unwrap().scale.x = -1.0;
    }
    let four = vec![
        (red, false, 48),
        (red, true, 2),
        (blue, false, 48),
        (blue, true, 2),
    ];
    assert_eq!(batches(&mut tree, &mut out), (four, vec![]));
    for id in &ids[11..15] {
        tree.transform_3d_mut(*id).unwrap().scale.x = 1.0;
    }

    // Transparent ones only when nothing else comes between them.
    let at = |material, z: f32| {
        let node = Node::mesh_instance_3d("Pane", mesh).with_material_override(material);
        node.with_position_3d(vec3(0.0, 0.0, z))
    };
    tree.materials_3d.get_mut(blue).unwrap().transparency = Transparency::Alpha;
    for (material, z) in [(glass, 1.0), (glass, -7.0), (glass, 2.0), (blue, 1.5)] {
        add(&mut tree, at(material, z));
    }
    let transparent = vec![
        (glass, false, 1),
        (blue, false, 50),
        (glass, false, 1),
        (blue, false, 1),
        (glass, false, 1),
    ];
    let expected = (vec![two[0]], transparent);
    assert_eq!(batches(&mut tree, &mut out), expected);
}

/// Points that a view shows are in no box that it leaves out.
#[test]
fn what_can_be_seen_is_not_left_out() {
    // Always the same numbers, from 0 to 1.
    let mut state = 88172645463325252_u64;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 40) as f32 / (1 << 24) as f32
    };
    let mut near_zero = |most: f32| (random() * 2.0 - 1.0) * most;
    let (mut seen, mut left_out, mut needless) = (0, 0, 0);
    for i in 0..10_000 {
        let mut vec = |most: f32| vec3(near_zero(most), near_zero(most), near_zero(most));
        // Far from the origin rounding takes its part.
        let around = vec([0.0, 100.0, 1e6][i % 3]);
        let mut camera = Camera3D {
            fov: 60.0 + vec(55.0).x,
            size: 10.0 + vec(9.0).x,
            near: [0.05, 0.5, 3.0][i / 3 % 3],
            far: [4000.0, 30.0, 6.0][i / 9 % 3],
            ..Default::default()
        };
        if i % 2 == 0 {
            camera.projection = Projection::Orthogonal;
        }
        let turned = |v: Vec3| Transform3D::from_euler(Vec3::ZERO, v);
        let place = Transform3D {
            position: around,
            ..turned(vec(3.0))
        };
        let window = [vec2(640.0, 360.0), vec2(90.0, 400.0)][i / 2 % 2];
        let view = CameraView3D::new(&camera, place.to_affine(), window);
        // Thin and flat ones too, and some around the camera.
        let mut size = vec([1.0, 5.0, 40.0][i / 27 % 3]).abs();
        if i % 7 == 0 {
            size.y = 0.0;
        }
        let aabb = Aabb::new(vec(3.0) - size * 0.5, size);
        // Also skewed: turned below a parent with an uneven scale.
        let parent = Transform3D {
            position: around + vec(12.0),
            scale: vec(2.0),
            ..turned(vec(3.0))
        };
        let transform = Affine3A::from(parent.to_affine() * turned(vec(3.0)).to_affine());

        let frustum = view.frustum();
        let clip = view.projection_matrix() * view.view_matrix();
        let mut is_seen = false;
        // All beyond one side of the view.
        let mut beyond = [true; 6];
        for n in 0..125 {
            let part = vec3((n % 5) as f32, (n / 5 % 5) as f32, (n / 25) as f32) / 4.0;
            let point = aabb.position + aabb.size * part;
            let p = clip * transform.transform_point3(point).extend(1.0);
            let inside = [p.w + p.x, p.w - p.x, p.w + p.y, p.w - p.y, p.z, p.w - p.z];
            is_seen |= p.w > 0.0 && inside.iter().all(|d| *d >= 0.0);
            for (all, d) in beyond.iter_mut().zip(inside) {
                *all &= d < 0.0;
            }
        }
        let is_visible = frustum.is_visible(&aabb, &transform);
        assert!(is_visible || !is_seen, "{i}: {camera:?}, {transform:?}");
        seen += u32::from(is_seen);
        left_out += u32::from(!is_visible);
        needless += u32::from(is_visible && beyond.contains(&true));
    }
    // Both happen, and it is worth it.
    println!("{seen} seen, {left_out} left out, {needless} more could be");
    assert!(seen > 1500 && left_out > 4000, "{seen}, {left_out}");
    // Turned ones have a larger box around them.
    assert!(needless * 5 < left_out, "{needless} of {left_out}");
}

/// Boxes just inside of each side of the view and just outside of it.
#[test]
fn a_view_ends_at_its_sides() {
    let camera = |projection| Camera3D {
        projection,
        fov: 90.0,
        size: 20.0,
        near: 1.0,
        far: 50.0,
        ..Default::default()
    };
    let aabb = Aabb::new(Vec3::splat(-0.5), Vec3::ONE);
    // At 10 metres both see 20 x 40 metres.
    for projection in [Projection::Perspective, Projection::Orthogonal] {
        let at = Transform3D::from_position(vec3(100.0, 0.0, 0.0));
        let view = CameraView3D::new(&camera(projection), at.to_affine(), vec2(200.0, 100.0));
        let is_visible = |x: f32, y: f32, z: f32, aabb: &Aabb| {
            let at = Transform3D::from_position(vec3(100.0 + x, y, z));
            view.frustum().is_visible(aabb, &at.to_affine().into())
        };
        // How much of the box the slope of the sides adds.
        let more = match projection {
            Projection::Perspective => 1.0,
            _ => 0.5,
        };
        for (inside, outside) in [
            (vec3(19.9 + more, 0.0, -10.0), vec3(20.6 + more, 0.0, -10.0)),
            (vec3(0.0, 9.9 + more, -10.0), vec3(0.0, 10.1 + more, -10.0)),
            (vec3(0.0, 0.0, -0.6), vec3(0.0, 0.0, -0.4)),
            (vec3(0.0, 0.0, -50.4), vec3(0.0, 0.0, -50.6)),
        ] {
            for sign in [1.0, -1.0] {
                let [a, b] = [inside, outside].map(|v| v * vec3(sign, sign, 1.0));
                assert!(is_visible(a.x, a.y, a.z, &aabb), "{projection:?}, {a}");
                assert!(!is_visible(b.x, b.y, b.z, &aabb), "{projection:?}, {b}");
            }
        }
        assert!(!is_visible(0.0, 0.0, 10.0, &aabb), "behind the camera");
        // One that is larger than the view, and one without a size.
        let large = Aabb::new(Vec3::splat(-500.0), Vec3::splat(1000.0));
        assert!(is_visible(3.0, 4.0, 5.0, &large));
        assert!(is_visible(3.0, 4.0, -20.0, &Aabb::default()));
        // What is no number is left to the GPU.
        let endless = Aabb::new(Vec3::splat(f32::MIN), Vec3::splat(f32::INFINITY));
        assert!(is_visible(0.0, 0.0, 0.0, &endless));
    }
}

/// What lies outside takes part neither in the opaque nor in the transparent
/// ones, and comes back.
#[test]
fn only_what_the_view_sees_is_in_batches() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let glass = tree.materials_3d.add(StandardMaterial3D {
        transparency: Transparency::Alpha,
        ..Default::default()
    });
    // By index: 0 to 5, on both sides of the camera at (0, 0, 10).
    for z in [0.0, 20.0, 5.0] {
        for material in [Material3DId::NONE, glass] {
            let node = Node::mesh_instance_3d("Mesh", mesh).with_material_override(material);
            add(&mut tree, node.with_position_3d(vec3(0.0, 0.0, z)));
        }
    }
    let mut out = Batches3D::default();
    let s = scene(&mut tree);
    assert_eq!(
        drawn(&s, &s.camera.frustum(), &mut out),
        [vec![0, 4], vec![1, 5]]
    );
    let camera = tree.get_node("Camera").unwrap();
    tree.set_rotation_degrees_3d(camera, vec3(0.0, 180.0, 0.0));
    let s = scene(&mut tree);
    assert_eq!(drawn(&s, &s.camera.frustum(), &mut out), [vec![2], vec![3]]);
    tree.set_rotation_degrees_3d(camera, vec3(90.0, 0.0, 0.0));
    let s = scene(&mut tree);
    assert_eq!(drawn(&s, &s.camera.frustum(), &mut out), [vec![], vec![]]);
    assert!(out.opaque.is_empty() && out.transparent.is_empty());
    tree.set_rotation_degrees_3d(camera, Vec3::ZERO);
    let s = scene(&mut tree);
    assert_eq!(
        drawn(&s, &s.camera.frustum(), &mut out),
        [vec![0, 4], vec![1, 5]]
    );
}

#[test]
fn batches_are_only_made_again_after_a_change() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let red = colored(&mut tree, Color::RED);
    let node = Node::mesh_instance_3d("Mesh", mesh).with_material_override(red);
    let id = add(&mut tree, node);
    let mut out = Batches3D::default();
    let mut changed = |tree: &mut SceneTree| {
        let s = scene(tree);
        s.world.batches(&s.camera.frustum(), &mut out)
    };
    assert_eq!([(); 3].map(|()| changed(&mut tree)), [true, false, false]);
    let camera = tree.get_node("Camera").unwrap();
    let changes: [&dyn Fn(&mut SceneTree); 6] = [
        &|tree| tree.transform_3d_mut(id).unwrap().position.x += 1.0,
        &|tree| tree.transform_3d_mut(camera).unwrap().position.x += 1.0,
        &|tree| tree.camera_3d_mut(camera).unwrap().fov = 50.0,
        &|tree| tree.set_window_size(vec2(100.0, 300.0), 1.0),
        &|tree| tree.materials_3d.get_mut(red).unwrap().albedo_color = Color::BLUE,
        &|tree| assert!(tree.meshes.get_mut(mesh).is_some()),
    ];
    for (i, change) in changes.iter().enumerate() {
        change(&mut tree);
        assert_eq!([(); 2].map(|()| changed(&mut tree)), [true, false], "{i}");
    }

    // The same view of another tree, and of a world that a test changed.
    let mut other = empty();
    let s = scene(&mut other);
    let view = s.camera.frustum();
    assert!(s.world.batches(&view, &mut out) && !s.world.batches(&view, &mut out));
    assert!(out.instances.is_empty());
    let mut world = (*s.world).clone();
    world.mark_changed();
    assert!(world.batches(&view, &mut out));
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
    let omni = add(
        &mut tree,
        Node::omni_light_3d("Omni", OmniLight3D::default()),
    );
    let spot = add(
        &mut tree,
        Node::spot_light_3d("Spot", SpotLight3D::default()),
    );
    let world = add(
        &mut tree,
        Node::world_environment("World", Environment::default()),
    );
    for id in [shown, sun, omni, spot, world, tree.root()] {
        assert_eq!(tree.mesh_instance_3d(id).is_some(), id == shown);
        assert_eq!(tree.mesh_instance_3d_mut(id).is_some(), id == shown);
        assert_eq!(tree.directional_light_3d(id).is_some(), id == sun);
        assert_eq!(tree.directional_light_3d_mut(id).is_some(), id == sun);
        assert_eq!(tree.omni_light_3d(id).is_some(), id == omni);
        assert_eq!(tree.omni_light_3d_mut(id).is_some(), id == omni);
        assert_eq!(tree.spot_light_3d(id).is_some(), id == spot);
        assert_eq!(tree.spot_light_3d_mut(id).is_some(), id == spot);
        assert_eq!(tree.environment(id).is_some(), id == world);
        assert_eq!(tree.environment_mut(id).is_some(), id == world);
    }
    let material = StandardMaterial3D::default();
    assert_eq!(material.shading_mode, ShadingMode::PerPixel);
    assert_eq!(material.albedo_texture, TextureId::WHITE);
    let world = scene(&mut tree).world;
    assert_eq!(world.instances[0].transform, Affine3A::IDENTITY);
}

#[test]
fn lamps_are_gathered_with_their_place_and_cone() {
    let mut tree = empty();
    let half_lin = Color::rgb(0.5, 0.5, 0.5).to_linear()[0];
    let parent = Node::node3d("Parent")
        .with_position_3d(vec3(1.0, 2.0, 0.0))
        .with_scale_3d(Vec3::splat(3.0));
    let parent = add(&mut tree, parent);
    let omni = Node::omni_light_3d(
        "Omni",
        OmniLight3D {
            light_color: Color::rgb(1.0, 0.5, 0.0),
            light_energy: 2.0,
            light_specular: 0.75,
            omni_range: 8.0,
            omni_attenuation: 2.0,
        },
    )
    .with_position_3d(vec3(1.0, 0.0, 0.0));
    let omni = tree.add_child(parent, omni);
    let spot = Node::spot_light_3d(
        "Spot",
        SpotLight3D {
            light_color: Color::WHITE,
            light_energy: 1.5,
            light_specular: 0.25,
            spot_range: 12.0,
            spot_attenuation: 0.5,
            spot_angle: 30.0,
            spot_angle_attenuation: 2.0,
        },
    )
    .with_position_3d(vec3(-2.0, 1.0, 0.0))
    .with_rotation_degrees_3d(vec3(-90.0, 0.0, 0.0));
    let spot = add(&mut tree, spot);
    // Hidden, zero-range, zero-energy and black lamps do not appear.
    add(
        &mut tree,
        Node::omni_light_3d("Hidden", OmniLight3D::default()).with_visible(false),
    );
    add(
        &mut tree,
        Node::omni_light_3d(
            "ZeroRange",
            OmniLight3D {
                omni_range: 0.0,
                ..Default::default()
            },
        ),
    );
    add(
        &mut tree,
        Node::omni_light_3d(
            "ZeroEnergy",
            OmniLight3D {
                light_energy: 0.0,
                ..Default::default()
            },
        ),
    );
    add(
        &mut tree,
        Node::spot_light_3d(
            "Black",
            SpotLight3D {
                light_color: Color::BLACK,
                ..Default::default()
            },
        ),
    );

    let s = scene(&mut tree);
    assert_eq!(s.lights.len(), 2);
    let a = s.lights[0];
    // Position includes parent scale, range does not.
    assert!(near(a.position, vec3(4.0, 2.0, 0.0)));
    assert!(near(a.light, vec3(2.0, half_lin * 2.0, 0.0)));
    assert_eq!(
        (a.specular, a.range, a.attenuation, a.cone),
        (0.75, 8.0, 2.0, None)
    );
    let b = s.lights[1];
    assert!(near(b.position, vec3(-2.0, 1.0, 0.0)));
    assert!(near(b.light, Vec3::splat(1.5)));
    assert_eq!((b.specular, b.range, b.attenuation), (0.25, 12.0, 0.5));
    let cone = b.cone.expect("spot cone");
    assert!(near(cone.direction, -Vec3::Y), "{}", cone.direction);
    assert!((cone.angle_cos - 30.0_f32.to_radians().cos()).abs() < 1e-6);
    assert_eq!(cone.attenuation, 2.0);

    // Resting lamps walk no transforms on later frames.
    tree.process_step(0.1);
    scene(&mut tree);
    let before = tree.counters();
    assert_eq!(scene(&mut tree).lights.len(), 2);
    let work = tree.counters().since(before);
    assert_eq!((work.transforms_updated, work.transforms_walked), (0, 0));

    // Freeing removes them at once.
    tree.queue_free(omni);
    assert_eq!(scene(&mut tree).lights.len(), 1);
    assert!(scene(&mut tree).lights[0].cone.is_some());
    tree.node_mut(spot).unwrap().visible = false;
    assert!(scene(&mut tree).lights.is_empty());
}

#[test]
fn lamps_beyond_the_limit_keep_the_most_important_in_tree_order() {
    let mut tree = empty();
    // 20 dim far lamps, 15 bright close lamps, 20 more dim far lamps.
    // All are in front of the camera at z = 10.
    let mut close_positions = Vec::new();
    for i in 0..20 {
        let pos = vec3(i as f32 - 10.0, 0.0, -400.0);
        add(
            &mut tree,
            Node::omni_light_3d(
                "FarA",
                OmniLight3D {
                    light_energy: 0.2,
                    omni_range: 3.0,
                    ..Default::default()
                },
            )
            .with_position_3d(pos),
        );
    }
    for i in 0..15 {
        let pos = vec3(i as f32 - 7.0, 1.0, 5.0 - i as f32 * 0.2);
        close_positions.push(pos);
        add(
            &mut tree,
            Node::omni_light_3d(
                "Close",
                OmniLight3D {
                    light_energy: 5.0,
                    omni_range: 10.0,
                    ..Default::default()
                },
            )
            .with_position_3d(pos),
        );
    }
    for i in 0..20 {
        let pos = vec3(i as f32 - 10.0, -1.0, -300.0 - i as f32 * 5.0);
        add(
            &mut tree,
            Node::omni_light_3d(
                "FarB",
                OmniLight3D {
                    light_energy: 0.5,
                    omni_range: 4.0,
                    ..Default::default()
                },
            )
            .with_position_3d(pos),
        );
    }
    // Also 50 lamps behind the camera: culled before the limit.
    for i in 0..50 {
        add(
            &mut tree,
            Node::omni_light_3d(
                "Behind",
                OmniLight3D {
                    light_energy: 100.0,
                    omni_range: 5.0,
                    ..Default::default()
                },
            )
            .with_position_3d(vec3(0.0, 0.0, 50.0 + i as f32)),
        );
    }

    let first = scene(&mut tree).lights;
    assert_eq!(first.len(), MAX_LIGHTS_3D);
    // Deterministic and without flicker when nothing moves.
    for _ in 0..5 {
        assert_eq!(scene(&mut tree).lights, first);
    }
    // None of the behind-camera lamps got in.
    assert!(first.iter().all(|l| l.position.z < 10.0));
    // All 15 bright close lamps were kept, and in their original tree order.
    let kept_close: Vec<Vec3> = first
        .iter()
        .filter(|l| l.light.x > 4.0)
        .map(|l| l.position)
        .collect();
    assert_eq!(kept_close, close_positions);
    // Tree order: any kept FarA (y = 0) comes before Close (y = 1), which comes
    // before FarB (y = -1).
    let group = |y: f32| {
        if y == 0.0 {
            0
        } else if y == 1.0 {
            1
        } else {
            2
        }
    };
    let groups: Vec<u8> = first.iter().map(|l| group(l.position.y)).collect();
    assert!(groups.is_sorted(), "tree order lost: {groups:?}");
    // Closer/brighter FarB lamps win over dimmer farther FarA lamps.
    assert!(groups.iter().filter(|&&g| g == 2).count() == 17);
}

#[test]
fn odd_lamp_values_stay_finite() {
    let mut tree = empty();
    // Spot angle of 180 degrees gives finite cosine < 1.
    let wide = add(
        &mut tree,
        Node::spot_light_3d(
            "Wide",
            SpotLight3D {
                spot_angle: 180.0,
                ..Default::default()
            },
        ),
    );
    let lights = scene(&mut tree).lights;
    assert_eq!(lights.len(), 1);
    let cone = lights[0].cone.unwrap();
    assert!(cone.angle_cos.is_finite() && (cone.angle_cos - (-1.0)).abs() < 1e-6);
    assert!(cone.angle_cos < 1.0);
    tree.queue_free(wide);
    tree.process_step(0.0);

    // NaN, infinite and negative numbers on spot and omni parameters.
    let odd = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -10.0, 0.0, 1e20];
    for &v in &odd {
        let mut t = empty();
        add(
            &mut t,
            Node::omni_light_3d(
                "O",
                OmniLight3D {
                    light_color: Color::rgb(1.0, v, v),
                    light_energy: 1.0,
                    light_specular: v,
                    omni_range: 5.0,
                    omni_attenuation: v,
                },
            ),
        );
        add(
            &mut t,
            Node::spot_light_3d(
                "S",
                SpotLight3D {
                    light_color: Color::rgb(1.0, v, v),
                    light_energy: 1.0,
                    light_specular: v,
                    spot_range: 5.0,
                    spot_attenuation: v,
                    spot_angle: v,
                    spot_angle_attenuation: v,
                },
            )
            .with_rotation_degrees_3d(vec3(v, 0.0, 0.0)),
        );
        let got = scene(&mut t).lights;
        assert_eq!(got.len(), 2, "value {v}");
        for l in got {
            assert!(
                l.position.is_finite()
                    && l.light.is_finite()
                    && (l.light * l.light).is_finite()
                    && l.specular.is_finite()
                    && l.specular >= 0.0
                    && l.range.is_finite()
                    && l.range > 0.0
                    && l.attenuation.is_finite(),
                "{v}: {l:?}"
            );
            if let Some(cone) = l.cone {
                assert!(
                    cone.direction.is_normalized()
                        && cone.angle_cos.is_finite()
                        && cone.angle_cos < 1.0
                        && cone.attenuation.is_finite()
                        && cone.attenuation > 0.0,
                    "{v}: {cone:?}"
                );
            }
        }
    }

    // Non-finite position, range, or energy drops the lamp.
    for (pos, range, energy) in [
        (vec3(f32::NAN, 0.0, 0.0), 5.0, 1.0),
        (vec3(f32::INFINITY, 0.0, 0.0), 5.0, 1.0),
        (Vec3::ZERO, f32::NAN, 1.0),
        (Vec3::ZERO, f32::INFINITY, 1.0),
        (Vec3::ZERO, -5.0, 1.0),
        (Vec3::ZERO, 5.0, f32::NAN),
        (Vec3::ZERO, 5.0, f32::INFINITY),
        (Vec3::ZERO, 5.0, -1.0),
    ] {
        let mut t = empty();
        add(
            &mut t,
            Node::omni_light_3d(
                "Bad",
                OmniLight3D {
                    omni_range: range,
                    light_energy: energy,
                    ..Default::default()
                },
            )
            .with_position_3d(pos),
        );
        assert!(scene(&mut t).lights.is_empty(), "{pos} {range} {energy}");
    }
}

/// Lamps whose sphere of `range` touches the view are never culled.
#[test]
fn visible_lamps_are_never_culled() {
    let mut state = 0x517c_c1b7_2722_0a95_u64;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 40) as f32 / (1 << 24) as f32
    };
    let mut near_zero = |most: f32| (random() * 2.0 - 1.0) * most;

    // 64 directions evenly spread on the unit sphere (Fibonacci lattice) plus axes.
    let mut dirs = Vec::with_capacity(70);
    let golden = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    for k in 0..64 {
        let y = 1.0 - (k as f32 + 0.5) * (2.0 / 64.0);
        let r = (1.0 - y * y).max(0.0).sqrt();
        let theta = golden * k as f32;
        dirs.push(vec3(theta.cos() * r, y, theta.sin() * r));
    }
    for d in [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ] {
        dirs.push(d);
    }

    let (mut seen, mut left_out, mut needless) = (0_u32, 0_u32, 0_u32);
    for i in 0..4_000 {
        let mut vec = |most: f32| vec3(near_zero(most), near_zero(most), near_zero(most));
        let around = vec([0.0, 100.0, 1e6][i % 3]);
        let mut camera = Camera3D {
            fov: 60.0 + vec(55.0).x,
            size: 10.0 + vec(9.0).x,
            near: [0.05, 0.5, 3.0][i / 3 % 3],
            far: [4000.0, 30.0, 6.0][i / 9 % 3],
            keep_aspect: if i / 18 % 2 == 0 {
                KeepAspect::KeepHeight
            } else {
                KeepAspect::KeepWidth
            },
            ..Default::default()
        };
        if i % 2 == 0 {
            camera.projection = Projection::Orthogonal;
        }
        let cam_place = Transform3D {
            position: around,
            ..Transform3D::from_euler(Vec3::ZERO, vec(3.0))
        };
        let window = [vec2(640.0, 360.0), vec2(90.0, 400.0)][i / 2 % 2];
        let lamp_pos = around + vec([8.0, 35.0, 120.0][i / 27 % 3]);
        let range = [0.25, 2.0, 10.0, 40.0][i / 81 % 4] * (1.0 + vec(0.5).x);

        let mut tree = SceneTree::new();
        tree.set_viewport_size(window);
        add(
            &mut tree,
            Node::camera_3d("Camera", camera.clone()).with_transform_3d(cam_place),
        );
        let lamp = if i % 3 == 0 {
            Node::spot_light_3d(
                "Lamp",
                SpotLight3D {
                    spot_range: range,
                    ..Default::default()
                },
            )
            .with_rotation_degrees_3d(vec(180.0))
        } else {
            Node::omni_light_3d(
                "Lamp",
                OmniLight3D {
                    omni_range: range,
                    ..Default::default()
                },
            )
        };
        add(&mut tree, lamp.with_position_3d(lamp_pos));

        let s = scene(&mut tree);
        let kept = !s.lights.is_empty();
        let clip = s.camera.projection_matrix() * s.camera.view_matrix();

        // Brute-force: test the center, surface and interior of the sphere.
        let mut is_seen = false;
        let mut beyond = [true; 6];
        let mut check_point = |point: Vec3| {
            let p = clip * point.extend(1.0);
            let inside = [p.w + p.x, p.w - p.x, p.w + p.y, p.w - p.y, p.z, p.w - p.z];
            is_seen |= p.w > 0.0 && inside.iter().all(|d| *d >= 0.0);
            for (all, d) in beyond.iter_mut().zip(inside) {
                *all &= d < 0.0;
            }
        };
        check_point(lamp_pos);
        let forward = spot_forward(&tree);
        // Only where a spot shines: 45 degrees to each side.
        let is_lit = |d: Vec3| forward.is_none_or(|f| d.dot(f) >= 0.7072);
        for &d in dirs.iter().filter(|d| is_lit(**d)) {
            check_point(lamp_pos + d * range);
            check_point(lamp_pos + d * (range * 0.5));
        }

        assert!(
            kept || !is_seen,
            "{i}: visible lamp was culled: {camera:?}, pos={lamp_pos}, range={range}"
        );
        seen += u32::from(is_seen);
        left_out += u32::from(!kept);
        needless += u32::from(kept && beyond.contains(&true));
    }
    assert!(seen > 500 && left_out > 1000, "{seen}, {left_out}");
    assert!(needless * 10 < left_out, "{needless} of {left_out}");
}

/// Where the spot of a tree shines, if it has one.
fn spot_forward(tree: &SceneTree) -> Option<Vec3> {
    let id = tree.get_node("Lamp")?;
    tree.spot_light_3d(id)?;
    Some(tree.global_forward_3d(id))
}

/// Depths are coarse in the distance: this lamp is beyond `far`, but its place
/// is still in the picture.
#[test]
fn lamps_a_bit_beyond_the_far_plane_are_kept() {
    for (place, far, depth) in [(0.0, 10_000.0, 10_010.0), (500_000.0, 4000.0, 4006.0)] {
        let mut tree = SceneTree::new();
        let camera = Camera3D {
            near: 0.1,
            far,
            ..Default::default()
        };
        let at = |z: f32| vec3(0.0, 0.0, z);
        add(
            &mut tree,
            Node::camera_3d("Camera", camera).with_position_3d(at(place)),
        );
        let lamp = Node::omni_light_3d("Lamp", OmniLight3D::default());
        add(&mut tree, lamp.with_position_3d(at(place - depth)));
        let s = scene(&mut tree);
        let clip = s.camera.projection_matrix() * s.camera.view_matrix();
        let p = clip * at(place - depth).extend(1.0);
        assert!(p.z > p.w || !s.lights.is_empty(), "{place}: {p}");
    }
}

/// Spots behind the camera that shine away from it light nothing that is seen,
/// although their range reaches into the view.
#[test]
fn spots_that_shine_elsewhere_take_no_place() {
    let mut tree = SceneTree::new();
    add(&mut tree, Node::camera_3d("Camera", Camera3D::default()));
    let mut spots = Vec::new();
    for i in 0..MAX_LIGHTS_3D {
        let spot = Node::spot_light_3d(format!("Spot{i}"), SpotLight3D::default())
            .with_position_3d(vec3(0.0, 0.0, 1.0))
            .with_rotation_degrees_3d(vec3(0.0, 180.0, 0.0));
        spots.push(add(&mut tree, spot));
    }
    let lamp = Node::omni_light_3d("Lamp", OmniLight3D::default());
    add(&mut tree, lamp.with_position_3d(vec3(0.0, 0.0, -5.0)));
    let lights = scene(&mut tree).lights.clone();
    assert_eq!(lights.len(), 1);
    assert!(lights[0].cone.is_none());
    // Wide ones shine to the front as well.
    for id in spots {
        tree.spot_light_3d_mut(id).unwrap().spot_angle = 180.0;
    }
    assert_eq!(scene(&mut tree).lights.len(), MAX_LIGHTS_3D);
}

/// Spheres just inside and just outside each of the six sides of the view.
#[test]
fn lamps_are_culled_at_the_sides_of_the_view() {
    let camera = |projection| Camera3D {
        projection,
        fov: 90.0,
        size: 20.0,
        near: 1.0,
        far: 50.0,
        ..Default::default()
    };
    let radius = 2.0_f32;
    // At z = -10, both see 20 x 40 metres (aspect 2:1).
    for projection in [Projection::Perspective, Projection::Orthogonal] {
        let kept = |at: Vec3| {
            let mut tree = SceneTree::new();
            tree.set_viewport_size(vec2(200.0, 100.0));
            add(
                &mut tree,
                Node::camera_3d("Camera", camera(projection))
                    .with_position_3d(vec3(100.0, 0.0, 0.0)),
            );
            add(
                &mut tree,
                Node::omni_light_3d(
                    "Lamp",
                    OmniLight3D {
                        omni_range: radius,
                        ..Default::default()
                    },
                )
                .with_position_3d(vec3(100.0, 0.0, 0.0) + at),
            );
            !scene(&mut tree).lights.is_empty()
        };
        let reach_x = match projection {
            Projection::Perspective => radius * (1.0_f32 + 4.0).sqrt(),
            Projection::Orthogonal => radius,
        };
        let reach_y = match projection {
            Projection::Perspective => radius * (1.0_f32 + 1.0).sqrt(),
            Projection::Orthogonal => radius,
        };
        for (inside, outside) in [
            (
                vec3(20.0 + reach_x - 0.05, 0.0, -10.0),
                vec3(20.0 + reach_x + 0.05, 0.0, -10.0),
            ),
            (
                vec3(0.0, 10.0 + reach_y - 0.05, -10.0),
                vec3(0.0, 10.0 + reach_y + 0.05, -10.0),
            ),
            (vec3(0.0, 0.0, 0.95), vec3(0.0, 0.0, 1.05)),
            (vec3(0.0, 0.0, -51.95), vec3(0.0, 0.0, -52.05)),
        ] {
            for sign in [1.0, -1.0] {
                let [a, b] = [inside, outside].map(|v| v * vec3(sign, sign, 1.0));
                assert!(kept(a), "{projection:?} inside {a}");
                assert!(!kept(b), "{projection:?} outside {b}");
            }
        }
    }
}

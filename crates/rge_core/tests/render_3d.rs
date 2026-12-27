//! What a draw list says about 3D.

use std::sync::Arc;

use rge_core::prelude::*;
use rge_core::{
    Aabb, Affine3A, AmbientLightSource, BackgroundMode, Batch3D, Batches3D, CameraView3D,
    CanvasView, Counters, Frustum3D, MAX_LIGHTS_3D, MAX_SHADOW_VIEWS_3D, Particles, RenderScene3D,
    RenderShadowView3D, RenderTonemap, ShadingMode, Transparency,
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
            ..Default::default()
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
            ..Default::default()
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
                    ..Default::default()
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
                    ..Default::default()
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

// ---------------------------------------------------------------------------
// Shadows
// ---------------------------------------------------------------------------

fn rects_overlap(a: [u32; 3], b: [u32; 3]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[2] && b[1] < a[1] + a[2]
}

fn check_atlas_rects(views: &[RenderShadowView3D], atlas: u32) {
    for (i, v) in views.iter().enumerate() {
        let [x, y, size] = v.rect;
        assert!(
            size > 0 && size.is_power_of_two(),
            "view {i} size {size} is not a power of two"
        );
        assert!(
            x + size <= atlas && y + size <= atlas,
            "view {i} rect {:?} outside {atlas}",
            v.rect
        );
        assert!(
            v.view.is_finite() && v.projection.is_finite() && v.texel.is_finite() && v.texel > 0.0,
            "view {i} has non-finite values"
        );
        for (j, other) in views.iter().enumerate().skip(i + 1) {
            assert!(
                !rects_overlap(v.rect, other.rect),
                "views {i} {:?} and {j} {:?} overlap",
                v.rect,
                other.rect
            );
        }
    }
}

#[test]
fn shadow_batches_respect_cast_shadow_double_sided_and_reuse() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let glass = tree.materials_3d.add(StandardMaterial3D {
        transparency: Transparency::Alpha,
        ..Default::default()
    });
    let at = |x: f32, cast: ShadowCasting| {
        Node::new(
            "M",
            NodeKind::MeshInstance3D(MeshInstance3D {
                mesh,
                cast_shadow: cast,
                ..Default::default()
            }),
        )
        .with_position_3d(vec3(x, 0.0, 0.0))
    };
    let on = add(&mut tree, at(-2.0, ShadowCasting::On));
    let _off = add(&mut tree, at(-1.0, ShadowCasting::Off));
    let _double = add(&mut tree, at(0.0, ShadowCasting::DoubleSided));
    let _double2 = add(&mut tree, at(0.5, ShadowCasting::DoubleSided));
    let _only = add(&mut tree, at(1.0, ShadowCasting::ShadowsOnly));
    let _glass = add(
        &mut tree,
        at(2.0, ShadowCasting::On).with_material_override(glass),
    );

    let s = scene(&mut tree);
    let frustum = s.camera.frustum();
    let mut camera_out = Batches3D::default();
    assert!(s.world.batches(&frustum, &mut camera_out));
    // Camera sees On, Off, DoubleSided (x2) opaque + glass transparent, NOT ShadowsOnly.
    assert_eq!(camera_out.opaque.len(), 1);
    assert_eq!(camera_out.opaque[0].count, 4);
    assert!(!camera_out.opaque[0].double_sided);
    assert_eq!(camera_out.transparent.len(), 1);
    assert_eq!(camera_out.transparent[0].count, 1);

    // Shadow pass sees On, ShadowsOnly (double_sided = false) and DoubleSided x2
    // (double_sided = true), NO Off and NO transparent surfaces.
    let mut shadow_out = Batches3D::default();
    assert!(s.world.shadow_batches(&frustum, &mut shadow_out));
    assert!(shadow_out.transparent.is_empty());
    assert_eq!(shadow_out.opaque.len(), 2);
    let regular = shadow_out
        .opaque
        .iter()
        .find(|b| !b.double_sided)
        .expect("regular shadow batch");
    let ds = shadow_out
        .opaque
        .iter()
        .find(|b| b.double_sided)
        .expect("double-sided shadow batch");
    assert_eq!(regular.count, 2);
    assert_eq!(ds.count, 2);
    // Repeated call with same world and view does no work.
    assert!(!s.world.shadow_batches(&frustum, &mut shadow_out));

    // Reusing one `Batches3D` between `batches` and `shadow_batches` on the
    // exact same frustum and world notices the switch.
    assert!(s.world.shadow_batches(&frustum, &mut camera_out));
    assert!(camera_out.transparent.is_empty());
    assert_eq!(camera_out.opaque.len(), 2);
    assert!(!s.world.shadow_batches(&frustum, &mut camera_out));
    assert!(s.world.batches(&frustum, &mut camera_out));
    assert_eq!(camera_out.opaque.len(), 1);
    assert_eq!(camera_out.transparent.len(), 1);

    // Changing `cast_shadow` bumps `world.layout`.
    let old_layout = s.world.layout;
    tree.mesh_instance_3d_mut(on).unwrap().cast_shadow = ShadowCasting::DoubleSided;
    let s2 = scene(&mut tree);
    assert_ne!(s2.world.layout, old_layout);
    assert!(s2.world.shadow_batches(&frustum, &mut shadow_out));
    let ds = shadow_out.opaque.iter().find(|b| b.double_sided).unwrap();
    assert_eq!(ds.count, 3);
}

#[test]
fn shadow_batches_keep_casters_toward_the_sun_and_cull_others() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    // Sun shines straight down (-Y), so +Y is toward the sun.
    add(
        &mut tree,
        Node::directional_light_3d(
            "Sun",
            DirectionalLight3D {
                shadow_enabled: true,
                directional_shadow_mode: DirectionalShadowMode::Orthogonal,
                directional_shadow_max_distance: 30.0,
                ..Default::default()
            },
        )
        .with_rotation_degrees_3d(vec3(-90.0, 0.0, 0.0)),
    );
    // Caster far above the camera frustum (way closer to the sun than near plane).
    add(
        &mut tree,
        Node::mesh_instance_3d("HighAbove", mesh).with_position_3d(vec3(0.0, 5000.0, 0.0)),
    );
    // Caster inside the frustum.
    add(
        &mut tree,
        Node::mesh_instance_3d("Middle", mesh).with_position_3d(vec3(0.0, 0.0, 0.0)),
    );
    // Caster way below (past the far plane away from the sun).
    add(
        &mut tree,
        Node::mesh_instance_3d("FarBelow", mesh).with_position_3d(vec3(0.0, -5000.0, 0.0)),
    );
    // Caster far to the side.
    add(
        &mut tree,
        Node::mesh_instance_3d("FarSide", mesh).with_position_3d(vec3(5000.0, 0.0, 0.0)),
    );

    let s = scene(&mut tree);
    let sun_shadow = s.sun.unwrap().shadow.expect("sun has shadow");
    let view = s.shadow_views[sun_shadow.first as usize];
    let frustum = view.frustum();
    // HighAbove has clip z < 0 (nearer to sun than near plane).
    let clip_high = view.projection * view.view * vec4(0.0, 5000.0, 0.0, 1.0);
    assert!(clip_high.z < 0.0, "{clip_high}");

    let mut out = Batches3D::default();
    assert!(s.world.shadow_batches(&frustum, &mut out));
    let drawn: Vec<Vec3> = out
        .instances
        .iter()
        .map(|&i| s.world.instances[i as usize].transform.translation.into())
        .collect();
    assert!(drawn.contains(&vec3(0.0, 5000.0, 0.0)), "{drawn:?}");
    assert!(drawn.contains(&vec3(0.0, 0.0, 0.0)), "{drawn:?}");
    assert!(!drawn.contains(&vec3(0.0, -5000.0, 0.0)), "{drawn:?}");
    assert!(!drawn.contains(&vec3(5000.0, 0.0, 0.0)), "{drawn:?}");

    // Camera `batches` with an orthographic frustum still culls behind near.
    let mut cam_out = Batches3D::default();
    assert!(s.world.batches(&frustum, &mut cam_out));
    let cam_drawn: Vec<Vec3> = cam_out
        .instances
        .iter()
        .map(|&i| s.world.instances[i as usize].transform.translation.into())
        .collect();
    assert!(
        !cam_drawn.contains(&vec3(0.0, 5000.0, 0.0)),
        "{cam_drawn:?}"
    );
    assert!(cam_drawn.contains(&vec3(0.0, 0.0, 0.0)), "{cam_drawn:?}");

    // Perspective lamp shadow view DOES cull casters behind the lamp.
    let mut tree = empty();
    let mesh = cube(&mut tree);
    add(
        &mut tree,
        Node::spot_light_3d(
            "Spot",
            SpotLight3D {
                shadow_enabled: true,
                spot_range: 10.0,
                ..Default::default()
            },
        ),
    );
    add(
        &mut tree,
        Node::mesh_instance_3d("InFront", mesh).with_position_3d(vec3(0.0, 0.0, -3.0)),
    );
    add(
        &mut tree,
        Node::mesh_instance_3d("Behind", mesh).with_position_3d(vec3(0.0, 0.0, 3.0)),
    );
    let s = scene(&mut tree);
    let spot_shadow = s.lights[0].shadow.expect("spot has shadow");
    let frustum = s.shadow_views[spot_shadow.first as usize].frustum();
    let mut out = Batches3D::default();
    s.world.shadow_batches(&frustum, &mut out);
    let drawn: Vec<Vec3> = out
        .instances
        .iter()
        .map(|&i| s.world.instances[i as usize].transform.translation.into())
        .collect();
    assert!(drawn.contains(&vec3(0.0, 0.0, -3.0)), "{drawn:?}");
    assert!(!drawn.contains(&vec3(0.0, 0.0, 3.0)), "{drawn:?}");
}

#[test]
fn shadow_sizes_clamp_and_round_down_to_powers_of_two() {
    let mut tree = empty();
    add(
        &mut tree,
        Node::directional_light_3d("Sun", DirectionalLight3D::default()),
    );
    add(
        &mut tree,
        Node::omni_light_3d("Omni", OmniLight3D::default()),
    );
    for (input, expected) in [
        (0, 256),
        (255, 256),
        (256, 256),
        (500, 256),
        (512, 512),
        (1000, 512),
        (2048, 2048),
        (4096, 4096),
        (6000, 4096),
        (8192, 8192),
        (20000, 8192),
        (u32::MAX, 8192),
    ] {
        tree.directional_shadow_size = input;
        tree.positional_shadow_size = input;
        let s = scene(&mut tree);
        assert_eq!(s.shadow_sizes, [expected, expected], "{input}");
        assert!(s.shadow_views.is_empty());
        assert!(s.sun.unwrap().shadow.is_none());
        assert!(s.lights[0].shadow.is_none());
    }
}

#[test]
fn sun_shadow_modes_splits_and_stability() {
    for (mode, expected_count) in [
        (DirectionalShadowMode::Orthogonal, 1),
        (DirectionalShadowMode::Parallel2Splits, 2),
        (DirectionalShadowMode::Parallel4Splits, 4),
    ] {
        let mut tree = empty();
        tree.directional_shadow_size = 2048;
        let sun_id = add(
            &mut tree,
            Node::directional_light_3d(
                "Sun",
                DirectionalLight3D {
                    shadow_enabled: true,
                    directional_shadow_mode: mode,
                    directional_shadow_max_distance: 100.0,
                    directional_shadow_split_1: 0.1,
                    directional_shadow_split_2: 0.2,
                    directional_shadow_split_3: 0.5,
                    directional_shadow_fade_start: 0.8,
                    ..Default::default()
                },
            )
            .with_rotation_degrees_3d(vec3(-45.0, 30.0, 0.0)),
        );
        let s = scene(&mut tree);
        let sun = s.sun.unwrap();
        let sh = sun.shadow.expect("sun shadow");
        assert_eq!((sh.first, sh.count), (0, expected_count));
        assert_eq!(s.shadow_views.len(), expected_count as usize);
        check_atlas_rects(&s.shadow_views, s.shadow_sizes[0]);
        assert!(sun.splits.windows(2).all(|w| w[0] <= w[1]));
        assert!((sun.splits[3] - 100.0).abs() < 1e-4);
        assert!((sun.fade_from - 80.0).abs() < 1e-4, "{}", sun.fade_from);
        for i in expected_count as usize..4 {
            assert_eq!(sun.splits[i], sun.splits[expected_count as usize - 1]);
        }

        // Turning the camera must not change split texel sizes.
        let texels_before: Vec<f32> = s.shadow_views.iter().map(|v| v.texel).collect();
        let cam = tree.current_camera_3d().unwrap();
        tree.set_rotation_degrees_3d(cam, vec3(-20.0, 73.0, 11.0));
        let s2 = scene(&mut tree);
        let texels_after: Vec<f32> = s2.shadow_views.iter().map(|v| v.texel).collect();
        for (a, b) in texels_before.iter().zip(&texels_after) {
            assert!((a - b).abs() <= a * 1e-5, "{mode:?}: {a} vs {b}");
        }

        // Sun straight down and mirrored scale still produce clean views.
        tree.set_rotation_degrees_3d(sun_id, vec3(-90.0, 0.0, 0.0));
        tree.transform_3d_mut(sun_id).unwrap().scale = vec3(-2.0, 3.0, -0.5);
        let s3 = scene(&mut tree);
        assert_eq!(s3.shadow_views.len(), expected_count as usize);
        check_atlas_rects(&s3.shadow_views, s3.shadow_sizes[0]);
    }

    // `directional_shadow_fade_start` is a share of the maximum distance, not
    // measured from `camera.near` (clamped into `near..=end`).
    let mut tree = SceneTree::new();
    add(
        &mut tree,
        Node::camera_3d(
            "Cam",
            Camera3D {
                near: 10.0,
                far: 200.0,
                ..Default::default()
            },
        ),
    );
    let sun_id = add(
        &mut tree,
        Node::directional_light_3d(
            "Sun",
            DirectionalLight3D {
                shadow_enabled: true,
                directional_shadow_max_distance: 20.0,
                directional_shadow_fade_start: 0.5,
                ..Default::default()
            },
        ),
    );
    for (fade_start, expected) in [(0.5, 10.0), (0.75, 15.0), (0.2, 10.0), (1.0, 20.0)] {
        tree.directional_light_3d_mut(sun_id)
            .unwrap()
            .directional_shadow_fade_start = fade_start;
        let sun = scene(&mut tree).sun.unwrap();
        assert!(
            (sun.fade_from - expected).abs() < 1e-4,
            "fade_start={fade_start}: got {}, expected {expected}",
            sun.fade_from
        );
    }
}

#[test]
fn lamp_shadows_pack_prioritize_stay_stable_and_handle_wide_spots() {
    let mut tree = empty();
    tree.positional_shadow_size = 1024;
    // Close bright spot, far dim spot, wide spot (> 89 deg), omni, and disabled/opacity-0.
    add(
        &mut tree,
        Node::spot_light_3d(
            "CloseSpot",
            SpotLight3D {
                shadow_enabled: true,
                spot_range: 10.0,
                spot_angle: 45.0,
                light_energy: 5.0,
                ..Default::default()
            },
        )
        .with_position_3d(vec3(0.0, 0.0, 8.0)),
    );
    for i in 0..4 {
        add(
            &mut tree,
            Node::spot_light_3d(
                format!("FarSpot{i}"),
                SpotLight3D {
                    shadow_enabled: true,
                    spot_range: 4.0,
                    spot_angle: 30.0,
                    light_energy: 0.2,
                    ..Default::default()
                },
            )
            .with_position_3d(vec3(i as f32 * 0.5, 0.0, -40.0)),
        );
    }
    add(
        &mut tree,
        Node::spot_light_3d(
            "WideSpot",
            SpotLight3D {
                shadow_enabled: true,
                spot_range: 8.0,
                spot_angle: 120.0,
                ..Default::default()
            },
        )
        .with_position_3d(vec3(2.0, 0.0, 2.0)),
    );
    add(
        &mut tree,
        Node::omni_light_3d(
            "Omni",
            OmniLight3D {
                shadow_enabled: true,
                omni_range: 8.0,
                ..Default::default()
            },
        )
        .with_position_3d(vec3(-2.0, 0.0, 2.0)),
    );
    add(
        &mut tree,
        Node::omni_light_3d(
            "ZeroOpacity",
            OmniLight3D {
                shadow_enabled: true,
                shadow_opacity: 0.0,
                ..Default::default()
            },
        )
        .with_position_3d(vec3(0.0, 0.0, 4.0)),
    );
    add(
        &mut tree,
        Node::spot_light_3d("Disabled", SpotLight3D::default())
            .with_position_3d(vec3(0.0, 0.0, 5.0)),
    );

    let s = scene(&mut tree);
    assert_eq!(s.lights.len(), 9);
    let close_sh = s.lights[0].shadow.expect("close spot");
    let far_sh = s.lights[4].shadow.expect("far spot");
    let wide_sh = s.lights[5].shadow.expect("wide spot");
    let omni_sh = s.lights[6].shadow.expect("omni");
    assert!(s.lights[7].shadow.is_none());
    assert!(s.lights[8].shadow.is_none());
    assert_eq!(close_sh.count, 1);
    assert_eq!(far_sh.count, 1);
    assert_eq!(wide_sh.count, 6);
    assert_eq!(omni_sh.count, 6);
    assert_eq!(s.shadow_views.len(), 17);
    check_atlas_rects(&s.shadow_views, s.shadow_sizes[1]);

    // Closer/brighter spot gets a larger square than the far dim ones.
    let close_size = s.shadow_views[close_sh.first as usize].rect[2];
    let far_size = s.shadow_views[far_sh.first as usize].rect[2];
    assert!(close_size > far_size, "{close_size} vs {far_size}");

    // Nothing moves -> identical sizes and rects on subsequent frames.
    for _ in 0..5 {
        let again = scene(&mut tree);
        assert_eq!(again.shadow_views, s.shadow_views);
    }

    // Eviction when > 64 views (12 omnis = 72 views) or small atlas (256 -> 16 slots).
    let mut tree = empty();
    tree.positional_shadow_size = 256;
    for i in 0..4 {
        add(
            &mut tree,
            Node::omni_light_3d(
                format!("O{i}"),
                OmniLight3D {
                    shadow_enabled: true,
                    light_energy: (4 - i) as f32 * 2.0,
                    omni_range: 8.0,
                    ..Default::default()
                },
            )
            .with_position_3d(vec3(0.0, 0.0, 5.0 - i as f32 * 5.0)),
        );
    }
    let s = scene(&mut tree);
    // 256 / 64 = 4 -> 16 slots -> at most 2 omnis (12 views).
    assert_eq!(s.shadow_views.len(), 12);
    check_atlas_rects(&s.shadow_views, 256);
    assert!(s.lights[0].shadow.is_some());
    assert!(s.lights[1].shadow.is_some());
    assert!(s.lights[2].shadow.is_none());
    assert!(s.lights[3].shadow.is_none());

    // 12 omnis in a large atlas still cap at 64 views (10 omnis = 60 views).
    let mut tree = empty();
    tree.positional_shadow_size = 4096;
    add(
        &mut tree,
        Node::directional_light_3d(
            "Sun",
            DirectionalLight3D {
                shadow_enabled: true,
                ..Default::default()
            },
        ),
    );
    for i in 0..12 {
        add(
            &mut tree,
            Node::omni_light_3d(
                format!("O{i}"),
                OmniLight3D {
                    shadow_enabled: true,
                    light_energy: (12 - i) as f32,
                    ..Default::default()
                },
            )
            .with_position_3d(vec3(0.0, 0.0, 5.0)),
        );
    }
    let s = scene(&mut tree);
    assert!(s.shadow_views.len() <= MAX_SHADOW_VIEWS_3D);
    let sun_views = s.sun.unwrap().shadow.unwrap().count as usize;
    assert_eq!(sun_views, 4);
    assert_eq!(s.shadow_views.len() - sun_views, 60);
    check_atlas_rects(&s.shadow_views[..sun_views], s.shadow_sizes[0]);
    check_atlas_rects(&s.shadow_views[sun_views..], s.shadow_sizes[1]);
    for (i, l) in s.lights.iter().enumerate().take(10) {
        assert!(l.shadow.is_some(), "top {i} kept");
    }
    for (i, l) in s.lights.iter().enumerate().skip(10) {
        assert!(l.shadow.is_none(), "bottom {i} evicted");
    }
}

/// An omni light needs six views. One without room takes none from spots.
#[test]
fn a_lamp_without_room_leaves_the_shadows_of_spots() {
    let mut tree = empty();
    let torch = |i: usize| {
        let light = OmniLight3D {
            shadow_enabled: true,
            omni_range: 8.0,
            ..Default::default()
        };
        Node::omni_light_3d(format!("T{i}"), light).with_position_3d(vec3(i as f32 * 0.1, 0.0, 2.0))
    };
    for i in 0..10 {
        add(&mut tree, torch(i));
    }
    for i in 0..4 {
        let light = SpotLight3D {
            shadow_enabled: true,
            spot_range: 2.0,
            ..Default::default()
        };
        let node = Node::spot_light_3d(format!("S{i}"), light);
        add(&mut tree, node.with_position_3d(vec3(i as f32, 0.0, 0.0)));
    }
    let before = scene(&mut tree);
    assert_eq!(
        before.lights.iter().filter(|l| l.shadow.is_some()).count(),
        14
    );
    assert_eq!(before.shadow_views.len(), 64);
    add(&mut tree, torch(10));
    let after = scene(&mut tree);
    check_atlas_rects(&after.shadow_views, after.shadow_sizes[1]);
    assert_eq!(after.lights.len(), 15);
    assert_eq!(
        after.lights.iter().filter(|l| l.shadow.is_some()).count(),
        14
    );
    let rects = |s: &RenderScene3D| s.shadow_views.iter().map(|v| v.rect).collect::<Vec<_>>();
    assert_eq!(rects(&after), rects(&before));
}

#[test]
fn lamp_shadows_resist_flicker_and_tie_jitter_and_stay_valid_across_changes() {
    let rects_of = |s: &RenderScene3D| -> Vec<Option<Vec<[u32; 3]>>> {
        s.lights
            .iter()
            .map(|l| {
                l.shadow.map(|sh| {
                    s.shadow_views[sh.first as usize..][..sh.count as usize]
                        .iter()
                        .map(|v| v.rect)
                        .collect()
                })
            })
            .collect()
    };

    // Case 1: 3 similar omni torches in a 4096 atlas (two at 1024 px, one at
    // 512 px). Energy flickering by 20% every frame changes no square.
    let mut tree = empty();
    tree.positional_shadow_size = 4096;
    let cam = tree.current_camera_3d().unwrap();
    let torches: Vec<NodeId> = [-2.0_f32, 0.0, 2.0]
        .into_iter()
        .enumerate()
        .map(|(i, x)| {
            add(
                &mut tree,
                Node::omni_light_3d(
                    format!("T{i}"),
                    OmniLight3D {
                        shadow_enabled: true,
                        omni_range: 8.0,
                        light_energy: 1.0,
                        ..Default::default()
                    },
                )
                .with_position_3d(vec3(x, 0.0, 2.0)),
            )
        })
        .collect();
    let base = scene(&mut tree);
    let base_rects = rects_of(&base);
    let base_sizes: Vec<u32> = base_rects
        .iter()
        .map(|r| r.as_ref().unwrap()[0][2])
        .collect();
    assert_eq!(base_sizes.iter().filter(|&&sz| sz == 1024).count(), 2);
    assert_eq!(base_sizes.iter().filter(|&&sz| sz == 512).count(), 1);
    let small_idx = base_sizes.iter().position(|&sz| sz == 512).unwrap();

    for frame in 0..12 {
        for (i, &id) in torches.iter().enumerate() {
            let factor = match (frame + i) % 3 {
                0 => 1.2,
                1 => 0.8,
                _ => 1.0,
            };
            tree.omni_light_3d_mut(id).unwrap().light_energy = factor;
        }
        let s = scene(&mut tree);
        check_atlas_rects(&s.shadow_views, s.shadow_sizes[1]);
        assert_eq!(rects_of(&s), base_rects, "flicker frame {frame}");
    }

    // Walking the camera slightly back and forth around the tie keeps every
    // square unchanged.
    for x in [0.4_f32, -0.4, 0.5, -0.5, 0.3, -0.3, 0.0] {
        tree.transform_3d_mut(cam).unwrap().position = vec3(x, 0.0, 10.0);
        let s = scene(&mut tree);
        check_atlas_rects(&s.shadow_views, s.shadow_sizes[1]);
        assert_eq!(rects_of(&s), base_rects, "tie jitter x={x}");
    }

    // A clear change in importance (moving the camera close to the 512 px
    // torch) does promote it to 1024 px.
    let small_pos = tree.transform_3d(torches[small_idx]).unwrap().position;
    tree.transform_3d_mut(cam).unwrap().position = small_pos + vec3(0.0, 0.0, 2.0);
    let promoted = scene(&mut tree);
    check_atlas_rects(&promoted.shadow_views, promoted.shadow_sizes[1]);
    let new_size =
        promoted.shadow_views[promoted.lights[small_idx].shadow.unwrap().first as usize].rect[2];
    assert_eq!(new_size, 1024);

    // Case 2: 11 omni torches in a 4096 atlas (10 fit in 60 views, 1 evicted).
    // Flickering by 20% and jittering the camera around the tie do not blink
    // shadows on or off; a clear importance change does.
    let mut tree = empty();
    tree.positional_shadow_size = 4096;
    let cam = tree.current_camera_3d().unwrap();
    let mut ring = Vec::new();
    for i in 0..11 {
        let x = (i as f32 - 5.0) * 0.2;
        ring.push(add(
            &mut tree,
            Node::omni_light_3d(
                format!("O{i}"),
                OmniLight3D {
                    shadow_enabled: true,
                    omni_range: 6.0,
                    light_energy: 1.0,
                    ..Default::default()
                },
            )
            .with_position_3d(vec3(x, 0.0, 0.0)),
        ));
    }
    let base = scene(&mut tree);
    let base_kept: Vec<bool> = base.lights.iter().map(|l| l.shadow.is_some()).collect();
    let base_rects = rects_of(&base);
    assert_eq!(base_kept.iter().filter(|&&k| k).count(), 10);
    let dropped_idx = base_kept.iter().position(|&k| !k).unwrap();

    for frame in 0..12 {
        for (i, &id) in ring.iter().enumerate() {
            let factor = if i == dropped_idx {
                if frame % 2 == 0 { 1.2 } else { 0.8 }
            } else if (frame + i) % 2 == 0 {
                0.8
            } else {
                1.2
            };
            tree.omni_light_3d_mut(id).unwrap().light_energy = factor;
        }
        let s = scene(&mut tree);
        check_atlas_rects(&s.shadow_views, s.shadow_sizes[1]);
        assert_eq!(rects_of(&s), base_rects, "eviction flicker frame {frame}");
    }
    for dx in [0.4_f32, -0.4, 0.5, -0.5, 0.0] {
        tree.transform_3d_mut(cam).unwrap().position = vec3(dx, 0.0, 10.0);
        let s = scene(&mut tree);
        check_atlas_rects(&s.shadow_views, s.shadow_sizes[1]);
        assert_eq!(rects_of(&s), base_rects, "eviction tie jitter dx={dx}");
    }

    // Moving the evicted torch much closer to the camera lets it take a slot.
    tree.transform_3d_mut(ring[dropped_idx]).unwrap().position = vec3(0.0, 0.0, 7.0);
    let swapped = scene(&mut tree);
    check_atlas_rects(&swapped.shadow_views, swapped.shadow_sizes[1]);
    assert!(swapped.lights[dropped_idx].shadow.is_some());
    assert_eq!(
        swapped.lights.iter().filter(|l| l.shadow.is_some()).count(),
        10
    );

    // State stays valid across atlas resizes, removals/additions, camera
    // switches, spots crossing 89 degrees, and turning shadows off and on.
    tree.positional_shadow_size = 256;
    let small_atlas = scene(&mut tree);
    check_atlas_rects(&small_atlas.shadow_views, 256);
    assert!(small_atlas.shadow_views.len() <= 16);

    tree.positional_shadow_size = 2048;
    for &id in &ring[..5] {
        tree.queue_free(id);
    }
    tree.process_step(0.0);
    let spot = add(
        &mut tree,
        Node::spot_light_3d(
            "FlexSpot",
            SpotLight3D {
                shadow_enabled: true,
                spot_range: 10.0,
                spot_angle: 45.0,
                ..Default::default()
            },
        )
        .with_position_3d(vec3(0.0, 0.0, 5.0)),
    );
    let s1 = scene(&mut tree);
    check_atlas_rects(&s1.shadow_views, 2048);
    assert_eq!(s1.lights.last().unwrap().shadow.unwrap().count, 1);

    // Crossing 89 degrees switches 1 view <-> 6 views cleanly.
    tree.spot_light_3d_mut(spot).unwrap().spot_angle = 120.0;
    let s2 = scene(&mut tree);
    check_atlas_rects(&s2.shadow_views, 2048);
    assert_eq!(s2.lights.last().unwrap().shadow.unwrap().count, 6);

    tree.spot_light_3d_mut(spot).unwrap().spot_angle = 45.0;
    let s3 = scene(&mut tree);
    check_atlas_rects(&s3.shadow_views, 2048);
    assert_eq!(s3.lights.last().unwrap().shadow.unwrap().count, 1);

    // Switching to another camera keeps everything valid.
    let cam2 = add(
        &mut tree,
        Node::camera_3d(
            "Cam2",
            Camera3D {
                projection: Projection::Orthogonal,
                size: 20.0,
                ..Default::default()
            },
        )
        .with_position_3d(vec3(0.0, 5.0, 12.0)),
    );
    tree.make_camera_3d_current(cam2);
    let s4 = scene(&mut tree);
    check_atlas_rects(&s4.shadow_views, 2048);

    // Turning all lamp shadows off clears state and costs no views; re-enabling works.
    for &id in &ring[5..] {
        tree.omni_light_3d_mut(id).unwrap().shadow_enabled = false;
    }
    tree.spot_light_3d_mut(spot).unwrap().shadow_enabled = false;
    let off = scene(&mut tree);
    assert!(off.shadow_views.is_empty());
    tree.spot_light_3d_mut(spot).unwrap().shadow_enabled = true;
    let back_on = scene(&mut tree);
    check_atlas_rects(&back_on.shadow_views, 2048);
    assert_eq!(back_on.shadow_views.len(), 1);
}

#[test]
fn odd_shadow_values_stay_finite_and_sensible() {
    let sun_def = DirectionalLight3D::default();
    let omni_def = OmniLight3D::default();
    let spot_def = SpotLight3D::default();

    let non_finite = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    let all_weird = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -10.0, 0.0, 1e9];

    let check_all_present = |s: &RenderScene3D, label: &str| {
        let sun = s.sun.expect("sun");
        let sh = sun.shadow.unwrap_or_else(|| panic!("{label}: sun shadow"));
        assert!(sh.bias.is_finite() && sh.bias >= 0.0, "{label}");
        assert!(
            sh.normal_bias.is_finite() && sh.normal_bias >= 0.0,
            "{label}"
        );
        assert!(sh.opacity > 0.0 && sh.opacity <= 1.0, "{label}");
        assert!(sh.blur.is_finite() && sh.blur >= 0.0, "{label}");
        assert!(sun.splits.iter().all(|x| x.is_finite()), "{label}");
        assert!(sun.splits.windows(2).all(|w| w[0] <= w[1]), "{label}");
        assert!(
            sun.fade_from.is_finite() && sun.fade_from <= sun.splits[3],
            "{label}"
        );
        let sun_views = &s.shadow_views[sh.first as usize..][..sh.count as usize];
        check_atlas_rects(sun_views, s.shadow_sizes[0]);

        assert_eq!(s.lights.len(), 2, "{label}");
        let mut lamp_views = Vec::new();
        for (i, l) in s.lights.iter().enumerate() {
            let lsh = l
                .shadow
                .unwrap_or_else(|| panic!("{label}: lamp {i} shadow"));
            assert!(lsh.bias.is_finite() && lsh.bias >= 0.0, "{label}");
            assert!(
                lsh.normal_bias.is_finite() && lsh.normal_bias >= 0.0,
                "{label}"
            );
            assert!(lsh.opacity > 0.0 && lsh.opacity <= 1.0, "{label}");
            assert!(lsh.blur.is_finite() && lsh.blur >= 0.0, "{label}");
            lamp_views
                .extend_from_slice(&s.shadow_views[lsh.first as usize..][..lsh.count as usize]);
        }
        check_atlas_rects(&lamp_views, s.shadow_sizes[1]);
    };

    // Non-finite shadow fields fall back to defaults and keep every shadow on.
    for v in non_finite {
        let mut tree = empty();
        add(
            &mut tree,
            Node::directional_light_3d(
                "Sun",
                DirectionalLight3D {
                    shadow_enabled: true,
                    shadow_bias: v,
                    shadow_normal_bias: v,
                    shadow_opacity: v,
                    shadow_blur: v,
                    directional_shadow_split_1: 0.8,
                    directional_shadow_split_2: v,
                    directional_shadow_split_3: 0.1,
                    directional_shadow_fade_start: v,
                    directional_shadow_max_distance: v,
                    ..Default::default()
                },
            )
            .with_scale_3d(vec3(v, -1.0, 0.0)),
        );
        add(
            &mut tree,
            Node::omni_light_3d(
                "Omni",
                OmniLight3D {
                    shadow_enabled: true,
                    shadow_bias: v,
                    shadow_normal_bias: v,
                    shadow_opacity: v,
                    shadow_blur: v,
                    ..Default::default()
                },
            )
            .with_scale_3d(vec3(-2.0, 0.0, v)),
        );
        add(
            &mut tree,
            Node::spot_light_3d(
                "Spot",
                SpotLight3D {
                    shadow_enabled: true,
                    shadow_bias: v,
                    shadow_normal_bias: v,
                    shadow_opacity: v,
                    shadow_blur: v,
                    spot_angle: v,
                    ..Default::default()
                },
            )
            .with_scale_3d(vec3(0.0, -3.0, 1.0)),
        );
        let s = scene(&mut tree);
        check_all_present(&s, &format!("non-finite {v}"));
        let sun_sh = s.sun.unwrap().shadow.unwrap();
        assert_eq!(sun_sh.bias, sun_def.shadow_bias);
        assert_eq!(sun_sh.normal_bias, sun_def.shadow_normal_bias);
        assert_eq!(sun_sh.opacity, sun_def.shadow_opacity);
        assert_eq!(sun_sh.blur, sun_def.shadow_blur);
        let omni_sh = s.lights[0].shadow.unwrap();
        assert_eq!(omni_sh.bias, omni_def.shadow_bias);
        assert_eq!(omni_sh.normal_bias, omni_def.shadow_normal_bias);
        assert_eq!(omni_sh.opacity, omni_def.shadow_opacity);
        assert_eq!(omni_sh.blur, omni_def.shadow_blur);
        assert_eq!(omni_sh.count, 6);
        let spot_sh = s.lights[1].shadow.unwrap();
        assert_eq!(spot_sh.bias, spot_def.shadow_bias);
        assert_eq!(spot_sh.normal_bias, spot_def.shadow_normal_bias);
        assert_eq!(spot_sh.opacity, spot_def.shadow_opacity);
        assert_eq!(spot_sh.blur, spot_def.shadow_blur);
        assert_eq!(spot_sh.count, 1);
    }

    // Opacity <= 0 disables shadows cleanly while keeping the lights themselves.
    for v in [-10.0, 0.0] {
        let mut tree = empty();
        add(
            &mut tree,
            Node::directional_light_3d(
                "Sun",
                DirectionalLight3D {
                    shadow_enabled: true,
                    shadow_opacity: v,
                    ..Default::default()
                },
            ),
        );
        add(
            &mut tree,
            Node::omni_light_3d(
                "Omni",
                OmniLight3D {
                    shadow_enabled: true,
                    shadow_opacity: v,
                    ..Default::default()
                },
            ),
        );
        add(
            &mut tree,
            Node::spot_light_3d(
                "Spot",
                SpotLight3D {
                    shadow_enabled: true,
                    shadow_opacity: v,
                    ..Default::default()
                },
            ),
        );
        let s = scene(&mut tree);
        assert!(s.sun.unwrap().shadow.is_none(), "sun opacity {v}");
        assert_eq!(s.lights.len(), 2);
        assert!(s.lights[0].shadow.is_none(), "omni opacity {v}");
        assert!(s.lights[1].shadow.is_none(), "spot opacity {v}");
        assert!(s.shadow_views.is_empty());
    }

    // Vary non-opacity shadow parameters without opacity hiding them.
    for v in all_weird {
        let mut tree = empty();
        add(
            &mut tree,
            Node::directional_light_3d(
                "Sun",
                DirectionalLight3D {
                    shadow_enabled: true,
                    shadow_bias: v,
                    shadow_normal_bias: v,
                    shadow_blur: v,
                    directional_shadow_split_1: 0.8,
                    directional_shadow_split_2: v,
                    directional_shadow_split_3: 0.1,
                    directional_shadow_fade_start: v,
                    ..Default::default()
                },
            ),
        );
        add(
            &mut tree,
            Node::omni_light_3d(
                "Omni",
                OmniLight3D {
                    shadow_enabled: true,
                    shadow_bias: v,
                    shadow_normal_bias: v,
                    shadow_blur: v,
                    ..Default::default()
                },
            ),
        );
        add(
            &mut tree,
            Node::spot_light_3d(
                "Spot",
                SpotLight3D {
                    shadow_enabled: true,
                    shadow_bias: v,
                    shadow_normal_bias: v,
                    shadow_blur: v,
                    spot_angle: v,
                    ..Default::default()
                },
            ),
        );
        let s = scene(&mut tree);
        check_all_present(&s, &format!("params {v}"));
        if !v.is_finite() {
            assert_eq!(s.sun.unwrap().shadow.unwrap().bias, sun_def.shadow_bias);
            assert_eq!(s.lights[1].shadow.unwrap().count, 1);
        } else if v == 1e9 {
            assert_eq!(s.sun.unwrap().shadow.unwrap().bias, 10.0);
            assert_eq!(s.lights[1].shadow.unwrap().count, 6);
        } else if v <= 0.0 {
            assert_eq!(s.sun.unwrap().shadow.unwrap().bias, 0.0);
            assert_eq!(s.lights[1].shadow.unwrap().count, 1);
        }
    }

    // Zero or sub-near max_distance yields no sun shadow; huge max_distance stays valid.
    for (dist, expect_shadow) in [
        (0.0, false),
        (-5.0, false),
        (0.01, false),
        (1e9, true),
        (f32::NAN, true),
    ] {
        let mut tree = empty();
        add(
            &mut tree,
            Node::directional_light_3d(
                "Sun",
                DirectionalLight3D {
                    shadow_enabled: true,
                    directional_shadow_max_distance: dist,
                    ..Default::default()
                },
            ),
        );
        let s = scene(&mut tree);
        let sh = s.sun.unwrap().shadow;
        assert_eq!(sh.is_some(), expect_shadow, "max_distance={dist}");
        if let Some(sh) = sh {
            check_atlas_rects(
                &s.shadow_views[sh.first as usize..][..sh.count as usize],
                s.shadow_sizes[0],
            );
        }
    }

    // Odd lamp ranges: 0, negative and non-finite drop the lamp; tiny (1e-6)
    // and huge (1e9) ranges still produce valid finite shadow views.
    for (r, expect_shadow) in [
        (0.0, false),
        (-5.0, false),
        (f32::NAN, false),
        (f32::INFINITY, false),
        (f32::NEG_INFINITY, false),
        (1e-6, true),
        (1e9, true),
    ] {
        let mut tree = empty();
        add(
            &mut tree,
            Node::omni_light_3d(
                "Omni",
                OmniLight3D {
                    shadow_enabled: true,
                    omni_range: r,
                    ..Default::default()
                },
            ),
        );
        add(
            &mut tree,
            Node::spot_light_3d(
                "Spot",
                SpotLight3D {
                    shadow_enabled: true,
                    spot_range: r,
                    ..Default::default()
                },
            ),
        );
        let s = scene(&mut tree);
        if expect_shadow {
            assert_eq!(s.lights.len(), 2, "range={r}");
            assert_eq!(s.lights[0].shadow.expect("omni shadow").count, 6);
            assert_eq!(s.lights[1].shadow.expect("spot shadow").count, 1);
            assert_eq!(s.shadow_views.len(), 7);
            check_atlas_rects(&s.shadow_views, s.shadow_sizes[1]);
        } else {
            assert!(s.lights.is_empty(), "range={r}");
            assert!(s.shadow_views.is_empty(), "range={r}");
        }
    }
}

/// Brute-force geometry check with a fixed seed:
/// - random points in the camera view up to shadow distance fall in their split
///   square with margin and depth in `[0, 1]`;
/// - casters far toward the sun are never culled by `shadow_batches`;
/// - sub-pixel camera moves preserve the texel grid;
/// - points in reach of spots, wide spots and omnis fall in the right face's
///   square with margin, and squares never overlap.
#[test]
fn shadow_geometry_holds_across_random_scenes() {
    let mut state = 0x5EED_CAFE_1234_5678u64;
    let mut next = || -> f32 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        ((state >> 40) as f32) / ((1u32 << 24) as f32)
    };
    let mut range = |lo: f32, hi: f32| lo + (hi - lo) * next();

    // 1. Sun shadows across perspective & orthographic cameras, small & large scenes,
    //    all three modes, including straight-down sun.
    let configs = [
        (Projection::Perspective, 0.05, 400.0, 80.0, 75.0, 10.0),
        (Projection::Perspective, 0.002, 2.0, 1.5, 60.0, 1.0),
        (Projection::Perspective, 1.0, 5000.0, 1500.0, 90.0, 100.0),
        (Projection::Orthogonal, 0.1, 200.0, 100.0, 75.0, 15.0),
        (Projection::Orthogonal, 0.001, 0.5, 0.4, 75.0, 0.2),
    ];
    let modes = [
        DirectionalShadowMode::Orthogonal,
        DirectionalShadowMode::Parallel2Splits,
        DirectionalShadowMode::Parallel4Splits,
    ];
    let mut min_sun_edge_px = f32::INFINITY;
    for (cfg_i, &(projection, near, far, max_dist, fov, ortho_size)) in configs.iter().enumerate() {
        for &mode in &modes {
            let mut tree = SceneTree::new();
            tree.directional_shadow_size = if cfg_i % 2 == 0 { 1024 } else { 512 };
            tree.set_viewport_size(vec2(range(200.0, 800.0), range(200.0, 600.0)));
            let cam_pos = vec3(range(-20.0, 20.0), range(-10.0, 10.0), range(-20.0, 20.0));
            let cam_rot = vec3(range(-60.0, 60.0), range(-180.0, 180.0), range(-30.0, 30.0));
            let cam_id = add(
                &mut tree,
                Node::camera_3d(
                    "Cam",
                    Camera3D {
                        projection,
                        fov,
                        size: ortho_size,
                        near,
                        far,
                        ..Default::default()
                    },
                )
                .with_position_3d(cam_pos)
                .with_rotation_degrees_3d(cam_rot),
            );
            let sun_rot = if cfg_i == 3 {
                vec3(-90.0, 0.0, 0.0) // straight down
            } else {
                vec3(range(-89.0, -10.0), range(-180.0, 180.0), 0.0)
            };
            let sun_id = add(
                &mut tree,
                Node::directional_light_3d(
                    "Sun",
                    DirectionalLight3D {
                        shadow_enabled: true,
                        directional_shadow_mode: mode,
                        directional_shadow_max_distance: max_dist,
                        directional_shadow_split_1: range(0.08, 0.2),
                        directional_shadow_split_2: range(0.25, 0.45),
                        directional_shadow_split_3: range(0.55, 0.8),
                        ..Default::default()
                    },
                )
                .with_rotation_degrees_3d(sun_rot),
            );
            let box_mesh = tree.meshes.add(BoxMesh {
                size: Vec3::splat(near.max(0.01)),
                ..Default::default()
            });
            let caster_id = add(&mut tree, Node::mesh_instance_3d("Caster", box_mesh));

            let s = scene(&mut tree);
            let sun = s.sun.unwrap();
            let sh = sun.shadow.expect("sun shadow");
            let sun_views = &s.shadow_views[sh.first as usize..][..sh.count as usize];
            check_atlas_rects(sun_views, s.shadow_sizes[0]);

            let vp = tree.viewport_size();
            let end = sun.splits[sh.count as usize - 1];
            let check_sun_point = |v: RenderShadowView3D, point: Vec3, label: &str| -> f32 {
                let clip = v.projection * v.view * point.extend(1.0);
                let tile = v.rect[2] as f32;
                let px_x = (clip.x * 0.5 + 0.5) * tile;
                let px_y = (clip.y * 0.5 + 0.5) * tile;
                let edge = px_x.min(tile - px_x).min(px_y).min(tile - px_y);
                assert!(
                    edge >= 3.5,
                    "{label}: px=({px_x}, {px_y}) edge={edge} in {tile}"
                );
                assert!(clip.z >= 0.0 && clip.z <= 1.0, "{label}: z={}", clip.z);
                edge
            };
            for _ in 0..80 {
                let screen = vec2(range(0.0, vp.x), range(0.0, vp.y));
                let depth = range(near * 1.001, end * 0.999);
                let point = s.camera.project_position(screen, depth);
                let split_idx = (0..sh.count as usize)
                    .find(|&k| depth <= sun.splits[k])
                    .unwrap_or(sh.count as usize - 1);
                let edge = check_sun_point(
                    sun_views[split_idx],
                    point,
                    &format!("cfg {cfg_i} {mode:?} split {split_idx}"),
                );
                min_sun_edge_px = min_sun_edge_px.min(edge);
            }

            // Extreme points of every split (screen corners and edge points at
            // z0 and z1) across several sun directions prove both the bounding
            // sphere and the filter margin.
            let perimeter = [
                vec2(0.0, 0.0),
                vec2(vp.x * 0.5, 0.0),
                vec2(vp.x, 0.0),
                vec2(vp.x, vp.y * 0.5),
                vec2(vp.x, vp.y),
                vec2(vp.x * 0.5, vp.y),
                vec2(0.0, vp.y),
                vec2(0.0, vp.y * 0.5),
            ];
            let test_rots = [
                sun_rot,
                vec3(-90.0, 0.0, 0.0),
                vec3(-45.0, 0.0, 0.0),
                vec3(-30.0, 90.0, 0.0),
                vec3(-60.0, -135.0, 0.0),
                vec3(-15.0, 45.0, 0.0),
            ];
            for rot in test_rots {
                tree.set_rotation_degrees_3d(sun_id, rot);
                let sd = scene(&mut tree);
                let d_sun = sd.sun.unwrap();
                let d_sh = d_sun.shadow.expect("sun shadow");
                let d_views = &sd.shadow_views[d_sh.first as usize..][..d_sh.count as usize];
                for split_idx in 0..d_sh.count as usize {
                    let z0 = if split_idx == 0 {
                        near
                    } else {
                        d_sun.splits[split_idx - 1]
                    };
                    let z1 = d_sun.splits[split_idx];
                    for z in [z0, z1] {
                        for screen in perimeter {
                            let point = sd.camera.project_position(screen, z);
                            let edge = check_sun_point(
                                d_views[split_idx],
                                point,
                                &format!(
                                    "cfg {cfg_i} {mode:?} rot {rot:?} split {split_idx} z={z}"
                                ),
                            );
                            min_sun_edge_px = min_sun_edge_px.min(edge);
                        }
                    }
                }
            }
            tree.set_rotation_degrees_3d(sun_id, sun_rot);

            // A caster far toward the sun from a frustum point is never culled.
            let mid_pt = s
                .camera
                .project_position(vp * 0.5, 0.5 * (near + sun.splits[0]));
            let far_toward_sun = mid_pt + sun.toward * (max_dist * 25.0);
            tree.transform_3d_mut(caster_id).unwrap().position = far_toward_sun;
            let s_cast = scene(&mut tree);
            let frustum0 = s_cast.shadow_views[0].frustum();
            let mut out = Batches3D::default();
            s_cast.world.shadow_batches(&frustum0, &mut out);
            assert!(
                !out.instances.is_empty(),
                "cfg {cfg_i} {mode:?}: caster toward sun was culled"
            );

            // Moving the camera by less than a pixel preserves the texel grid.
            let v0 = s.shadow_views[0];
            let delta = vec3(range(-0.3, 0.3), range(-0.3, 0.3), range(-0.3, 0.3)) * v0.texel;
            tree.transform_3d_mut(cam_id).unwrap().position = cam_pos + delta;
            let s_moved = scene(&mut tree);
            let v1 = s_moved.shadow_views[0];
            assert!((v0.texel - v1.texel).abs() <= v0.texel * 1e-5);
            let tile = v0.rect[2] as f32;
            for _ in 0..10 {
                let p = cam_pos + vec3(range(-1.0, 1.0), range(-1.0, 1.0), range(-1.0, 1.0));
                let c0 = v0.projection * v0.view * p.extend(1.0);
                let c1 = v1.projection * v1.view * p.extend(1.0);
                let dx = (c1.x - c0.x) * 0.5 * tile;
                let dy = (c1.y - c0.y) * 0.5 * tile;
                assert!(
                    (dx - dx.round()).abs() < 1e-2 && (dy - dy.round()).abs() < 1e-2,
                    "cfg {cfg_i} {mode:?}: non-integer texel shift ({dx}, {dy})"
                );
            }
        }
    }
    assert!(
        min_sun_edge_px <= 5.5,
        "sun check stayed too far from edge ({min_sun_edge_px} px)"
    );

    // 2. Lamp shadows (spots, wide spots, omnis) packed together in one atlas.
    let mut tree = empty();
    tree.positional_shadow_size = 2048;
    struct LampMeta {
        pos: Vec3,
        range: f32,
        spot: Option<(Vec3, f32)>,
    }
    let mut lamp_meta: Vec<LampMeta> = Vec::new();
    for i in 0..5 {
        let pos = vec3(range(-3.0, 3.0), range(-2.0, 2.0), range(-5.0, 4.0));
        let rot = vec3(range(-80.0, 80.0), range(-180.0, 180.0), 0.0);
        let r = range(2.0, 15.0);
        let angle = if i < 4 {
            range(10.0, 88.0)
        } else {
            range(95.0, 170.0)
        };
        let id = add(
            &mut tree,
            Node::spot_light_3d(
                format!("S{i}"),
                SpotLight3D {
                    shadow_enabled: true,
                    spot_range: r,
                    spot_angle: angle,
                    ..Default::default()
                },
            )
            .with_position_3d(pos)
            .with_rotation_degrees_3d(rot),
        );
        let dir = tree.global_forward_3d(id);
        lamp_meta.push(LampMeta {
            pos,
            range: r,
            spot: Some((dir, angle)),
        });
    }
    for i in 0..3 {
        let pos = vec3(range(-3.0, 3.0), range(-2.0, 2.0), range(-5.0, 4.0));
        let r = range(2.0, 15.0);
        add(
            &mut tree,
            Node::omni_light_3d(
                format!("O{i}"),
                OmniLight3D {
                    shadow_enabled: true,
                    omni_range: r,
                    ..Default::default()
                },
            )
            .with_position_3d(pos),
        );
        lamp_meta.push(LampMeta {
            pos,
            range: r,
            spot: None,
        });
    }

    let s = scene(&mut tree);
    assert_eq!(s.lights.len(), lamp_meta.len());
    check_atlas_rects(&s.shadow_views, s.shadow_sizes[1]);

    let mut min_spot_edge_px = f32::INFINITY;
    let mut min_omni_edge_px = f32::INFINITY;
    for (idx, (lamp, meta)) in s.lights.iter().zip(&lamp_meta).enumerate() {
        let (pos, r, spot) = (meta.pos, meta.range, meta.spot);
        let sh = lamp.shadow.expect("lamp shadow");
        let views = &s.shadow_views[sh.first as usize..][..sh.count as usize];
        let lamp_near = (r * 0.005).min(0.05).max(r * 1e-5);
        if let Some((dir, angle_deg)) = spot
            && angle_deg <= 89.0
        {
            assert_eq!(sh.count, 1);
            let v = views[0];
            let tile = v.rect[2] as f32;
            let right = v.view.row(0).truncate();
            let up = v.view.row(1).truncate();
            let tan_a = angle_deg.to_radians().tan();
            let check_spot = |pt: Vec3, tag: &str| -> f32 {
                let clip = v.projection * v.view * pt.extend(1.0);
                assert!(clip.w > 0.0, "spot {idx} {tag}: w={}", clip.w);
                let ndc = clip.truncate() / clip.w;
                let px_x = (ndc.x * 0.5 + 0.5) * tile;
                let px_y = (ndc.y * 0.5 + 0.5) * tile;
                let edge = px_x.min(tile - px_x).min(px_y).min(tile - px_y);
                assert!(
                    edge >= 3.5,
                    "spot {idx} {tag}: px=({px_x}, {px_y}) edge={edge} in {tile}"
                );
                assert!(
                    ndc.z >= 0.0 && ndc.z <= 1.0,
                    "spot {idx} {tag}: z={}",
                    ndc.z
                );
                edge
            };
            for _ in 0..80 {
                let d = range(0.06_f32.min(r * 0.2), r * 0.99);
                let phi = range(0.0, std::f32::consts::TAU);
                let rad = range(0.0, 0.999) * d * tan_a;
                let pt = pos + dir * d + (right * phi.cos() + up * phi.sin()) * rad;
                let edge = check_spot(pt, "rand");
                min_spot_edge_px = min_spot_edge_px.min(edge);
            }
            // Points right on the cone rim along the view's right and up axes
            // touch the four edges of the square at the filter margin.
            let d_max = r * 0.99 * angle_deg.to_radians().cos();
            for d in [
                lamp_near * 1.1,
                (r * 0.25).min(d_max),
                (r * 0.5).min(d_max),
                d_max,
            ] {
                for axis in [right, -right, up, -up] {
                    let pt = pos + dir * d + axis * (d * tan_a);
                    let edge = check_spot(pt, "rim");
                    min_spot_edge_px = min_spot_edge_px.min(edge);
                }
            }
            continue;
        }
        // Omni or wide spot: 6 faces in +X, -X, +Y, -Y, +Z, -Z order.
        assert_eq!(sh.count, 6);
        let check_omni = |face: usize, pt: Vec3, tag: &str| -> f32 {
            let v = views[face];
            let tile = v.rect[2] as f32;
            let clip = v.projection * v.view * pt.extend(1.0);
            assert!(clip.w > 0.0, "omni {idx} face {face} {tag}: w={}", clip.w);
            let ndc = clip.truncate() / clip.w;
            let px_x = (ndc.x * 0.5 + 0.5) * tile;
            let px_y = (ndc.y * 0.5 + 0.5) * tile;
            let edge = px_x.min(tile - px_x).min(px_y).min(tile - px_y);
            assert!(
                edge >= 3.5,
                "omni {idx} face {face} {tag}: px=({px_x}, {px_y}) edge={edge} in {tile}"
            );
            assert!(
                ndc.z >= 0.0 && ndc.z <= 1.0,
                "omni {idx} face {face} {tag}: z={}",
                ndc.z
            );
            edge
        };
        for _ in 0..120 {
            let mut dir = vec3(range(-1.0, 1.0), range(-1.0, 1.0), range(-1.0, 1.0));
            if dir.length_squared() < 1e-4 {
                dir = Vec3::X;
            }
            dir = dir.normalize();
            let d = range(0.15_f32.min(r * 0.2), r * 0.99);
            let pt = pos + dir * d;
            let a = dir.abs();
            let face = if a.x >= a.y && a.x >= a.z {
                usize::from(dir.x < 0.0)
            } else if a.y >= a.z {
                2 + usize::from(dir.y < 0.0)
            } else {
                4 + usize::from(dir.z < 0.0)
            };
            let edge = check_omni(face, pt, "rand");
            min_omni_edge_px = min_omni_edge_px.min(edge);
        }
        // Cube seams (12 edge midpoints) and corners (8 vertices) checked on
        // every face they touch.
        let face_normals = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ];
        for sx in [-1.0_f32, 0.0, 1.0] {
            for sy in [-1.0_f32, 0.0, 1.0] {
                for sz in [-1.0_f32, 0.0, 1.0] {
                    let non_zero =
                        usize::from(sx != 0.0) + usize::from(sy != 0.0) + usize::from(sz != 0.0);
                    if non_zero < 2 {
                        continue;
                    }
                    let dir = vec3(sx, sy, sz).normalize();
                    let max_axis = dir.abs().max_element();
                    for d in [(lamp_near * 2.0).min(r * 0.25), r * 0.5, r * 0.99] {
                        let pt = pos + dir * d;
                        for (face, &normal) in face_normals.iter().enumerate() {
                            if dir.dot(normal) >= max_axis - 1e-5 {
                                let edge = check_omni(face, pt, "seam");
                                min_omni_edge_px = min_omni_edge_px.min(edge);
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(
        min_spot_edge_px <= 4.5,
        "spot check stayed too far from edge ({min_spot_edge_px} px)"
    );
    assert!(
        min_omni_edge_px <= 4.5,
        "omni check stayed too far from edge ({min_omni_edge_px} px)"
    );
}

#[test]
fn normal_map_changes_reach_render_world() {
    let mut tree = empty();
    let mesh = cube(&mut tree);
    let bump_a = tree
        .textures
        .create_linear(1, 1, vec![128, 128, 255, 255], true);
    let bump_b = tree
        .textures
        .create_linear(1, 1, vec![64, 128, 255, 255], true);
    let mat = tree.materials_3d.add(StandardMaterial3D::default());
    add(
        &mut tree,
        Node::mesh_instance_3d("Mesh", mesh).with_material_override(mat),
    );
    let mut last = scene(&mut tree);
    let mut step = |tree: &mut SceneTree| {
        let now = scene(tree);
        let (a, b) = (&last.world, &now.world);
        let mat_changed = a.materials[&mat].0 != b.materials[&mat].0;
        let out = (a.revision != b.revision, a.layout != b.layout, mat_changed);
        let current = b.materials[&mat].1.clone();
        last = now;
        (out, current)
    };
    assert_eq!(step(&mut tree).0, (false, false, false));

    // Each normal map field bumps revision and material version, not layout.
    tree.materials_3d.get_mut(mat).unwrap().normal_enabled = true;
    let (changed, current) = step(&mut tree);
    assert_eq!(changed, (true, false, true));
    assert!(current.normal_enabled);

    tree.materials_3d.get_mut(mat).unwrap().normal_scale = -1.5;
    let (changed, current) = step(&mut tree);
    assert_eq!(changed, (true, false, true));
    assert_eq!(current.normal_scale, -1.5);

    tree.materials_3d.get_mut(mat).unwrap().normal_texture = bump_a;
    let (changed, current) = step(&mut tree);
    assert_eq!(changed, (true, false, true));
    assert_eq!(current.normal_texture, bump_a);

    // Odd numbers in normal_scale stay finite-safe in RenderWorld3D and do not
    // cause spurious revision changes on unchanged frames.
    for odd in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        tree.materials_3d.get_mut(mat).unwrap().normal_scale = odd;
        assert_eq!(step(&mut tree).0, (true, false, true));
        assert_eq!(step(&mut tree).0, (false, false, false));
    }
    tree.materials_3d.get_mut(mat).unwrap().normal_scale = 1.0;
    let (changed, base) = step(&mut tree);
    assert_eq!(changed, (true, false, true));

    // Materials differing only in normal_enabled, normal_scale or normal_texture
    // are distinct and are not batched together.
    let other_switch = StandardMaterial3D {
        normal_enabled: !base.normal_enabled,
        ..base.clone()
    };
    let other_scale = StandardMaterial3D {
        normal_scale: 2.0,
        ..base.clone()
    };
    let other_tex = StandardMaterial3D {
        normal_texture: bump_b,
        ..base.clone()
    };
    assert_ne!(base, other_switch);
    assert_ne!(base, other_scale);
    assert_ne!(base, other_tex);

    let mut ids = vec![mat];
    for m in [other_switch, other_scale, other_tex] {
        let mid = tree.materials_3d.add(m);
        ids.push(mid);
        add(
            &mut tree,
            Node::mesh_instance_3d("Other", mesh).with_material_override(mid),
        );
    }
    let rendered = scene(&mut tree);
    let mut batches = Batches3D::default();
    rendered
        .world
        .batches(&rendered.camera.frustum(), &mut batches);
    assert_eq!(batches.opaque.len(), ids.len());
    let drawn_mats: Vec<Material3DId> = batches.opaque.iter().map(|b| b.material).collect();
    for mid in ids {
        assert!(drawn_mats.contains(&mid), "{drawn_mats:?}");
    }
}

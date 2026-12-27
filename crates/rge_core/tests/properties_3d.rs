//! Properties of 3D nodes by name: `node_types_3d` against the nodes.

use rge_core::prelude::*;
use rge_core::{
    MeshInstance3D, Property3D, Property3DKind, ResourceKind3D, node_type_3d, node_types_3d,
    resource_type_3d, resource_types_3d,
};

fn add(tree: &mut SceneTree, type_name: &str) -> NodeId {
    let kind = match type_name {
        "Node3D" => NodeKind::Node3D,
        "Camera3D" => NodeKind::Camera3D(Camera3D::default()),
        "MeshInstance3D" => NodeKind::MeshInstance3D(MeshInstance3D::default()),
        "DirectionalLight3D" => NodeKind::DirectionalLight3D(DirectionalLight3D::default()),
        "OmniLight3D" => NodeKind::OmniLight3D(OmniLight3D::default()),
        "SpotLight3D" => NodeKind::SpotLight3D(SpotLight3D::default()),
        "StaticBody3D" => NodeKind::StaticBody3D(Box::default()),
        "RigidBody3D" => NodeKind::RigidBody3D(Box::default()),
        "CharacterBody3D" => NodeKind::CharacterBody3D(Box::default()),
        "WorldEnvironment" => NodeKind::WorldEnvironment(Box::default()),
        other => panic!("{other} is not tested"),
    };
    tree.add_child(tree.root(), Node::new(type_name, kind))
}

/// A value that is not the default.
fn sample(p: &Property3D) -> Variant {
    match p.kind {
        Property3DKind::Bool => (p.default != "true").into(),
        Property3DKind::Float { min, max, .. } => (min + (max - min) / 4.0).into(),
        Property3DKind::Vec3 { .. } => vec3(0.25, 0.5, -0.75).into(),
        Property3DKind::Quat => Quat::from_xyzw(0.0, 0.6, 0.0, 0.8).into(),
        Property3DKind::Enum(names) => {
            let quoted = |n: &&&str| format!("\"{n}\"") != p.default;
            (*names.iter().find(quoted).expect("two names")).into()
        }
        Property3DKind::Color => Color::rgba(0.45, 0.1, 0.9, 0.5).into(),
        Property3DKind::Int { max, .. } => max.into(),
        Property3DKind::Vec2 { .. } => vec2(0.25, 0.5).into(),
        Property3DKind::Texture => TextureId(7).into(),
        Property3DKind::Resource(ResourceKind3D::Mesh) => MeshId(7).into(),
        Property3DKind::Resource(ResourceKind3D::Material) => Material3DId(7).into(),
        other => panic!("{other:?} is not tested"),
    }
}

#[test]
fn every_property_is_kept_and_changes_no_other() {
    for t in node_types_3d() {
        assert_eq!(node_type_3d(t.name).unwrap().name, t.name);
        for p in t.properties {
            let mut tree = SceneTree::new();
            let id = add(&mut tree, t.name);
            let before = |tree: &SceneTree| {
                let values = t.properties.iter().map(|q| tree.property_3d(id, q.name));
                values.collect::<Vec<_>>()
            };
            let old = before(&tree);
            let value = sample(p);
            assert!(
                tree.set_property_3d(id, p.name, value.clone()),
                "{}",
                p.name
            );
            let is_turn = |name| ["rotation", "rotation_degrees", "quaternion"].contains(&name);
            for (q, (old, new)) in t.properties.iter().zip(old.iter().zip(before(&tree))) {
                if q.name == p.name {
                    let new = new.unwrap();
                    match (new.as_vec3(), value.as_vec3()) {
                        // Radians are kept as degrees.
                        (Some(a), Some(b)) => assert!(a.distance(b) < 1e-6, "{a} {b}"),
                        _ => assert_eq!(new, value, "{}", p.name),
                    }
                } else if !(is_turn(q.name) && is_turn(p.name)) {
                    assert_eq!(*old, new, "{} changes {}", p.name, q.name);
                }
            }
        }
    }
}

#[test]
fn properties_are_those_of_the_methods() {
    let mut tree = SceneTree::new();
    let id = add(&mut tree, "Camera3D");
    assert!(tree.set_property_3d(id, "position", vec3(1.0, 2.0, 3.0)));
    assert!(tree.set_property_3d(id, "scale:z", 4));
    assert!(tree.set_property_3d(id, "rotation:y", 90f32.to_radians()));
    assert!(tree.set_property_3d(id, "rotation_degrees:x", 270.0));
    assert!(tree.set_property_3d(id, "projection", "orthogonal"));
    assert!(tree.set_property_3d(id, "keep_aspect", "keep_width"));
    let t = tree.transform_3d(id).unwrap();
    assert_eq!(t.position, vec3(1.0, 2.0, 3.0));
    assert_eq!(t.scale, vec3(1.0, 1.0, 4.0));
    let degrees = tree.rotation_degrees_3d(id);
    assert!(degrees.distance(vec3(270.0, 90.0, 0.0)) < 1e-4, "{degrees}");
    let camera = tree.camera_3d(id).unwrap();
    assert_eq!(camera.projection, Projection::Orthogonal);
    assert_eq!(camera.keep_aspect, KeepAspect::KeepWidth);
    assert_eq!(tree.property_3d(id, "position:y"), Some(2f32.into()));
    // The global transform follows, before the update and after.
    let above = tree.global_transform_3d(id);
    tree.update_transforms();
    assert_eq!(tree.global_transform_3d(id), above);
    assert_eq!(above.translation, vec3(1.0, 2.0, 3.0));
}

#[test]
fn what_does_not_fit_changes_nothing() {
    let mut tree = SceneTree::new();
    let camera = add(&mut tree, "Camera3D");
    let plain = add(&mut tree, "Node3D");
    let flat = tree.add_child(tree.root(), Node::node2d("Flat"));
    let wrong: [(NodeId, &str, Variant); 13] = [
        (camera, "fov", "wide".into()),
        (camera, "fov:x", 1.0.into()),
        (camera, "projection", "round".into()),
        (camera, "projection", 1.into()),
        (camera, "current", 1.into()),
        (camera, "position", Vec2::ONE.into()),
        (camera, "position:w", 1.0.into()),
        (camera, "position:x", Vec3::ONE.into()),
        (camera, "rotation", Quat::IDENTITY.into()),
        (camera, "quaternion", Vec3::ONE.into()),
        (camera, "colour", 1.0.into()),
        (plain, "fov", 60.0.into()),
        (flat, "position", Vec3::ONE.into()),
    ];
    for (id, name, value) in wrong {
        let old = (tree.camera_3d(id).cloned(), tree.transform_3d(id));
        assert!(!tree.set_property_3d(id, name, value), "{name}");
        assert_eq!(old, (tree.camera_3d(id).cloned(), tree.transform_3d(id)));
    }
    assert_eq!(tree.property_3d(plain, "fov"), None);
    assert_eq!(tree.property_3d(flat, "position"), None);
    tree.queue_free(plain);
    tree.process_step(0.1);
    assert_eq!(tree.property_3d(plain, "position"), None);
    assert!(!tree.set_property_3d(plain, "position", Vec3::ONE));
}

/// The same value again costs nothing, as with `set_transform_3d`.
#[test]
fn the_same_value_is_no_change() {
    let mut tree = SceneTree::new();
    let id = add(&mut tree, "Node3D");
    tree.set_property_3d(id, "rotation_degrees", vec3(0.0, 270.0, 0.0));
    tree.update_transforms();
    let before = tree.counters();
    tree.set_property_3d(id, "rotation_degrees", vec3(0.0, 270.0, 0.0));
    tree.set_property_3d(id, "position:x", 0.0);
    tree.update_transforms();
    assert_eq!(tree.counters().since(before).transforms_updated, 0);
}

/// Colors in every form that files have, and ids.
#[test]
fn lights_meshes_and_environments_have_properties() {
    let mut tree = SceneTree::new();
    let light = add(&mut tree, "DirectionalLight3D");
    for (value, expected) in [
        (Variant::from("#ff8000"), Color::hex(0xff8000)),
        ("#ff800080".into(), {
            let half = 128.0 / 255.0;
            Color::rgba(1.0, half, 0.0, half)
        }),
        (vec3(0.45, 0.1, 0.9).into(), Color::rgb(0.45, 0.1, 0.9)),
        (
            Quat::from_xyzw(0.1, 0.2, 0.3, 0.4).into(),
            Color::rgba(0.1, 0.2, 0.3, 0.4),
        ),
        (Color::RED.into(), Color::RED),
    ] {
        assert!(tree.set_property_3d(light, "light_color", value.clone()));
        let color = tree.directional_light_3d(light).unwrap().light_color;
        assert_eq!(color, expected, "{value:?}");
        assert_eq!(
            tree.property_3d(light, "light_color"),
            Some(expected.into())
        );
    }
    assert!(tree.set_property_3d(light, "position:y", 2.0));
    let wrong: [(&str, Variant); 5] = [
        ("light_color", "red".into()),
        ("light_color", 1.0.into()),
        ("light_color:x", 1.0.into()),
        ("light_energy", Color::RED.into()),
        ("mesh", MeshId(1).into()),
    ];
    for (name, value) in wrong {
        let old = *tree.directional_light_3d(light).unwrap();
        assert!(!tree.set_property_3d(light, name, value), "{name}");
        assert_eq!(*tree.directional_light_3d(light).unwrap(), old);
    }

    let shown = add(&mut tree, "MeshInstance3D");
    let mesh = tree.meshes.add(BoxMesh::default());
    let material = tree.materials_3d.add(StandardMaterial3D::default());
    assert!(tree.set_property_3d(shown, "mesh", mesh));
    assert!(tree.set_property_3d(shown, "material_override", material));
    let expected = MeshInstance3D {
        mesh,
        material_override: material,
        ..Default::default()
    };
    assert_eq!(*tree.mesh_instance_3d(shown).unwrap(), expected);
    assert!(!tree.set_property_3d(shown, "mesh", material));
    assert!(!tree.set_property_3d(shown, "mesh", "#crate"));
    assert_eq!(tree.property_3d(shown, "mesh"), Some(mesh.into()));

    // It has properties, but no place.
    let world = add(&mut tree, "WorldEnvironment");
    assert!(tree.set_property_3d(world, "background_mode", "color"));
    assert!(tree.set_property_3d(world, "ambient_light_energy", 2));
    let environment = tree.environment(world).unwrap();
    assert_eq!(environment.background_mode, rge_core::BackgroundMode::Color);
    assert_eq!(environment.ambient_light_energy, 2.0);
    assert!(!tree.set_property_3d(world, "position", Vec3::ONE));
    assert_eq!(tree.property_3d(world, "position"), None);
}

#[test]
fn types_of_resources_are_listed() {
    let names: Vec<_> = resource_types_3d().iter().map(|t| t.name).collect();
    let mut once = names.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), names.len());
    for t in resource_types_3d() {
        assert_eq!(resource_type_3d(t.name).unwrap().name, t.name);
        assert!(t.name.ends_with("Mesh") == (t.of == ResourceKind3D::Mesh));
        for p in t.properties {
            assert_eq!(t.property(p.name).unwrap().name, p.name);
            assert!(p.name != "type" && p.in_files);
        }
        // Each mesh but an `ArrayMesh` has one material.
        assert_eq!(
            t.of == ResourceKind3D::Mesh,
            t.property("material").is_some()
        );
    }
    assert!(resource_type_3d("ArrayMesh").is_none());
    assert!(node_type_3d("BoxMesh").is_none());
}

#[test]
fn lamps_and_materials_have_godot_sections_and_script_access() {
    let sections = |props: &[Property3D]| {
        let mut out = Vec::new();
        for p in props {
            if out.last() != Some(&p.section) {
                out.push(p.section);
            }
        }
        out
    };
    assert_eq!(
        sections(node_type_3d("DirectionalLight3D").unwrap().properties),
        ["Transform", "Light", "Shadow", "Directional Shadow"]
    );
    assert_eq!(
        sections(node_type_3d("OmniLight3D").unwrap().properties),
        ["Transform", "Light", "Shadow", "Omni"]
    );
    assert_eq!(
        sections(node_type_3d("SpotLight3D").unwrap().properties),
        ["Transform", "Light", "Shadow", "Spot"]
    );
    assert_eq!(
        sections(resource_type_3d("StandardMaterial3D").unwrap().properties),
        [
            "Albedo",
            "Metallic",
            "Roughness",
            "Emission",
            "Normal Map",
            "Shading",
            "Transparency",
            "Sampling",
            "UV1",
            "Vertex Color",
        ]
    );

    let mut tree = SceneTree::new();
    let sun = add(&mut tree, "DirectionalLight3D");
    assert!(tree.set_property_3d(sun, "light_specular", 0.25));
    assert_eq!(tree.directional_light_3d(sun).unwrap().light_specular, 0.25);
    assert!(!tree.set_property_3d(sun, "omni_range", 10.0));
    assert!(!tree.set_property_3d(sun, "spot_angle", 30.0));

    struct LampScript;
    impl Script for LampScript {
        fn ready(&mut self, ctx: &mut Ctx) {
            assert!(ctx.tree.set_property_3d(ctx.id, "light_color", "#ff8000"));
            assert!(ctx.tree.set_property_3d(ctx.id, "light_energy", 2.5));
            assert!(ctx.tree.set_property_3d(ctx.id, "light_specular", 0.75));
            if ctx.tree.omni_light_3d(ctx.id).is_some() {
                assert!(ctx.tree.set_property_3d(ctx.id, "omni_range", 12.0));
                assert!(ctx.tree.set_property_3d(ctx.id, "omni_attenuation", 2.0));
                assert!(!ctx.tree.set_property_3d(ctx.id, "spot_angle", 30.0));
            } else {
                assert!(ctx.tree.set_property_3d(ctx.id, "spot_range", 15.0));
                assert!(ctx.tree.set_property_3d(ctx.id, "spot_attenuation", 1.5));
                assert!(ctx.tree.set_property_3d(ctx.id, "spot_angle", 30.0));
                assert!(
                    ctx.tree
                        .set_property_3d(ctx.id, "spot_angle_attenuation", 2.5)
                );
                assert!(!ctx.tree.set_property_3d(ctx.id, "omni_range", 10.0));
            }
        }
    }

    let omni = tree.add_child(
        tree.root(),
        Node::omni_light_3d("Omni", OmniLight3D::default()).with_script(LampScript),
    );
    let spot = tree.add_child(
        tree.root(),
        Node::spot_light_3d("Spot", SpotLight3D::default()).with_script(LampScript),
    );
    tree.flush_ready();
    assert_eq!(
        *tree.omni_light_3d(omni).unwrap(),
        OmniLight3D {
            light_color: Color::hex(0xff8000),
            light_energy: 2.5,
            light_specular: 0.75,
            omni_range: 12.0,
            omni_attenuation: 2.0,
            ..Default::default()
        }
    );
    assert_eq!(
        *tree.spot_light_3d(spot).unwrap(),
        SpotLight3D {
            light_color: Color::hex(0xff8000),
            light_energy: 2.5,
            light_specular: 0.75,
            spot_range: 15.0,
            spot_attenuation: 1.5,
            spot_angle: 30.0,
            spot_angle_attenuation: 2.5,
            ..Default::default()
        }
    );
    assert_eq!(tree.property_3d(omni, "omni_range"), Some(12.0_f32.into()));
    assert_eq!(tree.property_3d(spot, "spot_angle"), Some(30.0_f32.into()));
    assert_eq!(tree.property_3d(omni, "spot_angle"), None);
    assert_eq!(tree.property_3d(spot, "omni_range"), None);
}

#[test]
fn shadow_properties_and_cast_shadow_work() {
    let mut tree = SceneTree::new();
    let sun = add(&mut tree, "DirectionalLight3D");
    let omni = add(&mut tree, "OmniLight3D");
    let spot = add(&mut tree, "SpotLight3D");
    let mesh = add(&mut tree, "MeshInstance3D");

    assert!(tree.set_property_3d(sun, "shadow_enabled", true));
    assert!(tree.set_property_3d(sun, "shadow_bias", 0.25));
    assert!(tree.set_property_3d(sun, "shadow_normal_bias", 1.5));
    assert!(tree.set_property_3d(sun, "shadow_opacity", 0.6));
    assert!(tree.set_property_3d(sun, "shadow_blur", 2.0));
    assert!(tree.set_property_3d(sun, "directional_shadow_mode", "parallel_2_splits"));
    assert!(tree.set_property_3d(sun, "directional_shadow_split_1", 0.15));
    assert!(tree.set_property_3d(sun, "directional_shadow_split_2", 0.35));
    assert!(tree.set_property_3d(sun, "directional_shadow_split_3", 0.65));
    assert!(tree.set_property_3d(sun, "directional_shadow_fade_start", 0.9));
    assert!(tree.set_property_3d(sun, "directional_shadow_max_distance", 250.0));
    let s = tree.directional_light_3d(sun).unwrap();
    assert!(s.shadow_enabled);
    assert_eq!(s.shadow_bias, 0.25);
    assert_eq!(s.shadow_normal_bias, 1.5);
    assert_eq!(s.shadow_opacity, 0.6);
    assert_eq!(s.shadow_blur, 2.0);
    assert_eq!(
        s.directional_shadow_mode,
        DirectionalShadowMode::Parallel2Splits
    );
    assert_eq!(s.directional_shadow_split_1, 0.15);
    assert_eq!(s.directional_shadow_split_2, 0.35);
    assert_eq!(s.directional_shadow_split_3, 0.65);
    assert_eq!(s.directional_shadow_fade_start, 0.9);
    assert_eq!(s.directional_shadow_max_distance, 250.0);

    assert!(tree.set_property_3d(omni, "shadow_enabled", true));
    assert!(tree.set_property_3d(omni, "shadow_bias", 0.05));
    assert!(tree.set_property_3d(omni, "shadow_opacity", 0.5));
    assert!(!tree.set_property_3d(omni, "directional_shadow_mode", "orthogonal"));
    assert_eq!(tree.property_3d(omni, "shadow_enabled"), Some(true.into()));

    assert!(tree.set_property_3d(spot, "shadow_enabled", true));
    assert!(tree.set_property_3d(spot, "shadow_blur", 0.5));
    assert_eq!(tree.spot_light_3d(spot).unwrap().shadow_blur, 0.5);

    for (text, expected) in [
        ("off", ShadowCasting::Off),
        ("on", ShadowCasting::On),
        ("double_sided", ShadowCasting::DoubleSided),
        ("shadows_only", ShadowCasting::ShadowsOnly),
    ] {
        assert!(tree.set_property_3d(mesh, "cast_shadow", text));
        assert_eq!(tree.mesh_instance_3d(mesh).unwrap().cast_shadow, expected);
        assert_eq!(tree.property_3d(mesh, "cast_shadow"), Some(text.into()));
    }
    assert!(!tree.set_property_3d(mesh, "cast_shadow", "none"));
    assert!(!tree.set_property_3d(sun, "directional_shadow_mode", "invalid"));
}

#[test]
fn normal_map_properties_have_godot_defaults_and_range() {
    let material = resource_type_3d("StandardMaterial3D").unwrap();
    let enabled = material.property("normal_enabled").unwrap();
    let scale = material.property("normal_scale").unwrap();
    let texture = material.property("normal_texture").unwrap();

    assert_eq!(enabled.section, "Normal Map");
    assert_eq!(enabled.kind, Property3DKind::Bool);
    assert_eq!(enabled.default, "false");
    assert_eq!(enabled.since, 6);

    assert_eq!(scale.section, "Normal Map");
    assert_eq!(
        scale.kind,
        Property3DKind::Float {
            min: -16.0,
            max: 16.0,
            step: 0.01,
        }
    );
    assert_eq!(scale.default, "1");
    assert_eq!(scale.since, 6);

    assert_eq!(texture.section, "Normal Map");
    assert_eq!(texture.kind, Property3DKind::Texture);
    assert_eq!(texture.default, "");
    assert_eq!(texture.since, 6);

    let default = StandardMaterial3D::default();
    assert!(!default.normal_enabled);
    assert_eq!(default.normal_scale, 1.0);
    assert_eq!(default.normal_texture, TextureId::WHITE);
}

#[test]
fn material_textures_have_godot_defaults_and_channels() {
    let material = resource_type_3d("StandardMaterial3D").unwrap();
    for (name, section, default) in [
        ("metallic_texture", "Metallic", ""),
        ("metallic_texture_channel", "Metallic", "\"red\""),
        ("roughness_texture", "Roughness", ""),
        ("roughness_texture_channel", "Roughness", "\"red\""),
        ("emission_operator", "Emission", "\"add\""),
        ("emission_texture", "Emission", ""),
        ("alpha_scissor_threshold", "Transparency", "0.5"),
    ] {
        let property = material.property(name).unwrap();
        assert_eq!(
            (property.section, property.default, property.since),
            (section, default, 7),
            "{name}"
        );
    }
    let channel = material.property("roughness_texture_channel").unwrap();
    assert_eq!(
        channel.kind,
        Property3DKind::Enum(&["red", "green", "blue", "alpha", "grayscale"])
    );
}

#[test]
fn bodies_have_a_shape() {
    let mut tree = SceneTree::new();
    let floor = add(&mut tree, "StaticBody3D");
    assert_eq!(
        tree.static_body_3d(floor).unwrap().shape,
        Shape3D::default()
    );
    assert!(tree.set_property_3d(floor, "shape", "world_boundary"));
    let shape = tree.static_body_3d(floor).unwrap().shape;
    assert_eq!(shape, Shape3D::world_boundary());

    let ball = add(&mut tree, "RigidBody3D");
    assert!(tree.set_property_3d(ball, "shape", "sphere"));
    assert!(tree.set_property_3d(ball, "shape_radius", 2));
    assert!(tree.set_property_3d(ball, "linear_velocity:y", 3));
    let body = tree.rigid_body_3d(ball).unwrap();
    assert_eq!(body.shape, Shape3D::sphere(2.0));
    assert_eq!(body.linear_velocity, vec3(0.0, 3.0, 0.0));
    assert!(!tree.set_property_3d(ball, "shape", "cone"));

    let player = add(&mut tree, "CharacterBody3D");
    let shape = tree.character_body_3d(player).unwrap().shape;
    assert_eq!(shape, Shape3D::capsule(0.5, 2.0));
    assert!(!tree.set_property_3d(player, "mass", 2));
    assert!(tree.rigid_body_3d(player).is_none());
}

#[test]
fn builders_set_the_layers_of_3d_bodies() {
    let shape = Shape3D::default();
    for node in [
        Node::static_body_3d("A", shape),
        Node::rigid_body_3d("B", RigidBody3D::new(shape)),
        Node::character_body_3d("C", CharacterBody3D::new(shape)),
    ] {
        let mut tree = SceneTree::new();
        let node = node.with_collision_layer(6).with_collision_mask(5);
        let id = tree.add_child(tree.root(), node);
        let bits = match &tree.node(id).unwrap().kind {
            NodeKind::StaticBody3D(b) => (b.collision_layer, b.collision_mask),
            NodeKind::RigidBody3D(b) => (b.collision_layer, b.collision_mask),
            NodeKind::CharacterBody3D(b) => (b.collision_layer, b.collision_mask),
            _ => unreachable!(),
        };
        assert_eq!(bits, (6, 5));
    }
}

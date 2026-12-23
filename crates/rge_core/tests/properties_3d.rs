//! Properties of 3D nodes by name: `node_types_3d` against the nodes.

use rge_core::prelude::*;
use rge_core::{Property3D, Property3DKind, node_type_3d, node_types_3d};

fn add(tree: &mut SceneTree, type_name: &str) -> NodeId {
    let kind = match type_name {
        "Node3D" => NodeKind::Node3D,
        "Camera3D" => NodeKind::Camera3D(Camera3D::default()),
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

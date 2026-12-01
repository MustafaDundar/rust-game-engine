//! Ray queries (`intersect_ray`, `intersect_point`) and `RayCast2D` nodes.

use rge_core::prelude::*;
use rge_core::{TileCollision, TileMapLayer, TileSet};

const DT: f32 = 1.0 / 60.0;

fn rect(w: f32, h: f32) -> Shape2D {
    Shape2D::Rect { size: vec2(w, h) }
}

fn wall(tree: &mut SceneTree, name: &str, at: Vec2, size: Vec2) -> NodeId {
    let root = tree.root();
    tree.add_child(
        root,
        Node::static_body(name, rect(size.x, size.y)).with_position(at),
    )
}

#[test]
fn rays_hit_the_nearest_body_with_its_normal() {
    let mut tree = SceneTree::new();
    let far = wall(&mut tree, "Far", vec2(300.0, 0.0), vec2(20.0, 200.0));
    let near = wall(&mut tree, "Near", vec2(100.0, 0.0), vec2(20.0, 200.0));
    tree.flush_ready();

    let hit = tree
        .intersect_ray(&RayQuery::new(Vec2::ZERO, vec2(400.0, 0.0)))
        .unwrap();
    assert_eq!(hit.collider, near);
    assert_eq!(hit.position, vec2(90.0, 0.0));
    assert_eq!(hit.normal, vec2(-1.0, 0.0));

    // Coming from the other side hits the far wall's right face.
    let hit = tree
        .intersect_ray(&RayQuery::new(vec2(500.0, 0.0), vec2(0.0, 0.0)))
        .unwrap();
    assert_eq!(
        (hit.collider, hit.position, hit.normal),
        (far, vec2(310.0, 0.0), vec2(1.0, 0.0))
    );

    // Too short to reach anything.
    assert!(
        tree.intersect_ray(&RayQuery::new(Vec2::ZERO, vec2(80.0, 0.0)))
            .is_none()
    );
    // Excluded bodies are skipped.
    let hit = tree
        .intersect_ray(&RayQuery::new(Vec2::ZERO, vec2(400.0, 0.0)).with_exclude([near]))
        .unwrap();
    assert_eq!(hit.collider, far);
}

#[test]
fn masks_areas_and_starting_inside() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let ghost = tree.add_child(
        root,
        Node::static_body("Ghost", rect(20.0, 20.0))
            .with_position(vec2(50.0, 0.0))
            .with_collision_layer(2),
    );
    let zone = tree.add_child(
        root,
        Node::area("Zone", rect(20.0, 20.0)).with_position(vec2(100.0, 0.0)),
    );
    let block = wall(&mut tree, "Block", vec2(0.0, 0.0), vec2(40.0, 40.0));
    tree.flush_ready();

    let ray = |from: Vec2| RayQuery::new(from, vec2(400.0, 0.0));
    // From inside Block: ignored unless hit_from_inside.
    assert_eq!(
        tree.intersect_ray(&ray(Vec2::ZERO)).unwrap().collider,
        ghost
    );
    let inside = tree
        .intersect_ray(&ray(Vec2::ZERO).with_hit_from_inside(true))
        .unwrap();
    assert_eq!(
        (inside.collider, inside.position, inside.normal),
        (block, Vec2::ZERO, Vec2::ZERO)
    );
    // Layer 2 is masked out; the area is only seen when asked for.
    assert!(tree.intersect_ray(&ray(Vec2::ZERO).with_mask(1)).is_none());
    let hit = tree
        .intersect_ray(&ray(Vec2::ZERO).with_mask(1).with_areas(true))
        .unwrap();
    assert_eq!((hit.collider, hit.position), (zone, vec2(90.0, 0.0)));
    let hit = tree.intersect_ray(&ray(vec2(60.0, 0.0)).with_areas(true).with_bodies(false));
    assert_eq!(hit.unwrap().collider, zone);

    assert_eq!(tree.intersect_point(vec2(5.0, 5.0), u32::MAX), vec![block]);
    assert_eq!(tree.intersect_point(vec2(50.0, 0.0), 1), vec![]);
    assert_eq!(tree.intersect_point(vec2(50.0, 0.0), 2), vec![ghost]);
}

#[test]
fn rays_hit_circles_turned_boxes_and_tiles() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let ball = tree.add_child(
        root,
        Node::static_body("Ball", Shape2D::Circle { radius: 10.0 }).with_position(vec2(0.0, 100.0)),
    );
    let diamond = tree.add_child(
        root,
        Node::static_body("Diamond", rect(20.0, 20.0))
            .with_position(vec2(100.0, 100.0))
            .with_rotation(std::f32::consts::FRAC_PI_4),
    );
    let mut layer = TileMapLayer::new(
        TileSet::new(TextureId::WHITE, (16, 16), (8, 5))
            .with_collision((0, 0), TileCollision::Solid),
    );
    layer.set_cell((12, 6), (0, 0)); // x 192..208, y 96..112
    let map = tree.add_child(root, Node::tilemap("Map", layer));
    tree.flush_ready();

    let down = |x: f32| RayQuery::new(vec2(x, 0.0), vec2(x, 300.0));
    let hit = tree.intersect_ray(&down(0.0)).unwrap();
    assert_eq!(
        (hit.collider, hit.position, hit.normal),
        (ball, vec2(0.0, 90.0), vec2(0.0, -1.0))
    );

    // The diamond's top corner is 14.14 px above its center; its faces are at 45°.
    let hit = tree.intersect_ray(&down(105.0)).unwrap();
    assert_eq!(hit.collider, diamond);
    let top = 100.0 - 10.0 * std::f32::consts::SQRT_2;
    assert!(
        (hit.position.y - (top + 5.0)).abs() < 1e-3,
        "{:?}",
        hit.position
    );
    let d = std::f32::consts::FRAC_1_SQRT_2;
    assert!(hit.normal.distance(vec2(d, -d)) < 1e-4, "{:?}", hit.normal);

    let hit = tree.intersect_ray(&down(200.0)).unwrap();
    assert_eq!((hit.collider, hit.position), (map, vec2(200.0, 96.0)));
}

#[test]
fn raycast_nodes_update_each_physics_frame() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let floor = wall(&mut tree, "Floor", vec2(0.0, 100.0), vec2(400.0, 20.0));
    let player = tree.add_child(
        root,
        Node::character_body("Player", rect(20.0, 20.0)).with_position(vec2(0.0, 40.0)),
    );
    let ray = tree.add_child(player, Node::raycast("Feet", vec2(0.0, 60.0)));
    tree.physics_step(DT);

    // The ray starts inside its own body but ignores it (exclude_parent).
    let r = tree.raycast(ray).unwrap();
    assert!(r.is_colliding());
    assert_eq!(r.collider(), Some(floor));
    assert_eq!(r.collision_point(), vec2(0.0, 90.0));
    assert_eq!(r.collision_normal(), vec2(0.0, -1.0));

    // Moving the player off the floor clears it on the next physics frame…
    tree.node_mut(player).unwrap().transform.position = vec2(300.0, 40.0);
    assert!(tree.raycast(ray).unwrap().is_colliding());
    tree.physics_step(DT);
    assert!(!tree.raycast(ray).unwrap().is_colliding());
    assert_eq!(tree.raycast(ray).unwrap().collision_point(), Vec2::ZERO);

    // …or right away with force_raycast_update.
    tree.node_mut(player).unwrap().transform.position = vec2(0.0, 40.0);
    tree.force_raycast_update(ray);
    assert!(tree.raycast(ray).unwrap().is_colliding());

    // Exceptions and disabling.
    tree.raycast_mut(ray).unwrap().add_exception(floor);
    tree.force_raycast_update(ray);
    assert!(!tree.raycast(ray).unwrap().is_colliding());
    let r = tree.raycast_mut(ray).unwrap();
    r.clear_exceptions();
    r.enabled = false;
    tree.force_raycast_update(ray);
    assert!(!tree.raycast(ray).unwrap().is_colliding());

    // Rays turn with their node: point it right, at a wall.
    let w = wall(&mut tree, "Wall", vec2(100.0, 40.0), vec2(20.0, 100.0));
    tree.raycast_mut(ray).unwrap().enabled = true;
    tree.node_mut(ray).unwrap().transform.rotation = -std::f32::consts::FRAC_PI_2;
    tree.physics_step(DT);
    let r = tree.raycast(ray).unwrap();
    assert_eq!(r.collider(), None, "60 px is too short to reach x = 90");
    tree.raycast_mut(ray).unwrap().target_position = vec2(0.0, 120.0);
    tree.force_raycast_update(ray);
    let hit = tree.raycast(ray).unwrap().hit().unwrap();
    assert_eq!(hit.collider, w);
    assert!(
        hit.position.distance(vec2(90.0, 40.0)) < 1e-3,
        "{:?}",
        hit.position
    );
}

#[cfg(feature = "scene")]
#[test]
fn raycasts_load_and_save_in_scene_files() {
    use rge_core::PackedScene;

    let text = r#"(
        name: "Player", type: "CharacterBody2D", shape: Rect(size: (20, 20)),
        children: [
            (name: "Ledge", type: "RayCast2D", target_position: (30, 40), collision_mask: 5,
             collide_with_areas: true, exclude_parent: false),
        ],
    )"#;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let player = tree.add_child(root, node);
    tree.flush_ready();
    let ray = tree.get_node_from(player, "Ledge").unwrap();
    let r = tree.raycast(ray).unwrap();
    assert_eq!(r.target_position, vec2(30.0, 40.0));
    assert_eq!(r.collision_mask, 5);
    assert!(r.collide_with_areas && !r.exclude_parent && r.enabled);

    let saved = PackedScene::pack(&tree, player, ".")
        .unwrap()
        .to_ron()
        .unwrap();
    assert!(saved.contains("target_position: (30.0, 40.0)"), "{saved}");
    assert!(saved.contains("collide_with_areas: true"), "{saved}");
    assert!(
        !saved.contains("collide_with_bodies"),
        "defaults are not written: {saved}"
    );
}

//! The display safe area and `CanvasLayer::follow_safe_area`.

use rge_core::prelude::*;

#[test]
fn rect2_basics() {
    let a = Rect2::new(vec2(0.0, 0.0), vec2(10.0, 10.0));
    let b = Rect2::new(vec2(5.0, -5.0), vec2(10.0, 10.0));
    assert_eq!(a.end(), vec2(10.0, 10.0));
    assert_eq!(a.center(), vec2(5.0, 5.0));
    assert!(a.has_point(vec2(0.0, 0.0)));
    assert!(!a.has_point(vec2(10.0, 5.0)));
    assert_eq!(
        a.intersection(&b),
        Rect2::new(vec2(5.0, 0.0), vec2(5.0, 5.0))
    );
    let far = Rect2::new(vec2(50.0, 50.0), vec2(1.0, 1.0));
    assert_eq!(a.intersection(&far).size, Vec2::ZERO);
    assert_eq!(a.grow(2.0), Rect2::new(vec2(-2.0, -2.0), vec2(14.0, 14.0)));
}

fn pos(tree: &SceneTree, id: NodeId) -> Vec2 {
    tree.global_transform(id).translation
}

fn hud(follow: bool) -> (SceneTree, NodeId, NodeId, NodeId) {
    let mut tree = SceneTree::new();
    tree.set_viewport_size(vec2(800.0, 400.0));
    let layer = tree.add_child(
        tree.root(),
        Node::canvas_layer("Hud", 1).with_follow_safe_area(follow),
    );
    let button = tree.add_child(
        layer,
        Node::rect("Button", vec2(50.0, 50.0), Color::WHITE)
            .with_anchor(vec2(0.0, 1.0))
            .with_position(vec2(10.0, -60.0)),
    );
    let corner = tree.add_child(
        layer,
        Node::rect("Corner", vec2(10.0, 10.0), Color::WHITE)
            .with_anchor(vec2(1.0, 0.0))
            .with_position(vec2(-20.0, 10.0)),
    );
    // Not anchored: placed from the safe area's top-left, with a child.
    let panel = tree.add_child(
        layer,
        Node::rect("Panel", vec2(100.0, 40.0), Color::WHITE).with_position(vec2(12.0, 12.0)),
    );
    let label = tree.add_child(
        panel,
        Node::label("Coins", "0", 16.0, Color::WHITE)
            .with_anchor(vec2(1.0, 0.0))
            .with_position(vec2(4.0, 4.0)),
    );
    tree.update_transforms();
    (tree, button, corner, label)
}

#[test]
fn the_whole_window_is_safe_by_default() {
    let (tree, button, _, label) = hud(true);
    assert_eq!(tree.display_safe_area(), tree.viewport_rect());
    assert_eq!(tree.viewport_safe_area(), tree.viewport_rect());
    assert_eq!(pos(&tree, button), vec2(10.0, 340.0));
    assert_eq!(pos(&tree, label), vec2(816.0, 16.0));
}

#[test]
fn anchors_follow_the_safe_area_in_a_layer_that_asks_for_it() {
    let (mut tree, button, corner, label) = hud(true);
    // A landscape phone: a notch on the left, the home indicator at the bottom.
    tree.set_window_safe_area(Some(Rect2::new(vec2(44.0, 0.0), vec2(712.0, 379.0))));
    assert_eq!(
        tree.viewport_safe_area(),
        Rect2::new(vec2(44.0, 0.0), vec2(712.0, 379.0))
    );
    assert_eq!(pos(&tree, button), vec2(54.0, 319.0));
    assert_eq!(pos(&tree, corner), vec2(736.0, 10.0));
    // The panel starts at the safe area's corner; its child moves with it and
    // anchors to the size of the safe area, without the corner added twice.
    assert_eq!(pos(&tree, label), vec2(44.0 + 12.0 + 712.0 + 4.0, 16.0));
    // The cached transforms agree with the computed ones.
    tree.update_transforms();
    let node = tree.node(button).unwrap();
    assert_eq!(node.global_position(), vec2(54.0, 319.0));
    let node = tree.node(label).unwrap();
    assert_eq!(node.global_position(), vec2(772.0, 16.0));
}

#[test]
fn other_layers_keep_using_the_whole_viewport() {
    let (mut tree, button, _, _) = hud(false);
    tree.set_window_safe_area(Some(Rect2::new(vec2(44.0, 0.0), vec2(712.0, 379.0))));
    assert_eq!(pos(&tree, button), vec2(10.0, 340.0));
}

#[test]
fn the_safe_area_is_scaled_into_the_viewport() {
    let mut tree = SceneTree::new();
    tree.set_content_scale(ContentScale::canvas_items(400.0, 200.0));
    // A 2x window: 800x400 pixels show the 400x200 viewport.
    tree.set_window_size(vec2(800.0, 400.0), 1.0);
    tree.set_window_safe_area(Some(Rect2::new(vec2(80.0, 0.0), vec2(640.0, 360.0))));
    assert_eq!(
        tree.viewport_safe_area(),
        Rect2::new(vec2(40.0, 0.0), vec2(320.0, 180.0))
    );
    // A safe area larger than the window is clipped to it.
    tree.set_window_safe_area(Some(Rect2::new(vec2(-10.0, -10.0), vec2(900.0, 900.0))));
    assert_eq!(
        tree.display_safe_area(),
        Rect2::new(Vec2::ZERO, vec2(800.0, 400.0))
    );
    assert_eq!(tree.viewport_safe_area(), tree.viewport_rect());
}

#[cfg(feature = "scene")]
#[test]
fn follow_safe_area_round_trips_through_scene_files() {
    let (mut tree, _, _, _) = hud(true);
    let layer = tree.get_node("Hud").unwrap();
    use rge_core::PackedScene;
    let saved = PackedScene::pack(&tree, layer, ".").unwrap();
    let text = saved.to_ron().unwrap();
    assert!(text.contains("follow_safe_area"), "{text}");
    let node = PackedScene::parse(&text, ".")
        .unwrap()
        .instantiate(&mut tree)
        .unwrap();
    let id = tree.add_child(tree.root(), node);
    assert!(matches!(
        tree.node(id).unwrap().kind,
        NodeKind::CanvasLayer {
            follow_safe_area: true,
            ..
        }
    ));
}

/// Layers in the safe area: `global_transform` has them moved with it, but an
/// update stores what is in them as if they were not, and areas look there. Only
/// for `CollisionPolygon2D`s they look where `global_transform` says.
#[test]
fn areas_and_bodies_in_nested_layers_meet_as_before() {
    let mut tree = SceneTree::new();
    tree.set_window_size(vec2(800.0, 400.0), 1.0);
    tree.set_window_safe_area(Some(Rect2::new(vec2(100.0, 0.0), vec2(700.0, 400.0))));
    let root = tree.root();
    let outer = Node::canvas_layer("Outer", 1).with_follow_safe_area(true);
    let outer = tree.add_child(root, outer);
    let inner = tree.add_child(outer, Node::canvas_layer("Inner", 2));
    let circle = Shape2D::Circle { radius: 5.0 };
    let square = [(-5.0, -5.0), (5.0, -5.0), (5.0, 5.0), (-5.0, 5.0)].map(Vec2::from);
    let area = |tree: &mut SceneTree, parent, y: f32| {
        let area = Node::area("Area", circle).with_position(vec2(50.0, y));
        tree.add_child(parent, area)
    };
    let body = |tree: &mut SceneTree, parent, at: Vec2| {
        tree.add_child(parent, Node::static_body("Body", circle).with_position(at))
    };
    let a = area(&mut tree, root, 100.0);
    let in_a = body(&mut tree, inner, vec2(50.0, 100.0));
    let b = area(&mut tree, inner, 200.0);
    let in_b = body(&mut tree, root, vec2(50.0, 200.0));
    let polygon = Node::collision_polygon("Polygon", square.to_vec());
    tree.add_child(b, polygon);
    let at_polygon = body(&mut tree, root, vec2(150.0, 200.0));
    tree.physics_step(1.0 / 60.0);
    assert_eq!(pos(&tree, in_a), vec2(150.0, 100.0));
    assert_eq!(tree.get_overlapping_bodies(a), [in_a]);
    assert_eq!(tree.get_overlapping_bodies(b), [in_b, at_polygon]);
}

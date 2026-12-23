//! Drawing one scene tree inside another.

use rge_core::prelude::*;
use rge_core::{CanvasView, DrawItem, DrawList, TextureUpload, TileSet};

const VIEW: CanvasView = CanvasView {
    size: vec2(200.0, 100.0),
    scale: 2.0,
    center: vec2(50.0, 20.0),
    zoom: 3.0,
};

fn rect(name: &str) -> Node {
    Node::rect(name, vec2(10.0, 10.0), Color::WHITE)
}

fn scene() -> SceneTree {
    let mut tree = SceneTree::new();
    tree.set_window_size(vec2(1280.0, 720.0), 1.0);
    let root = tree.root();
    for node in [
        rect("World").with_position(vec2(50.0, 20.0)),
        Node::camera("Camera").with_position(vec2(900.0, 900.0)),
        Node::canvas_layer("Hud", 1).with_child(rect("Bar").with_position(vec2(50.0, 20.0))),
    ] {
        tree.add_child(root, node);
    }
    tree.refresh();
    tree
}

/// The middle of an item in the picture.
fn place(list: &DrawList, item: &DrawItem) -> Vec2 {
    let at = item.transform.transform_point2(Vec2::splat(0.5));
    if item.screen_space {
        return at;
    }
    (at - list.camera_center) * list.camera_zoom + list.viewport * 0.5
}

#[test]
fn a_view_replaces_the_camera_for_world_and_layers() {
    let mut tree = scene();
    let list = tree.draw_list_in(VIEW);
    assert_eq!(list.viewport, VIEW.size);
    assert_eq!(list.stretch.window, vec2(400.0, 200.0));
    let places: Vec<Vec2> = list.items.iter().map(|i| place(&list, i)).collect();
    // Both rectangles start in the middle and are 30 pixels wide.
    assert_eq!(places, [vec2(115.0, 65.0); 2]);
    assert!(list.items.iter().any(|i| i.screen_space));
    // Everything is as before afterwards.
    assert_eq!(tree.viewport_size(), vec2(1280.0, 720.0));
    let list = tree.draw_list();
    assert_eq!(list.camera_center, vec2(900.0, 900.0));
    assert_eq!(list.viewport, vec2(1280.0, 720.0));
}

#[test]
fn clips_of_layers_move_along() {
    let mut tree = scene();
    let root = tree.root();
    let content = rect("Tall").with_min_size(vec2(10.0, 500.0));
    let list = Node::scroll_container("List", vec2(40.0, 30.0)).with_child(content);
    let hud = Node::canvas_layer("Top", 2).with_child(list.with_position(vec2(50.0, 20.0)));
    tree.add_child(root, hud);
    tree.refresh();
    let list = tree.draw_list_in(VIEW);
    let clip = list.items.iter().find_map(|i| i.clip).expect("clipped");
    assert_eq!(clip[..2], [100.0, 50.0]);
    assert_eq!(clip[3], 50.0 + 30.0 * 3.0);
}

#[test]
fn tile_maps_are_cut_to_the_view() {
    let mut tree = SceneTree::new();
    tree.set_window_size(vec2(100.0, 100.0), 1.0);
    let texture = tree.textures.create_rgba(16, 16, vec![255; 1024], true);
    let mut map = rge_core::TileMapLayer::new(TileSet::new(texture, (16, 16), (1, 1)));
    for x in 0..200 {
        map.set_cell((x, 0), (0, 0));
    }
    let root = tree.root();
    let layer = Node::canvas_layer("Layer", 1).with_child(Node::tilemap("Map", map));
    tree.add_child(root, layer);
    tree.refresh();
    // Far outside of the game's window.
    let view = CanvasView {
        size: vec2(64.0, 64.0),
        scale: 1.0,
        center: vec2(1600.0, 0.0),
        zoom: 1.0,
    };
    let count = tree.draw_list_in(view).items.len();
    assert!((4..=8).contains(&count), "{count} tiles");
}

#[test]
fn text_is_drawn_for_the_zoom() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    tree.add_child(root, Node::label("Label", "O", 20.0, Color::WHITE));
    tree.refresh();
    let mut atlas = |zoom: f32| -> [f32; 4] {
        let view = CanvasView { zoom, ..VIEW };
        tree.draw_list_in(view).items[0].uv
    };
    let width = |uv: [f32; 4]| (uv[2] - uv[0]).abs() * 1024.0;
    let (small, large) = (width(atlas(0.5)), width(atlas(2.0)));
    assert!(large > small * 3.0, "{small} and {large} texels");
    // More would only fill the atlas.
    assert_eq!(atlas(4.0), atlas(30.0));
}

#[test]
fn a_scene_in_a_texture_does_not_act() {
    let mut tree = SceneTree::new();
    let mut other = scene();
    let root = other.root();
    other.clear_color = Color::rgb(1.0, 0.0, 0.0);
    other.add_child(root, Node::canvas_modulate("Night", Color::BLACK));
    let theirs = other.textures.create_rgba(1, 1, vec![255; 4], true);
    let picture = tree.textures.create_rgba(1, 1, vec![0; 4], true);
    tree.draw_scene(picture, &mut other, VIEW);
    assert_eq!(tree.textures.size(picture), Some((400, 200)));
    // A second picture before the frame replaces the first, not its uploads.
    let more = other.textures.create_rgba(1, 1, vec![255; 4], true);
    tree.draw_scene(picture, &mut other, VIEW);
    let list = tree.draw_list();
    assert!(list.items.is_empty() && list.lighting.is_none());
    assert_ne!(list.clear_color, other.clear_color);
    let [shown] = &list.scene_textures[..] else {
        panic!("{} pictures", list.scene_textures.len());
    };
    assert_eq!((shown.texture, shown.size), (picture, (400, 200)));
    assert!(shown.list.lighting.is_some());
    let ids = |uploads: &[TextureUpload]| uploads.iter().map(|u| u.id).collect::<Vec<_>>();
    assert_eq!(ids(&shown.uploads), [theirs, more]);
    assert_eq!(ids(&tree.textures.take_pending()), [picture]);
    // Once is enough.
    assert!(tree.draw_list().scene_textures.is_empty());
}

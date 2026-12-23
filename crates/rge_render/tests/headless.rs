//! Drawing without a window. Needs a software Vulkan driver (Mesa's lavapipe):
//! without one the tests fail in CI and say that they are skipped elsewhere.

use std::io::Write;

use rge_core::prelude::*;
use rge_core::{CanvasView, DrawList, Image, Material};
use rge_render::Renderer;

fn renderer(width: u32, height: u32) -> Option<Renderer> {
    match pollster::block_on(Renderer::new_headless(width, height, true)) {
        Ok(renderer) => Some(renderer),
        Err(e) => {
            let ci = std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "false");
            assert!(!ci, "no software graphics driver: {e}");
            let _ = writeln!(std::io::stderr(), "SKIPPED, nothing was drawn: {e}");
            None
        }
    }
}

fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * image.width + x) * 4) as usize;
    image.rgba[at..at + 4].try_into().expect("four channels")
}

/// A red 20 x 10 rectangle with its corner at (10, 5), on blue.
fn scene(size: Vec2) -> DrawList {
    let mut tree = SceneTree::new();
    tree.clear_color = Color::rgb(0.0, 0.0, 1.0);
    tree.set_window_size(size, 1.0);
    let root = tree.root();
    let rect = Node::rect("Rect", vec2(20.0, 10.0), Color::rgb(1.0, 0.0, 0.0));
    tree.add_child(root, rect.with_position(vec2(10.0, 5.0)));
    tree.update_transforms();
    tree.draw_list()
}

#[test]
fn draws_into_an_image() {
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    // 70 pixels: a row of the read-back buffer is longer than one of the image.
    let Some(mut renderer) = renderer(70, 40) else {
        return;
    };
    assert!(renderer.adapter_name().contains("software"));
    assert!(!renderer.is_suspended());
    let image = renderer
        .render_to_image(&scene(vec2(70.0, 40.0)), Vec::new())
        .expect("a frame");
    assert_eq!((image.width, image.height), (70, 40));
    assert_eq!(image.rgba.len(), 70 * 40 * 4);
    let red = image.rgba.as_chunks::<4>().0.iter().filter(|p| **p == RED);
    assert_eq!(red.count(), 200);
    assert_eq!(pixel(&image, 10, 5), RED);
    assert_eq!(pixel(&image, 29, 14), RED);
    assert_eq!(pixel(&image, 9, 5), BLUE);
    assert_eq!(pixel(&image, 30, 14), BLUE);
    assert_eq!(renderer.draw_calls(), 1);

    renderer.resize(33, 21);
    let image = renderer
        .render_to_image(&scene(vec2(33.0, 21.0)), Vec::new())
        .expect("a frame");
    assert_eq!((image.width, image.height), (33, 21));
    assert_eq!(pixel(&image, 10, 5), RED);
}

#[test]
fn quads_with_one_texture_share_a_draw_call() {
    let Some(mut renderer) = renderer(64, 64) else {
        return;
    };
    let mut list = scene(vec2(64.0, 64.0));
    list.items = vec![list.items[0].clone(); 100];
    renderer.render(&list, Vec::new());
    assert_eq!(renderer.draw_calls(), 1);
    list.items.clear();
    renderer.render(&list, Vec::new());
    assert_eq!(renderer.draw_calls(), 0);
}

/// Shows `other` in the left half of a 64 x 32 window.
fn picture_of(tree: &mut SceneTree, texture: TextureId, other: &mut SceneTree) -> DrawList {
    let view = CanvasView {
        size: vec2(32.0, 32.0),
        scale: 1.0,
        center: vec2(16.0, 16.0),
        zoom: 1.0,
    };
    tree.draw_scene(texture, other, view);
    tree.draw_list()
}

/// A scene whose only node covers it with a texture of one color.
fn covered(color: [u8; 4]) -> SceneTree {
    let mut tree = SceneTree::new();
    let texture = tree.textures.create_rgba(1, 1, color.to_vec(), true);
    let root = tree.root();
    let sprite = Node::sprite("Sprite", texture, vec2(32.0, 32.0));
    tree.add_child(root, sprite.with_position(vec2(16.0, 16.0)));
    tree.refresh();
    tree
}

#[test]
fn a_scene_in_a_texture() {
    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    let Some(mut renderer) = renderer(64, 32) else {
        return;
    };
    // The window's scene has a red texture. The other's blue one has the same
    // id, and must not take its place.
    let mut tree = covered(RED);
    tree.set_window_size(vec2(64.0, 32.0), 1.0);
    let picture = tree.textures.create_rgba(1, 1, vec![0; 4], true);
    let root = tree.root();
    let view = Node::sprite("View", picture, vec2(32.0, 32.0));
    tree.add_child(root, view.with_position(vec2(48.0, 16.0)));
    tree.refresh();

    let mut other = covered(BLUE);
    let list = picture_of(&mut tree, picture, &mut other);
    assert_eq!(tree.textures.size(picture), Some((32, 32)));
    let image = renderer
        .render_to_image(&list, tree.textures.take_pending())
        .expect("a frame");
    assert_eq!((image.width, image.height), (64, 32));
    assert_eq!((pixel(&image, 8, 8), pixel(&image, 40, 8)), (RED, BLUE));
    assert_eq!(renderer.draw_calls(), 4, "two each");

    // The picture stays without being drawn again.
    let list = tree.draw_list();
    assert!(list.scene_textures.is_empty());
    let image = renderer.render_to_image(&list, Vec::new());
    let image = image.expect("a frame");
    assert_eq!((pixel(&image, 8, 8), pixel(&image, 40, 8)), (RED, BLUE));

    // Another scene in its place starts with textures of its own.
    let mut third = covered(GREEN);
    let list = picture_of(&mut tree, picture, &mut third);
    let image = renderer.render_to_image(&list, Vec::new());
    let image = image.expect("a frame");
    assert_eq!((pixel(&image, 8, 8), pixel(&image, 40, 8)), (RED, GREEN));

    // Holes that blending leaves in the picture's alpha do not show.
    let dark = Material::canvas_item(rge_core::BlendMode::Sub, Default::default());
    let dark = third.materials.add(dark);
    let root = third.root();
    let hole = Node::rect("Hole", vec2(32.0, 32.0), Color::rgb(0.0, 1.0, 0.0));
    third.add_child(root, hole.with_material(dark));
    third.refresh();
    let list = picture_of(&mut tree, picture, &mut third);
    let image = renderer.render_to_image(&list, Vec::new());
    assert_eq!(pixel(&image.expect("a frame"), 40, 8), [0, 0, 0, 255]);
}

//! Drawing without a window. Needs a software Vulkan driver (Mesa's lavapipe):
//! without one the tests fail in CI and say that they are skipped elsewhere.

use std::io::Write;
use std::sync::{Mutex, MutexGuard};

use rge_core::prelude::*;
use rge_core::{DrawList, Image};
use rge_render::Renderer;

/// Tests run in parallel, but the Vulkan loader (`libvulkan`) can crash when one
/// thread opens or closes a renderer while another one uses its own.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Keep the guard until the renderer is dropped: `(_guard, renderer)` does, as
/// the last variable is dropped first.
fn renderer(width: u32, height: u32) -> Option<(MutexGuard<'static, ()>, Renderer)> {
    let guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    match pollster::block_on(Renderer::new_headless(width, height, true)) {
        Ok(renderer) => Some((guard, renderer)),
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
    let Some((_guard, mut renderer)) = renderer(70, 40) else {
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
    let Some((_guard, mut renderer)) = renderer(64, 64) else {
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

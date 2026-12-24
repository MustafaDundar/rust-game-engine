//! Drawing without a window. Needs a software Vulkan driver (Mesa's lavapipe):
//! without one the tests fail in CI and say that they are skipped elsewhere.

use std::io::Write;
use std::sync::{Mutex, MutexGuard};

use rge_core::prelude::*;
use rge_core::{
    CanvasView, ContentScale, DrawList, Image, Material, ScaleMode, StretchAspect, StretchMode,
};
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
    let Some((_guard, mut renderer)) = renderer(64, 32) else {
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

    // Pixels of its own take the picture's place, until a scene is drawn there
    // again.
    let mut plain = SceneTree::new();
    let root = plain.root();
    let rect = Node::rect("Rect", vec2(32.0, 32.0), Color::rgb(0.0, 0.0, 1.0));
    plain.add_child(root, rect);
    plain.refresh();
    let mut show = |scene: Option<&mut SceneTree>| {
        let list = match scene {
            Some(scene) => picture_of(&mut tree, picture, scene),
            None => {
                let pixels = GREEN.repeat(32 * 32);
                tree.textures.update_rgba(picture, 32, 32, pixels, true);
                tree.draw_list()
            }
        };
        let image = renderer.render_to_image(&list, tree.textures.take_pending());
        pixel(&image.expect("a frame"), 40, 8)
    };
    assert_eq!(show(Some(&mut plain)), BLUE);
    assert_eq!(show(None), GREEN);
    assert_eq!(show(Some(&mut plain)), BLUE);
}

/// A rectangle covering 32 x 32 pixels, drawn by a shader.
fn shaded(code: &str) -> SceneTree {
    let mut tree = SceneTree::new();
    let material = Material {
        shader: Some(tree.materials.add_shader(code).unwrap()),
        ..Material::default()
    };
    let material = tree.materials.add(material);
    let root = tree.root();
    let rect = Node::rect("Rect", vec2(32.0, 32.0), Color::WHITE);
    tree.add_child(root, rect.with_material(material));
    tree.refresh();
    tree
}

/// Shaders of two scenes have the same ids too.
#[test]
fn scenes_in_a_texture_keep_their_shaders_apart() {
    let Some((_guard, mut renderer)) = renderer(64, 32) else {
        return;
    };
    let mut tree = SceneTree::new();
    tree.set_window_size(vec2(64.0, 32.0), 1.0);
    let picture = tree.textures.create_rgba(1, 1, vec![0; 4], true);
    let root = tree.root();
    let view = Node::sprite("View", picture, vec2(32.0, 32.0));
    tree.add_child(root, view.with_position(vec2(48.0, 16.0)));
    tree.refresh();
    for (color, bytes) in [
        ("1.0, 0.0", [255, 0, 0, 255]),
        ("0.0, 1.0", [0, 255, 0, 255]),
    ] {
        let mut other = shaded(&format!(
            "fn fragment(f: Fragment) -> vec4<f32> {{ return vec4({color}, 0.0, 1.0); }}"
        ));
        let list = picture_of(&mut tree, picture, &mut other);
        let image = renderer.render_to_image(&list, tree.textures.take_pending());
        assert_eq!(pixel(&image.expect("a frame"), 40, 8), bytes);
    }
}

#[test]
fn shaders_the_gpu_refuses_draw_plainly() {
    let Some((_guard, mut renderer)) = renderer(32, 32) else {
        return;
    };
    // Valid WGSL, but nothing is bound there, and there are only four groups.
    for (binding, why) in [
        ("@group(3) @binding(7)", "group: 3, binding: 7"),
        ("@group(4) @binding(0)", "group: 4, binding: 0"),
    ] {
        let mut tree = shaded(&format!(
            "{binding} var<uniform> nothing: vec4<f32>;\n\
             fn fragment(f: Fragment) -> vec4<f32> {{ return nothing; }}",
        ));
        tree.set_window_size(vec2(32.0, 32.0), 1.0);
        for _ in 0..2 {
            let image = renderer.render_to_image(&tree.draw_list(), Vec::new());
            assert_eq!(pixel(&image.expect("a frame"), 8, 8), [255; 4]);
        }
        let errors = renderer.take_errors();
        assert_eq!(errors.len(), 1, "once: {errors:?}");
        assert!(errors[0].contains("shader 0 cannot be used"), "{errors:?}");
        assert!(errors[0].contains(why), "{errors:?}");
        assert!(renderer.take_errors().is_empty());
        // Shader 0 of the next tree is another one.
        renderer = pollster::block_on(Renderer::new_headless(32, 32, true)).expect("as before");
    }
}

/// WebGL2 has nothing for `textureGather`, so the driver's compiler refuses the
/// shader there. Mesa's Vulkan driver draws it. Mesa's OpenGL refuses it too
/// with `WGPU_BACKEND=gl MESA_GL_VERSION_OVERRIDE=3.0
/// MESA_GLES_VERSION_OVERRIDE=3.0` (it needs `libEGL`).
#[test]
fn shaders_the_driver_does_not_compile_draw_plainly() {
    let Some((_guard, mut renderer)) = renderer(32, 32) else {
        return;
    };
    let mut tree = shaded(
        "fn fragment(f: Fragment) -> vec4<f32> {\n\
         return vec4(textureGather(0, tex, samp, f.uv).x, 0.0, 0.0, 1.0); }",
    );
    tree.set_window_size(vec2(32.0, 32.0), 1.0);
    let mut errors = Vec::new();
    for _ in 0..2 {
        let image = renderer.render_to_image(&tree.draw_list(), Vec::new());
        errors.append(&mut renderer.take_errors());
        let color = match errors.as_slice() {
            [] => [255, 0, 0, 255],
            [error] => {
                assert!(error.contains("shader 0 cannot be used"), "{error}");
                assert!(error.contains("textureGather"), "{error}");
                [255; 4]
            }
            more => panic!("once: {more:?}"),
        };
        assert_eq!(pixel(&image.expect("a frame"), 8, 8), color);
    }
}

#[test]
fn pictures_too_large_for_the_gpu_are_drawn_smaller() {
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    let Some((_guard, mut renderer)) = renderer(32, 32) else {
        return;
    };
    // No GPU allows this many. Left half red, right half blue.
    let width: usize = 1 << 20;
    let pixels = [RED.repeat(width / 2), BLUE.repeat(width / 2)].concat();
    let mut tree = SceneTree::new();
    tree.set_window_size(vec2(32.0, 32.0), 1.0);
    let picture = tree.textures.create_rgba(width as u32, 1, pixels, true);
    let root = tree.root();
    let sprite = Node::sprite("Sprite", picture, vec2(32.0, 32.0));
    tree.add_child(root, sprite.with_position(vec2(16.0, 16.0)));
    tree.refresh();
    let list = tree.draw_list();
    let image = renderer.render_to_image(&list, tree.textures.take_pending());
    let image = image.expect("a frame");
    assert_eq!((pixel(&image, 14, 8), pixel(&image, 17, 8)), (RED, BLUE));
    let errors = renderer.take_errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("1048576x1 pixels"), "{errors:?}");
}

/// Windows as thin as a line: what is kept of the game can be longer than any
/// image that a GPU allows.
#[test]
fn windows_of_any_shape_are_drawn_into() {
    let Some((_guard, mut renderer)) = renderer(20, 20) else {
        return;
    };
    const SKY: [u8; 4] = [0, 0, 255, 255];
    for (width, height) in [(1, 300), (300, 1), (1, 1), (3, 2000), (2000, 3)] {
        renderer.resize(width, height);
        for mode in [
            StretchMode::Disabled,
            StretchMode::CanvasItems,
            StretchMode::Viewport,
        ] {
            for aspect in [
                StretchAspect::Ignore,
                StretchAspect::Keep,
                StretchAspect::KeepWidth,
                StretchAspect::KeepHeight,
                StretchAspect::Expand,
            ] {
                for scale_mode in [ScaleMode::Fractional, ScaleMode::Integer] {
                    for has_3d in [false, true] {
                        let mut tree = SceneTree::new();
                        tree.clear_color = Color::rgb(0.0, 0.0, 1.0);
                        tree.set_content_scale(ContentScale {
                            mode,
                            aspect,
                            scale_mode,
                            ..ContentScale::canvas_items(320.0, 180.0)
                        });
                        tree.set_window_size(vec2(width as f32, height as f32), 1.0);
                        let root = tree.root();
                        // The left half, however high or wide the game is.
                        let half = Node::rect("Half", vec2(160.0, 1e6), Color::rgb(1.0, 0.0, 0.0));
                        tree.add_child(root, half);
                        // Lights have images of the same size.
                        tree.add_child(root, Node::canvas_modulate("Light", Color::WHITE));
                        if has_3d {
                            let camera = Node::camera_3d("Camera", Camera3D::default());
                            tree.add_child(root, camera);
                        }
                        tree.refresh();
                        let list = tree.draw_list();
                        let image = renderer.render_to_image(&list, Vec::new());
                        let image = image.expect("a frame");
                        let what = format!(
                            "{width} x {height}, {mode:?}, {aspect:?}, {scale_mode:?}, {has_3d}"
                        );
                        assert_eq!(renderer.take_errors(), [""; 0], "{what}");
                        // Where the game has no pixel, or more than there are, it
                        // only has to go on.
                        let shown = list.stretch.screen_size;
                        if shown.min_element() < 1.0 || shown.cmpgt(list.stretch.window).any() {
                            continue;
                        }
                        // Seen from the middle of the pixel, as the mouse is.
                        for x in [0, width / 4, width - 1] {
                            let at = vec2(x as f32, (height / 2) as f32) + 0.5;
                            let game = list.stretch.window_to_viewport(at);
                            let is_inside = game.cmpge(Vec2::ZERO).all()
                                && game.cmplt(list.stretch.viewport).all();
                            let expected = match game.x {
                                _ if !is_inside => [0, 0, 0, 255],
                                x if (x - 160.0).abs() < 1.0 => continue,
                                x if x < 160.0 => [255, 0, 0, 255],
                                _ => SKY,
                            };
                            let color = pixel(&image, x, height / 2);
                            assert_eq!(color, expected, "{what}, {at}");
                        }
                    }
                }
            }
        }
    }
}

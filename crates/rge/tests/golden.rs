//! Golden images: plays examples without a window for a fixed number of fixed
//! steps, draws the last frame with a software Vulkan driver and compares it
//! with the PNGs in `tests/golden/`.
//!
//! After an intended change, update the PNGs and look at them:
//!
//! ```text
//! RGE_UPDATE_GOLDENS=1 cargo test -p rge --test golden
//! ```
//!
//! Needs a software Vulkan driver: Mesa's lavapipe (`mesa-vulkan-drivers` on
//! Debian and Ubuntu). Without one the tests fail in CI and say that they are
//! skipped elsewhere: real GPUs differ too much from each other to compare.

use std::io::Write;
use std::path::PathBuf;

use rge::prelude::*;
use rge::rge_core::{DrawList, DrawShape, Image, TextureUpload, Textures};
use rge::{AppConfig, Renderer};

#[allow(dead_code)]
#[path = "../examples/lights.rs"]
mod lights;
#[allow(dead_code)]
#[path = "../examples/scene_file.rs"]
mod scene_file;
#[allow(dead_code)]
#[path = "../examples/shaders.rs"]
mod shaders;
#[allow(dead_code)]
#[path = "../examples/showcase.rs"]
mod showcase;
#[allow(dead_code)]
#[path = "../examples/stretch.rs"]
mod stretch;
#[allow(dead_code)]
#[path = "../examples/tilemap.rs"]
mod tilemap;
#[allow(dead_code)]
#[path = "../examples/ui.rs"]
mod ui;

const DT: f32 = 1.0 / 60.0;

/// A color channel (0 to 255) may be this far off: drivers round differently.
const TOLERANCE: u8 = 8;
/// This share of the pixels may be off by more, such as single pixels on the
/// edges of turned shapes. (SwiftShader, a different driver altogether, stays
/// within 0.03% of the PNGs, which lavapipe made.)
const MAX_DIFFERENT: f64 = 0.0004;

/// An example, played for `frames` steps in a window of `size` pixels. `input`
/// runs before every step.
struct Golden {
    name: &'static str,
    config: fn() -> AppConfig,
    setup: fn(&mut SceneTree),
    size: (u32, u32),
    frames: u32,
    input: fn(u32, &mut SceneTree),
}

/// Text, rounded boxes with borders and shadows, controls, and a scrolled list
/// that clips its content.
const UI: Golden = Golden {
    name: "ui",
    config: ui::config,
    setup: ui::setup,
    size: (720, 480),
    frames: 40,
    input: |frame, tree| match frame {
        0 => {
            // The "Candy" theme (tests keep `user://` in memory).
            let mut settings = ConfigFile::default();
            settings.set_value("game", "theme", 2i64);
            settings.save("user://settings.cfg").expect("in memory");
            tree.set_mouse_window_position(vec2(360.0, 260.0));
        }
        5 => tree.input.scroll_wheel(vec2(0.0, -2.0)),
        _ => {}
    },
};

/// Tile maps with terrain, a camera, and at night torches whose light the
/// ground blocks.
const TILEMAP: Golden = Golden {
    name: "tilemap",
    config: tilemap::config,
    setup: tilemap::setup,
    size: (1024, 640),
    frames: 60,
    input: |frame, tree| match frame {
        0 => tree.set_mouse_window_position(vec2(560.0, 420.0)),
        10 => tree.input.press(Key::N),
        11 => tree.input.release(Key::N),
        _ => {}
    },
};

/// Normal maps, a point light and a sun with soft shadows.
const LIGHTS: Golden = Golden {
    name: "lights",
    config: lights::config,
    setup: lights::setup,
    size: (512, 288),
    frames: 30,
    input: |frame, tree| {
        if frame == 0 {
            tree.set_mouse_window_position(vec2(264.0, 152.0));
        }
    },
};

/// Material shaders with parameters, and additive blending. Nothing dissolves
/// here: that shader's noise blows up the last bits of `sin`, which each driver
/// computes a little differently.
const SHADERS: Golden = Golden {
    name: "shaders",
    config: shaders::config,
    setup: shaders::setup,
    size: (640, 360),
    frames: 80,
    input: |frame, tree| match frame {
        // The first slime flashes just before the picture.
        0 => tree.set_mouse_window_position(vec2(100.0, 100.0)),
        70 => tree.mouse_button_event(MouseButton::Left, true),
        71 => tree.mouse_button_event(MouseButton::Left, false),
        _ => {}
    },
};

/// Viewport stretch mode: a low-resolution image, scaled up between black bars.
const STRETCH: Golden = Golden {
    name: "stretch",
    config: stretch::config,
    setup: stretch::setup,
    size: (700, 400),
    frames: 30,
    input: |frame, tree| {
        if frame == 0 {
            tree.set_mouse_window_position(vec2(250.0, 220.0));
        }
    },
};

/// World text with accents, sprite sheets, circles and a zoomed camera.
const SHOWCASE: Golden = Golden {
    name: "showcase",
    config: showcase::config,
    setup: showcase::setup,
    size: (1024, 640),
    frames: 40,
    input: |frame, tree| match frame {
        0 => {
            tree.set_mouse_window_position(vec2(300.0, 400.0));
            tree.input.press(Key::Q);
        }
        10 => tree.input.release(Key::Q),
        12 => tree.mouse_button_event(MouseButton::Left, true),
        13 => tree.mouse_button_event(MouseButton::Left, false),
        15 => tree.input.press(Key::Space),
        16 => tree.input.release(Key::Space),
        _ => {}
    },
};

/// A scene file with particles, areas and lights in the dark.
const SCENE_FILE: Golden = Golden {
    name: "scene_file",
    config: scene_file::config,
    setup: scene_file::setup,
    size: (1024, 640),
    frames: 90,
    input: |_, _| {},
};

#[test]
fn ui_example() {
    check(&UI);
}

#[test]
fn tilemap_example() {
    check(&TILEMAP);
}

#[test]
fn lights_example() {
    check(&LIGHTS);
}

#[test]
fn shaders_example() {
    check(&SHADERS);
}

#[test]
fn stretch_example() {
    check(&STRETCH);
}

#[test]
fn showcase_example() {
    check(&SHOWCASE);
}

#[test]
fn scene_file_example() {
    check(&SCENE_FILE);
}

/// The limits above are only worth something if small mistakes exceed them.
#[test]
fn small_changes_are_noticed() {
    type Change = fn(&mut DrawList);
    let changes: [(&Golden, &str, Change); 6] = [
        (&UI, "text one pixel to the right", |list| {
            for i in &mut list.items {
                // Glyphs: textured quads of the font atlas.
                if i.texture != TextureId::WHITE {
                    i.transform.translation.x += 1.0;
                }
            }
        }),
        (&UI, "square corners", |list| {
            for i in &mut list.items {
                if i.shape == DrawShape::RoundRect {
                    i.uv[2] = 0.0;
                }
            }
        }),
        (&SHOWCASE, "no circles", |list| {
            list.items.retain(|i| i.shape != DrawShape::Circle);
        }),
        (&STRETCH, "everything 5% darker", |list| {
            for i in &mut list.items {
                i.color = i.color.darkened(0.05);
            }
        }),
        (&LIGHTS, "lights 10% weaker", |list| {
            for l in &mut list.lighting.as_mut().expect("has lights").lights {
                l.color.a *= 0.9;
            }
        }),
        (&LIGHTS, "no normal maps", |list| {
            list.lighting
                .as_mut()
                .expect("has lights")
                .normal_maps
                .clear();
        }),
    ];
    for (golden, what, change) in changes {
        let Some(mut renderer) = renderer(golden.size) else {
            return;
        };
        let expected = load(&golden_path(golden.name));
        let (mut list, textures) = play(golden);
        change(&mut list);
        let actual = renderer.render_to_image(&list, textures).expect("a frame");
        let (share, _) = compare(&actual, &expected);
        println!(
            "{}: {what}: {:.3}% of the pixels",
            golden.name,
            share * 100.0
        );
        assert!(
            share > MAX_DIFFERENT,
            "{}: {what} changes only {:.3}% of the pixels, so it goes unnoticed",
            golden.name,
            share * 100.0
        );
    }
}

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(format!(
        "{}/tests/golden/{name}.png",
        env!("CARGO_MANIFEST_DIR")
    ))
}

fn updating() -> bool {
    std::env::var_os("RGE_UPDATE_GOLDENS").is_some_and(|v| !v.is_empty() && v != "0")
}

fn in_ci() -> bool {
    std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "false")
}

/// A line that `cargo test` shows even when the test passes.
fn say(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// A renderer on a software Vulkan driver, or `None` (outside CI) without one.
fn renderer((width, height): (u32, u32)) -> Option<Renderer> {
    let problem = match pollster::block_on(Renderer::new_headless(width, height, true)) {
        Ok(r) if r.adapter_name().ends_with("(Vulkan, software)") => return Some(r),
        Ok(r) => format!("{} is not a software Vulkan driver", r.adapter_name()),
        Err(e) => e.to_string(),
    };
    let help = "golden images need Mesa's software Vulkan driver, lavapipe \
                (Debian and Ubuntu: apt install mesa-vulkan-drivers)";
    assert!(!in_ci() && !updating(), "{help}: {problem}");
    say(&format!("SKIPPED, nothing was compared: {help}: {problem}"));
    None
}

/// Plays the example like `rge::run` does, one physics step per frame, and
/// returns the last frame with every texture made on the way.
fn play(golden: &Golden) -> (DrawList, Vec<TextureUpload>) {
    let mut tree = SceneTree::new();
    tree.set_content_scale((golden.config)().content_scale);
    tree.set_window_size(vec2(golden.size.0 as f32, golden.size.1 as f32), 1.0);
    (golden.setup)(&mut tree);
    tree.update_transforms();
    let mut list = None;
    for frame in 0..golden.frames {
        (golden.input)(frame, &mut tree);
        tree.physics_step(DT);
        tree.process_step(DT);
        list = Some(tree.draw_list());
        tree.input.end_frame();
    }
    let list = list.expect("at least one frame");
    (list, tree.textures.take_pending())
}

fn check(golden: &Golden) {
    let Some(mut renderer) = renderer(golden.size) else {
        return;
    };
    let (list, textures) = play(golden);
    let actual = renderer.render_to_image(&list, textures).expect("a frame");
    let path = golden_path(golden.name);
    if updating() {
        save_small(&actual, &path);
        say(&format!("updated {}", path.display()));
        return;
    }
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("golden");
    let actual_path = out.join(format!("{}.actual.png", golden.name));
    let diff_path = out.join(format!("{}.diff.png", golden.name));
    std::fs::create_dir_all(&out).expect("a folder for the pictures");
    // Pictures of an earlier failure would be misleading.
    let _ = std::fs::remove_file(&actual_path);
    let _ = std::fs::remove_file(&diff_path);
    let help = "If the change is intended: RGE_UPDATE_GOLDENS=1 cargo test -p rge --test golden";
    if !path.exists() {
        actual.save_png(&actual_path).expect("saves the frame");
        panic!(
            "there is no {}; the frame is in {}\n{help}",
            path.display(),
            actual_path.display()
        );
    }
    let expected = load(&path);
    let (share, diff) = compare(&actual, &expected);
    if share > MAX_DIFFERENT {
        actual.save_png(&actual_path).expect("saves the frame");
        diff.save_png(&diff_path).expect("saves the difference");
        panic!(
            "{:.3}% of the pixels of `{}` changed (allowed: {:.3}%), on {}\n  expected: {}\n  \
             actual:   {}\n  diff:     {}\n{help}",
            share * 100.0,
            golden.name,
            MAX_DIFFERENT * 100.0,
            renderer.adapter_name(),
            path.display(),
            actual_path.display(),
            diff_path.display(),
        );
    }
}

/// Saves without the (opaque) alpha channel and with the best compression.
fn save_small(image: &Image, path: &std::path::Path) {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    let rgb: Vec<u8> = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect();
    let file = std::fs::File::create(path).expect("creates the golden image");
    PngEncoder::new_with_quality(file, CompressionType::Best, FilterType::Adaptive)
        .write_image(
            &rgb,
            image.width,
            image.height,
            image::ExtendedColorType::Rgb8,
        )
        .expect("saves the golden image");
}

fn load(path: &std::path::Path) -> Image {
    let mut textures = Textures::default();
    if let Err(e) = textures.load(path, false) {
        panic!("{}: {e}", path.display());
    }
    let t = textures.take_pending().pop().expect("just loaded");
    Image {
        width: t.width,
        height: t.height,
        rgba: t.rgba,
    }
}

/// The share of pixels that differ by more than [`TOLERANCE`], and a picture of
/// them: red on a faint copy of the expected image.
fn compare(actual: &Image, expected: &Image) -> (f64, Image) {
    if (actual.width, actual.height) != (expected.width, expected.height) {
        return (1.0, actual.clone());
    }
    let mut different = 0;
    let mut rgba = Vec::with_capacity(expected.rgba.len());
    let pixels = actual.rgba.as_chunks::<4>().0;
    for (a, e) in pixels.iter().zip(expected.rgba.as_chunks::<4>().0) {
        if a.iter().zip(e).any(|(a, e)| a.abs_diff(*e) > TOLERANCE) {
            different += 1;
            rgba.extend_from_slice(&[255, 0, 0, 255]);
        } else {
            let faint = |c: u8| 192 + c / 4;
            rgba.extend_from_slice(&[faint(e[0]), faint(e[1]), faint(e[2]), 255]);
        }
    }
    let image = Image {
        width: expected.width,
        height: expected.height,
        rgba,
    };
    (different as f64 / pixels.len() as f64, image)
}

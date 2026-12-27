//! Golden images: plays examples, and scenes for what no example shows, without
//! a window for a fixed number of fixed steps, draws the last frame with a
//! software Vulkan driver and compares it with the PNGs in `tests/golden/`.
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
use std::sync::{Arc, Mutex, MutexGuard};

use rge::prelude::*;
use rge::rge_core::{
    Affine3, Affine3A, AmbientLightSource, BlendMode, CameraView3D, DrawList, DrawShape, Image,
    LightMode, Material, PackedScene, RenderInstance3D, RenderSun3D, RenderWorld3D,
    TextureFilter3D, TextureUpload, Textures, Transparency,
};
use rge::{AppConfig, Renderer};
use rge_render::Way3D;

#[allow(dead_code)]
#[path = "../examples/lights.rs"]
mod lights;
#[allow(dead_code)]
#[path = "../examples/scene_file.rs"]
mod scene_file;
#[path = "golden/scenes.rs"]
mod scenes;
#[path = "golden/scenes_3d.rs"]
mod scenes_3d;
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
/// And at most this many in any square of [`SQUARE`] x [`SQUARE`] pixels: an
/// object that is lost or moved changes a whole patch, however small its share
/// of the picture. (SwiftShader: 8, a straight edge through the square. One lost
/// tile, sprite or letter: mostly 20 to 60.)
const MAX_IN_SQUARE: u32 = 12;
const SQUARE: usize = 8;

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

/// Text, rounded boxes with borders, controls, and a scrolled list that clips
/// its content.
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

/// What the examples leave out: polygons, lines, shadows on a light
/// background and all blend modes.
const SHAPES: Golden = Golden {
    name: "shapes",
    config: scenes::plain,
    setup: scenes::shapes,
    size: (480, 320),
    frames: 2,
    input: |_, _| {},
};

/// `canvas_items` stretch mode with black bars: clipping, lighting, text and
/// `screen_uv` in a game area that does not start in the window's corner.
const BARS: Golden = Golden {
    name: "bars",
    config: scenes::letterboxed,
    setup: scenes::bars,
    size: (640, 360),
    frames: 2,
    input: |_, _| {},
};

/// Light modes, a shadow with a color of its own, and flipped normal maps.
const LIGHT_MODES: Golden = Golden {
    name: "light_modes",
    config: scenes::plain,
    setup: scenes::light_modes,
    size: (480, 320),
    frames: 2,
    input: |_, _| {},
};

/// A lit scene with a HUD, zoomed, in a texture beside this scene's controls.
const SCENE_IN_TEXTURE: Golden = Golden {
    name: "scene_in_texture",
    config: scenes::plain,
    setup: scenes::scene_in_texture,
    size: (480, 320),
    frames: 1,
    input: |_, _| {},
};

/// One of the scenes that a browser draws as well (`tools/web_golden.mjs`).
const fn still(scene: &scenes_3d::Scene3D) -> Golden {
    Golden {
        name: scene.name,
        config: scene.config,
        setup: scene.setup,
        size: scene.size,
        frames: 1,
        input: |_, _| {},
    }
}

/// All meshes and materials in 3D, with a HUD.
const SOLIDS_3D: Golden = still(&scenes_3d::SCENES[0]);

/// `canvas_items` stretch mode with black bars, in 3D.
const BARS_3D: Golden = still(&scenes_3d::SCENES[1]);

/// Viewport stretch mode in 3D: big pixels between black bars.
const VIEWPORT_3D: Golden = still(&scenes_3d::SCENES[2]);

/// A 3D scene in a texture, on a sprite and on a mesh.
const PICTURE_3D: Golden = still(&scenes_3d::SCENES[3]);

/// Textures with mipmaps, up to the horizon.
const MIPMAPS_3D: Golden = still(&scenes_3d::SCENES[4]);

/// Light brighter than white, tonemapped.
const BRIGHT_3D: Golden = still(&scenes_3d::SCENES[5]);

/// Two rows of balls between an omni light and a spot.
const LAMPS_3D: Golden = still(&scenes_3d::SCENES[6]);
const SHADOWS_3D: Golden = still(&scenes_3d::SCENES[7]);

const NORMAL_MAPS_3D: Golden = still(&scenes_3d::SCENES[8]);

const MATERIAL_MAPS_3D: Golden = still(&scenes_3d::SCENES[9]);

#[test]
fn material_maps_3d() {
    check(&MATERIAL_MAPS_3D);
}

/// Small rounding differences at a caster edge should leave room for
/// other differences between the browser and the software driver.
#[test]
fn material_map_shadow_edges() {
    let (mut list, textures) = play(&MATERIAL_MAPS_3D);
    let Some((_guard, mut renderer)) = renderer(MATERIAL_MAPS_3D.size) else {
        return;
    };
    let views = list.scene_3d.as_ref().unwrap().shadow_views.clone();
    assert!(!views.is_empty());
    let expected = renderer.render_to_image(&list, textures).unwrap();
    assert!(renderer.shadow_passes_3d() > 0);
    for (x, y) in [(1., 0.), (0., 1.), (1., 1.), (1., -1.)] {
        for shift in [-0.0625, 0.0625] {
            let scene = list.scene_3d.as_mut().unwrap();
            scene.shadow_views.clone_from(&views);
            for v in &mut scene.shadow_views {
                v.view.w_axis += vec3(x, y, 0.).extend(0.) * (v.texel * shift);
            }
            let image = renderer.render_to_image(&list, Vec::new()).unwrap();
            let diff = compare(&image, &expected);
            assert!(
                diff.share < 0.001 && diff.in_square < 8,
                "{x} {y} {shift}: {diff}"
            );
        }
    }
}

#[test]
fn normal_maps_3d() {
    check(&NORMAL_MAPS_3D);
}

#[test]
fn shadows_3d() {
    check(&SHADOWS_3D);
}

#[test]
fn both_lamps_and_all_balls_are_in_view() {
    let scene = play(&LAMPS_3D).0.scene_3d.unwrap();
    let mut batches = rge::Batches3D::default();
    scene.world.batches(&scene.camera.frustum(), &mut batches);
    assert_eq!(batches.instances.len(), 10);
    assert_eq!(scene.lights.len(), 2);
    assert_eq!(scene.lights.iter().filter(|l| l.cone.is_some()).count(), 1);
}

#[test]
fn lamps_3d() {
    check(&LAMPS_3D);
}

#[test]
fn solids_3d() {
    check(&SOLIDS_3D);
}

#[test]
fn bars_3d() {
    check(&BARS_3D);
}

#[test]
fn viewport_3d() {
    check(&VIEWPORT_3D);
}

#[test]
fn picture_3d() {
    check(&PICTURE_3D);
}

#[test]
fn mipmaps_3d() {
    check(&MIPMAPS_3D);
}

#[test]
fn bright_3d() {
    check(&BRIGHT_3D);
}

/// As a GPU without float targets draws it: the edges of what is bright are
/// smoother.
#[test]
fn bright_3d_without_a_float_target() {
    check_as(&BRIGHT_3D, "bright_3d.simple", Way3D::Simple4);
}

/// The same for the tops of the cubes under the lamps.
#[test]
fn shadows_3d_without_a_float_target() {
    check_as(&SHADOWS_3D, "shadows_3d.simple", Way3D::Simple4);
}

/// With a float target and without one: the same but for the edges, and there
/// not much else.
#[test]
fn both_ways_look_the_same() {
    fn set_msaa(list: &mut DrawList, msaa: Msaa) {
        if let Some(scene) = &mut list.scene_3d {
            scene.msaa = msaa;
        }
        for scene in &mut list.scene_textures {
            set_msaa(&mut scene.list, msaa);
        }
    }
    for scene in &scenes_3d::SCENES {
        let golden = still(scene);
        let Some((_guard, mut renderer)) = renderer(golden.size) else {
            return;
        };
        let (mut list, textures) = play(&golden);
        let mut draw = |list: &DrawList, way| {
            renderer.test_3d(way, &[]);
            let image = renderer.render_to_image(list, textures.clone());
            assert_eq!(renderer.way_3d(), Some(way), "{}", golden.name);
            image.expect("a frame")
        };
        set_msaa(&mut list, Msaa::Disabled);
        let float = draw(&list, Way3D::Float1);
        let simple = draw(&list, Way3D::Simple1);
        let channels = float.rgba.iter().zip(&simple.rgba);
        let most = channels.map(|(a, b)| a.abs_diff(*b)).max();
        assert!(most <= Some(2), "{}: {most:?}", golden.name);
        set_msaa(&mut list, Msaa::X4);
        let float = draw(&list, Way3D::Float4);
        let simple = draw(&list, Way3D::Simple4);
        let difference = compare(&simple, &float);
        println!("{}: {most:?}, smooth: {difference}", golden.name);
        let is_small = difference.share <= 0.02 && difference.in_square <= 16;
        assert!(is_small, "{}: {difference}", golden.name);
    }
}

#[test]
fn shapes() {
    check(&SHAPES);
}

#[test]
fn bars() {
    check(&BARS);
}

#[test]
fn light_modes() {
    check(&LIGHT_MODES);
}

#[test]
fn scene_in_texture() {
    check(&SCENE_IN_TEXTURE);
}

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

/// The room of the README, as a file. (Its `Eyes` see all of it.)
const ROOM: &str = r##"(
    format: 3,
    name: "Room", type: "Node3D",
    resources: {
        "wood": {"type": "StandardMaterial3D", "albedo_color": "#ddaa88", "albedo_texture": "wood.png"},
        "crate": {"type": "BoxMesh", "size": (1, 1, 1), "material": "#wood"},
    },
    children: [
        (name: "Crate", type: "MeshInstance3D", properties: {"mesh": "#crate", "position": (0, 0.5, 0)}),
        (name: "Floor", type: "MeshInstance3D", properties: {
            "mesh": {"type": "PlaneMesh", "size": (20, 20)},
            "material_override": {"type": "StandardMaterial3D", "albedo_color": "#667755"},
        }),
        (name: "Sun", type: "DirectionalLight3D", properties: {"rotation_degrees": (-50, 30, 0)}),
        (name: "World", type: "WorldEnvironment", properties: {
            "ambient_light_source": "color", "ambient_light_color": "#404850"}),
        (name: "Eyes", type: "Camera3D", properties: {
            "position": (0, 2, 4), "rotation_degrees": (-22, 0, 0), "fov": 50}),
    ],
)"##;

/// The same room in code.
fn room(tree: &mut SceneTree, wood: &std::path::Path) {
    let picture = tree.textures.load(wood, true).expect("a picture");
    let wood = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::hex(0xddaa88),
        albedo_texture: picture,
        ..Default::default()
    });
    let grass = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::hex(0x667755),
        ..Default::default()
    });
    let cube = tree.meshes.add(BoxMesh {
        material: wood,
        ..Default::default()
    });
    let ground = tree.meshes.add(PlaneMesh {
        size: vec2(20.0, 20.0),
        ..Default::default()
    });
    let environment = Environment {
        ambient_light_source: AmbientLightSource::Color,
        ambient_light_color: Color::hex(0x404850),
        ..Default::default()
    };
    let eyes = Camera3D {
        fov: 50.0,
        ..Default::default()
    };
    let room = Node::node3d("Room").with_children([
        Node::mesh_instance_3d("Crate", cube).with_position_3d(vec3(0.0, 0.5, 0.0)),
        Node::mesh_instance_3d("Floor", ground).with_material_override(grass),
        Node::directional_light_3d("Sun", DirectionalLight3D::default())
            .with_rotation_degrees_3d(vec3(-50.0, 30.0, 0.0)),
        Node::world_environment("World", environment),
        Node::camera_3d("Eyes", eyes)
            .with_position_3d(vec3(0.0, 2.0, 4.0))
            .with_rotation_degrees_3d(vec3(-22.0, 0.0, 0.0)),
    ]);
    tree.add_child(tree.root(), room);
}

/// From a file, from code, and from a file that the engine saved: every pixel is
/// the same.
#[test]
fn a_scene_file_is_drawn_like_the_same_scene_in_code() {
    const SIZE: (u32, u32) = (240, 160);
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("room");
    std::fs::create_dir_all(&folder).expect("a folder for the scene");
    let wood = folder.join("wood.png");
    // Four fields, none like another.
    let picture = Image {
        width: 2,
        height: 2,
        rgba: [0xffffff, 0xffc080, 0x80c0ff, 0x808080u32]
            .iter()
            .flat_map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8, 255])
            .collect(),
    };
    picture.save_png(&wood).expect("saves the picture");
    let empty = || {
        let mut tree = SceneTree::new();
        tree.set_window_size(vec2(SIZE.0 as f32, SIZE.1 as f32), 1.0);
        tree
    };
    let load = |path: &std::path::Path| {
        let mut tree = empty();
        let root = tree.root();
        let id = tree
            .load_scene(root, path)
            .unwrap_or_else(|e| panic!("{e}"));
        (tree, id)
    };

    let mut code = empty();
    room(&mut code, &wood);
    let mut bare = empty();
    room(&mut bare, &wood);
    let crate_id = bare.get_node("Room/Crate").expect("a crate");
    bare.queue_free(crate_id);
    let written = folder.join("room.ron");
    std::fs::write(&written, ROOM).expect("writes the scene");
    let (file, id) = load(&written);
    let saved = folder.join("saved.ron");
    let packed = PackedScene::pack(&file, id, &folder).expect("packs the scene");
    packed.save(&saved).expect("saves the scene");
    let (again, _) = load(&saved);

    let Some((_guard, mut renderer)) = renderer(SIZE) else {
        return;
    };
    let [code, bare, file, again] = [code, bare, file, again].map(|mut tree| {
        let list = tree.draw_list();
        let textures = tree.textures.take_pending();
        renderer.render_to_image(&list, textures).expect("a frame")
    });
    // The crate is there, so equal pictures are not just empty ones.
    let crate_share = compare(&bare, &code).share;
    assert!((0.05..0.5).contains(&crate_share), "{crate_share}");
    for (name, image) in [("file", file), ("saved", again)] {
        if image.rgba != code.rgba {
            let path = folder.join(format!("{name}.actual.png"));
            image.save_png(&path).expect("saves the frame");
            let difference = compare(&image, &code);
            panic!("{name}: {difference}, see {}", path.display());
        }
    }
}

/// The limits above are only worth something if small mistakes exceed them.
#[test]
fn small_changes_are_noticed() {
    type Change = fn(&mut DrawList);
    /// Draws every material the way `change` leaves it.
    fn materials(list: &mut DrawList, change: fn(&mut Material)) {
        for m in &mut list.materials.materials {
            change(m);
        }
    }
    /// What `RenderWorld3D` says after a change must be new.
    fn world(list: &mut DrawList, change: fn(&mut RenderWorld3D, Vec3)) {
        let scene = list.scene_3d.as_mut().expect("has a Camera3D");
        let eye = scene.camera.project_ray_origin(Vec2::ZERO);
        let world = Arc::make_mut(&mut scene.world);
        change(world, eye);
        world.mark_changed();
    }
    fn sun(list: &mut DrawList) -> &mut RenderSun3D {
        let scene = list.scene_3d.as_mut().expect("has a Camera3D");
        scene.sun.as_mut().expect("has a sun")
    }
    let changes: [(&Golden, &str, Change); 40] = [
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
        // Three small drop-down arrows.
        (&UI, "no triangles", |list| {
            list.items.retain(|i| i.shape != DrawShape::Triangle);
        }),
        (&TILEMAP, "one tile less", |list| {
            list.items.remove(list.items.len() / 2);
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
            let lighting = list.lighting.as_mut().expect("has lights");
            lighting.normal_maps.clear();
        }),
        (&SHAPES, "no triangles", |list| {
            list.items.retain(|i| i.shape != DrawShape::Triangle);
        }),
        (&SHAPES, "hard shadows", |list| {
            for i in &mut list.items {
                if i.shape == DrawShape::RoundRect {
                    i.uv[3] = 0.0;
                }
            }
        }),
        (&SHAPES, "Sub blends like Mix", |list| {
            materials(list, |m| {
                if m.blend_mode == BlendMode::Sub {
                    m.blend_mode = BlendMode::Mix;
                }
            });
        }),
        (&SHAPES, "Mul blends like Mix", |list| {
            materials(list, |m| {
                if m.blend_mode == BlendMode::Mul {
                    m.blend_mode = BlendMode::Mix;
                }
            });
        }),
        (&SHAPES, "PremultAlpha blends like Mix", |list| {
            materials(list, |m| {
                if m.blend_mode == BlendMode::PremultAlpha {
                    m.blend_mode = BlendMode::Mix;
                }
            });
        }),
        (&BARS, "clipped without the bar's width", |list| {
            // The bar is 50 of 640 pixels wide, the picture scaled by 2.25.
            for clip in list.items.iter_mut().filter_map(|i| i.clip.as_mut()) {
                clip[0] -= 50.0 / 2.25;
                clip[2] -= 50.0 / 2.25;
            }
        }),
        (&SCENE_IN_TEXTURE, "the scene's lamp is out", |list| {
            let scene = &mut list.scene_textures[0].list;
            scene.lighting.as_mut().expect("has lights").lights.clear();
        }),
        (&LIGHT_MODES, "nothing is Unshaded", |list| {
            materials(list, |m| {
                if m.light_mode == LightMode::Unshaded {
                    m.light_mode = LightMode::Normal;
                }
            });
        }),
        (&LIGHT_MODES, "nothing is LightOnly", |list| {
            materials(list, |m| {
                if m.light_mode == LightMode::LightOnly {
                    m.light_mode = LightMode::Normal;
                }
            });
        }),
        (&LIGHT_MODES, "black shadows", |list| {
            let lighting = list.lighting.as_mut().expect("has lights");
            for s in &mut lighting.shadows {
                s.color = Color::TRANSPARENT;
            }
        }),
        (&LIGHT_MODES, "normal maps not flipped", |list| {
            for i in &mut list.items {
                // Seen without its normal map, the texture has one color.
                if i.texture != TextureId::WHITE {
                    i.uv = [0.0, 0.0, 1.0, 1.0];
                }
            }
        }),
        (&SOLIDS_3D, "the sun 20% weaker", |list| {
            sun(list).light *= 0.8;
        }),
        (&SOLIDS_3D, "the sun from the other side", |list| {
            sun(list).toward.x *= -1.0;
        }),
        (&SOLIDS_3D, "no ambient light", |list| {
            list.scene_3d.as_mut().expect("has a camera").ambient = Vec3::ZERO;
        }),
        (&SOLIDS_3D, "nothing is mirrored", |list| {
            world(list, |world, _| {
                let mut all = world.instances.iter_mut();
                let instance = all.find(|i| i.mirrored).expect("a box is");
                instance.mirrored = false;
                instance.transform.matrix3.x_axis *= -1.0;
            });
        }),
        (&SOLIDS_3D, "one box less", |list| {
            world(list, |world, _| {
                let at = world.instances.iter().position(|i| i.mirrored);
                // The other box shows the same mesh.
                let mesh = world.instances[at.expect("a box is")].mesh;
                let at = world.instances.iter().position(|i| i.mesh == mesh);
                world.instances.remove(at.expect("the first one"));
            });
        }),
        (&SOLIDS_3D, "the nearer pane drawn first", |list| {
            world(list, |world, eye| {
                // Half as large at half the distance the other one covers the
                // same pixels.
                let is_pane = |i: &&mut RenderInstance3D| {
                    let material = world.materials.get(&i.material_override);
                    material.is_some_and(|(_, m)| m.transparency == Transparency::Alpha)
                };
                let pane = world.instances.iter_mut().rfind(is_pane);
                let nearer = Affine3A::from_scale(Vec3::splat(0.5));
                let nearer = Affine3A::from_translation(eye / 2.0) * nearer;
                let pane = pane.expect("two panes");
                pane.transform = nearer * pane.transform;
            });
        }),
        (&SOLIDS_3D, "one color 10% darker", |list| {
            world(list, |world, _| {
                let green = Color::hex(0x60a070);
                let mut all = world.materials.values_mut();
                let shown = all.find(|(_, m)| m.albedo_color == green);
                let (version, material) = shown.expect("the cylinder's");
                *version += 1;
                material.albedo_color = green.darkened(0.1);
            });
        }),
        (&MIPMAPS_3D, "the camera 1% nearer", |list| {
            let scene = list.scene_3d.as_mut().expect("has a camera");
            let camera = Camera3D {
                fov: 60.0,
                ..Default::default()
            };
            let place = scene.camera.view_matrix().inverse();
            let mut place = Affine3::from_mat4(place);
            place.translation *= 0.99;
            scene.camera = CameraView3D::new(&camera, place, vec2(480.0, 320.0));
        }),
        (&MIPMAPS_3D, "no mipmaps", |list| {
            world(list, |world, _| {
                for (version, material) in world.materials.values_mut() {
                    *version += 1;
                    material.texture_filter = TextureFilter3D::Linear;
                }
            });
        }),
        (&MIPMAPS_3D, "no crisp pixels", |list| {
            world(list, |world, _| {
                for (version, material) in world.materials.values_mut() {
                    *version += 1;
                    material.texture_filter = TextureFilter3D::LinearWithMipmaps;
                }
            });
        }),
        (&SHADOWS_3D, "no sun shadows", |list| {
            sun(list).shadow.as_mut().unwrap().opacity = 0.0;
        }),
        (&SHADOWS_3D, "no spot shadows", |list| {
            let scene = list.scene_3d.as_mut().unwrap();
            let spot = scene.lights.iter_mut().find(|l| l.cone.is_some()).unwrap();
            spot.shadow = None;
        }),
        (&SHADOWS_3D, "no omni shadows", |list| {
            let scene = list.scene_3d.as_mut().unwrap();
            let lamp = scene.lights.iter_mut().find(|l| l.cone.is_none()).unwrap();
            lamp.shadow = None;
        }),
        (&LAMPS_3D, "the bulb 20% dimmer", |list| {
            let scene = list.scene_3d.as_mut().expect("has a camera");
            scene
                .lights
                .iter_mut()
                .find(|l| l.cone.is_none())
                .unwrap()
                .light *= 0.8;
        }),
        (&LAMPS_3D, "a narrower spot", |list| {
            let scene = list.scene_3d.as_mut().expect("has a camera");
            let cone = scene.lights.iter_mut().find_map(|l| l.cone.as_mut());
            cone.expect("has a spot").angle_cos = 22_f32.to_radians().cos();
        }),
        (&LAMPS_3D, "less polished", |list| {
            world(list, |world, _| {
                for (version, m) in world.materials.values_mut() {
                    *version += 1;
                    m.roughness = (m.roughness + 0.1).min(1.0);
                }
            });
        }),
        (&LAMPS_3D, "less metal", |list| {
            world(list, |world, _| {
                for (version, m) in world.materials.values_mut() {
                    *version += 1;
                    m.metallic *= 0.8;
                }
            });
        }),
        (&LAMPS_3D, "no emission", |list| {
            world(list, |world, _| {
                for (version, m) in world.materials.values_mut() {
                    *version += 1;
                    m.emission_enabled = false;
                }
            });
        }),
        (&MATERIAL_MAPS_3D, "no metal map", |list| {
            world(list, |world, _| {
                for (version, m) in world.materials.values_mut() {
                    *version += 1;
                    m.metallic_texture = rge::TextureId::WHITE;
                }
            });
        }),
        (&NORMAL_MAPS_3D, "shallower tiles", |list| {
            world(list, |world, _| {
                for (version, m) in world.materials.values_mut() {
                    *version += 1;
                    m.normal_scale *= 0.8;
                }
            });
        }),
        (&BRIGHT_3D, "exposure 20% less", |list| {
            let scene = list.scene_3d.as_mut().expect("has a camera");
            scene.tonemap.exposure *= 0.8;
        }),
    ];
    for (golden, what, change) in changes {
        let Some((_guard, mut renderer)) = renderer(golden.size) else {
            return;
        };
        let expected = load(&golden_path(golden.name));
        let (mut list, textures) = play(golden);
        change(&mut list);
        let actual = renderer.render_to_image(&list, textures).expect("a frame");
        let difference = compare(&actual, &expected);
        println!("{}: {what}: {difference}", golden.name);
        assert!(
            difference.too_large(),
            "{}: {what} goes unnoticed: only {difference}",
            golden.name
        );
    }
    // Bars of 10 pixels in the color of the background.
    let expected = load(&golden_path(BARS_3D.name));
    let mut actual = expected.clone();
    let sky = expected.rgba[250 * 4..][..4].to_vec();
    for row in actual.rgba.as_chunks_mut::<{ 500 * 4 }>().0 {
        for pixel in row[..40].as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&sky);
        }
    }
    let difference = compare(&actual, &expected);
    assert!(difference.too_large(), "bars_3d: {difference}");
}

/// What other drivers may do: single pixels, and an edge that lands one pixel
/// further. Not a patch, however small.
#[test]
fn patches_count_more_than_edges() {
    let expected = Image {
        width: 1000,
        height: 1000,
        rgba: vec![100; 4_000_000],
    };
    let changed = |x: std::ops::Range<usize>, y: std::ops::Range<usize>, by: u8| {
        let mut actual = expected.clone();
        for y in y {
            for x in x.clone() {
                actual.rgba[(y * 1000 + x) * 4] += by;
            }
        }
        compare(&actual, &expected)
    };
    let edge = changed(100..101, 200..500, 90);
    assert_eq!((edge.in_square, edge.too_large()), (8, false), "{edge}");
    let long_edge = changed(100..101, 200..700, 90);
    assert_eq!((long_edge.in_square, long_edge.too_large()), (8, true));
    // In a corner, where fewer squares reach.
    let patch = changed(996..1000, 996..1000, 90);
    assert_eq!((patch.in_square, patch.too_large()), (16, true), "{patch}");
    let faint = changed(0..1000, 0..1000, TOLERANCE);
    assert_eq!((faint.share, faint.in_square), (0.0, 0));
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

/// Tests run in parallel, but the Vulkan loader (`libvulkan`) can crash when one
/// thread opens or closes a renderer while another one uses its own.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// A renderer on a software Vulkan driver, or `None` (outside CI) without one.
/// Keep the guard until the renderer is dropped: `(_guard, renderer)` does, as
/// the last variable is dropped first.
fn renderer((width, height): (u32, u32)) -> Option<(MutexGuard<'static, ()>, Renderer)> {
    let guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let problem = match pollster::block_on(Renderer::new_headless(width, height, true)) {
        Ok(r) if r.adapter_name().ends_with("(Vulkan, software)") => return Some((guard, r)),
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
    check_as(golden, golden.name, Way3D::Float4);
}

/// Compares it with the PNG called `name`. What is 3D is drawn in the given way.
fn check_as(golden: &Golden, name: &str, way: Way3D) {
    let (list, textures) = play(golden);
    let Some((_guard, mut renderer)) = renderer(golden.size) else {
        return;
    };
    renderer.test_3d(way, &[]);
    let actual = renderer.render_to_image(&list, textures).expect("a frame");
    let expected_way = list.scene_3d.as_ref().map(|_| way);
    assert_eq!(renderer.way_3d(), expected_way, "{name}");
    let path = golden_path(name);
    if updating() {
        save_small(&actual, &path);
        say(&format!("updated {}", path.display()));
        return;
    }
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("golden");
    let actual_path = out.join(format!("{name}.actual.png"));
    let diff_path = out.join(format!("{name}.diff.png"));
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
    let difference = compare(&actual, &expected);
    if difference.too_large() {
        actual.save_png(&actual_path).expect("saves the frame");
        let picture = &difference.picture;
        picture.save_png(&diff_path).expect("saves the difference");
        panic!(
            "`{name}` changed: {difference} (allowed: {:.3}%, {MAX_IN_SQUARE}), on {}\n  \
             expected: {}\n  actual:   {}\n  diff:     {}\n{help}",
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

/// How two images differ.
struct Difference {
    /// The share of pixels that differ by more than [`TOLERANCE`].
    share: f64,
    /// The most such pixels in one square.
    in_square: u32,
    /// Those pixels, red on a faint copy of the expected image.
    picture: Image,
}

impl Difference {
    fn too_large(&self) -> bool {
        self.share > MAX_DIFFERENT || self.in_square > MAX_IN_SQUARE
    }
}

impl std::fmt::Display for Difference {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let share = self.share * 100.0;
        write!(
            f,
            "{share:.3}% of the pixels differ, up to {} in a square of {SQUARE} x {SQUARE}",
            self.in_square
        )
    }
}

fn compare(actual: &Image, expected: &Image) -> Difference {
    if (actual.width, actual.height) != (expected.width, expected.height) {
        return Difference {
            share: 1.0,
            in_square: (SQUARE * SQUARE) as u32,
            picture: actual.clone(),
        };
    }
    let pixels = actual.rgba.as_chunks::<4>().0;
    let different: Vec<bool> = pixels
        .iter()
        .zip(expected.rgba.as_chunks::<4>().0)
        .map(|(a, e)| a.iter().zip(e).any(|(a, e)| a.abs_diff(*e) > TOLERANCE))
        .collect();
    let mut rgba = Vec::with_capacity(expected.rgba.len());
    for (d, e) in different.iter().zip(expected.rgba.as_chunks::<4>().0) {
        let faint = |c: u8| 192 + c / 4;
        rgba.extend_from_slice(&match d {
            true => [255, 0, 0, 255],
            false => [faint(e[0]), faint(e[1]), faint(e[2]), 255],
        });
    }
    let count = different.iter().filter(|d| **d).count();
    Difference {
        share: count as f64 / pixels.len() as f64,
        in_square: most_in_square(&different, expected.width as usize),
        picture: Image {
            width: expected.width,
            height: expected.height,
            rgba,
        },
    }
}

/// The most `true` pixels in any square of [`SQUARE`] x [`SQUARE`] pixels.
fn most_in_square(pixels: &[bool], width: usize) -> u32 {
    // For each column, how many there are in the last `SQUARE` rows.
    let mut columns = vec![0; width];
    let mut most = 0;
    for y in 0..pixels.len() / width {
        for (x, column) in columns.iter_mut().enumerate() {
            *column += u32::from(pixels[y * width + x]);
            if y >= SQUARE {
                *column -= u32::from(pixels[(y - SQUARE) * width + x]);
            }
        }
        let squares = columns.windows(SQUARE).map(|c| c.iter().sum());
        most = squares.fold(most, u32::max);
    }
    most
}

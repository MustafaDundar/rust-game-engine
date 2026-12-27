//! 3D scenes, drawn without a window and compared with numbers worked out on
//! paper. Needs a software Vulkan driver, like `headless.rs`.
//!
//! Mostly a camera without perspective that sees 2 x 2 metres on 100 x 100
//! pixels: a box of one metre in the middle covers the pixels 25 to 74.
//!
//! A new test goes into the list of [`both_ways`].

use std::cell::Cell;
use std::io::Write;
use std::sync::{Mutex, MutexGuard};

use rge_core::prelude::*;
use rge_core::{
    AmbientLightSource, BackgroundMode, CanvasView, ContentScale, CullMode3D, DrawList, EulerRot,
    Image, Projection, ShadingMode, StretchAspect, TextureFilter3D, TextureUpload, Transparency,
};
use rge_render::{Renderer, Way3D};

/// Tests run in parallel, but the Vulkan loader (`libvulkan`) can crash when one
/// thread opens or closes a renderer while another one uses its own.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Each test runs twice, as light becomes colors at one of two places: after the
/// scene was drawn into a float target, or at once, for a GPU that has none.
macro_rules! both_ways {
    ($($name:ident),* $(,)?) => {
        mod float {
            $(#[test] fn $name() { super::IS_FLOAT.set(true); super::$name(); })*
        }
        mod simple {
            $(#[test] fn $name() { super::IS_FLOAT.set(false); super::$name(); })*
        }
    };
}

thread_local!(static IS_FLOAT: Cell<bool> = const { Cell::new(true) });

both_ways! {
    material_channels,
    material_surfaces,
    material_mipmaps,
    material_emission,
    emission_mipmaps,
    material_scissor,
    material_shadows,
    normal_map_directions,
    normal_map_scale_and_sides,
    normal_map_filters,
    normal_map_edges,
    normal_map_horizon,
    normal_map_uvs,
    normal_map_reflections,
    normal_map_shadows,
    normal_map_shared_picture,
    regression_sun_roof,
    regression_world_spot,
    regression_far_box,
    regression_rare_tree,
    regression_rotated_edge,
    regression_distant_spot,
    regression_blur,
    regression_omni_seam,
    regression_late_look,
    regression_late_places,
    regression_late_growth,
    regression_allocation_retry,
    regression_preview_allocation,
    regression_preview_pending,
    regression_late_lamp,
    regression_late_second_lamp,
    regression_late_refusal,
    shadows_from_each_light,
    shadow_splits_and_opacity,
    shadow_culling_and_glass,
    shadow_texture_failure,
    shadow_filter_stays_in_its_square,
    shadow_maps_belong_to_their_tree,
    shadow_maps_change_independently,
    double_sided_shadows,
    shadow_near_the_sun,
    shadow_maps_expire,
    shadow_bias_keeps_a_floor_clear,
    colors_and_the_sun,
    the_sun_comes_from_where_it_should,
    a_lamp_fades_with_distance,
    inside_and_outside_a_spot,
    lamps_add_up,
    highlights_follow_the_lamp,
    metal_reflects_its_color,
    glass_reflects_with_its_alpha,
    emission_and_light_are_tonemapped_together,
    extreme_lamps_and_surfaces,
    seen_edge_on,
    light_becomes_colors,
    alpha_and_colors_have_limits,
    glass_over_what_is_brighter_than_white,
    glass_that_is_brighter_than_white_itself,
    huge_colors_are_bright,
    numbers_that_are_none,
    light_from_all_sides,
    a_small_scale_makes_nothing_darker,
    normals_of_an_uneven_scale,
    what_is_nearer_hides_what_is_behind,
    transparent_ones_are_blended_from_back_to_front,
    glass_shows_on_what_is_at_the_same_place,
    alpha_is_that_of_the_color_the_texture_and_the_vertices,
    mirrored_ones_look_like_the_others,
    sides_that_are_not_drawn,
    textures_and_vertex_colors,
    whatever_is_2d_covers_3d,
    bars_stay_black_and_everything_is_where_the_camera_says,
    smooth_edges_end_at_the_bars,
    a_target_may_have_another_size_than_the_window,
    edges_are_smooth,
    nothing_comes_from_beyond_a_triangle,
    the_triangles_of_a_floor_do_not_show,
    a_camera_alone_changes_nothing_in_2d,
    a_new_texture_shows_at_once,
    smaller_copies_have_the_mean_color,
    only_filters_with_mipmaps_use_them,
    one_color_stays_in_all_copies,
    a_floor_is_calm_in_the_distance,
    mipmaps_change_nothing_in_2d,
    each_one_of_a_batch_has_its_own_place_and_color,
    a_thousand_boxes_are_one_draw_call,
    two_trees_with_the_same_ids,
    a_kept_renderer_draws_like_a_new_one,
    a_change_that_no_frame_showed_is_not_lost,
    windows_change_their_size,
    surfaces_have_their_own_materials,
}

/// Keep the guard until the renderer is dropped: `(_guard, renderer)` does, as
/// the last variable is dropped first.
fn renderer(width: u32, height: u32) -> Option<(MutexGuard<'static, ()>, Renderer)> {
    let guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    match pollster::block_on(Renderer::new_headless(width, height, true)) {
        Ok(mut renderer) => {
            match IS_FLOAT.get() {
                true => renderer.test_3d(Way3D::Float4, &[]),
                false => renderer.test_3d(Way3D::Simple4, &[Way3D::Float1]),
            }
            Some((guard, renderer))
        }
        Err(e) => {
            let ci = std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "false");
            assert!(!ci, "no software graphics driver: {e}");
            let _ = writeln!(std::io::stderr(), "SKIPPED, nothing was drawn: {e}");
            None
        }
    }
}

const RED: Color = Color::rgb(1.0, 0.0, 0.0);
const GREEN: Color = Color::rgb(0.0, 1.0, 0.0);
const BLUE: Color = Color::rgb(0.0, 0.0, 1.0);

/// Sees 2 metres from top to bottom, from (0, 0, 5) along -Z.
fn camera() -> Node {
    let camera = Camera3D {
        projection: Projection::Orthogonal,
        size: 2.0,
        ..Default::default()
    };
    Node::camera_3d("Camera", camera).with_position_3d(vec3(0.0, 0.0, 5.0))
}

/// With that camera, on black. Whole pixels are easier to work out, so edges are
/// not smooth.
fn scene() -> SceneTree {
    let mut tree = SceneTree::new();
    tree.msaa_3d = Msaa::Disabled;
    tree.clear_color = Color::BLACK;
    tree.set_window_size(vec2(100.0, 100.0), 1.0);
    add(&mut tree, camera());
    tree
}

fn add(tree: &mut SceneTree, node: Node) -> NodeId {
    tree.add_child(tree.root(), node)
}

/// Shines along -Z, on what the camera sees.
fn sun(energy: f32) -> Node {
    let light = DirectionalLight3D {
        light_energy: energy,
        ..Default::default()
    };
    Node::directional_light_3d("Sun", light)
}

fn ambient(color: Color, energy: f32) -> Node {
    let environment = Environment {
        ambient_light_source: AmbientLightSource::Color,
        ambient_light_color: color,
        ambient_light_energy: energy,
        ..Default::default()
    };
    Node::world_environment("World", environment)
}

fn turned(rotation: Quat) -> Transform3D {
    Transform3D {
        rotation,
        ..Default::default()
    }
}

fn unshaded(color: Color) -> StandardMaterial3D {
    StandardMaterial3D {
        albedo_color: color,
        shading_mode: ShadingMode::Unshaded,
        ..Default::default()
    }
}

/// A box of one metre.
fn cube(tree: &mut SceneTree, material: StandardMaterial3D) -> Node {
    let material = tree.materials_3d.add(material);
    let mesh = tree.meshes.add(BoxMesh {
        material,
        ..Default::default()
    });
    Node::mesh_instance_3d("Box", mesh)
}

/// A square of one metre that is seen from +Z, with the upper left at uv (0, 0).
fn square(tree: &mut SceneTree, material: StandardMaterial3D) -> Node {
    let material = tree.materials_3d.add(material);
    let mesh = tree.meshes.add(PlaneMesh {
        size: Vec2::ONE,
        orientation: rge_core::PlaneOrientation::FaceZ,
        material,
        ..Default::default()
    });
    Node::mesh_instance_3d("Square", mesh)
}

fn frame(tree: &mut SceneTree) -> (DrawList, Vec<TextureUpload>) {
    tree.refresh();
    (tree.draw_list(), tree.textures.take_pending())
}

fn draw(renderer: &mut Renderer, tree: &mut SceneTree) -> Image {
    let (list, textures) = frame(tree);
    let image = renderer.render_to_image(&list, textures).expect("a frame");
    let errors = renderer.take_errors();
    assert!(errors.is_empty(), "{errors:?}");
    let way = list.scene_3d.as_ref();
    let way = way.map(|scene| match (IS_FLOAT.get(), scene.msaa) {
        (true, Msaa::Disabled) => Way3D::Float1,
        (true, _) => Way3D::Float4,
        (false, Msaa::Disabled) => Way3D::Simple1,
        (false, _) => Way3D::Simple4,
    });
    assert_eq!(renderer.way_3d(), way);
    image
}

fn pixel(image: &Image, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * image.width + x) * 4) as usize;
    image.rgba[at..at + 3].try_into().expect("three channels")
}

/// Drivers round differently.
#[track_caller]
fn assert_near(actual: [u8; 3], expected: [u8; 3], what: &str) {
    let near = actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 1);
    assert!(near, "{what}: {actual:?} instead of {expected:?}");
}

/// Draws the scene and returns the color in the middle of the picture.
fn middle(renderer: &mut Renderer, tree: &mut SceneTree) -> [u8; 3] {
    let image = draw(renderer, tree);
    pixel(&image, image.width / 2, image.height / 2)
}

/// On the ray through pixel (50, 50), in front of the square at z = 0.
fn above_middle(z: f32) -> Vec3 {
    vec3(0.01, -0.01, z)
}

fn a_lamp_fades_with_distance() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let surface = square(&mut tree, StandardMaterial3D::default());
    add(&mut tree, surface);
    let lamp = OmniLight3D {
        light_color: Color::rgb(1.0, srgb(0.25), 0.0),
        light_energy: 0.5,
        light_specular: 0.0,
        omni_range: 4.0,
        ..Default::default()
    };
    let id = add(&mut tree, Node::omni_light_3d("Lamp", lamp));
    for (d, decay) in [(0.5, 1), (1.0, 1), (2.0, 2), (3.0, 0), (4.0, 1), (4.5, 1)] {
        tree.set_global_position_3d(id, above_middle(d));
        tree.omni_light_3d_mut(id).unwrap().omni_attenuation = decay as f32;
        let d = f64::from(d);
        let weight = (1.0 - (d / 4.0).powi(4)).max(0.0).powi(2) / d.powi(decay);
        let expected = [0.5, 0.125, 0.0].map(|c| byte(c * weight));
        let what = format!("{d} metres, attenuation {decay}");
        assert_near(middle(&mut renderer, &mut tree), expected, &what);
    }
}

fn inside_and_outside_a_spot() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let surface = square(
        &mut tree,
        StandardMaterial3D {
            metallic_specular: 0.0,
            ..Default::default()
        },
    );
    add(&mut tree, surface);
    let spot = SpotLight3D {
        light_color: BLUE,
        spot_range: 1.0,
        spot_attenuation: 0.0,
        spot_angle: 45.0,
        spot_angle_attenuation: 2.0,
        ..Default::default()
    };
    let node = Node::spot_light_3d("Spot", spot).with_position_3d(above_middle(0.2));
    let id = add(&mut tree, node);
    let image = draw(&mut renderer, &mut tree);
    // Ten pixels to either side the cosine is cos(45°). Godot uses the
    // reciprocal of spot_angle_attenuation, here a square root.
    for dx in [0, 5, 9, 10, 12] {
        let d = 0.2_f64.hypot(f64::from(dx) * 0.02);
        let cosine = 0.2 / d;
        let rim = (1.0 - cosine) / (1.0 - 0.5_f64.sqrt());
        let cone = 1.0 - rim.clamp(0.0001, 1.0).sqrt();
        let expected = byte(cosine * cone * (1.0 - d.powi(4)).powi(2));
        for x in [50 - dx, 50 + dx] {
            assert_near(pixel(&image, x, 50), [0, 0, expected], "across the cone");
        }
    }
    tree.set_rotation_degrees_3d(id, vec3(0.0, 90.0, 0.0));
    assert_eq!(middle(&mut renderer, &mut tree), [0; 3]);
}

fn lamps_add_up() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let surface = square(&mut tree, StandardMaterial3D::default());
    add(&mut tree, surface);
    let mut ids = Vec::new();
    for i in 0..32 {
        let lamp = OmniLight3D {
            light_energy: 1.0 / 32.0,
            light_specular: 0.0,
            light_color: match i {
                0 => RED,
                31 => BLUE,
                _ => GREEN,
            },
            omni_range: 2.0,
            ..Default::default()
        };
        let node = Node::omni_light_3d(format!("Lamp{i}"), lamp);
        ids.push(add(&mut tree, node.with_position_3d(above_middle(1.0))));
        if i == 2 || i == 31 {
            let one = (15.0_f64 / 16.0).powi(2) / 32.0;
            let counts = if i == 2 { [1, 2, 0] } else { [1, 30, 1] };
            let expected = counts.map(|n| byte(f64::from(n) * one));
            assert_near(
                middle(&mut renderer, &mut tree),
                expected,
                "sum in linear light",
            );
            assert_eq!(renderer.draw_calls(), 1);
        }
    }
    // Those that are hidden leave no light behind.
    for id in ids.drain(1..) {
        tree.node_mut(id).unwrap().visible = false;
    }
    let one = byte((15.0_f64 / 16.0).powi(2) / 32.0);
    let left = middle(&mut renderer, &mut tree);
    assert_near(left, [one, 0, 0], "only the first is left");
}

fn highlights_follow_the_lamp() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for (scale, roughness) in [(Vec3::ONE, 0.5), (vec3(-1.5, 0.8, 2.0), 0.75)] {
        let mut tree = scene();
        let surface = square(
            &mut tree,
            StandardMaterial3D {
                albedo_color: Color::BLACK,
                roughness,
                ..Default::default()
            },
        );
        add(&mut tree, surface.with_scale_3d(scale));
        let lamp = OmniLight3D {
            omni_range: 1.0,
            omni_attenuation: 0.0,
            ..Default::default()
        };
        let id = add(&mut tree, Node::omni_light_3d("Lamp", lamp));
        for (x, offset) in [(60, 0.2), (40, -0.2)] {
            tree.set_global_position_3d(id, above_middle(0.2) + Vec3::X * offset);
            let image = draw(&mut renderer, &mut tree);
            // Black plastic, seen head on. At its peak pi*D = 1/r^4,
            // visibility = 1/4 and Fresnel = 0.04.
            let r4 = f64::from(roughness).powi(4);
            let peak = 0.01 / r4 * (1.0 - 0.2_f64.powi(4)).powi(2);
            assert_near(pixel(&image, x, 50), [byte(peak); 3], "the peak");
            // At the centre the light is 45° off axis, the half vector 22.5°.
            let nl = 0.5_f64.sqrt();
            let nh2 = (1.0 + nl) * 0.5;
            let distribution = r4 / (1.0 - nh2 + r4 * nh2).powi(2);
            let visibility = 0.5 / (2.0 * nl + (1.0 - nl) * r4.sqrt());
            let fresnel = 0.04 + 0.96 * (1.0 - nh2.sqrt()).powi(5);
            let fade = (1.0 - 0.08_f64.powi(2)).powi(2);
            let side = byte(nl * distribution * visibility * fresnel * fade);
            assert_near(pixel(&image, 50, 50), [side; 3], "beside the peak");
        }
    }
}

fn metal_reflects_its_color() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let surface = square(
        &mut tree,
        StandardMaterial3D {
            albedo_color: Color::rgb(1.0, srgb(0.25), srgb(0.0625)),
            metallic: 1.0,
            metallic_specular: 0.0,
            roughness: 0.5,
            ..Default::default()
        },
    );
    add(&mut tree, surface);
    let color = [1.0, 0.25, 0.0625];
    let id = add(&mut tree, sun(0.125));
    // No diffuse. The highlight is 0.125 / (4 * 0.5^4) times albedo.
    assert_near(
        middle(&mut renderer, &mut tree),
        color.map(|c| byte(0.5 * c)),
        "metal",
    );
    tree.directional_light_3d_mut(id).unwrap().light_specular = 0.0;
    assert_eq!(middle(&mut renderer, &mut tree), [0; 3]);
    add(&mut tree, ambient(Color::WHITE, 1.0));
    // Lazarov at roughness 1/2 and N.V = 1.
    let bias = 1.04 * (0.5 * 2.0_f64.powf(-9.28) + 0.02875);
    let expected = color.map(|c| byte(c * (0.754 - bias) + bias - 0.029));
    assert_near(
        middle(&mut renderer, &mut tree),
        expected,
        "ambient reflection",
    );
}

fn glass_reflects_with_its_alpha() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let surface = square(
        &mut tree,
        StandardMaterial3D {
            albedo_color: Color::BLACK.with_alpha(0.25),
            transparency: Transparency::Alpha,
            metallic_specular: 1.0,
            roughness: 0.5,
            ..Default::default()
        },
    );
    add(&mut tree, surface);
    add(&mut tree, sun(1.0));
    // Alpha times 0.16 / (4 * 0.5^4).
    assert_near(middle(&mut renderer, &mut tree), [byte(0.16); 3], "glass");
}

fn emission_and_light_are_tonemapped_together() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let material = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: GREEN,
        roughness: 0.5,
        emission: Color::rgb(srgb(0.25), 0.0, 0.0),
        emission_energy_multiplier: 8.0,
        ..Default::default()
    });
    let node = square(&mut tree, StandardMaterial3D::default()).with_material_override(material);
    add(&mut tree, node);
    let lamp = OmniLight3D {
        omni_range: 2.0,
        light_specular: 0.25,
        ..Default::default()
    };
    add(
        &mut tree,
        Node::omni_light_3d("Lamp", lamp).with_position_3d(above_middle(1.0)),
    );
    let (env, white) = tonemap(ToneMapper::Reinhardt, 0.75);
    add(&mut tree, Node::world_environment("World", env));
    // Diffuse green plus a white highlight of 0.16 * (2 * 0.25).
    let weight = (15.0_f64 / 16.0).powi(2);
    let shown =
        |rgb: [f64; 3]| tonemapped(ToneMapper::Reinhardt, white, rgb.map(|v| v * 0.75)).map(byte);
    for emitted in [0.0, 2.0] {
        tree.materials_3d
            .get_mut(material)
            .unwrap()
            .emission_enabled = emitted > 0.0;
        let expected = shown([emitted + 0.08 * weight, 1.08 * weight, 0.08 * weight]);
        assert_near(middle(&mut renderer, &mut tree), expected, "red emission");
    }
    tree.materials_3d.get_mut(material).unwrap().shading_mode = ShadingMode::Unshaded;
    assert_near(
        middle(&mut renderer, &mut tree),
        shown([0.0, 1.0, 0.0]),
        "unshaded",
    );
}

fn extreme_lamps_and_surfaces() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for (z, decay, roughness, red) in [
        (0.0, 10.0, 0.0, 0),
        (0.00001, 10.0, 0.0001, 255),
        (500_000.0, -10.0, 0.0, 255),
        (500_000.0, 10.0, 0.5, 0),
    ] {
        let mut tree = scene();
        let node = square(
            &mut tree,
            StandardMaterial3D {
                roughness,
                emission_enabled: true,
                emission: BLUE,
                emission_energy_multiplier: 0.5,
                ..Default::default()
            },
        );
        add(&mut tree, node);
        let lamp = OmniLight3D {
            light_color: RED,
            light_energy: 1e9,
            omni_range: 1e6,
            omni_attenuation: decay,
            ..Default::default()
        };
        add(
            &mut tree,
            Node::omni_light_3d("Lamp", lamp).with_position_3d(above_middle(z)),
        );
        assert_near(
            middle(&mut renderer, &mut tree),
            [red, 0, 188],
            "extreme light",
        );
    }
}

/// A normal at right angles to the view and facing the sun.
fn seen_edge_on() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let material = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::BLACK,
        roughness: 0.5,
        ..Default::default()
    });
    let mesh = tree.meshes.add(ArrayMesh::new(vec![MeshSurface {
        vertices: vec![
            vec3(-0.5, -0.5, 0.0),
            vec3(0.0, 0.5, 0.0),
            vec3(0.5, -0.5, 0.0),
        ],
        normals: vec![Vec3::X; 3],
        material,
        ..Default::default()
    }]));
    add(&mut tree, Node::mesh_instance_3d("Triangle", mesh));
    add(
        &mut tree,
        sun(1.0).with_rotation_degrees_3d(vec3(0.0, 90.0, 0.0)),
    );
    // N.L = 1, N.V is bounded below by 0.0001. N.H and L.H are cos(45°).
    let fresnel = 0.04 + 0.96 * (1.0 - 0.5_f64.sqrt()).powi(5);
    let distribution = 0.0625 / (0.5_f64 + 0.5 * 0.0625).powi(2);
    let visibility = 0.5 / (0.75 * 0.0002 + 0.25 * 1.0001);
    let expected = byte(fresnel * distribution * visibility);
    assert_near(middle(&mut renderer, &mut tree), [expected; 3], "edge on");
    // Godot omits the direct highlight at exactly zero roughness.
    tree.materials_3d.get_mut(material).unwrap().roughness = 0.0;
    assert_eq!(middle(&mut renderer, &mut tree), [0; 3]);
}

fn colors_and_the_sun() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let node = cube(&mut tree, unshaded(Color::hex(0x808080)));
    add(&mut tree, node);
    let image = draw(&mut renderer, &mut tree);
    assert_near(pixel(&image, 50, 50), [128; 3], "unshaded");
    // Exactly its size, and black around it.
    for (at, inside) in [(24, false), (25, true), (74, true), (75, false)] {
        let color = [if inside { 128 } else { 0 }; 3];
        assert_near(pixel(&image, at, 50), color, "from left to right");
        assert_near(pixel(&image, 50, at), color, "from top to bottom");
    }
    assert_eq!((renderer.draw_calls(), renderer.meshes_drawn()), (1, 1));

    // Head on, GGX adds 0.04 / 4 to white. At 60 degrees it adds
    // 0.5 * (0.04 + 0.96 * (1 - cos(30°))^5) / 3 to 0.5.
    let turned = Quat::from_rotation_y(60f32.to_radians());
    for (energy, rotation, value) in [
        (1.0, Quat::IDENTITY, 255),
        (0.5, Quat::IDENTITY, 188),
        (1.0, turned, 189),
        (1.0, turned.inverse(), 189),
        // From behind.
        (1.0, Quat::from_rotation_y(std::f32::consts::PI), 0),
        (4.0, Quat::IDENTITY, 255),
    ] {
        let mut tree = scene();
        let node = cube(&mut tree, StandardMaterial3D::default());
        add(&mut tree, node);
        add(&mut tree, sun(energy).with_rotation_3d(rotation));
        let what = format!("energy {energy}, turned by {rotation}");
        assert_near(middle(&mut renderer, &mut tree), [value; 3], &what);
        tree.debug.unshaded = true;
        assert_near(middle(&mut renderer, &mut tree), [255; 3], "all unshaded");
    }
}

/// A ball, whose normals are known at each pixel, lit from everywhere.
fn the_sun_comes_from_where_it_should() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let mesh = tree.meshes.add(SphereMesh::default());
    let ball = add(&mut tree, Node::mesh_instance_3d("Ball", mesh));
    let sun = add(&mut tree, sun(1.0));
    let (r32, r60) = (32f32.to_radians(), 60f32.to_radians());
    for (rotation, toward) in [
        (Quat::IDENTITY, vec3(0.0, 0.0, 1.0)),
        // Shines down, and away from the camera.
        (Quat::from_rotation_x(-r60), vec3(0.0, r60.sin(), r60.cos())),
        // From the right, and from behind on the left.
        (Quat::from_rotation_y(90f32.to_radians()), Vec3::X),
        (
            Quat::from_rotation_y(std::f32::consts::PI + r32),
            vec3(-r32.sin(), 0.0, -r32.cos()),
        ),
    ] {
        tree.set_transform_3d(sun, turned(rotation));
        // The ball is the same however it is turned.
        for ball_turn in [
            Quat::IDENTITY,
            Quat::from_euler(EulerRot::XYZ, 0.4, 2.0, 1.0),
        ] {
            tree.set_transform_3d(ball, turned(ball_turn));
            let image = draw(&mut renderer, &mut tree);
            for (x, y) in (30..70).flat_map(|x| (30..70).map(move |y| (x, y))) {
                // The radius is 25 pixels.
                let n = vec2(x as f32 - 49.5, 49.5 - y as f32) / 25.0;
                if n.length() > 0.9 {
                    continue;
                }
                let normal = n.extend((1.0 - n.length_squared()).sqrt());
                // At roughness 1, pi times D is 1 and visibility is
                // 1 / (2 * (N.L + N.V)). V points along +Z.
                let nl = normal.dot(toward).max(0.0);
                let lh = ((1.0 + toward.z) * 0.5).sqrt();
                let fresnel = 0.04 + 0.96 * (1.0 - lh).powi(5);
                let light = (nl + nl * fresnel / (2.0 * (nl + normal.z))).min(1.0);
                let seen = linear(pixel(&image, x, y)[0]);
                assert!(
                    (seen - light).abs() < 0.015,
                    "{toward}, turned by {ball_turn}, {x}, {y}: {seen} instead of {light}"
                );
            }
        }
    }
}

fn linear(value: u8) -> f32 {
    Color::rgb(f32::from(value) / 255.0, 0.0, 0.0).to_linear()[0]
}

/// What a mode makes of light, from the formulas of Godot and not from the
/// shader. Before anything is cut off.
fn tonemapped(mode: ToneMapper, white: f64, light: [f64; 3]) -> [f64; 3] {
    let rows = |m: [[f64; 3]; 3], v: [f64; 3]| {
        m.map(|row| row.iter().zip(v).map(|(a, b)| a * b).sum::<f64>())
    };
    match mode {
        ToneMapper::Reinhardt => light.map(|c| c * (1.0 + c / (white * white)) / (1.0 + c)),
        ToneMapper::Filmic => {
            let f = |x: f64| {
                (x * (0.88 * x + 0.06) + 0.002) / (x * (0.88 * x + 0.6) + 0.06) - 0.01 / 0.3
            };
            light.map(|c| f(c) / f(white))
        }
        ToneMapper::Aces => {
            let q = |x: f64| {
                let below = x * (0.983729 * x + 0.432951) + 0.238081;
                (x * (x + 0.0245786) - 0.000090537) / below
            };
            let into = [
                [0.59719, 0.35458, 0.04823],
                [0.07600, 0.90834, 0.01566],
                [0.02840, 0.13383, 0.83777],
            ];
            let out = [
                [1.60475, -0.53108, -0.07367],
                [-0.10208, 1.10813, -0.00605],
                [-0.00327, -0.07276, 1.07602],
            ];
            let seen = rows(into, light).map(|x| q(1.8 * x));
            rows(out, seen).map(|c| c / q(1.8 * white))
        }
        ToneMapper::Agx => {
            // White 16.29 and contrast 1.25, the defaults.
            let curve = |x: f64| {
                if x < 0.18 {
                    return x.powf(1.25) / (x.powf(1.25) + 0.534112);
                }
                let s = x - 0.18;
                0.18 + 1.025 * s * (1.0 + s / 324.415) / (1.0 + 1.025 * s / 0.82)
            };
            let into = [
                [0.544814746, 0.373787398, 0.081397855],
                [0.140416948, 0.754137555, 0.105445497],
                [0.088810420, 0.178871756, 0.732317824],
            ];
            let out = [
                [1.964887412, -0.855988496, -0.108898916],
                [-0.299313365, 1.326397965, -0.027084600],
                [-0.164352743, -0.238183969, 1.402536712],
            ];
            rows(out, rows(into, light).map(|x| curve(x).min(1.0)))
        }
        _ => light,
    }
}

/// As a picture has it.
fn byte(linear: f64) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let c = match c <= 0.0031308 {
        true => 12.92 * c,
        false => 1.055 * c.powf(1.0 / 2.4) - 0.055,
    };
    (c * 255.0).round() as u8
}

/// On blue, with this mode, and a white of 4 for Reinhardt and 6 for others.
fn tonemap(mode: ToneMapper, exposure: f32) -> (Environment, f64) {
    let white = if mode == ToneMapper::Reinhardt {
        4.0
    } else {
        6.0
    };
    let environment = Environment {
        background_mode: BackgroundMode::Color,
        background_color: Color::rgb(0.0, 0.0, 1.0),
        ambient_light_source: AmbientLightSource::Color,
        ambient_light_color: Color::BLACK,
        tonemap_mode: mode,
        tonemap_exposure: exposure,
        tonemap_white: white as f32,
        ..Default::default()
    };
    (environment, white)
}

fn light_becomes_colors() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    use ToneMapper::{Aces, Agx, Filmic, Linear, Reinhardt};
    // Unshaded white, or white in a sun of `energy` with this much of red, green
    // and blue. The numbers were worked out apart from this test too.
    let pale = [1.0, 0.05, 0.025];
    for (mode, exposure, sunny, expected) in [
        (Linear, 1.0, None, [255; 3]),
        (Reinhardt, 1.0, None, [193; 3]),
        (Filmic, 1.0, None, [213; 3]),
        (Aces, 1.0, None, [231; 3]),
        (Agx, 1.0, None, [203; 3]),
        // Exposure comes before the curve.
        (Linear, 0.5, None, [188; 3]),
        (Filmic, 0.5, None, [181; 3]),
        (Agx, 0.5, None, [172; 3]),
        (Linear, 1.0, Some((4.0, [1.0; 3])), [255; 3]),
        (Reinhardt, 1.0, Some((4.0, [1.0; 3])), [255; 3]),
        (Filmic, 1.0, Some((4.0, [1.0; 3])), [250; 3]),
        (Aces, 1.0, Some((4.0, [1.0; 3])), [253; 3]),
        (Agx, 1.0, Some((4.0, [1.0; 3])), [240; 3]),
        (Filmic, 1.0, Some((4.0, pale)), [250, 131, 94]),
        (Aces, 1.0, Some((4.0, pale)), [255, 197, 146]),
        (Agx, 1.0, Some((4.0, pale)), [255, 177, 151]),
        // And before light is limited to what the target can hold.
        (Linear, 0.0001, Some((8000.0, [1.0; 3])), [232; 3]),
    ] {
        let what = format!("{mode:?}, exposure {exposure}, {sunny:?}");
        let (environment, white) = tonemap(mode, exposure);
        let colors = |light: [f32; 3]| {
            let light = light.map(|c| f64::from(c) * f64::from(exposure));
            tonemapped(mode, white, light).map(byte)
        };
        let mut tree = scene();
        // Head on, white reflects 1 diffuse and 0.01 specular.
        let light = sunny.map_or([1.0; 3], |(energy, light)| light.map(|c| c * energy * 1.01));
        let worked_out = colors(light);
        assert_near(worked_out, expected, &format!("{what}: the test itself"));
        let material = match sunny {
            None => unshaded(Color::WHITE),
            Some(_) => StandardMaterial3D::default(),
        };
        let node = cube(&mut tree, material);
        add(&mut tree, node);
        if let Some((light_energy, [r, g, b])) = sunny {
            let light = DirectionalLight3D {
                light_energy,
                light_color: Color::rgb(srgb(r), srgb(g), srgb(b)),
                ..Default::default()
            };
            add(&mut tree, Node::directional_light_3d("Sun", light));
        }
        add(&mut tree, Node::world_environment("World", environment));
        // What is 2D stays as it is, on the box and beside it.
        for x in [0.0, 45.0] {
            let rect = Node::rect("Rect", vec2(10.0, 10.0), Color::WHITE);
            add(&mut tree, rect.with_position(vec2(x, 30.0)));
        }
        let image = draw(&mut renderer, &mut tree);
        assert_near(pixel(&image, 50, 60), expected, &what);
        let behind = format!("{what}: the background");
        assert_near(pixel(&image, 10, 80), colors([0.0, 0.0, 1.0]), &behind);
        assert_eq!(pixel(&image, 5, 35), [255; 3], "{what}: beside it");
        assert_eq!(pixel(&image, 50, 35), [255; 3], "{what}: on it");
    }
}

/// A target that keeps every number would subtract what is behind.
fn alpha_and_colors_have_limits() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut with = |color: Color| {
        let mut tree = scene();
        let behind = cube(&mut tree, unshaded(Color::hex(0x808080)));
        add(&mut tree, behind);
        let glass = StandardMaterial3D {
            transparency: Transparency::Alpha,
            ..unshaded(color)
        };
        let glass = square(&mut tree, glass).with_position_3d(vec3(0.0, 0.0, 1.0));
        add(&mut tree, glass);
        middle(&mut renderer, &mut tree)
    };
    let red = Color::hex(0xc04020);
    assert_near(with(red), [0xc0, 0x40, 0x20], "opaque");
    assert_near(with(red.with_alpha(2.0)), [0xc0, 0x40, 0x20], "alpha 2");
    assert_near(with(red.with_alpha(-1.0)), [128; 3], "alpha -1");
    assert_near(with(Color::rgb(-1.0, 1.0, -9.0)), [0, 255, 0], "negative");
    // Half of 0.2159 and nothing.
    let half = Color::rgb(-1.0, 0.0, 0.0).with_alpha(0.5);
    assert_near(with(half), [93; 3], "negative glass");

    // Light ends at 4096, long before a target cannot hold it. Two panes that
    // each let a 128th through leave a quarter of white.
    let mut tree = scene();
    let white = cube(&mut tree, StandardMaterial3D::default());
    add(&mut tree, white);
    add(&mut tree, sun(1.0e6));
    for z in [1.0, 2.0] {
        let glass = StandardMaterial3D {
            transparency: Transparency::Alpha,
            ..unshaded(Color::BLACK.with_alpha(127.0 / 128.0))
        };
        let glass = square(&mut tree, glass).with_position_3d(vec3(0.0, 0.0, z));
        add(&mut tree, glass);
    }
    let expected = if IS_FLOAT.get() { 137 } else { 0 };
    let color = middle(&mut renderer, &mut tree);
    assert_near(color, [expected; 3], "too much light");
}

/// A difference between the two: a target that keeps light shows through glass
/// how bright it was.
fn glass_over_what_is_brighter_than_white() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let white = cube(&mut tree, StandardMaterial3D::default());
    add(&mut tree, white);
    add(&mut tree, sun(4.0));
    let glass = StandardMaterial3D {
        transparency: Transparency::Alpha,
        ..unshaded(Color::BLACK.with_alpha(0.5))
    };
    let glass = square(&mut tree, glass).with_position_3d(vec3(0.0, 0.0, 1.0));
    add(&mut tree, glass);
    let expected = if IS_FLOAT.get() { 255 } else { 188 };
    let color = middle(&mut renderer, &mut tree);
    assert_near(color, [expected; 3], "half of 4");
}

/// The other one: how bright the glass is.
fn glass_that_is_brighter_than_white_itself() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for (alpha, energy, from_all_sides, float, simple) in [
        // Before blending: 1.01 times the sun plus 1.015696 times ambient.
        // Without a float target the sum stops at white.
        (0.5, 1.0, 0.0, 188, 188),
        (0.5, 0.5, 0.5, 189, 188),
        (0.5, 1.0, 0.25, 208, 188),
        (0.5, 1.0, 0.5, 226, 188),
        (0.5, 3.0, 0.0, 255, 188),
        (0.25, 3.0, 0.0, 226, 137),
    ] {
        let mut tree = scene();
        let glass = StandardMaterial3D {
            albedo_color: Color::WHITE.with_alpha(alpha),
            transparency: Transparency::Alpha,
            ..Default::default()
        };
        let glass = square(&mut tree, glass);
        add(&mut tree, glass);
        add(&mut tree, sun(energy));
        add(&mut tree, ambient(Color::WHITE, from_all_sides));
        let expected = if IS_FLOAT.get() { float } else { simple };
        let color = middle(&mut renderer, &mut tree);
        let what = format!("alpha {alpha}, light {energy} + {from_all_sides}");
        assert_near(color, [expected; 3], &what);
    }
}

/// Their linear numbers do not fit.
fn huge_colors_are_bright() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for huge in [1e5, 1e17, 1e30, f32::MAX] {
        let color = Color::rgb(huge, 0.5, 0.0);
        let mut tree = scene();
        tree.clear_color = color;
        let node = cube(&mut tree, unshaded(color));
        add(&mut tree, node);
        let image = draw(&mut renderer, &mut tree);
        assert_near(pixel(&image, 10, 10), [255, 128, 0], "background");
        assert_near(pixel(&image, 50, 50), [255, 128, 0], "unshaded");
        let sun_of = |light_color| {
            let light = DirectionalLight3D {
                light_color,
                ..Default::default()
            };
            Node::directional_light_3d("Sun", light)
        };
        for (what, albedo_color, light, expected, diffuse) in [
            (
                "light",
                Color::WHITE,
                sun_of(color),
                [255, 128, 0],
                [255, 128, 0],
            ),
            (
                "all sides",
                Color::WHITE,
                ambient(color, 1.0),
                [255, 128, 0],
                [255, 128, 0],
            ),
            // Plastic reflects the sun even in channels with no albedo.
            (
                "material",
                color,
                sun_of(Color::WHITE),
                [255, 130, 25],
                [255, 128, 0],
            ),
            (
                "light on green",
                GREEN,
                sun_of(color),
                [255, 128, 0],
                [0, 128, 0],
            ),
            (
                "material in blue light",
                color,
                sun_of(BLUE),
                [0, 0, 25],
                [0, 0, 0],
            ),
        ] {
            let mut tree = scene();
            let material = tree.materials_3d.add(StandardMaterial3D {
                albedo_color,
                ..Default::default()
            });
            let node =
                cube(&mut tree, StandardMaterial3D::default()).with_material_override(material);
            add(&mut tree, node);
            add(&mut tree, light);
            let lit = middle(&mut renderer, &mut tree);
            assert_near(lit, expected, &format!("{what}, {huge}"));
            // With no reflection, even the strongest light times zero is zero.
            tree.materials_3d
                .get_mut(material)
                .unwrap()
                .metallic_specular = 0.0;
            assert_near(
                middle(&mut renderer, &mut tree),
                diffuse,
                &format!("diffuse {what}, {huge}"),
            );
        }
    }
}

/// They are as if they had not been set, or black, and nothing else changes.
fn numbers_that_are_none() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    type Change<'a> =
        &'a dyn Fn(&mut StandardMaterial3D, &mut DirectionalLight3D, &mut Environment);
    // The box and what is behind it.
    let mut with = |change: Change<'_>| {
        let mut tree = scene();
        let mut material = StandardMaterial3D {
            albedo_color: Color::hex(0x808080),
            albedo_texture: four_pixels(&mut tree),
            ..Default::default()
        };
        let mut light = DirectionalLight3D {
            light_energy: 0.5,
            ..Default::default()
        };
        let mut environment = tonemap(ToneMapper::Agx, 1.0).0;
        environment.ambient_light_color = Color::WHITE;
        environment.ambient_light_energy = 0.5;
        change(&mut material, &mut light, &mut environment);
        let node = cube(&mut tree, material);
        add(&mut tree, node);
        add(&mut tree, Node::directional_light_3d("Sun", light));
        add(&mut tree, Node::world_environment("World", environment));
        let image = draw(&mut renderer, &mut tree);
        [pixel(&image, 30, 30), pixel(&image, 10, 10)]
    };
    let usual = with(&|_, _, _| {});
    // Only the reflection remains on black plastic.
    let reflected = (0.01 + 0.015696) * 0.5;
    let on_black = tonemapped(ToneMapper::Agx, 16.29, [reflected; 3]).map(byte);
    let no_highlight = with(&|_, l, _| l.light_specular = 0.0);
    let no_sun = with(&|_, l, _| l.light_energy = 0.0);
    let no_ambient = with(&|_, _, e| e.ambient_light_energy = 0.0);
    let black = [0; 3];
    assert!(![usual[1], no_sun[0], no_ambient[0]].contains(&black));
    assert!(usual[0] != no_sun[0] && usual[0] != no_ambient[0]);
    for none in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let color = Color::rgb(none, none, none);
        let changes: [(&str, [[u8; 3]; 2], Change<'_>); 19] = [
            ("albedo", [on_black, usual[1]], &|m, _, _| {
                m.albedo_color = color
            }),
            ("alpha", usual, &|m, _, _| m.albedo_color.a = none),
            ("metallic", usual, &|m, _, _| m.metallic = none),
            ("specular", usual, &|m, _, _| m.metallic_specular = none),
            ("roughness", usual, &|m, _, _| m.roughness = none),
            ("emission", usual, &|m, _, _| {
                m.emission_enabled = true;
                m.emission = color;
            }),
            ("its energy", usual, &|m, _, _| {
                m.emission_enabled = true;
                m.emission = Color::WHITE;
                m.emission_energy_multiplier = none;
            }),
            ("highlight", no_highlight, &|_, l, _| {
                l.light_specular = none
            }),
            ("scale", usual, &|m, _, _| m.uv1_scale = Vec3::splat(none)),
            ("offset", usual, &|m, _, _| m.uv1_offset = Vec3::splat(none)),
            ("sun", no_sun, &|_, l, _| l.light_energy = none),
            ("its color", no_sun, &|_, l, _| l.light_color = color),
            ("ambient", no_ambient, &|_, _, e| {
                e.ambient_light_energy = none
            }),
            ("its color", no_ambient, &|_, _, e| {
                e.ambient_light_color = color
            }),
            ("background", [usual[0], black], &|_, _, e| {
                e.background_color = color
            }),
            ("exposure", usual, &|_, _, e| e.tonemap_exposure = none),
            ("white", usual, &|_, _, e| e.tonemap_white = none),
            ("white of AgX", usual, &|_, _, e| e.tonemap_agx_white = none),
            ("contrast", usual, &|_, _, e| e.tonemap_agx_contrast = none),
        ];
        for (what, expected, change) in changes {
            for (seen, expected) in with(change).into_iter().zip(expected) {
                assert_near(seen, expected, &format!("{what} is {none}"));
            }
        }
    }
}

fn light_from_all_sides() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut with = |nodes: Vec<Node>| {
        let mut tree = scene();
        let node = cube(&mut tree, StandardMaterial3D::default());
        add(&mut tree, node);
        for node in nodes {
            add(&mut tree, node);
        }
        middle(&mut renderer, &mut tree)
    };
    let alone = with(vec![ambient(Color::hex(0x808080), 1.0)]);
    // The environment BRDF at roughness 1 gives 0.4524 * 0.04 - 0.0024.
    assert_near(alone, [129; 3], "ambient alone");
    // 0.25 * (1.015696 + 1.01) in linear light.
    let both = with(vec![ambient(Color::WHITE, 0.25), sun(0.25)]);
    assert_near(both, [189; 3], "ambient and sun");
    assert_near(with(vec![]), [0; 3], "no light at all");
    // That of the background, which is not the color of the light here.
    let sky = Environment {
        background_mode: BackgroundMode::Color,
        background_color: Color::hex(0x336699),
        ambient_light_color: RED,
        ambient_light_energy: 3.0,
        ..Default::default()
    };
    let by_sky = with(vec![Node::world_environment("World", sky)]);
    assert_near(by_sky, [0x33, 0x67, 0x9a], "lit by the background");
}

/// A model in millimetres is lit like one in metres.
fn a_small_scale_makes_nothing_darker() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for scale in [1000.0, 1.0, 0.1, 0.001, 1e-5] {
        let mut tree = scene();
        let mesh = tree.meshes.add(BoxMesh {
            size: Vec3::splat(1.0 / scale),
            ..Default::default()
        });
        let node = Node::mesh_instance_3d("Box", mesh);
        add(&mut tree, node.with_scale_3d(Vec3::splat(scale)));
        add(&mut tree, sun(0.5));
        let what = format!("scale {scale}");
        assert_near(middle(&mut renderer, &mut tree), [188; 3], &what);
    }
}

fn normals_of_an_uneven_scale() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let half = 0.5;
    let mesh = tree.meshes.add(ArrayMesh {
        surfaces: vec![MeshSurface {
            vertices: vec![
                vec3(-half, half, 0.0),
                vec3(half, half, 0.0),
                vec3(half, -half, 0.0),
                vec3(-half, -half, 0.0),
            ],
            // Not of length 1 on purpose.
            normals: vec![vec3(0.0, 3.0, 3.0); 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            ..Default::default()
        }],
    });
    let node = Node::mesh_instance_3d("Mesh", mesh).with_scale_3d(vec3(1.0, 2.0, 1.0));
    let id = add(&mut tree, node);
    add(&mut tree, sun(1.0));
    // The plane becomes steeper: (0, 1, 2) / sqrt 5. Moved like a point it would
    // be (0, 2, 1) / sqrt 5. Both reflect another 0.01 head on.
    assert_near(middle(&mut renderer, &mut tree), [244; 3], "twice as high");
    // Turned inside out too: seen from behind, it shows nothing.
    let mirrored = Transform3D {
        scale: vec3(1.0, 2.0, -1.0),
        ..Default::default()
    };
    tree.set_transform_3d(id, mirrored);
    assert_near(middle(&mut renderer, &mut tree), [0; 3], "from behind");
    // A flat ball, turned a bit, has a color, though its transform cannot be
    // inverted.
    let ball = tree.meshes.add(SphereMesh::default());
    tree.mesh_instance_3d_mut(id).unwrap().mesh = ball;
    for turn in [0.0, 0.3, 1.0, -0.7] {
        let flat = Transform3D {
            scale: vec3(1.0, 1.0, 0.0),
            ..turned(Quat::from_rotation_y(turn))
        };
        tree.set_transform_3d(id, flat);
        // With light and view parallel, N.L cancels out of the reflection.
        let expected = byte(f64::from(turn.cos()) + 0.01);
        let what = format!("flat, turned by {turn}");
        assert_near(middle(&mut renderer, &mut tree), [expected; 3], &what);
    }
}

fn srgb(linear: f32) -> f32 {
    1.055 * linear.powf(1.0 / 2.4) - 0.055
}

fn what_is_nearer_hides_what_is_behind() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for red_first in [true, false] {
        let mut tree = scene();
        let red = cube(&mut tree, unshaded(RED)).with_position_3d(vec3(0.2, 0.0, 1.0));
        let blue = cube(&mut tree, unshaded(BLUE)).with_position_3d(vec3(-0.2, 0.0, -1.0));
        let nodes = if red_first { [red, blue] } else { [blue, red] };
        for node in nodes {
            add(&mut tree, node);
        }
        let image = draw(&mut renderer, &mut tree);
        assert_near(pixel(&image, 50, 50), [255, 0, 0], "in front");
        assert_near(pixel(&image, 20, 50), [0, 0, 255], "beside it");
        // It hides a transparent one too, but nothing hides behind that.
        let glass = StandardMaterial3D {
            transparency: Transparency::Alpha,
            ..unshaded(GREEN.with_alpha(0.5))
        };
        let behind = square(&mut tree, glass.clone());
        add(&mut tree, behind);
        let image = draw(&mut renderer, &mut tree);
        assert_near(pixel(&image, 50, 50), [255, 0, 0], "in front of the glass");
        assert_near(pixel(&image, 27, 50), [0, 188, 188], "through the glass");
    }
}

/// Two panes, the farther one first in the tree and last.
fn transparent_ones_are_blended_from_back_to_front() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for red_first in [true, false] {
        let mut tree = scene();
        let mut pane = |color: Color, z: f32| {
            let glass = StandardMaterial3D {
                transparency: Transparency::Alpha,
                ..unshaded(color.with_alpha(0.5))
            };
            square(&mut tree, glass).with_position_3d(vec3(0.0, 0.0, z))
        };
        let (red, blue) = (pane(RED, 1.0), pane(BLUE, -1.0));
        let nodes = if red_first { [red, blue] } else { [blue, red] };
        for node in nodes {
            add(&mut tree, node);
        }
        // Half of the red one and a quarter of the blue one: 188 and 137.
        let color = middle(&mut renderer, &mut tree);
        assert_near(color, [188, 0, 137], &format!("red first: {red_first}"));
    }
    // The back of a box behind its front, whichever is drawn first: half of it,
    // and half of what is left. 0.75 is 225.
    let mut tree = scene();
    let glass = StandardMaterial3D {
        transparency: Transparency::Alpha,
        cull_mode: CullMode3D::Disabled,
        ..unshaded(Color::WHITE.with_alpha(0.5))
    };
    for turn in [0.0, std::f32::consts::PI] {
        let node = cube(&mut tree, glass.clone());
        let id = add(
            &mut tree,
            node.with_rotation_3d(Quat::from_rotation_y(turn)),
        );
        assert_near(middle(&mut renderer, &mut tree), [225; 3], "both sides");
        tree.node_mut(id).unwrap().visible = false;
    }
    // Without `transparency` alpha is nothing.
    let mut tree = scene();
    let node = square(&mut tree, unshaded(RED.with_alpha(0.2)));
    add(&mut tree, node);
    assert_near(middle(&mut renderer, &mut tree), [255, 0, 0], "opaque");
}

/// A tint: the same mesh at the same place once more, with a glass material.
fn glass_shows_on_what_is_at_the_same_place() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let transform = Transform3D {
        position: vec3(0.1, -0.1, 0.3),
        scale: vec3(1.1, 0.9, 1.3),
        ..turned(Quat::from_euler(EulerRot::XYZ, 0.4, 0.7, 0.2))
    };
    for glass_first in [false, true] {
        let mut tree = scene();
        let node = cube(&mut tree, unshaded(Color::WHITE));
        let model = add(&mut tree, node);
        let mesh = tree.mesh_instance_3d(model).unwrap().mesh;
        let glass = tree.materials_3d.add(StandardMaterial3D {
            transparency: Transparency::Alpha,
            ..unshaded(RED.with_alpha(0.5))
        });
        let tint = Node::mesh_instance_3d("Tint", mesh).with_material_override(glass);
        let tint = add(&mut tree, tint);
        if glass_first {
            tree.move_child(tint, 0);
        }
        tree.set_transform_3d(model, transform);
        tree.set_transform_3d(tint, transform);
        let image = draw(&mut renderer, &mut tree);
        assert_near(pixel(&image, 50, 50), [255, 188, 188], "half red");
        assert_eq!(count(&image, [255; 3]), 0, "all of it");
    }
}

/// Cut-out pictures and soft edges.
fn alpha_is_that_of_the_color_the_texture_and_the_vertices() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let half = tree
        .textures
        .create_rgba(1, 1, vec![255, 255, 255, 128], true);
    let corner = |x: f32, y: f32| vec3(x, y, 0.0);
    let mesh = tree.meshes.add(ArrayMesh::new(vec![MeshSurface {
        vertices: vec![corner(-1.0, -1.0), corner(0.0, 1.0), corner(1.0, -1.0)],
        colors: vec![Color::WHITE.with_alpha(0.5); 3],
        ..Default::default()
    }]));
    let id = add(&mut tree, Node::mesh_instance_3d("Mesh", mesh));
    // White over black: 188 for a half of it, 137 for a quarter, 99 for an
    // eighth.
    for (color_alpha, texture, by_vertex, value) in [
        (1.0, TextureId::WHITE, false, 255),
        (0.5, TextureId::WHITE, false, 188),
        (1.0, half, false, 188),
        (1.0, TextureId::WHITE, true, 188),
        (0.5, half, false, 137),
        (1.0, half, true, 137),
        (0.5, half, true, 99),
    ] {
        for transparency in [Transparency::Alpha, Transparency::Disabled] {
            let material = tree.materials_3d.add(StandardMaterial3D {
                albedo_texture: texture,
                transparency,
                vertex_color_use_as_albedo: by_vertex,
                ..unshaded(Color::WHITE.with_alpha(color_alpha))
            });
            tree.mesh_instance_3d_mut(id).unwrap().material_override = material;
            let value = match transparency {
                Transparency::Alpha => value,
                _ => 255,
            };
            let what = format!("{transparency:?}, {color_alpha}, {texture:?}, {by_vertex}");
            assert_near(middle(&mut renderer, &mut tree), [value; 3], &what);
        }
    }
}

fn mirrored_ones_look_like_the_others() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut both = Vec::new();
    for x in [1.0, -1.0] {
        let mut tree = scene();
        let node = cube(&mut tree, StandardMaterial3D::default());
        let turn = Quat::from_rotation_x(0.6);
        add(
            &mut tree,
            node.with_rotation_3d(turn)
                .with_scale_3d(vec3(x * 0.8, 0.8, 0.8)),
        );
        add(
            &mut tree,
            sun(1.0).with_rotation_degrees_3d(vec3(-20.0, 0.0, 0.0)),
        );
        both.push(draw(&mut renderer, &mut tree));
    }
    // A box is the same in a mirror.
    let [plain, mirrored] = both.try_into().expect("two");
    let bright = |image: &Image| image.rgba.iter().filter(|c| **c > 100).count();
    assert!(bright(&plain) > 40 * 40 * 4, "there is a box");
    for (a, b) in plain.rgba.iter().zip(&mirrored.rgba) {
        assert!(a.abs_diff(*b) <= 1);
    }
}

fn sides_that_are_not_drawn() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let around = Quat::from_rotation_y(std::f32::consts::PI);
    for (cull_mode, front, back) in [
        (CullMode3D::Back, 255, 0),
        (CullMode3D::Front, 0, 255),
        (CullMode3D::Disabled, 255, 255),
    ] {
        for (rotation, scale_x, value) in [
            (Quat::IDENTITY, 1.0, front),
            (around, 1.0, back),
            (Quat::IDENTITY, -1.0, front),
            (around, -1.0, back),
        ] {
            let mut tree = scene();
            let material = StandardMaterial3D {
                cull_mode,
                ..Default::default()
            };
            let node = square(&mut tree, material);
            let node = node.with_rotation_3d(rotation);
            add(&mut tree, node.with_scale_3d(vec3(scale_x, 1.0, 1.0)));
            // From where it is seen, so also the back is lit.
            add(&mut tree, sun(1.0));
            let what = format!("{cull_mode:?}, turned by {rotation}, scale {scale_x}");
            assert_near(middle(&mut renderer, &mut tree), [value; 3], &what);
        }
    }
}

/// Four pixels: red, green / blue, white.
fn four_pixels(tree: &mut SceneTree) -> TextureId {
    let [red, green, blue] = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    let pixels = [red, green, blue, [255; 4]].concat();
    tree.textures.create_rgba(2, 2, pixels, false)
}

fn textures_and_vertex_colors() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let texture = four_pixels(&mut tree);
    let picture = StandardMaterial3D {
        albedo_texture: texture,
        texture_filter: TextureFilter3D::Nearest,
        ..unshaded(Color::WHITE)
    };
    let node = square(&mut tree, picture.clone());
    let id = add(&mut tree, node);
    let corners =
        |image: &Image| [(30, 30), (70, 30), (30, 70), (70, 70)].map(|(x, y)| pixel(image, x, y));
    let (r, g, b, w) = ([255, 0, 0], [0, 255, 0], [0, 0, 255], [255; 3]);
    let image = draw(&mut renderer, &mut tree);
    assert_eq!(corners(&image), [r, g, b, w]);
    // Crisp, whatever the texture says for 2D.
    assert_eq!(pixel(&image, 49, 30), r);

    let mut with = |change: fn(&mut StandardMaterial3D)| {
        let mut material = picture.clone();
        change(&mut material);
        let id_of = tree.materials_3d.add(material);
        tree.mesh_instance_3d_mut(id).unwrap().material_override = id_of;
        draw(&mut renderer, &mut tree)
    };
    let image = with(|m| m.uv1_offset = vec3(0.5, 0.0, 0.0));
    assert_eq!(corners(&image), [g, r, w, b], "moved by half of it");
    let image = with(|m| m.uv1_scale = vec3(2.0, 1.0, 1.0));
    assert_eq!(
        (pixel(&image, 30, 30), pixel(&image, 44, 30)),
        (r, g),
        "twice"
    );
    let image = with(|m| m.texture_filter = TextureFilter3D::Linear);
    // Half red and half green, mixed as light is: 188 each.
    let [red, green, _] = pixel(&image, 50, 30);
    assert!(
        red.abs_diff(188) < 8 && green.abs_diff(188) < 8,
        "{red}, {green}"
    );
    let image = with(|m| m.albedo_color = Color::hex(0x808080));
    assert_near(pixel(&image, 70, 70), [128; 3], "times the color");

    // Colors of vertices only count if the material wants them.
    let corner = |x: f32, y: f32| vec3(x, y, 0.0);
    let mesh = tree.meshes.add(ArrayMesh {
        surfaces: vec![MeshSurface {
            vertices: vec![corner(-1.0, -1.0), corner(0.0, 1.0), corner(1.0, -1.0)],
            colors: vec![Color::rgb(0.5, 0.25, 0.0); 3],
            ..Default::default()
        }],
    });
    for (is_used, color) in [(false, [255; 3]), (true, [128, 64, 0])] {
        let mut material = unshaded(Color::WHITE);
        material.vertex_color_use_as_albedo = is_used;
        let material_override = tree.materials_3d.add(material);
        *tree.mesh_instance_3d_mut(id).unwrap() = MeshInstance3D {
            mesh,
            material_override,
            ..Default::default()
        };
        assert_near(middle(&mut renderer, &mut tree), color, "vertex colors");
    }
}

fn whatever_is_2d_covers_3d() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    // The same picture, once with a box and once with a rectangle.
    let half_red = RED.with_alpha(0.5);
    let grey = Color::hex(0x808080);
    let mut pictures = Vec::new();
    for is_3d in [true, false] {
        let mut tree = scene();
        tree.clear_color = Color::hex(0x203040);
        let node = if is_3d {
            cube(&mut tree, unshaded(grey))
        } else {
            Node::rect("Box", vec2(50.0, 50.0), grey).with_position(vec2(25.0, 25.0))
        };
        add(&mut tree, node);
        for (name, x, color) in [("Solid", 20.0, GREEN), ("Half", 50.0, half_red)] {
            let rect = Node::rect(name, vec2(20.0, 100.0), color);
            add(&mut tree, rect.with_position(vec2(x, 0.0)));
        }
        pictures.push(draw(&mut renderer, &mut tree));
    }
    assert_eq!(pixel(&pictures[0], 30, 50), [0, 255, 0]);
    // Half of 1 and half of 0.2159, in linear numbers.
    assert_near(pixel(&pictures[0], 60, 50), [205, 92, 92], "half red");
    for (a, b) in pictures[0].rgba.iter().zip(&pictures[1].rgba) {
        assert!(a.abs_diff(*b) <= 1);
    }
}

/// 64 x 48, drawn in that size and then scaled up.
fn low_resolution() -> ContentScale {
    ContentScale {
        mode: rge_core::StretchMode::Viewport,
        ..ContentScale::canvas_items(64.0, 48.0)
    }
}

const ASPECTS: [StretchAspect; 5] = [
    StretchAspect::Ignore,
    StretchAspect::Keep,
    StretchAspect::KeepWidth,
    StretchAspect::KeepHeight,
    StretchAspect::Expand,
];

const SKY: [u8; 3] = [0x33, 0x66, 0x99];
const BALL: Vec3 = vec3(0.7, 0.5, 0.0);

/// A white ball up and to the right, seen in perspective from a bit aside.
fn sky_and_ball((width, height): (u32, u32), aspect: StretchAspect, is_low: bool) -> SceneTree {
    let scale = if is_low {
        low_resolution()
    } else {
        ContentScale::canvas_items(64.0, 48.0)
    };
    let mut tree = scene();
    tree.clear_color = Color::hex(0x336699);
    tree.set_content_scale(scale.with_aspect(aspect));
    tree.set_window_size(vec2(width as f32, height as f32), 1.0);
    let camera = tree.get_node("Camera").expect("it is there");
    *tree.camera_3d_mut(camera).unwrap() = Camera3D::default();
    let from = Transform3D::from_position(vec3(0.5, 0.3, 5.0));
    tree.set_transform_3d(camera, from);
    let ball = tree.meshes.add(SphereMesh::default());
    let white = tree.materials_3d.add(unshaded(Color::WHITE));
    let node = Node::mesh_instance_3d("Ball", ball).with_material_override(white);
    add(&mut tree, node.with_position_3d(BALL));
    tree
}

fn bars_stay_black_and_everything_is_where_the_camera_says() {
    let Some((_guard, mut renderer)) = renderer(200, 100) else {
        return;
    };
    for (width, height) in [(200, 100), (100, 200), (171, 93)] {
        renderer.resize(width, height);
        for is_low in [false, true] {
            for aspect in ASPECTS {
                let mut tree = sky_and_ball((width, height), aspect, is_low);
                let image = draw(&mut renderer, &mut tree);
                let what = format!("{width} x {height}, {aspect:?}, low: {is_low}");
                let stretch = tree.draw_list().stretch;
                let start = stretch.screen_offset;
                let end = start + stretch.screen_size;
                let (mut min, mut max) = (Vec2::INFINITY, Vec2::NEG_INFINITY);
                for y in 0..height {
                    for x in 0..width {
                        let at = vec2(x as f32, y as f32) + 0.5;
                        let in_game = at.cmpge(start).all() && at.cmplt(end).all();
                        match pixel(&image, x, y) {
                            [0, 0, 0] => assert!(!in_game, "{what}: a hole at {at}"),
                            [255, 255, 255] => {
                                assert!(in_game, "{what}: the ball at {at}");
                                (min, max) = (min.min(at - 0.5), max.max(at + 0.5));
                            }
                            color => {
                                assert!(in_game, "{what}: the sky at {at}");
                                assert_near(color, SKY, &what);
                            }
                        }
                    }
                }
                let view = tree.current_camera_3d_view().expect("a camera");
                let expected = stretch.viewport_to_window(view.unproject_position(BALL));
                // The size of one pixel of the game.
                let step = match stretch.render_size {
                    Some(size) => stretch.screen_size / size.as_vec2(),
                    None => Vec2::ONE,
                };
                let off = ((min + max) / 2.0 - expected).abs();
                assert!(off.cmple(step).all(), "{what}: off by {off}");
                // Round, except where the window stretches big pixels.
                let size = (max - min) / step;
                assert!((size.x - size.y).abs() <= 1.5, "{what}: {size}");
            }
        }
    }
}

/// Neither the bars nor the edge beside them get anything from the samples.
fn smooth_edges_end_at_the_bars() {
    let Some((_guard, mut renderer)) = renderer(200, 100) else {
        return;
    };
    let sky = SKY.map(linear);
    for (width, height) in [(200, 100), (100, 200), (171, 93)] {
        renderer.resize(width, height);
        for (is_low, aspect) in [false, true]
            .into_iter()
            .flat_map(|l| ASPECTS.map(|a| (l, a)))
        {
            let mut tree = sky_and_ball((width, height), aspect, is_low);
            tree.msaa_3d = Msaa::X4;
            let image = draw(&mut renderer, &mut tree);
            let what = format!("{width} x {height}, {aspect:?}, low: {is_low}");
            let stretch = tree.draw_list().stretch;
            let start = stretch.screen_offset;
            let end = start + stretch.screen_size;
            let mut mixed = 0;
            for y in 0..height {
                for x in 0..width {
                    let at = vec2(x as f32, y as f32) + 0.5;
                    let color = pixel(&image, x, y);
                    if !(at.cmpge(start).all() && at.cmplt(end).all()) {
                        assert_eq!(color, [0, 0, 0], "{what}: outside, at {at}");
                        continue;
                    }
                    // So much of the pixel shows the ball, by its red light.
                    let part = (linear(color[0]) - sky[0]) / (1.0 - sky[0]);
                    let part = part.clamp(0.0, 1.0);
                    let expected =
                        sky.map(|sky| (srgb(sky + part * (1.0 - sky)) * 255.0).round() as u8);
                    let near = color.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2);
                    assert!(near, "{what}: {color:?} at {at}, not {expected:?}");
                    mixed += u32::from(part > 0.1 && part < 0.9);
                }
            }
            assert!(
                mixed > 5,
                "{what}: only {mixed} pixels at the edge are mixed"
            );
        }
    }
}

/// The edge of the game area is then inside of a pixel. That one is drawn or
/// not, but never a part of it.
fn a_target_may_have_another_size_than_the_window() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let green = Color::hex(0x40ff80);
    let mut cut = 0;
    for ((width, height), window) in [
        ((123, 8), vec2(141.0, 6.0)),
        ((90, 120), vec2(101.0, 77.0)),
        ((101, 40), vec2(202.0, 90.0)),
        ((57, 99), vec2(40.0, 121.0)),
    ] {
        renderer.resize(width, height);
        for (msaa, aspect) in [Msaa::Disabled, Msaa::X4]
            .into_iter()
            .flat_map(|m| ASPECTS.map(|a| (m, a)))
        {
            for covered in [false, true] {
                let mut tree = scene();
                tree.msaa_3d = msaa;
                tree.set_content_scale(ContentScale::canvas_items(64.0, 48.0).with_aspect(aspect));
                tree.set_window_size(window, 1.0);
                if covered {
                    let node = cube(&mut tree, unshaded(green));
                    add(&mut tree, node.with_scale_3d(vec3(100.0, 100.0, 1.0)));
                } else {
                    tree.clear_color = green;
                }
                let image = draw(&mut renderer, &mut tree);
                let stretch = tree.draw_list().stretch;
                let to = vec2(width as f32, height as f32) / stretch.window;
                let start = stretch.screen_offset * to;
                let end = start + stretch.screen_size * to;
                cut += u32::from(start != start.round() || end != end.round());
                let (start, end) = (start.round(), end.round());
                for y in 0..height {
                    for x in 0..width {
                        let at = vec2(x as f32, y as f32) + 0.5;
                        let is_inside = at.cmpgt(start).all() && at.cmplt(end).all();
                        let expected = if is_inside {
                            [0x40, 0xff, 0x80]
                        } else {
                            [0; 3]
                        };
                        let what = format!("{width} x {height}, {aspect:?}, {msaa:?}, at {at}");
                        assert_near(pixel(&image, x, y), expected, &what);
                    }
                }
            }
        }
    }
    assert!(cut > 20, "only {cut} areas end inside of a pixel");
}

/// A pixel is drawn even if a triangle covers only its corner. Colors, normals
/// and places in textures must be those of the triangle there.
fn nothing_comes_from_beyond_a_triangle() {
    let Some((_guard, mut renderer)) = renderer(200, 200) else {
        return;
    };
    let brightest = |image: &Image, channel: usize| {
        let pixels = image.rgba.as_chunks::<4>().0.iter();
        pixels.map(|p| p[channel]).max().unwrap_or(0)
    };
    let turn = Quat::from_euler(EulerRot::YXZ, 0.6, 0.1, 0.0);
    // Small triangles, of which some are seen from the side.
    let grid = |tree: &mut SceneTree, material, colors: &[Color], normals: &[Vec3]| {
        let count = 60;
        let corner = |x: usize, y: usize| {
            let (u, v) = (x as f32 / count as f32 - 0.5, y as f32 / count as f32 - 0.5);
            vec3(u, 0.15 * (u * 9.0).sin() * (v * 7.0).cos(), v)
        };
        let mut surface = MeshSurface {
            material: tree.materials_3d.add(StandardMaterial3D {
                cull_mode: CullMode3D::Disabled,
                ..material
            }),
            ..Default::default()
        };
        for i in 0..count * count {
            for (x, y) in [(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)] {
                let (x, y) = (i % count + x, i / count + y);
                let which = x * 7 + y * 5 + x * y;
                surface.vertices.push(corner(x, y));
                let of = |all: &[Color]| all.get(which % all.len().max(1)).copied();
                surface.colors.extend(of(colors));
                let normal = normals.get(which % normals.len().max(1));
                surface.normals.extend(normal);
            }
        }
        let mesh = tree.meshes.add(ArrayMesh {
            surfaces: vec![surface],
        });
        let node = Node::mesh_instance_3d("Grid", mesh);
        node.with_transform_3d(Transform3D {
            scale: Vec3::splat(2.0),
            ..turned(turn)
        })
    };
    for msaa in [Msaa::Disabled, Msaa::X4] {
        let mut tree = scene();
        tree.msaa_3d = msaa;
        tree.set_window_size(vec2(200.0, 200.0), 1.0);
        let material = StandardMaterial3D {
            vertex_color_use_as_albedo: true,
            ..unshaded(Color::WHITE)
        };
        let colors = [Color::hex(0x808080), Color::BLACK, Color::hex(0x804000)];
        let node = grid(&mut tree, material, &colors, &[]);
        add(&mut tree, node);
        let image = draw(&mut renderer, &mut tree);
        let most = brightest(&image, 0);
        assert!((100..=129).contains(&most), "{msaa:?}: a color of {most}");

        // All look away from the sun by 60 degrees or more.
        let mut tree = scene();
        tree.msaa_3d = msaa;
        tree.set_window_size(vec2(200.0, 200.0), 1.0);
        let normals = [60.0_f32, 85.0, 70.0].map(|angle| {
            let (sin, cos) = angle.to_radians().sin_cos();
            turn.inverse() * vec3(sin, 0.0, cos)
        });
        let node = grid(&mut tree, StandardMaterial3D::default(), &[], &normals);
        add(&mut tree, node);
        add(&mut tree, sun(1.0));
        let most = brightest(&draw(&mut renderer, &mut tree), 0);
        assert!((170..=189).contains(&most), "{msaa:?}: a light of {most}");

        // Red to the left, blue to the right. Repeated, blue is left of the red.
        let mut tree = scene();
        tree.msaa_3d = msaa;
        tree.set_window_size(vec2(200.0, 200.0), 1.0);
        let row = [[255, 0, 0, 255], [0, 0, 255, 255]];
        let texture = tree.textures.create_rgba(2, 1, row.concat(), false);
        let material = StandardMaterial3D {
            albedo_texture: texture,
            texture_filter: TextureFilter3D::Nearest,
            ..unshaded(Color::WHITE)
        };
        let node = square(&mut tree, material).with_rotation_degrees_3d(vec3(0.0, 0.0, 6.0));
        add(&mut tree, node.with_scale_3d(vec3(1.5, 1.5, 1.0)));
        let image = draw(&mut renderer, &mut tree);
        let colors = |from: u32, to: u32, channel: usize| {
            let all = (0..200 * 200).filter(|i| (from..to).contains(&(i % 200)));
            let all = all.map(|i| pixel(&image, i % 200, i / 200)[channel]);
            all.max().unwrap_or(0)
        };
        assert_eq!((colors(0, 85, 0), colors(0, 85, 2)), (255, 0), "{msaa:?}");
        assert_eq!((colors(115, 200, 0), colors(115, 200, 2)), (0, 255));
    }
}

/// The same floor, cut from one corner to the other, and the other way.
fn the_triangles_of_a_floor_do_not_show() {
    let Some((_guard, mut renderer)) = renderer(200, 100) else {
        return;
    };
    for filter in [TextureFilter3D::Linear, TextureFilter3D::LinearWithMipmaps] {
        let mut draw_with = |corners: [usize; 6]| {
            let mut tree = SceneTree::new();
            tree.set_window_size(vec2(200.0, 100.0), 1.0);
            let eye = Node::camera_3d("Camera", Camera3D::default());
            add(&mut tree, eye.with_position_3d(vec3(0.0, 1.0, 3.0)));
            let size = 32;
            let texture = (0..size * size).flat_map(|i| match (i / 4 + i / size / 4) % 2 {
                0 => [230, 200, 150, 255],
                _ => [90, 60, 40, 255],
            });
            let texture = texture.collect();
            let texture = tree.textures.create_rgba(size, size, texture, false);
            let material = tree.materials_3d.add(StandardMaterial3D {
                albedo_texture: texture,
                texture_filter: filter,
                uv1_scale: Vec3::splat(16.0),
                ..unshaded(Color::WHITE)
            });
            // Clockwise, seen from above.
            let uvs = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
            let uvs = corners.map(|i| vec2(uvs[i].0, uvs[i].1));
            let vertices = uvs.map(|uv| vec3(uv.x - 0.5, 0.0, uv.y - 0.5) * 40.0);
            let mesh = tree.meshes.add(ArrayMesh {
                surfaces: vec![MeshSurface {
                    vertices: vertices.to_vec(),
                    uvs: uvs.to_vec(),
                    material,
                    ..Default::default()
                }],
            });
            let floor = Node::mesh_instance_3d("Floor", mesh);
            add(
                &mut tree,
                floor.with_rotation_degrees_3d(vec3(0.0, 20.0, 0.0)),
            );
            draw(&mut renderer, &mut tree)
        };
        let one = draw_with([0, 1, 2, 0, 2, 3]);
        let other = draw_with([0, 1, 3, 1, 2, 3]);
        assert_ne!(pixel(&one, 100, 90), pixel(&one, 100, 10), "a floor");
        for (i, (a, b)) in one.rgba.iter().zip(&other.rgba).enumerate() {
            let at = (i / 4 % 200, i / 800);
            assert!(a.abs_diff(*b) <= 2, "{filter:?}: {a} and {b} at {at:?}");
        }
    }
}

fn edges_are_smooth() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let square = |msaa| {
        let mut tree = scene();
        tree.msaa_3d = msaa;
        let node = cube(&mut tree, unshaded(Color::WHITE));
        let node = node.with_rotation_degrees_3d(vec3(0.0, 0.0, 41.0));
        add(&mut tree, node);
        tree
    };
    let between = |image: &Image| {
        let pixels = image.rgba.as_chunks::<4>().0.iter();
        pixels.filter(|p| (30..=225).contains(&p[0])).count()
    };
    assert_eq!(SceneTree::new().msaa_3d, Msaa::X4, "it is the default");
    let mut tree = square(Msaa::X4);
    for msaa in [Msaa::X4, Msaa::Disabled, Msaa::Disabled, Msaa::X4] {
        tree.msaa_3d = msaa;
        let mixed = between(&draw(&mut renderer, &mut tree));
        assert_eq!(mixed > 20, msaa == Msaa::X4, "{msaa:?}: {mixed}");
        assert!(mixed > 20 || mixed == 0, "{msaa:?}: {mixed}");
    }
    // Each tree has its own: without in the picture, with in the window.
    let mut other = square(Msaa::Disabled);
    let mut last = None;
    for (inner, outer) in [
        (Msaa::Disabled, Msaa::X4),
        (Msaa::X4, Msaa::Disabled),
        (Msaa::Disabled, Msaa::Disabled),
    ] {
        let mut tree = square(outer);
        let picture = tree.textures.create_rgba(1, 1, vec![0; 4], true);
        let view = CanvasView {
            size: vec2(100.0, 100.0),
            scale: 1.0,
            center: vec2(50.0, 50.0),
            zoom: 1.0,
        };
        other.msaa_3d = inner;
        other.refresh();
        tree.draw_scene(picture, &mut other, view);
        let window = between(&draw(&mut renderer, &mut tree));
        assert_eq!(window > 20, outer == Msaa::X4, "{window}");
        // The picture covers the window.
        let sprite = Node::sprite("View", picture, vec2(100.0, 100.0));
        add(&mut tree, sprite.with_position(vec2(50.0, 50.0)));
        let shown = between(&draw(&mut renderer, &mut tree));
        assert_eq!(shown > 20, inner == Msaa::X4, "{shown}");
        assert_ne!(last.replace((window, shown)), Some((window, shown)));
    }
}

/// Lit things, text-like quads, a hole in the middle, and an own layer.
fn flat_scene(tree: &mut SceneTree) {
    tree.clear_color = Color::hex(0x8fbcbb);
    for node in [
        Node::canvas_modulate("Dusk", Color::rgb(0.55, 0.5, 0.65)),
        Node::rect("Ground", vec2(400.0, 20.0), Color::hex(0xa3be8c))
            .with_position(vec2(-80.0, 30.0)),
        Node::circle("Ball", 11.3, Color::rgba(1.0, 0.5, 0.2, 0.6)).with_position(vec2(40.0, 20.0)),
        Node::point_light("Lamp", 30.0, Color::hex(0xffd080)).with_position(vec2(20.0, 24.0)),
        Node::canvas_layer("Hud", 1).with_children([Node::rect(
            "Bar",
            vec2(30.0, 7.0),
            Color::WHITE.with_alpha(0.5),
        )
        .with_position(vec2(3.0, 4.0))]),
    ] {
        add(tree, node);
    }
}

fn a_camera_alone_changes_nothing_in_2d() {
    let Some((_guard, mut renderer)) = renderer(200, 100) else {
        return;
    };
    let mut modes = vec![ContentScale::default()];
    for aspect in ASPECTS {
        modes.push(ContentScale::canvas_items(64.0, 48.0).with_aspect(aspect));
        modes.push(low_resolution().with_aspect(aspect));
    }
    for (width, height) in [(200, 100), (100, 200), (171, 93)] {
        renderer.resize(width, height);
        for (i, mode) in modes.iter().enumerate() {
            // Drivers round some of these in another way when they draw them.
            let grey = [0.1, 0.3, 0.72, 0.57, 0.9][(i + width as usize) % 5];
            let mut draw_with = |has_camera: bool| {
                let mut tree = SceneTree::new();
                flat_scene(&mut tree);
                if i % 2 == 0 {
                    tree.clear_color = Color::rgb(grey, 0.35, 0.1);
                }
                if has_camera {
                    add(&mut tree, camera());
                }
                tree.set_content_scale(*mode);
                tree.set_window_size(vec2(width as f32, height as f32), 1.0);
                draw(&mut renderer, &mut tree).rgba
            };
            let (without, with) = (draw_with(false), draw_with(true));
            assert!(without == with, "{width} x {height}, {mode:?}");
        }
    }
}

fn a_new_texture_shows_at_once() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let of = |color: [u8; 4], n: usize| color.repeat(n);
    let texture = tree
        .textures
        .create_rgba(1, 1, of([255, 0, 0, 255], 1), true);
    let picture = StandardMaterial3D {
        albedo_texture: texture,
        ..unshaded(Color::WHITE)
    };
    let node = square(&mut tree, picture);
    add(&mut tree, node);
    assert_eq!(middle(&mut renderer, &mut tree), [255, 0, 0]);
    let green = of([0, 255, 0, 255], 16);
    tree.textures.update_rgba(texture, 4, 4, green, true);
    assert_eq!(middle(&mut renderer, &mut tree), [0, 255, 0]);

    // Another scene as the picture, smaller and larger.
    let mut other = SceneTree::new();
    other.clear_color = BLUE;
    add(&mut other, Node::rect("Rect", vec2(20.0, 20.0), RED));
    for size in [32.0, 80.0, 24.0] {
        let view = CanvasView {
            size: Vec2::splat(size),
            scale: 1.0,
            center: Vec2::splat(size / 2.0),
            zoom: 1.0,
        };
        other.refresh();
        tree.draw_scene(texture, &mut other, view);
        let image = draw(&mut renderer, &mut tree);
        // 20 pixels of it are red, and a square of 50 pixels shows it.
        let edge = 25.0 + 20.0 / size * 50.0;
        let (inside, outside) = (edge as u32 - 3, edge as u32 + 3);
        assert_eq!(pixel(&image, inside, inside), [255, 0, 0], "{size}");
        assert_eq!(pixel(&image, outside, outside), [0, 0, 255], "{size}");
    }
    // Pixels of its own again.
    let white = of([255; 4], 1);
    tree.textures.update_rgba(texture, 1, 1, white, true);
    assert_eq!(middle(&mut renderer, &mut tree), [255; 3]);
}

/// A square of 50 pixels, or of half of that, shows a texture of 100: the first
/// smaller copy, or the second. All pixels of one have the same color.
fn smaller_copies_have_the_mean_color() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let red = [255, 0, 0, 255];
    let nothing = [0, 0, 0, 0];
    let hidden = [200, 100, 50, 0];
    // Each has its two texels in the rows of the texture, in turns.
    for (what, is_linear, texels, opaque, transparent) in [
        // Half the light is 188 of 255.
        (
            "two colors",
            false,
            [red, [0, 0, 255, 255]],
            [188, 0, 188],
            [188, 0, 188],
        ),
        ("a cut-out", false, [red, nothing], [255, 0, 0], [188, 0, 0]),
        (
            "a cut-out beside a hidden color",
            false,
            [red, [0, 255, 0, 0]],
            [255, 0, 0],
            [188, 0, 0],
        ),
        (
            "only hidden ones",
            false,
            [hidden; 2],
            [200, 100, 50],
            [0; 3],
        ),
        // 150 of 255 as a plain number.
        (
            "numbers",
            true,
            [[100, 0, 0, 255], [200, 0, 0, 255]],
            [202, 0, 0],
            [202, 0, 0],
        ),
    ] {
        let mut tree = scene();
        let rows = texels.map(|t| t.repeat(100)).concat().repeat(50);
        let texture = match is_linear {
            true => tree.textures.create_linear(100, 100, rows, true),
            false => tree.textures.create_rgba(100, 100, rows, true),
        };
        let node = square(&mut tree, unshaded(Color::WHITE));
        let id = add(&mut tree, node);
        for filter in [
            TextureFilter3D::LinearWithMipmaps,
            TextureFilter3D::NearestWithMipmaps,
        ] {
            for (transparency, expected) in [
                (Transparency::Disabled, opaque),
                (Transparency::Alpha, transparent),
            ] {
                let material = StandardMaterial3D {
                    albedo_texture: texture,
                    texture_filter: filter,
                    transparency,
                    ..unshaded(Color::WHITE)
                };
                let material = tree.materials_3d.add(material);
                let override_ = &mut tree.mesh_instance_3d_mut(id).unwrap().material_override;
                *override_ = material;
                for size in [1.0, 0.5] {
                    tree.transform_3d_mut(id).unwrap().scale = Vec3::splat(size);
                    let image = draw(&mut renderer, &mut tree);
                    for (x, y) in [(50, 50), (41, 44), (60, 57)] {
                        let what = format!("{what}, {filter:?}, {transparency:?}, {size}");
                        assert_near(pixel(&image, x, y), expected, &what);
                    }
                }
            }
        }
    }
}

/// Four materials show one texture, whose rows are red twice, then blue twice.
/// Without mipmaps a quarter of it only meets rows that are red.
fn only_filters_with_mipmaps_use_them() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let rows = [RED, RED, BLUE, BLUE].map(|c| [c.r, c.g, c.b, c.a].map(|v| (v * 255.0) as u8));
    let rows = rows.map(|c| c.repeat(100)).concat().repeat(25);
    let texture = tree.textures.create_rgba(100, 100, rows, true);
    for (filter, at, expected) in [
        (TextureFilter3D::LinearWithMipmaps, -0.75, [188, 0, 188]),
        (TextureFilter3D::Linear, -0.25, [255, 0, 0]),
        (TextureFilter3D::NearestWithMipmaps, 0.25, [188, 0, 188]),
        (TextureFilter3D::Nearest, 0.75, [255, 0, 0]),
    ] {
        let material = StandardMaterial3D {
            albedo_texture: texture,
            texture_filter: filter,
            uv1_offset: vec3(0.0, 0.01, 0.0),
            ..unshaded(Color::WHITE)
        };
        let node = square(&mut tree, material);
        let node = node.with_position_3d(vec3(at, 0.0, 0.0));
        let id = add(&mut tree, node);
        tree.transform_3d_mut(id).unwrap().scale = Vec3::splat(0.5);
        // The later ones find a texture that has mipmaps already.
        let image = draw(&mut renderer, &mut tree);
        let x = (50.0 + at * 50.0) as u32;
        for y in 40..60 {
            assert_near(pixel(&image, x, y), expected, &format!("{filter:?}, {y}"));
        }
    }
}

/// Also where there is no pixel left to halve.
fn one_color_stays_in_all_copies() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for (width, height) in [(1, 1), (2, 1), (1, 300), (3, 5), (200, 7), (129, 255)] {
        let mut tree = scene();
        let pixels = [90, 180, 40, 255].repeat((width * height) as usize);
        let picture = StandardMaterial3D {
            albedo_texture: tree.textures.create_rgba(width, height, pixels, false),
            ..unshaded(Color::WHITE)
        };
        let node = square(&mut tree, picture);
        let id = add(&mut tree, node);
        for scale in [1.0, 0.3, 0.1] {
            tree.transform_3d_mut(id).unwrap().scale = Vec3::splat(scale);
            let color = middle(&mut renderer, &mut tree);
            assert_near(
                color,
                [90, 180, 40],
                &format!("{width} x {height}, {scale}"),
            );
        }
    }
}

/// A floor of black and white tiles, as far as one can see.
fn floor(filter: TextureFilter3D) -> SceneTree {
    let mut tree = SceneTree::new();
    tree.clear_color = BLUE;
    tree.set_window_size(vec2(200.0, 100.0), 1.0);
    let tiles = tree.textures.checkerboard(64, 32, [255; 4], [0, 0, 0, 255]);
    let mesh = tree.meshes.add(PlaneMesh {
        size: Vec2::splat(1000.0),
        ..Default::default()
    });
    let material = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: tiles,
        texture_filter: filter,
        uv1_scale: Vec3::splat(500.0),
        ..unshaded(Color::WHITE)
    });
    add(
        &mut tree,
        Node::mesh_instance_3d("Floor", mesh).with_material_override(material),
    );
    let camera = Node::camera_3d("Camera", Camera3D::default());
    add(&mut tree, camera.with_position_3d(vec3(0.0, 2.0, 0.0)));
    tree
}

fn a_floor_is_calm_in_the_distance() {
    let Some((_guard, mut renderer)) = renderer(200, 100) else {
        return;
    };
    let mut spread = |filter, y: u32| {
        let image = draw(&mut renderer, &mut floor(filter));
        assert_eq!(pixel(&image, 100, 40), [0, 0, 255], "the sky");
        let row = (0..200).map(|x| pixel(&image, x, y)[0]);
        let (min, max) = (row.clone().min().unwrap(), row.max().unwrap());
        (min, max)
    };
    for filter in [
        TextureFilter3D::LinearWithMipmaps,
        TextureFilter3D::NearestWithMipmaps,
    ] {
        // Grey: half the light of white.
        let (min, max) = spread(filter, 53);
        assert!(max - min < 16, "{filter:?}: {min} to {max}");
        assert!(min > 180 && max < 196, "{filter:?}: {min} to {max}");
        // Near the camera there are tiles.
        assert_eq!(spread(filter, 98), (0, 255), "{filter:?}");
    }
    for filter in [TextureFilter3D::Linear, TextureFilter3D::Nearest] {
        let (min, max) = spread(filter, 53);
        assert!(max - min > 150, "{filter:?}: {min} to {max}");
    }
}

/// The same texture, also much smaller than it is, before 3D wants copies of it,
/// while it shows them and afterwards.
fn mipmaps_change_nothing_in_2d() {
    let Some((_guard, mut renderer)) = renderer(200, 100) else {
        return;
    };
    for pixelated in [true, false] {
        let mut tree = SceneTree::new();
        tree.set_window_size(vec2(200.0, 100.0), 1.0);
        let pixels = (0..61 * 47_u32).flat_map(|i| {
            let i = i.wrapping_mul(2654435761);
            [i as u8, (i >> 8) as u8, (i >> 16) as u8, (i >> 24) as u8]
        });
        let texture = tree
            .textures
            .create_rgba(61, 47, pixels.collect(), pixelated);
        for (i, size) in [vec2(61.0, 47.0), vec2(20.0, 9.0), vec2(80.0, 90.0)]
            .into_iter()
            .enumerate()
        {
            let at = vec2(35.0 + 60.0 * i as f32, 50.0);
            let node = Node::sprite("Sprite", texture, size).with_position(at);
            add(&mut tree, node);
        }
        let before = draw(&mut renderer, &mut tree);
        // On a square that the sprites do not cover, but behind them all.
        add(&mut tree, camera());
        let picture = StandardMaterial3D {
            albedo_texture: texture,
            ..unshaded(Color::WHITE)
        };
        let node = square(&mut tree, picture).with_scale_3d(Vec3::splat(0.1));
        let node = add(&mut tree, node.with_position_3d(vec3(-1.95, 0.9, 0.0)));
        let during = draw(&mut renderer, &mut tree);
        assert_eq!(renderer.meshes_drawn(), 1);
        let changed = before
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(during.rgba.as_chunks::<4>().0);
        let changed = changed.enumerate().filter(|(_, (a, b))| a != b);
        let changed: Vec<usize> = changed.map(|(i, _)| i).collect();
        assert!(!changed.is_empty(), "the square is there");
        for i in changed {
            assert!(i % 200 < 5 && i / 200 < 9, "{pixelated}: {i}");
        }
        tree.node_mut(node).unwrap().visible = false;
        assert!(draw(&mut renderer, &mut tree).rgba == before.rgba);
        // Other pixels, for both.
        tree.node_mut(node).unwrap().visible = true;
        let red = [255, 0, 0, 255].repeat(61 * 47);
        tree.textures.update_rgba(texture, 61, 47, red, pixelated);
        let image = draw(&mut renderer, &mut tree);
        assert_eq!(pixel(&image, 2, 5), [255, 0, 0], "in 3D");
        assert_eq!(pixel(&image, 35, 50), [255, 0, 0], "in 2D");
    }
}

/// 10 x 10 red boxes, with one mesh and one material.
fn boxes() -> SceneTree {
    let mut tree = scene();
    let material = tree.materials_3d.add(unshaded(RED));
    let mesh = tree.meshes.add(BoxMesh {
        size: Vec3::splat(0.1),
        material,
        ..Default::default()
    });
    for i in 0..100 {
        let at = vec3((i % 10) as f32, (i / 10) as f32, 0.0) * 0.2 - vec3(0.9, 0.9, 0.0);
        let node = Node::mesh_instance_3d(format!("Box{i}"), mesh);
        add(&mut tree, node.with_position_3d(at));
    }
    tree
}

/// Three materials, two meshes and mirrored ones, all mixed up, and others that
/// are outside of the picture.
fn each_one_of_a_batch_has_its_own_place_and_color() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let materials = [RED, GREEN, BLUE].map(|c| tree.materials_3d.add(unshaded(c)));
    let meshes = [vec3(0.16, 0.08, 0.1), vec3(0.08, 0.16, 0.1)].map(|size| {
        tree.meshes.add(BoxMesh {
            size,
            ..Default::default()
        })
    });
    let look = |i: usize| (i * 7 % 3, i * 5 % 11 % 2, i.is_multiple_of(4));
    // 20 x 10, of which the 10 columns in the middle are seen.
    for i in 0..200 {
        let (x, y) = (i % 20, i / 20);
        let (material, mesh, is_mirrored) = look(i);
        let node = Node::mesh_instance_3d(format!("Box{i}"), meshes[mesh])
            .with_material_override(materials[material])
            .with_position_3d(vec3(x as f32 * 0.2 - 1.9, 0.9 - y as f32 * 0.2, 0.0))
            .with_scale_3d(vec3(if is_mirrored { -1.0 } else { 1.0 }, 1.0, 1.0));
        add(&mut tree, node);
    }
    let image = draw(&mut renderer, &mut tree);
    assert_eq!((renderer.draw_calls(), renderer.meshes_drawn()), (12, 100));
    for i in (0..200).filter(|i| (5..15).contains(&(i % 20))) {
        let (x, y) = ((i % 20 - 5) as u32 * 10 + 5, (i / 20) as u32 * 10 + 5);
        let (material, mesh, _) = look(i);
        let mut color = [0; 3];
        color[material] = 255;
        assert_eq!(pixel(&image, x, y), color, "box {i}");
        // Wide and low, or narrow and high.
        let (beside, above) = match mesh {
            0 => (color, [0; 3]),
            _ => ([0; 3], color),
        };
        assert_eq!(pixel(&image, x + 3, y), beside, "beside box {i}");
        assert_eq!(pixel(&image, x, y - 3), above, "above box {i}");
    }
}

fn a_thousand_boxes_are_one_draw_call() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let material = tree.materials_3d.add(unshaded(RED));
    let mesh = tree.meshes.add(BoxMesh {
        size: Vec3::splat(0.04),
        material,
        ..Default::default()
    });
    for i in 0..1000 {
        let at = vec3((i % 40) as f32, (i / 40) as f32, 0.0) * 0.05 - vec3(0.97, 0.6, 0.0);
        let node = Node::mesh_instance_3d(format!("Box{i}"), mesh);
        add(&mut tree, node.with_position_3d(at));
    }
    draw(&mut renderer, &mut tree);
    assert_eq!((renderer.draw_calls(), renderer.meshes_drawn()), (1, 1000));
}

/// Two large blue balls, whose mesh and material have the same ids.
fn balls() -> SceneTree {
    let mut tree = scene();
    let material = tree.materials_3d.add(unshaded(BLUE));
    let mesh = tree.meshes.add(SphereMesh {
        material,
        ..Default::default()
    });
    for x in [-0.5, 0.5] {
        let node = Node::mesh_instance_3d("Ball", mesh);
        add(&mut tree, node.with_position_3d(vec3(x, 0.0, 0.0)));
    }
    tree
}

fn count(image: &Image, color: [u8; 3]) -> usize {
    let pixels = image.rgba.as_chunks::<4>().0.iter();
    pixels.filter(|p| p[..3] == color).count()
}

fn two_trees_with_the_same_ids() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    // 100 boxes of 5 x 5 pixels, and circles with a radius of 25.
    let circles = 2.0 * std::f64::consts::PI * 625.0;
    let is_balls = |image: &Image| {
        let blue = count(image, [0, 0, 255]) as f64;
        count(image, [255, 0, 0]) == 0 && (blue - circles).abs() < 0.03 * circles
    };
    let is_boxes =
        |image: &Image| count(image, [255, 0, 0]) == 2500 && count(image, [0, 0, 255]) == 0;
    let (mut a, mut b) = (boxes(), balls());
    // One after the other in the window.
    for round in 0..2 {
        assert!(is_boxes(&draw(&mut renderer, &mut a)), "{round}");
        assert_eq!((renderer.draw_calls(), renderer.meshes_drawn()), (1, 100));
        assert!(is_balls(&draw(&mut renderer, &mut b)), "{round}");
        assert_eq!((renderer.draw_calls(), renderer.meshes_drawn()), (1, 2));
    }
    // One as a picture in the other, on the left half.
    let picture = a.textures.create_rgba(1, 1, vec![0; 4], true);
    let view = CanvasView {
        size: vec2(100.0, 100.0),
        scale: 1.0,
        center: vec2(50.0, 50.0),
        zoom: 1.0,
    };
    b.refresh();
    let hud = Node::sprite("View", picture, vec2(100.0, 100.0));
    let hud = add(&mut a, hud.with_position(vec2(0.0, 50.0)));
    for round in 0..2 {
        if round == 0 {
            a.draw_scene(picture, &mut b, view);
        }
        let image = draw(&mut renderer, &mut a);
        // The right half of its picture, and the right half of the boxes.
        let blue = count(&image, [0, 0, 255]) as f64;
        assert!((blue - circles / 2.0).abs() < 0.03 * circles, "{blue}");
        assert_eq!(count(&image, [255, 0, 0]), 1250);
        let drawn = if round == 0 { 102 } else { 100 };
        assert_eq!(renderer.meshes_drawn(), drawn, "{round}");
    }
    a.node_mut(hud).unwrap().visible = false;
    assert!(is_boxes(&draw(&mut renderer, &mut a)));
}

/// What is kept from frame to frame never shows: after each change the picture
/// is that of a renderer that sees the scene for the first time.
fn a_kept_renderer_draws_like_a_new_one() {
    type Change = fn(&mut SceneTree, NodeId, [TextureId; 2]);
    fn material(tree: &mut SceneTree, id: NodeId) -> &mut StandardMaterial3D {
        let id = tree.mesh_instance_3d(id).unwrap().material_override;
        tree.materials_3d.get_mut(id).unwrap()
    }
    // Each on top of the ones before, and whether it can be seen.
    let changes: [(&str, bool, Change); 16] = [
        ("the first frame", true, |_, _, _| {}),
        ("nothing", false, |_, _, _| {}),
        ("the camera moves", true, |tree, _, _| {
            let camera = tree.get_node("Camera").unwrap();
            tree.transform_3d_mut(camera).unwrap().position.x += 0.3;
        }),
        ("the camera sees more", true, |tree, _, _| {
            let camera = tree.get_node("Camera").unwrap();
            tree.camera_3d_mut(camera).unwrap().size = 2.5;
        }),
        ("a box moves", true, |tree, id, _| {
            tree.transform_3d_mut(id).unwrap().position.y += 0.2;
        }),
        ("a box turns inside out", true, |tree, id, _| {
            tree.transform_3d_mut(id).unwrap().scale.x = -1.2;
        }),
        ("a color", true, |tree, id, _| {
            material(tree, id).albedo_color = Color::hex(0x40ff80);
        }),
        ("a texture", true, |tree, id, [picture, _]| {
            material(tree, id).albedo_texture = picture;
        }),
        (
            "other pixels in the texture",
            true,
            |tree, _, [picture, _]| {
                let pixels = [[255, 0, 255, 255], [20, 200, 90, 255]].concat();
                tree.textures.update_rgba(picture, 2, 1, pixels, true);
            },
        ),
        (
            "a texture that nothing shows",
            false,
            |tree, _, [_, other]| {
                tree.textures
                    .update_rgba(other, 1, 1, vec![9, 8, 7, 255], true);
            },
        ),
        ("another filter", true, |tree, id, _| {
            material(tree, id).texture_filter = TextureFilter3D::Linear;
        }),
        ("glass", true, |tree, id, _| {
            let material = material(tree, id);
            material.transparency = Transparency::Alpha;
            material.albedo_color.a = 0.4;
        }),
        ("another mesh", true, |tree, id, _| {
            let mesh = tree.mesh_instance_3d(id).unwrap().mesh;
            *tree.meshes.get_mut(mesh).unwrap() = SphereMesh::default().into();
        }),
        ("a hidden box", true, |tree, id, _| {
            tree.node_mut(id).unwrap().visible = false;
        }),
        ("a new box", true, |tree, id, _| {
            let mesh = tree.mesh_instance_3d(id).unwrap().mesh;
            let node = Node::mesh_instance_3d("New", mesh);
            add(tree, node.with_position_3d(vec3(-0.4, 0.4, 1.0)));
        }),
        ("the light", true, |tree, _, _| {
            let sun = tree.get_node("Sun").unwrap();
            tree.set_rotation_degrees_3d(sun, vec3(-50.0, 40.0, 0.0));
        }),
    ];
    let mut tree = scene();
    let pixels = [[255, 0, 0, 255], [0, 0, 255, 255]].concat();
    let pictures = [(); 2].map(|()| tree.textures.create_rgba(2, 1, pixels.clone(), true));
    let mesh = tree.meshes.add(BoxMesh {
        size: Vec3::splat(0.6),
        ..Default::default()
    });
    let ids = [(RED, -0.5), (GREEN, 0.1), (BLUE, 0.4)].map(|(albedo_color, x)| {
        let material = tree.materials_3d.add(StandardMaterial3D {
            albedo_color,
            texture_filter: TextureFilter3D::Nearest,
            ..Default::default()
        });
        let node = Node::mesh_instance_3d("Box", mesh).with_material_override(material);
        add(&mut tree, node.with_position_3d(vec3(x, x, x)))
    });
    add(&mut tree, sun(0.8));
    add(&mut tree, ambient(Color::WHITE, 0.2));
    let frames = changes.map(|(what, is_seen, change)| {
        change(&mut tree, ids[1], pictures);
        let (list, textures) = frame(&mut tree);
        (what, is_seen, list, textures)
    });

    let Some((_guard, mut kept)) = renderer(100, 100) else {
        return;
    };
    let mut images: Vec<Image> = Vec::new();
    for (what, is_seen, list, textures) in &frames {
        let image = kept.render_to_image(list, textures.clone());
        let image = image.expect("a frame");
        if let Some(last) = images.last() {
            assert_eq!(image.rgba != last.rgba, *is_seen, "{what}");
        }
        images.push(image);
    }
    // One renderer at a time.
    drop((kept, _guard));
    let mut textures = Vec::new();
    for ((what, _, list, new), image) in frames.into_iter().zip(images) {
        textures.extend(new);
        let Some((_guard, mut renderer)) = renderer(100, 100) else {
            return;
        };
        let expected = renderer.render_to_image(&list, textures.clone());
        assert!(expected.expect("a frame").rgba == image.rgba, "{what}");
    }
}

fn a_change_that_no_frame_showed_is_not_lost() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let node = cube(&mut tree, unshaded(RED));
    let id = add(&mut tree, node);
    let size_of = |image: &Image| count(image, [255, 0, 0]);
    assert_eq!(size_of(&draw(&mut renderer, &mut tree)), 2500);
    let mesh = tree.mesh_instance_3d(id).unwrap().mesh;
    *tree.meshes.get_mut(mesh).unwrap() = BoxMesh {
        size: vec3(0.5, 1.0, 1.0),
        material: match tree.meshes.get(mesh) {
            Some(rge_core::Mesh::Box(b)) => b.material,
            _ => unreachable!(),
        },
        ..Default::default()
    }
    .into();
    for _ in 0..2 {
        drop(frame(&mut tree));
    }
    assert_eq!(size_of(&draw(&mut renderer, &mut tree)), 1250);
    assert_eq!(size_of(&draw(&mut renderer, &mut tree)), 1250, "it stays");

    // The same for a material, and for nodes that go.
    let material = tree.materials_3d.add(unshaded(GREEN));
    tree.mesh_instance_3d_mut(id).unwrap().material_override = material;
    draw(&mut renderer, &mut tree);
    let shown = tree.materials_3d.get_mut(material).unwrap();
    shown.albedo_color = RED;
    drop(frame(&mut tree));
    assert_eq!(size_of(&draw(&mut renderer, &mut tree)), 1250);
    tree.meshes.remove(mesh);
    drop(frame(&mut tree));
    assert_eq!(size_of(&draw(&mut renderer, &mut tree)), 0);
    assert_eq!((renderer.draw_calls(), renderer.meshes_drawn()), (0, 0));
}

/// Another size of the window, and a frame without 3D in between.
fn windows_change_their_size() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let node = cube(&mut tree, unshaded(RED));
    add(&mut tree, node);
    for (width, height) in [(100, 100), (300, 200), (50, 50), (50, 200)] {
        renderer.resize(width, height);
        tree.set_window_size(vec2(width as f32, height as f32), 1.0);
        for is_off in [false, true, false] {
            tree.disable_3d = is_off;
            let expected = if is_off {
                0
            } else {
                (height / 2) * (height / 2)
            };
            let shown = expected.min(height / 2 * width) as usize;
            let image = draw(&mut renderer, &mut tree);
            assert_eq!(count(&image, [255, 0, 0]), shown, "{width} x {height}");
        }
    }
}

/// An instance counts once, with however many surfaces, and each surface has a
/// material of its own.
fn surfaces_have_their_own_materials() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let half = |tree: &mut SceneTree, x: f32, color: Color| {
        let corner = |x: f32, y: f32| vec3(x, y, 0.0);
        let (left, right) = (x, x + 0.5);
        MeshSurface {
            vertices: vec![
                corner(left, 0.5),
                corner(right, 0.5),
                corner(right, -0.5),
                corner(left, 0.5),
                corner(right, -0.5),
                corner(left, -0.5),
            ],
            material: tree.materials_3d.add(unshaded(color)),
            ..Default::default()
        }
    };
    let surfaces = vec![half(&mut tree, -0.5, RED), half(&mut tree, 0.0, BLUE)];
    let mesh = tree.meshes.add(ArrayMesh { surfaces });
    let id = add(&mut tree, Node::mesh_instance_3d("Mesh", mesh));
    let image = draw(&mut renderer, &mut tree);
    assert_eq!(count(&image, [255, 0, 0]), 1250);
    assert_eq!(count(&image, [0, 0, 255]), 1250);
    assert_eq!((renderer.draw_calls(), renderer.meshes_drawn()), (2, 1));
    let green = tree.materials_3d.add(unshaded(GREEN));
    tree.mesh_instance_3d_mut(id).unwrap().material_override = green;
    let image = draw(&mut renderer, &mut tree);
    assert_eq!(count(&image, [0, 255, 0]), 2500);
}

const FACES: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];

#[derive(Clone, Copy)]
enum Source {
    Sun,
    Spot,
    Omni(Vec3),
}

/// In camera space the floor is at z = 0, the box at z = 2/3. The ray
/// through its centre hits the floor at x = 0.4 from the sun, 0.6 from
/// (-1.2, 0, 2). Turn the whole scene to try each face of the lamp.
fn shadow_scene(
    source: Source,
    receiver: StandardMaterial3D,
    caster: StandardMaterial3D,
    plane: bool,
) -> SceneTree {
    let mut tree = SceneTree::new();
    tree.msaa_3d = Msaa::Disabled;
    tree.clear_color = Color::BLACK;
    tree.set_window_size(vec2(100.0, 100.0), 1.0);
    let from = vec3(-1.2, 0.0, 2.0);
    let turn = Quat::from_rotation_arc(Vec3::Z, from.normalize());
    let light = match source {
        Source::Sun => sun(1.0).with_rotation_3d(turn),
        Source::Spot => Node::spot_light_3d(
            "Spot",
            SpotLight3D {
                spot_range: 8.0,
                spot_attenuation: 0.0,
                ..Default::default()
            },
        )
        .with_position_3d(from)
        .with_rotation_3d(turn),
        Source::Omni(_) => Node::omni_light_3d(
            "Lamp",
            OmniLight3D {
                omni_range: 8.0,
                omni_attenuation: 0.0,
                ..Default::default()
            },
        )
        .with_position_3d(from),
    };
    let rotation = match source {
        Source::Omni(dir) => Quat::from_rotation_arc(Vec3::NEG_Z, dir),
        _ => Quat::IDENTITY,
    };
    let floor = square(&mut tree, receiver).with_scale_3d(Vec3::splat(2.0));
    let object = if plane {
        square(&mut tree, caster)
    } else {
        cube(&mut tree, caster)
    };
    let object = object
        .with_position_3d(Vec3::Z * (2.0 / 3.0))
        .with_scale_3d(Vec3::splat(0.26));
    add(
        &mut tree,
        Node::node3d("Room")
            .with_rotation_3d(rotation)
            .with_children([camera(), floor, object, light]),
    );
    tree
}

/// The matrices here are independent of the core's choice of splits and squares.
fn shadow_views(list: &mut DrawList) {
    use rge_core::{RenderShadow3D, RenderShadowView3D};
    let scene = list.scene_3d.as_mut().unwrap();
    scene.shadow_sizes = [512, 1024];
    scene.shadow_views.clear();
    let views = &mut scene.shadow_views;
    let mut push = |view, projection: Mat4, rect: [u32; 3]| {
        // SAFETY: this non-exhaustive type contains only matrices of floats,
        // floats and integers. A zero bit pattern is valid for each of them.
        let mut v: RenderShadowView3D = const { unsafe { std::mem::zeroed() } };
        v.view = view;
        v.projection = projection;
        v.rect = rect;
        v.texel = 2.0 / (rect[2] as f32 * projection.x_axis.x);
        views.push(v);
    };
    // SAFETY: the non-exhaustive settings contain only floats and integers.
    let mut shadow: RenderShadow3D = const { unsafe { std::mem::zeroed() } };
    shadow.opacity = 1.0;
    shadow.normal_bias = 2.0;
    shadow.bias = 0.1;
    shadow.blur = 1.0;
    if let Some(sun) = &mut scene.sun {
        shadow.count = 4;
        sun.shadow = Some(shadow);
        sun.splits = [2.0, 4.0, 6.0, 8.0];
        sun.fade_from = 7.0;
        for i in 0..4 {
            let view = glam::camera::rh::view::look_at_mat4(3.0 * sun.toward, Vec3::ZERO, Vec3::Y);
            let projection =
                glam::camera::rh::proj::directx::orthographic(-1.5, 1.5, -1.5, 1.5, 0.1, 6.0);
            push(view, projection, [i % 2 * 256, i / 2 * 256, 256]);
        }
        shadow.first = 4;
    }
    shadow.normal_bias = 1.0;
    for lamp in &mut scene.lights {
        let at = lamp.position;
        if let Some(cone) = lamp.cone {
            shadow.count = 1;
            shadow.bias = 0.03;
            let view = glam::camera::rh::view::look_to_mat4(at, cone.direction, Vec3::Y);
            let projection =
                glam::camera::rh::proj::directx::perspective(1.62, 1.0, 0.05, lamp.range);
            push(view, projection, [512, 512, 512]);
        } else {
            shadow.count = 6;
            shadow.bias = 0.1;
            for (i, face) in FACES.into_iter().enumerate() {
                let up = if face.y == 0.0 { Vec3::Y } else { Vec3::Z };
                let view = glam::camera::rh::view::look_to_mat4(at, face, up);
                let projection =
                    glam::camera::rh::proj::directx::perspective(1.62, 1.0, 0.05, lamp.range);
                let i = i as u32;
                push(view, projection, [i % 4 * 256, i / 4 * 256, 256]);
            }
        }
        lamp.shadow = Some(shadow);
        shadow.first += shadow.count;
    }
}

fn shadow_list(source: Source) -> DrawList {
    let mut tree = shadow_scene(source, Default::default(), Default::default(), false);
    let mut list = frame(&mut tree).0;
    shadow_views(&mut list);
    list
}

fn shadow_image(renderer: &mut Renderer, list: &DrawList) -> Image {
    let image = renderer.render_to_image(list, vec![]).unwrap();
    assert_eq!(renderer.take_errors(), Vec::<String>::new());
    image
}

fn shadows_from_each_light() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for source in [Source::Sun, Source::Spot]
        .into_iter()
        .chain(FACES.map(Source::Omni))
    {
        let mut list = shadow_list(source);
        let x = if matches!(source, Source::Sun) {
            70
        } else {
            80
        };
        for msaa in [Msaa::Disabled, Msaa::X4] {
            list.scene_3d.as_mut().unwrap().msaa = msaa;
            let image = shadow_image(&mut renderer, &list);
            assert_eq!(pixel(&image, x, 50), [0; 3], "under the box");
            assert!(pixel(&image, x, 30)[0] > 150, "beside the box");
            assert_eq!(
                renderer.shadow_passes_3d(),
                u32::from(msaa == Msaa::Disabled)
            );
        }
    }
}

fn shadow_splits_and_opacity() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut list = shadow_list(Source::Sun);
    // Only the third view can see the box.
    for (i, view) in list
        .scene_3d
        .as_mut()
        .unwrap()
        .shadow_views
        .iter_mut()
        .enumerate()
    {
        if i != 2 {
            view.view.w_axis.x += 8.0;
        }
    }
    let mut sample = |splits, fade, opacity| {
        let sun = list.scene_3d.as_mut().unwrap().sun.as_mut().unwrap();
        sun.splits = splits;
        sun.fade_from = fade;
        sun.shadow.as_mut().unwrap().opacity = opacity;
        pixel(&shadow_image(&mut renderer, &list), 70, 50)[0]
    };
    let splits = [2.0, 4.0, 6.0, 8.0];
    assert_eq!(sample(splits, 7.0, 1.0), 0);
    let full = sample([1.0, 2.0, 3.0, 4.0], 3.0, 1.0);
    assert!(full > 225);
    assert_eq!(sample([1.0, 2.0, 4.0, 8.0], 7.0, 1.0), full);
    let half = sample(splits, 7.0, 0.5);
    assert!((170..=180).contains(&half), "{half}");
    assert_eq!(sample(splits, 2.0, 1.0), half);
    assert_eq!(renderer.shadow_passes_3d(), 0);
}

fn shadow_culling_and_glass() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for mirrored in [false, true] {
        for cull_mode in [CullMode3D::Back, CullMode3D::Front, CullMode3D::Disabled] {
            for glass in [false, true] {
                let alpha = StandardMaterial3D {
                    transparency: Transparency::Alpha,
                    albedo_color: Color::WHITE.with_alpha(0.5),
                    ..Default::default()
                };
                let mut caster = if glass {
                    alpha.clone()
                } else {
                    Default::default()
                };
                caster.cull_mode = cull_mode;
                let mut tree = shadow_scene(Source::Sun, alpha, caster, true);
                let room = tree.get_node("Room").unwrap();
                let plane = tree.node(room).unwrap().children()[2];
                if mirrored {
                    tree.transform_3d_mut(plane).unwrap().scale.x *= -1.0;
                }
                let mut list = frame(&mut tree).0;
                shadow_views(&mut list);
                let image = shadow_image(&mut renderer, &list);
                assert!(pixel(&image, 70, 30)[0] > 150);
                let dark = pixel(&image, 70, 50)[0] == 0;
                assert_eq!(
                    dark,
                    !glass && cull_mode != CullMode3D::Front,
                    "{mirrored} {cull_mode:?} {glass}"
                );
            }
        }
    }
}

fn shadow_texture_failure() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut list = shadow_list(Source::Sun);
    renderer.test_shadow_failure();
    let image = shadow_image(&mut renderer, &list);
    assert!(pixel(&image, 70, 50)[0] > 225);
    assert_eq!(renderer.shadow_passes_3d(), 0);
    list.scene_3d.as_mut().unwrap().shadow_views.clear();
    assert_eq!(image.rgba, shadow_image(&mut renderer, &list).rgba);
}

fn shadow_filter_stays_in_its_square() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut list = shadow_list(Source::Sun);
    // The box reaches x = 0.4 + 0.13 * 1.6 = 0.608 on the floor.
    let mut sample = |blur| {
        let sun = list.scene_3d.as_mut().unwrap().sun.as_mut().unwrap();
        sun.shadow.as_mut().unwrap().blur = blur;
        pixel(&shadow_image(&mut renderer, &list), 81, 50)[0]
    };
    let sharp = sample(0.0);
    let soft = sample(8.0);
    assert!(sharp > 225 && (150..210).contains(&soft), "{sharp} {soft}");

    // Pixel 12 (x = -0.75) is one texel from the right edge of view 2.
    // The box covers the first few columns of view 3, immediately beside it.
    let scene = list.scene_3d.as_mut().unwrap();
    let shadow = scene.sun.as_mut().unwrap().shadow.as_mut().unwrap();
    shadow.normal_bias = 0.0;
    shadow.bias = 3.0;
    let views = &mut scene.shadow_views;
    let right = views[2].view.x_axis.x;
    views[2].view.w_axis.x += 1.5 - views[2].texel + 0.75 * right;
    views[3].view.w_axis.x -= 1.5 + 0.4 * right;
    let image = shadow_image(&mut renderer, &list);
    assert_eq!(pixel(&image, 12, 50)[0], sharp);
}

fn shadow_maps_belong_to_their_tree() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let build = || shadow_scene(Source::Sun, Default::default(), Default::default(), false);
    let (mut a, mut b) = (build(), build());
    let id = b.get_node("Room/Box").unwrap();
    b.transform_3d_mut(id).unwrap().position.y = 0.5;
    let picture = a.textures.create_rgba(1, 1, vec![0; 4], true);
    add(
        &mut a,
        Node::sprite("View", picture, Vec2::splat(100.0)).with_position(vec2(0.0, 50.0)),
    );
    b.refresh();
    a.draw_scene(
        picture,
        &mut b,
        CanvasView {
            size: Vec2::splat(100.0),
            scale: 1.0,
            center: Vec2::splat(50.0),
            zoom: 1.0,
        },
    );
    let (mut list, _) = frame(&mut a);
    shadow_views(&mut list);
    shadow_views(&mut list.scene_textures[0].list);
    for passes in [2, 0] {
        let image = shadow_image(&mut renderer, &list);
        assert_eq!(renderer.shadow_passes_3d(), passes);
        for (x, dark, lit) in [(20, 25, 50), (70, 50, 25)] {
            assert_eq!(pixel(&image, x, dark), [0; 3]);
            assert!(pixel(&image, x, lit)[0] > 225);
        }
    }
}

fn shadow_maps_change_independently() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = shadow_scene(Source::Spot, Default::default(), Default::default(), false);
    add(&mut tree, sun(1.0));
    let mut list = frame(&mut tree).0;
    shadow_views(&mut list);
    let scene = list.scene_3d.as_mut().unwrap();
    scene.sun.as_mut().unwrap().light = Vec3::X;
    scene.lights[0].light = Vec3::Y;
    for (step, passes) in [2, 0, 1, 1, 2].into_iter().enumerate() {
        let scene = list.scene_3d.as_mut().unwrap();
        match step {
            2 => scene.shadow_views[4].view.w_axis.x += 10.0,
            3 => scene.shadow_sizes[0] *= 2,
            4 => std::sync::Arc::make_mut(&mut scene.world).mark_changed(),
            _ => {}
        }
        let image = shadow_image(&mut renderer, &list);
        assert_eq!(renderer.shadow_passes_3d(), passes);
        let [red, green, _] = pixel(&image, 80, 50);
        assert!(red > 240);
        assert_eq!(green == 0, step < 2);
    }
}

fn double_sided_shadows() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let caster = StandardMaterial3D {
        cull_mode: CullMode3D::Front,
        ..Default::default()
    };
    let mut tree = shadow_scene(Source::Sun, Default::default(), caster, true);
    tree.directional_shadow_size = 1024;
    let sun = tree.get_node("Room/Sun").unwrap();
    let light = tree.directional_light_3d_mut(sun).unwrap();
    light.shadow_enabled = true;
    light.directional_shadow_max_distance = 10.0;
    let plane = tree
        .node(tree.get_node("Room").unwrap())
        .unwrap()
        .children()[2];
    for (mode, dark) in [
        (ShadowCasting::On, false),
        (ShadowCasting::DoubleSided, true),
        (ShadowCasting::Off, false),
    ] {
        tree.mesh_instance_3d_mut(plane).unwrap().cast_shadow = mode;
        let image = draw(&mut renderer, &mut tree);
        assert_eq!(pixel(&image, 70, 50)[0] == 0, dark, "{mode:?}");
    }
}

fn shadow_near_the_sun() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut list = shadow_list(Source::Sun);
    // The near plane cuts the box. The face toward the light, including
    // the ray through the centre, is in front of that plane.
    for view in &mut list.scene_3d.as_mut().unwrap().shadow_views {
        view.projection =
            glam::camera::rh::proj::directx::orthographic(-1.5, 1.5, -1.5, 1.5, 2.51, 6.0);
    }
    let image = shadow_image(&mut renderer, &list);
    assert_eq!(pixel(&image, 70, 50), [0; 3]);
    assert!(pixel(&image, 70, 30)[0] > 225);
}

fn shadow_maps_expire() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let list = shadow_list(Source::Sun);
    let mut plain = list.clone();
    plain.scene_3d.as_mut().unwrap().shadow_views.clear();
    for (frames, passes) in [(0, 1), (4, 0), (65, 1)] {
        for _ in 0..frames {
            renderer.render(&plain, Vec::new());
            assert_eq!(renderer.shadow_passes_3d(), 0);
        }
        let image = shadow_image(&mut renderer, &list);
        assert_eq!(pixel(&image, 70, 50), [0; 3]);
        assert_eq!(renderer.shadow_passes_3d(), passes);
    }
}

fn shadow_bias_keeps_a_floor_clear() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for source in [Source::Sun, Source::Spot, Source::Omni(Vec3::NEG_Z)] {
        let mut tree = shadow_scene(source, Default::default(), Default::default(), false);
        let id = tree.get_node("Room/Box").unwrap();
        tree.node_mut(id).unwrap().visible = false;
        let mut list = frame(&mut tree).0;
        let scene = list.scene_3d.as_mut().unwrap();
        if let Some(lamp) = scene.lights.first_mut() {
            lamp.position = vec3(-1.2, 1.2, 2.0);
            if let Some(cone) = &mut lamp.cone {
                cone.direction = -lamp.position.normalize();
            }
        }
        let clear = shadow_image(&mut renderer, &list);
        shadow_views(&mut list);
        let actual = shadow_image(&mut renderer, &list);
        let most = clear
            .rgba
            .iter()
            .zip(&actual.rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(most <= 1, "self-shadow on the floor: {most}");
    }
}

fn regression_sun_roof() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = shadow_scene(Source::Sun, Default::default(), Default::default(), true);
    // The camera is inside the hall at z = 5. Both triangles of the roof
    // cross the near plane, with one edge far beyond it.
    let room = tree.get_node("Room").unwrap();
    let roof = tree.node(room).unwrap().children()[2];
    let t = tree.transform_3d_mut(roof).unwrap();
    t.position = Vec3::Z * 6.0;
    t.scale = Vec3::splat(200.0);
    let mut list = frame(&mut tree).0;
    shadow_views(&mut list);
    for view in &mut list.scene_3d.as_mut().unwrap().shadow_views {
        view.view.w_axis.z = -10.0;
        view.projection =
            glam::camera::rh::proj::directx::orthographic(-1.5, 1.5, -1.5, 1.5, 0.1, 25.0);
    }
    let image = shadow_image(&mut renderer, &list);
    for y in 0..100 {
        for x in 0..100 {
            assert_eq!(pixel(&image, x, y), [0; 3], "{x}, {y}");
        }
    }
}

fn regression_distant_spot() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = shadow_scene(Source::Spot, Default::default(), Default::default(), false);
    let id = tree.get_node("Room/Box").unwrap();
    tree.node_mut(id).unwrap().visible = false;
    let id = tree.get_node("Room/Square").unwrap();
    tree.transform_3d_mut(id).unwrap().scale = Vec3::splat(30.0);
    let id = tree.get_node("Room/Spot").unwrap();
    tree.transform_3d_mut(id).unwrap().position = Vec3::Z * 40.0;
    tree.spot_light_3d_mut(id).unwrap().spot_range = 50.0;
    for degrees in [1.0_f32, 0.5, 2.0] {
        tree.transform_3d_mut(id).unwrap().rotation = Quat::from_rotation_y(degrees.to_radians());
        let mut list = frame(&mut tree).0;
        let clear = shadow_image(&mut renderer, &list);
        shadow_views(&mut list);
        let scene = list.scene_3d.as_mut().unwrap();
        scene.shadow_sizes[1] = 4096;
        let v = &mut scene.shadow_views[0];
        v.rect = [0, 0, 4096];
        v.projection = glam::camera::rh::proj::directx::perspective(
            2.0 * (4096.0_f32 / 4088.0).atan(),
            1.0,
            0.05,
            50.0,
        );
        v.texel = 2.0 / (4096.0 * v.projection.x_axis.x);
        let actual = shadow_image(&mut renderer, &list);
        let spots = clear
            .rgba
            .iter()
            .zip(&actual.rgba)
            .filter(|(a, b)| a.abs_diff(**b) > 1)
            .count();
        assert_eq!(spots, 0, "tilt {degrees}");
    }
}

fn regression_blur() {
    check_edge(&[0.0], &(0..=10).collect::<Vec<_>>());
}

fn regression_rotated_edge() {
    let angles: Vec<_> = (-18..=18)
        .map(|i| (5 * i) as f32)
        .chain([-33.7, 33.7])
        .collect();
    check_edge(&angles, &[0, 1, 2, 4, 6, 10]);
}

fn check_edge(angles: &[f32], widths: &[u32]) {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = shadow_scene(Source::Sun, Default::default(), Default::default(), true);
    let room = tree.get_node("Room").unwrap();
    let plane = tree.node(room).unwrap().children()[2];
    let t = tree.transform_3d_mut(plane).unwrap();
    t.position.x = -0.2;
    t.scale = vec3(0.8, 1.5, 1.0);
    let mut list = frame(&mut tree).0;
    shadow_views(&mut list);
    // The edge at x = 0.6 falls between pixels 79 and 80. Each depth
    // pixel spans two screen pixels. Move the bias only along the ray.
    let scene = list.scene_3d.as_mut().unwrap();
    for v in &mut scene.shadow_views {
        let right = v.view.x_axis.x;
        let half = 128.0 * 0.04 * right;
        v.view.w_axis.x = -0.6 * right;
        v.projection =
            glam::camera::rh::proj::directx::orthographic(-half, half, -half, half, 0.1, 6.0);
        v.texel = half / 128.0;
    }
    let original = scene.shadow_views.clone();
    for &angle in angles {
        for (v, initial) in list
            .scene_3d
            .as_mut()
            .unwrap()
            .shadow_views
            .iter_mut()
            .zip(&original)
        {
            v.view = Mat4::from_rotation_z(angle.to_radians()) * initial.view;
        }
        for &width in widths {
            let sun = list.scene_3d.as_mut().unwrap().sun.as_mut().unwrap();
            let shadow = sun.shadow.as_mut().unwrap();
            shadow.blur = width as f32;
            shadow.normal_bias = 0.0;
            shadow.bias = 2.5;
            let image = shadow_image(&mut renderer, &list);
            let edge: Vec<_> = (79 - width..=80 + width)
                .map(|x| pixel(&image, x, 50)[0])
                .collect();
            assert!(
                edge.windows(2).all(|p| p[1] > p[0]),
                "angle {angle} blur {width}: {edge:?}"
            );
        }
    }
}

fn regression_omni_seam() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = shadow_scene(
        Source::Omni(Vec3::NEG_Z),
        Default::default(),
        Default::default(),
        false,
    );
    // The ray from (-1.2, 0, 2) to (0.8, 0, 0) lies on the +X/-Z seam.
    let wall = tree.get_node("Room/Square").unwrap();
    let t = tree.transform_3d_mut(wall).unwrap();
    t.rotation = Quat::from_rotation_y(30f32.to_radians());
    t.position = Vec3::X * 0.8;
    let id = tree.get_node("Room/Box").unwrap();
    let t = tree.transform_3d_mut(id).unwrap();
    t.position = vec3(-0.2, 0.0, 1.0);
    t.scale = Vec3::splat(0.7);
    let mut list = frame(&mut tree).0;
    let clear = shadow_image(&mut renderer, &list);
    shadow_views(&mut list);
    let scene = list.scene_3d.as_mut().unwrap();
    // Four texels of room on each side of a 90 degree face.
    for v in &mut scene.shadow_views {
        v.projection = glam::camera::rh::proj::directx::perspective(
            2.0 * (256.0_f32 / 248.0).atan(),
            1.0,
            0.05,
            8.0,
        );
        v.texel = 2.0 / 248.0;
    }
    let shadow = scene.lights[0].shadow.as_mut().unwrap();
    shadow.normal_bias = 3.0;
    shadow.blur = 4.0;
    let image = shadow_image(&mut renderer, &list);
    for x in 84..96 {
        assert!(pixel(&clear, x, 50)[0] > 60);
        assert_eq!(pixel(&image, x, 50), [0; 3], "at {x}");
    }
}

fn regression_late_look() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut list = shadow_list(Source::Sun);
    assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
    renderer.test_shadow_delay(true);
    list.scene_3d.as_mut().unwrap().msaa = Msaa::X4;
    for _ in 0..4 {
        assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
    }
}

fn regression_late_places() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut list = shadow_list(Source::Sun);
    assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
    renderer.test_shadow_delay(true);
    let world = std::sync::Arc::make_mut(&mut list.scene_3d.as_mut().unwrap().world);
    world.instances.extend([world.instances[1]; 65]);
    world.mark_changed();
    for _ in 0..4 {
        assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
    }
}

/// More and more things, while the camera moves: the buffer for them grows
/// before it is full.
fn regression_late_growth() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut list = shadow_list(Source::Sun);
    renderer.test_shadow_delay(true);
    for step in 0..30 {
        let scene = list.scene_3d.as_mut().unwrap();
        if step >= 8 {
            for view in &mut scene.shadow_views {
                view.view.w_axis.z -= 1e-4;
            }
        }
        let world = std::sync::Arc::make_mut(&mut scene.world);
        let more = if step == 0 { 40 } else { 10 };
        world.instances.extend(vec![world.instances[1]; more]);
        world.mark_changed();
        let image = shadow_image(&mut renderer, &list);
        if step >= 8 {
            assert_eq!(pixel(&image, 70, 50), [0; 3], "step {step}");
        }
    }
}

fn regression_allocation_retry() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut list = shadow_list(Source::Sun);
    renderer.test_shadow_failure();
    for _ in 0..2 {
        assert!(pixel(&shadow_image(&mut renderer, &list), 70, 50)[0] > 225);
    }
    let scene = list.scene_3d.as_mut().unwrap();
    scene.shadow_sizes[0] /= 2;
    for view in &mut scene.shadow_views {
        view.rect = view.rect.map(|n| n / 2);
        view.texel *= 2.0;
    }
    assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
}

fn regression_preview_allocation() {
    preview_with_shadows(false);
}

fn regression_preview_pending() {
    preview_with_shadows(true);
}

fn preview_with_shadows(delayed: bool) {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = shadow_scene(Source::Sun, Default::default(), Default::default(), false);
    let mut other = shadow_scene(Source::Sun, Default::default(), Default::default(), false);
    let picture = tree.textures.create_rgba(1, 1, vec![0; 4], true);
    let mut list = frame(&mut tree).0;
    shadow_views(&mut list);
    assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
    other.refresh();
    tree.draw_scene(
        picture,
        &mut other,
        CanvasView {
            size: Vec2::splat(100.0),
            scale: 1.0,
            center: Vec2::splat(50.0),
            zoom: 1.0,
        },
    );
    let mut list = frame(&mut tree).0;
    shadow_views(&mut list);
    shadow_views(&mut list.scene_textures[0].list);
    if delayed {
        renderer.test_shadow_delay(true);
    } else {
        renderer.test_shadow_failure();
    }
    for _ in 0..4 {
        assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
    }
}

fn regression_late_lamp() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut list = shadow_list(Source::Sun);
    assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
    renderer.test_shadow_delay(true);
    let scene = list.scene_3d.as_mut().unwrap();
    let mut spot = shadow_list(Source::Spot).scene_3d.unwrap().lights[0];
    spot.light = Vec3::Y;
    scene.lights.push(spot);
    shadow_views(&mut list);
    for _ in 0..4 {
        let image = shadow_image(&mut renderer, &list);
        assert_eq!(pixel(&image, 70, 50)[0], 0);
    }
}

fn regression_late_second_lamp() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut list = shadow_list(Source::Spot);
    assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
    renderer.test_shadow_delay(true);
    let scene = list.scene_3d.as_mut().unwrap();
    let mut spot = scene.lights[0];
    spot.light = Vec3::Y;
    // It comes first, so it takes the first view.
    scene.lights.insert(0, spot);
    shadow_views(&mut list);
    for _ in 0..4 {
        let image = shadow_image(&mut renderer, &list);
        assert_eq!(pixel(&image, 70, 50)[0], 0);
    }
}

fn regression_late_refusal() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut list = shadow_list(Source::Sun);
    assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
    renderer.test_shadow_delay(true);
    renderer.test_shadow_failure();
    list.scene_3d.as_mut().unwrap().shadow_sizes[0] = 1024;
    assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
    // Discard the large map before the refusal comes back.
    list.scene_3d.as_mut().unwrap().shadow_sizes[0] = 512;
    for _ in 0..4 {
        assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
    }
    renderer.test_shadow_failure();
    list.scene_3d.as_mut().unwrap().shadow_sizes[0] = 2048;
    for dark in [true, true, false, false] {
        let image = shadow_image(&mut renderer, &list);
        // Reject a lost command buffer, which would also look dark.
        assert!(pixel(&image, 70, 30)[0] > 225);
        let color = pixel(&image, 70, 50);
        if dark {
            assert_eq!(color, [0; 3]);
        } else {
            assert!(color[0] > 225);
        }
    }
    renderer.test_shadow_delay(false);
    list.scene_3d.as_mut().unwrap().shadow_sizes[0] = 512;
    assert_eq!(pixel(&shadow_image(&mut renderer, &list), 70, 50), [0; 3]);
}

fn regression_rare_tree() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let list = shadow_list(Source::Sun);
    let mut plain = list.clone();
    plain.scene_3d.as_mut().unwrap().shadow_views.clear();
    renderer.test_shadow_delay(true);
    for visit in 0..3 {
        let image = shadow_image(&mut renderer, &list);
        if visit == 0 {
            assert!(pixel(&image, 70, 50)[0] > 225);
        } else {
            assert_eq!(pixel(&image, 70, 50), [0; 3], "visit {visit}");
        }
        if visit < 2 {
            for _ in 0..120 {
                renderer.render(&plain, vec![]);
            }
        }
    }
}

fn regression_world_spot() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = shadow_scene(Source::Spot, Default::default(), Default::default(), false);
    tree.positional_shadow_size = 4096;
    let room = tree.get_node("Room").unwrap();
    let floor = tree.get_node("Room/Square").unwrap();
    let lamp = tree.get_node("Room/Spot").unwrap();
    let cube = tree.get_node("Room/Box").unwrap();
    tree.node_mut(cube).unwrap().visible = false;
    let mut failures = vec![];
    for at in [Vec3::ZERO, vec3(300., 0., 300.), vec3(1000., 0., 700.)] {
        tree.transform_3d_mut(room).unwrap().position = at;
        tree.transform_3d_mut(room).unwrap().rotation =
            Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        for range in [5.0_f32, 30., 200., 1000.] {
            tree.transform_3d_mut(floor).unwrap().scale = Vec3::splat(range);
            tree.spot_light_3d_mut(lamp).unwrap().spot_range = range;
            tree.transform_3d_mut(lamp).unwrap().position = Vec3::Z * (range * 2. / 3.);
            for angle in [30.0_f32, 1.0, 0.0, -30., 2., 15., -15.] {
                tree.transform_3d_mut(lamp).unwrap().rotation =
                    Quat::from_rotation_z(0.7) * Quat::from_rotation_y(angle.to_radians());
                tree.spot_light_3d_mut(lamp).unwrap().shadow_enabled = false;
                let clear = draw(&mut renderer, &mut tree);
                assert!(pixel(&clear, 50, 50)[0] > 50);
                tree.spot_light_3d_mut(lamp).unwrap().shadow_enabled = true;
                let mut list = frame(&mut tree).0;
                let v = &mut list.scene_3d.as_mut().unwrap().shadow_views[0];
                assert_eq!(v.rect[2], 4096);
                // Keep the horizontal and vertical field of view of the spot.
                let near = (range * 0.005).min(0.05).max(range * 0.0005);
                let p = glam::camera::rh::proj::directx::perspective(1.0, 1.0, near, range);
                v.projection.z_axis = p.z_axis;
                v.projection.w_axis = p.w_axis;
                let image = shadow_image(&mut renderer, &list);
                let spots = clear
                    .rgba
                    .iter()
                    .zip(&image.rgba)
                    .filter(|(a, b)| a.abs_diff(**b) > 1)
                    .count();
                if spots > 0 {
                    failures.push((at, range, angle, spots));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

fn regression_far_box() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = shadow_scene(Source::Spot, Default::default(), Default::default(), false);
    tree.positional_shadow_size = 4096;
    let lamp = tree.get_node("Room/Spot").unwrap();
    let spot = tree.spot_light_3d_mut(lamp).unwrap();
    spot.spot_range = 1000.;
    spot.shadow_enabled = true;
    let t = tree.transform_3d_mut(lamp).unwrap();
    t.position = Vec3::Z * 500.;
    t.rotation = Quat::IDENTITY;
    let cube = tree.get_node("Room/Box").unwrap();
    tree.mesh_instance_3d_mut(cube).unwrap().cast_shadow = rge_core::ShadowCasting::ShadowsOnly;
    let t = tree.transform_3d_mut(cube).unwrap();
    t.position = Vec3::Z * 0.5;
    t.scale = Vec3::ONE;
    let mut list = frame(&mut tree).0;
    let v = &mut list.scene_3d.as_mut().unwrap().shadow_views[0];
    let p = glam::camera::rh::proj::directx::perspective(1.0, 1.0, 0.5, 1000.);
    v.projection.z_axis = p.z_axis;
    v.projection.w_axis = p.w_axis;
    let image = shadow_image(&mut renderer, &list);
    assert_eq!(pixel(&image, 50, 50), [0; 3]);
    assert!(pixel(&image, 95, 50)[0] > 200);
}

fn bumped(texture: TextureId) -> StandardMaterial3D {
    StandardMaterial3D {
        normal_enabled: true,
        normal_texture: texture,
        metallic_specular: 0.0,
        ..Default::default()
    }
}

fn shine(tree: &mut SceneTree, sun: NodeId, toward: Vec3) {
    tree.transform_3d_mut(sun).unwrap().rotation =
        Quat::from_rotation_arc(Vec3::Z, toward.normalize());
}

/// 204 and 51 give +0.6 and -0.6, leaving 0.8 along the face. From a
/// light at (±0.8, 0.6) that gets 0.96 on one side and zero on the other.
fn normal_map_directions() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for linear in [false, true] {
        for shape in ["floor", "wall", "box"] {
            let mut tree = scene();
            let texture = if linear {
                tree.textures.create_linear(1, 1, vec![0; 4], false)
            } else {
                tree.textures.create_rgba(1, 1, vec![0; 4], false)
            };
            let m = bumped(texture);
            let turn = Quat::from_rotation_y(0.5);
            let (mesh, right, up, face) = match shape {
                "floor" => {
                    let camera = tree.get_node("Camera").unwrap();
                    let t = tree.transform_3d_mut(camera).unwrap();
                    t.position = Vec3::Y * 5.0;
                    t.rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
                    let material = tree.materials_3d.add(m);
                    let mesh = tree.meshes.add(PlaneMesh {
                        material,
                        ..Default::default()
                    });
                    (
                        Node::mesh_instance_3d("Floor", mesh),
                        Vec3::X,
                        -Vec3::Z,
                        Vec3::Y,
                    )
                }
                "box" => (
                    cube(&mut tree, m).with_rotation_3d(turn),
                    turn * Vec3::X,
                    Vec3::Y,
                    turn * Vec3::Z,
                ),
                _ => (square(&mut tree, m), Vec3::X, Vec3::Y, Vec3::Z),
            };
            add(&mut tree, mesh);
            let light = add(&mut tree, sun(1.0));
            for (x, y, direction) in [
                (204, 128, right),
                (51, 128, -right),
                (128, 204, up),
                (128, 51, -up),
            ] {
                tree.textures
                    .update_rgba(texture, 1, 1, vec![x, y, 0, 0], false);
                for (side, value) in [(0.8, 0.96), (-0.8, 0.0)] {
                    shine(&mut tree, light, face * 0.6 + direction * side);
                    let what = format!("{shape}, linear {linear}, ({x},{y}), side {side}");
                    assert_near(middle(&mut renderer, &mut tree), [byte(value); 3], &what);
                }
            }
        }
    }
}

fn normal_map_scale_and_sides() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let id = tree
        .textures
        .create_rgba(1, 1, vec![204, 128, 255, 255], false);
    let material = tree.materials_3d.add(StandardMaterial3D {
        cull_mode: CullMode3D::Disabled,
        ..bumped(id)
    });
    let plane = square(&mut tree, Default::default()).with_material_override(material);
    let plane = add(&mut tree, plane);
    let light = add(&mut tree, sun(1.0));
    shine(&mut tree, light, vec3(0.8, 0.0, 0.6));
    // The tilted direction before normalization is (0.6s, 0, 1 - 0.2s).
    for scale in [0.0, -1.0, 0.5, 1.0, 3.0, 1e30] {
        tree.materials_3d.get_mut(material).unwrap().normal_scale = scale;
        let x = f64::from(scale) * 0.6;
        let z = 1.0 - f64::from(scale) * 0.2;
        let c = byte((0.8 * x + 0.6 * z) / x.hypot(z));
        assert_near(
            middle(&mut renderer, &mut tree),
            [c; 3],
            &format!("scale {scale}"),
        );
    }
    tree.materials_3d.get_mut(material).unwrap().normal_scale = 1.0;
    for (u, v, expected) in [
        (1e-30, 1e30, 0.96),
        (1e30, 1e-30, 0.96),
        (-1.0, 1.0, 0.0),
        (1.0, -1.0, 0.96),
        (0.0, 1.0, 0.6),
    ] {
        tree.materials_3d.get_mut(material).unwrap().uv1_scale = vec3(u, v, 1.0);
        assert_near(
            middle(&mut renderer, &mut tree),
            [byte(expected); 3],
            "UV scale",
        );
    }
    tree.materials_3d.get_mut(material).unwrap().uv1_scale = Vec3::ONE;
    tree.transform_3d_mut(plane).unwrap().scale.x = -1.0;
    assert_near(
        middle(&mut renderer, &mut tree),
        [0; 3],
        "mirrored instance",
    );
    // Turn the plane over about X. +U is still to the right.
    tree.transform_3d_mut(plane).unwrap().scale.x = 1.0;
    tree.transform_3d_mut(plane).unwrap().rotation = Quat::from_rotation_x(std::f32::consts::PI);
    assert_near(middle(&mut renderer, &mut tree), [byte(0.96); 3], "back");
    shine(&mut tree, light, vec3(0.96, 0.0, -0.28));
    assert_eq!(
        middle(&mut renderer, &mut tree),
        [0; 3],
        "sun behind the plane"
    );
    shine(&mut tree, light, vec3(0.8, 0.0, 0.6));
    tree.materials_3d.get_mut(material).unwrap().normal_enabled = false;
    let flat = draw(&mut renderer, &mut tree);
    tree.materials_3d.get_mut(material).unwrap().normal_enabled = true;
    tree.textures
        .update_rgba(id, 1, 1, vec![128, 128, 0, 255], false);
    for texture in [id, TextureId::WHITE, TextureId(900)] {
        tree.materials_3d.get_mut(material).unwrap().normal_texture = texture;
        assert_eq!(
            draw(&mut renderer, &mut tree).rgba,
            flat.rgba,
            "{texture:?}"
        );
    }
}

fn normal_map_filters() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let pair = [255, 128, 0, 0, 128, 128, 255, 255];
    let texture = tree.textures.create_rgba(2, 1, pair.to_vec(), false);
    let material = tree.materials_3d.add(bumped(texture));
    let plane = square(&mut tree, Default::default()).with_material_override(material);
    add(&mut tree, plane);
    add(&mut tree, sun(1.0));
    use TextureFilter3D::*;
    for (filter, crisp) in [
        (Nearest, true),
        (NearestWithMipmaps, true),
        (Linear, false),
        (LinearWithMipmaps, false),
    ] {
        tree.materials_3d.get_mut(material).unwrap().texture_filter = filter;
        let image = draw(&mut renderer, &mut tree);
        // The two pixels straddle u = 0.5, sampling 52% and 48% of +X.
        for (x, weight, nearest) in [(49, 0.52_f64, 0.0), (50, 0.48, 1.0)] {
            let z = if crisp {
                nearest
            } else {
                (1.0 - weight * weight).sqrt()
            };
            assert_near(pixel(&image, x, 50), [byte(z); 3], &format!("{filter:?}"));
        }
    }
    // Four texels per pixel. The mean of +X and +Z is at 45 degrees.
    // A mean of red alone gives 0.866 instead, and of colors by alpha, 1.
    tree.textures
        .update_rgba(texture, 200, 200, pair.repeat(20000), false);
    for filter in [NearestWithMipmaps, LinearWithMipmaps] {
        tree.materials_3d.get_mut(material).unwrap().texture_filter = filter;
        let image = draw(&mut renderer, &mut tree);
        for x in 25..75 {
            assert_near(
                pixel(&image, x, 50),
                [byte(std::f64::consts::FRAC_1_SQRT_2); 3],
                "mean direction",
            );
        }
    }
}

fn normal_map_edges() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    tree.msaa_3d = Msaa::X4;
    let texture = tree.textures.create_rgba(1, 1, vec![204, 128, 0, 0], false);
    let material = tree.materials_3d.add(bumped(texture));
    let mesh = tree.meshes.add(PlaneMesh {
        orientation: rge_core::PlaneOrientation::FaceZ,
        material,
        subdivide_width: 28,
        subdivide_depth: 24,
        ..Default::default()
    });
    let angle = 0.37;
    let rotation = Quat::from_rotation_z(angle);
    add(
        &mut tree,
        Node::mesh_instance_3d("Wall", mesh).with_rotation_3d(rotation),
    );
    let light = add(&mut tree, sun(1.0));
    shine(&mut tree, light, rotation * vec3(0.8, 0.0, 0.6));
    let image = draw(&mut renderer, &mut tree);
    for y in 15..85 {
        for x in 15..85 {
            assert_near(
                pixel(&image, x, y),
                [byte(0.96); 3],
                "MSAA on a shared edge",
            );
        }
    }
}

fn normal_map_shadows() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for source in [Source::Sun, Source::Spot, Source::Omni(Vec3::NEG_Z)] {
        let mut tree = shadow_scene(source, bumped(TextureId(1)), Default::default(), false);
        let id = tree
            .textures
            .create_rgba(1, 1, vec![51, 128, 0, 255], false);
        assert_eq!(id, TextureId(1));
        let (list, textures) = frame(&mut tree);
        for upload in textures {
            renderer.upload_texture(&upload);
        }
        let x = if matches!(source, Source::Sun) {
            70
        } else {
            80
        };
        for msaa in [Msaa::Disabled, Msaa::X4] {
            let mut list = list.clone();
            list.scene_3d.as_mut().unwrap().msaa = msaa;
            let clear = shadow_image(&mut renderer, &list);
            shadow_views(&mut list);
            let image = shadow_image(&mut renderer, &list);
            assert_eq!(pixel(&image, x, 50), [0; 3]);
            assert_near(
                pixel(&image, x, 30),
                pixel(&clear, x, 30),
                "outside the shadow",
            );
            if matches!(source, Source::Sun) {
                // Toward the sun (-3,0,5) and the bump (-0.6,0,0.8).
                assert_near(
                    pixel(&image, x, 30),
                    [byte(5.8 / 34_f64.sqrt()); 3],
                    "bump with shadow",
                );
            }
        }
    }
}

fn normal_map_shared_picture() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let id = tree
        .textures
        .create_rgba(4, 4, [204, 128, 255, 255].repeat(16), false);
    let material = tree.materials_3d.add(bumped(id));
    let plane = square(&mut tree, Default::default()).with_material_override(material);
    add(&mut tree, plane);
    add(&mut tree, sun(1.0));
    assert_near(
        middle(&mut renderer, &mut tree),
        [byte(0.8); 3],
        "normal first",
    );
    tree.materials_3d.get_mut(material).unwrap().albedo_texture = id;
    let expected =
        [0.8, 128.0 / 255.0, 1.0].map(|c: f64| byte(((c + 0.055) / 1.055).powf(2.4) * 0.8));
    assert_near(middle(&mut renderer, &mut tree), expected, "also albedo");
    tree.materials_3d.get_mut(material).unwrap().shading_mode = ShadingMode::Unshaded;
    assert_near(
        middle(&mut renderer, &mut tree),
        [204, 128, 255],
        "unshaded",
    );
    tree.materials_3d.get_mut(material).unwrap().shading_mode = ShadingMode::PerPixel;
    assert_near(middle(&mut renderer, &mut tree), expected, "albedo first");
    tree.materials_3d.get_mut(material).unwrap().albedo_texture = TextureId::WHITE;
    let mut other = SceneTree::new();
    let view = CanvasView {
        size: Vec2::splat(4.0),
        scale: 1.0,
        center: Vec2::splat(2.0),
        zoom: 1.0,
    };
    for (color, z) in [(0xcc8000, 0.8), (0x808000, 1.0), (0xcc8000, 0.8)] {
        other.clear_color = Color::hex(color);
        other.refresh();
        tree.draw_scene(id, &mut other, view);
        assert_near(middle(&mut renderer, &mut tree), [byte(z); 3], "draw_scene");
    }
}

/// With no UV area a normal map has no directions. With U running
/// from right to left, red must point left even on an ArrayMesh.
fn normal_map_uvs() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for (uvs, value) in [
        (vec![], 0.6),
        (vec![Vec2::ZERO, Vec2::ONE, Vec2::splat(0.5)], 0.6),
        (vec![Vec2::X, Vec2::ZERO, vec2(0.5, 1.0)], 0.96),
        (
            vec![vec2(1e-27, 0.0), Vec2::ZERO, vec2(0.5e-27, 1e27)],
            0.96,
        ),
    ] {
        let mut tree = scene();
        let texture = tree
            .textures
            .create_linear(1, 1, vec![204, 128, 0, 0], false);
        let material = tree.materials_3d.add(bumped(texture));
        let mesh = tree.meshes.add(ArrayMesh {
            surfaces: vec![MeshSurface {
                vertices: vec![
                    vec3(-1.0, 1.0, 0.0),
                    vec3(1.0, 1.0, 0.0),
                    vec3(0.0, -1.0, 0.0),
                ],
                uvs,
                material,
                ..Default::default()
            }],
        });
        add(&mut tree, Node::mesh_instance_3d("Triangle", mesh));
        let light = add(&mut tree, sun(1.0));
        shine(&mut tree, light, vec3(-0.8, 0.0, 0.6));
        assert_near(
            middle(&mut renderer, &mut tree),
            [byte(value); 3],
            "triangle",
        );
    }
}

fn normal_map_reflections() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let texture = tree
        .textures
        .create_linear(1, 1, vec![204, 128, 0, 0], false);
    let material = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::BLACK,
        metallic_specular: 0.5,
        roughness: 0.5,
        ..bumped(texture)
    });
    let wall = square(&mut tree, Default::default()).with_material_override(material);
    add(&mut tree, wall);
    let light = add(&mut tree, sun(1.0));
    // The half vector is (0.6, 0, 0.8), exactly the mapped normal.
    // N.L = N.V = 0.8, pi*D = 16, L.H = 0.8.
    shine(&mut tree, light, vec3(0.96, 0.0, 0.28));
    let fresnel = 0.04 + 0.96 * 0.2_f64.powi(5);
    let peak = fresnel * 16.0 * 0.8 * 0.5 / (0.75 * 2.0 * 0.8 * 0.8 + 0.25 * 1.6);
    assert_near(
        middle(&mut renderer, &mut tree),
        [byte(peak); 3],
        "peak on a bump",
    );
    tree.node_mut(light).unwrap().visible = false;
    add(&mut tree, ambient(Color::WHITE, 1.0));
    // At strength 6 the normal faces away from the eye. The sky still
    // reflects at grazing incidence, with N.V clamped to zero.
    let m = tree.materials_3d.get_mut(material).unwrap();
    m.metallic = 1.0;
    m.albedo_color = RED;
    m.normal_scale = 6.0;
    let bias = 1.04 * (0.5 * 0.25 + 0.02875);
    assert_near(
        middle(&mut renderer, &mut tree),
        [byte(0.725), byte(bias - 0.029), byte(bias - 0.029)],
        "grazing metal",
    );
}

/// A bump faces the setting sun. Near the horizon its light falls to
/// four times the height of the sun on the unit sphere.
fn normal_map_horizon() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let id = tree
        .textures
        .create_linear(1, 1, vec![204, 128, 0, 255], false);
    let wall = square(&mut tree, bumped(id));
    add(&mut tree, wall);
    let light = add(&mut tree, sun(1.0));
    for (z, value) in [(-0.0001, 0.0), (0.0001, 0.0004), (0.05, 0.2), (0.6, 0.96)] {
        shine(&mut tree, light, vec3((1.0_f32 - z * z).sqrt(), 0.0, z));
        assert_near(middle(&mut renderer, &mut tree), [byte(value); 3], "sunset");
    }
}

fn material_channels() {
    use rge_core::TextureChannel::*;
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    add(&mut tree, sun(0.18));
    let node = square(&mut tree, Default::default());
    let id = add(&mut tree, node);
    let material = tree.active_material_3d(id, 0);
    let data = vec![138, 185, 224, 156];
    let color = tree.textures.create_rgba(1, 1, data.clone(), false);
    let linear = tree.textures.create_linear(1, 1, data, false);
    for (channel, value) in [
        (Red, 138.),
        (Green, 185.),
        (Blue, 224.),
        (Alpha, 156.),
        (Grayscale, (138. + 185. + 224.) / 3.),
    ] {
        for (metal, rough) in [
            (color, linear),
            (linear, color),
            (color, color),
            (TextureId(900), TextureId(901)),
        ] {
            let m = tree.materials_3d.get_mut(material).unwrap();
            m.metallic_texture = metal;
            m.metallic_texture_channel = channel;
            m.roughness_texture = rough;
            m.roughness_texture_channel = if metal == rough { Green } else { channel };
            m.metallic = 0.7;
            m.roughness = 0.9;
            m.albedo_color = Color::hex(0xe09050);
            let actual = middle(&mut renderer, &mut tree);
            let m = tree.materials_3d.get_mut(material).unwrap();
            m.metallic_texture = TextureId::WHITE;
            m.roughness_texture = TextureId::WHITE;
            if metal != TextureId(900) {
                m.metallic *= value / 255.;
                m.roughness *= if metal == rough { 185. } else { value } / 255.;
            }
            let expected = middle(&mut renderer, &mut tree);
            assert_near(
                actual,
                expected,
                &format!("{channel:?} {metal:?} {rough:?}"),
            );
        }
    }
}

fn material_mipmaps() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let light = add(&mut tree, sun(1.0));
    tree.directional_light_3d_mut(light).unwrap().light_specular = 0.0;
    // Only white contributes to the albedo. The metal channel averages both texels.
    let map = tree
        .textures
        .create_rgba(2, 1, vec![0, 0, 0, 0, 255, 255, 255, 255], false);
    let node = square(
        &mut tree,
        StandardMaterial3D {
            albedo_texture: map,
            metallic_texture: map,
            metallic_texture_channel: rge_core::TextureChannel::Blue,
            metallic: 1.0,
            uv1_scale: Vec3::splat(100.0),
            transparency: Transparency::AlphaScissor,
            ..Default::default()
        },
    );
    let id = add(&mut tree, node);
    let material = tree.active_material_3d(id, 0);
    assert_near(
        middle(&mut renderer, &mut tree),
        [187; 3],
        "half coverage survives",
    );
    tree.materials_3d
        .get_mut(material)
        .unwrap()
        .alpha_scissor_threshold = 0.51;
    assert_eq!(middle(&mut renderer, &mut tree), [0; 3]);
}

fn emission_mipmaps() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    add(&mut tree, sun(1.0));
    let node = square(
        &mut tree,
        StandardMaterial3D {
            metallic_specular: 0.0,
            emission: Color::WHITE,
            emission_operator: rge_core::EmissionOperator::Multiply,
            uv1_scale: Vec3::splat(100.0),
            ..Default::default()
        },
    );
    let id = add(&mut tree, node);
    let material = tree.active_material_3d(id, 0);
    // Only emission sees the transparent red. Try both orders of first use.
    for emission_first in [true, false] {
        let map = tree
            .textures
            .create_rgba(2, 1, vec![255, 0, 0, 0, 0, 0, 0, 255], false);
        let m = tree.materials_3d.get_mut(material).unwrap();
        m.emission_enabled = emission_first;
        m.emission_texture = map;
        m.albedo_color = if emission_first {
            Color::BLACK
        } else {
            Color::WHITE
        };
        m.albedo_texture = if emission_first {
            TextureId::WHITE
        } else {
            map
        };
        let expected = if emission_first { [188, 0, 0] } else { [0; 3] };
        assert_near(middle(&mut renderer, &mut tree), expected, "one use");
        let m = tree.materials_3d.get_mut(material).unwrap();
        m.albedo_color = Color::WHITE;
        m.albedo_texture = map;
        m.emission_enabled = true;
        assert_near(middle(&mut renderer, &mut tree), [188, 0, 0], "shared");
        tree.textures
            .update_rgba(map, 2, 1, vec![0, 255, 0, 0, 0, 0, 0, 255], false);
        assert_near(middle(&mut renderer, &mut tree), [0, 188, 0], "updated");
    }
}

fn material_emission() {
    use rge_core::EmissionOperator::*;
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let picture = tree.textures.create_rgba(1, 1, vec![128, 0, 255, 0], false);
    let node = square(
        &mut tree,
        StandardMaterial3D {
            emission: Color::rgb(1.0, 0.5, 0.0),
            emission_energy_multiplier: 0.5,
            ..Default::default()
        },
    );
    let id = add(&mut tree, node);
    let material = tree.active_material_3d(id, 0);
    for (operator, texture, enabled, expected) in [
        (Add, picture, false, [0; 3]),
        (Add, picture, true, [205, 92, 188]),
        (Multiply, picture, true, [92, 0, 0]),
        (Add, TextureId::WHITE, true, [188, 92, 0]),
        (Multiply, TextureId::WHITE, true, [188, 92, 0]),
        (Add, TextureId(100), true, [188, 92, 0]),
        (Multiply, TextureId(100), true, [188, 92, 0]),
    ] {
        let m = tree.materials_3d.get_mut(material).unwrap();
        m.emission_enabled = enabled;
        m.emission_texture = texture;
        m.emission_operator = operator;
        assert_near(
            middle(&mut renderer, &mut tree),
            expected,
            &format!("{operator:?} {texture:?}"),
        );
    }
}

fn material_scissor() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let map = tree
        .textures
        .create_rgba(1, 1, vec![255, 255, 255, 128], false);
    let material = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: map,
        transparency: Transparency::AlphaScissor,
        ..unshaded(RED.with_alpha(0.5))
    });
    let mesh = tree.meshes.add(ArrayMesh::new(vec![MeshSurface {
        vertices: vec![vec3(-1., -1., 1.), vec3(0., 1., 1.), vec3(1., -1., 1.)],
        colors: vec![Color::WHITE.with_alpha(0.5); 3],
        material,
        ..Default::default()
    }]));
    add(
        &mut tree,
        Node::mesh_instance_3d("Cutout", mesh).with_scale_3d(vec3(-1., 1., 1.)),
    );
    let behind = square(&mut tree, unshaded(BLUE));
    add(&mut tree, behind);
    for msaa in [Msaa::Disabled, Msaa::X4] {
        tree.msaa_3d = msaa;
        for (by_vertex, threshold, visible) in [
            (false, 0.25, true),
            (true, 0.25, false),
            (true, 0.125, true),
            (true, 0.127, false),
            (true, 0., true),
        ] {
            let m = tree.materials_3d.get_mut(material).unwrap();
            m.vertex_color_use_as_albedo = by_vertex;
            m.alpha_scissor_threshold = threshold;
            assert_eq!(
                middle(&mut renderer, &mut tree),
                if visible { [255, 0, 0] } else { [0, 0, 255] }
            );
        }
        let m = tree.materials_3d.get_mut(material).unwrap();
        m.albedo_texture = TextureId(100);
        m.vertex_color_use_as_albedo = false;
        m.alpha_scissor_threshold = 0.5;
        assert_eq!(middle(&mut renderer, &mut tree), [255, 0, 0], "equal");
        tree.materials_3d.get_mut(material).unwrap().albedo_texture = map;
    }
}

fn material_shadows() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    for source in [Source::Sun, Source::Spot, Source::Omni(Vec3::NEG_Z)] {
        let caster = StandardMaterial3D {
            transparency: Transparency::AlphaScissor,
            albedo_texture: TextureId(1),
            texture_filter: TextureFilter3D::NearestWithMipmaps,
            ..Default::default()
        };
        let mut tree = shadow_scene(source, Default::default(), caster, true);
        let room = tree.get_node("Room").unwrap();
        let plane = tree.node(room).unwrap().children()[2];
        tree.transform_3d_mut(plane).unwrap().scale.x *= -1.0;
        tree.mesh_instance_3d_mut(plane).unwrap().cast_shadow = ShadowCasting::ShadowsOnly;
        let x = if matches!(source, Source::Sun) {
            70
        } else {
            80
        };
        let mask = |a, b| vec![255, 255, 255, a, 255, 255, 255, b];
        let id = tree.textures.create_rgba(2, 1, mask(255, 0), false);
        assert_eq!(id, TextureId(1));
        let (mut list, uploads) = frame(&mut tree);
        shadow_views(&mut list);
        for crossing in [false, true] {
            if crossing {
                if !matches!(source, Source::Sun) {
                    break;
                }
                for view in &mut list.scene_3d.as_mut().unwrap().shadow_views {
                    view.projection = glam::camera::rh::proj::directx::orthographic(
                        -1.5, 1.5, -1.5, 1.5, 2.43, 6.0,
                    );
                }
            }
            let image = renderer.render_to_image(&list, uploads.clone()).unwrap();
            assert_eq!(pixel(&image, x + 3, 50), [0; 3]);
            assert!(pixel(&image, x - 3, 50)[0] > 150);
            shadow_image(&mut renderer, &list);
            assert_eq!(renderer.shadow_passes_3d(), 0);
            tree.textures.update_rgba(id, 2, 1, mask(0, 255), false);
            let image = renderer
                .render_to_image(&list, tree.textures.take_pending())
                .unwrap();
            assert_eq!(renderer.shadow_passes_3d(), 1);
            assert_eq!(pixel(&image, x - 3, 50), [0; 3]);
            assert!(pixel(&image, x + 3, 50)[0] > 150);
        }
    }
}

/// Two materials per mesh, one draw per surface even after a new texture arrives.
fn material_surfaces() {
    let Some((_guard, mut renderer)) = renderer(100, 100) else {
        return;
    };
    let mut tree = scene();
    let sun = add(&mut tree, sun(1.0));
    tree.directional_light_3d_mut(sun).unwrap().light_specular = 0.0;
    let packed = tree
        .textures
        .create_rgba(2, 2, [204, 128, 128, 255].repeat(4), false);
    let left = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: RED,
        transparency: Transparency::AlphaScissor,
        normal_enabled: true,
        normal_texture: packed,
        metallic: 1.0,
        metallic_texture: packed,
        metallic_texture_channel: rge_core::TextureChannel::Blue,
        roughness_texture: packed,
        roughness_texture_channel: rge_core::TextureChannel::Green,
        emission_enabled: true,
        emission_texture: TextureId(2),
        ..Default::default()
    });
    let right = tree.materials_3d.add(unshaded(BLUE));
    let half = |x, material| MeshSurface {
        vertices: vec![
            vec3(x, 0.5, 0.),
            vec3(x + 0.5, 0.5, 0.),
            vec3(x + 0.5, -0.5, 0.),
            vec3(x, -0.5, 0.),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        uvs: vec![Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y],
        material,
        ..Default::default()
    };
    let mesh = tree
        .meshes
        .add(ArrayMesh::new(vec![half(-0.5, left), half(0., right)]));
    for x in [-0.5, 0.5] {
        add(
            &mut tree,
            Node::mesh_instance_3d("Pair", mesh).with_position_3d(Vec3::X * x),
        );
    }
    for (green, shadows) in [(0, false), (164, false), (164, true)] {
        if shadows {
            tree.directional_shadow_size = 256;
            tree.directional_light_3d_mut(sun).unwrap().shadow_enabled = true;
            draw(&mut renderer, &mut tree);
            assert_eq!(renderer.shadow_passes_3d(), 1);
        } else if green > 0 {
            let id = tree
                .textures
                .create_rgba(1, 1, vec![0, green, 0, 255], false);
            assert_eq!(id, TextureId(2));
        }
        let image = draw(&mut renderer, &mut tree);
        assert_eq!((renderer.draw_calls(), renderer.meshes_drawn()), (2, 2));
        for x in [12, 62] {
            // Red 204 tilts the normal: N.L = 0.8. Blue 128 leaves 127/255 diffuse.
            assert_near(
                pixel(&image, x, 50),
                [byte(0.8 * 127. / 255.), green, 0],
                "packed",
            );
            assert_eq!(pixel(&image, x + 25, 50), [0, 0, 255]);
        }
    }
}

//! Small scenes for drawing paths that no example of the golden set shows, or
//! shows too faintly to compare.

use rge::prelude::*;
use rge::rge_core::{
    BlendMode, CanvasView, Image, LightMode, LineCap, LineJoint, Material, StretchAspect, StyleBox,
};
use rge::{AppConfig, ContentScale};

/// Colors that change with the place on the screen.
const SCREEN_COLORS: &str = "fn fragment(f: Fragment) -> vec4<f32> {
    return vec4(f.screen_uv.x, f.screen_uv.y, 0.4, f.color.a);
}";

pub fn plain() -> AppConfig {
    AppConfig::new("Golden scene")
}

/// 240 x 160, scaled up with black bars where the window has another shape.
pub fn letterboxed() -> AppConfig {
    plain().with_stretch(ContentScale::canvas_items(240.0, 160.0).with_aspect(StretchAspect::Keep))
}

/// Polygons, lines, soft shadows and every blend mode, on a light background.
pub fn shapes(tree: &mut SceneTree) {
    tree.clear_color = Color::hex(0xd8dee9);
    let star = (0..10u32)
        .map(|i| {
            let radius = if i.is_multiple_of(2) { 62.0 } else { 26.0 };
            Vec2::from_angle(i as f32 * std::f32::consts::TAU / 10.0) * radius
        })
        .collect();
    let zigzag = |x: f32, y: f32| {
        let at = |i: usize| {
            vec2(
                x + i as f32 * 38.0,
                y + if i.is_multiple_of(2) { 0.0 } else { 44.0 },
            )
        };
        (0..4).map(at).collect::<Vec<_>>()
    };
    let line = |name: &str, y: f32, color, joint, cap| {
        Node::line(name, zigzag(150.0, y), 13.0, Color::hex(color)).with_line(|l| {
            l.joint_mode = joint;
            l.begin_cap_mode = cap;
            l.end_cap_mode = cap;
        })
    };
    let ring = vec![
        vec2(300.0, 16.0),
        vec2(350.0, 28.0),
        vec2(338.0, 82.0),
        vec2(290.0, 70.0),
    ];
    let shadow = |blur, offset, alpha| {
        StyleBox::flat(Color::WHITE)
            .with_corner_radius(12.0)
            .with_shadow(blur, offset, Color::BLACK.with_alpha(alpha))
    };
    let panel = |name: &str, at, style: StyleBox| {
        Node::panel(name)
            .with_min_size(vec2(56.0, 44.0))
            .with_theme_override("panel", style)
            .with_position(at)
    };
    let root = tree.root();
    for node in [
        Node::polygon("Star", star, Color::hex(0xbf616a)).with_position(vec2(72.0, 76.0)),
        // See-through: triangles that overlap would show.
        Node::polygon(
            "Glass",
            vec![
                vec2(20.0, 20.0),
                vec2(120.0, 40.0),
                vec2(130.0, 140.0),
                vec2(70.0, 90.0),
                vec2(10.0, 130.0),
            ],
            Color::hex(0x5e81ac).with_alpha(0.5),
        ),
        line("Sharp", 20.0, 0x2e3440, LineJoint::Sharp, LineCap::None),
        line("Bevel", 56.0, 0xa3be8c, LineJoint::Bevel, LineCap::Box),
        line("Round", 92.0, 0xb48ead, LineJoint::Round, LineCap::Round),
        Node::line("Ring", ring, 9.0, Color::hex(0xd08770)).with_line(|l| l.closed = true),
        panel(
            "Hard",
            vec2(384.0, 20.0),
            shadow(6.0, vec2(8.0, 8.0), 0.9).with_border(3.0, Color::hex(0x5e81ac)),
        ),
        panel("Soft", vec2(384.0, 100.0), shadow(20.0, Vec2::ZERO, 0.8)),
    ] {
        tree.add_child(root, node);
    }

    // Stripes from dark to light, and the blend modes across them.
    for i in 0..6 {
        let shade = Color::rgb(0.12, 0.2, 0.3).lerp(Color::rgb(0.95, 0.85, 0.7), i as f32 / 5.0);
        let stripe = Node::rect(format!("Stripe{i}"), vec2(460.0, 22.0), shade);
        tree.add_child(
            root,
            stripe.with_position(vec2(10.0, 178.0 + i as f32 * 22.0)),
        );
    }
    use BlendMode as B;
    for (i, blend) in [B::Mix, B::Add, B::Sub, B::Mul, B::PremultAlpha]
        .into_iter()
        .enumerate()
    {
        let material = tree
            .materials
            .add(Material::canvas_item(blend, LightMode::Normal));
        let x = 20.0 + i as f32 * 90.0;
        let color = Color::rgba(0.8, 0.45, 0.25, 0.6);
        tree.add_child(
            root,
            Node::rect(format!("Blend{i}"), vec2(76.0, 60.0), color)
                .with_position(vec2(x, 184.0))
                .with_material(material),
        );
        tree.add_child(
            root,
            Node::circle(format!("BlendDot{i}"), 24.0, color)
                .with_position(vec2(x + 38.0, 276.0))
                .with_material(material),
        );
    }
}

/// Things that must find their place although the game area does not start in
/// the window's corner: clipped, lit, and drawn by `screen_uv`.
pub fn bars(tree: &mut SceneTree) {
    tree.clear_color = Color::hex(0x8fbcbb);
    let screen = tree.materials.add_shader(SCREEN_COLORS).expect("compiles");
    let screen = tree.materials.add(Material::shader(screen));
    let rows = (0..8).map(|i| {
        let color = Color::from_hsv(i as f32 / 8.0, 0.7, 0.9);
        Node::panel(format!("Row{i}"))
            .with_min_size(vec2(120.0, 17.0))
            .with_theme_override("panel", StyleBox::flat(color))
    });
    let list = Node::scroll_container("List", vec2(80.0, 60.0))
        .with_child(Node::vbox("Rows").with_children(rows));
    let root = tree.root();
    for node in [
        Node::canvas_modulate("Dusk", Color::rgb(0.55, 0.5, 0.65)),
        // Reaches out of the game area on both sides.
        Node::rect("Ground", vec2(400.0, 60.0), Color::hex(0xa3be8c))
            .with_position(vec2(-80.0, 100.0)),
        Node::circle("Ball", 26.0, Color::WHITE).with_position(vec2(232.0, 84.0)),
        Node::point_light("Lamp", 70.0, Color::hex(0xffd080)).with_position(vec2(60.0, 104.0)),
        Node::canvas_layer("Hud", 1).with_children([
            Node::rect("Screen", vec2(90.0, 50.0), Color::WHITE)
                .with_position(vec2(134.0, 98.0))
                .with_material(screen),
            list.with_position(vec2(14.0, 12.0)),
            Node::label("Title", "Letterbox", 18.0, Color::WHITE).with_position(vec2(120.0, 24.0)),
        ]),
    ] {
        tree.add_child(root, node);
    }
}

/// The scene of [`bars`] as a picture in this one, whose controls keep their
/// own colors, font and size.
pub fn scene_in_texture(tree: &mut SceneTree) {
    tree.clear_color = Color::hex(0x2e3440);
    let mut scene = SceneTree::new();
    bars(&mut scene);
    scene.set_window_size(vec2(240.0, 160.0), 1.0);
    scene.refresh();
    let size = vec2(330.0, 270.0);
    let texture = tree.textures.create_rgba(1, 1, vec![0; 4], true);
    tree.draw_scene(
        texture,
        &mut scene,
        CanvasView {
            size,
            scale: 1.0,
            center: vec2(110.0, 80.0),
            zoom: 1.7,
        },
    );
    let root = tree.root();
    for node in [
        Node::sprite("View", texture, size).with_position(vec2(175.0, 160.0)),
        Node::label("Caption", "Around the view", 16.0, Color::WHITE)
            .with_position(vec2(350.0, 40.0)),
        Node::button("Button", "Button", vec2(110.0, 32.0)).with_position(vec2(355.0, 80.0)),
        // Over a corner of the picture.
        Node::rect("Handle", vec2(24.0, 24.0), Color::hex(0xbf616a))
            .with_position(vec2(328.0, 283.0)),
    ] {
        tree.add_child(root, node);
    }
}

/// Light modes, a light with a shadow color, and flipped normal maps.
pub fn light_modes(tree: &mut SceneTree) {
    let root = tree.root();
    tree.clear_color = Color::hex(0x4c566a);
    let bumps = lit_texture(tree);
    let modes = [LightMode::Normal, LightMode::Unshaded, LightMode::LightOnly];
    for (i, mode) in modes.into_iter().enumerate() {
        let material = tree
            .materials
            .add(Material::canvas_item(BlendMode::Mix, mode));
        tree.add_child(
            root,
            Node::rect(format!("Mode{i}"), vec2(120.0, 90.0), Color::hex(0xe5c07b))
                .with_position(vec2(30.0 + i as f32 * 150.0, 24.0))
                .with_material(material),
        );
    }
    // The same bumps as they are, and flipped each way: always lit from the
    // same side.
    let flips = [
        [0.0, 0.0, 1.0, 1.0],
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 1.0, 0.0],
        [1.0, 1.0, 0.0, 0.0],
    ];
    for (i, uv) in flips.into_iter().enumerate() {
        tree.add_child(
            root,
            Node::sprite(format!("Bumps{i}"), bumps, vec2(96.0, 96.0))
                .with_position(vec2(72.0 + i as f32 * 112.0, 250.0))
                .with_uv_rect(uv),
        );
    }
    let block = [
        vec2(-14.0, -14.0),
        vec2(14.0, -14.0),
        vec2(14.0, 14.0),
        vec2(-14.0, 14.0),
    ];
    for node in [
        Node::rect("Wall", vec2(480.0, 60.0), Color::hex(0xd8dee9))
            .with_position(vec2(0.0, 128.0))
            .with_z_index(-1),
        Node::canvas_modulate("Night", Color::rgb(0.25, 0.25, 0.4)),
        Node::directional_light("Moon", Color::hex(0xa0c0ff), 0.6)
            .with_rotation(-0.9)
            .with_directional_light(|l| l.height = 0.3),
        Node::point_light("Lamp", 210.0, Color::hex(0xffe0b0))
            .with_position(vec2(240.0, 150.0))
            .with_light(|l| {
                l.energy = 1.3;
                l.height = 40.0;
                l.shadow_enabled = true;
                l.shadow_color = Color::hex(0x208050).with_alpha(0.9);
            }),
        Node::light_occluder("Left", block).with_position(vec2(160.0, 160.0)),
        Node::light_occluder("Right", block).with_position(vec2(320.0, 140.0)),
    ] {
        tree.add_child(root, node);
    }
}

/// A plain texture whose normal map is a slope with a dent, so that no flip of
/// it looks like the original.
fn lit_texture(tree: &mut SceneTree) -> TextureId {
    const SIZE: u32 = 32;
    let mut rgba = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let dent = vec2(x as f32, y as f32).distance(vec2(10.0, 10.0));
            let height = 60.0 + x as f32 * 3.0 + y as f32 * 2.0 - (9.0 - dent).max(0.0) * 6.0;
            rgba.extend_from_slice(&[height as u8, 0, 0, 255]);
        }
    }
    let mut normals = Image {
        width: SIZE,
        height: SIZE,
        rgba,
    };
    normals.bump_map_to_normal_map(20.0);
    let color = [220, 220, 220, 255].repeat((SIZE * SIZE) as usize);
    let texture = tree.textures.create_rgba(SIZE, SIZE, color, true);
    let normals = tree.textures.create_rgba(SIZE, SIZE, normals.rgba, true);
    tree.textures.set_normal_map(texture, Some(normals));
    texture
}

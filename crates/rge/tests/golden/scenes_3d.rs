//! Still scenes in 3D. `tests/golden.rs` draws them without a window, and
//! `examples/web_golden.rs` in a browser, which `tools/web_golden.mjs` compares
//! with the same PNGs.
//!
//! Two drivers have to agree on them, so textures have soft contrast (where a
//! hard edge falls is decided by the last bits), and what the nearest sampler
//! scales up has a whole number as its scale. The globe in material_maps
//! uses mipmaps to soften the pattern at its rim.

use rge::AppConfig;
use rge::prelude::*;
use rge::rge_core::{
    AmbientLightSource, BackgroundMode, CanvasView, ContentScale, CullMode3D, PlaneOrientation,
    Projection, ShadingMode, StretchAspect, StretchMode, TextureFilter3D, Transparency,
};

/// One of them, in a window of `size` pixels.
pub struct Scene3D {
    pub name: &'static str,
    pub config: fn() -> AppConfig,
    pub setup: fn(&mut SceneTree),
    pub size: (u32, u32),
}

/// All of them. `tools/web_golden.mjs` finds their names here.
pub const SCENES: [Scene3D; 10] = [
    Scene3D {
        name: "solids_3d",
        config: plain,
        setup: solids,
        size: (480, 320),
    },
    Scene3D {
        name: "bars_3d",
        config: letterboxed,
        setup: bars,
        size: (500, 320),
    },
    Scene3D {
        name: "viewport_3d",
        config: low_resolution,
        setup: viewport,
        size: (500, 360),
    },
    Scene3D {
        name: "picture_3d",
        config: plain,
        setup: picture,
        size: (400, 240),
    },
    Scene3D {
        name: "mipmaps_3d",
        config: plain,
        setup: mipmaps,
        size: (480, 320),
    },
    Scene3D {
        name: "bright_3d",
        config: plain,
        setup: bright,
        size: (480, 320),
    },
    Scene3D {
        name: "lamps_3d",
        config: plain,
        setup: lamps,
        size: (480, 320),
    },
    Scene3D {
        name: "shadows_3d",
        config: plain,
        setup: shadows,
        size: (480, 320),
    },
    Scene3D {
        name: "normal_maps_3d",
        config: plain,
        setup: normal_maps,
        size: (480, 320),
    },
    Scene3D {
        name: "material_maps_3d",
        config: plain,
        setup: material_maps,
        size: (480, 320),
    },
];

fn plain() -> AppConfig {
    AppConfig::new("Golden scene")
}

/// 240 x 160, twice as large in its window, with bars of 10 pixels at the sides.
fn letterboxed() -> AppConfig {
    plain().with_stretch(ContentScale::canvas_items(240.0, 160.0).with_aspect(StretchAspect::Keep))
}

/// 160 x 120, drawn in that size and then three times as large, with bars of 10
/// pixels at the sides.
fn low_resolution() -> AppConfig {
    plain().with_stretch(ContentScale {
        mode: StretchMode::Viewport,
        aspect: StretchAspect::Keep,
        ..ContentScale::canvas_items(160.0, 120.0)
    })
}

/// A camera at `from` that looks at `at`.
fn camera(tree: &mut SceneTree, fov: f32, from: Vec3, at: Vec3) -> NodeId {
    let camera = Camera3D {
        fov,
        ..Default::default()
    };
    let root = tree.root();
    let id = tree.add_child(
        root,
        Node::camera_3d("Camera", camera).with_position_3d(from),
    );
    assert!(tree.look_at_3d(id, at, Vec3::Y));
    id
}

fn sun(degrees: Vec3, color: u32, energy: f32) -> Node {
    let light = DirectionalLight3D {
        light_color: Color::hex(color),
        light_energy: energy,
        ..Default::default()
    };
    Node::directional_light_3d("Sun", light).with_rotation_degrees_3d(degrees)
}

fn environment(background: u32, ambient: u32) -> Node {
    let environment = Environment {
        background_mode: BackgroundMode::Color,
        background_color: Color::hex(background),
        ambient_light_source: AmbientLightSource::Color,
        ambient_light_color: Color::hex(ambient),
        ..Default::default()
    };
    Node::world_environment("World", environment)
}

fn colored(color: u32) -> StandardMaterial3D {
    StandardMaterial3D {
        albedo_color: Color::hex(color),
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

fn glass(color: Color) -> StandardMaterial3D {
    StandardMaterial3D {
        transparency: Transparency::Alpha,
        ..unshaded(color)
    }
}

/// Eight by eight fields in two colors that are close to each other, and the
/// first one (upper left) in a third color, so that a turned or mirrored picture
/// is another one.
fn checkers(tree: &mut SceneTree, colors: [u32; 3]) -> TextureId {
    fields(tree, 8, (8, 8), colors)
}

/// The same with so many columns and rows of fields of `field` pixels.
fn fields(
    tree: &mut SceneTree,
    field: u32,
    (columns, rows): (u32, u32),
    colors: [u32; 3],
) -> TextureId {
    let (width, height) = (columns * field, rows * field);
    let mut rgba = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (column, row) = (x / field, y / field);
            let color = match (column < 3 && row < 2, (column + row).is_multiple_of(2)) {
                (true, _) => colors[2],
                (_, true) => colors[0],
                (_, false) => colors[1],
            };
            rgba.extend_from_slice(&[(color >> 16) as u8, (color >> 8) as u8, color as u8, 255]);
        }
    }
    tree.textures.create_rgba(width, height, rgba, false)
}

/// Four sides and a bottom, each corner with a color. Its top is not over the
/// middle.
fn pyramid(material: Material3DId) -> ArrayMesh {
    let top = vec3(0.25, 0.9, 0.1);
    let base = [
        vec3(-0.5, 0.0, 0.5),
        vec3(0.5, 0.0, 0.5),
        vec3(0.5, 0.0, -0.5),
        vec3(-0.5, 0.0, -0.5),
    ];
    let colors = [0xe0a040, 0x50a0d0, 0x70c060, 0xc05080].map(Color::hex);
    let mut surface = MeshSurface {
        material,
        ..Default::default()
    };
    for i in 0..4 {
        let next = (i + 1) % 4;
        // Clockwise from outside.
        surface.vertices.extend([base[i], top, base[next]]);
        let light = Color::hex(0xf0f0e0);
        surface.colors.extend([colors[i], light, colors[next]]);
    }
    for i in [0, 1, 2, 0, 2, 3] {
        surface.vertices.push(base[i]);
        surface.colors.push(colors[i]);
    }
    ArrayMesh::new(vec![surface])
}

/// Every primitive and material, on a floor, with labels in front.
fn solids(tree: &mut SceneTree) {
    camera(tree, 43.0, vec3(0.6, 3.9, 7.4), vec3(0.1, 0.45, 0.2));
    let root = tree.root();
    for node in [
        sun(vec3(-48.0, 34.0, 0.0), 0xfff0d8, 0.9),
        environment(0x7f9fbf, 0x58606c),
    ] {
        tree.add_child(root, node);
    }
    let tiles = checkers(tree, [0x8f9a80, 0x7f8a74, 0x9a8a70]);
    let floor = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: tiles,
        texture_filter: TextureFilter3D::Linear,
        uv1_scale: vec3(2.0, 1.5, 1.0),
        uv1_offset: vec3(0.1, 0.0, 0.0),
        ..Default::default()
    });
    let picture = checkers(tree, [0xc8a078, 0xb08c68, 0x6888b0]);
    let crate_side = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: picture,
        texture_filter: TextureFilter3D::Linear,
        uv1_scale: vec3(3.0, 2.0, 1.0),
        ..Default::default()
    });
    let [red, green, blue, ochre] =
        [0xc06050, 0x60a070, 0x6078b8, 0xc0a050].map(|color| tree.materials_3d.add(colored(color)));
    let corners = tree.materials_3d.add(StandardMaterial3D {
        vertex_color_use_as_albedo: true,
        ..Default::default()
    });
    let lamp = tree.materials_3d.add(unshaded(Color::hex(0xffe9a0)));
    let sheet = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: picture,
        texture_filter: TextureFilter3D::Linear,
        cull_mode: CullMode3D::Disabled,
        ..Default::default()
    });
    let red_glass = tree
        .materials_3d
        .add(glass(Color::rgba(0.9, 0.3, 0.25, 0.5)));
    let blue_glass = tree
        .materials_3d
        .add(glass(Color::rgba(0.25, 0.4, 0.95, 0.5)));

    let plane = |size: Vec2, orientation, material| PlaneMesh {
        size,
        orientation,
        material,
        ..Default::default()
    };
    let ground = plane(vec2(9.0, 6.5), PlaneOrientation::FaceY, floor);
    let ground = tree.meshes.add(ground);
    let pane = plane(vec2(0.9, 1.3), PlaneOrientation::FaceZ, Material3DId::NONE);
    let pane = tree.meshes.add(pane);
    let flag = plane(vec2(1.0, 0.8), PlaneOrientation::FaceX, sheet);
    let flag = tree.meshes.add(flag);
    let cube = tree.meshes.add(BoxMesh {
        material: crate_side,
        ..Default::default()
    });
    let ball = tree.meshes.add(SphereMesh {
        material: red,
        ..Default::default()
    });
    let dome = tree.meshes.add(SphereMesh {
        height: 0.5,
        is_hemisphere: true,
        material: ochre,
        ..Default::default()
    });
    let can = tree.meshes.add(CylinderMesh {
        height: 1.0,
        material: green,
        ..Default::default()
    });
    let cone = tree.meshes.add(CylinderMesh {
        top_radius: 0.0,
        height: 1.0,
        material: ochre,
        ..Default::default()
    });
    let pill = tree.meshes.add(CapsuleMesh {
        radius: 0.35,
        height: 1.4,
        material: blue,
        ..Default::default()
    });
    let peak = tree.meshes.add(pyramid(corners));

    let show = |name: &str, mesh, at: Vec3, degrees: Vec3| {
        Node::mesh_instance_3d(name, mesh)
            .with_position_3d(at)
            .with_rotation_degrees_3d(degrees)
    };
    for node in [
        show("Floor", ground, vec3(0.0, 0.0, -0.4), Vec3::ZERO),
        // The rear row.
        show("Can", can, vec3(-3.1, 0.71, -1.5), vec3(18.0, 0.0, 33.0)),
        show("Cone", cone, vec3(-1.6, 0.5, -1.7), Vec3::ZERO),
        // Lies on its side, and is longer than it is high.
        show("Egg", ball, vec3(0.05, 0.45, -1.6), vec3(0.0, 24.0, 0.0))
            .with_scale_3d(vec3(1.7, 0.9, 0.6)),
        show("Pill", pill, vec3(1.7, 0.72, -1.6), vec3(12.0, 0.0, -21.0)),
        show("Dome", dome, vec3(-1.0, 0.0, 2.1), vec3(0.0, 0.0, 0.0)),
        // The middle one.
        show("Crate", cube, vec3(-2.5, 0.5, 0.4), vec3(0.0, 28.0, 0.0)),
        // The same in a mirror.
        show(
            "Mirrored",
            cube,
            vec3(2.55, 0.5, 0.4),
            vec3(0.0, -28.0, 0.0),
        )
        .with_scale_3d(vec3(-1.0, 1.0, 1.0)),
        show("Peak", peak, vec3(-0.85, 0.0, 0.5), vec3(0.0, 21.0, 0.0)),
        show("Lamp", ball, vec3(0.6, 1.75, -0.2), Vec3::ZERO)
            .with_scale_3d(Vec3::splat(0.45))
            .with_material_override(lamp),
        // Its back: the picture is seen from behind.
        show("Flag", flag, vec3(3.65, 1.2, 0.3), vec3(0.0, 117.0, 0.0)),
        // The nearer pane first.
        show("Red", pane, vec3(0.95, 0.67, 1.7), vec3(0.0, 11.0, 0.0))
            .with_material_override(red_glass),
        show("Blue", pane, vec3(0.45, 0.67, 1.0), vec3(0.0, 11.0, 0.0))
            .with_material_override(blue_glass),
        Node::canvas_layer("Hud", 1).with_children([
            Node::rect(
                "Panel",
                vec2(170.0, 44.0),
                Color::hex(0x202830).with_alpha(0.55),
            )
            .with_position(vec2(12.0, 10.0)),
            Node::label("Title", "Meshes in 3D", 18.0, Color::WHITE)
                .with_position(vec2(22.0, 20.0)),
            // Over things that stand there.
            Node::rect(
                "Stripe",
                vec2(480.0, 14.0),
                Color::hex(0xd8a040).with_alpha(0.5),
            )
            .with_position(vec2(0.0, 246.0)),
        ]),
    ] {
        tree.add_child(root, node);
    }
}

/// The game area ends before the window does, and nothing 3D may reach into the
/// bars.
fn bars(tree: &mut SceneTree) {
    tree.clear_color = Color::hex(0x5f7f9f);
    camera(tree, 60.0, vec3(0.0, 1.4, 4.0), vec3(0.0, 0.4, 0.0));
    let root = tree.root();
    let tiles = checkers(tree, [0xa09080, 0x908070, 0x807860]);
    let floor = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: tiles,
        texture_filter: TextureFilter3D::Linear,
        ..Default::default()
    });
    let green = tree.materials_3d.add(colored(0x70a868));
    let ground = tree.meshes.add(PlaneMesh {
        size: vec2(12.0, 7.0),
        material: floor,
        ..Default::default()
    });
    let ball = tree.meshes.add(SphereMesh {
        material: green,
        ..Default::default()
    });
    let mark = |name: &str, x: f32, y: f32, color: u32| {
        Node::rect(name, vec2(14.0, 8.0), Color::hex(color)).with_position(vec2(x, y))
    };
    for node in [
        // The light of the background, and a sun.
        Node::world_environment("World", Environment::default()),
        sun(vec3(-35.0, -40.0, 0.0), 0xffffff, 0.7),
        Node::mesh_instance_3d("Floor", ground),
        Node::mesh_instance_3d("Middle", ball).with_position_3d(vec3(0.0, 0.5, 0.0)),
        // Half of each is outside of what is seen.
        Node::mesh_instance_3d("Left", ball).with_position_3d(vec3(-3.4, 0.5, 0.0)),
        Node::mesh_instance_3d("Right", ball).with_position_3d(vec3(3.4, 0.5, 0.0)),
        Node::canvas_layer("Hud", 1).with_children([
            mark("TopLeft", 0.0, 0.0, 0xd0d070),
            mark("TopRight", 226.0, 0.0, 0xd07070),
            mark("BottomLeft", 0.0, 152.0, 0x70d0d0),
            mark("BottomRight", 226.0, 152.0, 0xd070d0),
        ]),
    ] {
        tree.add_child(root, node);
    }
}

/// Big pixels, in 3D and in 2D.
fn viewport(tree: &mut SceneTree) {
    camera(tree, 45.0, vec3(1.6, 1.8, 3.2), vec3(0.0, 0.3, 0.0));
    let root = tree.root();
    let picture = checkers(tree, [0xb0a090, 0x9c9080, 0x7090a0]);
    let side = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: picture,
        texture_filter: TextureFilter3D::Linear,
        uv1_scale: vec3(3.0, 2.0, 1.0),
        ..Default::default()
    });
    let cube = tree.meshes.add(BoxMesh {
        material: side,
        ..Default::default()
    });
    let ground = tree.meshes.add(PlaneMesh {
        size: vec2(6.0, 6.0),
        ..Default::default()
    });
    let grass = tree.materials_3d.add(colored(0x6f8f60));
    for node in [
        environment(0x304058, 0x707070),
        sun(vec3(-50.0, 60.0, 0.0), 0xffe8c0, 0.8),
        Node::mesh_instance_3d("Floor", ground).with_material_override(grass),
        Node::mesh_instance_3d("Crate", cube)
            .with_position_3d(vec3(0.0, 0.5, 0.0))
            .with_rotation_degrees_3d(vec3(0.0, 20.0, 0.0)),
        // Hangs on nothing.
        Node::mesh_instance_3d("Small", cube)
            .with_position_3d(vec3(-0.9, 1.2, -0.4))
            .with_rotation_degrees_3d(vec3(35.0, 10.0, 40.0))
            .with_scale_3d(Vec3::splat(0.5)),
        Node::circle("Dot", 9.0, Color::hex(0xe0a050)).with_position(vec2(140.0, 20.0)),
        Node::rect("Bar", vec2(50.0, 6.0), Color::hex(0xc05050)).with_position(vec2(5.0, 5.0)),
        Node::rect("Rest", vec2(20.0, 6.0), Color::BLACK.with_alpha(0.5))
            .with_position(vec2(55.0, 5.0)),
    ] {
        tree.add_child(root, node);
    }
}

/// A 3D scene as a picture on a sprite, on whole pixels, and on a box in a 3D
/// scene.
fn picture(tree: &mut SceneTree) {
    let mut other = SceneTree::new();
    other.clear_color = Color::hex(0x506880);
    camera(&mut other, 40.0, vec3(0.0, 1.2, 4.2), Vec3::ZERO);
    let side = other.materials_3d.add(colored(0xd09060));
    let cube = other.meshes.add(BoxMesh {
        material: side,
        ..Default::default()
    });
    let cone = other.meshes.add(CylinderMesh {
        top_radius: 0.0,
        height: 1.0,
        ..Default::default()
    });
    let root = other.root();
    for node in [
        Node::world_environment("World", Environment::default()),
        sun(vec3(-40.0, -30.0, 0.0), 0xffffff, 0.8),
        Node::mesh_instance_3d("Box", cube)
            .with_position_3d(vec3(-0.7, 0.0, 0.0))
            .with_rotation_degrees_3d(vec3(20.0, 30.0, 0.0)),
        Node::mesh_instance_3d("Cone", cone).with_position_3d(vec3(0.8, 0.1, 0.0)),
        Node::rect("Line", vec2(128.0, 5.0), Color::hex(0xe0e0c0)).with_position(vec2(0.0, 118.0)),
    ] {
        other.add_child(root, node);
    }
    other.refresh();
    let texture = tree.textures.create_rgba(1, 1, vec![0; 4], true);
    let size = vec2(128.0, 128.0);
    let view = CanvasView {
        size,
        scale: 1.0,
        center: size / 2.0,
        zoom: 1.0,
    };
    tree.draw_scene(texture, &mut other, view);

    // This scene has ids of its own, which are the same numbers.
    tree.clear_color = Color::hex(0x384038);
    let view = Camera3D {
        projection: Projection::Orthogonal,
        size: 2.4,
        ..Default::default()
    };
    let screen = tree.materials_3d.add(StandardMaterial3D {
        albedo_texture: texture,
        texture_filter: TextureFilter3D::Linear,
        uv1_scale: vec3(3.0, 2.0, 1.0),
        ..Default::default()
    });
    let monitor = tree.meshes.add(BoxMesh {
        size: Vec3::splat(1.1),
        material: screen,
        ..Default::default()
    });
    let root = tree.root();
    for node in [
        environment(0x384038, 0x606060),
        sun(vec3(-30.0, 25.0, 0.0), 0xffffff, 0.7),
        Node::camera_3d("Camera", view).with_position_3d(vec3(0.0, 0.0, 5.0)),
        Node::mesh_instance_3d("Monitor", monitor)
            .with_position_3d(vec3(0.95, 0.03, 0.0))
            .with_rotation_degrees_3d(vec3(24.0, -33.0, 0.0)),
        Node::sprite("Picture", texture, size).with_position(vec2(96.0, 120.0)),
        Node::label("Caption", "The same", 16.0, Color::WHITE).with_position(vec2(33.0, 24.0)),
    ] {
        tree.add_child(root, node);
    }
}

/// Two floors that reach to the horizon, the left one with crisp pixels, and
/// pictures behind each other. The sides of all textures are no powers of two.
///
/// How blurred a texture is on a floor differs from driver to driver, so those
/// there have very soft contrast. The pictures face the camera and are exactly a
/// half, a quarter and an eighth as large as their texture: there all agree. So
/// they do on the one that is twice as large.
fn mipmaps(tree: &mut SceneTree) {
    const FOV: f32 = 60.0;
    let eye = vec3(0.0, 1.7, 5.0);
    tree.clear_color = Color::hex(0x8fa8c0);
    camera(tree, FOV, eye, eye - Vec3::Z);
    let root = tree.root();
    let tiles = fields(tree, 20, (10, 6), [0xa29a86, 0x9a927e, 0xa29482]);
    // Its fields are not whole pixels in any of the smaller copies.
    let fine = fields(tree, 5, (40, 24), [0xe0d0a0, 0x705840, 0x4070b0]);
    let mut textured = |albedo_texture, texture_filter, uv: Vec2| {
        tree.materials_3d.add(StandardMaterial3D {
            albedo_texture,
            texture_filter,
            uv1_scale: uv.extend(1.0),
            ..unshaded(Color::WHITE)
        })
    };
    use TextureFilter3D::{LinearWithMipmaps, Nearest, NearestWithMipmaps};
    let crisp = textured(tiles, NearestWithMipmaps, vec2(100.0, 200.0));
    let smooth = textured(tiles, LinearWithMipmaps, vec2(100.0, 200.0));
    let picture = textured(fine, LinearWithMipmaps, Vec2::ONE);
    let crisp_picture = textured(fine, NearestWithMipmaps, Vec2::ONE);
    let near_picture = textured(fine, NearestWithMipmaps, Vec2::splat(0.5));
    let side = textured(tiles, Nearest, vec2(3.0, 2.0));
    if let Some(m) = tree.materials_3d.get_mut(side) {
        m.albedo_color = Color::hex(0xb0d8ff);
    }

    let half = tree.meshes.add(PlaneMesh {
        size: vec2(200.0, 400.0),
        ..Default::default()
    });
    let square = tree.meshes.add(PlaneMesh {
        size: Vec2::ONE,
        orientation: PlaneOrientation::FaceZ,
        ..Default::default()
    });
    let cube = tree.meshes.add(BoxMesh::default());
    // From the pixels that it covers to where it is, `depth` metres away.
    let place = |x: f32, y: f32, size: Vec2, depth: f32| {
        let pixel = depth * (FOV / 2.0).to_radians().tan() / 160.0;
        let middle = vec2(x, y) + size / 2.0 - vec2(240.0, 160.0);
        let at = eye + vec3(middle.x, -middle.y, 0.0) * pixel - Vec3::Z * depth;
        (at, (size * pixel).extend(1.0))
    };
    let show = |name: &str, mesh, material| {
        Node::mesh_instance_3d(name, mesh).with_material_override(material)
    };
    for node in [
        show("Left", half, crisp).with_position_3d(vec3(-100.0, 0.0, 0.0)),
        show("Right", half, smooth).with_position_3d(vec3(100.0, 0.0, 0.0)),
        show("Near", cube, side)
            .with_position_3d(vec3(-1.4, 0.5, 1.6))
            .with_rotation_degrees_3d(vec3(0.0, 25.0, 0.0)),
        // The same texture in 2D.
        Node::sprite("Fine", fine, vec2(200.0, 120.0)).with_position(vec2(360.0, 80.0)),
    ] {
        tree.add_child(root, node);
    }
    let mut hang = |material, x, y, size, depth| {
        let (at, size) = place(x, y, size, depth);
        let node = show("Picture", square, material).with_position_3d(at);
        tree.add_child(root, node.with_scale_3d(size));
    };
    hang(near_picture, 20.0, 20.0, vec2(200.0, 120.0), 3.0);
    for (material, x) in [(crisp_picture, 20.0), (picture, 260.0)] {
        hang(material, x, 160.0, vec2(100.0, 60.0), 4.0);
        hang(material, x + 110.0, 150.0, vec2(50.0, 30.0), 7.0);
        hang(material, x + 170.0, 145.0, vec2(25.0, 15.0), 12.0);
    }
}

/// Light brighter than white, with soft highlights: light boxes and dark balls
/// in a sun three times as strong as usual. Without glass, which a GPU without
/// float targets shows in another way here.
fn bright(tree: &mut SceneTree) {
    camera(tree, 40.0, vec3(0.0, 2.2, 6.0), vec3(0.0, 0.1, 0.0));
    let root = tree.root();
    tree.add_child(root, sun(vec3(-40.0, 38.0, 0.0), 0xfff4e0, 3.0));
    let world = tree.add_child(root, environment(0x506478, 0x606468));
    let environment = tree.environment_mut(world).expect("just added");
    environment.tonemap_mode = ToneMapper::Filmic;
    environment.tonemap_white = 6.0;
    let light = tree.materials_3d.add(colored(0xd0d0d0));
    let dark = tree.materials_3d.add(colored(0x404040));
    let cube = tree.meshes.add(BoxMesh {
        material: light,
        ..Default::default()
    });
    let ball = tree.meshes.add(SphereMesh {
        material: dark,
        ..Default::default()
    });
    for (i, x) in [-1.7, 0.0, 1.7].into_iter().enumerate() {
        let turn = vec3(0.0, 24.0 + 25.0 * i as f32, 9.0 * i as f32);
        let boxes = Node::mesh_instance_3d("Box", cube)
            .with_position_3d(vec3(x, 0.75, -0.8))
            .with_rotation_degrees_3d(turn);
        let balls =
            Node::mesh_instance_3d("Ball", ball).with_position_3d(vec3(x * 0.85, -0.55, 0.9));
        tree.add_child(root, boxes);
        tree.add_child(root, balls);
    }
}

/// Blue plastic and copper, from dull to polished. A warm bulb lights the
/// left end and a blue spot falls on the floor to the right.
fn lamps(tree: &mut SceneTree) {
    camera(tree, 36.0, vec3(0.0, 5.6, 7.2), vec3(0.0, 0.35, 0.0));
    let root = tree.root();
    tree.add_child(root, environment(0x202632, 0x65728a));
    tree.add_child(root, sun(vec3(-48.0, 24.0, 0.0), 0xfff5eb, 0.58));
    let slate = tree.materials_3d.add(colored(0x858795));
    let floor = tree.meshes.add(PlaneMesh {
        size: vec2(16.0, 12.0),
        material: slate,
        ..Default::default()
    });
    tree.add_child(root, Node::mesh_instance_3d("Floor", floor));

    let ball = tree.meshes.add(SphereMesh::default());
    for (row, metallic, color, z) in [
        ("Plastic", 0.0, 0x367db6, -1.05),
        ("Copper", 1.0, 0xe59868, 1.05),
    ] {
        for (i, roughness) in [1.0, 0.8, 0.6, 0.44].into_iter().enumerate() {
            let material = tree.materials_3d.add(StandardMaterial3D {
                metallic,
                roughness,
                ..colored(color)
            });
            let x = (i as f32 - 1.5) * 1.15;
            let node = Node::mesh_instance_3d(format!("{row}{i}"), ball)
                .with_material_override(material)
                .with_position_3d(vec3(x, 0.5, z));
            tree.add_child(root, node);
        }
    }

    let bulb = tree.materials_3d.add(StandardMaterial3D {
        emission_enabled: true,
        emission: Color::hex(0xffcf83),
        metallic_specular: 0.0,
        ..colored(0x000000)
    });
    let warm = OmniLight3D {
        light_color: Color::hex(0xff793b),
        light_energy: 2.5,
        omni_range: 4.8,
        ..Default::default()
    };
    let glow = Node::mesh_instance_3d("Bulb", ball)
        .with_material_override(bulb)
        .with_scale_3d(Vec3::splat(0.58));
    let lamp = Node::omni_light_3d("Warm", warm)
        .with_position_3d(vec3(-2.95, 1.25, 0.3))
        .with_child(glow);
    tree.add_child(root, lamp);

    let cool = SpotLight3D {
        light_color: Color::hex(0x48baff),
        light_energy: 6.0,
        spot_range: 5.0,
        spot_angle: 26.0,
        spot_angle_attenuation: 0.5,
        ..Default::default()
    };
    let spot = Node::spot_light_3d("Cool", cool)
        .with_position_3d(vec3(2.65, 2.8, 0.3))
        .with_rotation_degrees_3d(vec3(-90.0, 0.0, 0.0));
    tree.add_child(root, spot);
}

/// A long shadow from the sun and shorter ones from the two lamps.
fn shadows(tree: &mut SceneTree) {
    tree.directional_shadow_size = 1024;
    tree.positional_shadow_size = 1024;
    camera(tree, 38.0, vec3(0.0, 6.3, 7.8), vec3(0.0, 0.35, 0.0));
    let root = tree.root();
    tree.add_child(root, environment(0x2c3344, 0x656e82));
    // Its edges are out of view: one that falls between two rows of pixels
    // looks different with every driver.
    let floor = tree.meshes.add(PlaneMesh {
        size: vec2(40.0, 40.0),
        material: tree.materials_3d.add(colored(0xaaa6a2)),
        ..Default::default()
    });
    tree.add_child(root, Node::mesh_instance_3d("Floor", floor));
    let cube = tree.meshes.add(BoxMesh::default());
    let ball = tree.meshes.add(SphereMesh::default());
    for (i, (mesh, x, z, height, color)) in [
        (cube, -2.4, -0.85, 1.55, 0xc57c64),
        (ball, -1.55, 1.1, 1.2, 0x6b9cbb),
        (cube, 0.0, -0.15, 1.1, 0xd3b877),
        (ball, 1.8, -1.15, 1.4, 0x85b2a3),
        (cube, 2.45, 1.1, 1.3, 0xa68cae),
    ]
    .into_iter()
    .enumerate()
    {
        let width = if mesh == ball { height } else { 1.0 };
        let object = Node::mesh_instance_3d(format!("Object{i}"), mesh)
            .with_position_3d(vec3(x, height * 0.5, z))
            .with_scale_3d(vec3(width, height, width))
            .with_rotation_degrees_3d(vec3(0.0, 23.0, 0.0))
            .with_material_override(tree.materials_3d.add(colored(color)));
        tree.add_child(root, object);
    }
    let sun = DirectionalLight3D {
        light_energy: 0.52,
        shadow_enabled: true,
        shadow_blur: 1.6,
        directional_shadow_max_distance: 20.0,
        ..Default::default()
    };
    tree.add_child(
        root,
        Node::directional_light_3d("Sun", sun).with_rotation_degrees_3d(vec3(-42.0, 58.0, 0.0)),
    );
    let lamp = OmniLight3D {
        light_color: Color::hex(0xffb975),
        light_energy: 6.0,
        omni_range: 7.0,
        shadow_enabled: true,
        shadow_blur: 1.8,
        ..Default::default()
    };
    tree.add_child(
        root,
        Node::omni_light_3d("Lamp", lamp).with_position_3d(vec3(-1.0, 2.5, -1.0)),
    );
    let spot = SpotLight3D {
        light_color: Color::hex(0x79bcff),
        light_energy: 10.0,
        spot_range: 8.0,
        spot_angle: 48.0,
        shadow_enabled: true,
        shadow_blur: 2.0,
        ..Default::default()
    };
    let id = tree.add_child(
        root,
        Node::spot_light_3d("Spot", spot).with_position_3d(vec3(3.1, 3.0, -0.4)),
    );
    assert!(tree.look_at_3d(id, vec3(1.6, 0.0, 0.15), Vec3::Y));
}

/// One tile with rounded edges, repeated on flat and curved surfaces.
fn normal_maps(tree: &mut SceneTree) {
    let mut tile = rge::rge_core::Image {
        width: 32,
        height: 32,
        rgba: Vec::new(),
    };
    let bevel = |i: u32| {
        let t = i.min(32 - i).min(8) as f32 / 8.0;
        t * t * (3.0 - 2.0 * t)
    };
    for y in 0..32 {
        for x in 0..32 {
            let h = (255.0 * bevel(x) * bevel(y)).round() as u8;
            tile.rgba.extend([h, h, h, 255]);
        }
    }
    tile.bump_map_to_normal_map(2.6);
    let texture = tree.textures.create_rgba(32, 32, tile.rgba, false);
    let mut tiles = |color, u, v| {
        tree.materials_3d.add(StandardMaterial3D {
            normal_enabled: true,
            normal_texture: texture,
            uv1_scale: vec3(u, v, 1.0),
            texture_filter: TextureFilter3D::Linear,
            metallic_specular: 0.25,
            roughness: 0.8,
            ..colored(color)
        })
    };
    let floor = tree.meshes.add(PlaneMesh {
        size: vec2(16.0, 12.0),
        material: tiles(0x7597a3, 24.0, 18.0),
        ..Default::default()
    });
    let wall = tree.meshes.add(PlaneMesh {
        orientation: PlaneOrientation::FaceZ,
        size: vec2(16.0, 6.0),
        material: tiles(0xc7af8d, 20.0, 7.5),
        ..Default::default()
    });
    let ball = tree.meshes.add(SphereMesh {
        radius: 0.86,
        height: 1.72,
        material: tiles(0x64bfac, -10.0, 5.0),
        ..Default::default()
    });
    let cube = tree.meshes.add(BoxMesh {
        size: Vec3::splat(1.45),
        material: tiles(0xd17e53, 9.0, 6.0),
        ..Default::default()
    });
    camera(tree, 36.0, vec3(1.65, 2.95, 5.9), vec3(0.0, 0.8, -0.15));
    let lamp = OmniLight3D {
        light_color: Color::hex(0xffb67b),
        light_energy: 0.48,
        omni_attenuation: 0.0,
        omni_range: 4.2,
        ..Default::default()
    };
    for node in [
        environment(0x344759, 0x707992),
        sun(vec3(-39.0, -52.0, 0.0), 0xe0eeff, 0.68),
        Node::omni_light_3d("Lamp", lamp).with_position_3d(vec3(2.6, 2.05, 1.6)),
        Node::mesh_instance_3d("Floor", floor),
        Node::mesh_instance_3d("Wall", wall).with_position_3d(vec3(0.0, 3.0, -2.1)),
        Node::mesh_instance_3d("Ball", ball).with_position_3d(vec3(-1.16, 0.86, 0.18)),
        Node::mesh_instance_3d("Cube", cube)
            .with_position_3d(vec3(1.05, 0.725, -0.24))
            .with_rotation_degrees_3d(vec3(0.0, -17.0, 0.0)),
    ] {
        tree.add_child(tree.root(), node);
    }
}

/// A banded globe between two pierced metal screens. The one on the right
/// is a mirror image. The wall behind catches light through the holes.
fn material_maps(tree: &mut SceneTree) {
    use rge::{EmissionOperator, TextureChannel};
    let root = tree.root();
    tree.directional_shadow_size = 1024;
    let camera = Camera3D {
        projection: Projection::Orthogonal,
        size: 5.0,
        far: 16.0,
        ..Default::default()
    };
    tree.add_child(
        root,
        Node::camera_3d("Camera", camera).with_position_3d(Vec3::Z * 6.0),
    );
    tree.add_child(root, environment(0x344759, 0x838fa4));
    // A panel texel spans four shadow texels along each axis. The sun
    // offsets adjacent columns by one, keeping cuts clear of texel centers.
    let light = DirectionalLight3D {
        shadow_enabled: true,
        light_energy: 0.63,
        shadow_blur: 2.4,
        shadow_opacity: 0.75,
        directional_shadow_mode: DirectionalShadowMode::Orthogonal,
        directional_shadow_max_distance: 10.763,
        ..Default::default()
    };
    tree.add_child(
        root,
        Node::directional_light_3d("Sun", light)
            .with_rotation_degrees_3d(vec3(-28.02, -28.02, 0.0)),
    );
    let wall = tree.meshes.add(PlaneMesh {
        orientation: PlaneOrientation::FaceZ,
        size: Vec2::splat(10.0),
        material: tree.materials_3d.add(colored(0x748899)),
        ..Default::default()
    });
    tree.add_child(
        root,
        Node::mesh_instance_3d("Wall", wall).with_position_3d(-Vec3::Z),
    );

    let mut packed = Vec::new();
    let mut light = Vec::new();
    let mut screen = Vec::new();
    for y in 0i32..32 {
        for x in 0i32..32 {
            let d = (x - 15).abs() + (y - 15).abs();
            let rim = !(11..=14).contains(&d);
            let glow = if (11..=13).contains(&d) { 255 } else { 0 };
            packed.extend(if rim {
                [0, 232, 35, 255]
            } else {
                [0, 150, 235, 255]
            });
            light.extend([glow, glow, glow, 255]);
            let cut = d < 10 || (x < 7 && (y - 15).abs() > 8);
            screen.extend([255, 255, 255, if cut { 96 } else { 255 }]);
        }
    }
    let packed = tree.textures.create_rgba(32, 32, packed, false);
    let light = tree.textures.create_rgba(32, 32, light, false);
    let screen = tree.textures.create_rgba(32, 32, screen, false);
    let maps = StandardMaterial3D {
        metallic: 0.95,
        metallic_texture: packed,
        metallic_texture_channel: TextureChannel::Blue,
        roughness_texture: packed,
        roughness_texture_channel: TextureChannel::Green,
        emission_enabled: true,
        emission_texture: light,
        emission_operator: EmissionOperator::Multiply,
        emission: Color::hex(0xffad4c),
        emission_energy_multiplier: 0.58,
        ..colored(0xb47640)
    };
    // One texel covers exactly four by four pixels.
    let panel = tree.meshes.add(PlaneMesh {
        orientation: PlaneOrientation::FaceZ,
        size: vec2(2.0, 4.0),
        material: tree.materials_3d.add(StandardMaterial3D {
            albedo_texture: screen,
            transparency: Transparency::AlphaScissor,
            alpha_scissor_threshold: 0.62,
            texture_filter: TextureFilter3D::Nearest,
            uv1_scale: vec3(1.0, 2.0, 1.0),
            ..maps.clone()
        }),
        ..Default::default()
    });
    for side in [-1.0, 1.0] {
        tree.add_child(
            root,
            Node::mesh_instance_3d("Panel", panel)
                .with_position_3d(vec3(2.5 * side, 0.0, 0.0))
                .with_scale_3d(vec3(-side, 1.0, 1.0)),
        );
    }
    let globe = tree.meshes.add(SphereMesh {
        radius: 1.34,
        height: 2.68,
        material: tree.materials_3d.add(StandardMaterial3D {
            texture_filter: TextureFilter3D::LinearWithMipmaps,
            albedo_color: Color::hex(0x198f94),
            emission_operator: EmissionOperator::Add,
            emission: Color::hex(0x006771),
            emission_energy_multiplier: 0.32,
            uv1_scale: vec3(10.0, 5.0, 1.0),
            ..maps
        }),
        ..Default::default()
    });
    tree.add_child(
        root,
        Node::mesh_instance_3d("Globe", globe)
            .with_position_3d(Vec3::Z * 0.55)
            .with_rotation_degrees_3d(vec3(12.0, 4.0, -18.0)),
    );
}

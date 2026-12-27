//! `cargo run --example model_viewer -- FILE.glb` (or FILE.gltf).
//! Drag to turn the view and scroll to zoom. Without a file, try the little robot.

use std::path::Path;

use rge::prelude::*;

const FOV: f32 = 42.0;

struct Orbit {
    yaw: f32,
    pitch: f32,
    zoom: f32,
    last: Option<Vec2>,
}

impl Script for Orbit {
    fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
        let input = ctx.input();
        let mouse = input.mouse_position();
        if input.is_mouse_button_pressed(MouseButton::Left) {
            if let Some(last) = self.last.replace(mouse) {
                let delta = (mouse - last) * 0.007;
                self.yaw -= delta.x;
                self.pitch = (self.pitch + delta.y).clamp(0.02, 1.55);
            }
        } else {
            self.last = None;
        }
        let wheel = input.wheel_delta().y + input.wheel_pixel_delta().y / 60.0;
        self.zoom = (self.zoom * (-0.12 * wheel).exp()).clamp(0.35, 4.0);
        // Fit a sphere of radius one, also in a tall window.
        let size = ctx.tree.viewport_size().max(Vec2::ONE);
        let half = (FOV.to_radians() / 2.0).tan() * (size.x / size.y).min(1.0);
        let distance = 1.08 * self.zoom / half.atan().sin();
        let rotation = Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(-self.pitch);
        let camera = ctx.transform_3d_mut();
        camera.position = rotation * Vec3::Z * distance;
        camera.rotation = rotation;
    }
}

/// Include the corners of every mesh box after all parent transforms.
fn bounds(tree: &mut SceneTree, model: NodeId) -> Option<rge::Aabb> {
    let mut todo = vec![model];
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = -lo;
    while let Some(id) = todo.pop() {
        todo.extend_from_slice(tree.node(id)?.children());
        let Some(mesh) = tree.mesh_instance_3d(id).map(|m| m.mesh) else {
            continue;
        };
        let Some(aabb) = tree.meshes.aabb(mesh) else {
            continue;
        };
        let transform = tree.global_transform_3d(id);
        let (a, b) = (aabb.position, aabb.end());
        for x in [a.x, b.x] {
            for y in [a.y, b.y] {
                for z in [a.z, b.z] {
                    let point = transform.transform_point3(vec3(x, y, z));
                    lo = lo.min(point);
                    hi = hi.max(point);
                }
            }
        }
    }
    let size = hi - lo;
    (size.is_finite() && size.length() > 0.0).then(|| rge::Aabb::new(lo, size))
}

fn setup(tree: &mut SceneTree, file: Option<&Path>) -> Result<(), String> {
    let root = tree.root();
    let pivot = tree.add_child(root, Node::node3d("Pivot"));
    let model = match file {
        Some(path) => tree
            .load_gltf(pivot, path)
            .map_err(|e| format!("Cannot load model {e}"))?,
        None => robot(tree, pivot),
    };
    frame_model(tree, pivot, model)
}

fn frame_model(tree: &mut SceneTree, pivot: NodeId, model: NodeId) -> Result<(), String> {
    let root = tree.root();
    let aabb = bounds(tree, model).ok_or("The model has no mesh with a size.")?;
    // Keep the camera and the shadow map in the same range for every file.
    let scale = 2.0 / aabb.size.length();
    tree.set_transform_3d(
        pivot,
        Transform3D {
            position: -aabb.center() * scale,
            scale: Vec3::splat(scale),
            ..Default::default()
        },
    );
    let floor = tree.meshes.add(PlaneMesh {
        size: Vec2::splat(60.0),
        material: tree.materials_3d.add(StandardMaterial3D {
            albedo_color: Color::hex(0x8799aa),
            ..Default::default()
        }),
        ..Default::default()
    });
    let camera = Camera3D {
        fov: FOV,
        near: 0.015,
        far: 80.0,
        ..Default::default()
    };
    let controls = Orbit {
        yaw: 0.48,
        pitch: 0.28,
        zoom: 1.0,
        last: None,
    };
    let sun = DirectionalLight3D {
        shadow_enabled: true,
        directional_shadow_max_distance: 18.0,
        light_color: Color::hex(0xffefd8),
        light_energy: 0.95,
        ..Default::default()
    };
    let world = Environment {
        ambient_light_source: AmbientLightSource::Color,
        ambient_light_color: Color::hex(0xabbfd9),
        background_mode: BackgroundMode::Color,
        background_color: Color::hex(0x46576e),
        ..Default::default()
    };
    for node in [
        Node::camera_3d("Camera", camera).with_script(controls),
        // A model may have its own ground at the bottom of the box.
        Node::mesh_instance_3d("Floor", floor)
            .with_position_3d(Vec3::NEG_Y * (aabb.size.y * scale * 0.5 + 0.004)),
        Node::directional_light_3d("Sun", sun).with_rotation_degrees_3d(vec3(-51., -32., 0.)),
        Node::world_environment("World", world),
    ] {
        tree.add_child(root, node);
    }
    Ok(())
}

fn robot(tree: &mut SceneTree, parent: NodeId) -> NodeId {
    let model = tree.add_child(parent, Node::node3d("Robot"));
    let shell = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::hex(0xff9639),
        metallic: 0.28,
        roughness: 0.56,
        ..Default::default()
    });
    let joint = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::hex(0x273345),
        metallic: 0.55,
        roughness: 0.45,
        ..Default::default()
    });
    let light = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::hex(0x156878),
        emission_enabled: true,
        emission_texture: tree.textures.checkerboard(
            16,
            4,
            [111, 244, 255, 255],
            [68, 195, 237, 255],
        ),
        ..Default::default()
    });
    let cube = tree.meshes.add(BoxMesh::default());
    let ball = tree.meshes.add(SphereMesh::default());
    let mut part = |name, mesh, material, at, size| {
        tree.add_child(
            model,
            Node::mesh_instance_3d(name, mesh)
                .with_position_3d(at)
                .with_scale_3d(size)
                .with_material_override(material),
        );
    };
    part(
        "Head",
        cube,
        shell,
        vec3(0., 1.55, 0.),
        vec3(1.34, 0.76, 0.88),
    );
    part(
        "Visor",
        cube,
        joint,
        vec3(0., 1.55, 0.43),
        vec3(1.16, 0.54, 0.13),
    );
    part(
        "Body",
        cube,
        shell,
        vec3(0., 0.78, 0.),
        vec3(0.9, 0.58, 0.64),
    );
    part("Neck", ball, joint, vec3(0., 1.13, 0.), Vec3::splat(0.43));
    part(
        "Antenna",
        cube,
        joint,
        vec3(0.38, 2.05, 0.),
        vec3(0.045, 0.29, 0.045),
    );
    part(
        "Beacon",
        ball,
        light,
        vec3(0.38, 2.22, 0.),
        Vec3::splat(0.18),
    );
    for side in [-1.0_f32, 1.0] {
        let at = |x, y, z| vec3(side * x, y, z);
        part(
            "Eye",
            cube,
            light,
            at(0.28, 1.56, 0.5),
            vec3(0.15, 0.28, 0.04),
        );
        part(
            "Shoulder",
            ball,
            joint,
            at(0.57, 0.91, 0.),
            Vec3::splat(0.34),
        );
        part(
            "Arm",
            cube,
            shell,
            at(0.64, 0.63, 0.),
            vec3(0.25, 0.44, 0.34),
        );
        part(
            "Leg",
            cube,
            joint,
            at(0.26, 0.35, 0.),
            vec3(0.23, 0.39, 0.27),
        );
        part(
            "Boot",
            cube,
            shell,
            at(0.26, 0.115, 0.07),
            vec3(0.41, 0.23, 0.59),
        );
    }
    model
}

fn main() {
    let file = std::env::args_os().nth(1);
    let config = AppConfig::new("Model viewer | Drag to turn, scroll to zoom").with_size(1000, 720);
    if let Err(e) = rge::run(config, move |tree| {
        if let Err(message) = setup(tree, file.as_deref().map(Path::new)) {
            eprintln!("{message}");
            std::process::exit(1);
        }
    }) {
        eprintln!("Cannot start model viewer: {e}");
        std::process::exit(1);
    }
}

#[test]
fn robot_on_the_floor() {
    let mut tree = SceneTree::new();
    tree.set_window_size(vec2(500., 360.), 1.);
    setup(&mut tree, None).unwrap();
    tree.process_step(1. / 60.);
    let model = tree.get_node("Pivot").unwrap();
    let aabb = bounds(&mut tree, model).unwrap();
    assert!(aabb.center().length() < 1e-5);
    let floor = tree.get_node("Floor").unwrap();
    let gap = aabb.position.y - tree.global_position_3d(floor).y;
    assert!((gap - 0.004).abs() < 1e-5);
    let camera = tree.current_camera_3d().unwrap();
    let before = tree.global_position_3d(camera);
    let list = tree.draw_list();
    let scene = list.scene_3d.as_ref().unwrap();
    assert!(!scene.shadow_views.is_empty());
    let mut batches = rge::Batches3D::default();
    scene.world.batches(&scene.camera.frustum(), &mut batches);
    assert_eq!(batches.instances.len(), 17);
    tree.input.press(MouseButton::Left);
    tree.process_step(1. / 60.);
    tree.input.set_mouse_position(vec2(75., 42.));
    tree.input.scroll_wheel(Vec2::Y);
    tree.process_step(1. / 60.);
    let after = tree.global_position_3d(camera);
    assert!(after.length() < before.length());
    assert!(after.normalize().distance(before.normalize()) > 0.1);
}

#[test]
fn unreadable_model_names_the_file() {
    let mut tree = SceneTree::new();
    let error = setup(&mut tree, Some(Path::new("missing-model.glb"))).unwrap_err();
    assert!(error.contains("missing-model.glb"), "{error}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_models_own_ground_is_visible() {
    let mut renderer = match pollster::block_on(rge::Renderer::new_headless(480, 320, true)) {
        Ok(renderer) => renderer,
        Err(e) => {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "SKIPPED, nothing was drawn: {e}");
            return;
        }
    };
    for height in [0., 1.3] {
        let mut tree = SceneTree::new();
        tree.set_window_size(vec2(480., 320.), 1.);
        let pivot = tree.add_child(tree.root(), Node::node3d("Pivot"));
        let ground = tree.meshes.add(PlaneMesh {
            size: Vec2::splat(10.),
            material: tree.materials_3d.add(StandardMaterial3D {
                albedo_color: Color::hex(0xff0000),
                shading_mode: ShadingMode::Unshaded,
                ..Default::default()
            }),
            ..Default::default()
        });
        let model = tree.add_child(pivot, Node::mesh_instance_3d("Ground", ground));
        if height > 0. {
            let mesh = tree.meshes.add(BoxMesh::default());
            tree.add_child(
                model,
                Node::mesh_instance_3d("Box", mesh)
                    .with_scale_3d(vec3(1., height, 1.))
                    .with_position_3d(Vec3::Y * (height * 0.5)),
            );
        }
        frame_model(&mut tree, pivot, model).unwrap();
        tree.process_step(1. / 60.);
        let image = renderer
            .render_to_image(&tree.draw_list(), tree.textures.take_pending())
            .unwrap();
        let red = image
            .rgba
            .chunks_exact(4)
            .filter(|p| p[0] > 240 && p[1] < 10)
            .count();
        assert!(red > 9000, "height {height}: {red} red pixels");
    }
}

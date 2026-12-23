//! Camera3D: from the mouse into the 3D world and back, in windows of every
//! shape, and which camera is the current one.

use glam::Mat3;
use rge_core::prelude::*;
use rge_core::{ScaleMode, StretchAspect, StretchMode};

const DT: f32 = 1.0 / 60.0;

fn assert_near(a: Vec3, b: Vec3) {
    assert!(a.abs_diff_eq(b, 1e-3), "{a} is not {b}");
}

fn assert_near_2d(a: Vec2, b: Vec2, tolerance: f32, what: &str) {
    assert!(a.abs_diff_eq(b, tolerance), "{what}: {a} is not {b}");
}

fn orthogonal(size: f32) -> Camera3D {
    Camera3D {
        projection: Projection::Orthogonal,
        size,
        ..Camera3D::default()
    }
}

/// A camera at the origin that looks along -Z.
fn view(camera: Camera3D, x: f32, y: f32) -> CameraView3D {
    CameraView3D::new(&camera, Affine3::IDENTITY, vec2(x, y))
}

// The numbers in these tests were worked out by hand.

#[test]
fn a_ray_through_the_corner() {
    let v = view(Camera3D::default(), 1152.0, 648.0);
    assert_near(v.project_ray_origin(Vec2::ZERO), Vec3::ZERO);
    let corner = vec3(-0.73446, 0.41314, -0.53841);
    assert_near(v.project_ray_normal(Vec2::ZERO), corner);
    let middle = v.project_ray_normal(vec2(576.0, 324.0));
    assert_near(middle, Vec3::NEG_Z);
}

#[test]
fn keep_width_measures_from_left_to_right() {
    let camera = Camera3D {
        fov: 60.0,
        keep_aspect: KeepAspect::KeepWidth,
        ..Camera3D::default()
    };
    let v = view(camera, 720.0, 1280.0);
    let edge = v.project_ray_normal(vec2(720.0, 640.0));
    assert_near(edge, vec3(0.5, 0.0, -0.86603));
}

#[test]
fn orthogonal_rays_are_parallel() {
    let v = view(orthogonal(10.0), 1280.0, 720.0);
    let corner = vec2(1280.0, 0.0);
    assert_near(v.project_ray_origin(corner), vec3(8.8889, 5.0, -0.05));
    assert_near(v.project_ray_normal(corner), Vec3::NEG_Z);
    assert_near(v.project_position(corner, 7.0), vec3(8.8889, 5.0, -7.0));
}

#[test]
fn a_click_on_the_ground() {
    let mut tree = SceneTree::new();
    let camera = Node::camera_3d("Camera", Camera3D::default())
        .with_position_3d(vec3(0.0, 5.0, 10.0))
        .with_rotation_degrees_3d(vec3(-30.0, 0.0, 0.0));
    tree.add_child(tree.root(), camera);
    tree.set_viewport_size(vec2(1280.0, 720.0));
    let v = tree.current_camera_3d_view().unwrap();
    let mouse = vec2(960.0, 540.0);
    let (from, to) = (v.project_ray_origin(mouse), v.project_ray_normal(mouse));
    let hit = from + to * (-from.y / to.y);
    assert_near(hit, vec3(4.0977, 0.0, 5.9496));
    assert_near_2d(v.unproject_position(hit), mouse, 0.01, "back");
}

#[test]
fn behind_the_camera() {
    let v = view(Camera3D::default(), 1280.0, 720.0);
    let behind = vec3(1.0, 0.0, 3.0);
    assert!(v.is_position_behind(behind));
    let mirrored = vec2(483.6, 360.0);
    assert_near_2d(v.unproject_position(behind), mirrored, 0.05, "behind");
    // The near plane divides.
    assert!(!v.is_position_behind(vec3(1.0, 0.0, -0.06)));
    assert!(v.is_position_behind(vec3(1.0, 0.0, -0.04)));
    for depth_0 in [Vec3::ZERO, Vec3::X, Vec3::NEG_Y] {
        assert!(v.unproject_position(depth_0).is_finite());
        assert!(v.is_position_behind(depth_0));
    }
}

#[test]
fn black_bars_are_no_part_of_the_viewport() {
    let mut tree = SceneTree::new();
    let mut scale = ContentScale::canvas_items(1280.0, 720.0);
    scale.aspect = StretchAspect::Keep;
    tree.set_content_scale(scale);
    tree.set_window_size(vec2(1000.0, 1000.0), 1.0);
    let at = tree.window_to_viewport(vec2(500.0, 219.0));
    assert_near_2d(at, vec2(640.0, 0.0), 0.01, "the upper edge");
    let at = tree.window_to_viewport(vec2(500.0, 100.0));
    assert_near_2d(at, vec2(640.0, -152.5), 0.1, "above it");
}

/// Scales, mirrors, turns and skews.
fn hard_places() -> Vec<Vec<Transform3D>> {
    let scaled = |x, y, z| Transform3D {
        scale: vec3(x, y, z),
        ..Transform3D::from_position(vec3(1.0, 2.0, 3.0))
    };
    let turned = Transform3D::from_euler(vec3(-1.0, 0.5, 2.0), vec3(0.4, 1.1, -0.7));
    vec![
        vec![],
        vec![scaled(2.0, 1.0, 1.0)],
        vec![scaled(-1.0, 1.0, 1.0)],
        vec![turned],
        vec![scaled(3.0, 1.0, 0.5), turned],
        vec![scaled(-2.0, 1.0, 0.5), turned, scaled(1.0, -3.0, 1.0)],
    ]
}

fn camera_below(tree: &mut SceneTree, parents: &[Transform3D], camera: Camera3D) -> NodeId {
    let mut parent = tree.root();
    for t in parents {
        parent = tree.add_child(parent, Node::node3d("P").with_transform_3d(*t));
    }
    let own = Transform3D::from_euler(vec3(0.5, -1.0, 2.0), vec3(-0.3, 0.8, 0.1));
    let camera = Node::camera_3d("Camera", camera).with_transform_3d(own);
    tree.add_child(parent, camera)
}

#[test]
fn look_at_puts_the_target_into_the_middle() {
    for parents in hard_places() {
        for camera in [Camera3D::default(), orthogonal(3.0)] {
            let mut tree = SceneTree::new();
            tree.set_viewport_size(vec2(1280.0, 720.0));
            let id = camera_below(&mut tree, &parents, camera);
            for target in [vec3(5.0, 1.0, -7.0), vec3(-3.0, 9.0, 4.0)] {
                assert!(tree.look_at_3d(id, target, Vec3::Y));
                let v = tree.camera_3d_view(id).unwrap();
                let at = v.unproject_position(target);
                assert_near_2d(at, vec2(640.0, 360.0), 0.1, &format!("{parents:?}"));
                assert!(!v.is_position_behind(target));
                let middle = v.project_ray_normal(vec2(640.0, 360.0));
                assert_near(middle, tree.global_forward_3d(id));
            }
        }
    }
}

/// Of any place, the image has right angles, one size and is not mirrored.
#[test]
fn the_view_has_no_scale_and_no_skew() {
    for parents in hard_places() {
        let mut tree = SceneTree::new();
        let id = camera_below(&mut tree, &parents, Camera3D::default());
        let v = tree.camera_3d_view(id).unwrap();
        let m = Mat3::from_mat4(v.view_matrix());
        assert!((m * m.transpose()).abs_diff_eq(Mat3::IDENTITY, 1e-5));
        assert!((m.determinant() - 1.0).abs() < 1e-5);
        // It looks exactly along the -Z of the node, with its Y upright.
        assert_near(m * tree.global_forward_3d(id), Vec3::NEG_Z);
        let y = m * tree.global_transform_3d(id).transform_vector3(Vec3::Y);
        assert!(y.x.abs() < 1e-4 && y.y > 0.0, "{y}");
    }
}

/// Checks everything about one point of a view.
fn check_round_trip(v: &CameraView3D, mouse: Vec2, viewport: Vec2, what: &str) {
    let (from, to) = (v.project_ray_origin(mouse), v.project_ray_normal(mouse));
    assert!((to.length() - 1.0).abs() < 1e-5);
    for depth in [0.5, 3.0, 40.0] {
        let point = v.project_position(mouse, depth);
        assert!(!v.is_position_behind(point), "{what}");
        assert_near_2d(v.unproject_position(point), mouse, 0.01, what);
        // The point is on the ray.
        let along = (point - from).dot(to);
        let away = (from + to * along).distance(point);
        assert!(
            along > 0.0 && away < 1e-3 * depth.max(1.0),
            "{what}: {away}"
        );
        // The matrices, which the pictures will be drawn with, say the same.
        let clip = v.projection_matrix() * v.view_matrix() * point.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        let at = (vec2(ndc.x, -ndc.y) + Vec2::ONE) / 2.0 * viewport;
        assert_near_2d(at, mouse, 0.05, what);
        assert!(ndc.z > 0.0 && ndc.z < 1.0, "{what}: {ndc}");
    }
}

#[test]
fn the_mouse_goes_into_the_world_and_back_in_every_window() {
    let modes = [
        StretchMode::Disabled,
        StretchMode::CanvasItems,
        StretchMode::Viewport,
    ];
    let aspects = [
        StretchAspect::Ignore,
        StretchAspect::Keep,
        StretchAspect::KeepWidth,
        StretchAspect::KeepHeight,
        StretchAspect::Expand,
    ];
    let mut cameras = Vec::new();
    for keep_aspect in [KeepAspect::KeepWidth, KeepAspect::KeepHeight] {
        for c in [Camera3D::default(), orthogonal(6.0)] {
            cameras.push(Camera3D { keep_aspect, ..c });
        }
    }
    let mut tree = SceneTree::new();
    let id = camera_below(&mut tree, &hard_places()[4], Camera3D::default());
    let mut count = 0;
    for mode in modes {
        for aspect in aspects {
            for scale_mode in [ScaleMode::Fractional, ScaleMode::Integer] {
                for factor in [1.0, 1.5] {
                    tree.set_content_scale(ContentScale {
                        mode,
                        aspect,
                        base_size: vec2(640.0, 360.0),
                        factor,
                        scale_mode,
                    });
                    for window in [vec2(1600.0, 700.0), vec2(700.0, 1500.0)] {
                        for dpi in [1.0, 2.0] {
                            for safe in [false, true] {
                                let area = Rect2::new(vec2(50.0, 40.0), window - 100.0);
                                tree.set_window_safe_area(safe.then_some(area));
                                tree.set_window_size(window, dpi);
                                for camera in &cameras {
                                    *tree.camera_3d_mut(id).unwrap() = camera.clone();
                                    check_window(&mut tree, id, window);
                                    count += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(count, 3 * 5 * 2 * 2 * 2 * 2 * 2 * 4);
}

fn check_window(tree: &mut SceneTree, id: NodeId, window: Vec2) {
    let what = format!(
        "{:?} in {window} with {:?}",
        tree.content_scale(),
        tree.camera_3d(id).unwrap()
    );
    let v = tree.camera_3d_view(id).unwrap();
    for part in [vec2(0.1, 0.2), vec2(0.5, 0.5), vec2(0.9, 0.7)] {
        tree.set_mouse_window_position(window * part);
        let mouse = tree.input.mouse_position();
        check_round_trip(&v, mouse, tree.viewport_size(), &what);
    }
    // A square that faces the camera is one on the screen, unless the game asks
    // for a picture of the base size that is then pulled into shape.
    let scale = tree.content_scale();
    if scale.mode == StretchMode::Viewport && scale.aspect == StretchAspect::Ignore {
        return;
    }
    let middle = tree.viewport_size() / 2.0;
    let center = v.project_position(middle, 5.0);
    let axes = Mat3::from_mat4(v.view_matrix()).transpose();
    let on_screen = |at: Vec3| tree.stretch().viewport_to_window(v.unproject_position(at));
    let right = on_screen(center + axes.x_axis) - on_screen(center);
    let up = on_screen(center + axes.y_axis) - on_screen(center);
    assert!(right.x > 0.0 && up.y < 0.0, "{what}");
    assert!(right.y.abs() < 0.1 && up.x.abs() < 0.1, "{what}");
    // Whole pixels of the drawn area leave a small difference.
    let ratio = right.x / -up.y;
    assert!((ratio - 1.0).abs() < 0.01, "{what}: {ratio}");
}

#[test]
fn depth_is_0_at_near_and_1_at_far() {
    for camera in [Camera3D::default(), orthogonal(4.0)] {
        let camera = Camera3D {
            near: 0.5,
            far: 100.0,
            ..camera
        };
        let v = view(camera, 1280.0, 720.0);
        for (at, expected) in [(0.5, 0.0), (100.0, 1.0)] {
            let clip = v.projection_matrix() * vec3(0.0, 0.0, -at).extend(1.0);
            let depth = clip.z / clip.w;
            assert!((depth - expected).abs() < 1e-5, "{depth} at {at}");
        }
    }
}

#[test]
fn numbers_that_cannot_be_used_are_corrected() {
    let nan = f32::NAN;
    let bad = |fov, size, near, far| Camera3D {
        fov,
        size,
        near,
        far,
        ..Camera3D::default()
    };
    let cameras = [
        bad(0.0, 0.0, 0.0, 0.0),
        bad(180.0, -1.0, -5.0, -10.0),
        bad(nan, nan, nan, nan),
        bad(75.0, 1.0, 5000.0, 4000.0),
        bad(f32::INFINITY, f32::INFINITY, f32::INFINITY, f32::INFINITY),
    ];
    for camera in cameras {
        for projection in [Projection::Perspective, Projection::Orthogonal] {
            let camera = Camera3D {
                projection,
                ..camera.clone()
            };
            let sizes = [vec2(1280.0, 720.0), Vec2::ZERO, vec2(nan, 5.0)];
            for viewport in sizes {
                let v = CameraView3D::new(&camera, Affine3::IDENTITY, viewport);
                assert!(v.projection_matrix().is_finite(), "{camera:?} {viewport}");
                assert!(v.project_position(Vec2::ZERO, 1.0).is_finite());
                assert!(v.unproject_position(vec3(0.0, 1.0, -2.0)).is_finite());
            }
        }
    }
    let same = |a: Camera3D, b: Camera3D| assert_eq!(view(a, 9.0, 5.0), view(b, 9.0, 5.0));
    same(cameras_with_fov(0.5), cameras_with_fov(1.0));
    same(cameras_with_fov(500.0), cameras_with_fov(179.0));
    same(cameras_with_fov(nan), cameras_with_fov(75.0));
    // A place that is no place: straight ahead.
    let flat = Affine3::from_scale(Vec3::ZERO);
    let v = CameraView3D::new(&Camera3D::default(), flat, vec2(9.0, 5.0));
    assert_eq!(v, view(Camera3D::default(), 9.0, 5.0));
    // Nor is this a shape.
    for aspect in [0.0, -1.0, nan, f32::INFINITY] {
        assert_eq!(v.clone().with_aspect(aspect), v);
    }
}

fn cameras_with_fov(fov: f32) -> Camera3D {
    Camera3D {
        fov,
        ..Camera3D::default()
    }
}

#[test]
fn which_camera_is_current() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    assert_eq!(tree.current_camera_3d(), None);
    assert_eq!(tree.current_camera_3d_view(), None);
    let camera = |current| {
        let camera = Camera3D {
            current,
            ..Camera3D::default()
        };
        Node::camera_3d("Camera", camera)
    };
    // The only one, and the first of two, need not say so.
    let holder = tree.add_child(root, Node::node3d("Holder"));
    let a = tree.add_child(root, camera(false));
    assert_eq!(tree.current_camera_3d(), Some(a));
    let first = tree.add_child(holder, camera(false));
    assert_eq!(tree.current_camera_3d(), Some(first));
    let b = tree.add_child(root, camera(true));
    let c = tree.add_child(root, camera(true));
    assert_eq!(tree.current_camera_3d(), Some(b));
    tree.move_child(c, 0);
    assert_eq!(tree.current_camera_3d(), Some(c));
    tree.reparent(c, a);
    assert_eq!(tree.current_camera_3d(), Some(c));
    tree.reparent(c, root);
    assert_eq!(tree.current_camera_3d(), Some(b));
    tree.make_camera_3d_current(a);
    let current = [a, b, c, first].map(|id| tree.camera_3d(id).unwrap().current);
    assert_eq!(current, [true, false, false, false]);
    assert_eq!(tree.current_camera_3d(), Some(a));
    // Not a camera: nothing changes.
    tree.make_camera_3d_current(holder);
    assert_eq!(tree.current_camera_3d(), Some(a));
    assert!(tree.camera_3d(holder).is_none());
    assert!(tree.camera_3d_view(holder).is_none());
    // A camera for 2D is another thing.
    assert_eq!(tree.current_camera(), None);
    tree.queue_free(a);
    tree.process_step(DT);
    assert_eq!(tree.current_camera_3d(), Some(first));
    tree.make_camera_3d_current(a);
    assert_eq!(tree.camera_3d(a), None);
    assert_eq!(tree.current_camera_3d(), Some(first));
}

/// The view is that of this moment, before any update.
#[test]
fn the_view_follows_the_camera_at_once() {
    let mut tree = SceneTree::new();
    let cart = tree.add_child(tree.root(), Node::node3d("Cart"));
    let id = tree.add_child(cart, Node::camera_3d("Camera", Camera3D::default()));
    tree.process_step(DT);
    let middle = tree.viewport_size() / 2.0;
    tree.transform_3d_mut(cart).unwrap().position.x = 3.0;
    let v = tree.camera_3d_view(id).unwrap();
    assert_near(v.project_position(middle, 2.0), vec3(3.0, 0.0, -2.0));
    tree.camera_3d_mut(id).unwrap().projection = Projection::Orthogonal;
    let v = tree.camera_3d_view(id).unwrap();
    assert_near(v.project_ray_origin(middle), vec3(3.0, 0.0, -0.05));
}

#[test]
fn a_health_bar_in_a_layer_that_follows_the_safe_area() {
    let mut tree = SceneTree::new();
    tree.set_window_size(vec2(800.0, 400.0), 1.0);
    tree.set_window_safe_area(Some(Rect2::new(vec2(44.0, 10.0), vec2(712.0, 370.0))));
    let root = tree.root();
    tree.add_child(root, Node::camera_3d("Camera", Camera3D::default()));
    // A 2D camera must not matter.
    let camera = Node::camera("Camera2D").with_position(vec2(500.0, 500.0));
    tree.add_child(root, camera);
    let head = vec3(0.5, 0.25, -3.0);
    let at = tree
        .current_camera_3d_view()
        .unwrap()
        .unproject_position(head);
    for (follows, corner) in [
        (false, Vec2::ZERO),
        (true, tree.viewport_safe_area().position),
    ] {
        assert_eq!(follows, corner != Vec2::ZERO);
        let layer = Node::canvas_layer("Hud", 1).with_follow_safe_area(follows);
        let layer = tree.add_child(root, layer);
        let bar = tree.add_child(layer, Node::node2d("Bar").with_position(at - corner));
        tree.process_step(DT);
        let global = tree.node(bar).unwrap().global_position();
        assert_near_2d(global, at, 1e-3, "on the screen");
    }
}

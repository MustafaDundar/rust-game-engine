//! The vertices of meshes: counts, sizes, normals, UV and the way that
//! triangles go around, as in Godot.

use rge_core::prelude::*;
use rge_core::{Aabb, MeshData, PlaneOrientation, SurfaceData};

fn data(mesh: impl Into<Mesh>) -> SurfaceData {
    let mut data = MeshData::build(&mesh.into());
    assert_eq!(data.surfaces.len(), 1);
    data.surfaces.remove(0)
}

fn near(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-5
}

/// What holds for every surface.
fn check(s: &SurfaceData, name: &str) {
    let count = s.vertices.len();
    let lists = [s.normals.len(), s.uvs.len(), s.colors.len()];
    assert_eq!(lists, [count; 3], "{name}");
    assert!(s.indices.len().is_multiple_of(3), "{name}");
    assert!(s.indices.iter().all(|&i| (i as usize) < count), "{name}");
    for (i, n) in s.normals.iter().enumerate() {
        let length = n.length();
        assert!((length - 1.0).abs() < 1e-5, "{name}: normal {i} is {n}");
    }
    assert!(s.vertices.iter().all(|v| v.is_finite()), "{name}");
    let in_picture = |uv: &Vec2| uv.clamp(Vec2::ZERO, Vec2::ONE).distance(*uv) < 1e-6;
    assert!(s.uvs.iter().all(in_picture), "{name}");
}

/// Each triangle with an area is clockwise from outside, which is where the
/// normals point and, for solids around the origin, away from `inside`.
fn check_winding(s: &SurfaceData, inside: Option<Vec3>, name: &str) {
    let mut seen = 0;
    let least = s.aabb.size.length_squared() * 1e-9;
    for t in s.indices.chunks(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| s.vertices[i as usize]);
        let cross = (b - a).cross(c - a);
        if cross.length() <= least {
            continue;
        }
        seen += 1;
        let normal: Vec3 = t.iter().map(|&i| s.normals[i as usize]).sum();
        assert!(cross.dot(normal) < 0.0, "{name}: {a} {b} {c}, {normal}");
        if let Some(inside) = inside {
            let out = (a + b + c) / 3.0 - inside;
            assert!(cross.dot(out) < 0.0, "{name}: {a} {b} {c}");
        }
    }
    assert!(seen > 0, "{name}");
}

#[test]
fn defaults_are_those_of_godot() {
    let whole = |s: Vec3| Aabb::new(s * -0.5, s);
    let cases: [(&str, Mesh, usize, usize, Aabb); 5] = [
        ("box", BoxMesh::default().into(), 24, 12, whole(Vec3::ONE)),
        (
            "sphere",
            SphereMesh::default().into(),
            2210,
            4224,
            // With 32 rings none is at the equator.
            whole(vec3(1.0, 1.0, 1.0) * (vec3(1.0, 0.0, 1.0) * equator(33) + Vec3::Y)),
        ),
        (
            "plane",
            PlaneMesh::default().into(),
            4,
            2,
            whole(vec3(2.0, 0.0, 2.0)),
        ),
        (
            "cylinder",
            CylinderMesh::default().into(),
            522,
            768,
            whole(vec3(1.0, 2.0, 1.0)),
        ),
        (
            "capsule",
            CapsuleMesh::default().into(),
            1950,
            3456,
            whole(vec3(1.0, 2.0, 1.0)),
        ),
    ];
    for (name, mesh, vertices, triangles, aabb) in cases {
        let s = data(mesh);
        check(&s, name);
        check_winding(&s, (name != "plane").then_some(Vec3::ZERO), name);
        let counts = (s.vertices.len(), s.indices.len() / 3);
        assert_eq!(counts, (vertices, triangles), "{name}");
        if name == "sphere" {
            assert!(near(s.aabb.size, aabb.size), "{:?}", s.aabb);
            assert_eq!(s.aabb.size.y, 1.0);
            assert!(near(s.aabb.position, aabb.position));
        } else {
            assert_eq!(s.aabb, aabb, "{name}");
        }
        assert!(s.colors.iter().all(|c| *c == Color::WHITE));
    }
}

/// How wide the widest ring of a sphere is with this odd number of rows between
/// the poles, as part of its diameter.
fn equator(rows: u32) -> f32 {
    ((rows / 2) as f32 / rows as f32 * std::f32::consts::PI).sin()
}

#[test]
fn all_shapes_are_clockwise_from_outside() {
    let sphere = |rings, height, is_hemisphere| SphereMesh {
        radius: 1.5,
        height,
        radial_segments: 5,
        rings,
        is_hemisphere,
        ..Default::default()
    };
    let cylinder = |top_radius, bottom_radius, height, rings| CylinderMesh {
        top_radius,
        bottom_radius,
        height,
        radial_segments: 5,
        rings,
        ..Default::default()
    };
    let capsule = |height, rings| CapsuleMesh {
        radius: 0.5,
        height,
        radial_segments: 5,
        rings,
        ..Default::default()
    };
    let cut = BoxMesh {
        size: vec3(1.0, 2.0, 3.0),
        subdivide_width: 1,
        subdivide_height: 2,
        subdivide_depth: 3,
        ..Default::default()
    };
    // Inside a hemisphere, not on its floor.
    let above = vec3(0.0, 0.1, 0.0);
    let cases: [(&str, Mesh, Vec3); 16] = [
        ("cut box", cut.into(), Vec3::ZERO),
        ("sphere", sphere(1, 3.0, false).into(), Vec3::ZERO),
        ("sphere, 0 rings", sphere(0, 3.0, false).into(), Vec3::ZERO),
        ("high sphere", sphere(6, 9.0, false).into(), Vec3::ZERO),
        ("flat sphere", sphere(7, 0.5, false).into(), Vec3::ZERO),
        ("hemisphere, even", sphere(4, 1.5, true).into(), above),
        ("hemisphere, odd", sphere(5, 1.5, true).into(), above),
        ("hemisphere, 1", sphere(1, 4.0, true).into(), above),
        ("cylinder", cylinder(1.0, 1.0, 2.0, 0).into(), Vec3::ZERO),
        ("cone", cylinder(0.0, 1.0, 2.0, 0).into(), Vec3::ZERO),
        ("funnel", cylinder(1.0, 0.0, 2.0, 3).into(), Vec3::ZERO),
        ("bucket", cylinder(1.0, 0.7, 1.0, 1).into(), Vec3::ZERO),
        ("capsule", capsule(2.0, 0).into(), Vec3::ZERO),
        ("capsule, rings", capsule(3.0, 5).into(), Vec3::ZERO),
        ("ball", capsule(1.0, 3).into(), Vec3::ZERO),
        ("low capsule", capsule(0.2, 3).into(), Vec3::ZERO),
    ];
    for (name, mesh, inside) in cases {
        let s = data(mesh);
        check(&s, name);
        check_winding(&s, Some(inside), name);
    }
    use PlaneOrientation::{FaceX, FaceY, FaceZ};
    for (orientation, normal) in [(FaceX, Vec3::X), (FaceY, Vec3::Y), (FaceZ, Vec3::Z)] {
        let s = data(PlaneMesh {
            subdivide_width: 2,
            subdivide_depth: 1,
            orientation,
            ..Default::default()
        });
        check(&s, "plane");
        check_winding(&s, None, "plane");
        assert_eq!((s.vertices.len(), s.indices.len()), (12, 36));
        assert!(s.normals.iter().all(|n| *n == normal));
        assert!(s.vertices.iter().all(|v| v.dot(normal) == 0.0));
    }
}

#[test]
fn sizes_count_as_in_godot() {
    let size = |mesh: Mesh| data(mesh).aabb;
    let b = BoxMesh {
        size: vec3(1.0, 2.0, 3.0),
        ..Default::default()
    };
    assert_eq!(size(b.into()).size, vec3(1.0, 2.0, 3.0));
    let hemisphere = SphereMesh {
        radius: 2.0,
        height: 3.0,
        is_hemisphere: true,
        rings: 31,
        ..Default::default()
    };
    let aabb = size(hemisphere.into());
    assert_eq!(aabb.position, vec3(-2.0, 0.0, -2.0));
    assert_eq!(aabb.size, vec3(4.0, 3.0, 4.0));
    // Lower than its two ends.
    let low = CapsuleMesh {
        radius: 1.0,
        height: 0.5,
        ..Default::default()
    };
    assert_eq!(size(low.into()).size, Vec3::splat(2.0));
    let plane = PlaneMesh {
        size: vec2(4.0, 6.0),
        center_offset: vec3(1.0, 2.0, 3.0),
        orientation: PlaneOrientation::FaceX,
        ..Default::default()
    };
    let aabb = size(plane.into());
    assert_eq!(aabb.center(), vec3(1.0, 2.0, 3.0));
    assert_eq!(aabb.size, vec3(0.0, 6.0, 4.0));
}

/// The UV of the vertex at `position` with this normal.
fn uv(s: &SurfaceData, position: Vec3, normal: Vec3) -> Vec2 {
    let mut found = s.vertices.iter().zip(&s.normals);
    let i = found.position(|(v, n)| near(*v, position) && near(*n, normal));
    s.uvs[i.unwrap_or_else(|| panic!("no vertex at {position} with {normal}"))]
}

#[test]
fn uv_are_where_godot_has_them() {
    let is = |a: Vec2, b: Vec2| assert!(a.distance(b) < 1e-5, "{a}, not {b}");
    let third = 1.0 / 3.0;
    let s = data(BoxMesh::default());
    let corner = Vec3::splat(0.5);
    is(uv(&s, corner, Vec3::Z), vec2(third, 0.0));
    is(uv(&s, corner, Vec3::X), vec2(third, 0.0));
    is(uv(&s, corner, Vec3::Y), vec2(third, 0.5));
    // The upper left of each side as it is seen from there.
    for (at, normal, cell) in [
        (vec3(-0.5, 0.5, 0.5), Vec3::Z, vec2(0.0, 0.0)),
        (vec3(0.5, 0.5, 0.5), Vec3::X, vec2(third, 0.0)),
        (vec3(0.5, 0.5, -0.5), Vec3::NEG_Z, vec2(2.0 * third, 0.0)),
        (vec3(-0.5, 0.5, -0.5), Vec3::NEG_X, vec2(0.0, 0.5)),
        (vec3(-0.5, -0.5, 0.5), Vec3::NEG_Y, vec2(2.0 * third, 0.5)),
    ] {
        is(uv(&s, at, normal), cell);
    }
    // Pictures are not mirrored: v grows to the right of u.
    for t in s.indices.chunks(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| s.uvs[i as usize]);
        assert!((b - a).perp_dot(c - a) > 0.0);
    }

    let s = data(SphereMesh {
        rings: 31,
        ..Default::default()
    });
    is(uv(&s, vec3(0.0, 0.0, 0.5), Vec3::Z), vec2(0.0, 0.5));
    is(uv(&s, vec3(0.5, 0.0, 0.0), Vec3::X), vec2(0.25, 0.5));
    assert!(s.vertices.contains(&vec3(0.5, 0.0, 0.0)), "exactly");

    let s = data(PlaneMesh::default());
    is(uv(&s, vec3(1.0, 0.0, 1.0), Vec3::Y), Vec2::ONE);
    is(uv(&s, vec3(-1.0, 0.0, 1.0), Vec3::Y), vec2(0.0, 1.0));
    let wall = |orientation| {
        data(PlaneMesh {
            orientation,
            ..Default::default()
        })
    };
    let s = wall(PlaneOrientation::FaceZ);
    is(uv(&s, vec3(-1.0, 1.0, 0.0), Vec3::Z), Vec2::ZERO);
    let s = wall(PlaneOrientation::FaceX);
    is(uv(&s, vec3(0.0, 1.0, 1.0), Vec3::X), Vec2::ZERO);

    let s = data(CapsuleMesh::default());
    let ring = |v: f32| {
        let at = s.uvs.iter().position(|uv| uv.distance(vec2(0.0, v)) < 1e-6);
        s.vertices[at.unwrap()]
    };
    assert!(near(ring(third), vec3(0.0, 0.5, -0.5)));
    assert!(near(ring(2.0 * third), vec3(0.0, -0.5, -0.5)));
    let quarter = s
        .uvs
        .iter()
        .position(|uv| uv.distance(vec2(0.25, 0.5)) < 0.06);
    assert!(s.vertices[quarter.unwrap()].x < -0.49);

    let s = data(CylinderMesh::default());
    is(uv(&s, vec3(0.0, 1.0, 0.5), Vec3::Z), vec2(0.0, 0.0));
    is(uv(&s, vec3(0.5, -1.0, 0.0), Vec3::X), vec2(0.25, 0.5));
    // The caps, seen from above and from below.
    is(uv(&s, vec3(0.0, 1.0, 0.0), Vec3::Y), vec2(0.25, 0.75));
    is(uv(&s, vec3(0.0, 1.0, 0.5), Vec3::Y), vec2(0.25, 1.0));
    is(uv(&s, vec3(0.5, 1.0, 0.0), Vec3::Y), vec2(0.5, 0.75));
    is(uv(&s, vec3(0.0, -1.0, 0.0), Vec3::NEG_Y), vec2(0.75, 0.75));
    is(uv(&s, vec3(0.0, -1.0, 0.5), Vec3::NEG_Y), vec2(0.75, 0.5));
}

#[test]
fn sides_that_are_not_upright_have_other_normals() {
    let half = 0.5f32.sqrt();
    let cone = data(CylinderMesh {
        top_radius: 0.0,
        bottom_radius: 1.0,
        height: 1.0,
        ..Default::default()
    });
    uv(&cone, vec3(0.0, -0.5, 1.0), vec3(0.0, half, half));
    // The tip has no cap.
    assert!(!cone.normals.contains(&Vec3::Y));
    assert!(cone.normals.contains(&Vec3::NEG_Y));
    // On an ellipse with half axes a and b the normal goes along (x/a², y/b²).
    let high = data(SphereMesh {
        radius: 1.0,
        height: 4.0,
        radial_segments: 4,
        rings: 3,
        ..Default::default()
    });
    let at = vec3(0.0, 2.0 * half, half);
    let normal = vec3(0.0, at.y / 4.0, at.z).normalize();
    uv(&high, at, normal);
}

#[test]
fn the_seam_is_closed() {
    let meshes: [(Mesh, usize); 3] = [
        (SphereMesh::default().into(), 34),
        (CylinderMesh::default().into(), 6),
        (CapsuleMesh::default().into(), 30),
    ];
    for (mesh, rows) in meshes {
        let s = data(mesh);
        for row in 0..rows {
            let (first, last) = (row * 65, row * 65 + 64);
            assert_eq!(s.vertices[first], s.vertices[last]);
            assert_eq!(s.normals[first], s.normals[last]);
            assert_eq!((s.uvs[first].x, s.uvs[last].x), (0.0, 1.0));
        }
    }
}

#[test]
fn odd_numbers_make_a_mesh_all_the_same() {
    let odd = [0.0, -0.0, f32::NAN, f32::INFINITY, -2.0, 1e-30, 1e18];
    for a in odd {
        for b in odd {
            let meshes: [Mesh; 7] = [
                BoxMesh {
                    size: vec3(a, b, 1.0),
                    ..Default::default()
                }
                .into(),
                SphereMesh {
                    radius: a,
                    height: b,
                    radial_segments: 0,
                    rings: 0,
                    ..Default::default()
                }
                .into(),
                SphereMesh {
                    radius: a,
                    height: b,
                    is_hemisphere: true,
                    ..Default::default()
                }
                .into(),
                PlaneMesh {
                    size: vec2(a, b),
                    center_offset: vec3(f32::NAN, 1.0, f32::INFINITY),
                    ..Default::default()
                }
                .into(),
                CylinderMesh {
                    top_radius: a,
                    bottom_radius: 1.0,
                    height: b,
                    ..Default::default()
                }
                .into(),
                CylinderMesh {
                    top_radius: a,
                    bottom_radius: b,
                    height: 0.0,
                    ..Default::default()
                }
                .into(),
                CapsuleMesh {
                    radius: a,
                    height: b,
                    radial_segments: 1,
                    ..Default::default()
                }
                .into(),
            ];
            for (i, mesh) in meshes.into_iter().enumerate() {
                check(&data(mesh), &format!("{i} with {a} and {b}"));
            }
        }
    }
    // Lengths that are no number are the default, negative ones count as positive.
    let b = data(BoxMesh {
        size: vec3(f32::NAN, -2.0, 0.0),
        ..Default::default()
    });
    assert_eq!(b.aabb.size, vec3(1.0, 2.0, 0.0));
}

#[test]
fn there_is_a_limit_to_the_number_of_segments() {
    let many = 1_000_000_000;
    let count = |mesh: Mesh| data(mesh).vertices.len();
    let cut = BoxMesh {
        subdivide_width: many,
        ..Default::default()
    };
    assert_eq!(count(cut.into()), 4 * 2 * 1026 + 2 * 4);
    let sphere = SphereMesh {
        radial_segments: many,
        rings: u32::MAX,
        ..Default::default()
    };
    assert_eq!(count(sphere.into()), 1025 * 1026);
    let plane = PlaneMesh {
        subdivide_width: many,
        subdivide_depth: many,
        ..Default::default()
    };
    assert_eq!(count(plane.into()), 1026 * 1026);
    let cylinder = CylinderMesh {
        radial_segments: many,
        rings: many,
        ..Default::default()
    };
    assert_eq!(count(cylinder.into()), 1025 * 1026 + 2 * 1026);
    let capsule = CapsuleMesh {
        radial_segments: many,
        rings: 0,
        ..Default::default()
    };
    assert_eq!(count(capsule.into()), 3 * 1025 * 2);
    let capsule = CapsuleMesh {
        radial_segments: 0,
        rings: many,
        ..Default::default()
    };
    assert_eq!(count(capsule.into()), 3 * 5 * 1026);
}

/// Two triangles that make a square, seen from +Z.
fn square() -> MeshSurface {
    MeshSurface {
        vertices: vec![
            vec3(0.0, 1.0, 0.0),
            vec3(1.0, 1.0, 0.0),
            vec3(1.0, 0.0, 0.0),
            vec3(0.0, 0.0, 0.0),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Default::default()
    }
}

#[test]
fn a_surface_that_breaks_a_rule_is_left_out() {
    type Change = fn(&mut MeshSurface);
    let cases: [(Change, &str); 8] = [
        (|s| s.normals = vec![Vec3::Z; 3], "3 normals for 4 vertices"),
        (|s| s.uvs = vec![Vec2::ZERO; 5], "5 uvs for 4 vertices"),
        (|s| s.colors = vec![Color::RED], "1 colors for 4 vertices"),
        (|s| s.indices[4] = 4, "no vertex 4"),
        (|s| s.indices[0] = u32::MAX, "no vertex 4294967295"),
        (|s| s.indices.truncate(5), "5 indices"),
        (|s| s.indices.clear(), "4 vertices do not"),
        (|s| s.vertices[2].y = f32::NAN, "vertex 2 is"),
    ];
    assert_eq!(square().check(), Ok(()));
    assert_eq!(MeshSurface::default().check(), Ok(()));
    let mut surfaces = vec![MeshSurface::default()];
    for (change, message) in cases {
        let mut s = square();
        change(&mut s);
        let e = s.check().unwrap_err();
        assert!(e.contains(message), "{e}");
        surfaces.push(s);
    }
    surfaces.push(square());
    let mut tree = SceneTree::new();
    let id = tree.meshes.add(ArrayMesh { surfaces });
    let aabb = Aabb::new(Vec3::ZERO, vec3(1.0, 1.0, 0.0));
    assert_eq!(tree.meshes.aabb(id), Some(aabb));
    // Only the last one is left, with all that was not given.
    let s = data(tree.meshes.get(id).unwrap().clone());
    assert_eq!(s.vertices, square().vertices);
    assert_eq!(s.normals, [Vec3::Z; 4]);
    assert_eq!(s.uvs, [Vec2::ZERO; 4]);
    assert_eq!(s.colors, [Color::WHITE; 4]);
}

#[test]
fn shared_vertices_are_smooth_and_own_ones_flat() {
    // A roof with its ridge along Z, seen from above.
    let (left, right) = (vec3(-1.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0));
    let (near, far) = (vec3(0.0, 1.0, 1.0), vec3(0.0, 1.0, -1.0));
    let mut roof = MeshSurface {
        vertices: vec![left, right, near, far],
        indices: vec![0, 3, 2, 1, 2, 3],
        ..Default::default()
    };
    roof.generate_normals();
    let half = 0.5f32.sqrt();
    let (to_left, to_right) = (vec3(-half, half, 0.0), vec3(half, half, 0.0));
    let is = |a: &[Vec3], b: &[Vec3]| {
        let mut both = a.iter().zip(b);
        assert!(a.len() == b.len() && both.all(|(a, b)| a.distance(*b) < 1e-6));
    };
    is(&roof.normals, &[to_left, to_right, Vec3::Y, Vec3::Y]);

    let corners = roof.indices.iter().map(|&i| roof.vertices[i as usize]);
    let mut flat = MeshSurface {
        vertices: corners.collect(),
        ..Default::default()
    };
    flat.generate_normals();
    is(&flat.normals, &[[to_left; 3], [to_right; 3]].concat());

    // Nothing to go by, and an index that is wrong: no panic, no NaN.
    let mut odd = MeshSurface {
        vertices: vec![Vec3::ONE; 4],
        indices: vec![0, 1, 2, 0, 1, 9],
        ..Default::default()
    };
    odd.generate_normals();
    assert_eq!(odd.normals, [Vec3::Y; 4]);
    odd.indices.clear();
    odd.generate_normals();
    assert_eq!(odd.normals, [Vec3::Y; 4]);
}

#[test]
fn registries_give_copies_and_forget() {
    let mut tree = SceneTree::new();
    let wood = tree.materials_3d.add(StandardMaterial3D {
        albedo_color: Color::RED,
        ..Default::default()
    });
    let a = tree.meshes.add(BoxMesh {
        material: wood,
        ..Default::default()
    });
    let b = tree.meshes.duplicate(a);
    assert!(a != b && a != MeshId::NONE);
    if let Some(Mesh::Box(m)) = tree.meshes.get_mut(b) {
        m.size.x = 4.0;
    }
    assert_eq!(tree.meshes.aabb(a).unwrap().size, Vec3::ONE);
    assert_eq!(tree.meshes.aabb(b).unwrap().size, vec3(4.0, 1.0, 1.0));
    // Also after it was asked for.
    if let Some(Mesh::Box(m)) = tree.meshes.get_mut(b) {
        m.size.x = 5.0;
    }
    assert_eq!(tree.meshes.aabb(b).unwrap().size, vec3(5.0, 1.0, 1.0));

    let glowing = tree.materials_3d.duplicate(wood);
    tree.materials_3d.get_mut(glowing).unwrap().albedo_color = Color::WHITE;
    assert_eq!(
        tree.materials_3d.get(wood).unwrap().albedo_color,
        Color::RED
    );

    assert!(tree.meshes.remove(b) && !tree.meshes.remove(b));
    assert!(tree.meshes.get(b).is_none() && tree.meshes.aabb(b).is_none());
    assert_eq!(tree.meshes.duplicate(b), MeshId::NONE);
    assert!(tree.materials_3d.remove(glowing));
    assert_eq!(tree.materials_3d.duplicate(glowing), Material3DId::NONE);
    assert!(tree.materials_3d.get(Material3DId::NONE).is_none());
    // So a copy of what a node has can be changed also if it has none.
    let plain = tree.materials_3d.duplicate(Material3DId::NONE);
    let plain = tree.materials_3d.get(plain);
    assert_eq!(plain, Some(&StandardMaterial3D::default()));
    let c = tree.meshes.add(SphereMesh::default());
    assert!(c != a && c != b, "ids are never given twice");
}

#[test]
fn a_node_tells_which_material_counts() {
    let mut tree = SceneTree::new();
    let [red, blue, own] = [(); 3].map(|_| tree.materials_3d.add(StandardMaterial3D::default()));
    let surface = |material| MeshSurface {
        vertices: vec![Vec3::ZERO, Vec3::Y, Vec3::X],
        material,
        ..Default::default()
    };
    let two = ArrayMesh::new(vec![surface(red), surface(blue)]);
    let two = tree.meshes.add(two);
    let one = tree.meshes.add(CapsuleMesh {
        material: red,
        ..Default::default()
    });
    let root = tree.root();
    let id = tree.add_child(root, Node::mesh_instance_3d("Mesh", two));
    let materials = |tree: &SceneTree| [0, 1, 2].map(|i| tree.active_material_3d(id, i));
    let none = Material3DId::NONE;
    assert_eq!(materials(&tree), [red, blue, none]);
    tree.mesh_instance_3d_mut(id).unwrap().material_override = own;
    assert_eq!(materials(&tree), [own; 3]);
    // One that is gone does not count, as when it is drawn.
    tree.materials_3d.remove(own);
    tree.materials_3d.remove(blue);
    assert_eq!(materials(&tree), [red, none, none]);
    tree.mesh_instance_3d_mut(id).unwrap().mesh = one;
    assert_eq!(materials(&tree), [red, none, none]);
    tree.mesh_instance_3d_mut(id).unwrap().mesh = MeshId::NONE;
    assert_eq!(materials(&tree), [none; 3]);
    assert_eq!(tree.active_material_3d(root, 0), none);
}

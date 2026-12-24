//! The vertices of the primitive meshes. They are where Godot has them, with the
//! same UV.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3, vec2, vec3};

use crate::mesh::{
    Aabb, BoxMesh, CapsuleMesh, CylinderMesh, Mesh, PlaneMesh, PlaneOrientation, SphereMesh,
    SurfaceData,
};
use crate::{Color, Material3DId};

/// The most segments, rings and cuts.
const MOST: u32 = 1024;

/// `None` for an `ArrayMesh`.
pub(crate) fn surface(mesh: &Mesh) -> Option<SurfaceData> {
    Some(match mesh {
        Mesh::Box(m) => box_mesh(m),
        Mesh::Sphere(m) => sphere(m),
        Mesh::Plane(m) => plane(m),
        Mesh::Cylinder(m) => cylinder(m),
        Mesh::Capsule(m) => capsule(m),
        Mesh::Array(_) => return None,
    })
}

/// A length that can be used in place of one that cannot.
fn length(value: f32, default: f32) -> f32 {
    if value.is_finite() {
        value.abs()
    } else {
        default
    }
}

/// Sine and cosine of `i` of the `n` parts of a full turn. The quarters are
/// exact, and `n` parts are the same as none.
fn turn(i: u32, n: u32) -> (f32, f32) {
    let i = i % n;
    if (4 * i).is_multiple_of(n) {
        return [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][(4 * i / n) as usize];
    }
    (i as f32 / n as f32 * TAU).sin_cos()
}

/// The way from Y to column `i` of `n`: it begins at +Z and goes on to +X.
fn around(i: u32, n: u32) -> Vec3 {
    let (sin, cos) = turn(i, n);
    vec3(sin, 0.0, cos)
}

/// A vertex: position, normal and UV.
type Vertex = (Vec3, Vec3, Vec2);

#[derive(Default)]
struct Builder {
    vertices: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    indices: Vec<u32>,
}

impl Builder {
    fn push(&mut self, (position, normal, uv): Vertex) {
        self.vertices.push(position);
        self.normals.push(normal);
        self.uvs.push(uv);
    }

    /// Rows of squares. From where they are seen the columns go to the right and
    /// the rows down. `vertex` gets a column (up to `columns`) and a row (up to
    /// `rows`).
    fn grid(&mut self, columns: u32, rows: u32, vertex: impl Fn(u32, u32) -> Vertex) {
        let first = self.vertices.len() as u32;
        for row in 0..=rows {
            for column in 0..=columns {
                self.push(vertex(column, row));
            }
        }
        for row in 0..rows {
            for column in 0..columns {
                let left = first + row * (columns + 1) + column;
                let below = left + columns + 1;
                self.indices
                    .extend([left, left + 1, below, left + 1, below + 1, below]);
            }
        }
    }

    /// A flat rectangle around `center`. `right` and `down` are its sides, as
    /// seen, with their lengths. `uv` tells the UV from the part of the way along
    /// both.
    fn rectangle(
        &mut self,
        center: Vec3,
        [right, down]: [Vec3; 2],
        normal: Vec3,
        cuts: [u32; 2],
        uv: impl Fn(Vec2) -> Vec2,
    ) {
        let [columns, rows] = cuts.map(|c| c.min(MOST) + 1);
        self.grid(columns, rows, |column, row| {
            let at = vec2(column as f32 / columns as f32, row as f32 / rows as f32);
            let position = center + right * (at.x - 0.5) + down * (at.y - 0.5);
            (position, normal, uv(at))
        });
    }

    /// A round end of a cylinder at height `y`, seen from above (`up` is 1) or
    /// from below (-1).
    fn cap(&mut self, y: f32, up: f32, radius: f32, segments: u32, uv: Vec2) {
        let (normal, first) = (vec3(0.0, up, 0.0), self.vertices.len() as u32);
        self.push((vec3(0.0, y, 0.0), normal, uv));
        for i in 0..=segments {
            let side = around(i, segments);
            let at = uv + vec2(side.x, side.z * up) * 0.25;
            self.push((side * radius + vec3(0.0, y, 0.0), normal, at));
        }
        for i in first + 1..=first + segments {
            // From above, the vertices go around counter-clockwise.
            let (a, b) = if up > 0.0 { (i + 1, i) } else { (i, i + 1) };
            self.indices.extend([first, a, b]);
        }
    }

    fn finish(self, material: Material3DId) -> SurfaceData {
        SurfaceData {
            aabb: Aabb::around(self.vertices.iter().copied()),
            colors: vec![Color::WHITE; self.vertices.len()],
            vertices: self.vertices,
            normals: self.normals,
            uvs: self.uvs,
            indices: self.indices,
            material,
        }
    }
}

fn box_mesh(m: &BoxMesh) -> SurfaceData {
    let size = m.size.map(|s| length(s, 1.0));
    let (width, height, depth) = (m.subdivide_width, m.subdivide_height, m.subdivide_depth);
    let (x, y, z) = (Vec3::X, Vec3::Y, Vec3::Z);
    let mut b = Builder::default();
    // Each side with what is right and down as seen, and its cell of the picture.
    for (normal, right, down, cuts, cell) in [
        (z, x, -y, [width, height], vec2(0.0, 0.0)),
        (x, -z, -y, [depth, height], vec2(1.0, 0.0)),
        (-z, -x, -y, [width, height], vec2(2.0, 0.0)),
        (-x, z, -y, [depth, height], vec2(0.0, 1.0)),
        (y, -x, -z, [width, depth], vec2(1.0, 1.0)),
        (-y, x, -z, [width, depth], vec2(2.0, 1.0)),
    ] {
        let sides = [right * size, down * size];
        let uv = |at| (cell + at) / vec2(3.0, 2.0);
        b.rectangle(normal * size * 0.5, sides, normal, cuts, uv);
    }
    b.finish(m.material)
}

fn plane(m: &PlaneMesh) -> SurfaceData {
    let size = m.size.map(|s| length(s, 2.0));
    let center = m.center_offset;
    let center = center.map(|c| if c.is_finite() { c } else { 0.0 });
    let (normal, right, down) = match m.orientation {
        PlaneOrientation::FaceX => (Vec3::X, Vec3::NEG_Z, Vec3::NEG_Y),
        PlaneOrientation::FaceY => (Vec3::Y, Vec3::X, Vec3::Z),
        PlaneOrientation::FaceZ => (Vec3::Z, Vec3::X, Vec3::NEG_Y),
    };
    let (sides, cuts) = (
        [right * size.x, down * size.y],
        [m.subdivide_width, m.subdivide_depth],
    );
    let mut b = Builder::default();
    b.rectangle(center, sides, normal, cuts, |at| at);
    b.finish(m.material)
}

fn sphere(m: &SphereMesh) -> SurfaceData {
    let (radius, height) = (length(m.radius, 0.5), length(m.height, 1.0));
    let segments = m.radial_segments.clamp(4, MOST);
    let rows = m.rings.clamp(1, MOST) + 1;
    // How far up the pole is.
    let pole = if m.is_hemisphere {
        height
    } else {
        height * 0.5
    };
    let mut b = Builder::default();
    b.grid(segments, rows, |column, row| {
        let (out, up) = turn(row, 2 * rows);
        let side = around(column, segments) * out;
        let uv = vec2(column as f32 / segments as f32, row as f32 / rows as f32);
        if m.is_hemisphere && up < 0.0 {
            return (side * radius, Vec3::NEG_Y, uv);
        }
        let position = side * radius + vec3(0.0, up * pole, 0.0);
        let round = side + vec3(0.0, up, 0.0);
        // One that is flattened looks up more.
        let normal = side * pole + vec3(0.0, up * radius, 0.0);
        (position, normal.normalize_or(round), uv)
    });
    b.finish(m.material)
}

fn cylinder(m: &CylinderMesh) -> SurfaceData {
    let (top, bottom) = (length(m.top_radius, 0.5), length(m.bottom_radius, 0.5));
    let height = length(m.height, 2.0);
    let segments = m.radial_segments.clamp(4, MOST);
    let rows = m.rings.min(MOST) + 1;
    let mut b = Builder::default();
    b.grid(segments, rows, |column, row| {
        let side = around(column, segments);
        let down = row as f32 / rows as f32;
        let radius = top * (1.0 - down) + bottom * down;
        let position = side * radius + vec3(0.0, height * (0.5 - down), 0.0);
        // A cone looks up on its sides.
        let normal = side * height + vec3(0.0, bottom - top, 0.0);
        let uv = vec2(column as f32 / segments as f32, down * 0.5);
        (position, normal.normalize_or(side), uv)
    });
    if m.cap_top && top > 0.0 {
        b.cap(height * 0.5, 1.0, top, segments, vec2(0.25, 0.75));
    }
    if m.cap_bottom && bottom > 0.0 {
        b.cap(-height * 0.5, -1.0, bottom, segments, vec2(0.75, 0.75));
    }
    b.finish(m.material)
}

fn capsule(m: &CapsuleMesh) -> SurfaceData {
    let radius = length(m.radius, 0.5);
    let height = length(m.height, 2.0).max(2.0 * radius);
    let segments = m.radial_segments.clamp(4, MOST);
    let rows = m.rings.min(MOST) + 1;
    // Where the round ends begin.
    let straight = height * 0.5 - radius;
    let mut b = Builder::default();
    for part in 0..3 {
        b.grid(segments, rows, |column, row| {
            // It begins at -Z.
            let side = -around(column, segments);
            let down = row as f32 / rows as f32;
            let uv = vec2(column as f32 / segments as f32, (part as f32 + down) / 3.0);
            if part == 1 {
                let y = straight * (1.0 - 2.0 * down);
                return (side * radius + vec3(0.0, y, 0.0), side, uv);
            }
            // The lower end goes on where the upper one ends.
            let (row, middle) = match part {
                0 => (row, straight),
                _ => (rows + row, -straight),
            };
            let (out, up) = turn(row, 4 * rows);
            let normal = side * out + vec3(0.0, up, 0.0);
            (normal * radius + vec3(0.0, middle, 0.0), normal, uv)
        });
    }
    b.finish(m.material)
}

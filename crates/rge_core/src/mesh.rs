//! Meshes: what a `MeshInstance3D` shows. The primitives are only described
//! here; `primitives.rs` makes their vertices.
//!
//! A triangle is seen from the side where its vertices go clockwise, as in
//! Godot (and other than in glTF files).

use std::sync::Arc;

use glam::{Vec2, Vec3};

use crate::resources_3d::Registry;
use crate::{Color, Material3DId, NodeId, NodeKind, SceneTree};

/// Identifies a mesh in [`Meshes`]. [`MeshId::NONE`] shows nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MeshId(pub u32);

impl MeshId {
    pub const NONE: MeshId = MeshId(0);
}

/// A mesh of some type. [`Meshes::add`] takes the types themselves.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Mesh {
    Box(BoxMesh),
    Sphere(SphereMesh),
    Plane(PlaneMesh),
    Cylinder(CylinderMesh),
    Capsule(CapsuleMesh),
    Array(ArrayMesh),
}

macro_rules! from {
    ($($variant:ident($mesh:ident))*) => {
        $(impl From<$mesh> for Mesh {
            fn from(mesh: $mesh) -> Self {
                Mesh::$variant(mesh)
            }
        })*
    };
}

from! {
    Box(BoxMesh) Sphere(SphereMesh) Plane(PlaneMesh) Cylinder(CylinderMesh) Capsule(CapsuleMesh)
    Array(ArrayMesh)
}

/// A box around the origin. Later versions add fields: end with
/// `..Default::default()`.
///
/// Its UV are those of one picture for all six sides, in two rows of three:
/// front (+Z), right (+X) and back, then left, top and bottom. A material with
/// `uv1_scale: vec3(3.0, 2.0, 1.0)` shows a whole picture on each side.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxMesh {
    pub size: Vec3,
    /// How often each side is cut along X. At most 1024, like all of these.
    pub subdivide_width: u32,
    /// The same along Y.
    pub subdivide_height: u32,
    /// The same along Z.
    pub subdivide_depth: u32,
    pub material: Material3DId,
}

impl Default for BoxMesh {
    fn default() -> Self {
        Self {
            size: Vec3::ONE,
            subdivide_width: 0,
            subdivide_height: 0,
            subdivide_depth: 0,
            material: Material3DId::NONE,
        }
    }
}

/// A sphere around the origin. Later versions add fields: end with
/// `..Default::default()`.
#[derive(Clone, Debug, PartialEq)]
pub struct SphereMesh {
    pub radius: f32,
    /// From the lowest to the highest point: twice the radius for a round one.
    pub height: f32,
    /// How many sides it has around Y, from 4 to 1024.
    pub radial_segments: u32,
    /// How many circles of vertices are between the poles, from 1 to 1024. With
    /// an even number none is at the equator.
    pub rings: u32,
    /// Only the upper half, closed at the bottom, with `height` above the origin.
    pub is_hemisphere: bool,
    pub material: Material3DId,
}

impl Default for SphereMesh {
    fn default() -> Self {
        Self {
            radius: 0.5,
            height: 1.0,
            radial_segments: 64,
            rings: 32,
            is_hemisphere: false,
            material: Material3DId::NONE,
        }
    }
}

/// Where a [`PlaneMesh`] is seen from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlaneOrientation {
    /// From +X. It lies along Z and Y.
    FaceX,
    /// From above, like a floor.
    #[default]
    FaceY,
    /// From +Z, like a picture on a wall.
    FaceZ,
}

/// A flat rectangle, seen from one side. Later versions add fields: end with
/// `..Default::default()`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaneMesh {
    /// Along X and Z for [`PlaneOrientation::FaceY`], X and Y for `FaceZ`, Z and
    /// Y for `FaceX`.
    pub size: Vec2,
    /// How often `size.x` is cut, at most 1024.
    pub subdivide_width: u32,
    /// How often `size.y` is cut, at most 1024.
    pub subdivide_depth: u32,
    /// Where its middle is.
    pub center_offset: Vec3,
    pub orientation: PlaneOrientation,
    pub material: Material3DId,
}

impl Default for PlaneMesh {
    fn default() -> Self {
        Self {
            size: Vec2::splat(2.0),
            subdivide_width: 0,
            subdivide_depth: 0,
            center_offset: Vec3::ZERO,
            orientation: PlaneOrientation::FaceY,
            material: Material3DId::NONE,
        }
    }
}

/// A cylinder around the origin, or a cone if a radius is 0. Later versions add
/// fields: end with `..Default::default()`.
#[derive(Clone, Debug, PartialEq)]
pub struct CylinderMesh {
    pub top_radius: f32,
    pub bottom_radius: f32,
    pub height: f32,
    /// How many sides it has around Y, from 4 to 1024.
    pub radial_segments: u32,
    /// How many circles of vertices are between the ends, at most 1024.
    pub rings: u32,
    pub cap_top: bool,
    pub cap_bottom: bool,
    pub material: Material3DId,
}

impl Default for CylinderMesh {
    fn default() -> Self {
        Self {
            top_radius: 0.5,
            bottom_radius: 0.5,
            height: 2.0,
            radial_segments: 64,
            rings: 4,
            cap_top: true,
            cap_bottom: true,
            material: Material3DId::NONE,
        }
    }
}

/// A cylinder with round ends, around the origin. Later versions add fields: end
/// with `..Default::default()`.
#[derive(Clone, Debug, PartialEq)]
pub struct CapsuleMesh {
    pub radius: f32,
    /// With the ends, so at least twice the radius.
    pub height: f32,
    /// How many sides it has around Y, from 4 to 1024.
    pub radial_segments: u32,
    /// How many circles of vertices each end has, and the middle, at most 1024.
    pub rings: u32,
    pub material: Material3DId,
}

impl Default for CapsuleMesh {
    fn default() -> Self {
        Self {
            radius: 0.5,
            height: 2.0,
            radial_segments: 64,
            rings: 8,
            material: Material3DId::NONE,
        }
    }
}

/// A mesh made of triangles that code gives it. Later versions add fields: make
/// it with [`Self::new`].
///
/// ```
/// use rge_core::prelude::*;
/// // A triangle seen from +Z: clockwise from there, as in Godot.
/// let surface = MeshSurface {
///     vertices: vec![vec3(-1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(1.0, 0.0, 0.0)],
///     ..Default::default()
/// };
/// surface.check().unwrap();
/// let mut tree = SceneTree::new();
/// let sail = tree.meshes.add(ArrayMesh::new(vec![surface]));
/// # assert_eq!(tree.meshes.aabb(sail).unwrap().size, vec3(2.0, 1.0, 0.0));
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArrayMesh {
    pub surfaces: Vec<MeshSurface>,
}

impl ArrayMesh {
    pub fn new(surfaces: Vec<MeshSurface>) -> Self {
        Self { surfaces }
    }
}

/// Triangles with one material: a part of an [`ArrayMesh`]. Later versions add
/// fields: end with `..Default::default()`.
///
/// Lists that are not empty are as long as `vertices`. One that breaks a rule is
/// not drawn, and the log says why ([`Self::check`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshSurface {
    pub vertices: Vec<Vec3>,
    /// Empty: made from the triangles, see [`Self::generate_normals`].
    pub normals: Vec<Vec3>,
    /// Empty: all (0, 0), which is the upper left of a picture.
    pub uvs: Vec<Vec2>,
    /// Empty: white. Only for materials with `vertex_color_use_as_albedo`.
    ///
    /// They are sRGB, like every [`Color`]. In Godot they are linear unless
    /// `vertex_color_is_srgb` is on, so the same numbers look darker here.
    pub colors: Vec<Color>,
    /// Three for each triangle, clockwise from where it is seen. Empty: each
    /// three vertices are one.
    pub indices: Vec<u32>,
    pub material: Material3DId,
}

impl MeshSurface {
    /// What is wrong with it, if anything.
    pub fn check(&self) -> Result<(), String> {
        let count = self.vertices.len();
        let others = [
            ("normals", self.normals.len()),
            ("uvs", self.uvs.len()),
            ("colors", self.colors.len()),
        ];
        for (name, len) in others {
            if len != 0 && len != count {
                return Err(format!("it has {len} {name} for {count} vertices"));
            }
        }
        let (corners, of) = match self.indices.len() {
            0 => (count, "vertices"),
            n => (n, "indices"),
        };
        if !corners.is_multiple_of(3) {
            return Err(format!("{corners} {of} do not make whole triangles"));
        }
        if let Some(i) = self.indices.iter().find(|&&i| i as usize >= count) {
            return Err(format!("there is no vertex {i}: it has {count}"));
        }
        if let Some(i) = self.vertices.iter().position(|v| !v.is_finite()) {
            return Err(format!("vertex {i} is {}", self.vertices[i]));
        }
        Ok(())
    }

    /// Makes `normals` from the triangles, like Godot's
    /// `SurfaceTool.generate_normals`: smooth where triangles share a vertex, and
    /// flat where each has its own.
    pub fn generate_normals(&mut self) {
        let mut sums = vec![Vec3::ZERO; self.vertices.len()];
        let mut add = |corners: [usize; 3]| {
            let [Some(a), Some(b), Some(c)] = corners.map(|i| self.vertices.get(i)) else {
                return;
            };
            let normal = (c - a).cross(b - a).normalize_or_zero();
            for i in corners {
                sums[i] += normal;
            }
        };
        if self.indices.is_empty() {
            (0..self.vertices.len() / 3).for_each(|t| add([3 * t, 3 * t + 1, 3 * t + 2]));
        } else {
            let triangles = self.indices.as_chunks::<3>().0;
            triangles.iter().for_each(|t| add(t.map(|i| i as usize)));
        }
        // Up, where there is no area.
        self.normals = sums.into_iter().map(|n| n.normalize_or(Vec3::Y)).collect();
    }
}

/// An axis-aligned box: its corner with the smallest numbers, and its size
/// (Godot's `AABB`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aabb {
    pub position: Vec3,
    pub size: Vec3,
}

impl Aabb {
    pub const fn new(position: Vec3, size: Vec3) -> Self {
        Self { position, size }
    }

    /// The corner with the largest numbers.
    pub fn end(&self) -> Vec3 {
        self.position + self.size
    }

    pub fn center(&self) -> Vec3 {
        self.position + self.size * 0.5
    }

    /// The smallest box with all points in it. Empty at the origin without any.
    pub(crate) fn around(points: impl IntoIterator<Item = Vec3>) -> Self {
        let mut points = points.into_iter();
        let Some(first) = points.next() else {
            return Self::default();
        };
        let (min, max) = points.fold((first, first), |(a, b), p| (a.min(p), b.max(p)));
        Self::new(min, max - min)
    }
}

/// The vertices and triangles of a mesh, as they are drawn. All lists of a
/// surface but `indices` have the same length.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct MeshData {
    pub surfaces: Vec<SurfaceData>,
}

/// See [`MeshData`].
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct SurfaceData {
    pub vertices: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub colors: Vec<Color>,
    /// Three for each triangle, clockwise from where it is seen.
    pub indices: Vec<u32>,
    pub material: Material3DId,
    pub aabb: Aabb,
}

impl MeshData {
    /// Makes the vertices of a mesh. Surfaces that [`MeshSurface::check`]
    /// refuses are left out, like those without vertices.
    pub fn build(mesh: &Mesh) -> Self {
        Self::build_or(mesh, |_, _| {})
    }

    /// Tells `refuse` about the surfaces that are wrong: which one, and why.
    fn build_or(mesh: &Mesh, mut refuse: impl FnMut(usize, String)) -> Self {
        let Mesh::Array(mesh) = mesh else {
            return Self {
                surfaces: crate::primitives::surface(mesh).into_iter().collect(),
            };
        };
        let mut surfaces = Vec::new();
        for (i, surface) in mesh.surfaces.iter().enumerate() {
            match surface.check() {
                Ok(()) if surface.vertices.is_empty() => {}
                Ok(()) => surfaces.push(SurfaceData::from(surface)),
                Err(e) => refuse(i, e),
            }
        }
        Self { surfaces }
    }

    /// The box around all surfaces.
    pub fn aabb(&self) -> Aabb {
        let corners = self.surfaces.iter();
        Aabb::around(corners.flat_map(|s| [s.aabb.position, s.aabb.end()]))
    }
}

impl From<&MeshSurface> for SurfaceData {
    /// For one that is right.
    fn from(surface: &MeshSurface) -> Self {
        let mut s = surface.clone();
        let count = s.vertices.len();
        if s.normals.is_empty() {
            s.generate_normals();
        }
        if s.uvs.is_empty() {
            s.uvs = vec![Vec2::ZERO; count];
        }
        if s.colors.is_empty() {
            s.colors = vec![Color::WHITE; count];
        }
        if s.indices.is_empty() {
            s.indices = (0..count as u32).collect();
        }
        Self {
            aabb: Aabb::around(s.vertices.iter().copied()),
            vertices: s.vertices,
            normals: s.normals,
            uvs: s.uvs,
            colors: s.colors,
            indices: s.indices,
            material: s.material,
        }
    }
}

#[derive(Debug)]
pub(crate) struct KnownMesh {
    pub mesh: Mesh,
    /// Made when it is first needed.
    pub data: Option<Arc<MeshData>>,
}

/// The meshes of a scene tree ([`SceneTree::meshes`]).
///
/// Whoever has the id of a mesh uses the same one: a change shows on all nodes
/// with it. Nothing counts who does, so one that is no longer needed stays until
/// it is removed.
///
/// [`SceneTree::meshes`]: crate::SceneTree::meshes
#[derive(Debug, Default)]
pub struct Meshes {
    pub(crate) all: Registry<KnownMesh>,
}

impl Mesh {
    /// Those of its surfaces.
    pub(crate) fn materials(&self) -> impl Iterator<Item = Material3DId> {
        let (one, surfaces) = match self {
            Mesh::Box(m) => (Some(m.material), &[][..]),
            Mesh::Sphere(m) => (Some(m.material), &[][..]),
            Mesh::Plane(m) => (Some(m.material), &[][..]),
            Mesh::Cylinder(m) => (Some(m.material), &[][..]),
            Mesh::Capsule(m) => (Some(m.material), &[][..]),
            Mesh::Array(m) => (None, &m.surfaces[..]),
        };
        one.into_iter().chain(surfaces.iter().map(|s| s.material))
    }
}

impl Meshes {
    /// Takes a [`BoxMesh`], [`ArrayMesh`] and so on. Ids are never given twice.
    pub fn add(&mut self, mesh: impl Into<Mesh>) -> MeshId {
        let mesh = mesh.into();
        MeshId(self.all.add(KnownMesh { mesh, data: None }))
    }

    pub fn get(&self, id: MeshId) -> Option<&Mesh> {
        self.all.get(id.0).map(|e| &e.value.mesh)
    }

    /// To change it, for all nodes that use it. All of it is made again and sent
    /// to the GPU again.
    pub fn get_mut(&mut self, id: MeshId) -> Option<&mut Mesh> {
        let known = self.all.get_mut(id.0)?;
        known.data = None;
        Some(&mut known.mesh)
    }

    /// A copy with its own id, to change it for one node only. [`MeshId::NONE`]
    /// for an unknown id.
    pub fn duplicate(&mut self, id: MeshId) -> MeshId {
        match self.get(id).cloned() {
            Some(mesh) => self.add(mesh),
            None => MeshId::NONE,
        }
    }

    /// Nodes that use it show nothing from then on, and the GPU's copy goes.
    /// Returns whether there was one.
    pub fn remove(&mut self, id: MeshId) -> bool {
        self.all.remove(id.0)
    }

    /// The box around a mesh, in its own space (Godot's `Mesh.get_aabb`).
    pub fn aabb(&mut self, id: MeshId) -> Option<Aabb> {
        Some(self.data(id)?.1.aabb())
    }

    /// The version of a mesh, and its vertices.
    pub(crate) fn data(&mut self, id: MeshId) -> Option<(u64, &Arc<MeshData>)> {
        let entry = self.all.untouched_mut(id.0)?;
        let KnownMesh { mesh, data } = &mut entry.value;
        let data = data.get_or_insert_with(|| {
            Arc::new(MeshData::build_or(mesh, |surface, e| {
                log::error!("surface {surface} of mesh {} is not drawn: {e}", id.0);
            }))
        });
        Some((entry.version, data))
    }
}

/// Settings of a [`NodeKind::MeshInstance3D`]: which mesh it shows, and how.
/// Later versions add fields: end with `..Default::default()`.
///
/// ```
/// use rge_core::prelude::*;
/// let mut tree = SceneTree::new();
/// let crate_mesh = tree.meshes.add(BoxMesh::default());
/// for i in 0..3 {
///     let node = Node::mesh_instance_3d("Crate", crate_mesh)
///         .with_position_3d(vec3(i as f32 * 2.0, 0.0, 0.0));
///     tree.add_child(tree.root(), node);
/// }
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshInstance3D {
    /// Of [`SceneTree::meshes`]. [`MeshId::NONE`] shows nothing.
    pub mesh: MeshId,
    /// Of [`SceneTree::materials_3d`]. Unless it is [`Material3DId::NONE`], it
    /// takes the place of all materials of the mesh.
    pub material_override: Material3DId,
    pub cast_shadow: ShadowCasting,
}

/// Whether a [`MeshInstance3D`] is in the way of light (Godot's
/// `GeometryInstance3D.ShadowCastingSetting`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ShadowCasting {
    /// Throws no shadow.
    Off,
    /// Transparent materials throw none.
    #[default]
    On,
    /// Both sides of each triangle count, for thin things such as a plane.
    DoubleSided,
    /// Cannot be seen, only its shadow.
    ShadowsOnly,
}

impl SceneTree {
    /// What a `MeshInstance3D` shows.
    pub fn mesh_instance_3d(&self, id: NodeId) -> Option<&MeshInstance3D> {
        match &self.node(id)?.kind {
            NodeKind::MeshInstance3D(m) => Some(m),
            _ => None,
        }
    }

    /// Like [`Self::mesh_instance_3d`], to change it.
    pub fn mesh_instance_3d_mut(&mut self, id: NodeId) -> Option<&mut MeshInstance3D> {
        match &mut self.untouched_mut(id)?.kind {
            NodeKind::MeshInstance3D(m) => Some(m),
            _ => None,
        }
    }

    /// The material that a `MeshInstance3D` is drawn with (Godot's
    /// `get_active_material`): its `material_override`, else that of its mesh.
    /// [`Material3DId::NONE`] is the default one.
    ///
    /// `surface` counts in [`ArrayMesh::surfaces`]; other meshes have only 0.
    pub fn active_material_3d(&self, id: NodeId, surface: usize) -> Material3DId {
        let Some(shown) = self.mesh_instance_3d(id) else {
            return Material3DId::NONE;
        };
        let mesh = self.meshes.get(shown.mesh);
        let of_mesh = mesh.and_then(|m| m.materials().nth(surface));
        // One that was removed does not count.
        let mut wanted = [Some(shown.material_override), of_mesh]
            .into_iter()
            .flatten();
        let known = wanted.find(|&m| self.materials_3d.get(m).is_some());
        known.unwrap_or(Material3DId::NONE)
    }
}

//! Camera3D: what it sees, and the way from a point on the screen into the 3D
//! world and back.
//!
//! Points on the screen are in viewport units with y down, the same as
//! `Input::mouse_position` and what 2D nodes without a camera are drawn in, for
//! every window size and stretch mode.

use glam::camera::rh::proj::directx;
use glam::{Affine3, Mat3, Mat4, Vec2, Vec3};

use crate::lists::Tag;
use crate::{NodeId, NodeKind, SceneTree, StretchAspect, StretchMode};

/// How a [`Camera3D`] shows depth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Projection {
    /// What is far away is small.
    #[default]
    Perspective,
    /// Everything has its size, however far away it is.
    Orthogonal,
}

/// Which side of the view keeps its size when the window has another shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeepAspect {
    /// `fov` and `size` are those from the left to the right edge.
    KeepWidth,
    /// `fov` and `size` are those from the lower to the upper edge.
    #[default]
    KeepHeight,
}

/// Settings of a [`NodeKind::Camera3D`], which looks along its -Z. Defaults
/// match Godot.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera3D {
    /// Whether to look through this one. Setting it does not clear it on the
    /// others, of which the first in tree order is used: to switch, call
    /// [`SceneTree::make_camera_3d_current`]. See
    /// [`SceneTree::current_camera_3d`].
    pub current: bool,
    pub projection: Projection,
    /// The angle of view in degrees, from 1 to 179. For
    /// [`Projection::Perspective`].
    pub fov: f32,
    /// How many metres of the world fit into the view. For
    /// [`Projection::Orthogonal`].
    pub size: f32,
    /// What is nearer than this is not seen. In metres.
    pub near: f32,
    /// What is farther away than this is not seen. In metres.
    pub far: f32,
    pub keep_aspect: KeepAspect,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            current: false,
            projection: Projection::Perspective,
            fov: 75.0,
            size: 1.0,
            near: 0.05,
            far: 4000.0,
            keep_aspect: KeepAspect::KeepHeight,
        }
    }
}

impl Camera3D {
    /// With numbers that can be used in place of those that cannot.
    fn corrected(&self) -> Self {
        let default = Self::default();
        let finite = |value: f32, or: f32| if value.is_finite() { value } else { or };
        let near = finite(self.near, default.near).max(0.001);
        Self {
            fov: finite(self.fov, default.fov).clamp(1.0, 179.0),
            size: finite(self.size, default.size).max(0.001),
            near,
            far: finite(self.far, default.far).max(near * 1.001),
            ..self.clone()
        }
    }
}

/// A camera at a place, for a viewport of some size: from
/// [`SceneTree::camera_3d_view`]. It stays as it is when the camera moves.
///
/// ```
/// use rge_core::prelude::*;
/// // Where a click hits the ground (y = 0).
/// fn clicked(tree: &SceneTree, mouse: Vec2) -> Option<Vec3> {
///     let view = tree.current_camera_3d_view()?;
///     let (from, to) = (view.project_ray_origin(mouse), view.project_ray_normal(mouse));
///     let distance = -from.y / to.y;
///     (distance > 0.0).then(|| from + to * distance)
/// }
/// let mut tree = SceneTree::new();
/// let camera = Node::camera_3d("Camera", Camera3D::default())
///     .with_position_3d(vec3(0.0, 5.0, 10.0))
///     .with_rotation_degrees_3d(vec3(-30.0, 0.0, 0.0));
/// tree.add_child(tree.root(), camera);
/// let middle = tree.viewport_size() / 2.0;
/// let hit = clicked(&tree, middle).unwrap();
/// assert!((hit - vec3(0.0, 0.0, 1.3397)).length() < 1e-3);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct CameraView3D {
    /// With usable numbers.
    camera: Camera3D,
    position: Vec3,
    /// Right, up and back, each of length 1.
    axes: Mat3,
    viewport: Vec2,
    aspect: f32,
}

impl CameraView3D {
    /// A camera with the global transform `global`, whose scale does not count.
    /// Numbers that no camera can have are replaced by the nearest that work.
    pub fn new(camera: &Camera3D, global: Affine3, viewport: Vec2) -> Self {
        let viewport = if viewport.is_finite() {
            viewport.max(Vec2::ONE)
        } else {
            Vec2::ONE
        };
        Self {
            camera: camera.corrected(),
            position: global.translation,
            axes: view_axes(global.matrix3).unwrap_or(Mat3::IDENTITY),
            viewport,
            aspect: viewport.x / viewport.y,
        }
    }

    /// For a viewport that is shown with another shape than its size says:
    /// `aspect` is the width by the height on the screen.
    pub fn with_aspect(mut self, aspect: f32) -> Self {
        if aspect.is_finite() && aspect > 0.0 {
            self.aspect = aspect;
        }
        self
    }

    /// Half of what is seen: at a depth of 1 for a perspective, else at any.
    fn half(&self) -> Vec2 {
        let half = match self.camera.projection {
            Projection::Perspective => (self.camera.fov.to_radians() / 2.0).tan(),
            Projection::Orthogonal => self.camera.size / 2.0,
        };
        match self.camera.keep_aspect {
            KeepAspect::KeepWidth => Vec2::new(half, half / self.aspect),
            KeepAspect::KeepHeight => Vec2::new(half * self.aspect, half),
        }
    }

    /// How far right and up of the middle a point on the screen is, in the units
    /// of `half`.
    fn offset(&self, screen: Vec2) -> Vec2 {
        let n = screen / self.viewport * 2.0 - Vec2::ONE;
        Vec2::new(n.x, -n.y) * self.half()
    }

    fn to_world(&self, seen: Vec3) -> Vec3 {
        self.position + self.axes * seen
    }

    /// From the world to the space of the camera, which looks along -Z.
    fn to_camera(&self, world: Vec3) -> Vec3 {
        self.axes.transpose() * (world - self.position)
    }

    /// Where the ray through a point on the screen starts: at the camera, or for
    /// [`Projection::Orthogonal`] on the near plane.
    pub fn project_ray_origin(&self, screen: Vec2) -> Vec3 {
        match self.camera.projection {
            Projection::Perspective => self.position,
            Projection::Orthogonal => self.to_world(self.offset(screen).extend(-self.camera.near)),
        }
    }

    /// Where the ray through a point on the screen goes (length 1).
    pub fn project_ray_normal(&self, screen: Vec2) -> Vec3 {
        match self.camera.projection {
            Projection::Perspective => (self.axes * self.offset(screen).extend(-1.0)).normalize(),
            Projection::Orthogonal => -self.axes.z_axis,
        }
    }

    /// The point in the world that is seen at a point on the screen, `z_depth`
    /// metres in front of the camera, measured along its direction.
    pub fn project_position(&self, screen: Vec2, z_depth: f32) -> Vec3 {
        let offset = match self.camera.projection {
            Projection::Perspective => self.offset(screen) * z_depth,
            Projection::Orthogonal => self.offset(screen),
        };
        self.to_world(offset.extend(-z_depth))
    }

    /// Where on the screen a point in the world is seen. For one behind the
    /// camera that is a mirrored place: ask [`Self::is_position_behind`] first.
    ///
    /// A health bar above a 3D character:
    ///
    /// ```
    /// use rge_core::prelude::*;
    /// struct HealthBar { of: NodeId }
    /// impl Script for HealthBar {
    ///     fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
    ///         let Some(view) = ctx.tree.current_camera_3d_view() else { return };
    ///         let head = ctx.tree.global_position_3d(self.of) + vec3(0.0, 2.0, 0.0);
    ///         let at = view.unproject_position(head);
    ///         ctx.set_position(at);
    ///         ctx.node().visible = !view.is_position_behind(head);
    ///     }
    /// }
    /// ```
    ///
    /// The bar belongs into a `CanvasLayer`, so that no 2D camera moves it. With
    /// `follow_safe_area` the layer starts at the corner of the safe area:
    /// subtract [`SceneTree::viewport_safe_area`]`().position` then.
    pub fn unproject_position(&self, world: Vec3) -> Vec2 {
        let seen = self.to_camera(world);
        let at = match self.camera.projection {
            Projection::Perspective => {
                let depth = -seen.z;
                let depth = if depth.abs() < 1e-6 { 1e-6 } else { depth };
                seen.truncate() / depth
            }
            Projection::Orthogonal => seen.truncate(),
        };
        let n = at / self.half();
        (Vec2::new(n.x, -n.y) + Vec2::ONE) / 2.0 * self.viewport
    }

    /// Whether a point is behind the near plane, so that it is not seen.
    pub fn is_position_behind(&self, world: Vec3) -> bool {
        -self.to_camera(world).z < self.camera.near
    }

    /// Where the eye stands in the world.
    pub(crate) fn position(&self) -> Vec3 {
        self.position
    }

    pub(crate) fn near(&self) -> f32 {
        self.camera.near
    }

    pub(crate) fn far(&self) -> f32 {
        self.camera.far
    }

    pub(crate) fn is_orthogonal(&self) -> bool {
        self.camera.projection == Projection::Orthogonal
    }

    /// Half the larger side of the view: at depth 1 for perspective, else
    /// everywhere.
    pub(crate) fn half_extent(&self) -> f64 {
        let half = self.half();
        f64::from(half.x.max(half.y))
    }

    /// Minimal bounding sphere `(center, radius)` of the part of the view
    /// between `z0` and `z1` metres along its direction of view.
    pub(crate) fn slice_sphere(&self, z0: f32, z1: f32) -> (glam::DVec3, f64) {
        let half = self.half();
        let (hx, hy) = (f64::from(half.x), f64::from(half.y));
        let (z0, z1) = (f64::from(z0), f64::from(z1));
        let (c, r) = match self.camera.projection {
            Projection::Orthogonal => {
                let c = 0.5 * (z0 + z1);
                let dz = 0.5 * (z1 - z0);
                (c, (hx * hx + hy * hy + dz * dz).sqrt())
            }
            Projection::Perspective => {
                let k = hx * hx + hy * hy;
                let c_eq = 0.5 * (1.0 + k) * (z0 + z1);
                if c_eq > z1 {
                    (z1, k.sqrt() * z1)
                } else {
                    let dz = z1 - c_eq;
                    (c_eq, (k * z1 * z1 + dz * dz).sqrt())
                }
            }
        };
        let forward = (-self.axes.z_axis).as_dvec3();
        (self.position.as_dvec3() + forward * c, r)
    }

    /// Whether a sphere of `radius` around `center` can touch the view.
    /// Conservative: also `true` for some spheres that are just outside, near
    /// an edge or corner.
    pub(crate) fn sees_sphere(&self, center: Vec3, radius: f32) -> bool {
        if !self.position.is_finite() || !center.is_finite() || !radius.is_finite() {
            return true;
        }
        let delta = center.as_dvec3() - self.position.as_dvec3();
        let p = glam::DVec3::new(
            self.axes.x_axis.as_dvec3().dot(delta),
            self.axes.y_axis.as_dvec3().dot(delta),
            self.axes.z_axis.as_dvec3().dot(delta),
        );
        let depth = -p.z;
        let r = f64::from(radius.max(0.0));
        // Room for float rounding in the view and projection matrices far from
        // the origin.
        let world = center
            .abs()
            .max_element()
            .max(self.position.abs().max_element());
        let margin = r + (f64::from(world) + r) * (16.0 * f64::from(f32::EPSILON));
        let (near, far) = (f64::from(self.camera.near), f64::from(self.camera.far));
        // The depths of the picture are floats too: in the distance they are
        // coarse, and what is a bit beyond `far` can still be seen.
        let coarse = match self.camera.projection {
            Projection::Perspective => depth * depth / near,
            Projection::Orthogonal => depth.abs() + far,
        };
        let beyond = margin + coarse * (4.0 * f64::from(f32::EPSILON));
        if depth < near - margin || depth > far + beyond {
            return false;
        }
        let half = self.half();
        let (hx, hy) = (f64::from(half.x), f64::from(half.y));
        match self.camera.projection {
            Projection::Orthogonal => p.x.abs() <= hx + margin && p.y.abs() <= hy + margin,
            Projection::Perspective => {
                let nx = (1.0 + hx * hx).sqrt();
                let ny = (1.0 + hy * hy).sqrt();
                p.x.abs() - hx * depth <= margin * nx && p.y.abs() - hy * depth <= margin * ny
            }
        }
    }

    /// From the world to the space of the camera: x to the right, y up, and the
    /// camera looks along -Z.
    pub fn view_matrix(&self) -> Mat4 {
        let to_camera = self.axes.transpose();
        Affine3::from_mat3_translation(to_camera, to_camera * -self.position).into()
    }

    /// From the space of the camera to the clip space of wgpu: x and y from -1
    /// to 1 with y up, and depth from 0 at `near` to 1 at `far`.
    pub fn projection_matrix(&self) -> Mat4 {
        let (half, near, far) = (self.half(), self.camera.near, self.camera.far);
        match self.camera.projection {
            Projection::Perspective => {
                directx::perspective(2.0 * half.y.atan(), half.x / half.y, near, far)
            }
            Projection::Orthogonal => {
                directx::orthographic(-half.x, half.x, -half.y, half.y, near, far)
            }
        }
    }
}

/// Right, up and back of a camera, from where its Z and Y point: below parents
/// that are scaled, mirrored or skewed it still looks along its own -Z, and
/// what it shows is never mirrored.
fn view_axes(global: Mat3) -> Option<Mat3> {
    let back = global.z_axis.try_normalize()?;
    let up = global.y_axis.try_normalize()?;
    let right = up.cross(back).try_normalize()?;
    Some(Mat3::from_cols(right, back.cross(right), back))
}

impl SceneTree {
    /// The camera that the 3D world is seen through: the first `Camera3D` with
    /// `current == true` in tree order, else the first one. So a scene with a
    /// single camera needs no setting.
    pub fn current_camera_3d(&self) -> Option<NodeId> {
        let cameras = self.nodes_of(Tag::Camera3D);
        let is_current = |&&id: &&NodeId| self.camera_3d(id).is_some_and(|c| c.current);
        cameras.iter().find(is_current).or(cameras.first()).copied()
    }

    /// Looks through this `Camera3D` from now on: sets its `current` and clears
    /// that of all others.
    pub fn make_camera_3d_current(&mut self, id: NodeId) {
        if self.camera_3d(id).is_none() {
            let path = self.path_of(id);
            log::warn!("make_camera_3d_current: '{path}' is not a Camera3D");
            return;
        }
        for other in self.nodes_of(Tag::Camera3D).to_vec() {
            if let Some(c) = self.camera_3d_mut(other) {
                c.current = false;
            }
        }
        if let Some(c) = self.camera_3d_mut(id) {
            c.current = true;
        }
    }

    /// The settings of a `Camera3D`.
    pub fn camera_3d(&self, id: NodeId) -> Option<&Camera3D> {
        match &self.node(id)?.kind {
            NodeKind::Camera3D(c) => Some(c),
            _ => None,
        }
    }

    /// Like [`Self::camera_3d`], to change them.
    pub fn camera_3d_mut(&mut self, id: NodeId) -> Option<&mut Camera3D> {
        match &mut self.untouched_mut(id)?.kind {
            NodeKind::Camera3D(c) => Some(c),
            _ => None,
        }
    }

    /// What a `Camera3D` sees from where it is now, for rays and for places on
    /// the screen (see [`CameraView3D`]).
    pub fn camera_3d_view(&self, id: NodeId) -> Option<CameraView3D> {
        let camera = self.camera_3d(id)?;
        let global = self.global_transform_3d(id);
        let view = CameraView3D::new(camera, global, self.viewport_size());
        let scale = self.content_scale();
        // The viewport keeps the base size there while it fills any window: 3D
        // is drawn for the window's shape, not squeezed into it.
        if scale.mode == StretchMode::CanvasItems && scale.aspect == StretchAspect::Ignore {
            let screen = self.stretch().screen_size;
            return Some(view.with_aspect(screen.x / screen.y));
        }
        Some(view)
    }

    /// [`Self::camera_3d_view`] of [`Self::current_camera_3d`].
    pub fn current_camera_3d_view(&self) -> Option<CameraView3D> {
        self.camera_3d_view(self.current_camera_3d()?)
    }
}

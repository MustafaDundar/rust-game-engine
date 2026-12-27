//! What a 3D scene looks like: the whole state that a renderer needs for one
//! picture, and in which order to draw it.
//!
//! [`SceneTree::draw_list`] hands over everything, not what changed since the
//! last frame: a frame that is not drawn loses nothing. What changed is found by
//! comparing, and told by numbers: [`RenderWorld3D::revision`] and the versions
//! of meshes and materials.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::camera::rh::proj::directx;
use glam::{Affine3, Affine3A, Mat3, Mat4, Vec3, Vec3A, Vec4, Vec4Swizzles, vec4};

use crate::resources_3d::next_version;
use crate::transforms::Role;
use crate::{
    Aabb, AmbientLightSource, BackgroundMode, CameraView3D, Color, DirectionalLight3D,
    DirectionalShadowMode, Environment, Material3DId, MeshData, MeshId, MeshInstance3D, NodeId,
    NodeKind, OmniLight3D, SceneTree, ShadowCasting, SpotLight3D, StandardMaterial3D, ToneMapper,
    Transparency,
};

/// The 3D part of a [`crate::DrawList`]: what the current `Camera3D` sees,
/// behind everything that is 2D.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RenderScene3D {
    pub camera: CameraView3D,
    /// Linear, like all light here.
    pub background: Vec3,
    /// The light from all sides, energy included.
    pub ambient: Vec3,
    pub sun: Option<RenderSun3D>,
    /// The lamps whose light may be seen, at most [`MAX_LIGHTS_3D`].
    pub lights: Vec<RenderLight3D>,
    /// What shadows are made of, each a look at the world from a light: first
    /// those of the sun, then those of the lamps. At most [`MAX_SHADOW_VIEWS_3D`],
    /// and empty without shadows.
    pub shadow_views: Vec<RenderShadowView3D>,
    /// The width and height of the depth picture for the views of the sun, then
    /// of that for the lamps.
    pub shadow_sizes: [u32; 2],
    /// All is drawn as if its material were unshaded.
    pub unshaded: bool,
    pub msaa: Msaa,
    pub tonemap: RenderTonemap,
    pub world: Arc<RenderWorld3D>,
}

/// How smooth the edges of what is 3D are, see [`SceneTree::msaa_3d`] (Godot's
/// `Viewport.MSAA`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Msaa {
    /// A pixel shows what is in its middle: edges have steps.
    Disabled,
    /// It shows what is at four places in it.
    #[default]
    X4,
}

/// From light to the colors of the screen, as an [`Environment`] wants it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RenderTonemap {
    pub mode: ToneMapper,
    pub exposure: f32,
    /// What the curve needs that is the same for all pixels, for each mode
    /// something else: see `tonemap.wgsl` in `rge_render`.
    pub params: [f32; 4],
}

impl RenderTonemap {
    /// Numbers outside of their range are moved into it, and those that are not
    /// finite are the default.
    pub fn new(e: &Environment) -> Self {
        let default = Environment::default();
        let white = within(e.tonemap_white, default.tonemap_white, 1.0, 1000.0);
        let params = match e.tonemap_mode {
            ToneMapper::Linear => [0.0; 4],
            ToneMapper::Reinhardt => [white * white, 0.0, 0.0, 0.0],
            ToneMapper::Filmic => {
                let x = white;
                let above = x * (0.88 * x + 0.06) + 0.002;
                let below = x * (0.88 * x + 0.6) + 0.06;
                [above / below - 0.01 / 0.3, 0.0, 0.0, 0.0]
            }
            ToneMapper::Aces => {
                let x = 1.8 * white;
                let above = x * (x + 0.0245786) - 0.000090537;
                let below = x * (0.983729 * x + 0.432951) + 0.238081;
                [above / below, 0.0, 0.0, 0.0]
            }
            ToneMapper::Agx => {
                // A curve through middle grey, which stays as it is: one power
                // below it and a shoulder above, with the same slope there.
                const GREY: f32 = 0.18;
                let white = within(e.tonemap_agx_white, default.tonemap_agx_white, 2.0, 1000.0);
                let contrast = default.tonemap_agx_contrast;
                let contrast = within(e.tonemap_agx_contrast, contrast, 0.1, 10.0);
                let power = GREY.powf(contrast);
                let toe = (1.0 / GREY - 1.0) * power;
                let slope = contrast * GREY.powf(contrast - 1.0) * toe / (power + toe).powi(2);
                let shoulder = (white - GREY).powi(2) / (1.0 - GREY) * slope;
                [contrast, toe, slope, shoulder]
            }
        };
        Self {
            mode: e.tonemap_mode,
            exposure: within(e.tonemap_exposure, default.tonemap_exposure, 0.0, 1000.0),
            params,
        }
    }
}

/// The light of a `DirectionalLight3D`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RenderSun3D {
    /// Where it comes from: the way from any surface to the light (length 1).
    pub toward: Vec3,
    /// Linear, energy included.
    pub light: Vec3,
    /// How strong its reflections are.
    pub specular: f32,
    /// Its views are the parts of the way into the distance, the nearest first.
    pub shadow: Option<RenderShadow3D>,
    /// How far from the camera, along its direction of view, each part ends.
    /// Those that are not there end where the last one does.
    pub splits: [f32; 4],
    /// The same for where its shadows begin to fade; they end with the last part.
    pub fade_from: f32,
}

/// How a light throws shadows. All numbers are finite.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RenderShadow3D {
    /// Of [`RenderScene3D::shadow_views`]: one for each part of the sun, one for a
    /// spot up to 89 degrees half angle, and six for an omni light or a wider spot,
    /// which look along +X, -X, +Y, -Y, +Z and -Z.
    pub first: u32,
    pub count: u32,
    pub bias: f32,
    pub normal_bias: f32,
    /// More than 0, at most 1.
    pub opacity: f32,
    pub blur: f32,
}

/// The world as a light sees it, for one part of a depth picture.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RenderShadowView3D {
    /// From the world to a space that is seen along -Z.
    pub view: Mat4,
    /// From there to depths from 0 (near the light) to 1.
    pub projection: Mat4,
    /// Its place in the depth picture, in pixels from the top left: x, y and the
    /// width, which is also the height. What is seen reaches a few pixels beyond
    /// what gets light, for soft edges.
    pub rect: [u32; 3],
    /// How large a pixel is in the world: for a lamp one meter away from it, for
    /// the sun everywhere.
    pub texel: f32,
}

impl RenderShadowView3D {
    /// For [`RenderWorld3D::shadow_batches`].
    pub fn frustum(&self) -> Frustum3D {
        Frustum3D::new(self.view, self.projection)
    }
}

/// So many looks from lights are in one picture: four for the sun, and 64 for
/// lamps.
pub const MAX_SHADOW_VIEWS_3D: usize = 68;

/// So many lamps give light in one picture. A renderer has room for as many.
pub const MAX_LIGHTS_3D: usize = 32;

/// The light of an `OmniLight3D` or a `SpotLight3D`. All numbers are finite.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RenderLight3D {
    pub position: Vec3,
    /// Linear, energy included, as [`RenderSun3D::light`].
    pub light: Vec3,
    /// How strong its reflections are.
    pub specular: f32,
    /// More than 0.
    pub range: f32,
    pub attenuation: f32,
    /// `None` shines to all sides.
    pub cone: Option<RenderCone3D>,
    pub shadow: Option<RenderShadow3D>,
}

/// Where a `SpotLight3D` shines.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RenderCone3D {
    /// The way the light goes (length 1).
    pub direction: Vec3,
    /// The cosine of the angle from its middle to its side, less than 1.
    pub angle_cos: f32,
    pub attenuation: f32,
}

/// All that there is to draw in 3D, from wherever it is seen.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct RenderWorld3D {
    /// The visible ones, in tree order. Their mesh may be gone.
    pub instances: Vec<RenderInstance3D>,
    /// Those that were ever visible, until they are removed from
    /// [`SceneTree::meshes`].
    pub meshes: HashMap<MeshId, RenderMesh3D>,
    /// Those of all these meshes and of the nodes, each with its version: a
    /// number that no other state of any material has.
    pub materials: HashMap<Material3DId, (u64, StandardMaterial3D)>,
    /// Another number whenever anything here changed, never one from before nor
    /// one of another scene tree.
    pub revision: u64,
    /// The same for what is drawn with what: not when only transforms changed, or
    /// colors, textures and the like of a material.
    pub layout: u64,
}

/// See [`RenderWorld3D::meshes`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RenderMesh3D {
    /// A number that no other state of any mesh has.
    pub version: u64,
    pub data: Arc<MeshData>,
}

/// A visible `MeshInstance3D`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RenderInstance3D {
    /// From the space of the mesh to the world.
    pub transform: Affine3A,
    pub mesh: MeshId,
    /// Counts before the materials of the surfaces. Those that are gone do not.
    pub material_override: Material3DId,
    pub cast_shadow: ShadowCasting,
    /// The transform turns the mesh inside out: its triangles go around the
    /// other way.
    pub mirrored: bool,
}

impl RenderInstance3D {
    /// `None` for a transform that is not finite.
    fn new(transform: Affine3A, shown: &MeshInstance3D) -> Option<Self> {
        transform.is_finite().then(|| Self {
            transform,
            mesh: shown.mesh,
            material_override: shown.material_override,
            cast_shadow: shown.cast_shadow,
            mirrored: transform.matrix3.determinant() < 0.0,
        })
    }

    /// Whether it is drawn with the same things, wherever it is.
    fn is_like(&self, other: &Self) -> bool {
        let what = |i: &Self| (i.mesh, i.material_override, i.mirrored, i.cast_shadow);
        what(self) == what(other)
    }
}

impl RenderWorld3D {
    /// For tests that change what is in here themselves: afterwards nothing of
    /// it counts as known.
    pub fn mark_changed(&mut self) {
        self.revision = next_version();
        self.layout = next_version();
    }

    /// The material that counts: the override, else that of the surface, else
    /// the default one. One that is gone is none.
    fn material(&self, instance: &RenderInstance3D, of_surface: Material3DId) -> Material3DId {
        let mut wanted = [instance.material_override, of_surface].into_iter();
        let known = wanted.find(|id| self.materials.contains_key(id));
        known.unwrap_or(Material3DId::NONE)
    }

    /// Whether something here has a color only where light falls on it.
    fn needs_light(&self) -> bool {
        self.instances.iter().any(|i| {
            if i.cast_shadow == ShadowCasting::ShadowsOnly {
                return false;
            }
            let surfaces = self.meshes.get(&i.mesh).map(|m| &m.data.surfaces);
            surfaces.into_iter().flatten().any(|s| {
                let material = self.materials.get(&self.material(i, s.material));
                material.is_none_or(|(_, m)| {
                    m.shading_mode != crate::ShadingMode::Unshaded && !is_emissive(m)
                })
            })
        })
    }

    /// Takes over what changed among the visible nodes. Returns whether anything
    /// did, and whether the layout did.
    fn update_instances(
        world: &mut Arc<Self>,
        mut now: impl Iterator<Item = RenderInstance3D>,
    ) -> (bool, bool) {
        let mut same = 0;
        let different = loop {
            match now.next() {
                Some(i) if world.instances.get(same) == Some(&i) => same += 1,
                other => break other,
            }
        };
        if different.is_none() && same == world.instances.len() {
            return (false, false);
        }
        let instances = &mut Arc::make_mut(world).instances;
        let mut has_layout_changed = false;
        let mut at = same;
        for new in different.into_iter().chain(now) {
            match instances.get_mut(at) {
                Some(old) => {
                    has_layout_changed |= !old.is_like(&new);
                    *old = new;
                }
                None => {
                    has_layout_changed = true;
                    instances.push(new);
                }
            }
            at += 1;
        }
        has_layout_changed |= at < instances.len();
        instances.truncate(at);
        (true, has_layout_changed)
    }

    /// Takes over what changed in the registries. Returns whether anything did,
    /// and whether the layout did.
    fn update_resources(world: &mut Arc<Self>, tree: &mut SceneTree) -> (bool, bool) {
        let known = world.meshes.keys().map(|id| id.0);
        let shown = world.instances.iter().map(|i| i.mesh.0);
        let wanted: HashSet<u32> = known.chain(shown).collect();
        let (mut meshes, mut is_one_lost) = (Vec::new(), false);
        for id in wanted.into_iter().map(MeshId) {
            let known = world.meshes.get(&id);
            match tree.meshes.data(id) {
                Some((version, _)) if known.is_some_and(|m| m.version == version) => {}
                Some((version, data)) => {
                    let data = data.clone();
                    meshes.push((id, RenderMesh3D { version, data }));
                }
                None => is_one_lost |= known.is_some(),
            }
        }
        let mut has_layout_changed = is_one_lost || !meshes.is_empty();
        if has_layout_changed {
            let all = &mut Arc::make_mut(world).meshes;
            all.retain(|id, _| tree.meshes.get(*id).is_some());
            all.extend(meshes);
        }
        let mut has_changed = has_layout_changed;

        let known = world.materials.keys().map(|id| id.0);
        let overrides = world.instances.iter().map(|i| i.material_override.0);
        let surfaces = world.meshes.values().flat_map(|m| &m.data.surfaces);
        let shown = overrides.chain(surfaces.map(|s| s.material.0));
        let wanted: HashSet<u32> = known.chain(shown).collect();
        let (mut materials, mut is_one_lost) = (Vec::new(), false);
        for id in wanted.into_iter().map(Material3DId) {
            let known = world.materials.get(&id);
            match tree.materials_3d.all.get(id.0) {
                Some(now) if known.is_some_and(|(version, _)| *version == now.version) => {}
                Some(now) => {
                    // What the order goes by, and whether it needs light.
                    let kind = |m: &StandardMaterial3D| {
                        (m.transparency, m.cull_mode, m.shading_mode, is_emissive(m))
                    };
                    has_layout_changed |= known.is_none_or(|(_, m)| kind(m) != kind(&now.value));
                    materials.push((id, (now.version, now.value.clone())));
                }
                None => is_one_lost |= known.is_some(),
            }
        }
        if is_one_lost || !materials.is_empty() {
            let all = &mut Arc::make_mut(world).materials;
            all.retain(|id, _| tree.materials_3d.get(*id).is_some());
            all.extend(materials);
            has_changed = true;
        }
        (has_changed, has_layout_changed | is_one_lost)
    }

    /// What to draw for a view, in the right order and without what lies outside
    /// of it. `out` is kept for the next frame of the same view: an order that
    /// still holds is not made again. Returns `false` if nothing here and in the
    /// view changed since: then `out` stays as it is.
    pub fn batches(&self, view: &Frustum3D, out: &mut Batches3D) -> bool {
        let made_for = Some((self.revision, *view, false));
        if out.made_for == made_for {
            return false;
        }
        out.made_for = made_for;
        if out.sorted_for != Some((self.layout, false)) {
            out.sorted_for = Some((self.layout, false));
            self.sort(out, false);
        }
        let transform = |instance: u32| &self.instances[instance as usize].transform;
        out.instances.clear();
        out.opaque.clear();
        for Group { batch, aabb } in &out.groups {
            let first = out.instances.len() as u32;
            let all = &out.order[batch.first as usize..][..batch.count as usize];
            let seen = |&i: &u32| view.is_visible(aabb, transform(i));
            out.instances.extend(all.iter().copied().filter(seen));
            let count = out.instances.len() as u32 - first;
            if count > 0 {
                out.opaque.push(Batch3D {
                    first,
                    count,
                    ..*batch
                });
            }
        }
        // Whole surfaces, by the middle of their box. Among equal ones the order
        // stays that of the tree.
        let all = out.blended.iter();
        let seen = all.filter(|s| view.is_visible(&s.aabb, transform(s.instance)));
        let seen: Vec<&Surface> = seen.collect();
        let order = sorted(seen.iter().map(|s| {
            let middle = transform(s.instance).transform_point3(s.aabb.center());
            farthest_first(view.depth(middle)).into()
        }));
        out.transparent.clear();
        for i in order {
            let (s, first) = (seen[i], out.instances.len() as u32);
            match out.transparent.last_mut() {
                Some(last) if last.is_like(&s.batch) => last.count += 1,
                _ => out.transparent.push(Batch3D { first, ..s.batch }),
            }
            out.instances.push(s.instance);
        }
        true
    }

    /// What to draw for a look from a light: the opaque surfaces of all that
    /// throws shadows, all of them in `out.opaque`. Orthographic views do not
    /// cull at the near plane, so casters closer to the sun still throw shadows.
    /// Otherwise as [`Self::batches`]; keep an `out` for each view.
    pub fn shadow_batches(&self, view: &Frustum3D, out: &mut Batches3D) -> bool {
        let made_for = Some((self.revision, *view, true));
        if out.made_for == made_for {
            return false;
        }
        out.made_for = made_for;
        if out.sorted_for != Some((self.layout, true)) {
            out.sorted_for = Some((self.layout, true));
            self.sort(out, true);
        }
        let transform = |instance: u32| &self.instances[instance as usize].transform;
        let cull_near = !view.orthographic;
        out.instances.clear();
        out.opaque.clear();
        out.transparent.clear();
        for Group { batch, aabb } in &out.groups {
            let first = out.instances.len() as u32;
            let all = &out.order[batch.first as usize..][..batch.count as usize];
            let seen = |&i: &u32| view.is_visible_for(aabb, transform(i), cull_near);
            out.instances.extend(all.iter().copied().filter(seen));
            let count = out.instances.len() as u32 - first;
            if count > 0 {
                out.opaque.push(Batch3D {
                    first,
                    count,
                    ..*batch
                });
            }
        }
        true
    }

    /// Finds all surfaces, puts the opaque ones into groups that need the same
    /// things on the GPU and keeps the others for [`Self::batches`].
    fn sort(&self, out: &mut Batches3D, for_shadows: bool) {
        // With what comes first in the order in the highest bits.
        let (mut opaque, mut keys) = (Vec::new(), Vec::new());
        out.blended.clear();
        for (i, instance) in self.instances.iter().enumerate() {
            let skip = match for_shadows {
                true => instance.cast_shadow == ShadowCasting::Off,
                false => instance.cast_shadow == ShadowCasting::ShadowsOnly,
            };
            if skip {
                continue;
            }
            let Some(mesh) = self.meshes.get(&instance.mesh) else {
                continue;
            };
            let double_sided = for_shadows && instance.cast_shadow == ShadowCasting::DoubleSided;
            for (surface, data) in mesh.data.surfaces.iter().enumerate() {
                let material = self.material(instance, data.material);
                let batch = Batch3D {
                    mesh: instance.mesh,
                    surface: surface as u32,
                    material,
                    mirrored: instance.mirrored,
                    double_sided,
                    first: 0,
                    count: 1,
                };
                let surface = Surface {
                    batch,
                    instance: i as u32,
                    aabb: data.aabb,
                };
                let material = self.materials.get(&material).map(|(_, m)| m);
                match material.map_or(Transparency::Disabled, |m| m.transparency) {
                    Transparency::Disabled | Transparency::AlphaScissor => {
                        let cull_mode = material.map(|m| m.cull_mode).unwrap_or_default();
                        let mut key = u128::from(batch.double_sided);
                        key = key << 2 | (cull_mode as u128);
                        key = key << 32 | u128::from(batch.material.0);
                        key = key << 32 | u128::from(batch.mesh.0);
                        key = key << 32 | u128::from(batch.surface);
                        keys.push(key << 1 | u128::from(batch.mirrored));
                        opaque.push(surface);
                    }
                    Transparency::Alpha if !for_shadows => out.blended.push(surface),
                    Transparency::Alpha => {}
                }
            }
        }
        out.order.clear();
        out.groups.clear();
        for i in sorted(keys.into_iter()) {
            let (s, first) = (&opaque[i], out.order.len() as u32);
            match out.groups.last_mut() {
                Some(last) if last.batch.is_like(&s.batch) => last.batch.count += 1,
                _ => out.groups.push(Group {
                    batch: Batch3D { first, ..s.batch },
                    aabb: s.aabb,
                }),
            }
            out.order.push(s.instance);
        }
    }
}

/// Where to find what has these keys, the lowest first and equal ones as they
/// come. (Both lists use this one, since each sort of another type adds some
/// 8 KB to a game in a browser.)
fn sorted(keys: impl Iterator<Item = u128>) -> impl Iterator<Item = usize> {
    let mut all: Vec<(u128, u32)> = keys.zip(0..).collect();
    all.sort_unstable();
    all.into_iter().map(|(_, i)| i as usize)
}

/// A number that falls while `depth` grows, in the order of `f32::total_cmp`.
fn farthest_first(depth: f32) -> u32 {
    let bits = depth.to_bits();
    // Negative ones grow with their bits, the others the other way round.
    if depth.is_sign_negative() {
        bits
    } else {
        !bits & !(1 << 31)
    }
}

/// What a view sees: that of a camera ([`CameraView3D::frustum`]), or of
/// something else that looks at the same world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frustum3D {
    /// From the world to clip space, whose sides are those of the view.
    clip: Mat4,
    /// The dot product with a point (w = 1) is how far away it is.
    depth: Vec4,
    /// Orthographic views do not cull at the near plane for shadows.
    orthographic: bool,
}

impl Frustum3D {
    /// `view` leads into a space with y up that is seen along -Z, `projection`
    /// from there to depths from 0 to 1.
    pub fn new(view: Mat4, projection: Mat4) -> Self {
        Self {
            clip: projection * view,
            depth: -view.row(2),
            orthographic: projection.row(3) == Vec4::W,
        }
    }

    /// How far a point is along the direction of view. Negative behind the eye.
    pub fn depth(&self, point: Vec3) -> f32 {
        self.depth.dot(point.extend(1.0))
    }

    /// Whether something in this box can be seen, which `transform` moves to the
    /// world. Also `true` for some boxes that are just outside, near an edge.
    pub fn is_visible(&self, aabb: &Aabb, transform: &Affine3A) -> bool {
        self.is_visible_for(aabb, transform, true)
    }

    fn is_visible_for(&self, aabb: &Aabb, transform: &Affine3A, cull_near: bool) -> bool {
        // The box around it in the world: its middle, and from there to its
        // sides.
        let (m, t) = (transform.matrix3, transform.translation);
        let (middle, half) = (Vec3A::from(aabb.center()), Vec3A::from(aabb.size * 0.5));
        let axes = [m.x_axis.abs(), m.y_axis.abs(), m.z_axis.abs()];
        let reach = |v: Vec3A| axes[0] * v.x + axes[1] * v.y + axes[2] * v.z;
        let half = reach(half);
        // The largest numbers in all this, for what rounding does to them.
        let most = (reach(middle.abs()) + t.abs() + half).extend(1.0);
        let middle = (m * middle + t).extend(1.0);

        // Of a point p in clip space -p.w <= x, y <= p.w and 0 <= z <= p.w. The
        // last lane never leaves out anything that the others do not.
        let c = self.clip;
        let middle = c * middle;
        let mut error = c.x_axis.abs() * most.x + c.y_axis.abs() * most.y;
        error += c.z_axis.abs() * most.z + c.w_axis.abs();
        error = (error + error.wwww()) * (8.0 * f32::EPSILON);
        let is_outside = |side: fn(Vec4) -> Vec4| {
            // How far inside the middle is, and how much farther a corner.
            let mut most = side(middle) + error;
            most += side(c.x_axis).abs() * half.x;
            most += side(c.y_axis).abs() * half.y;
            most += side(c.z_axis).abs() * half.z;
            most.cmplt(Vec4::ZERO).any()
        };
        // Left, bottom and (when asked) near; right, top and far.
        let low = if cull_near {
            is_outside(|v| vec4(v.w, v.w, 0.0, v.w) + v)
        } else {
            is_outside(|v| vec4(v.w + v.x, v.w + v.y, 0.0, v.w + v.w))
        };
        !low && !is_outside(|v| v.wwww() - v)
    }
}

impl CameraView3D {
    /// For [`RenderWorld3D::batches`].
    pub fn frustum(&self) -> Frustum3D {
        Frustum3D::new(self.view_matrix(), self.projection_matrix())
    }
}

/// What is drawn with one call: a surface of a mesh with a material, at the
/// places of `count` instances, from [`Batches3D::instances`]`[first]` on.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Batch3D {
    pub mesh: MeshId,
    /// Which of the [`MeshData::surfaces`].
    pub surface: u32,
    /// It is in [`RenderWorld3D::materials`], or [`Material3DId::NONE`]: the
    /// default one.
    pub material: Material3DId,
    pub mirrored: bool,
    /// For shadows: both sides of the triangles count, whatever the material
    /// says.
    pub double_sided: bool,
    pub first: u32,
    pub count: u32,
}

impl Batch3D {
    /// Whether one call can draw both.
    fn is_like(&self, other: &Self) -> bool {
        let what = |b: &Self| (b.mesh, b.surface, b.material, b.mirrored, b.double_sided);
        what(self) == what(other)
    }
}

/// What a view draws: first `opaque`, then `transparent`, both in this order.
/// From [`RenderWorld3D::batches`], one for each view.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct Batches3D {
    /// Indexes into [`RenderWorld3D::instances`].
    pub instances: Vec<u32>,
    pub opaque: Vec<Batch3D>,
    /// The farthest first.
    pub transparent: Vec<Batch3D>,
    /// The revision, view and kind (shadow or not) that all this was made for.
    made_for: Option<(u64, Frustum3D, bool)>,
    /// The layout and kind that all below was made for, whatever the view sees of it.
    sorted_for: Option<(u64, bool)>,
    /// What `opaque` is made of, with instances in `order`.
    groups: Vec<Group>,
    order: Vec<u32>,
    /// What `transparent` is made of, in tree order.
    blended: Vec<Surface>,
}

/// One surface of all instances that can be drawn at once.
#[derive(Clone, Debug)]
struct Group {
    batch: Batch3D,
    /// Around the surface, in the space of the mesh.
    aabb: Aabb,
}

/// One surface of one instance.
#[derive(Clone, Debug)]
struct Surface {
    /// Without its place in the list.
    batch: Batch3D,
    instance: u32,
    /// In the space of the mesh.
    aabb: Aabb,
}

/// What [`SceneTree::draw_list`] meets on its way through the tree: the visible
/// nodes that matter in 3D.
#[derive(Default)]
pub(crate) struct Found3D {
    /// Those with a mesh.
    pub meshes: Vec<(NodeId, MeshInstance3D)>,
    /// The first one, and whether there are more.
    pub sun: Option<NodeId>,
    pub has_more_suns: bool,
    /// The lamps, in tree order.
    pub lights: Vec<NodeId>,
    pub environment: Option<NodeId>,
}

/// What a scene tree keeps from one draw list to the next.
#[derive(Default)]
pub(crate) struct Drawn3D {
    world: Arc<RenderWorld3D>,
    /// `Registry::changed` of the meshes and materials that `world` was made of.
    resources: (u64, u64),
    /// The layout that was last looked at in vain for something without light.
    checked: u64,
    /// Kept lamp shadow sizes from the last draw list, for tie hysteresis.
    lamp_shadows: Vec<LampShadowLast>,
    warned: Warned,
}

/// Last frame's shadow allocation for one lamp node.
#[derive(Clone, Copy)]
struct LampShadowLast {
    node: NodeId,
    views: u32,
    tile_px: u32,
}

/// Each of these is said once.
#[derive(Default)]
struct Warned {
    suns: bool,
    lights: bool,
    shadow_views: bool,
    light: bool,
    camera: bool,
}

/// Margin in pixels on each side of a shadow square for soft-edge filtering.
const SHADOW_MARGIN_PX: f64 = 4.0;
/// Smallest square for a lamp shadow view in the positional shadow picture.
const MIN_LAMP_TILE_PX: u32 = 64;
/// Room for lamp views after the four parts of the sun.
const MAX_LAMP_SHADOW_VIEWS: usize = MAX_SHADOW_VIEWS_3D - 4;
/// Spot lights wider than this half angle use six omni-style views instead of
/// one perspective view.
const MAX_SPOT_SHADOW_ANGLE: f32 = 89.0;
/// Score factor by which a lamp must beat a previously kept or larger lamp
/// before it takes its place or square size.
const SHADOW_HYSTERESIS: f64 = 1.5;

/// `(right, up, back)` for the six faces of an omni light: +X, -X, +Y, -Y, +Z, -Z.
const OMNI_FACES: [(Vec3, Vec3, Vec3); 6] = [
    (Vec3::Z, Vec3::Y, Vec3::NEG_X),
    (Vec3::NEG_Z, Vec3::Y, Vec3::X),
    (Vec3::X, Vec3::Z, Vec3::NEG_Y),
    (Vec3::X, Vec3::NEG_Z, Vec3::Y),
    (Vec3::NEG_X, Vec3::Y, Vec3::NEG_Z),
    (Vec3::X, Vec3::Y, Vec3::Z),
];

/// Shadow settings of a lamp that passed culling and wants shadows.
#[derive(Clone, Copy)]
struct LampShadowSpec {
    node: NodeId,
    bias: f32,
    normal_bias: f32,
    opacity: f32,
    blur: f32,
    /// `Some(radians)` for a single-view spot, `None` for six omni-style views.
    spot_half_angle: Option<f32>,
}

/// Clamps a shadow picture size to `256..=8192` and rounds down to a power of two.
fn shadow_size(size: u32) -> u32 {
    1 << size.clamp(256, 8192).ilog2()
}

/// Right-handed `(right, up, back)` for a light looking along `-back`.
fn light_basis(back: Vec3) -> (Vec3, Vec3, Vec3) {
    let ref_up = if back.y.abs() < 0.99 {
        Vec3::Y
    } else {
        Vec3::Z
    };
    let right = ref_up.cross(back).normalize();
    let up = back.cross(right).normalize();
    (right, up, back)
}

/// Fills the shadow fields of `sun` and appends its views to `views`.
fn sun_shadows(
    light: &DirectionalLight3D,
    sun: &mut RenderSun3D,
    camera: &CameraView3D,
    atlas: u32,
    views: &mut Vec<RenderShadowView3D>,
) {
    if !light.shadow_enabled || sun.light == Vec3::ZERO || !camera.position().is_finite() {
        return;
    }
    let default = DirectionalLight3D::default();
    let opacity = within(light.shadow_opacity, default.shadow_opacity, 0.0, 1.0);
    if opacity <= 0.0 {
        return;
    }
    let max_distance = within(
        light.directional_shadow_max_distance,
        default.directional_shadow_max_distance,
        0.0,
        1e6,
    );
    let near = camera.near();
    let end = max_distance.min(camera.far());
    if end <= near {
        return;
    }
    let bias = within(light.shadow_bias, default.shadow_bias, 0.0, 10.0);
    let normal_bias = within(
        light.shadow_normal_bias,
        default.shadow_normal_bias,
        0.0,
        10.0,
    );
    let blur = within(light.shadow_blur, default.shadow_blur, 0.0, 10.0);
    let fade_start = within(
        light.directional_shadow_fade_start,
        default.directional_shadow_fade_start,
        0.0,
        1.0,
    );

    let range = end - near;
    let at = |f: f32| (near + range * f).clamp(near, end);
    let half = atlas / 2;
    let (count, splits, rects) = match light.directional_shadow_mode {
        DirectionalShadowMode::Orthogonal => (1usize, [end; 4], [[0, 0, atlas]; 4]),
        DirectionalShadowMode::Parallel2Splits => {
            let s1 = within(
                light.directional_shadow_split_1,
                default.directional_shadow_split_1,
                0.0,
                1.0,
            );
            (
                2,
                [at(s1), end, end, end],
                [[0, 0, half], [half, 0, half], [0; 3], [0; 3]],
            )
        }
        DirectionalShadowMode::Parallel4Splits => {
            let mut s = [
                within(
                    light.directional_shadow_split_1,
                    default.directional_shadow_split_1,
                    0.0,
                    1.0,
                ),
                within(
                    light.directional_shadow_split_2,
                    default.directional_shadow_split_2,
                    0.0,
                    1.0,
                ),
                within(
                    light.directional_shadow_split_3,
                    default.directional_shadow_split_3,
                    0.0,
                    1.0,
                ),
            ];
            s.sort_unstable_by(f32::total_cmp);
            (
                4,
                [at(s[0]), at(s[1]), at(s[2]), end],
                [
                    [0, 0, half],
                    [half, 0, half],
                    [0, half, half],
                    [half, half, half],
                ],
            )
        }
    };

    let back = if sun.toward.is_finite() && sun.toward.length_squared() > 0.5 {
        sun.toward.normalize()
    } else {
        Vec3::Z
    };
    let (right, up, back) = light_basis(back);
    let (r, u, b) = (right.as_dvec3(), up.as_dvec3(), back.as_dvec3());

    let mut made = Vec::with_capacity(count);
    for i in 0..count {
        let z0 = if i == 0 { near } else { splits[i - 1] };
        let z1 = splits[i];
        let (center, radius) = camera.slice_sphere(z0, z1);
        if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return;
        }
        let rect = rects[i];
        let tile_px = f64::from(rect[2]);
        // Reserve margin on every side for filtering plus 0.5 px per side for
        // whole-texel snapping of the sphere center.
        let usable_px = tile_px - 2.0 * SHADOW_MARGIN_PX - 1.0;
        let texel = (2.0 * radius) / usable_px;
        let half_extent = 0.5 * tile_px * texel;

        let lx = center.dot(r);
        let ly = center.dot(u);
        let lz = center.dot(b);
        let snapped_lx = (lx / texel).round() * texel;
        let snapped_ly = (ly / texel).round() * texel;

        let world_scale = center.abs().max_element();
        let pad = (0.01 * radius).max(world_scale * 32.0 * f64::from(f32::EPSILON));
        let eye_lz = lz + 2.0 * radius + pad;
        let far_z = 3.0 * radius + 2.0 * pad;

        let view = Mat4::from_cols(
            Vec4::new(right.x, up.x, back.x, 0.0),
            Vec4::new(right.y, up.y, back.y, 0.0),
            Vec4::new(right.z, up.z, back.z, 0.0),
            Vec4::new(-snapped_lx as f32, -snapped_ly as f32, -eye_lz as f32, 1.0),
        );
        let h = half_extent as f32;
        let projection = directx::orthographic(-h, h, -h, h, 0.0, far_z as f32);
        let texel = texel as f32;
        if !view.is_finite() || !projection.is_finite() || !texel.is_finite() || texel <= 0.0 {
            return;
        }
        made.push(RenderShadowView3D {
            view,
            projection,
            rect,
            texel,
        });
    }

    let first = views.len() as u32;
    views.extend(made);
    sun.shadow = Some(RenderShadow3D {
        first,
        count: count as u32,
        bias,
        normal_bias,
        opacity,
        blur,
    });
    sun.splits = splits;
    sun.fade_from = (end * fade_start).clamp(near, end);
}

/// How near to a lamp things begin to throw shadows. It grows with long ranges:
/// depths far away from it would be too coarse otherwise.
fn lamp_near(range: f32) -> f32 {
    (range * 0.005).min(0.05).max(range * 5e-4)
}

fn lamp_shadow_importance(l: &RenderLight3D, camera: &CameraView3D) -> f64 {
    if l.light == Vec3::ZERO {
        return 0.0;
    }
    let (middle, radius) = lit_sphere(l);
    let r = f64::from(radius);
    let scale = if camera.is_orthogonal() {
        r / camera.half_extent()
    } else {
        let dist = middle.as_dvec3().distance(camera.position().as_dvec3());
        r / (dist + 0.25)
    };
    let score = scale * scale;
    if score.is_finite() && score > 0.0 {
        score
    } else {
        0.0
    }
}

/// Decodes a Morton-order unit offset into a square rect inside the lamp atlas.
fn morton_rect(offset: u32, tile_px: u32) -> [u32; 3] {
    let (mut x, mut y) = (0u32, 0u32);
    for bit in 0..8 {
        x |= ((offset >> (2 * bit)) & 1) << bit;
        y |= ((offset >> (2 * bit + 1)) & 1) << bit;
    }
    [x * MIN_LAMP_TILE_PX, y * MIN_LAMP_TILE_PX, tile_px]
}

fn spot_shadow_view(
    position: Vec3,
    direction: Vec3,
    half_angle: f32,
    near: f32,
    far: f32,
    rect: [u32; 3],
) -> RenderShadowView3D {
    let tile_px = f64::from(rect[2]);
    let proj_tan = f64::from(half_angle.tan()) * tile_px / (tile_px - 2.0 * SHADOW_MARGIN_PX);
    let fov = (2.0 * proj_tan.atan()) as f32;
    let texel = (2.0 * proj_tan / tile_px) as f32;
    let back = if direction.is_finite() && direction.length_squared() > 0.5 {
        -direction.normalize()
    } else {
        Vec3::Z
    };
    let (right, up, back) = light_basis(back);
    let to_light = Mat3::from_cols(right, up, back).transpose();
    let view: Mat4 = Affine3::from_mat3_translation(to_light, to_light * -position).into();
    let projection = directx::perspective(fov, 1.0, near, far);
    RenderShadowView3D {
        view,
        projection,
        rect,
        texel,
    }
}

fn omni_shadow_view(
    position: Vec3,
    (right, up, back): (Vec3, Vec3, Vec3),
    near: f32,
    far: f32,
    rect: [u32; 3],
) -> RenderShadowView3D {
    let tile_px = f64::from(rect[2]);
    let proj_tan = tile_px / (tile_px - 2.0 * SHADOW_MARGIN_PX);
    let fov = (2.0 * proj_tan.atan()) as f32;
    let texel = (2.0 * proj_tan / tile_px) as f32;
    let to_light = Mat3::from_cols(right, up, back).transpose();
    let view: Mat4 = Affine3::from_mat3_translation(to_light, to_light * -position).into();
    let projection = directx::perspective(fov, 1.0, near, far);
    RenderShadowView3D {
        view,
        projection,
        rect,
        texel,
    }
}

/// Allocates power-of-two squares in the lamp shadow picture, populates
/// `lights[*].shadow` and appends views to `views`. Returns `true` if any
/// shadow-casting lamp had to be dropped for lack of views or room.
fn lamp_shadows(
    lights: &mut [RenderLight3D],
    specs: &[Option<LampShadowSpec>],
    camera: &CameraView3D,
    atlas: u32,
    last: &mut Vec<LampShadowLast>,
    views: &mut Vec<RenderShadowView3D>,
) -> bool {
    if !camera.position().is_finite() {
        last.clear();
        return false;
    }
    struct Candidate {
        light_idx: usize,
        spec: LampShadowSpec,
        views: u32,
        importance: f64,
        was_kept: bool,
        prev_tile_px: u32,
        tile_px: u32,
    }
    let mut candidates = Vec::new();
    for (light_idx, (lamp, spec)) in lights.iter().zip(specs).enumerate() {
        let Some(spec) = *spec else {
            continue;
        };
        let view_count = if spec.spot_half_angle.is_some() { 1 } else { 6 };
        let prev = last.iter().find(|p| p.node == spec.node);
        let prev_tile_px = prev
            .filter(|p| p.views == view_count)
            .map_or(0, |p| p.tile_px);
        candidates.push(Candidate {
            light_idx,
            spec,
            views: view_count,
            importance: lamp_shadow_importance(lamp, camera),
            was_kept: prev.is_some(),
            prev_tile_px,
            tile_px: MIN_LAMP_TILE_PX,
        });
    }
    if candidates.is_empty() {
        last.clear();
        return false;
    }
    let rank_score = |c: &Candidate| {
        if c.was_kept {
            c.importance * SHADOW_HYSTERESIS
        } else {
            c.importance
        }
    };
    candidates.sort_unstable_by(|a, b| {
        rank_score(b)
            .total_cmp(&rank_score(a))
            .then(b.importance.total_cmp(&a.importance))
            .then(a.light_idx.cmp(&b.light_idx))
    });

    let grid = atlas / MIN_LAMP_TILE_PX;
    let max_slots = grid * grid;
    let max_views = (MAX_LAMP_SHADOW_VIEWS as u32).min(max_slots);
    let mut used_views = 0u32;
    let wanted = candidates.len();
    // Where an omni light has no room, a spot after it may still have.
    candidates.retain(|c| {
        let fits = used_views + c.views <= max_views;
        used_views += if fits { c.views } else { 0 };
        fits
    });
    let overflow = candidates.len() < wanted;
    if candidates.is_empty() {
        last.clear();
        return overflow;
    }

    // Grow squares by powers of two, favoring lamps that matter most per unit
    // of atlas area spent, with hysteresis toward each lamp's last square size.
    let mut used_units = used_views;
    loop {
        let mut best: Option<(usize, f64)> = None;
        for (idx, c) in candidates.iter().enumerate() {
            if c.tile_px >= atlas {
                continue;
            }
            let side_units = c.tile_px / MIN_LAMP_TILE_PX;
            let extra = 3 * c.views * side_units * side_units;
            if used_units + extra > max_slots {
                continue;
            }
            let area = f64::from(c.views) * f64::from(c.tile_px) * f64::from(c.tile_px);
            let boost = if c.tile_px < c.prev_tile_px {
                SHADOW_HYSTERESIS
            } else {
                1.0
            };
            let priority = (c.importance * boost) / area;
            let better = match best {
                None => true,
                Some((bi, bp)) => {
                    let ord = priority
                        .total_cmp(&bp)
                        .then_with(|| c.importance.total_cmp(&candidates[bi].importance))
                        .then_with(|| candidates[bi].light_idx.cmp(&c.light_idx));
                    ord.is_gt()
                }
            };
            if better {
                best = Some((idx, priority));
            }
        }
        let Some((idx, _)) = best else {
            break;
        };
        let c = &mut candidates[idx];
        let side_units = c.tile_px / MIN_LAMP_TILE_PX;
        used_units += 3 * c.views * side_units * side_units;
        c.tile_px *= 2;
    }

    // Pack descending by square size in Morton order: exact, zero overlap.
    candidates.sort_unstable_by(|a, b| {
        b.tile_px
            .cmp(&a.tile_px)
            .then(a.light_idx.cmp(&b.light_idx))
    });
    last.clear();
    let mut offset = 0u32;
    for c in &candidates {
        let lamp = &mut lights[c.light_idx];
        let side_units = c.tile_px / MIN_LAMP_TILE_PX;
        let tile_units = side_units * side_units;
        let first = views.len() as u32;
        let near = lamp_near(lamp.range);
        let far = lamp.range;
        if let (Some(half_angle), Some(cone)) = (c.spec.spot_half_angle, lamp.cone) {
            let rect = morton_rect(offset, c.tile_px);
            offset += tile_units;
            views.push(spot_shadow_view(
                lamp.position,
                cone.direction,
                half_angle,
                near,
                far,
                rect,
            ));
        } else {
            for face in OMNI_FACES {
                let rect = morton_rect(offset, c.tile_px);
                offset += tile_units;
                views.push(omni_shadow_view(lamp.position, face, near, far, rect));
            }
        }
        lamp.shadow = Some(RenderShadow3D {
            first,
            count: c.views,
            bias: c.spec.bias,
            normal_bias: c.spec.normal_bias,
            opacity: c.spec.opacity,
            blur: c.spec.blur,
        });
        last.push(LampShadowLast {
            node: c.spec.node,
            views: c.views,
            tile_px: c.tile_px,
        });
    }
    overflow
}

/// Clamps finite values into `min..=max`, replacing non-finite ones with `default`.
fn within(value: f32, default: f32, min: f32, max: f32) -> f32 {
    match value.is_finite() {
        true => value.clamp(min, max),
        false => default,
    }
}

/// Whether a material gives light of its own.
fn is_emissive(m: &StandardMaterial3D) -> bool {
    m.emission_enabled
        && (light(m.emission, m.emission_energy_multiplier) != Vec3::ZERO
            || (m.emission_operator == crate::EmissionOperator::Add
                && m.emission_texture != crate::TextureId::WHITE
                && m.emission_energy_multiplier.is_finite()
                && m.emission_energy_multiplier > 0.0))
}

/// A sphere around all that a lamp can light: its middle and radius. That of a
/// narrow cone is much smaller than the range.
fn lit_sphere(l: &RenderLight3D) -> (Vec3, f32) {
    let Some(cone) = &l.cone else {
        return (l.position, l.range);
    };
    let cos = cone.angle_cos;
    let (ahead, radius) = if cos >= std::f32::consts::FRAC_1_SQRT_2 {
        // Through the tip and the rim.
        (0.5 / cos, 0.5 / cos)
    } else if cos > 0.0 {
        // Around the rim.
        (cos, (1.0 - cos * cos).sqrt())
    } else {
        return (l.position, l.range);
    };
    // A bit more, for rounding.
    let middle = l.position + cone.direction * (ahead * l.range);
    (middle, radius * l.range * 1.001)
}

/// Keeps the [`MAX_LIGHTS_3D`] lamps that matter most from `eye`, in their
/// original tree order.
fn keep_lights<T>(seen: Vec<(RenderLight3D, T)>, eye: Vec3) -> (Vec<RenderLight3D>, Vec<T>) {
    let eye = eye.as_dvec3();
    let score = |l: &RenderLight3D| {
        let brightness = f64::from(l.light.max_element());
        let range = f64::from(l.range);
        let reach = if eye.is_finite() {
            let distance = l.position.as_dvec3().distance(eye);
            range / (distance + 1.0)
        } else {
            range
        };
        brightness * reach * reach
    };
    let mut ranked: Vec<(f64, usize, RenderLight3D, T)> = seen
        .into_iter()
        .enumerate()
        .map(|(i, (l, extra))| (score(&l), i, l, extra))
        .collect();
    ranked.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    ranked.truncate(MAX_LIGHTS_3D);
    ranked.sort_unstable_by_key(|&(_, i, _, _)| i);
    let mut lights = Vec::with_capacity(ranked.len());
    let mut extras = Vec::with_capacity(ranked.len());
    for (_, _, l, extra) in ranked {
        lights.push(l);
        extras.push(extra);
    }
    (lights, extras)
}

/// Linear. Energies and colors that make no sense are none.
fn light(color: Color, energy: f32) -> Vec3 {
    let sane = |v: f32| match v.is_finite() {
        true => v.max(0.0),
        false => 0.0,
    };
    // Linear numbers of huge ones would be too large for an `f32`.
    let sane_color = |v: f32| sane(v).min(1e4);
    let [r, g, b] = [color.r, color.g, color.b].map(sane_color);
    let [r, g, b, _] = Color::rgb(r, g, b).to_linear();
    let light = Vec3::new(r, g, b) * sane(energy);
    // So that sums and products of it stay finite.
    light.min(Vec3::splat(1e9))
}

impl SceneTree {
    /// The 3D part of a draw list. `None` without a camera.
    pub(crate) fn render_scene_3d(&mut self, found: Found3D) -> Option<RenderScene3D> {
        if self.disable_3d {
            return None;
        }
        // The list of cameras would cost something in each 2D game.
        let camera = match self.may_have_3d() {
            true => self.current_camera_3d_view(),
            false => None,
        };
        let Some(camera) = camera else {
            if !found.meshes.is_empty() && !self.drawn_3d.warned.camera {
                self.drawn_3d.warned.camera = true;
                log::warn!("3D nodes are only drawn with a Camera3D");
            }
            return None;
        };
        let mut drawn = std::mem::take(&mut self.drawn_3d);
        self.update_world_3d(&mut drawn, &found.meshes);

        let environment = found.environment.and_then(|id| self.environment(id));
        let background = match environment.map(|e| (e.background_mode, e.background_color)) {
            Some((BackgroundMode::Color, color)) => color,
            Some((BackgroundMode::ClearColor, _)) | None => self.clear_color,
        };
        let background = light(background, 1.0);
        let ambient = environment.map_or(Vec3::ZERO, |e| match e.ambient_light_source {
            AmbientLightSource::Background => background,
            AmbientLightSource::Disabled => Vec3::ZERO,
            AmbientLightSource::Color => light(e.ambient_light_color, e.ambient_light_energy),
        });
        let shadow_sizes = [
            shadow_size(self.directional_shadow_size),
            shadow_size(self.positional_shadow_size),
        ];
        let mut shadow_views = Vec::new();

        let sun = found.sun.and_then(|id| {
            let l = self.directional_light_3d(id)?;
            let mut sun = RenderSun3D {
                toward: -self.global_forward_3d(id),
                light: light(l.light_color, l.light_energy),
                specular: within(l.light_specular, 0.0, 0.0, 1e4),
                shadow: None,
                splits: [0.0; 4],
                fade_from: 0.0,
            };
            if l.shadow_enabled {
                sun_shadows(l, &mut sun, &camera, shadow_sizes[0], &mut shadow_views);
            }
            Some(sun)
        });

        let mut has_lamps = false;
        let mut seen = Vec::new();
        for &id in &found.lights {
            let Some((lamp, shadow)) = self.render_light_3d(id) else {
                continue;
            };
            has_lamps = true;
            let (middle, radius) = lit_sphere(&lamp);
            if camera.sees_sphere(middle, radius) {
                seen.push((lamp, shadow));
            }
        }
        let has_more_lights = seen.len() > MAX_LIGHTS_3D;
        let (mut lights, shadow_specs) = if has_more_lights {
            keep_lights(seen, camera.position())
        } else {
            seen.into_iter().unzip()
        };
        let has_more_shadow_views = if shadow_specs.iter().any(Option::is_some) {
            lamp_shadows(
                &mut lights,
                &shadow_specs,
                &camera,
                shadow_sizes[1],
                &mut drawn.lamp_shadows,
                &mut shadow_views,
            )
        } else {
            if !drawn.lamp_shadows.is_empty() {
                drawn.lamp_shadows.clear();
            }
            false
        };

        let Drawn3D {
            world,
            checked,
            warned,
            ..
        } = &mut drawn;
        if found.has_more_suns && !warned.suns {
            warned.suns = true;
            log::warn!("only the first visible DirectionalLight3D gives light");
        }
        if has_more_lights && !warned.lights {
            warned.lights = true;
            log::warn!("at most {MAX_LIGHTS_3D} lamps give light in one view");
        }
        if has_more_shadow_views && !warned.shadow_views {
            warned.shadow_views = true;
            log::warn!("not all lamps fit in the shadow picture; some have no shadows");
        }
        let is_dark = sun.is_none() && !has_lamps && ambient == Vec3::ZERO && !self.debug.unshaded;
        if is_dark && !warned.light && *checked != world.layout {
            *checked = world.layout;
            if world.needs_light() {
                warned.light = true;
                log::warn!(
                    "the 3D scene has no light: add a DirectionalLight3D or a WorldEnvironment"
                );
            }
        }
        let tonemap = match environment {
            Some(e) => RenderTonemap::new(e),
            None => RenderTonemap::new(&Environment::default()),
        };
        let world = world.clone();
        self.drawn_3d = drawn;
        Some(RenderScene3D {
            camera,
            background,
            ambient,
            sun,
            lights,
            shadow_views,
            shadow_sizes,
            unshaded: self.debug.unshaded,
            msaa: self.msaa_3d,
            tonemap,
            world,
        })
    }

    /// What a lamp gives. `None` if that is nothing, or if its place makes no sense.
    fn render_light_3d(&self, id: NodeId) -> Option<(RenderLight3D, Option<LampShadowSpec>)> {
        let (made, spec) = match &self.node(id)?.kind {
            NodeKind::OmniLight3D(l) => {
                let default = OmniLight3D::default();
                let spec = l.shadow_enabled.then(|| {
                    let opacity = within(l.shadow_opacity, default.shadow_opacity, 0.0, 1.0);
                    (opacity > 0.0).then(|| LampShadowSpec {
                        node: id,
                        bias: within(l.shadow_bias, default.shadow_bias, 0.0, 10.0),
                        normal_bias: within(
                            l.shadow_normal_bias,
                            default.shadow_normal_bias,
                            0.0,
                            10.0,
                        ),
                        opacity,
                        blur: within(l.shadow_blur, default.shadow_blur, 0.0, 10.0),
                        spot_half_angle: None,
                    })
                });
                (
                    RenderLight3D {
                        position: self.global_position_3d(id),
                        light: light(l.light_color, l.light_energy),
                        specular: within(l.light_specular, 0.0, 0.0, 1e4),
                        range: within(l.omni_range, 0.0, 0.0, 1e6),
                        attenuation: within(l.omni_attenuation, 1.0, -10.0, 10.0),
                        cone: None,
                        shadow: None,
                    },
                    spec.flatten(),
                )
            }
            NodeKind::SpotLight3D(l) => {
                let default = SpotLight3D::default();
                let angle_deg = within(l.spot_angle, 45.0, 0.1, 180.0);
                let spec = l.shadow_enabled.then(|| {
                    let opacity = within(l.shadow_opacity, default.shadow_opacity, 0.0, 1.0);
                    (opacity > 0.0).then(|| LampShadowSpec {
                        node: id,
                        bias: within(l.shadow_bias, default.shadow_bias, 0.0, 10.0),
                        normal_bias: within(
                            l.shadow_normal_bias,
                            default.shadow_normal_bias,
                            0.0,
                            10.0,
                        ),
                        opacity,
                        blur: within(l.shadow_blur, default.shadow_blur, 0.0, 10.0),
                        spot_half_angle: (angle_deg <= MAX_SPOT_SHADOW_ANGLE)
                            .then(|| angle_deg.to_radians()),
                    })
                });
                (
                    RenderLight3D {
                        position: self.global_position_3d(id),
                        light: light(l.light_color, l.light_energy),
                        specular: within(l.light_specular, 0.0, 0.0, 1e4),
                        range: within(l.spot_range, 0.0, 0.0, 1e6),
                        attenuation: within(l.spot_attenuation, 1.0, -10.0, 10.0),
                        cone: Some(RenderCone3D {
                            direction: self.global_forward_3d(id),
                            angle_cos: angle_deg.to_radians().cos(),
                            attenuation: within(l.spot_angle_attenuation, 1.0, 0.001, 1e3),
                        }),
                        shadow: None,
                    },
                    spec.flatten(),
                )
            }
            _ => return None,
        };
        let gives_light = made.position.is_finite() && made.range > 0.0 && made.light != Vec3::ZERO;
        gives_light.then_some((made, spec))
    }

    fn update_world_3d(&mut self, drawn: &mut Drawn3D, found: &[(NodeId, MeshInstance3D)]) {
        let is_stored = self.are_all_stored_3d();
        let now = found.iter().filter_map(|(id, shown)| {
            let id = *id;
            let stored = is_stored.then(|| self.stored_3d(id)).flatten();
            RenderInstance3D::new(stored.unwrap_or_else(|| self.global_3d(id)), shown)
        });
        let world = &mut drawn.world;
        let (mut has_changed, mut has_layout_changed) = RenderWorld3D::update_instances(world, now);
        let resources = (self.meshes.all.changed, self.materials_3d.all.changed);
        if has_layout_changed || drawn.resources != resources {
            let changed = RenderWorld3D::update_resources(world, self);
            has_changed |= changed.0;
            has_layout_changed |= changed.1;
        }
        drawn.resources = resources;
        if has_changed {
            let world = Arc::make_mut(world);
            world.revision = next_version();
            if has_layout_changed {
                world.layout = next_version();
            }
        }
    }

    /// Whether there is or was anything 3D, also since the last update.
    fn may_have_3d(&self) -> bool {
        self.transforms_3d.was_used() || self.pending_kinds().any(|(is_3d, _)| is_3d)
    }

    /// Whether what is stored holds for all 3D nodes in the tree: neither a
    /// place nor a kind changed since the last update.
    fn are_all_stored_3d(&self) -> bool {
        let is_known = |(is_3d, role)| match role {
            Role::Unknown => false,
            Role::Spatial3D => is_3d,
            _ => !is_3d,
        };
        !self.transforms_3d.has_noted() && self.pending_kinds().all(is_known)
    }

    /// Of the nodes that may have changed since the last update: whether each is
    /// 3D, and what it was then.
    fn pending_kinds(&self) -> impl Iterator<Item = (bool, Role)> {
        let slots = self
            .transforms
            .branches
            .iter()
            .chain(&self.transforms.leaves);
        let nodes = slots.filter_map(|&slot| self.node_at(slot));
        nodes.map(|(_, n)| (n.kind.is_3d(), n.role))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoxMesh, Node, mixed_3d};

    /// Here every stored transform is compared with one that is computed anew.
    #[test]
    fn random_trees_are_drawn_as_they_are() {
        for seed in 2000..2012 {
            mixed_3d::play(seed);
        }
    }

    #[test]
    fn the_near_plane_of_a_lamp_fits_its_range() {
        for (range, near) in [(1.0, 0.005), (10.0, 0.05), (100.0, 0.05), (1000.0, 0.5)] {
            assert!((lamp_near(range) - near).abs() < 1e-6, "{range}");
        }
    }

    #[test]
    fn the_farthest_comes_first_and_equal_ones_stay() {
        let depths = [
            0.1,
            -3.0,
            f32::MAX,
            5.0,
            -0.0,
            0.0,
            5.0,
            -0.5,
            f32::INFINITY,
            1e-40,
            -1e-40,
            f32::NEG_INFINITY,
            4.9999995,
            f32::NAN,
        ];
        let mut expected: Vec<usize> = (0..depths.len()).collect();
        expected.sort_by(|&a, &b| depths[b].total_cmp(&depths[a]));
        let order = sorted(depths.iter().map(|&d| farthest_first(d).into()));
        assert_eq!(order.collect::<Vec<_>>(), expected);
    }

    /// Whoever draws nothing in 3D pays for no vertices.
    #[test]
    fn meshes_that_nobody_sees_are_not_made() {
        let mut tree = SceneTree::new();
        let root = tree.root();
        let [seen, unused] = [(); 2].map(|_| tree.meshes.add(BoxMesh::default()));
        tree.add_child(root, Node::mesh_instance_3d("Mesh", seen));
        let is_made = |tree: &mut SceneTree, id: MeshId| {
            let entry = tree.meshes.all.get(id.0).unwrap();
            entry.value.data.is_some()
        };
        tree.draw_list();
        assert!(!is_made(&mut tree, seen));
        tree.add_child(root, Node::camera_3d("Camera", Default::default()));
        tree.disable_3d = true;
        tree.draw_list();
        assert!(!is_made(&mut tree, seen));
        tree.disable_3d = false;
        tree.draw_list();
        assert!(is_made(&mut tree, seen) && !is_made(&mut tree, unused));
    }
}

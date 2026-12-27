//! What the GPU keeps of a 3D world: vertices, materials and places, by the ids
//! and versions of `rge_core::RenderWorld3D`.

use std::collections::HashMap;
use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, Vec3};
use rge_core::{
    Batch3D, Batches3D, Color, EmissionOperator, Material3DId, MeshId, RenderInstance3D,
    RenderWorld3D, ShadingMode, StandardMaterial3D, SurfaceData, TextureFilter3D, TextureId,
    Transparency,
};
use wgpu::util::DeviceExt;

use super::{Way3D, mips::Samplers3D};
use crate::{GpuTexture, uniform_block};

/// A corner of a triangle. Layout must match `mesh.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct Vertex {
    position: [f32; 3],
    /// Of length 1, as whole numbers. The last one is not used.
    normal: [i16; 4],
    uv: [f32; 2],
    /// sRGB.
    color: [u8; 4],
}

impl Vertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm16x4, 2 => Float32x2, 3 => Unorm8x4];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }

    fn all_of(surface: &SurfaceData) -> Vec<Self> {
        let corners = surface.vertices.iter().zip(&surface.normals);
        let looks = surface.uvs.iter().zip(&surface.colors);
        let all = corners.zip(looks);
        all.map(|((position, normal), (uv, color))| {
            let n = normal.normalize_or(Vec3::Y) * f32::from(i16::MAX);
            Self {
                position: position.to_array(),
                normal: [
                    n.x.round() as i16,
                    n.y.round() as i16,
                    n.z.round() as i16,
                    0,
                ],
                uv: uv.to_array(),
                color: bytes(*color),
            }
        })
        .collect()
    }
}

fn bytes(c: Color) -> [u8; 4] {
    [c.r, c.g, c.b, c.a].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Where an instance is: the rows of its 3 x 4 matrix. Layout must match
/// `mesh.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct Place([[f32; 4]; 3]);

impl Place {
    const ATTRIBUTES: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![4 => Float32x4, 5 => Float32x4, 6 => Float32x4];

    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBUTES,
        }
    }

    pub(super) fn of(instance: &RenderInstance3D) -> Self {
        let Affine3A {
            matrix3: m,
            translation: t,
        } = instance.transform;
        Self([
            [m.x_axis.x, m.y_axis.x, m.z_axis.x, t.x],
            [m.x_axis.y, m.y_axis.y, m.z_axis.y, t.y],
            [m.x_axis.z, m.y_axis.z, m.z_axis.z, t.z],
        ])
    }
}

/// The uniform block of a material. Layout must match `mesh.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct MaterialBlock {
    albedo: [f32; 4],
    uv_scale_offset: [f32; 4],
    flags: [u32; 4],
    surface: [f32; 4],
    emission: [f32; 4],
}

impl MaterialBlock {
    /// Colors and energies that make no sense are none, and other numbers their default.
    fn new(m: &StandardMaterial3D) -> Self {
        let is_unshaded = m.shading_mode == ShadingMode::Unshaded;
        let is_transparent = m.transparency == Transparency::Alpha;
        let is_crisp = matches!(
            m.texture_filter,
            TextureFilter3D::Nearest | TextureFilter3D::NearestWithMipmaps
        );
        let flags = u32::from(is_unshaded)
            | u32::from(m.vertex_color_use_as_albedo) << 1
            | u32::from(is_transparent) << 2
            | u32::from(is_crisp) << 3
            | u32::from(m.metallic_texture != TextureId::WHITE) << 4
            | u32::from(m.roughness_texture != TextureId::WHITE) << 5
            | u32::from(m.metallic_texture == m.roughness_texture) << 6
            | u32::from(m.emission_enabled && m.emission_texture != TextureId::WHITE) << 7
            | u32::from(m.emission_operator == EmissionOperator::Multiply) << 8;
        // What is multiplied with it stays finite, and so do linear numbers.
        let color = |v: f32| match v.is_finite() {
            true => v.clamp(0.0, 1e4),
            false => 0.0,
        };
        let Color { r, g, b, a } = m.albedo_color;
        let [r, g, b, a] = [r, g, b, a].map(color);
        let finite = |v: f32, default| if v.is_finite() { v } else { default };
        let (scale, offset) = (m.uv1_scale, m.uv1_offset);
        let metallic = finite(m.metallic, 0.0).clamp(0.0, 1.0);
        let specular = finite(m.metallic_specular, 0.5).clamp(0.0, 1.0);
        let roughness = finite(m.roughness, 1.0).clamp(0.0, 1.0);
        let emission = if m.emission_enabled {
            let c = m.emission;
            let [r, g, b, _] = Color::rgb(color(c.r), color(c.g), color(c.b)).to_linear();
            let energy = finite(m.emission_energy_multiplier, 0.0).clamp(0.0, 1e9);
            (Vec3::new(r, g, b) * energy).extend(energy).to_array()
        } else {
            [0.0; 4]
        };
        Self {
            albedo: Color::rgba(r, g, b, a).to_linear(),
            uv_scale_offset: [
                finite(scale.x, 1.0),
                finite(scale.y, 1.0),
                finite(offset.x, 0.0),
                finite(offset.y, 0.0),
            ],
            flags: [
                flags,
                m.metallic_texture_channel as u32,
                m.roughness_texture_channel as u32,
                finite(m.alpha_scissor_threshold, 0.5).to_bits(),
            ],
            surface: [
                metallic,
                0.16 * specular * specular,
                roughness,
                if m.normal_enabled {
                    finite(m.normal_scale, 1.0)
                } else {
                    0.0
                },
            ],
            emission,
        }
    }
}

/// The triangles of one surface.
pub(super) struct GpuSurface {
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub count: u32,
}

/// What is wrong with a surface whose buffers would be larger than `most` bytes.
fn too_large(vertices: usize, indices: usize, most: u64) -> Option<String> {
    let bytes = |count: usize, of: usize| count as u64 * of as u64;
    let needed = bytes(vertices, size_of::<Vertex>()).max(bytes(indices, size_of::<u32>()));
    (needed > most).then(|| {
        format!("{vertices} vertices and {indices} indices are more than this GPU allows at once")
    })
}

struct GpuMesh {
    version: u64,
    /// `None` for those that cannot be drawn.
    surfaces: Vec<Option<GpuSurface>>,
}

struct GpuMaterial {
    version: u64,
    block: wgpu::Buffer,
    /// The texture and the filter that `group` is made of. Whoever puts another
    /// texture behind the same id gives it another generation.
    look: (u64, TextureFilter3D, bool),
    group: wgpu::BindGroup,
}

/// What the renderer has for materials of any scene.
pub(crate) struct MaterialParts<'a> {
    pub layout: &'a wgpu::BindGroupLayout,
    pub samplers: &'a Samplers3D,
    pub textures: &'a HashMap<TextureId, GpuTexture>,
}

/// What the renderer keeps for the 3D world of one scene tree, whose ids only
/// mean something within it.
pub(crate) struct Canvas3D {
    /// The uniforms of the frame.
    pub(super) frame: (wgpu::Buffer, wgpu::BindGroup),
    pub(super) normals: super::normals::Maps,
    pub(super) has_maps: bool,
    pub(super) shadows: Option<Box<super::shadows::Shadows>>,
    pub(super) batches: Batches3D,
    meshes: HashMap<MeshId, GpuMesh>,
    materials: HashMap<Material3DId, GpuMaterial>,
    /// The last texture of the renderer when `materials` were looked at.
    pub(super) generation: u64,
    /// Of the instances in `batches`, in that order.
    pub(super) places: wgpu::Buffer,
    places_capacity: usize,
    /// How many of them there are, and whether that is all that `batches` needs.
    places_written: (u32, bool),
    /// How many different instances `batches` draws.
    pub(super) meshes_drawn: u32,
    /// The way that `batches` have all their pipelines for.
    pub(super) way: Option<Way3D>,
}

pub(super) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

impl Canvas3D {
    /// `globals` is the layout of a group with one uniform block, of `size` bytes
    /// here.
    pub fn new(device: &wgpu::Device, globals: &wgpu::BindGroupLayout, size: u64) -> Self {
        let places_capacity = 64;
        Self {
            frame: uniform_block(device, globals, "rge 3D frame", size),
            normals: Default::default(),
            has_maps: false,
            shadows: None,
            batches: Batches3D::default(),
            meshes: HashMap::new(),
            materials: HashMap::new(),
            generation: 0,
            places: Self::create_places(device, places_capacity),
            places_capacity,
            places_written: (0, true),
            meshes_drawn: 0,
            way: None,
        }
    }

    pub(super) fn create_places(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rge 3D instances"),
            size: (capacity * size_of::<Place>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub(crate) fn changed(&mut self, id: TextureId) {
        self.normals.changed(id);
        if let Some(shadows) = &mut self.shadows {
            shadows.changed(id);
        }
    }

    /// Drops what the world no longer has.
    pub fn forget(&mut self, world: &RenderWorld3D) {
        self.meshes.retain(|id, _| world.meshes.contains_key(id));
        self.materials
            .retain(|id, _| *id == Material3DId::NONE || world.materials.contains_key(id));
    }

    /// Uploads what `batches` needs and the GPU does not have yet, or not like
    /// this. Returns what cannot be drawn, once for each version of a mesh.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &RenderWorld3D,
        parts: &MaterialParts<'_>,
    ) -> Vec<String> {
        let mut errors = Vec::new();
        self.normals.forget(world, parts.textures);
        self.has_maps = false;
        let batches = std::mem::take(&mut self.batches);
        let mut last = None;
        for batch in super::in_order(&batches) {
            // They are sorted, so mostly nothing changes.
            if last == Some((batch.mesh, batch.material)) {
                continue;
            }
            last = Some((batch.mesh, batch.material));
            self.upload_mesh(device, world, batch.mesh, &mut errors);
            let material = world.materials.get(&batch.material);
            if let Some((_, m)) = material {
                self.has_maps |= self.normals.see(m, parts.textures);
            }
            self.upload_material(device, queue, material, batch.material, parts);
        }
        self.batches = batches;
        errors
    }

    /// Writes where the instances of `batches` are, after [`Self::upload`]. Those
    /// that do not fit into a buffer of `most` bytes are not drawn. Returns that
    /// when it begins.
    pub fn write_places(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &RenderWorld3D,
        most: u64,
    ) -> Option<String> {
        let most = (most / size_of::<Place>() as u64) as usize;
        let needed = self.batches.instances.len();
        let instances = self.batches.instances.iter().take(most);
        let places: Vec<Place> = instances
            .map(|&i| Place::of(&world.instances[i as usize]))
            .collect();
        if places.len() > self.places_capacity {
            self.places_capacity = places.len().next_power_of_two().min(most);
            self.places = Self::create_places(device, self.places_capacity);
        }
        queue.write_buffer(&self.places, 0, bytemuck::cast_slice(&places));
        let had_all = self.places_written.1;
        self.places_written = (places.len() as u32, needed <= most);

        // One may have more surfaces than one, also in different batches.
        let mut is_drawn = vec![false; world.instances.len()];
        for batch in super::in_order(&self.batches) {
            let Some(places) = self.places_of(batch) else {
                continue;
            };
            if self.surface(batch.mesh, batch.surface).is_some() {
                for &i in &self.batches.instances[places.start as usize..places.end as usize] {
                    is_drawn[i as usize] = true;
                }
            }
        }
        self.meshes_drawn = is_drawn.iter().filter(|drawn| **drawn).count() as u32;
        (had_all && needed > most).then(|| {
            format!("only {most} of {needed} surfaces are drawn in 3D: this GPU allows no more")
        })
    }

    /// Which places the instances of a batch have. `None` if there was no room.
    pub(super) fn places_of(&self, batch: &Batch3D) -> Option<Range<u32>> {
        let end = (batch.first + batch.count).min(self.places_written.0);
        (batch.first < end).then_some(batch.first..end)
    }

    pub(super) fn upload_mesh(
        &mut self,
        device: &wgpu::Device,
        world: &RenderWorld3D,
        id: MeshId,
        errors: &mut Vec<String>,
    ) {
        let Some(mesh) = world.meshes.get(&id) else {
            return;
        };
        if self.meshes.get(&id).map(|m| m.version) == Some(mesh.version) {
            return;
        }
        let most = device.limits().max_buffer_size;
        let buffer = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rge mesh"),
                contents,
                usage,
            })
        };
        let mut surfaces = Vec::with_capacity(mesh.data.surfaces.len());
        for (i, s) in mesh.data.surfaces.iter().enumerate() {
            if let Some(e) = too_large(s.vertices.len(), s.indices.len(), most) {
                errors.push(format!("mesh {}, surface {i} is not drawn: {e}", id.0));
                surfaces.push(None);
                continue;
            }
            surfaces.push((!s.indices.is_empty()).then(|| GpuSurface {
                vertices: buffer(
                    bytemuck::cast_slice(&Vertex::all_of(s)),
                    wgpu::BufferUsages::VERTEX,
                ),
                indices: buffer(bytemuck::cast_slice(&s.indices), wgpu::BufferUsages::INDEX),
                count: s.indices.len() as u32,
            }));
        }
        let version = mesh.version;
        self.meshes.insert(id, GpuMesh { version, surfaces });
    }

    pub(super) fn upload_material(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        source: Option<&(u64, StandardMaterial3D)>,
        id: Material3DId,
        parts: &MaterialParts<'_>,
    ) {
        let default = (0, StandardMaterial3D::default());
        let (version, material) = source.unwrap_or(&default);
        let texture = parts.textures.get(&material.albedo_texture);
        // One that is not there yet is white, as in 2D.
        let texture = texture.unwrap_or_else(|| &parts.textures[&TextureId::WHITE]);
        let missing = material.emission_enabled
            && material.emission_texture != TextureId::WHITE
            && !parts.textures.contains_key(&material.emission_texture);
        let look = (texture.generation, material.texture_filter, missing);
        let known = self.materials.get(&id);
        if known.is_some_and(|m| m.version == *version && m.look == look) {
            return;
        }
        let mut contents = MaterialBlock::new(material);
        if missing {
            // Even for Add an unknown texture contributes nothing.
            contents.flags[0] &= !(1 << 7);
        }
        let block = match self.materials.remove(&id) {
            Some(m) if m.look == look => {
                queue.write_buffer(&m.block, 0, bytemuck::bytes_of(&contents));
                let version = *version;
                self.materials.insert(id, GpuMaterial { version, ..m });
                return;
            }
            _ => device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("rge 3D material"),
                contents: bytemuck::bytes_of(&contents),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            }),
        };
        let view = texture.texture.create_view(&Default::default());
        let sampler = parts.samplers.get(material.texture_filter);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rge 3D material"),
            layout: parts.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: block.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        let material = GpuMaterial {
            version: *version,
            block,
            look,
            group,
        };
        self.materials.insert(id, material);
    }

    #[cfg(test)]
    pub(super) fn count_meshes(&self) -> usize {
        self.meshes.len()
    }

    #[cfg(test)]
    pub(super) fn count_materials(&self) -> usize {
        self.materials.len()
    }

    pub(super) fn surface(&self, mesh: MeshId, surface: u32) -> Option<&GpuSurface> {
        let surfaces = &self.meshes.get(&mesh)?.surfaces;
        surfaces.get(surface as usize)?.as_ref()
    }

    pub(super) fn material(&self, id: Material3DId) -> Option<&wgpu::BindGroup> {
        self.materials.get(&id).map(|m| &m.group)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meshes_that_do_not_fit_are_told() {
        let most = wgpu::Limits::downlevel_webgl2_defaults().max_buffer_size;
        let vertices = most as usize / 32;
        let indices = most as usize / 4;
        assert_eq!(too_large(vertices, indices, most), None);
        assert!(too_large(vertices + 1, 3, most).is_some());
        assert!(too_large(3, indices + 1, most).is_some());
    }

    #[test]
    fn material_numbers_are_linear_and_finite() {
        let mut m = StandardMaterial3D {
            metallic: 2.0,
            roughness: -1.0,
            metallic_specular: f32::NAN,
            emission: Color::rgb(f32::INFINITY, 0.5, 1.0),
            emission_energy_multiplier: 2.0,
            ..Default::default()
        };
        let off = MaterialBlock::new(&m);
        assert_eq!(off.surface, [1.0, 0.04, 0.0, 0.0]);
        assert_eq!(off.emission, [0.0; 4]);
        m.emission_enabled = true;
        let [r, g, b, _] = MaterialBlock::new(&m).emission;
        assert_eq!([r, b], [0.0, 2.0]);
        assert!((g - 0.428082).abs() < 1e-5);
    }

    #[test]
    fn map_channels_and_cutoff_reach_the_shader() {
        use rge_core::TextureChannel::*;
        let mut m = StandardMaterial3D {
            metallic_texture: TextureId(7),
            roughness_texture: TextureId(7),
            transparency: Transparency::AlphaScissor,
            alpha_scissor_threshold: 0.37,
            ..Default::default()
        };
        for (i, channel) in [Red, Green, Blue, Alpha, Grayscale].into_iter().enumerate() {
            m.metallic_texture_channel = channel;
            m.roughness_texture_channel = Green;
            let [flags, metal, rough, threshold] = MaterialBlock::new(&m).flags;
            assert_eq!((metal, rough), (i as u32, 1));
            assert_eq!(flags & 0x74, 0x70);
            assert_eq!(f32::from_bits(threshold), 0.37);
        }
        m.alpha_scissor_threshold = f32::NAN;
        assert_eq!(f32::from_bits(MaterialBlock::new(&m).flags[3]), 0.5);
    }

    #[test]
    fn emission_maps_need_light_and_a_picture() {
        let mut m = StandardMaterial3D {
            emission_texture: TextureId(2),
            emission_energy_multiplier: 3.0,
            ..Default::default()
        };
        let mode = |m: &StandardMaterial3D| MaterialBlock::new(m).flags[0] & 0x180;
        assert_eq!(mode(&m), 0);
        m.emission_enabled = true;
        assert_eq!(mode(&m), 0x80);
        assert_eq!(MaterialBlock::new(&m).emission, [0.0, 0.0, 0.0, 3.0]);
        m.emission_operator = EmissionOperator::Multiply;
        assert_eq!(mode(&m), 0x180);
        m.emission_texture = TextureId::WHITE;
        assert_eq!(mode(&m) & 0x80, 0);
    }

    /// As `mesh.wgsl` and the vertex formats have it.
    #[test]
    fn what_the_gpu_gets_has_no_gaps() {
        assert_eq!((size_of::<Vertex>(), size_of::<Place>()), (32, 48));
        assert_eq!(size_of::<MaterialBlock>(), 80);
        use super::super::{Frame3D, Lamp};
        assert_eq!(size_of::<Lamp>(), 64);
        assert_eq!(std::mem::offset_of!(Frame3D, tonemap), 224);
        assert_eq!(std::mem::offset_of!(Frame3D, lamps), 256);
        assert_eq!(size_of::<Frame3D>(), 2304);
        let module = naga::front::wgsl::parse_str(super::super::MESH_WGSL).unwrap();
        for (name, size) in [("Lamp", 64), ("Frame", 2304), ("Material", 80)] {
            let span = module.types.iter().find_map(|(_, ty)| match ty.inner {
                naga::TypeInner::Struct { span, .. } if ty.name.as_deref() == Some(name) => {
                    Some(span)
                }
                _ => None,
            });
            assert_eq!(span, Some(size), "{name}");
        }
    }
}

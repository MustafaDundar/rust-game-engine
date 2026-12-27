//! Mipmaps: smaller copies of a texture for where it is far away. Only textures
//! of 3D materials that ask for them have any, so 2D does not pay for them.

use rge_core::{
    Batches3D, RenderWorld3D, ShadingMode, StandardMaterial3D, TextureFilter3D, TextureId,
};

use super::in_order;
use crate::{GpuTexture, PipelineParts, Renderer};

pub(super) const MIPS_WGSL: &str = include_str!("mips.wgsl");

/// The pipelines that draw a level from the one before, by texture format
/// and whether alpha counts. Made when they are first needed. `None`: the GPU refuses it.
pub(super) type MipPipelines = Vec<(wgpu::TextureFormat, bool, Option<wgpu::RenderPipeline>)>;

/// The samplers of 3D materials. As in Godot textures repeat, and there is a
/// smooth step from one level to the next.
pub(crate) struct Samplers3D([wgpu::Sampler; 4]);

impl Samplers3D {
    pub fn new(device: &wgpu::Device) -> Self {
        let make = |filter, lod_max_clamp| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("rge 3D sampler"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                lod_max_clamp,
                ..Default::default()
            })
        };
        let (nearest, linear) = (wgpu::FilterMode::Nearest, wgpu::FilterMode::Linear);
        let all_levels = wgpu::SamplerDescriptor::default().lod_max_clamp;
        Self([
            make(nearest, 0.0),
            make(linear, 0.0),
            make(nearest, all_levels),
            make(linear, all_levels),
        ])
    }

    pub fn get(&self, filter: TextureFilter3D) -> &wgpu::Sampler {
        &self.0[Self::index(filter)]
    }

    pub(super) fn index(filter: TextureFilter3D) -> usize {
        let is_linear = matches!(
            filter,
            TextureFilter3D::Linear | TextureFilter3D::LinearWithMipmaps
        );
        usize::from(is_linear) + 2 * usize::from(has_mipmaps(filter))
    }
}

pub(super) fn has_mipmaps(filter: TextureFilter3D) -> bool {
    matches!(
        filter,
        TextureFilter3D::NearestWithMipmaps | TextureFilter3D::LinearWithMipmaps
    )
}

impl Renderer {
    /// Gives mipmaps to the textures whose materials in `batches` want some.
    pub(super) fn ensure_mipmaps(
        &mut self,
        pipelines: &mut MipPipelines,
        world: &RenderWorld3D,
        batches: &Batches3D,
    ) {
        let default = StandardMaterial3D::default();
        for batch in in_order(batches) {
            let material = world.materials.get(&batch.material);
            let material = material.map_or(&default, |(_, m)| m);
            if has_mipmaps(material.texture_filter) {
                self.ensure_levels(pipelines, material.albedo_texture, false);
                if material.shading_mode != ShadingMode::Unshaded
                    && material.emission_enabled
                    && material.emission_texture != TextureId::WHITE
                {
                    self.ensure_levels(pipelines, material.emission_texture, true);
                }
            }
        }
    }

    pub(super) fn ensure_levels(
        &mut self,
        pipelines: &mut MipPipelines,
        id: TextureId,
        emission: bool,
    ) {
        let Some(old) = self.canvas.textures.get(&id) else {
            return;
        };
        let t = &old.texture;
        // Textures of other scenes change with each frame and cannot be copied.
        if !t.usage().contains(wgpu::TextureUsages::COPY_SRC) || t.width().max(t.height()) <= 1 {
            return;
        }
        let shared = t.mip_level_count() > 1;
        if shared
            && (old.emission_only == emission || self.canvas.emission_levels.contains_key(&id))
        {
            return;
        }
        let (old, pixelated) = (old.texture.clone(), old.pixelated);
        let (size, format) = (old.size(), old.format());
        let known = pipelines
            .iter()
            .position(|(f, e, _)| *f == format && *e == emission);
        let at = known.unwrap_or_else(|| {
            let entry = if emission { "fs_emission" } else { "fs_level" };
            let made = self.make_mip_pipeline(format, MIPS_WGSL, entry);
            pipelines.push((format, emission, made));
            pipelines.len() - 1
        });
        let Some(pipeline) = &pipelines[at].2 else {
            return;
        };

        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rge texture with mipmaps"),
            size,
            mip_level_count: size.width.max(size.height).ilog2() + 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        // A copy, so that nothing changes in 2D: not a shader, which may round.
        encoder.copy_texture_to_texture(old.as_image_copy(), texture.as_image_copy(), size);
        let level = |base_mip_level| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let first = level(0);
        let mut larger = first.clone();
        for i in 1..texture.mip_level_count() {
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rge mipmap"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&larger),
                }],
            });
            let view = level(i);
            let mut pass = Self::begin_pass(&mut encoder, &view, wgpu::Color::TRANSPARENT);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            larger = view;
        }
        self.queue.submit([encoder.finish()]);

        // Keep albedo in the main texture whenever both uses need levels.
        if shared {
            if emission {
                self.canvas.emission_levels.insert(id, texture);
                return;
            }
            self.canvas.emission_levels.insert(id, old);
        }
        // In 2D there is only the first one.
        let bind_group = self.texture_group("rge texture", &first, pixelated);
        let texture = GpuTexture {
            emission_only: emission,
            texture,
            generation: self.next_generation(),
            pixelated,
            bind_group,
        };
        self.canvas.textures.insert(id, texture);
    }

    /// `None`, which is reported, if the GPU refuses it: then textures are drawn
    /// without mipmaps.
    pub(super) fn make_mip_pipeline(
        &mut self,
        format: wgpu::TextureFormat,
        source: &str,
        entry: &str,
    ) -> Option<wgpu::RenderPipeline> {
        let (made, error) = self.catching(|device| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("rge mipmap shader"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            PipelineParts {
                label: "rge mipmap pipeline",
                layout: None,
                module: &module,
                entries: ["vs_level", entry],
                buffers: &[],
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                samples: 1,
                target: format.into(),
            }
            .make(device)
        });
        match error {
            None => Some(made),
            Some(e) => {
                self.error(format!("textures have no mipmaps in 3D: {e}"));
                None
            }
        }
    }
}

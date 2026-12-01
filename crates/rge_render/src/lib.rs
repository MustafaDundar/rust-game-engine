//! # rge_render
//!
//! A small instanced 2D renderer built on [wgpu]. It turns a
//! [`rge_core::DrawList`] into GPU draw calls, batching consecutive quads that
//! share a texture into a single instanced draw.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2};
use rge_core::{DrawList, TextureId, TextureUpload};
use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};

/// Maps the world rectangle `min..max` (y pointing down) to clip space.
fn ortho_y_down(min: Vec2, max: Vec2) -> Mat4 {
    let size = (max - min).max(Vec2::splat(1e-6));
    let sx = 2.0 / size.x;
    let sy = -2.0 / size.y;
    let tx = -(min.x + max.x) / size.x;
    let ty = (min.y + max.y) / size.y;
    Mat4::from_cols_array(&[
        sx, 0.0, 0.0, 0.0, //
        0.0, sy, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        tx, ty, 0.0, 1.0,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ortho_maps_corners() {
        let m = ortho_y_down(Vec2::new(0.0, 0.0), Vec2::new(800.0, 600.0));
        let top_left = m.project_point3(glam::Vec3::new(0.0, 0.0, 0.0));
        let bottom_right = m.project_point3(glam::Vec3::new(800.0, 600.0, 0.0));
        assert!((top_left - glam::Vec3::new(-1.0, 1.0, 0.0)).length() < 1e-6);
        assert!((bottom_right - glam::Vec3::new(1.0, -1.0, 0.0)).length() < 1e-6);
    }
}

/// Per-quad data uploaded to the GPU. Layout must match `sprite.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Instance {
    basis: [f32; 4],
    translation: [f32; 2],
    shape: u32,
    _pad: u32,
    color: [f32; 4],
    uv: [f32; 4],
}

impl Instance {
    // Offsets are spelled out (not `vertex_attr_array!`) because of the `_pad` field.
    const ATTRIBUTES: [wgpu::VertexAttribute; 5] = [
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: std::mem::offset_of!(Instance, basis) as u64,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: std::mem::offset_of!(Instance, translation) as u64,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32,
            offset: std::mem::offset_of!(Instance, shape) as u64,
            shader_location: 2,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: std::mem::offset_of!(Instance, color) as u64,
            shader_location: 3,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: std::mem::offset_of!(Instance, uv) as u64,
            shader_location: 4,
        },
    ];

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Instance>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
}

struct GpuTexture {
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

/// Errors that can happen while creating the renderer.
#[derive(Debug)]
pub enum RendererError {
    Surface(wgpu::CreateSurfaceError),
    Adapter(wgpu::RequestAdapterError),
    Device(wgpu::RequestDeviceError),
    UnsupportedSurface,
}

impl std::fmt::Display for RendererError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RendererError::Surface(e) => write!(f, "could not create surface: {e}"),
            RendererError::Adapter(e) => write!(f, "no suitable GPU adapter: {e}"),
            RendererError::Device(e) => write!(f, "could not open GPU device: {e}"),
            RendererError::UnsupportedSurface => {
                write!(f, "surface is not supported by the adapter")
            }
        }
    }
}

impl std::error::Error for RendererError {}

/// Renders [`DrawList`]s into a window surface.
pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// Format of the views we render into (an sRGB view of the surface if needed).
    target_format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    /// Camera projection for world items.
    world_globals: (wgpu::Buffer, wgpu::BindGroup),
    /// Window-pixel projection for `CanvasLayer` items.
    screen_globals: (wgpu::Buffer, wgpu::BindGroup),
    texture_layout: wgpu::BindGroupLayout,
    linear_sampler: wgpu::Sampler,
    nearest_sampler: wgpu::Sampler,
    textures: HashMap<TextureId, GpuTexture>,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    instances: Vec<Instance>,
}

impl Renderer {
    /// Creates a renderer for `window`. `width`/`height` are in physical pixels.
    pub async fn new<W>(window: Arc<W>, width: u32, height: u32) -> Result<Self, RendererError>
    where
        W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static,
    {
        let desc =
            wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(window.clone()));
        // In browsers, drop the WebGPU backend when the browser lacks it so that
        // wgpu falls back to WebGL2.
        #[cfg(target_arch = "wasm32")]
        let instance = wgpu::util::new_instance_with_webgpu_detection(desc).await;
        #[cfg(not(target_arch = "wasm32"))]
        let instance = wgpu::Instance::new(desc);
        let surface = instance
            .create_surface(window)
            .map_err(RendererError::Surface)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            })
            .await
            .map_err(RendererError::Adapter)?;
        log::info!("GPU adapter: {:?}", adapter.get_info());

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("rge device"),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(RendererError::Device)?;

        let mut config = surface
            .get_default_config(&adapter, width.max(1), height.max(1))
            .ok_or(RendererError::UnsupportedSurface)?;
        // Prefer an sRGB surface so blending happens in linear space.
        let caps = surface.get_capabilities(&adapter);
        if let Some(srgb) = caps.formats.iter().copied().find(|f| f.is_srgb()) {
            config.format = srgb;
        } else if config.format.add_srgb_suffix() != config.format {
            // WebGPU canvases only offer non-sRGB formats; render through an sRGB view.
            config.view_formats = vec![config.format.add_srgb_suffix()];
        }
        let target_format = config
            .view_formats
            .first()
            .copied()
            .unwrap_or(config.format);
        log::info!(
            "surface format: {:?}, render target: {target_format:?}",
            config.format
        );
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::include_wgsl!("sprite.wgsl"));

        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rge globals layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rge texture layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let make_globals = |label: &str| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size_of::<Globals>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &globals_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            (buffer, bind_group)
        };
        let world_globals = make_globals("rge world globals");
        let screen_globals = make_globals("rge screen globals");

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rge pipeline layout"),
            bind_group_layouts: &[Some(&globals_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rge sprite pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(Instance::layout())],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let make_sampler = |filter: wgpu::FilterMode, label: &str| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                // Repeat lets sprites tile a texture via uv_rect values above 1.
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        let linear_sampler = make_sampler(wgpu::FilterMode::Linear, "rge linear sampler");
        let nearest_sampler = make_sampler(wgpu::FilterMode::Nearest, "rge nearest sampler");

        let instance_capacity = 1024;
        let instance_buffer = Self::create_instance_buffer(&device, instance_capacity);

        let mut renderer = Self {
            surface,
            device,
            queue,
            config,
            target_format,
            pipeline,
            world_globals,
            screen_globals,
            texture_layout,
            linear_sampler,
            nearest_sampler,
            textures: HashMap::new(),
            instance_buffer,
            instance_capacity,
            instances: Vec::new(),
        };
        renderer.upload_texture(&TextureUpload {
            id: TextureId::WHITE,
            width: 1,
            height: 1,
            rgba: vec![255; 4],
            pixelated: false,
        });
        Ok(renderer)
    }

    fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rge instances"),
            size: (capacity * size_of::<Instance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Resizes the swapchain. Call when the window size (physical pixels) changes.
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }

    /// Uploads RGBA pixel data for a texture handle (replacing any previous data).
    pub fn upload_texture(&mut self, upload: &TextureUpload) {
        let size = wgpu::Extent3d {
            width: upload.width,
            height: upload.height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rge texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &upload.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * upload.width),
                rows_per_image: Some(upload.height),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = if upload.pixelated {
            &self.nearest_sampler
        } else {
            &self.linear_sampler
        };
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rge texture bind group"),
            layout: &self.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        self.textures.insert(
            upload.id,
            GpuTexture {
                _texture: texture,
                bind_group,
            },
        );
    }

    /// Draws one frame. `textures` are uploaded first.
    pub fn render(&mut self, list: &DrawList, textures: Vec<TextureUpload>) {
        for upload in &textures {
            self.upload_texture(upload);
        }

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                self.surface.configure(&self.device, &self.config);
                frame
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return,
            wgpu::CurrentSurfaceTexture::Validation => {
                log::error!("surface validation error, skipping frame");
                return;
            }
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.target_format),
            ..Default::default()
        });

        // Camera: world units are logical pixels, +y points down (like Godot).
        let (min, max) = list.view_bounds();
        for (globals, (min, max)) in [
            (&self.world_globals.0, (min, max)),
            (&self.screen_globals.0, (Vec2::ZERO, list.viewport)),
        ] {
            self.queue.write_buffer(
                globals,
                0,
                bytemuck::bytes_of(&Globals {
                    view_proj: ortho_y_down(min, max).to_cols_array_2d(),
                }),
            );
        }

        // Build instances and batches of consecutive items that share a texture
        // and a coordinate space.
        self.instances.clear();
        let mut batches: Vec<((TextureId, bool), u32, u32)> = Vec::new();
        for item in &list.items {
            let texture = if self.textures.contains_key(&item.texture) {
                item.texture
            } else {
                TextureId::WHITE
            };
            let m = item.transform.matrix2;
            let t: Vec2 = item.transform.translation;
            self.instances.push(Instance {
                basis: [m.x_axis.x, m.x_axis.y, m.y_axis.x, m.y_axis.y],
                translation: [t.x, t.y],
                shape: item.shape as u32,
                _pad: 0,
                color: item.color.to_linear(),
                uv: item.uv,
            });
            let index = (self.instances.len() - 1) as u32;
            let key = (texture, item.screen_space);
            match batches.last_mut() {
                Some((k, _, end)) if *k == key => *end = index + 1,
                _ => batches.push((key, index, index + 1)),
            }
        }

        if self.instances.len() > self.instance_capacity {
            self.instance_capacity = self.instances.len().next_power_of_two();
            self.instance_buffer =
                Self::create_instance_buffer(&self.device, self.instance_capacity);
        }
        if !self.instances.is_empty() {
            self.queue.write_buffer(
                &self.instance_buffer,
                0,
                bytemuck::cast_slice(&self.instances),
            );
        }

        let [r, g, b, a] = list.clear_color.to_linear();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rge frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rge main pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: r as f64,
                            g: g as f64,
                            b: b as f64,
                            a: a as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !self.instances.is_empty() {
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, self.instance_buffer.slice(..));
                for ((texture, screen_space), start, end) in batches {
                    let globals = if screen_space {
                        &self.screen_globals.1
                    } else {
                        &self.world_globals.1
                    };
                    pass.set_bind_group(0, globals, &[]);
                    pass.set_bind_group(1, &self.textures[&texture].bind_group, &[]);
                    pass.draw(0..6, start..end);
                }
            }
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
    }
}

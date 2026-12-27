//! Two depth pictures per scene tree. Their squares and what goes into
//! them come from the lights, independently of what the camera sees.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Mutex;

use bytemuck::{Pod, Zeroable};
use rge_core::{
    Batches3D, MAX_LIGHTS_3D, MAX_SHADOW_VIEWS_3D, RenderScene3D, RenderShadow3D,
    RenderShadowView3D, TextureId, Transparency,
};

use super::Pending;
use super::{
    Canvas3D, DEPTH_FORMAT, LaterError, Look, Pipelines3D, Place, Renderer, Vertex, depth,
    ways::KEPT_FRAMES,
};
use crate::uniform_block;

const SHADED: &str = concat!(
    include_str!("tonemap.wgsl"),
    include_str!("material.wgsl"),
    include_str!("mesh.wgsl"),
    include_str!("factors.wgsl"),
    include_str!("solid.wgsl"),
    include_str!("flat.wgsl"),
    include_str!("shadows.wgsl")
);

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Light {
    views: [u32; 4],
    params: [f32; 4],
}

impl From<RenderShadow3D> for Light {
    fn from(s: RenderShadow3D) -> Self {
        Self {
            views: [s.first, s.count, 0, 0],
            params: [s.bias, s.normal_bias, s.opacity, s.blur],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct View {
    matrix: [[f32; 4]; 4],
    rect: [f32; 4],
    texel: [f32; 4],
    depth: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Block {
    splits: [f32; 4],
    fade_from: [f32; 4],
    sun: Light,
    lamps: [Light; MAX_LIGHTS_3D],
}

// All rows are 16 bytes, including the last of each array.
const BYTES: usize = size_of::<Block>() + MAX_SHADOW_VIEWS_3D * size_of::<View>();
const _: () = assert!(BYTES <= 16384);

/// A smaller picture needs the same adjustment when drawing and reading.
/// Rounding the side down leaves room before the next square.
fn square(rect: [u32; 3], wanted: u32, size: u32) -> [u32; 3] {
    let scale = |n| (u64::from(n) * u64::from(size) / u64::from(wanted.max(1))) as u32;
    let [x, y, side] = rect.map(scale);
    let side = side.clamp(1, size);
    [x.min(size - side), y.min(size - side), side]
}

#[derive(Clone)]
struct Pipelines {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    casts: Casts,
    scissor: Option<wgpu::ShaderModule>,
    module: wgpu::ShaderModule,
    mesh_layout: wgpu::PipelineLayout,
    meshes: Vec<(Look, wgpu::RenderPipeline)>,
}

type Casts = [[wgpu::RenderPipeline; 3]; 2];

fn casts(
    device: &wgpu::Device,
    globals: &wgpu::BindGroupLayout,
    material: Option<&wgpu::BindGroupLayout>,
) -> Casts {
    let (source, groups) = if let Some(layout) = material {
        (
            concat!(
                include_str!("cast.wgsl"),
                include_str!("material.wgsl"),
                include_str!("scissor.wgsl"),
                include_str!("cast_mask.wgsl")
            ),
            vec![Some(globals), Some(layout)],
        )
    } else {
        (include_str!("cast.wgsl"), vec![Some(globals)])
    };
    let cast = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("rge shadow caster"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let cast_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("rge shadow caster"),
        bind_group_layouts: &groups,
        immediate_size: 0,
    });
    [false, true].map(|crossing| {
        let (vertex, fragment) = match (material.is_some(), crossing) {
            (false, false) => ("vs_cast", None),
            (false, true) => ("vs_crossing", Some("fs_crossing")),
            (true, false) => ("vs_mask", Some("fs_mask")),
            (true, true) => ("vs_mask_crossing", Some("fs_mask_crossing")),
        };
        [None, Some(wgpu::Face::Back), Some(wgpu::Face::Front)].map(|cull_mode| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("rge shadow caster"),
                layout: Some(&cast_layout),
                vertex: wgpu::VertexState {
                    module: &cast,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[Some(Vertex::layout()), Some(Place::layout())],
                },
                primitive: wgpu::PrimitiveState {
                    front_face: wgpu::FrontFace::Cw,
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(depth(true, wgpu::CompareFunction::Less)),
                multisample: Default::default(),
                fragment: fragment.map(|entry| wgpu::FragmentState {
                    module: &cast,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    })
}

impl Pipelines {
    fn new(
        device: &wgpu::Device,
        globals: &wgpu::BindGroupLayout,
        material: &wgpu::BindGroupLayout,
    ) -> Self {
        let casts = casts(device, globals, None);
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rge shadows"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(1, texture),
                entry(2, texture),
                entry(
                    3,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                ),
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rge shadows"),
            compare: Some(wgpu::CompareFunction::LessEqual),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rge meshes with shadows"),
            source: wgpu::ShaderSource::Wgsl(SHADED.into()),
        });
        let mesh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rge meshes with shadows"),
            bind_group_layouts: &[Some(globals), Some(material), Some(&layout)],
            immediate_size: 0,
        });
        Self {
            layout,
            sampler,
            casts,
            scissor: None,
            module,
            mesh_layout,
            meshes: Vec::new(),
        }
    }

    fn get(&self, look: Look) -> Option<&wgpu::RenderPipeline> {
        self.meshes.iter().find(|(l, _)| *l == look).map(|(_, p)| p)
    }
}

/// Only pipelines are shared between trees. Each canvas has its own
/// answers for the memory it asked for.
#[derive(Default)]
pub(super) struct Support {
    pipelines: Option<Pipelines>,
    pending: Option<Pending<Pipelines>>,
    broken: bool,
    masks: Option<Casts>,
}

struct Square {
    batches: Batches3D,
    camera: (wgpu::Buffer, wgpu::BindGroup),
    first: u32,
}

struct Picture {
    wanted: u32,
    rendered: u32,
    size: u32,
    texture: wgpu::TextureView,
    revision: Option<u64>,
    masks: HashMap<TextureId, u64>,
    views: Vec<RenderShadowView3D>,
    squares: Vec<Square>,
    redraw: bool,
}

impl Picture {
    fn texture(device: &wgpu::Device, size: u32) -> wgpu::TextureView {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rge shadow map"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        texture.create_view(&Default::default())
    }
}

/// Owned by the canvas, so a second tree may even use the same mesh ids.
#[derive(Default)]
pub(super) struct Shadows {
    pictures: [Option<Picture>; 2],
    receiver: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    places: Option<wgpu::Buffer>,
    active: bool,
    pending: Option<Pending<Update>>,
    delayed: bool,
    idle: [u32; 2],
    keep: [u32; 2],
    rebind: bool,
    failed: Vec<[u32; 2]>,
    /// `Ways3D::lost` when they were last drawn.
    lost: u32,
}

impl Shadows {
    pub(crate) fn changed(&mut self, id: TextureId) {
        for p in self.pictures.iter_mut().flatten() {
            if p.masks.contains_key(&id) {
                p.revision = None;
            }
        }
    }

    fn bind(
        &self,
        device: &wgpu::Device,
        gpu: &Pipelines,
        update: &Update,
    ) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rge shadows"),
            size: BYTES as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // A missing picture is never sampled. Bind the other one twice.
        let texture = |i: usize| {
            let picture_at = |i: usize| update.pictures[i].as_ref().or(self.pictures[i].as_ref());
            let picture = picture_at(i).or_else(|| picture_at(1 - i)).unwrap();
            wgpu::BindingResource::TextureView(&picture.texture)
        };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rge shadows"),
            layout: &gpu.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: texture(0),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: texture(1),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&gpu.sampler),
                },
            ],
        });
        (buffer, group)
    }
}

#[derive(Default)]
struct Update {
    sizes: [u32; 2],
    pictures: [Option<Picture>; 2],
    receiver: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    places: Option<wgpu::Buffer>,
}

impl Support {
    /// A receiver can prepare its pipeline while the shadow maps are being made.
    pub(super) fn layout(&self) -> Option<&wgpu::BindGroupLayout> {
        self.gpu().map(|gpu| &gpu.layout)
    }

    fn gpu(&self) -> Option<&Pipelines> {
        self.pipelines
            .as_ref()
            .or_else(|| self.pending.as_ref().map(|p| &p.made))
    }

    fn poll(&mut self) {
        match Pending::poll(&mut self.pending) {
            Ok(Some(pipelines)) => self.pipelines = Some(pipelines),
            Ok(None) => {}
            Err(e) => {
                self.pipelines = None;
                self.broken = true;
                log::warn!("drawing 3D without shadows: {e}");
            }
        }
    }
}

impl Pipelines3D {
    fn ensure_shadow_pipelines(&mut self, renderer: &Renderer) {
        let support = &mut self.shadows;
        if support.pending.is_some()
            || support
                .pipelines
                .as_ref()
                .is_some_and(|gpu| self.meshes.iter().all(|(look, _)| gpu.get(*look).is_some()))
        {
            return;
        }
        let (made, later) = renderer.catching_later(|device| {
            let mut gpu = support.pipelines.clone().unwrap_or_else(|| {
                Pipelines::new(device, &renderer.globals_layout, &self.material_layout)
            });
            for &(look, _) in &self.meshes {
                // Prepare both sample counts so switching MSAA can use a confirmed pipeline.
                for way in renderer.ways_3d.possible(rge_core::Msaa::X4) {
                    if way.is_float() != look.way.is_float() {
                        continue;
                    }
                    let look = Look { way, ..look };
                    if gpu.get(look).is_some() {
                        continue;
                    }
                    let module = if look.scissor {
                        gpu.scissor
                            .get_or_insert_with(|| super::scissor_shader(device, true))
                    } else {
                        &gpu.module
                    };
                    let pipeline = Pipelines3D::make(
                        device,
                        look,
                        renderer.target_format,
                        way.samples(),
                        &gpu.mesh_layout,
                        module,
                    );
                    gpu.meshes.push((look, pipeline));
                }
            }
            gpu
        });
        support.pending = Some(Pending {
            made,
            answer: Mutex::new(renderer.shadow_answer(later)),
        });
        support.poll();
    }
}

impl Renderer {
    /// For tests: how many shadow maps the last frame drew, including other trees.
    #[doc(hidden)]
    pub fn shadow_passes_3d(&self) -> u32 {
        self.shadow_passes
    }

    /// For tests: make the next shadow texture fail validation.
    #[doc(hidden)]
    pub fn test_shadow_failure(&mut self) {
        self.fail_shadow_texture = true;
    }

    /// For tests: delay the answers from the GPU as in a browser.
    #[doc(hidden)]
    pub fn test_shadow_delay(&mut self, delay: bool) {
        self.delay_shadows = delay;
    }

    pub(super) fn shadow_answer(&self, real: Pin<Box<dyn LaterError>>) -> Pin<Box<dyn LaterError>> {
        if !self.delay_shadows {
            return real;
        }
        Box::pin(async move {
            let answer = real.await;
            let mut asked = 0;
            std::future::poll_fn(|_| {
                asked += 1;
                if asked > 2 {
                    std::task::Poll::Ready(())
                } else {
                    std::task::Poll::Pending
                }
            })
            .await;
            answer
        })
    }

    pub(crate) fn age_shadows(&mut self, drop_all: bool) {
        if !drop_all {
            let super::Support3D::Ready(p) = &mut self.support_3d else {
                return;
            };
            p.shadows.poll();
            if p.shadows.pipelines.is_none() && !p.shadows.broken && p.shadows.pending.is_none() {
                return;
            }
        }
        let others = self.views.values_mut().map(|v| &mut v.canvas);
        for canvas in std::iter::once(&mut self.canvas).chain(others) {
            let Some(scene) = &mut canvas.scene_3d else {
                continue;
            };
            let Some(shadows) = &mut scene.shadows else {
                continue;
            };
            if drop_all {
                scene.shadows = None;
                continue;
            }
            shadows.poll();
            for (i, slot) in shadows.pictures.iter_mut().enumerate() {
                shadows.idle[i] = shadows.idle[i].saturating_add(1);
                if slot.is_some() && shadows.pending.is_none() && shadows.idle[i] > shadows.keep[i]
                {
                    *slot = None;
                    shadows.rebind = true;
                }
            }
            if shadows.pictures.iter().all(Option::is_none) {
                shadows.receiver = None;
                shadows.places = None;
                if shadows.failed.is_empty() && !shadows.delayed {
                    scene.shadows = None;
                }
            }
        }
    }

    pub(super) fn prepare_shadows(
        &mut self,
        pipelines: &mut Pipelines3D,
        canvas: &mut Canvas3D,
        scene: &RenderScene3D,
        errors: &mut Vec<String>,
    ) {
        if let Some(shadows) = &mut canvas.shadows {
            shadows.active = false;
        }
        if scene.shadow_views.is_empty() || scene.unshaded || pipelines.shadows.broken {
            return;
        }
        pipelines.ensure_shadow_pipelines(self);
        let support = &pipelines.shadows;
        let Some(gpu) = support.gpu() else {
            return;
        };
        let mut shadows = canvas.shadows.take().unwrap_or_default();
        if std::mem::replace(&mut shadows.lost, self.ways_3d.lost) != self.ways_3d.lost {
            // They were in a frame that the GPU refused.
            for picture in shadows.pictures.iter_mut().flatten() {
                picture.revision = None;
            }
        }
        if !shadows.failed.contains(&scene.shadow_sizes) {
            let sun = scene.sun.and_then(|s| s.shadow);
            let (sun_views, lamp_views) = scene
                .shadow_views
                .split_at(sun.map_or(0, |s| s.count as usize));
            let views = [sun_views, lamp_views];
            shadows.ensure(self, gpu, scene, views);
            // An occasional preview should keep its maps until its next visit.
            // Remember the interval even if the old maps have already expired.
            for (i, views) in views.iter().enumerate() {
                if !views.is_empty() {
                    shadows.keep[i] = if shadows.delayed {
                        shadows.idle[i]
                            .max(2 * KEPT_FRAMES)
                            .saturating_add(KEPT_FRAMES)
                    } else {
                        KEPT_FRAMES
                    };
                    shadows.idle[i] = 0;
                }
            }
            shadows.active = support.pipelines.is_some()
                && shadows.prepare(self, pipelines, canvas, scene, views, errors);
        }
        canvas.shadows = Some(shadows);
    }
}

impl Shadows {
    fn stage(&mut self, renderer: &Renderer, made: Update, later: Pin<Box<dyn LaterError>>) {
        self.pending = Some(Pending {
            made,
            answer: Mutex::new(renderer.shadow_answer(later)),
        });
        self.poll();
        self.delayed |= self.pending.is_some();
    }

    fn poll(&mut self) {
        let Some(pending) = &self.pending else { return };
        let sizes = pending.made.sizes;
        match Pending::poll(&mut self.pending) {
            Ok(Some(update)) => {
                for (slot, new) in self.pictures.iter_mut().zip(update.pictures) {
                    if new.is_some() {
                        *slot = new;
                    }
                }
                if update.receiver.is_some() {
                    self.receiver = update.receiver;
                    self.rebind = false;
                }
                if update.places.is_some() {
                    self.places = update.places;
                }
            }
            Ok(None) => {}
            Err(e) => {
                self.failed.push(sizes);
                log::warn!("drawing 3D without shadows at {sizes:?}: {e}");
            }
        }
    }

    fn ensure(
        &mut self,
        renderer: &mut Renderer,
        gpu: &Pipelines,
        scene: &RenderScene3D,
        views: [&[RenderShadowView3D]; 2],
    ) {
        if let Some(p) = &self.pending {
            if p.made.sizes == scene.shadow_sizes {
                return;
            }
            self.pending = None;
        }
        let sizes = scene.shadow_sizes;
        let grow = [0, 1].map(|i| {
            !views[i].is_empty()
                && self.pictures[i]
                    .as_ref()
                    .is_none_or(|p| p.wanted != sizes[i] || p.squares.len() < views[i].len())
        });
        if !grow.contains(&true) && !self.rebind && self.receiver.is_some() {
            return;
        }
        let need_texture = (0..2).any(|i| {
            grow[i]
                && self.pictures[i]
                    .as_ref()
                    .is_none_or(|p| p.wanted != sizes[i])
        });
        let fail = need_texture && std::mem::take(&mut renderer.fail_shadow_texture);
        let (update, later) = renderer.catching_later(|device| {
            let mut update = Update {
                sizes,
                ..Default::default()
            };
            for i in 0..2 {
                if !grow[i] {
                    continue;
                }
                let size = sizes[i].clamp(1, device.limits().max_texture_dimension_2d);
                let texture = self.pictures[i]
                    .as_ref()
                    .filter(|old| old.wanted == sizes[i])
                    .map(|old| old.texture.clone())
                    .unwrap_or_else(|| Picture::texture(device, if fail { 0 } else { size }));
                let mut p = Picture {
                    wanted: sizes[i],
                    rendered: 0,
                    size,
                    texture,
                    revision: None,
                    masks: HashMap::new(),
                    views: Vec::new(),
                    squares: Vec::new(),
                    redraw: false,
                };
                // For the most views at once: they are small, and one more lamp
                // must not wait for them.
                let most = [4, MAX_SHADOW_VIEWS_3D - 4][i].max(views[i].len());
                p.squares.resize_with(most, || Square {
                    batches: Batches3D::default(),
                    camera: uniform_block(device, &renderer.globals_layout, "rge light view", 80),
                    first: 0,
                });
                update.pictures[i] = Some(p);
            }
            if need_texture || self.rebind || self.receiver.is_none() {
                update.receiver = Some(self.bind(device, gpu, &update));
            }
            if self.places.is_none() {
                update.places = Some(new_places(device, scene.world.instances.len().max(1)));
            }
            update
        });
        self.stage(renderer, update, later);
    }

    fn prepare(
        &mut self,
        renderer: &mut Renderer,
        pipelines: &mut Pipelines3D,
        canvas: &mut Canvas3D,
        scene: &RenderScene3D,
        mut views: [&[RenderShadowView3D]; 2],
        errors: &mut Vec<String>,
    ) -> bool {
        let sun = scene.sun.and_then(|s| s.shadow);
        if self.receiver.is_none() || self.failed.contains(&scene.shadow_sizes) {
            return false;
        }
        // A confirmed atlas can be scaled to a new size while waiting. For
        // more lamps, keep all the views that fit their existing uniforms.
        let count = views[0].len();
        for (i, slot) in self.pictures.iter_mut().enumerate() {
            let capacity = slot.as_mut().map_or(0, |p| {
                p.redraw = false;
                p.squares.len()
            });
            if views[i].len() > capacity {
                views[i] = &views[i][..if i == 0 { 0 } else { capacity }];
            }
        }
        if views.iter().all(|v| v.is_empty()) {
            return false;
        }
        let mut block = Block::zeroed();
        if !views[0].is_empty()
            && let Some(s) = scene.sun
            && let Some(shadow) = sun
        {
            block.sun = shadow.into();
            block.splits = s.splits;
            block.fade_from[0] = s.fade_from;
        }
        for (to, lamp) in block.lamps.iter_mut().zip(&scene.lights) {
            if let Some(shadow) = lamp.shadow
                && (shadow.first + shadow.count) as usize <= count + views[1].len()
            {
                *to = shadow.into();
            }
        }
        let mut data = [View::zeroed(); MAX_SHADOW_VIEWS_3D];
        let world = &scene.world;
        let mut places = Vec::new();
        let mut previous: Option<(&[u32], u32)> = None;
        let mut index = 0;
        for (i, (slot, views)) in self.pictures.iter_mut().zip(views).enumerate() {
            if views.is_empty() {
                if i == 0 {
                    index = count;
                }
                continue;
            }
            let p = slot.as_mut().unwrap();
            let generation =
                |id: &TextureId| renderer.canvas.textures.get(id).map_or(0, |t| t.generation);
            if p.masks.iter().any(|(id, old)| generation(id) != *old) {
                p.revision = None;
            }
            p.redraw = p.revision != Some(world.revision)
                || p.views != views
                || p.rendered != scene.shadow_sizes[i];
            if p.redraw {
                p.masks.clear();
            }
            let wanted = scene.shadow_sizes[i];
            let uv = 1.0 / p.size as f32;
            for (s, view) in p.squares.iter_mut().zip(views) {
                let [x, y, side] = square(view.rect, wanted, p.size).map(|v| v as f32);
                let matrix = (view.projection * view.view).to_cols_array_2d();
                let depth = [-view.projection.z_axis.z, view.projection.w_axis.z, 0., 0.];
                data[index] = View {
                    depth,
                    matrix,
                    rect: [x * uv, y * uv, side * uv, uv],
                    texel: [
                        view.texel * view.rect[2] as f32 / side,
                        view.projection.x_axis.x.abs().recip(),
                        view.projection.y_axis.y.abs().recip(),
                        0.0,
                    ],
                };
                index += 1;
                if !p.redraw {
                    continue;
                }
                let mut camera = [[0.0; 4]; 5];
                camera[..4].copy_from_slice(&matrix);
                if i != 0 {
                    camera[4] = depth;
                }
                renderer
                    .queue
                    .write_buffer(&s.camera.0, 0, bytemuck::bytes_of(&camera));
                world.shadow_batches(&view.frustum(), &mut s.batches);
                // Adjacent splits often see exactly the same instances.
                if let Some((instances, first)) = previous
                    && instances == s.batches.instances
                {
                    s.first = first;
                } else {
                    s.first = places.len() as u32;
                    previous = Some((&s.batches.instances, s.first));
                    places.extend(
                        s.batches
                            .instances
                            .iter()
                            .map(|&i| Place::of(&world.instances[i as usize])),
                    );
                }
                // A caster may be outside the camera's view.
                for batch in &s.batches.opaque {
                    canvas.upload_mesh(&renderer.device, world, batch.mesh, errors);
                    let material = world.materials.get(&batch.material);
                    if let Some((_, m)) = material
                        && m.transparency == Transparency::AlphaScissor
                    {
                        pipelines.shadows.masks.get_or_insert_with(|| {
                            casts(
                                &renderer.device,
                                &renderer.globals_layout,
                                Some(&pipelines.material_layout),
                            )
                        });
                        let id = m.albedo_texture;
                        if super::mips::has_mipmaps(m.texture_filter) {
                            renderer.ensure_levels(&mut pipelines.mips, id, false);
                        }
                        let textures = &renderer.canvas.textures;
                        p.masks
                            .insert(id, textures.get(&id).map_or(0, |t| t.generation));
                        let parts = super::MaterialParts {
                            layout: &pipelines.material_layout,
                            samplers: &pipelines.samplers,
                            textures,
                        };
                        canvas.upload_material(
                            &renderer.device,
                            &renderer.queue,
                            material,
                            batch.material,
                            &parts,
                        );
                    }
                }
            }
        }
        if !places.is_empty() {
            let mut bytes = bytemuck::cast_slice(&places);
            let size = bytes.len() as u64;
            // Where answers come late, ask for more room before it is needed.
            if self.delayed
                && self.pending.is_none()
                && 2 * size <= renderer.device.limits().max_buffer_size
                && self
                    .places
                    .as_ref()
                    .is_some_and(|b| b.size() >= size && b.size() < 2 * size)
            {
                let (buffer, later) =
                    renderer.catching_later(|device| new_places(device, 2 * places.len()));
                let update = Update {
                    sizes: scene.shadow_sizes,
                    places: Some(buffer),
                    ..Default::default()
                };
                self.stage(renderer, update, later);
            }
            if self.places.as_ref().is_none_or(|b| b.size() < size) {
                if self.pending.is_none() {
                    let (buffer, later) =
                        renderer.catching_later(|device| new_places(device, places.len()));
                    self.stage(
                        renderer,
                        Update {
                            sizes: scene.shadow_sizes,
                            places: Some(buffer),
                            ..Default::default()
                        },
                        later,
                    );
                }
                if self.failed.contains(&scene.shadow_sizes) {
                    return false;
                }
                if self.pending.is_some() {
                    // The old depths still describe these views while the instance buffer grows.
                    for (i, slot) in self.pictures.iter_mut().enumerate() {
                        if let Some(p) = slot
                            && p.redraw
                        {
                            p.redraw = false;
                            if p.views != views[i] || p.rendered != scene.shadow_sizes[i] {
                                return false;
                            }
                        }
                    }
                    bytes = &[];
                }
            }
            if !bytes.is_empty() {
                renderer
                    .queue
                    .write_buffer(self.places.as_ref().unwrap(), 0, bytes);
            }
        }
        for (i, (slot, views)) in self.pictures.iter_mut().zip(views).enumerate() {
            if let Some(p) = slot
                && p.redraw
            {
                p.revision = Some(world.revision);
                p.rendered = scene.shadow_sizes[i];
                p.views.clear();
                p.views.extend_from_slice(views);
            }
        }
        let (buffer, _) = self.receiver.as_ref().unwrap();
        renderer
            .queue
            .write_buffer(buffer, 0, bytemuck::bytes_of(&block));
        renderer.queue.write_buffer(
            buffer,
            size_of::<Block>() as u64,
            bytemuck::cast_slice(&data[..index]),
        );
        true
    }
}

fn new_places(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
    let most = (device.limits().max_buffer_size / size_of::<Place>() as u64) as usize;
    Canvas3D::create_places(device, count.next_power_of_two().min(most).max(count))
}

impl Pipelines3D {
    pub(super) fn receiver<'a>(&'a self, canvas: &'a Canvas3D) -> Option<Receiver<'a>> {
        let shadows = canvas.shadows.as_ref().filter(|s| s.active)?;
        let gpu = self.shadows.pipelines.as_ref()?;
        Some(Receiver {
            shadows,
            gpu,
            masks: self.shadows.masks.as_ref(),
        })
    }
}

pub(super) struct Receiver<'a> {
    shadows: &'a Shadows,
    gpu: &'a Pipelines,
    masks: Option<&'a Casts>,
}

/// Test the depth interval of each transformed surface box. Only batches
/// that can cross the near plane have to give up early depth testing.
fn crosses_near(
    world: &rge_core::RenderWorld3D,
    batches: &Batches3D,
    batch: &rge_core::Batch3D,
    plane: glam::Vec4,
) -> bool {
    let bounds = world.meshes[&batch.mesh].data.surfaces[batch.surface as usize].aabb;
    let center = glam::Vec3A::from(bounds.center());
    let half = glam::Vec3A::from(bounds.size * 0.5);
    let normal = glam::Vec3A::from(plane.truncate());
    let ids = &batches.instances[batch.first as usize..][..batch.count as usize];
    ids.iter().any(|&id| {
        let transform = &world.instances[id as usize].transform;
        let axis = transform.matrix3.transpose() * normal;
        let distance = axis.dot(center) + normal.dot(transform.translation) + plane.w;
        let reach = axis.abs().dot(half);
        let scale = axis.abs().dot(center.abs())
            + normal.abs().dot(transform.translation.abs())
            + plane.w.abs();
        distance.abs() <= reach + 8.0 * f32::EPSILON * (scale + reach)
    })
}

impl Receiver<'_> {
    pub(super) fn bind(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(2, &self.shadows.receiver.as_ref().unwrap().1, &[]);
    }

    pub(super) fn get(&self, look: Look) -> Option<&wgpu::RenderPipeline> {
        self.gpu.get(look)
    }

    pub(super) fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        canvas: &Canvas3D,
        scene: &RenderScene3D,
        drawn: &mut super::Drawn3D,
    ) {
        for (i, slot) in self.shadows.pictures.iter().enumerate() {
            let Some(p) = slot.as_ref().filter(|p| p.redraw) else {
                continue;
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rge shadow pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &p.texture,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            drawn.shadow_passes += 1;
            let Some(places) = &self.shadows.places else {
                continue;
            };
            pass.set_vertex_buffer(1, places.slice(..));
            for (s, view) in p.squares.iter().zip(&p.views) {
                let [x, y, side] = square(view.rect, scene.shadow_sizes[i], p.size);
                pass.set_viewport(x as f32, y as f32, side as f32, side as f32, 0.0, 1.0);
                pass.set_scissor_rect(x, y, side, side);
                pass.set_bind_group(0, &s.camera.1, &[]);
                let near = (view.projection * view.view).row(2);
                for batch in &s.batches.opaque {
                    let Some(surface) = canvas.surface(batch.mesh, batch.surface) else {
                        continue;
                    };
                    // Both projections have the same Y direction. Only a mirror
                    // changes the winding, just as for the camera.
                    let material = scene.world.materials.get(&batch.material).map(|(_, m)| m);
                    let mode = material.map(|m| m.cull_mode).unwrap_or_default();
                    let casts =
                        if material.is_some_and(|m| m.transparency == Transparency::AlphaScissor) {
                            pass.set_bind_group(1, canvas.material(batch.material).unwrap(), &[]);
                            self.masks.unwrap()
                        } else {
                            &self.gpu.casts
                        };
                    let culled = Look::culled(mode, batch.mirrored);
                    let pipeline = match (batch.double_sided, culled) {
                        (true, _) | (_, None) => 0,
                        (_, Some(wgpu::Face::Back)) => 1,
                        (_, Some(wgpu::Face::Front)) => 2,
                    };
                    let crossing = i == 0 && crosses_near(&scene.world, &s.batches, batch, near);
                    pass.set_pipeline(&casts[usize::from(crossing)][pipeline]);
                    pass.set_vertex_buffer(0, surface.vertices.slice(..));
                    pass.set_index_buffer(surface.indices.slice(..), wgpu::IndexFormat::Uint32);
                    let start = s.first + batch.first;
                    pass.draw_indexed(0..surface.count, 0, start..start + batch.count);
                    drawn.draw_calls += 1;
                }
            }
            pass.set_scissor_rect(0, 0, p.size, p.size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::square;

    #[test]
    fn small_squares_survive_a_smaller_picture() {
        assert_eq!(square([7168, 2048, 1024], 8192, 2048), [1792, 512, 256]);
        assert_eq!(square([8190, 8190, 2], 8192, 2048), [2047, 2047, 1]);
        assert_eq!(square([256, 128, 128], 512, 512), [256, 128, 128]);
    }
}

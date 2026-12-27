//! The 3D pass: meshes, lamps, one sun and the light from all sides, in front of a
//! background. `rge_core` decides what is drawn, and in which order; whatever is
//! 2D is drawn over it afterwards.
//!
//! Nothing here exists before the first list with a `Camera3D` is drawn.

use bytemuck::{Pod, Zeroable};
use rge_core::{
    Batch3D, Batches3D, BlendMode, CullMode3D, MAX_LIGHTS_3D, RenderLight3D, RenderScene3D,
    RenderWorld3D, ToneMapper, Transparency, Vec3,
};
use std::{pin::Pin, sync::Mutex};

use crate::{PipelineParts, Renderer, ready};

mod mips;
mod normal_shader;
mod normals;
mod resources;
mod shadows;
mod ways;

use mips::{MipPipelines, Samplers3D};
pub(crate) use resources::Canvas3D;
use resources::{DEPTH_FORMAT, MaterialParts, Place, Vertex};
use ways::Made;
use ways::Shape;
pub use ways::Way3D;
pub(crate) use ways::{Abilities, LaterError, Ways3D};

/// A WebGPU error can arrive several frames after creation. Only confirmed
/// resources may be used by the encoder that draws the scene.
struct Pending<T> {
    made: T,
    answer: Mutex<Pin<Box<dyn LaterError>>>,
}

impl<T> Pending<T> {
    fn answer(&mut self) -> Option<Option<wgpu::Error>> {
        let answer = self.answer.get_mut().unwrap_or_else(|e| e.into_inner());
        ready(answer.as_mut())
    }

    fn poll(slot: &mut Option<Self>) -> Result<Option<T>, wgpu::Error> {
        let Some(error) = slot.as_mut().and_then(Self::answer) else {
            return Ok(None);
        };
        let made = slot.take().unwrap().made;
        error.map_or(Ok(Some(made)), Err)
    }
}

const MESH_WGSL: &str = concat!(
    include_str!("tonemap.wgsl"),
    include_str!("material.wgsl"),
    include_str!("mesh.wgsl"),
    include_str!("factors.wgsl"),
    include_str!("solid.wgsl"),
    include_str!("flat.wgsl"),
    include_str!("plain.wgsl")
);

const TONEMAP_WGSL: &str = concat!(
    include_str!("tonemap.wgsl"),
    include_str!("tonemap_pass.wgsl")
);

/// One lamp in the frame. Each row ends on a WebGL2 uniform boundary.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Lamp {
    position_range: [f32; 4],
    light_specular: [f32; 4],
    direction_cos: [f32; 4],
    decay: [f32; 4],
}

impl Lamp {
    fn new(lamp: &RenderLight3D) -> Self {
        // Godot doubles light_specular for local lights. Both they and the
        // sun give a reflection of strength 1 with their defaults.
        let light = lamp.light.extend(2.0 * lamp.specular);
        let mut made = Self {
            position_range: lamp.position.extend(lamp.range).to_array(),
            light_specular: light.to_array(),
            ..Self::zeroed()
        };
        made.decay[0] = lamp.attenuation;
        if let Some(cone) = lamp.cone {
            made.direction_cos = cone.direction.extend(cone.angle_cos).to_array();
            made.decay[1] = cone.attenuation.recip();
        }
        made
    }
}

/// The uniform block of a frame. Layout must match `mesh.wgsl` and
/// `tonemap_pass.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Frame3D {
    view_proj: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    camera: [f32; 4],
    sun_toward: [f32; 4],
    /// The last one is the strength of its reflection.
    sun_light: [f32; 4],
    ambient: [f32; 4],
    background: [f32; 4],
    /// Seconds since the game started, 1 if all is unshaded, lamp count.
    params: [f32; 4],
    /// The number of the mode, the exposure, and 1 if meshes are drawn in the
    /// colors of the screen.
    tonemap: [f32; 4],
    tonemap_params: [f32; 4],
    lamps: [Lamp; MAX_LIGHTS_3D],
}

/// 1 if meshes are drawn in the colors of the screen, for `Frame3D::tonemap`.
fn at_once(way: Way3D) -> f32 {
    f32::from(u8::from(!way.is_float()))
}

impl Frame3D {
    fn new(scene: &RenderScene3D, time: f32, way: Way3D) -> Self {
        let view = scene.camera.view_matrix();
        let projection = scene.camera.projection_matrix();
        let place = view.inverse();
        // With an orthogonal camera all rays go the same way.
        let camera = if projection.w_axis.w == 1.0 {
            place.z_axis
        } else {
            place.w_axis
        };
        let sun = scene.sun.as_ref();
        let mut lamps = [Lamp::zeroed(); MAX_LIGHTS_3D];
        let count = scene.lights.len().min(lamps.len());
        for (to, from) in lamps.iter_mut().zip(&scene.lights) {
            *to = Lamp::new(from);
        }
        // As `tonemap` in `tonemap.wgsl` has them.
        let mode = match scene.tonemap.mode {
            ToneMapper::Reinhardt => 1.0,
            ToneMapper::Filmic => 2.0,
            ToneMapper::Aces => 3.0,
            ToneMapper::Agx => 4.0,
            _ => 0.0,
        };
        Self {
            view_proj: (projection * view).to_cols_array_2d(),
            view: view.to_cols_array_2d(),
            camera: camera.to_array(),
            sun_toward: sun.map_or([0.0; 4], |s| s.toward.extend(0.0).to_array()),
            sun_light: sun.map_or([0.0; 4], |s| {
                let strength = if s.specular.is_finite() {
                    s.specular.clamp(0.0, 1e4)
                } else {
                    0.0
                };
                s.light.extend(strength).to_array()
            }),
            ambient: scene.ambient.extend(0.0).to_array(),
            background: scene.background.extend(1.0).to_array(),
            params: [time, f32::from(u8::from(scene.unshaded)), count as f32, 0.0],
            tonemap: [mode, scene.tonemap.exposure, at_once(way), 0.0],
            tonemap_params: scene.tonemap.params,
            lamps,
        }
    }
}

/// What needs a pipeline of its own: what is drawn into, which triangles are not
/// drawn, and whether what is behind shines through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    way: Way3D,
    culled: Option<wgpu::Face>,
    is_transparent: bool,
    scissor: bool,
}

impl Look {
    fn culled(mode: CullMode3D, mirrored: bool) -> Option<wgpu::Face> {
        let culled = match mode {
            CullMode3D::Back => Some(wgpu::Face::Back),
            CullMode3D::Front => Some(wgpu::Face::Front),
            CullMode3D::Disabled => None,
        };
        let turned = culled.map(|face| match face {
            wgpu::Face::Back => wgpu::Face::Front,
            wgpu::Face::Front => wgpu::Face::Back,
        });
        if mirrored { turned } else { culled }
    }

    fn of(world: &RenderWorld3D, batch: &Batch3D, way: Way3D) -> Self {
        let material = world.materials.get(&batch.material).map(|(_, m)| m);
        Self {
            way,
            culled: Self::culled(
                material.map(|m| m.cull_mode).unwrap_or_default(),
                batch.mirrored,
            ),
            scissor: material.is_some_and(|m| m.transparency == Transparency::AlphaScissor),
            is_transparent: material.is_some_and(|m| m.transparency == Transparency::Alpha),
        }
    }
}

/// The part of the renderer that is the same for all 3D scenes.
pub(crate) struct Pipelines3D {
    module: wgpu::ShaderModule,
    scissor: Option<wgpu::ShaderModule>,
    material_layout: wgpu::BindGroupLayout,
    mesh_layout: wgpu::PipelineLayout,
    background_layout: wgpu::PipelineLayout,
    /// Of the group with the light of a scene.
    light_layout: wgpu::BindGroupLayout,
    tonemap_layout: wgpu::PipelineLayout,
    /// All are made when they are first needed. There are at most nine for the
    /// meshes of each way.
    tonemap: Option<wgpu::RenderPipeline>,
    backgrounds: Vec<(Way3D, wgpu::RenderPipeline)>,
    meshes: Vec<(Look, wgpu::RenderPipeline)>,
    samplers: Samplers3D,
    mips: MipPipelines,
    shadows: shadows::Support,
    normals: normals::Support,
}

/// Whether 3D can be drawn.
#[derive(Default)]
pub(crate) enum Support3D {
    /// Nothing 3D was drawn yet.
    #[default]
    Unknown,
    Ready(Box<Pipelines3D>),
    /// The GPU refuses it, which was reported.
    Broken,
}

impl Pipelines3D {
    fn new(device: &wgpu::Device, globals_layout: &wgpu::BindGroupLayout, source: &str) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rge mesh shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rge 3D material layout"),
            entries: &[
                entry(
                    0,
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(
                    1,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    2,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let layout = |label, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let mesh_layout = layout(
            "rge mesh layout",
            &[Some(globals_layout), Some(&material_layout)],
        );
        let background_layout = layout("rge 3D background layout", &[Some(globals_layout)]);
        // Read pixel by pixel: not every GPU can filter it.
        let light_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rge 3D light layout"),
            entries: &[entry(
                0,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )],
        });
        let tonemap_layout = layout(
            "rge tonemap layout",
            &[Some(globals_layout), Some(&light_layout)],
        );
        Self {
            module,
            scissor: None,
            material_layout,
            mesh_layout,
            background_layout,
            light_layout,
            tonemap_layout,
            tonemap: None,
            backgrounds: Vec::new(),
            meshes: Vec::new(),
            samplers: Samplers3D::new(device),
            mips: Vec::new(),
            shadows: shadows::Support::default(),
            normals: normals::Support::default(),
        }
    }

    fn get(&self, look: Look) -> Option<&wgpu::RenderPipeline> {
        let mut all = self.meshes.iter();
        all.find(|(l, _)| *l == look).map(|(_, pipeline)| pipeline)
    }

    fn background(&self, way: Way3D) -> Option<&wgpu::RenderPipeline> {
        let mut all = self.backgrounds.iter();
        all.find(|(w, _)| *w == way).map(|(_, pipeline)| pipeline)
    }

    /// Fills the pass with the colors of the light that `made` has.
    fn tonemap(&self, pass: &mut wgpu::RenderPass<'_>, frame: &wgpu::BindGroup, made: &Made) {
        let (Some(pipeline), Some((_, light))) = (&self.tonemap, &made.light) else {
            return;
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(1, light, &[]);
        pass.draw(0..3, 0..1);
    }

    /// `target` is the format of the picture.
    fn make_tonemap(
        &self,
        device: &wgpu::Device,
        target: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rge tonemap shader"),
            source: wgpu::ShaderSource::Wgsl(TONEMAP_WGSL.into()),
        });
        PipelineParts {
            label: "rge tonemap",
            layout: Some(&self.tonemap_layout),
            module: &module,
            entries: ["vs_tonemap", "fs_tonemap"],
            buffers: &[],
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            samples: 1,
            target: target.into(),
        }
        .make(device)
    }

    /// `target` is the format of the picture, `samples` those of the way.
    fn make_background(
        &self,
        device: &wgpu::Device,
        way: Way3D,
        target: wgpu::TextureFormat,
        samples: u32,
    ) -> wgpu::RenderPipeline {
        PipelineParts {
            label: "rge 3D background",
            layout: Some(&self.background_layout),
            module: &self.module,
            entries: ["vs_background", "fs_background"],
            buffers: &[],
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(depth(false, wgpu::CompareFunction::Always)),
            samples,
            target: way.format(target).into(),
        }
        .make(device)
    }

    fn make(
        device: &wgpu::Device,
        look: Look,
        target: wgpu::TextureFormat,
        samples: u32,
        layout: &wgpu::PipelineLayout,
        module: &wgpu::ShaderModule,
    ) -> wgpu::RenderPipeline {
        // Transparent ones hide nothing, but what is in front hides them. What is
        // at the same place does not: a tint over a model has its mesh.
        let compare = match look.is_transparent {
            true => wgpu::CompareFunction::LessEqual,
            false => wgpu::CompareFunction::Less,
        };
        PipelineParts {
            label: "rge mesh pipeline",
            layout: Some(layout),
            module,
            entries: ["vs_mesh", "fs_mesh"],
            buffers: &[Some(Vertex::layout()), Some(Place::layout())],
            primitive: wgpu::PrimitiveState {
                // As in Godot. Only which face is culled changes for what is
                // mirrored: the shader wants to know how a triangle is seen.
                front_face: wgpu::FrontFace::Cw,
                cull_mode: look.culled,
                ..Default::default()
            },
            depth_stencil: Some(depth(!look.is_transparent, compare)),
            samples,
            target: wgpu::ColorTargetState {
                format: look.way.format(target),
                blend: look
                    .is_transparent
                    .then(|| Renderer::blend_state(BlendMode::Mix)),
                write_mask: wgpu::ColorWrites::ALL,
            },
        }
        .make(device)
    }
}

fn scissor_shader(device: &wgpu::Device, shadows: bool) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("rge alpha scissor"),
        source: wgpu::ShaderSource::Wgsl(normal_shader::shader(shadows, false, false, true).into()),
    })
}

/// All that is drawn, the opaque ones first.
fn in_order(batches: &Batches3D) -> impl Iterator<Item = &Batch3D> {
    batches.opaque.iter().chain(&batches.transparent)
}

fn depth(is_written: bool, compare: wgpu::CompareFunction) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(is_written),
        depth_compare: Some(compare),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

/// Where the 3D pass draws.
pub(crate) struct Target3D<'a> {
    pub view: &'a wgpu::TextureView,
    /// Of the whole target.
    pub size: (u32, u32),
    /// The game area: origin and size. What is outside of it is left black.
    pub area: [f32; 4],
    /// What the whole target is cleared with if the background needs nothing
    /// else, see [`plain_background`].
    pub background: Option<wgpu::Color>,
}

/// The color of the background, if there is no curve for it. A GPU rounds what it
/// clears with not always like what it draws, so whatever has no bars is cleared:
/// then it is the same color as without a camera.
pub(crate) fn plain_background(scene: &RenderScene3D) -> Option<wgpu::Color> {
    let is_plain = scene.tonemap.mode == ToneMapper::Linear;
    // As `finish` in `mesh.wgsl`.
    let seen = (scene.background * scene.tonemap.exposure).clamp(Vec3::ZERO, Vec3::splat(4096.0));
    let [r, g, b] = seen.to_array().map(f64::from);
    is_plain.then_some(wgpu::Color { r, g, b, a: 1.0 })
}

impl Target3D<'_> {
    /// The pixels whose middle is in the game area, as for the canvas: origin
    /// and size.
    fn pixels(&self) -> [u32; 4] {
        let edges = |from: f32, len: f32, most: u32| {
            let from_px = (from.round() as u32).min(most);
            (from_px, ((from + len).round() as u32).clamp(from_px, most))
        };
        let [x, y, w, h] = self.area;
        let (left, right) = edges(x, w, self.size.0);
        let (top, bottom) = edges(y, h, self.size.1);
        [left, top, right - left, bottom - top]
    }
}

/// What a 3D pass drew.
#[derive(Default)]
pub(crate) struct Drawn3D {
    /// Without that of the background.
    pub draw_calls: u32,
    pub shadow_passes: u32,
    /// How many instances of meshes.
    pub meshes: u32,
}

impl Renderer {
    /// Makes the shader and what all pipelines share, at the first call.
    fn load_3d(&mut self, source: &str) {
        if !matches!(self.support_3d, Support3D::Unknown) {
            return;
        }
        let (made, error) =
            self.catching(|device| Pipelines3D::new(device, &self.globals_layout, source));
        self.support_3d = match error {
            None => Support3D::Ready(Box::new(made)),
            Some(e) => {
                self.error(format!("nothing is drawn in 3D: {e}"));
                Support3D::Broken
            }
        };
    }

    /// Makes the pipelines that all scenes need for a way and that are not there
    /// yet. Returns what the GPU has against them.
    fn ensure_way(&self, pipelines: &mut Pipelines3D, way: Way3D) -> Result<(), wgpu::Error> {
        let target = self.target_format;
        if pipelines.background(way).is_none() {
            let samples = self.ways_3d.samples(way);
            let make = |device: &_| pipelines.make_background(device, way, target, samples);
            let (made, error) = self.catching(make);
            error.map_or(Ok(()), Err)?;
            pipelines.backgrounds.push((way, made));
        }
        if way.is_float() && pipelines.tonemap.is_none() {
            let make = |device: &_| pipelines.make_tonemap(device, target);
            let (made, error) = self.catching(make);
            error.map_or(Ok(()), Err)?;
            pipelines.tonemap = Some(made);
        }
        Ok(())
    }

    /// The same for those that `batches` need.
    fn ensure_pipelines(
        &self,
        pipelines: &mut Pipelines3D,
        way: Way3D,
        world: &RenderWorld3D,
        batches: &Batches3D,
    ) -> Result<(), wgpu::Error> {
        self.ensure_way(pipelines, way)?;
        let samples = self.ways_3d.samples(way);
        let target = self.target_format;
        let mut last = None;
        for batch in in_order(batches) {
            let new = Some((batch.material, batch.mirrored));
            if last == new {
                continue;
            }
            last = new;
            let look = Look::of(world, batch, way);
            if pipelines.get(look).is_some() {
                continue;
            }
            let make = |device: &wgpu::Device| {
                let module = if look.scissor {
                    pipelines
                        .scissor
                        .get_or_insert_with(|| scissor_shader(device, false))
                } else {
                    &pipelines.module
                };
                Pipelines3D::make(
                    device,
                    look,
                    target,
                    samples,
                    &pipelines.mesh_layout,
                    module,
                )
            };
            let (made, error) = self.catching(make);
            error.map_or(Ok(()), Err)?;
            pipelines.meshes.push((look, made));
        }
        Ok(())
    }

    /// Uploads what a 3D scene needs that the GPU does not have yet, for a
    /// target of `size` pixels. Returns the way that [`Self::draw_3d`] can draw
    /// it, if there is one.
    pub(crate) fn prepare_3d(
        &mut self,
        scene: &RenderScene3D,
        time: f32,
        size: (u32, u32),
    ) -> Option<Way3D> {
        let shape: Shape = (size, scene.msaa);
        self.load_3d(MESH_WGSL);
        // Broken, unless it gets back there.
        let support = std::mem::replace(&mut self.support_3d, Support3D::Broken);
        let Support3D::Ready(mut pipelines) = support else {
            return None;
        };
        let Some(mut way) = self.ensure_targets(shape, &mut pipelines) else {
            self.support_3d = Support3D::Ready(pipelines);
            return None;
        };
        let world = &*scene.world;
        let bytes = size_of::<Frame3D>() as u64;
        let canvas = self.canvas.scene_3d.take();
        let mut canvas =
            canvas.unwrap_or_else(|| Canvas3D::new(&self.device, &self.globals_layout, bytes));

        let has_changed = world.batches(&scene.camera.frustum(), &mut canvas.batches);
        // What is drawn as before has its pipelines.
        while has_changed || canvas.way != Some(way) {
            match self.ensure_pipelines(&mut pipelines, way, world, &canvas.batches) {
                Ok(()) => {
                    canvas.way = Some(way);
                    break;
                }
                Err(e) => {
                    if !self.refuse(way, scene.msaa, &e.to_string()) {
                        return None;
                    }
                }
            }
            let Some(next) = self.ensure_targets(shape, &mut pipelines) else {
                self.support_3d = Support3D::Ready(pipelines);
                return None;
            };
            way = next;
        }
        if has_changed {
            // Before anything is uploaded: wgpu compares each buffer that goes
            // with all new ones, which takes long after a change of level.
            canvas.forget(world);
        }
        let mut errors = Vec::new();
        // There may also be another texture behind a known id.
        if has_changed || canvas.generation != self.last_generation {
            self.ensure_mipmaps(&mut pipelines.mips, world, &canvas.batches);
            let parts = MaterialParts {
                layout: &pipelines.material_layout,
                samplers: &pipelines.samplers,
                textures: &self.canvas.textures,
            };
            errors = canvas.upload(&self.device, &self.queue, world, &parts);
            canvas.generation = self.last_generation;
        }
        if has_changed {
            let most = self.device.limits().max_buffer_size;
            errors.extend(canvas.write_places(&self.device, &self.queue, world, most));
        }
        self.prepare_shadows(&mut pipelines, &mut canvas, scene, &mut errors);
        if canvas.has_maps {
            pipelines.prepare_maps(self, &mut canvas, scene, way);
        }
        let frame = Frame3D::new(scene, time, way);
        // Leave the unused lamps on the GPU alone.
        let used = scene.lights.len().min(MAX_LIGHTS_3D);
        let end = std::mem::offset_of!(Frame3D, lamps) + used * size_of::<Lamp>();
        self.queue
            .write_buffer(&canvas.frame.0, 0, &bytemuck::bytes_of(&frame)[..end]);
        self.canvas.scene_3d = Some(canvas);
        self.support_3d = Support3D::Ready(pipelines);
        for e in errors {
            self.error(e);
        }
        Some(way)
    }

    /// Clears the target and draws a scene that [`Self::prepare_3d`] took.
    pub(crate) fn draw_3d(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &Target3D<'_>,
        scene: &RenderScene3D,
    ) -> Drawn3D {
        let mut drawn = Drawn3D::default();
        let (Support3D::Ready(pipelines), Some(canvas)) = (&self.support_3d, &self.canvas.scene_3d)
        else {
            return drawn;
        };
        let Some(made) = self.ways_3d.targets((target.size, scene.msaa)) else {
            return drawn;
        };
        let Some(background) = pipelines.background(made.way) else {
            return drawn;
        };
        // Light says where there is nothing but that color: `tonemap_pass.wgsl`.
        let a = f64::from(at_once(made.way));
        let clear = target.background.map(|color| wgpu::Color { a, ..color });
        let clear = clear.unwrap_or(wgpu::Color::BLACK);
        let shadows = pipelines.receiver(canvas);
        if let Some(receiver) = &shadows {
            receiver.draw(encoder, canvas, scene, &mut drawn);
        }
        let mut pass = made.begin_pass(encoder, target.view, clear);
        let [x, y, w, h] = target.pixels();
        pass.set_scissor_rect(x, y, w, h);
        // Whole pixels too: the samples at the edge would stay black.
        let [x, y, w, h] = [x, y, w, h].map(|v| v as f32);
        pass.set_viewport(x, y, w, h, 0.0, 1.0);

        pass.set_bind_group(0, &canvas.frame.1, &[]);
        if target.background.is_none() {
            pass.set_pipeline(background);
            pass.draw(0..3, 0..1);
        }
        if let Some(receiver) = &shadows {
            receiver.bind(&mut pass);
        }
        pass.set_vertex_buffer(1, canvas.places.slice(..));
        drawn.meshes = canvas.meshes_drawn;
        let (mut look, mut material, mut surface) = (None, None, None);
        for batch in in_order(&canvas.batches) {
            let (Some(triangles), Some(group), Some(places)) = (
                canvas.surface(batch.mesh, batch.surface),
                canvas.material(batch.material),
                canvas.places_of(batch),
            ) else {
                continue;
            };
            // Only what is not as for the one before.
            let new = Some((batch.material, batch.mirrored));
            if look != new {
                let of = Look::of(&scene.world, batch, made.way);
                let mapped = if canvas.has_maps && !scene.unshaded {
                    canvas.normals.get(&scene.world, batch, |kind| {
                        pipelines.normals.get(of, shadows.is_some(), kind)
                    })
                } else {
                    None
                };
                let pipeline = mapped
                    .map(|(p, _)| p)
                    .or_else(|| shadows.as_ref().and_then(|r| r.get(of)))
                    .or_else(|| pipelines.get(of));
                let Some(pipeline) = pipeline else {
                    continue;
                };
                pass.set_pipeline(pipeline);
                if let Some((_, group)) = mapped {
                    pass.set_bind_group(if shadows.is_some() { 3 } else { 2 }, group, &[]);
                }
                look = new;
            }
            if material != Some(batch.material) {
                pass.set_bind_group(1, group, &[]);
                material = Some(batch.material);
            }
            let new = Some((batch.mesh, batch.surface));
            if surface != new {
                pass.set_vertex_buffer(0, triangles.vertices.slice(..));
                pass.set_index_buffer(triangles.indices.slice(..), wgpu::IndexFormat::Uint32);
                surface = new;
            }
            pass.draw_indexed(0..triangles.count, 0, places);
            drawn.draw_calls += 1;
        }
        // On GL the samples get to the picture only where the scissor lets them:
        // the bars would stay as they were before.
        pass.set_scissor_rect(0, 0, target.size.0, target.size.1);
        drawn
    }

    /// If [`Self::draw_3d`] left light: draws its colors into the picture, before
    /// all that is 2D. The viewport of the pass is still the whole target, and
    /// what is outside of the game area stays as it is.
    pub(crate) fn tonemap_3d(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        target: &Target3D<'_>,
        scene: &RenderScene3D,
    ) {
        let made = self.ways_3d.targets((target.size, scene.msaa));
        let (Support3D::Ready(pipelines), Some(canvas), Some(made)) =
            (&self.support_3d, &self.canvas.scene_3d, made)
        else {
            return;
        };
        let [x, y, w, h] = target.pixels();
        pass.set_scissor_rect(x, y, w, h);
        pipelines.tonemap(pass, &canvas.frame.1, made);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard};

    use rge_core::prelude::*;

    use super::*;

    /// See [`Renderer::new_headless`].
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    /// Keep the guard until the renderer is dropped.
    pub(super) fn renderer() -> Option<(MutexGuard<'static, ()>, Renderer)> {
        let guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let renderer = pollster::block_on(Renderer::new_headless(20, 10, true));
        let ci = std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "false");
        assert!(!ci || renderer.is_ok(), "no software graphics driver");
        if let Err(e) = &renderer {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "SKIPPED, nothing was drawn: {e}");
        }
        Some((guard, renderer.ok()?))
    }

    #[test]
    fn lamps_in_the_frame() {
        let mut tree = red_ball();
        let root = tree.root();
        let spot = SpotLight3D {
            spot_angle: 60.0,
            spot_angle_attenuation: 4.0,
            spot_attenuation: -2.0,
            ..Default::default()
        };
        tree.add_child(root, Node::directional_light_3d("Sun", Default::default()));
        tree.add_child(root, Node::omni_light_3d("Lamp", Default::default()));
        tree.add_child(
            root,
            Node::spot_light_3d("Spot", spot).with_position_3d(Vec3::X),
        );
        tree.refresh();
        let scene = tree.draw_list().scene_3d.unwrap();
        for way in Way3D::ALL {
            let frame = Frame3D::new(&scene, 0.0, way);
            assert_eq!(frame.params[2], 2.0);
            assert_eq!(frame.sun_light[3], 1.0);
            let [omni, spot, ..] = frame.lamps;
            assert_eq!(omni.light_specular[3], 1.0);
            assert_eq!(omni.decay, [1.0, 0.0, 0.0, 0.0]);
            assert_eq!(spot.light_specular[3], 1.0);
            assert_eq!(spot.position_range, [1.0, 0.0, 0.0, 5.0]);
            assert_eq!(spot.decay, [-2.0, 0.25, 0.0, 0.0]);
            assert_eq!(spot.direction_cos[..3], [0.0, 0.0, -1.0]);
            assert!((spot.direction_cos[3] - 0.5).abs() < 1e-6);
        }
    }

    /// How many warnings about 3D this thread logged since the last call.
    pub(super) fn warnings() -> usize {
        thread_local!(static COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });
        struct Counter;
        impl log::Log for Counter {
            fn enabled(&self, _: &log::Metadata<'_>) -> bool {
                true
            }
            fn log(&self, record: &log::Record<'_>) {
                if record.level() == log::Level::Warn && record.target().contains("scene3d") {
                    COUNT.set(COUNT.get() + 1);
                }
            }
            fn flush(&self) {}
        }
        if log::set_logger(&Counter).is_ok() {
            log::set_max_level(log::LevelFilter::Warn);
        }
        COUNT.take()
    }

    /// A red ball in front of blue, and a green square in 2D.
    fn red_ball() -> SceneTree {
        let mut tree = SceneTree::new();
        tree.set_window_size(vec2(20.0, 10.0), 1.0);
        tree.clear_color = Color::rgb(0.0, 0.0, 1.0);
        let material = tree.materials_3d.add(StandardMaterial3D {
            albedo_color: Color::RED,
            shading_mode: rge_core::ShadingMode::Unshaded,
            ..Default::default()
        });
        let mesh = tree.meshes.add(SphereMesh {
            material,
            ..Default::default()
        });
        let root = tree.root();
        for node in [
            Node::camera_3d("Camera", Camera3D::default()).with_position_3d(vec3(0.0, 0.0, 2.0)),
            Node::mesh_instance_3d("Ball", mesh),
            Node::rect("Rect", vec2(4.0, 4.0), Color::GREEN),
        ] {
            tree.add_child(root, node);
        }
        tree
    }

    pub(super) fn picture(renderer: &mut Renderer, tree: &mut SceneTree) -> Vec<u8> {
        tree.refresh();
        let image = renderer.render_to_image(&tree.draw_list(), tree.textures.take_pending());
        image.expect("a frame").rgba
    }

    /// Of the pixel in the middle and of that in the upper left corner.
    fn two_pixels(rgba: &[u8]) -> [[u8; 3]; 2] {
        [(5 * 20 + 10) * 4, 0].map(|at| rgba[at..at + 3].try_into().expect("three channels"))
    }

    #[test]
    fn what_the_gpu_refuses_leaves_the_next_way() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = red_ball();
        let ways: Vec<_> = renderer.ways_3d.possible(Msaa::X4).collect();
        assert!(ways.len() > 1);
        warnings();
        for failing in 0..=ways.len() {
            renderer.test_3d(Way3D::ALL[0], &ways[..failing]);
            for frame in 0..3 {
                let rgba = picture(&mut renderer, &mut tree);
                let expected = ways.get(failing).copied();
                assert_eq!(renderer.way_3d(), expected);
                let ball = [255, 0, 0];
                let sky = [0, 0, 255];
                let middle = expected.map_or(sky, |_| ball);
                assert_eq!(two_pixels(&rgba), [middle, [0, 255, 0]], "{failing}");
                // Each once. After the last one there is an error.
                let is_first = usize::from(frame == 0);
                let all_fail = usize::from(expected.is_none());
                assert_eq!(warnings(), (failing - all_fail) * is_first, "{failing}");
                assert_eq!(renderer.take_errors().len(), all_fail * is_first);
            }
            // As if the others had never been there.
            if let Some(way) = ways.get(failing) {
                let fallen = picture(&mut renderer, &mut tree);
                renderer.test_3d(*way, &[]);
                assert!(fallen == picture(&mut renderer, &mut tree), "{way:?}");
                assert_eq!(renderer.way_3d(), Some(*way));
            }
        }
    }

    /// Without room for the targets of one size, others go on as before.
    #[test]
    fn a_size_may_have_no_room() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = red_ball();
        let ways: Vec<_> = renderer.ways_3d.possible(Msaa::X4).collect();
        let texture = tree.textures.create_rgba(1, 1, vec![0; 4], true);
        let mut other = red_ball();
        warnings();
        for failing in 0..=ways.len() {
            renderer.test_3d(Way3D::ALL[0], &[]);
            renderer.ways_3d.no_room = Some(((20, 10), ways[..failing].to_vec()));
            for frame in 0..3 {
                other.refresh();
                tree.draw_scene(texture, &mut other, view(30.0, 30.0));
                let rgba = picture(&mut renderer, &mut tree);
                let expected = ways.get(failing).copied();
                assert_eq!(renderer.way_3d(), expected);
                let middle = expected.map_or([0, 0, 255], |_| [255, 0, 0]);
                assert_eq!(two_pixels(&rgba), [middle, [0, 255, 0]], "{failing}");
                let mut sizes = renderer.ways_3d.sizes();
                sizes.sort();
                let good = ((30, 30), Some(ways[0]));
                assert_eq!(sizes, [((20, 10), expected), good]);
                let is_first = usize::from(frame == 0);
                assert_eq!(warnings(), failing * is_first, "{failing}");
                let errors = renderer.take_errors();
                assert_eq!(errors.len(), usize::from(expected.is_none()) * is_first);
                assert!(errors.iter().all(|e| e.contains("20x10")), "{errors:?}");
            }
            // The window gets another size.
            renderer.resize(21, 10);
            tree.set_window_size(vec2(21.0, 10.0), 1.0);
            picture(&mut renderer, &mut tree);
            assert_eq!(renderer.way_3d(), Some(ways[0]));
            renderer.resize(20, 10);
            tree.set_window_size(vec2(20.0, 10.0), 1.0);
        }
    }

    /// Browsers with WebGPU tell of it when the targets are already in use.
    #[test]
    fn that_there_is_no_room_may_be_known_later() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = red_ball();
        let ways: Vec<_> = renderer.ways_3d.possible(Msaa::X4).collect();
        warnings();
        for failing in 0..=ways.len() {
            renderer.test_3d(Way3D::ALL[0], &[]);
            renderer.ways_3d.refused_later = ways[..failing].to_vec();
            let mut drawn = Vec::new();
            for _ in 0..12 {
                picture(&mut renderer, &mut tree);
                drawn.push(renderer.way_3d());
            }
            // Each is drawn until the answer comes, and is not tried again.
            let mut expected: Vec<_> = ways[..failing].iter().flat_map(|w| [Some(*w); 2]).collect();
            expected.resize(12, ways.get(failing).copied());
            assert_eq!(drawn, expected);
            assert_eq!(warnings(), failing);
            let errors = renderer.take_errors();
            assert_eq!(errors.len(), usize::from(failing == ways.len()));
        }
    }

    /// The shadows of a frame that was refused were not drawn either.
    #[test]
    fn a_refused_frame_draws_its_shadows_again() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = red_ball();
        let sun = rge_core::DirectionalLight3D {
            shadow_enabled: true,
            ..Default::default()
        };
        tree.add_child(tree.root(), Node::directional_light_3d("Sun", sun));
        let ways: Vec<_> = renderer.ways_3d.possible(Msaa::X4).collect();
        renderer.ways_3d.refused_later = ways[..1].to_vec();
        let passes = [(); 5].map(|()| {
            picture(&mut renderer, &mut tree);
            renderer.shadow_passes_3d()
        });
        assert_eq!(passes, [1, 0, 1, 0, 0]);
    }

    /// What GL has to do, tried with a driver that tells what is wrong.
    #[test]
    fn ways_prove_themselves() {
        use Way3D::{Float1, Float4, Simple1, Simple4};
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = red_ball();
        let all: Vec<_> = renderer.ways_3d.possible(Msaa::X4).collect();
        assert_eq!(all, Way3D::ALL, "this driver can do everything");
        // Those that are wrong, what is drawn before that is known, and after.
        for (msaa, wrong, before, after) in [
            (Msaa::X4, &[][..], Simple4, Float4),
            (Msaa::X4, &[Float4], Simple4, Simple4),
            (Msaa::X4, &[Simple4], Simple4, Float4),
            // Nothing with four samples works.
            (Msaa::X4, &[Float4, Simple4], Simple4, Float1),
            (Msaa::X4, &[Float4, Simple4, Float1], Simple4, Simple1),
            (Msaa::Disabled, &[], Simple1, Float1),
            (Msaa::Disabled, &[Float1], Simple1, Simple1),
        ] {
            tree.msaa_3d = msaa;
            // Without float targets there is one way less to try.
            for first in [all[0], Simple4] {
                if msaa == Msaa::Disabled && first == Simple4 {
                    continue;
                }
                let after = match (first, after) {
                    (Simple4, Float4) if wrong.contains(&Simple4) => Float1,
                    (Simple4, Float4) => Simple4,
                    _ => after,
                };
                renderer.test_3d(first, &[]);
                renderer.ways_3d.prove_all();
                renderer.ways_3d.wrong = wrong.to_vec();
                renderer.ways_3d.is_answer_late = true;
                warnings();
                let mut frames = Vec::new();
                for frame in 0..6 {
                    if frame == 3 {
                        renderer.ways_3d.is_answer_late = false;
                    }
                    let rgba = picture(&mut renderer, &mut tree);
                    assert_eq!(two_pixels(&rgba), [[255, 0, 0], [0, 255, 0]]);
                    frames.push(renderer.way_3d());
                }
                assert_eq!(frames[..3], [Some(before); 3], "no answer yet");
                assert_eq!(frames[3..], [Some(after); 3], "{first:?}, wrong: {wrong:?}");
                let tried = wrong.iter().filter(|way| **way >= first);
                assert_eq!(warnings(), tried.count(), "{first:?}, wrong: {wrong:?}");
                assert!(renderer.take_errors().is_empty());
            }
        }
        // Each once, so the other number of samples has to as well.
        renderer.test_3d(Way3D::ALL[0], &[]);
        renderer.ways_3d.prove_all();
        for (msaa, expected) in [(Msaa::X4, 1), (Msaa::Disabled, 2), (Msaa::X4, 2)] {
            tree.msaa_3d = msaa;
            picture(&mut renderer, &mut tree);
            assert_eq!(renderer.ways_3d.count_proofs(), expected);
        }
    }

    fn view(width: f32, height: f32) -> rge_core::CanvasView {
        rge_core::CanvasView {
            size: vec2(width, height),
            scale: 1.0,
            center: vec2(width, height) / 2.0,
            zoom: 1.0,
        }
    }

    fn target_sizes(renderer: &Renderer) -> Vec<(u32, u32)> {
        let all = renderer.ways_3d.sizes().into_iter();
        let mut sizes: Vec<_> = all.map(|(size, _)| size).collect();
        sizes.sort();
        sizes
    }

    /// Tells one set of targets from another.
    fn depth(renderer: &Renderer, shape: Shape) -> Option<wgpu::Texture> {
        let made = renderer.ways_3d.targets(shape);
        made.map(|made| made.depth.texture().clone())
    }

    /// One set of targets for each size, made once and dropped when unused.
    #[test]
    fn targets_are_shared_and_do_not_pile_up() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = red_ball();
        let mut other = red_ball();
        let texture = tree.textures.create_rgba(1, 1, vec![0; 4], true);
        let window = ((20, 10), Msaa::X4);
        let mut last = None;
        for frame in 0..3 {
            other.refresh();
            tree.draw_scene(texture, &mut other, view(20.0, 10.0));
            picture(&mut renderer, &mut tree);
            assert_eq!(target_sizes(&renderer), [(20, 10)], "both have the same");
            let depth = depth(&renderer, window);
            assert!(depth.is_some() && (frame == 0 || depth == last), "{frame}");
            last = depth;
        }
        // Another number of samples for one of them, and another size.
        other.msaa_3d = Msaa::Disabled;
        tree.draw_scene(texture, &mut other, view(20.0, 10.0));
        picture(&mut renderer, &mut tree);
        assert_eq!(target_sizes(&renderer), [(20, 10), (20, 10)]);
        assert_eq!(depth(&renderer, window), last);
        let single = depth(&renderer, ((20, 10), Msaa::Disabled)).expect("made");
        assert_eq!(single.sample_count(), 1);
        tree.draw_scene(texture, &mut other, view(12.0, 12.0));
        picture(&mut renderer, &mut tree);
        assert_eq!(target_sizes(&renderer), [(12, 12), (20, 10)]);
        // Not drawn again: it could be, but not for ever.
        for _ in 0..ways::KEPT_FRAMES {
            assert_eq!(target_sizes(&renderer), [(12, 12), (20, 10)]);
            picture(&mut renderer, &mut tree);
        }
        assert_eq!(target_sizes(&renderer), [(20, 10)]);
        assert_eq!(depth(&renderer, window), last);
        for (width, height) in [(30, 20), (40, 5), (20, 10)] {
            renderer.resize(width, height);
            tree.set_window_size(vec2(width as f32, height as f32), 1.0);
            picture(&mut renderer, &mut tree);
            assert_eq!(target_sizes(&renderer), [(width, height)]);
        }
        // A hidden window comes back some time.
        for _ in 0..2 * ways::KEPT_FRAMES {
            renderer.ways_3d.end_frame(true);
        }
        assert_eq!(target_sizes(&renderer), [(20, 10)]);
        // A suspended app may not, and should be small.
        renderer.suspend();
        assert_eq!(target_sizes(&renderer), []);
        let rgba = picture(&mut renderer, &mut tree);
        assert_eq!(two_pixels(&rgba)[0], [255, 0, 0]);
        assert_eq!(target_sizes(&renderer), [(20, 10)]);
        tree.disable_3d = true;
        picture(&mut renderer, &mut tree);
        assert_eq!((target_sizes(&renderer), renderer.way_3d()), (vec![], None));
    }

    /// Large ones for the old size of the window and for the new one would be too
    /// much at once, and drivers keep the room that they had.
    #[test]
    fn old_targets_go_before_there_are_new_ones() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = red_ball();
        picture(&mut renderer, &mut tree);
        let picture = tree.textures.create_rgba(1, 1, vec![0; 4], true);
        let (small, large) = (((20, 10), Msaa::X4), ((30, 10), Msaa::X4));
        // Somebody else still wants them.
        renderer.ways_3d.want(Some(picture), Some(small));
        renderer.ways_3d.want(None, Some(large));
        assert_eq!(target_sizes(&renderer), [(20, 10)]);
        renderer.ways_3d.want(Some(picture), Some(large));
        assert_eq!(target_sizes(&renderer), []);
    }

    /// Neither the targets nor what is known about their size.
    #[test]
    fn pictures_drawn_in_turns_keep_their_targets() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = red_ball();
        let mut others = [red_ball(), red_ball()];
        let textures = [0; 2].map(|_| tree.textures.create_rgba(1, 1, vec![0; 4], true));
        let sizes = [(30, 30), (40, 30)];
        let ways: Vec<_> = renderer.ways_3d.possible(Msaa::X4).collect();
        warnings();
        for failing in 0..=ways.len() {
            renderer.test_3d(Way3D::ALL[0], &[]);
            renderer.ways_3d.no_room = Some((sizes[0], ways[..failing].to_vec()));
            let mut seen = [const { Vec::new() }; 2];
            for frame in 0..12 {
                let i = frame % 2;
                let (width, height) = sizes[i];
                others[i].refresh();
                tree.draw_scene(
                    textures[i],
                    &mut others[i],
                    view(width as f32, height as f32),
                );
                picture(&mut renderer, &mut tree);
                seen[i].push(depth(&renderer, (sizes[i], Msaa::X4)));
            }
            for (i, seen) in seen.iter().enumerate() {
                assert!(seen.iter().all(|depth| *depth == seen[0]), "{failing}");
                let is_there = i == 1 || failing < ways.len();
                assert_eq!(seen[0].is_some(), is_there);
            }
            // Not even when they were not drawn for long.
            for frame in 0..3 * ways::KEPT_FRAMES {
                if frame % (ways::KEPT_FRAMES + 20) == 0 {
                    tree.draw_scene(textures[0], &mut others[0], view(30.0, 30.0));
                }
                picture(&mut renderer, &mut tree);
            }
            assert_eq!(warnings(), failing);
            let errors = renderer.take_errors().len();
            assert_eq!(errors, usize::from(failing == ways.len()));
        }
    }

    /// Graphics memory is not kept for what is gone.
    #[test]
    fn what_is_removed_leaves_the_gpu() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = SceneTree::new();
        let root = tree.root();
        let kept = |renderer: &Renderer| {
            let canvas = renderer.canvas.scene_3d.as_ref();
            canvas.map(|c| (c.count_meshes(), c.count_materials()))
        };
        let mut draw = |tree: &mut SceneTree| {
            tree.refresh();
            renderer.render(&tree.draw_list(), Vec::new());
            kept(&renderer)
        };
        assert_eq!(draw(&mut tree), None, "nothing for a 2D scene");
        tree.add_child(root, Node::camera_3d("Camera", Camera3D::default()));
        assert_eq!(draw(&mut tree), Some((0, 0)));
        let mesh = tree.meshes.add(BoxMesh::default());
        let material = tree.materials_3d.add(StandardMaterial3D::default());
        let node = Node::mesh_instance_3d("Box", mesh).with_material_override(material);
        let id = tree.add_child(root, node);
        assert_eq!(draw(&mut tree), Some((1, 1)));
        // Its node alone may come back.
        tree.node_mut(id).unwrap().visible = false;
        assert_eq!(draw(&mut tree), Some((1, 1)));
        tree.meshes.remove(mesh);
        assert_eq!(draw(&mut tree), Some((0, 1)));
        tree.materials_3d.remove(material);
        assert_eq!(draw(&mut tree), Some((0, 0)));
    }

    /// What has no room is left out, and that is said once.
    #[test]
    fn there_may_be_too_many_instances() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = SceneTree::new();
        let root = tree.root();
        let camera = Node::camera_3d("Camera", Camera3D::default());
        tree.add_child(root, camera.with_position_3d(vec3(0.0, 0.0, 5.0)));
        for _ in 0..2 {
            let mesh = tree.meshes.add(BoxMesh::default());
            for _ in 0..3 {
                tree.add_child(root, Node::mesh_instance_3d("Box", mesh));
            }
        }
        tree.refresh();
        let list = tree.draw_list();
        let world = &*list.scene_3d.as_ref().unwrap().world;
        // Room for so many: how many errors, draw calls and meshes there are.
        for (room, expected) in [
            (6, (0, 2, 6)),
            (4, (1, 2, 4)),
            (3, (0, 1, 3)),
            (0, (0, 0, 0)),
            (6, (0, 2, 6)),
            (5, (1, 2, 5)),
        ] {
            renderer.render(&list, Vec::new());
            let canvas = renderer.canvas.scene_3d.as_mut().unwrap();
            let most = room * size_of::<[f32; 12]>() as u64;
            let error = canvas.write_places(&renderer.device, &renderer.queue, world, most);
            // Nothing changed, so it draws what was just written.
            renderer.render(&list, Vec::new());
            let drawn = (renderer.draw_calls(), renderer.meshes_drawn());
            assert_eq!((error.iter().count(), drawn.0, drawn.1), expected, "{room}");
            assert_eq!(renderer.take_errors(), Vec::<String>::new());
        }
    }

    #[test]
    fn only_shared_pictures_need_two_sets_of_levels() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut pipelines = Vec::new();
        let mut tree = SceneTree::new();
        let id = tree.textures.create_rgba(2, 1, vec![255; 8], false);
        let upload = tree.textures.take_pending().pop().unwrap();
        for emission in [true, false] {
            renderer.upload_texture(&upload);
            for _ in 0..2 {
                renderer.ensure_levels(&mut pipelines, id, emission);
                assert!(renderer.canvas.emission_levels.is_empty());
                assert_eq!(renderer.canvas.textures[&id].texture.mip_level_count(), 2);
            }
            renderer.ensure_levels(&mut pipelines, id, !emission);
            let extra = &renderer.canvas.emission_levels[&id];
            assert_ne!(extra, &renderer.canvas.textures[&id].texture);
            assert_eq!(extra.mip_level_count(), 2);
        }
    }

    /// Then a texture stays as it is, and 3D goes on.
    #[test]
    fn a_gpu_may_refuse_mipmaps() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut make = |source: &str| {
            let made = renderer
                .make_mip_pipeline(format, source, "fs_level")
                .is_some();
            (made, renderer.take_errors())
        };
        assert_eq!(make(mips::MIPS_WGSL), (true, Vec::new()));
        let (made, errors) = make(&mips::MIPS_WGSL.replace("fs_level", "other"));
        assert!(!made && errors.len() == 1, "{errors:?}");
        assert!(errors[0].contains("no mipmaps"), "{errors:?}");
    }

    /// A GPU that refuses the shader still draws the background and what is 2D.
    #[test]
    fn without_the_shader_there_is_no_3d() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        // Valid, but nothing is bound there.
        let broken = MESH_WGSL.replace("@group(0) @binding(0)", "@group(0) @binding(1)");
        renderer.load_3d(&broken);
        let mut tree = SceneTree::new();
        tree.set_window_size(vec2(20.0, 10.0), 1.0);
        let mesh = tree.meshes.add(BoxMesh::default());
        let environment = Environment {
            background_mode: rge_core::BackgroundMode::Color,
            background_color: Color::rgb(0.0, 0.0, 1.0),
            ..Default::default()
        };
        let root = tree.root();
        for node in [
            Node::camera_3d("Camera", Camera3D::default()).with_position_3d(vec3(0.0, 0.0, 2.0)),
            Node::mesh_instance_3d("Box", mesh),
            Node::world_environment("World", environment),
            Node::rect("Rect", vec2(10.0, 10.0), Color::rgb(1.0, 0.0, 0.0)),
        ] {
            tree.add_child(root, node);
        }
        for frame in 0..2 {
            tree.refresh();
            let image = renderer.render_to_image(&tree.draw_list(), Vec::new());
            let row = &image.expect("a frame").rgba[..80];
            let (red, blue) = row.split_at(40);
            assert_eq!(red, [255, 0, 0, 255].repeat(10));
            assert_eq!(blue, [0, 0, 255, 255].repeat(10));
            assert_eq!((renderer.draw_calls(), renderer.meshes_drawn()), (1, 0));
            let errors = renderer.take_errors();
            assert_eq!(errors.len(), usize::from(frame == 0), "{errors:?}");
            if let Some(e) = errors.first() {
                assert!(e.contains("nothing is drawn in 3D"), "{e}");
            }
        }
    }
}

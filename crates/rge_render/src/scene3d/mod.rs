//! The 3D pass: meshes, one sun and the light from all sides, in front of a
//! background. `rge_core` decides what is drawn, and in which order; whatever is
//! 2D is drawn over it afterwards.
//!
//! Nothing here exists before the first list with a `Camera3D` is drawn.

use bytemuck::{Pod, Zeroable};
use rge_core::{
    Batch3D, Batches3D, BlendMode, CullMode3D, Material3DId, RenderScene3D, RenderWorld3D,
    Transparency,
};

use crate::{PipelineParts, Renderer};

mod mips;
mod resources;

use mips::{MipPipelines, Samplers3D};
pub(crate) use resources::Canvas3D;
use resources::{DEPTH_FORMAT, MaterialParts, Place, Vertex};

const MESH_WGSL: &str = include_str!("mesh.wgsl");

/// The uniform block of a frame. Layout must match `mesh.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Frame3D {
    view_proj: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    camera: [f32; 4],
    sun_toward: [f32; 4],
    /// The last one is 1 if there is a sun.
    sun_light: [f32; 4],
    ambient: [f32; 4],
    background: [f32; 4],
    /// Seconds since the game started, and 1 if all is unshaded.
    params: [f32; 4],
}

impl Frame3D {
    fn new(scene: &RenderScene3D, time: f32) -> Self {
        let view = scene.camera.view_matrix();
        let sun = scene.sun.as_ref();
        Self {
            view_proj: (scene.camera.projection_matrix() * view).to_cols_array_2d(),
            view: view.to_cols_array_2d(),
            camera: view.inverse().w_axis.to_array(),
            sun_toward: sun.map_or([0.0; 4], |s| s.toward.extend(0.0).to_array()),
            sun_light: sun.map_or([0.0; 4], |s| s.light.extend(1.0).to_array()),
            ambient: scene.ambient.extend(0.0).to_array(),
            background: scene.background.extend(1.0).to_array(),
            params: [time, f32::from(u8::from(scene.unshaded)), 0.0, 0.0],
        }
    }
}

/// What needs a pipeline of its own: which triangles are not drawn, and whether
/// what is behind shines through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    culled: Option<wgpu::Face>,
    is_transparent: bool,
}

impl Look {
    fn of(world: &RenderWorld3D, material: Material3DId, is_mirrored: bool) -> Self {
        let material = world.materials.get(&material).map(|(_, m)| m);
        let culled = match material.map(|m| m.cull_mode).unwrap_or_default() {
            CullMode3D::Back => Some(wgpu::Face::Back),
            CullMode3D::Front => Some(wgpu::Face::Front),
            CullMode3D::Disabled => None,
        };
        let turned = culled.map(|face| match face {
            wgpu::Face::Back => wgpu::Face::Front,
            wgpu::Face::Front => wgpu::Face::Back,
        });
        Self {
            culled: if is_mirrored { turned } else { culled },
            is_transparent: material.is_some_and(|m| m.transparency == Transparency::Alpha),
        }
    }
}

/// The part of the renderer that is the same for all 3D scenes.
pub(crate) struct Pipelines3D {
    module: wgpu::ShaderModule,
    material_layout: wgpu::BindGroupLayout,
    mesh_layout: wgpu::PipelineLayout,
    background: wgpu::RenderPipeline,
    /// Made when they are first needed. There are at most six.
    meshes: Vec<(Look, wgpu::RenderPipeline)>,
    samplers: Samplers3D,
    mips: MipPipelines,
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
    fn new(
        device: &wgpu::Device,
        globals_layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        source: &str,
    ) -> Self {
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
        let background = PipelineParts {
            label: "rge 3D background",
            layout: Some(&background_layout),
            module: &module,
            entries: ["vs_background", "fs_background"],
            buffers: &[],
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(depth(false, wgpu::CompareFunction::Always)),
            target: format.into(),
        };
        let background = background.make(device);
        Self {
            module,
            material_layout,
            mesh_layout,
            background,
            meshes: Vec::new(),
            samplers: Samplers3D::new(device),
            mips: Vec::new(),
        }
    }

    fn get(&self, look: Look) -> Option<&wgpu::RenderPipeline> {
        let mut all = self.meshes.iter();
        all.find(|(l, _)| *l == look).map(|(_, pipeline)| pipeline)
    }

    fn make(
        &self,
        device: &wgpu::Device,
        look: Look,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        // Transparent ones hide nothing, but what is in front hides them. What is
        // at the same place does not: a tint over a model has its mesh.
        let compare = match look.is_transparent {
            true => wgpu::CompareFunction::LessEqual,
            false => wgpu::CompareFunction::Less,
        };
        PipelineParts {
            label: "rge mesh pipeline",
            layout: Some(&self.mesh_layout),
            module: &self.module,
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
            target: wgpu::ColorTargetState {
                format,
                blend: look
                    .is_transparent
                    .then(|| Renderer::blend_state(BlendMode::Mix)),
                write_mask: wgpu::ColorWrites::ALL,
            },
        }
        .make(device)
    }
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
    /// The game area: origin and size.
    pub area: [f32; 4],
    /// Whether there is something outside of it, which is left black.
    pub has_bars: bool,
}

/// What a 3D pass drew.
#[derive(Default)]
pub(crate) struct Drawn3D {
    /// Without that of the background.
    pub draw_calls: u32,
    /// How many instances of meshes.
    pub meshes: u32,
}

impl Renderer {
    /// Makes the shader and the pipeline of the background, at the first call.
    fn load_3d(&mut self, source: &str) {
        if !matches!(self.support_3d, Support3D::Unknown) {
            return;
        }
        let (made, error) = self.catching(|device| {
            Pipelines3D::new(device, &self.globals_layout, self.target_format, source)
        });
        self.support_3d = match error {
            None => Support3D::Ready(Box::new(made)),
            Some(e) => {
                self.error(format!("nothing is drawn in 3D: {e}"));
                Support3D::Broken
            }
        };
    }

    /// Uploads what a 3D scene needs that the GPU does not have yet, for a
    /// target of `size` pixels. Returns whether [`Self::draw_3d`] can draw it.
    pub(crate) fn prepare_3d(
        &mut self,
        scene: &RenderScene3D,
        time: f32,
        size: (u32, u32),
    ) -> bool {
        self.load_3d(MESH_WGSL);
        // Broken, unless it gets back there.
        let support = std::mem::replace(&mut self.support_3d, Support3D::Broken);
        let Support3D::Ready(mut pipelines) = support else {
            return false;
        };
        let world = &*scene.world;
        let bytes = size_of::<Frame3D>() as u64;
        let canvas = self.canvas.scene_3d.take();
        let mut canvas =
            canvas.unwrap_or_else(|| Canvas3D::new(&self.device, &self.globals_layout, bytes));

        let has_changed = world.batches(&scene.camera.frustum(), &mut canvas.batches);
        let mut last = None;
        // What is drawn as before has its pipelines.
        let all = has_changed.then(|| in_order(&canvas.batches));
        for batch in all.into_iter().flatten() {
            let new = Some((batch.material, batch.mirrored));
            if last == new {
                continue;
            }
            last = new;
            let look = Look::of(world, batch.material, batch.mirrored);
            if pipelines.get(look).is_some() {
                continue;
            }
            let (made, error) =
                self.catching(|device| pipelines.make(device, look, self.target_format));
            if let Some(e) = error {
                self.error(format!("nothing is drawn in 3D: {e}"));
                return false;
            }
            pipelines.meshes.push((look, made));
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
        canvas.ensure_depth(&self.device, size);
        let frame = Frame3D::new(scene, time);
        self.queue
            .write_buffer(&canvas.frame.0, 0, bytemuck::bytes_of(&frame));
        self.canvas.scene_3d = Some(canvas);
        self.support_3d = Support3D::Ready(pipelines);
        for e in errors {
            self.error(e);
        }
        true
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
        let Some(depth) = canvas.depth() else {
            return drawn;
        };
        let background = scene.background.as_dvec3();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rge 3D pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(match target.has_bars {
                        true => wgpu::Color::BLACK,
                        false => wgpu::Color {
                            r: background.x,
                            g: background.y,
                            b: background.z,
                            a: 1.0,
                        },
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [x, y, w, h] = target.area;
        pass.set_viewport(x, y, w, h, 0.0, 1.0);
        // The pixels whose middle is in there, as for the canvas.
        let edges = |from: f32, len: f32, most: u32| {
            let from_px = (from.round() as u32).min(most);
            (from_px, ((from + len).round() as u32).clamp(from_px, most))
        };
        let (left, right) = edges(x, w, target.size.0);
        let (top, bottom) = edges(y, h, target.size.1);
        pass.set_scissor_rect(left, top, right - left, bottom - top);

        pass.set_bind_group(0, &canvas.frame.1, &[]);
        if target.has_bars {
            pass.set_pipeline(&pipelines.background);
            pass.draw(0..3, 0..1);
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
                let of = Look::of(&scene.world, batch.material, batch.mirrored);
                let Some(pipeline) = pipelines.get(of) else {
                    continue;
                };
                pass.set_pipeline(pipeline);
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
        drawn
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
    fn renderer() -> Option<(MutexGuard<'static, ()>, Renderer)> {
        let guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let renderer = pollster::block_on(Renderer::new_headless(20, 10, true));
        let ci = std::env::var_os("CI").is_some_and(|v| !v.is_empty() && v != "false");
        assert!(!ci || renderer.is_ok(), "no software graphics driver");
        Some((guard, renderer.ok()?))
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

    /// Then a texture stays as it is, and 3D goes on.
    #[test]
    fn a_gpu_may_refuse_mipmaps() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut make = |source: &str| {
            let made = renderer.make_mip_pipeline(format, source).is_some();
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

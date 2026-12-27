//! Normal, metal and roughness maps keep the numbers of the picture.
//! A color view converts them to linear light before filtering.

use std::collections::HashMap;
use std::sync::Mutex;

use rge_core::{
    Batch3D, Material3DId, RenderScene3D, RenderWorld3D, ShadingMode, StandardMaterial3D,
    TextureFilter3D, TextureId,
};

use super::normal_shader::{LEVELS, shader};
use super::{Canvas3D, Look, Pending, Pipelines3D, Renderer, Samplers3D, Way3D, in_order, mips};
use crate::PipelineParts;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

fn wanted(m: &StandardMaterial3D) -> bool {
    m.normal_enabled
        && m.normal_texture != TextureId::WHITE
        && m.normal_scale != 0.0
        && m.shading_mode != ShadingMode::Unshaded
}

fn has_maps(m: &StandardMaterial3D) -> bool {
    m.shading_mode != ShadingMode::Unshaded
        && (m.metallic_texture != TextureId::WHITE
            || m.roughness_texture != TextureId::WHITE
            || (m.emission_enabled && m.emission_texture != TextureId::WHITE))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Kind {
    normal: bool,
    maps: bool,
}

/// Keep drawing with the ordinary pipeline while WebGPU decides.
struct Optional<T> {
    pending: Option<Pending<T>>,
    ready: Option<T>,
}

fn stage<T>(renderer: &Renderer, make: impl FnOnce(&wgpu::Device) -> T) -> Pending<T> {
    let (made, answer) = renderer.catching_later(make);
    #[cfg(test)]
    let answer = renderer.shadow_answer(answer);
    Pending {
        made,
        answer: Mutex::new(answer),
    }
}

impl<T> Optional<T> {
    fn new(renderer: &Renderer, make: impl FnOnce(&wgpu::Device) -> T) -> Self {
        Self {
            pending: Some(stage(renderer, make)),
            ready: None,
        }
    }

    fn poll(&mut self, warned: &mut bool) -> Option<&T> {
        if self.pending.is_some() {
            match Pending::poll(&mut self.pending) {
                Ok(value) => self.ready = value,
                Err(e) => warn_once(warned, e),
            }
        }
        self.ready.as_ref()
    }
}

#[derive(Default)]
pub(super) struct Support {
    levels: Option<Optional<Levels>>,
    numbers: Option<Optional<Levels>>,
    layout: Option<wgpu::BindGroupLayout>,
    meshes: Vec<MeshPipeline>,
    warned: bool,
    delayed: bool,
}

impl Support {
    pub(super) fn get(
        &self,
        look: Look,
        shadows: bool,
        kind: Kind,
    ) -> Option<&wgpu::RenderPipeline> {
        let (_, _, slot, _) = self
            .meshes
            .iter()
            .find(|(l, s, _, k)| *l == look && *s == shadows && *k == kind)?;
        slot.ready.as_ref()
    }
}

/// One copy per texture of this scene tree, shared by all its materials.
#[derive(Default)]
pub(crate) struct Maps {
    normal: HashMap<TextureId, Map>,
    numbers: HashMap<TextureId, Map>,
    groups: HashMap<Material3DId, Bound>,
    flat: Option<wgpu::Texture>,
}

// Normal directions and plain numbers need different averages, even when
// the two come from the same file.
struct Bound {
    textures: [wgpu::Texture; 4],
    filter: TextureFilter3D,
    group: wgpu::BindGroup,
    kind: Kind,
    normal_first: bool,
}

#[derive(Default)]
struct Map {
    generation: u64,
    mipmaps: bool,
    wanted: bool,
    /// None when out of view, otherwise whether any visible material wants mipmaps.
    visible: Option<bool>,
    dirty: bool,
    current: Option<Picture>,
    creating: Option<Pending<Picture>>,
    drawing: Option<Pending<Picture>>,
    redraws: Vec<Pending<()>>,
}

impl Map {
    /// Finish one generation even if an upload arrives in every frame.
    /// Keep the old picture until both the allocation and the first draw succeed.
    fn advance(&mut self, renderer: &Renderer) -> Result<(), wgpu::Error> {
        if let Some(picture) = Pending::poll(&mut self.creating)? {
            self.drawing = Some(stage(renderer, |_| {
                picture.draw(renderer);
                picture
            }));
            self.dirty = false;
        }
        if let Some(picture) = Pending::poll(&mut self.drawing)? {
            self.current = Some(picture);
        }
        Ok(())
    }

    fn refresh(
        &mut self,
        renderer: &Renderer,
        source: &crate::GpuTexture,
        mipmaps: bool,
        levels: &Levels,
        samplers: &Samplers3D,
    ) -> Result<(), wgpu::Error> {
        self.advance(renderer)?;
        if self.creating.is_none()
            && self.drawing.is_none()
            && (self.generation != source.generation || (mipmaps && !self.mipmaps))
        {
            self.generation = source.generation;
            self.mipmaps = mipmaps;
            self.creating = Some(stage(renderer, |_| {
                Picture::new(renderer, &source.texture, mipmaps, levels, samplers)
            }));
            self.advance(renderer)?;
        }

        // Once the first copy works, a scene texture can change every frame.
        // Check every answer, without holding up the next draw.
        if self.dirty
            && self.creating.is_none()
            && self.drawing.is_none()
            && let Some(picture) = &self.current
        {
            self.redraws
                .push(stage(renderer, |_| picture.draw(renderer)));
            self.dirty = false;
        }
        let mut failure = None;
        self.redraws.retain_mut(|draw| match draw.answer() {
            None => true,
            Some(None) => false,
            Some(Some(e)) => {
                failure = Some(e);
                false
            }
        });
        failure.map_or(Ok(()), Err)
    }
}

fn warn_once(warned: &mut bool, error: wgpu::Error) {
    if !*warned {
        *warned = true;
        log::warn!("drawing without a 3D material map: {error}");
    }
}

impl Maps {
    /// A material can still need a picture while all its meshes are out of view.
    pub(super) fn forget(
        &mut self,
        world: &RenderWorld3D,
        textures: &HashMap<TextureId, crate::GpuTexture>,
    ) {
        if self.normal.is_empty() && self.numbers.is_empty() && self.groups.is_empty() {
            return;
        }
        self.groups.retain(|id, _| {
            world
                .materials
                .get(id)
                .is_some_and(|(_, m)| has_maps(m) || wanted(m))
        });
        for (_, m) in world.materials.values() {
            if wanted(m)
                && let Some(map) = self.normal.get_mut(&m.normal_texture)
            {
                map.wanted = true;
            }
            if has_maps(m) {
                for id in [m.metallic_texture, m.roughness_texture] {
                    if let Some(map) = self.numbers.get_mut(&id) {
                        map.wanted = true;
                    }
                }
            }
        }
        for maps in [&mut self.normal, &mut self.numbers] {
            maps.retain(|id, map| {
                map.visible = None;
                std::mem::take(&mut map.wanted) && textures.contains_key(id)
            });
        }
    }

    /// Record the filters once, when the visible batches change.
    pub(super) fn see(
        &mut self,
        m: &StandardMaterial3D,
        textures: &HashMap<TextureId, crate::GpuTexture>,
    ) -> bool {
        let mark = |maps: &mut HashMap<_, Map>, id| {
            if id != TextureId::WHITE && textures.contains_key(&id) {
                let map = maps.entry(id).or_default();
                *map.visible.get_or_insert(false) |= mips::has_mipmaps(m.texture_filter);
            }
        };
        let normal = wanted(m);
        if normal {
            mark(&mut self.normal, m.normal_texture);
        }
        let extra = has_maps(m);
        if extra {
            mark(&mut self.numbers, m.metallic_texture);
            mark(&mut self.numbers, m.roughness_texture);
        }
        normal || extra
    }

    /// A scene was drawn into this texture again, at the same size.
    pub(crate) fn changed(&mut self, id: TextureId) {
        for maps in [&mut self.normal, &mut self.numbers] {
            if let Some(map) = maps.get_mut(&id) {
                map.dirty = true;
            }
        }
    }

    pub(super) fn get<'a>(
        &'a self,
        world: &RenderWorld3D,
        batch: &Batch3D,
        ready: impl Fn(Kind) -> Option<&'a wgpu::RenderPipeline>,
    ) -> Option<(&'a wgpu::RenderPipeline, &'a wgpu::BindGroup)> {
        let only_normal = || {
            if self.normal.is_empty() {
                return None;
            }
            let (_, m) = world.materials.get(&batch.material)?;
            if !wanted(m) {
                return None;
            }
            let picture = self.normal.get(&m.normal_texture)?.current.as_ref()?;
            let group = &picture.groups.as_ref()?[Samplers3D::index(m.texture_filter)];
            Some((
                ready(Kind {
                    normal: true,
                    maps: false,
                })?,
                group,
            ))
        };
        let Some(bound) = self.groups.get(&batch.material) else {
            return only_normal();
        };
        let mapped = |normal| ready(Kind { normal, maps: true }).map(|p| (p, &bound.group));
        if let Some(pair) = mapped(bound.kind.normal) {
            return Some(pair);
        }
        if !bound.kind.normal {
            return mapped(true);
        }
        // If both simpler pipelines exist, keep what was visible first.
        if bound.normal_first {
            only_normal().or_else(|| mapped(false))
        } else {
            mapped(false).or_else(only_normal)
        }
    }

    fn bind(
        &mut self,
        renderer: &Renderer,
        layout: &wgpu::BindGroupLayout,
        samplers: &Samplers3D,
        id: Material3DId,
        m: &StandardMaterial3D,
    ) -> Kind {
        let textures = &renderer.canvas.textures;
        let white = &textures[&TextureId::WHITE].texture;
        let normal = self
            .normal
            .get(&m.normal_texture)
            .filter(|_| wanted(m))
            .and_then(|map| map.current.as_ref());
        let kind = Kind {
            normal: normal.is_some(),
            maps: true,
        };
        let number = |id| {
            self.numbers
                .get(&id)
                .and_then(|map| map.current.as_ref())
                .map_or(white, |p| &p.texture)
        };
        let emission = if !m.emission_enabled {
            white
        } else if mips::has_mipmaps(m.texture_filter)
            && let Some(levels) = renderer.canvas.emission_levels.get(&m.emission_texture)
        {
            levels
        } else {
            textures
                .get(&m.emission_texture)
                .map_or(white, |t| &t.texture)
        };
        // The combined pipeline can stand in for the flat one. White is
        // harmless at zero strength, but would tilt a normal still loading.
        let normal = match normal {
            Some(picture) => &picture.texture,
            None if !m.normal_enabled || m.normal_scale == 0.0 => white,
            None => self.flat.get_or_insert_with(|| flat_normal(renderer)),
        };
        let all = [
            normal,
            number(m.metallic_texture),
            number(m.roughness_texture),
            emission,
        ];
        let filter = m.texture_filter;
        if let Some(old) = self.groups.get(&id)
            && old.filter == filter
            && old.textures.each_ref() == all
        {
            return kind;
        }
        let views = all.map(|t| t.create_view(&Default::default()));
        let texture = |binding, i: usize| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(&views[i]),
        };
        let group = renderer
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rge material maps"),
                layout,
                entries: &[
                    texture(0, 0),
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(samplers.get(filter)),
                    },
                    texture(2, 1),
                    texture(3, 2),
                    texture(4, 3),
                ],
            });
        let normal_first = kind.normal && self.groups.get(&id).is_none_or(|old| old.normal_first);
        self.groups.insert(
            id,
            Bound {
                textures: all.map(Clone::clone),
                filter,
                group,
                kind,
                normal_first,
            },
        );
        kind
    }
}

fn flat_normal(renderer: &Renderer) -> wgpu::Texture {
    use wgpu::util::DeviceExt;
    renderer.device.create_texture_with_data(
        &renderer.queue,
        &wgpu::TextureDescriptor {
            label: Some("rge flat normal"),
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        Default::default(),
        &[128, 128, 255, 255],
    )
}

fn map_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entries = [0, 1, 2, 3, 4].map(|binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: if binding == 1 {
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)
        } else {
            wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            }
        },
        count: None,
    });
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("rge material maps"),
        entries: &entries,
    })
}

struct Levels {
    normals: bool,
    linear: wgpu::RenderPipeline,
    srgb: wgpu::RenderPipeline,
    smaller: wgpu::RenderPipeline,
}

impl Levels {
    fn new(device: &wgpu::Device, normals: bool) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rge normal map"),
            source: wgpu::ShaderSource::Wgsl(LEVELS.into()),
        });
        let make = |entry| {
            PipelineParts {
                label: "rge normal map",
                layout: None,
                module: &module,
                entries: ["vs_level", entry],
                buffers: &[],
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                samples: 1,
                target: FORMAT.into(),
            }
            .make(device)
        };
        Self {
            linear: make("fs_linear"),
            srgb: make("fs_srgb"),
            normals,
            smaller: make(if normals { "fs_smaller" } else { "fs_numbers" }),
        }
    }
}

struct Picture {
    texture: wgpu::Texture,
    groups: Option<[wgpu::BindGroup; 4]>,
    // A picture of another scene may have to be drawn again.
    passes: Vec<(wgpu::RenderPipeline, wgpu::BindGroup, wgpu::TextureView)>,
}

impl Picture {
    fn new(
        renderer: &Renderer,
        source: &wgpu::Texture,
        mipmaps: bool,
        levels: &Levels,
        samplers: &Samplers3D,
    ) -> Self {
        let device = &renderer.device;
        let size = source.size();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rge normal map"),
            size,
            mip_level_count: if mipmaps {
                size.width.max(size.height).ilog2() + 1
            } else {
                1
            },
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let level = |t: &wgpu::Texture, base_mip_level| {
            t.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let mut larger = level(source, 0);
        let mut passes = Vec::new();
        for i in 0..texture.mip_level_count() {
            let pipeline = if i > 0 {
                &levels.smaller
            } else if source.format().has_srgb_suffix() {
                &levels.srgb
            } else {
                &levels.linear
            };
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rge normal map level"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&larger),
                }],
            });
            larger = level(&texture, i);
            passes.push((pipeline.clone(), group, larger.clone()));
        }
        let view = texture.create_view(&Default::default());
        use TextureFilter3D::*;
        let groups = levels.normals.then(|| {
            [Nearest, Linear, NearestWithMipmaps, LinearWithMipmaps].map(|filter| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("rge normal map"),
                    layout: &renderer.texture_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(samplers.get(filter)),
                        },
                    ],
                })
            })
        });
        Self {
            texture,
            groups,
            passes,
        }
    }

    fn draw(&self, renderer: &Renderer) {
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        for (pipeline, group, view) in &self.passes {
            let mut pass = Renderer::begin_pass(&mut encoder, view, wgpu::Color::TRANSPARENT);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        renderer.queue.submit([encoder.finish()]);
    }
}

impl Pipelines3D {
    pub(super) fn prepare_maps(
        &mut self,
        renderer: &Renderer,
        canvas: &mut Canvas3D,
        scene: &RenderScene3D,
        way: Way3D,
    ) {
        if scene.unshaded {
            return;
        }
        let active = self.receiver(canvas).is_some();
        let support = &mut self.normals;
        let maps = &mut canvas.normals;
        for (normals, levels, pictures) in [
            (true, &mut support.levels, &mut maps.normal),
            (false, &mut support.numbers, &mut maps.numbers),
        ] {
            if pictures.is_empty() {
                continue;
            }
            let levels =
                levels.get_or_insert_with(|| Optional::new(renderer, |d| Levels::new(d, normals)));
            let Some(levels) = levels.poll(&mut support.warned) else {
                support.delayed |= levels.pending.is_some();
                continue;
            };
            for (id, map) in pictures {
                let Some(mipmaps) = map.visible else {
                    continue;
                };
                let source = &renderer.canvas.textures[id];
                if let Err(e) = map.refresh(renderer, source, mipmaps, levels, &self.samplers) {
                    map.current = None;
                    warn_once(&mut support.warned, e);
                }
            }
        }
        for batch in in_order(&canvas.batches) {
            let Some((_, m)) = scene.world.materials.get(&batch.material) else {
                continue;
            };
            // A combined group can keep drawing the normal alone when emission stops.
            let (kind, layout) = if has_maps(m) || maps.groups.contains_key(&batch.material) {
                let layout = support
                    .layout
                    .get_or_insert_with(|| map_layout(&renderer.device));
                let kind = maps.bind(renderer, layout, &self.samplers, batch.material, m);
                (kind, &*layout)
            } else if wanted(m) && maps.normal.contains_key(&m.normal_texture) {
                (
                    Kind {
                        normal: true,
                        maps: false,
                    },
                    &renderer.texture_layout,
                )
            } else {
                continue;
            };

            // With late answers, prepare the other sample count of the
            // same target format too, as for shadow receivers.
            let look = Look::of(&scene.world, batch, way);
            let waiting = !kind.normal && wanted(m) && maps.normal.contains_key(&m.normal_texture);
            // Start the next pipeline while the picture is being copied.
            let next = waiting.then_some(Kind {
                normal: true,
                ..kind
            });
            let mut prepare = |shadow_layout, delayed: &mut bool| {
                let mut prepare_way = |way| {
                    let look = Look { way, ..look };
                    let mut pending = false;
                    for kind in std::iter::once(kind).chain(next) {
                        let slot = ensure_mesh(
                            &mut support.meshes,
                            renderer,
                            &self.material_layout,
                            shadow_layout,
                            look,
                            kind,
                            layout,
                        );
                        slot.poll(&mut support.warned);
                        pending |= slot.pending.is_some();
                    }
                    pending
                };
                *delayed |= prepare_way(way);
                if *delayed {
                    for other in renderer.ways_3d.possible(rge_core::Msaa::X4) {
                        if other != way && other.is_float() == way.is_float() {
                            prepare_way(other);
                        }
                    }
                }
            };
            if !active {
                prepare(None, &mut support.delayed);
            }
            if (active || (support.delayed && !scene.shadow_views.is_empty()))
                && let Some(layout) = self.shadows.layout()
            {
                prepare(Some(layout), &mut support.delayed);
            }
        }
    }
}

type MeshPipeline = (Look, bool, Optional<wgpu::RenderPipeline>, Kind);

fn ensure_mesh<'a>(
    meshes: &'a mut Vec<MeshPipeline>,
    renderer: &Renderer,
    material: &wgpu::BindGroupLayout,
    shadow: Option<&wgpu::BindGroupLayout>,
    look: Look,
    kind: Kind,
    maps: &wgpu::BindGroupLayout,
) -> &'a mut Optional<wgpu::RenderPipeline> {
    let found = meshes
        .iter()
        .position(|(l, s, _, k)| *l == look && *s == shadow.is_some() && *k == kind);
    let index = found.unwrap_or_else(|| {
        let slot = Optional::new(renderer, |device| {
            let mut groups = vec![Some(&renderer.globals_layout), Some(material)];
            if let Some(layout) = shadow {
                groups.push(Some(layout));
            }
            let source = shader(shadow.is_some(), kind.normal, kind.maps, look.scissor);
            groups.push(Some(maps));
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("rge mesh with material maps"),
                bind_group_layouts: &groups,
                immediate_size: 0,
            });
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("rge mesh with material maps"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            Pipelines3D::make(
                device,
                look,
                renderer.target_format,
                look.way.samples(),
                &layout,
                &module,
            )
        });
        meshes.push((look, shadow.is_some(), slot, kind));
        meshes.len() - 1
    });
    &mut meshes[index].2
}

#[cfg(test)]
mod tests {
    use super::super::{
        Support3D,
        tests::{picture, renderer, warnings},
    };
    use super::*;
    use rge_core::prelude::*;

    fn wall() -> (SceneTree, TextureId, Material3DId) {
        let mut tree = SceneTree::new();
        tree.set_window_size(vec2(20.0, 10.0), 1.0);
        tree.directional_shadow_size = 256;
        let id = tree
            .textures
            .create_rgba(8, 8, [204, 128, 0, 255].repeat(64), false);
        let material = tree.materials_3d.add(StandardMaterial3D {
            normal_enabled: true,
            normal_texture: id,
            metallic_specular: 0.0,
            ..Default::default()
        });
        let mesh = tree.meshes.add(BoxMesh {
            material,
            ..Default::default()
        });
        for node in [
            Node::camera_3d("Camera", Camera3D::default()).with_position_3d(Vec3::Z * 2.0),
            Node::mesh_instance_3d("Box", mesh),
            Node::directional_light_3d("Sun", Default::default()),
        ] {
            tree.add_child(tree.root(), node);
        }
        (tree, id, material)
    }

    fn center(renderer: &mut Renderer, tree: &mut SceneTree) -> u8 {
        picture(renderer, tree)[(5 * 20 + 10) * 4]
    }

    // Red 204 tilts the normal by (0.6, 0, 0.8). Linear 0.8 gives byte 231.
    fn warm(renderer: &mut Renderer, tree: &mut SceneTree) {
        renderer.test_shadow_delay(true);
        for _ in 0..8 {
            center(renderer, tree);
        }
        assert!(center(renderer, tree).abs_diff(231) <= 1);
    }

    #[test]
    fn late_uploads_make_progress() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let (mut tree, id, _) = wall();
        renderer.test_shadow_delay(true);
        let mut seen = Vec::new();
        for frame in 0..28 {
            // Each upload gets a new generation even when the bytes match.
            let r = if frame < 12 { 204 } else { 230 };
            tree.textures
                .update_rgba(id, 8, 8, [r, 128, 0, 255].repeat(64), false);
            seen.push(center(&mut renderer, &mut tree));
        }
        assert!(seen[10].abs_diff(231) <= 1, "{seen:?}");
        assert!(seen[10..].iter().all(|&c| c < 240), "{seen:?}");
        assert!(seen[27].abs_diff(203) <= 1, "{seen:?}");
    }

    #[test]
    fn late_mipmaps_keep_the_first_level() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let (mut tree, id, material) = wall();
        tree.materials_3d.get_mut(material).unwrap().texture_filter = TextureFilter3D::Linear;
        warm(&mut renderer, &mut tree);
        tree.materials_3d.get_mut(material).unwrap().texture_filter =
            TextureFilter3D::LinearWithMipmaps;
        for _ in 0..7 {
            assert!(center(&mut renderer, &mut tree).abs_diff(231) <= 1);
        }
        let map = &renderer.canvas.scene_3d.as_ref().unwrap().normals.normal[&id];
        assert_eq!(map.current.as_ref().unwrap().passes.len(), 4);
    }

    #[test]
    fn late_maps_survive_culling() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let (mut tree, id, material) = wall();
        warm(&mut renderer, &mut tree);
        let node = tree.get_node("Box").unwrap();
        tree.transform_3d_mut(node).unwrap().position.x = 50.0;
        center(&mut renderer, &mut tree);
        let cached = |r: &Renderer| {
            r.canvas
                .scene_3d
                .as_ref()
                .unwrap()
                .normals
                .normal
                .contains_key(&id)
        };
        assert!(cached(&renderer));
        tree.transform_3d_mut(node).unwrap().position.x = 0.0;
        assert!(center(&mut renderer, &mut tree).abs_diff(231) <= 1);
        tree.transform_3d_mut(node).unwrap().position.x = 50.0;
        tree.materials_3d.get_mut(material).unwrap().normal_enabled = false;
        center(&mut renderer, &mut tree);
        assert!(!cached(&renderer));

        tree.materials_3d.get_mut(material).unwrap().normal_enabled = true;
        tree.transform_3d_mut(node).unwrap().position.x = 0.0;
        warm(&mut renderer, &mut tree);
        renderer.canvas.textures.remove(&id);
        tree.transform_3d_mut(node).unwrap().position.x = 50.0;
        center(&mut renderer, &mut tree);
        assert!(!cached(&renderer));
    }

    #[test]
    fn late_copies_follow_the_scene_each_frame() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let (mut tree, id, _) = wall();
        let mut other = SceneTree::new();
        let view = rge_core::CanvasView {
            size: Vec2::splat(8.0),
            scale: 1.0,
            center: Vec2::splat(4.0),
            zoom: 1.0,
        };
        renderer.test_shadow_delay(true);
        for i in 0..18 {
            let (color, expected) = if i % 2 == 0 {
                (0xcc8000, 231)
            } else {
                (0xe68000, 203)
            };
            other.clear_color = Color::hex(color);
            other.refresh();
            tree.draw_scene(id, &mut other, view);
            let c = center(&mut renderer, &mut tree);
            if i >= 9 {
                assert!(c.abs_diff(expected) <= 1, "frame {i}: {c}");
            }
        }
    }

    #[test]
    fn a_late_redraw_refusal_is_reported_once() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let (mut tree, id, _) = wall();
        warm(&mut renderer, &mut tree);
        warnings();
        for _ in 0..2 {
            let refused = stage(&renderer, |device| {
                let _invalid = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("refused redraw"),
                    source: wgpu::ShaderSource::Wgsl("bad shader".into()),
                });
            });
            let maps = &mut renderer.canvas.scene_3d.as_mut().unwrap().normals.normal;
            maps.get_mut(&id).unwrap().redraws.push(refused);
        }
        for (value, count) in [(231, 0), (231, 0), (255, 1), (255, 0)] {
            assert!(center(&mut renderer, &mut tree).abs_diff(value) <= 1);
            assert_eq!(warnings(), count);
        }
    }

    fn glowing_wall(normal: bool, red: u8) -> SceneTree {
        let (mut tree, _, material) = wall();
        let m = tree.materials_3d.get_mut(material).unwrap();
        m.normal_enabled = normal;
        m.albedo_color = Color::rgb(0., 1., 0.);
        m.emission_enabled = true;
        m.emission = Color::WHITE;
        m.emission_operator = rge_core::EmissionOperator::Multiply;
        m.emission_texture = tree.textures.create_rgba(1, 1, vec![red, 0, 0, 255], false);
        tree
    }

    #[test]
    fn unshaded_emission_needs_no_levels() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let (mut tree, id, material) = wall();
        let m = tree.materials_3d.get_mut(material).unwrap();
        m.albedo_texture = id;
        m.emission_texture = id;
        m.emission_enabled = true;
        m.shading_mode = ShadingMode::Unshaded;
        center(&mut renderer, &mut tree);
        assert_eq!(renderer.canvas.textures[&id].texture.mip_level_count(), 4);
        assert!(renderer.canvas.emission_levels.is_empty());

        tree.materials_3d.get_mut(material).unwrap().shading_mode = ShadingMode::PerPixel;
        center(&mut renderer, &mut tree);
        assert_eq!(renderer.canvas.emission_levels[&id].mip_level_count(), 4);
    }

    // The red channel comes only from emission, the green only from the sun.
    fn red_green(renderer: &mut Renderer, tree: &mut SceneTree) -> [u8; 2] {
        let rgba = picture(renderer, tree);
        let at = (5 * 20 + 10) * 4;
        [rgba[at], rgba[at + 1]]
    }

    #[test]
    fn toggling_emission_keeps_the_normal() {
        for (start, shadows) in [(false, false), (true, false), (false, true), (true, true)] {
            let Some((_guard, mut renderer)) = renderer() else {
                return;
            };
            renderer.test_shadow_delay(true);
            let mut tree = glowing_wall(true, 231);
            let material = tree.active_material_3d(tree.get_node("Box").unwrap(), 0);
            let sun = tree.get_node("Sun").unwrap();
            tree.directional_light_3d_mut(sun).unwrap().shadow_enabled = shadows;
            if shadows && !start {
                // Even with the flat pipeline ready, the normal should stay.
                tree.materials_3d.get_mut(material).unwrap().normal_enabled = false;
                warm(&mut renderer, &mut tree);
                tree.materials_3d
                    .get_mut(material)
                    .unwrap()
                    .emission_enabled = false;
                center(&mut renderer, &mut tree);
            }
            let m = tree.materials_3d.get_mut(material).unwrap();
            m.normal_enabled = true;
            m.emission_enabled = start;
            let mut active = false;
            for _ in 0..9 {
                center(&mut renderer, &mut tree);
                active |= renderer.shadow_passes_3d() > 0;
            }
            assert_eq!(active, shadows);
            for enabled in [!start, start] {
                tree.materials_3d
                    .get_mut(material)
                    .unwrap()
                    .emission_enabled = enabled;
                for frame in 0..4 {
                    let [red, green] = red_green(&mut renderer, &mut tree);
                    assert!(
                        green.abs_diff(231) <= 1,
                        "{enabled}, frame {frame}: {green}"
                    );
                    if !enabled || frame >= 2 {
                        assert!(red.abs_diff(if enabled { 231 } else { 0 }) <= 1);
                    }
                }
            }
        }
    }

    #[test]
    fn toggling_the_normal_keeps_emission() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = glowing_wall(true, 231);
        let material = tree.active_material_3d(tree.get_node("Box").unwrap(), 0);
        warm(&mut renderer, &mut tree);
        // The combined pipeline answered first. The flat one is still missing.
        let Support3D::Ready(gpu) = &mut renderer.support_3d else {
            panic!()
        };
        gpu.normals.meshes.retain(|(_, _, _, kind)| kind.normal);
        // Switch back before the answer, then try again once it has arrived.
        for (enabled, frames) in [(false, 1), (true, 8), (false, 8), (true, 8)] {
            tree.materials_3d.get_mut(material).unwrap().normal_enabled = enabled;
            for frame in 0..frames {
                let [red, green] = red_green(&mut renderer, &mut tree);
                assert!(red.abs_diff(231) <= 1, "{enabled}, frame {frame}: {red}");
                if !enabled || frame == 7 {
                    assert!(green.abs_diff(if enabled { 231 } else { 255 }) <= 1);
                }
                assert!(green >= 230, "a missing picture tilted the normal: {green}");
            }
        }
    }

    #[test]
    fn multiply_waits_for_its_map() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = glowing_wall(false, 64);
        renderer.test_shadow_delay(true);
        for expected in [0, 0, 64] {
            assert!(center(&mut renderer, &mut tree).abs_diff(expected) <= 1);
        }
    }

    #[test]
    fn emission_stays_when_the_normal_picture_arrives_first() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let mut tree = glowing_wall(true, 231);
        renderer.test_shadow_delay(true);
        for frame in 0..10 {
            // Even a pipeline requested ahead of time may answer last.
            if frame == 5 {
                let Support3D::Ready(gpu) = &mut renderer.support_3d else {
                    panic!()
                };
                gpu.normals.meshes.retain(|(_, _, _, kind)| !kind.normal);
            }
            let rgba = picture(&mut renderer, &mut tree);
            let at = (5 * 20 + 10) * 4;
            if frame >= 2 {
                assert!(rgba[at].abs_diff(231) <= 1, "frame {frame}");
            }
            if frame == 2 || frame == 9 {
                let green = if frame == 2 { 255 } else { 231 };
                assert!(rgba[at + 1].abs_diff(green) <= 1, "frame {frame}");
            }
        }
    }

    #[test]
    fn late_pipelines_are_ready_when_shadows_start() {
        start_shadows(wall().0);
        start_shadows(glowing_wall(false, 231));
    }

    fn start_shadows(mut tree: SceneTree) {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        warm(&mut renderer, &mut tree);
        let sun = tree.get_node("Sun").unwrap();
        tree.directional_light_3d_mut(sun).unwrap().shadow_enabled = true;
        let mut active = false;
        for _ in 0..8 {
            let c = center(&mut renderer, &mut tree);
            active |= renderer.shadow_passes_3d() > 0;
            assert!(c.abs_diff(231) <= 1, "shadows {active}: {c}");
        }
        assert!(active);
    }

    #[test]
    fn late_pipelines_are_ready_when_msaa_changes() {
        change_msaa(wall().0);
        change_msaa(glowing_wall(false, 231));
    }

    fn change_msaa(mut tree: SceneTree) {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        for shadows in [false, true] {
            let sun = tree.get_node("Sun").unwrap();
            tree.directional_light_3d_mut(sun).unwrap().shadow_enabled = shadows;
            tree.msaa_3d = Msaa::X4;
            warm(&mut renderer, &mut tree);
            let way = renderer.way_3d().unwrap();
            tree.msaa_3d = Msaa::Disabled;
            let c = center(&mut renderer, &mut tree);
            assert_ne!(renderer.way_3d(), Some(way));
            assert!(c.abs_diff(231) <= 1, "shadows {shadows}: {c}");
        }
    }

    #[test]
    fn a_late_refusal_keeps_the_flat_material() {
        let Some((_guard, mut renderer)) = renderer() else {
            return;
        };
        let (mut tree, _, material) = wall();
        tree.materials_3d.get_mut(material).unwrap().normal_enabled = false;
        let flat = picture(&mut renderer, &mut tree);
        tree.materials_3d.get_mut(material).unwrap().normal_enabled = true;
        assert_ne!(picture(&mut renderer, &mut tree), flat);

        // Withhold the answer for a frame, then give a real validation error.
        let (_, error) = renderer.catching_later(|device| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("refused"),
                source: wgpu::ShaderSource::Wgsl("bad shader".into()),
            })
        });
        let Support3D::Ready(gpu) = &mut renderer.support_3d else {
            panic!()
        };
        let pipeline = &mut gpu.normals.meshes[0].2;
        let mut wait = true;
        let answer = async move {
            std::future::poll_fn(|_| {
                if std::mem::take(&mut wait) {
                    std::task::Poll::Pending
                } else {
                    std::task::Poll::Ready(())
                }
            })
            .await;
            error.await
        };
        pipeline.pending = Some(Pending {
            made: pipeline.ready.take().unwrap(),
            answer: Mutex::new(Box::pin(answer)),
        });
        warnings();
        for expected in [0, 1, 0] {
            assert_eq!(picture(&mut renderer, &mut tree), flat);
            assert_eq!(warnings(), expected);
        }
        assert_eq!(
            renderer
                .canvas
                .scene_3d
                .as_ref()
                .unwrap()
                .normals
                .normal
                .len(),
            1
        );
        tree.materials_3d.get_mut(material).unwrap().normal_enabled = false;
        assert_eq!(picture(&mut renderer, &mut tree), flat);
        assert!(
            renderer
                .canvas
                .scene_3d
                .as_ref()
                .unwrap()
                .normals
                .normal
                .is_empty()
        );
    }
}

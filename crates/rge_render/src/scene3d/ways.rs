//! The ways from a 3D scene to its picture, and what each of them draws into.
//! What the GPU cannot do, or refuses, leaves the next one.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};

use bytemuck::Zeroable;
use rge_core::{Msaa, TextureId};

use super::{Frame3D, Pipelines3D, at_once, resources::DEPTH_FORMAT};
use crate::{ready, uniform_block};

/// How a 3D scene becomes a picture. All show the same, but for edges, and for
/// glass where light is brighter than white: that of the glass itself or that
/// behind it. With a curved tonemapping all glass differs a bit.
/// [`crate::Renderer`] takes the first one that works, in this order: each needs
/// less memory than the one before, and smooth edges are given up last.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Way3D {
    /// Into a target that keeps light brighter than white, which becomes colors
    /// afterwards. Each pixel has four samples.
    Float4,
    /// Straight into the picture, in the colors of the screen, with four samples.
    Simple4,
    /// As `Float4`, with one sample.
    Float1,
    /// As `Simple4`, with one sample.
    Simple1,
}

impl Way3D {
    pub(super) const ALL: [Self; 4] = [Self::Float4, Self::Simple4, Self::Float1, Self::Simple1];

    pub(crate) fn is_float(self) -> bool {
        matches!(self, Self::Float4 | Self::Float1)
    }

    pub(super) fn samples(self) -> u32 {
        match self {
            Self::Float4 | Self::Simple4 => 4,
            Self::Float1 | Self::Simple1 => 1,
        }
    }

    /// Of what meshes are drawn into, for a picture of the format `target`.
    pub(super) fn format(self, target: wgpu::TextureFormat) -> wgpu::TextureFormat {
        match self.is_float() {
            true => LIGHT_FORMAT,
            false => target,
        }
    }

    /// Whether textures for a picture of `size` pixels are as large as `backend`
    /// allows. GL does not tell when they are not: Chrome refuses those that need
    /// more memory than its driver gives at once, which is 1 GiB or more.
    fn fits(
        self,
        backend: wgpu::Backend,
        target: wgpu::TextureFormat,
        (width, height): (u32, u32),
    ) -> bool {
        // No format of depth is larger than those of colors.
        let bytes = self.format(target).block_copy_size(None).unwrap_or(4) * self.samples();
        let pixels = u64::from(width) * u64::from(height);
        backend != wgpu::Backend::Gl || pixels * u64::from(bytes) <= 1 << 30
    }

    /// For the log.
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::Float4 => "float target, 4 samples",
            Self::Simple4 => "simple (no float target), 4 samples",
            Self::Float1 => "float target, 1 sample",
            Self::Simple1 => "simple (no float target), 1 sample",
        }
    }
}

/// Of light.
pub(super) const LIGHT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// What the graphics adapter says that it can do.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Abilities {
    /// Float targets, also with 4 samples, and 4 samples for the format of
    /// pictures.
    pub float: bool,
    pub float_4: bool,
    pub target_4: bool,
}

impl Abilities {
    /// `target` is the format of pictures.
    pub fn of(adapter: &wgpu::Adapter, target: wgpu::TextureFormat) -> Self {
        use wgpu::{TextureFormatFeatureFlags as Flags, TextureUsages as Usages};
        let has = |format, flags| {
            let features = adapter.get_texture_format_features(format);
            features.flags.contains(flags)
        };
        let light = adapter.get_texture_format_features(LIGHT_FORMAT);
        let usages = Usages::RENDER_ATTACHMENT | Usages::TEXTURE_BINDING;
        let float = light.allowed_usages.contains(usages) && light.flags.contains(Flags::BLENDABLE);
        let resolved = Flags::MULTISAMPLE_X4 | Flags::MULTISAMPLE_RESOLVE;
        let depth_4 = has(DEPTH_FORMAT, Flags::MULTISAMPLE_X4);
        // There the canvas is only seen as sRGB, and what is made of four samples
        // can come out too dark (Chrome with SwiftShader). It is the way for when
        // there is no memory: all these browsers have float targets.
        let is_web_gpu = adapter.get_info().backend == wgpu::Backend::BrowserWebGpu;
        Self {
            float,
            float_4: float && depth_4 && light.flags.contains(resolved),
            target_4: depth_4 && has(target, resolved) && !is_web_gpu,
        }
    }
}

/// Those that can be tried, the best one first.
pub(super) fn ways(can: Abilities, msaa: Msaa) -> impl Iterator<Item = Way3D> {
    Way3D::ALL.into_iter().filter(move |way| match way {
        Way3D::Float4 => can.float_4 && msaa != Msaa::Disabled,
        Way3D::Simple4 => can.target_4 && msaa != Msaa::Disabled,
        Way3D::Float1 => can.float,
        Way3D::Simple1 => true,
    })
}

/// For what is only needed within its pass: phones then keep it in the memory
/// of their tiles, and it takes no other.
fn transient(backend: wgpu::Backend) -> wgpu::TextureUsages {
    // A browser that does not know this refuses the texture, and does not say so
    // in time. The iOS simulator claims to be a GPU that has such memory, but
    // Apple wants depth and samples elsewhere there.
    if backend == wgpu::Backend::BrowserWebGpu || cfg!(target_abi = "sim") {
        return wgpu::TextureUsages::empty();
    }
    wgpu::TextureUsages::TRANSIENT_ATTACHMENT
}

/// What one way draws into. All are as large as the picture, also where it has
/// bars, so that a pixel has the same place everywhere.
pub(super) struct Made {
    pub way: Way3D,
    /// All samples of the colors, if there is more than one.
    pub many: Option<wgpu::TextureView>,
    pub depth: wgpu::TextureView,
    /// What is seen as light, and its group for the tonemapping, if that comes
    /// afterwards.
    pub light: Option<(wgpu::TextureView, wgpu::BindGroup)>,
}

impl Made {
    /// `target` is the format of the picture.
    fn new(
        device: &wgpu::Device,
        light_layout: &wgpu::BindGroupLayout,
        backend: wgpu::Backend,
        target: wgpu::TextureFormat,
        way: Way3D,
        (width, height): (u32, u32),
    ) -> Self {
        let make = |label, format, sample_count, usage| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                texture_binding_view_dimension: None,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        };
        let samples = way.samples();
        let format = way.format(target);
        let light = way.is_float().then(|| {
            let usage = wgpu::TextureUsages::TEXTURE_BINDING;
            let view = make("rge 3D light", LIGHT_FORMAT, 1, usage);
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("rge 3D light"),
                layout: light_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                }],
            });
            (view, group)
        });
        Self {
            way,
            many: (samples > 1)
                .then(|| make("rge 3D samples", format, samples, transient(backend))),
            depth: make("rge depth", DEPTH_FORMAT, samples, transient(backend)),
            light,
        }
    }

    /// Begins to draw 3D for `picture`, on `background`.
    pub fn begin_pass<'a>(
        &self,
        encoder: &'a mut wgpu::CommandEncoder,
        picture: &wgpu::TextureView,
        background: wgpu::Color,
    ) -> wgpu::RenderPass<'a> {
        let seen = self.light.as_ref().map_or(picture, |(view, _)| view);
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rge 3D pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: self.many.as_ref().unwrap_or(seen),
                depth_slice: None,
                resolve_target: self.many.as_ref().map(|_| seen),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(background),
                    store: match self.many {
                        Some(_) => wgpu::StoreOp::Discard,
                        None => wgpu::StoreOp::Store,
                    },
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }
}

/// Whether a way draws what it should. GL does not tell when it cannot: the
/// picture would stay empty without a word.
enum Proof {
    /// A few pixels were drawn and are copied into this buffer. The answer says
    /// whether they can be read.
    Waiting(wgpu::Buffer, Arc<OnceLock<bool>>),
    Good,
}

/// What targets are made for: the size of a picture, and whether it is smooth.
pub(crate) type Shape = ((u32, u32), Msaa);

/// An error, if there was one, that is known later.
pub(crate) trait LaterError:
    Future<Output = Option<wgpu::Error>> + wgpu::WasmNotSend
{
}

impl<F: Future<Output = Option<wgpu::Error>> + wgpu::WasmNotSend> LaterError for F {}

/// The targets for all pictures of one shape.
struct Targets3D {
    shape: Shape,
    /// `None`: 3D cannot be drawn at this size, which was reported, or nothing
    /// was drawn for long.
    made: Option<Made>,
    /// What a browser with WebGPU has against those that were made. It says so a
    /// few frames later.
    refusal: Option<Mutex<Pin<Box<dyn LaterError>>>>,
    /// Those that there is no room for at this size.
    failed: Vec<Way3D>,
    /// For how many calls of `Renderer::render`.
    unused: u32,
}

/// Targets are kept for so many frames in which nothing is drawn into them: a
/// picture may be drawn in every second frame, or in turns with others.
pub(super) const KEPT_FRAMES: u32 = 60;

/// The width and height of the picture of a proof, and the bytes of a row of it
/// in the buffer, which wgpu wants to be 256 or more.
const PROOF_SIZE: u32 = 4;
const PROOF_ROW: u32 = 256;

/// What the renderer knows about the ways, and their targets.
pub(crate) struct Ways3D {
    abilities: Abilities,
    /// Out for good.
    refused: Vec<Way3D>,
    /// How often frames were lost, because their targets were refused later.
    pub lost: u32,
    /// Whether ways have to prove themselves, and those that began to.
    is_proof_needed: bool,
    proofs: Vec<(Way3D, Proof)>,
    /// Only what somebody wants: the window (`None`) or a picture, the last time
    /// it was drawn.
    targets: Vec<Targets3D>,
    wanted: HashMap<Option<TextureId>, Shape>,
    /// How the window was drawn last, and what the log says about that.
    pub last: Option<Way3D>,
    logged: Option<Way3D>,
    /// For tests: those before this one are left out, and these fail.
    first: Way3D,
    failing: Vec<Way3D>,
    /// These have no room for their targets at this size.
    #[cfg(test)]
    pub no_room: Option<((u32, u32), Vec<Way3D>)>,
    /// The same for all sizes, but it is told two frames later.
    #[cfg(test)]
    pub refused_later: Vec<Way3D>,
    /// The answers to proofs take time, and those of these ways are wrong.
    #[cfg(test)]
    pub is_answer_late: bool,
    #[cfg(test)]
    pub wrong: Vec<Way3D>,
}

impl Ways3D {
    pub fn new(abilities: Abilities, backend: wgpu::Backend) -> Self {
        Self {
            abilities,
            refused: Vec::new(),
            lost: 0,
            is_proof_needed: backend == wgpu::Backend::Gl,
            proofs: Vec::new(),
            targets: Vec::new(),
            wanted: HashMap::new(),
            last: None,
            logged: None,
            first: Way3D::ALL[0],
            failing: Vec::new(),
            #[cfg(test)]
            no_room: None,
            #[cfg(test)]
            refused_later: Vec::new(),
            #[cfg(test)]
            is_answer_late: false,
            #[cfg(test)]
            wrong: Vec::new(),
        }
    }

    /// See `Renderer::test_3d`.
    pub fn for_test(&self, backend: wgpu::Backend, first: Way3D, failing: &[Way3D]) -> Self {
        Self {
            first,
            failing: failing.to_vec(),
            ..Self::new(self.abilities, backend)
        }
    }

    pub(super) fn possible(&self, msaa: Msaa) -> impl Iterator<Item = Way3D> {
        let all = ways(self.abilities, msaa).filter(|way| *way >= self.first);
        all.filter(|way| !self.refused.contains(way))
    }

    /// The number of samples for the pipelines of a way: one that no GPU has if a
    /// test wants it to fail.
    pub fn samples(&self, way: Way3D) -> u32 {
        match self.failing.contains(&way) {
            true => 3,
            false => way.samples(),
        }
    }

    pub(super) fn targets(&self, shape: Shape) -> Option<&Made> {
        let mut all = self.targets.iter();
        all.find(|t| t.shape == shape)?.made.as_ref()
    }

    /// Notes what is drawn next into the window (`None`) or a picture, if that is
    /// 3D. Before there are new targets, those go that nobody wants any more.
    pub fn want(&mut self, picture: Option<TextureId>, shape: Option<Shape>) {
        let old = match shape {
            Some(shape) => self.wanted.insert(picture, shape),
            None => self.wanted.remove(&picture),
        };
        if old.is_some() && old != shape {
            let wanted = &self.wanted;
            self.targets
                .retain(|t| wanted.values().any(|shape| *shape == t.shape));
        }
    }

    /// Drops the targets that nothing was drawn into for long, but not what is
    /// known about their size. If the window is hidden for the moment, its own
    /// are kept.
    pub fn end_frame(&mut self, is_window_hidden: bool) {
        let window = self.wanted.get(&None).filter(|_| is_window_hidden);
        self.targets.retain_mut(|t| {
            if window != Some(&t.shape) {
                t.unused += 1;
            }
            if t.unused > KEPT_FRAMES {
                (t.made, t.refusal, t.unused) = (None, None, 0);
            }
            t.made.is_some() || !t.failed.is_empty()
        });
    }

    /// They are made again when something is drawn.
    pub fn drop_targets(&mut self) {
        self.targets.clear();
    }

    /// Logs how the window is drawn when that is another way, and will stay so.
    pub fn log(&mut self) {
        let mut proofs = self.proofs.iter();
        if proofs.any(|(_, proof)| matches!(proof, Proof::Waiting(..))) {
            return;
        }
        if self.last.is_some() && self.last != self.logged {
            self.logged = self.last;
            let text = self.last.map(Way3D::text).unwrap_or_default();
            log::info!("3D: {text}");
        }
    }

    /// As on GL.
    #[cfg(test)]
    pub fn prove_all(&mut self) {
        self.is_proof_needed = true;
    }

    #[cfg(test)]
    pub fn count_proofs(&self) -> usize {
        self.proofs.len()
    }

    #[cfg(test)]
    pub fn sizes(&self) -> Vec<((u32, u32), Option<Way3D>)> {
        let all = self.targets.iter();
        all.map(|t| (t.shape.0, t.made.as_ref().map(|m| m.way)))
            .collect()
    }
}

impl crate::Renderer {
    /// Takes a way out for good, and says why. Returns whether there is another
    /// one.
    pub(super) fn refuse(&mut self, way: Way3D, msaa: Msaa, why: &str) -> bool {
        self.ways_3d.refused.push(way);
        let others = self.ways_3d.possible(msaa).next().is_some();
        match others {
            true => log::warn!("3D is not drawn with {}: {why}", way.text()),
            false => self.error(format!("nothing is drawn in 3D: {why}")),
        }
        others
    }

    /// Whether a way is known to work, as far as this has to be tried.
    fn is_proven(&mut self, way: Way3D, msaa: Msaa, pipelines: &mut Pipelines3D) -> bool {
        // After the last one there is none to take in its place.
        if way == Way3D::Simple1 || !self.ways_3d.is_proof_needed {
            return true;
        }
        if !self.ways_3d.proofs.iter().any(|(w, _)| *w == way) {
            match self.begin_proof(way, pipelines) {
                Ok(proof) => self.ways_3d.proofs.push((way, proof)),
                Err(e) => {
                    self.refuse(way, msaa, &e.to_string());
                    return false;
                }
            }
        }
        self.read_proofs(msaa);
        let mut proofs = self.ways_3d.proofs.iter();
        proofs.any(|(w, proof)| *w == way && matches!(proof, Proof::Good))
    }

    /// Looks at all answers that there are by now, and takes out the ways that do
    /// not draw what they should.
    fn read_proofs(&mut self, msaa: Msaa) {
        let mut proofs = self.ways_3d.proofs.iter();
        if !proofs.any(|(_, proof)| matches!(proof, Proof::Waiting(..))) {
            return;
        }
        #[cfg(test)]
        if self.ways_3d.is_answer_late {
            return;
        }
        // Browsers answer after a few frames, and nothing can wait there.
        let how = match cfg!(target_family = "wasm") {
            true => wgpu::PollType::Poll,
            false => wgpu::PollType::wait_indefinitely(),
        };
        if let Err(e) = self.device.poll(how) {
            log::warn!("waiting for the GPU failed: {e}");
        }
        // Half the light in all pixels, which are at the start of their rows.
        let is_good = |data: &[u8]| {
            let rows = data.chunks(PROOF_ROW as usize);
            let mut pixels = rows.flat_map(|row| row[..4 * PROOF_SIZE as usize].chunks(4));
            pixels.all(|p| p[..3].iter().all(|c| c.abs_diff(188) <= 2))
        };
        for (way, mut proof) in std::mem::take(&mut self.ways_3d.proofs) {
            if let Proof::Waiting(buffer, answer) = &proof
                && let Some(can_be_read) = answer.get()
            {
                let data = can_be_read.then(|| buffer.slice(..).get_mapped_range().ok());
                if !data.flatten().is_some_and(|data| is_good(&data)) {
                    self.refuse(way, msaa, "what it draws is not what it should be");
                    continue;
                }
                proof = Proof::Good;
            }
            self.ways_3d.proofs.push((way, proof));
        }
    }

    /// Draws a few pixels of a grey background just like a scene.
    fn begin_proof(&self, way: Way3D, pipelines: &mut Pipelines3D) -> Result<Proof, wgpu::Error> {
        self.ensure_way(pipelines, way)?;
        let format = self.target_format;
        let size = wgpu::Extent3d {
            width: PROOF_SIZE,
            height: PROOF_SIZE,
            depth_or_array_layers: 1,
        };
        let block = size_of::<Frame3D>() as u64;
        let mut frame = Frame3D::zeroed();
        frame.background = [0.5; 4];
        #[cfg(test)]
        if self.ways_3d.wrong.contains(&way) {
            frame.background[1] = 0.48;
        }
        // Linear, with an exposure of 1.
        frame.tonemap = [0.0, 1.0, at_once(way), 0.0];
        let make = |device: &wgpu::Device| {
            let layout = &pipelines.light_layout;
            let backend = self.adapter_info.backend;
            let made = Made::new(
                device,
                layout,
                backend,
                format,
                way,
                (PROOF_SIZE, PROOF_SIZE),
            );
            let picture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("rge 3D proof"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                texture_binding_view_dimension: None,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("rge 3D proof"),
                size: u64::from(PROOF_ROW * PROOF_SIZE),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let (uniforms, group) =
                uniform_block(device, &self.globals_layout, "rge 3D proof", block);
            self.queue
                .write_buffer(&uniforms, 0, bytemuck::bytes_of(&frame));
            let view = picture.create_view(&Default::default());
            let mut encoder = device.create_command_encoder(&Default::default());
            let mut pass = made.begin_pass(&mut encoder, &view, wgpu::Color::BLACK);
            pass.set_bind_group(0, &group, &[]);
            pass.set_pipeline(pipelines.background(way).expect("made above"));
            pass.draw(0..3, 0..1);
            drop(pass);
            if way.is_float() {
                let mut pass = Self::begin_pass(&mut encoder, &view, wgpu::Color::BLACK);
                pipelines.tonemap(&mut pass, &group, &made);
            }
            encoder.copy_texture_to_buffer(
                picture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(PROOF_ROW),
                        rows_per_image: Some(PROOF_SIZE),
                    },
                },
                size,
            );
            self.queue.submit([encoder.finish()]);
            buffer
        };
        let (buffer, error) = self.catching(make);
        error.map_or(Ok(()), Err)?;
        let answer = Arc::new(OnceLock::new());
        let told = answer.clone();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            // It is told once.
            let _ = told.set(result.is_ok());
        });
        Ok(Proof::Waiting(buffer, answer))
    }

    /// Finds or makes the targets for pictures of a shape, and returns the way that
    /// they are for. `None` if there is no room for any.
    pub(super) fn ensure_targets(
        &mut self,
        shape: Shape,
        pipelines: &mut Pipelines3D,
    ) -> Option<Way3D> {
        let (size, msaa) = shape;
        let all = &mut self.ways_3d.targets;
        let old = all.iter().position(|t| t.shape == shape);
        let mut targets = match old {
            Some(i) => all.swap_remove(i),
            None => Targets3D {
                shape,
                made: None,
                refusal: None,
                failed: Vec::new(),
                unused: 0,
            },
        };
        let mut last_error = None;
        let mut fail = |targets: &mut Targets3D, way: Way3D, e: String| {
            log::warn!(
                "3D of {}x{} pixels is not drawn with {}: {e}",
                size.0,
                size.1,
                way.text()
            );
            targets.failed.push(way);
            last_error = Some(e);
        };
        let refusal = targets.refusal.as_mut().and_then(|later| {
            let later = later.get_mut().unwrap_or_else(|e| e.into_inner());
            ready(later.as_mut())
        });
        if let Some(error) = refusal {
            targets.refusal = None;
            if let (Some(e), Some(made)) = (error, &targets.made) {
                let way = made.way;
                targets.made = None;
                self.ways_3d.lost += 1;
                fail(&mut targets, way, e.to_string());
            }
        }
        let way = loop {
            let open = |ways: &Ways3D| {
                let mut ways: Vec<_> = ways.possible(msaa).collect();
                ways.retain(|way| !targets.failed.contains(way));
                ways
            };
            let mut way = open(&self.ways_3d).first().copied();
            if let Some(best) = way
                && !self.is_proven(best, msaa, pipelines)
            {
                let others = open(&self.ways_3d);
                if !others.contains(&best) {
                    continue;
                }
                // Meanwhile one that looks the same, but for what is brighter than
                // white: a picture that is drawn only once must not stay empty.
                // This one has to prove itself too, but is not waited for: edges
                // would not be smooth.
                way = others.into_iter().find(|way| !way.is_float());
                if let Some(simple) = way
                    && !self.is_proven(simple, msaa, pipelines)
                    && !open(&self.ways_3d).contains(&simple)
                {
                    continue;
                }
            }
            let made = targets.made.as_ref().map(|m| m.way);
            if way == made {
                break way;
            }
            // Before there are others.
            (targets.made, targets.refusal) = (None, None);
            let Some(way) = way else {
                break None;
            };
            let (backend, format) = (self.adapter_info.backend, self.target_format);
            if !way.fits(backend, format, size) {
                let e = "it needs a texture of more than 1 GiB".to_owned();
                fail(&mut targets, way, e);
                continue;
            }
            #[allow(unused_mut)]
            let mut room = size;
            #[cfg(test)]
            if let Some((full, ways)) = &self.ways_3d.no_room
                && (*full, true) == (size, ways.contains(&way))
            {
                room = (0, 0);
            }
            let layout = &pipelines.light_layout;
            let make = |device: &_| Made::new(device, layout, backend, format, way, room);
            let (made, mut later) = self.catching_later(make);
            #[cfg(test)]
            if self.ways_3d.refused_later.contains(&way) {
                later = Box::pin(told_later(later));
            }
            match ready(later.as_mut()) {
                Some(Some(e)) => fail(&mut targets, way, e.to_string()),
                Some(None) => targets.made = Some(made),
                None => {
                    targets.made = Some(made);
                    targets.refusal = Some(Mutex::new(later));
                }
            }
        };
        if let (None, Some(e)) = (way, last_error) {
            let (width, height) = size;
            self.error(format!(
                "no 3D in a picture of {width}x{height} pixels: {e}"
            ));
        }
        targets.unused = 0;
        self.ways_3d.targets.push(targets);
        way
    }
}

/// As a browser with WebGPU tells that there is no memory: after two more frames.
#[cfg(test)]
async fn told_later(real: Pin<Box<dyn LaterError>>) -> Option<wgpu::Error> {
    assert!(real.await.is_none());
    let mut asked = 0;
    std::future::poll_fn(|_| {
        asked += 1;
        match asked > 2 {
            true => std::task::Poll::Ready(()),
            false => std::task::Poll::Pending,
        }
    })
    .await;
    let source = "no memory".into();
    Some(wgpu::Error::OutOfMemory { source })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTHING: Abilities = Abilities {
        float: false,
        float_4: false,
        target_4: false,
    };

    #[test]
    fn the_best_way_comes_first() {
        use Way3D::{Float1, Float4, Simple1, Simple4};
        let all = Abilities {
            float: true,
            float_4: true,
            target_4: true,
        };
        let one = Abilities {
            float: true,
            ..NOTHING
        };
        let four = Abilities {
            target_4: true,
            ..NOTHING
        };
        let float_4 = Abilities {
            float_4: true,
            ..one
        };
        let one_float = Abilities {
            float: true,
            ..four
        };
        for (can, smooth, not_smooth) in [
            (all, &Way3D::ALL[..], &[Float1, Simple1][..]),
            (NOTHING, &[Simple1], &[Simple1]),
            (one, &[Float1, Simple1], &[Float1, Simple1]),
            (four, &[Simple4, Simple1], &[Simple1]),
            (float_4, &[Float4, Float1, Simple1], &[Float1, Simple1]),
            (one_float, &[Simple4, Float1, Simple1], &[Float1, Simple1]),
        ] {
            assert!(ways(can, Msaa::X4).eq(smooth.iter().copied()), "{can:?}");
            let without = ways(can, Msaa::Disabled);
            assert!(without.eq(not_smooth.iter().copied()), "{can:?}");
        }
    }

    /// Chrome was asked: with 4 samples 5792 x 5792 float pixels are allowed, and
    /// 5793 x 5793 are not.
    #[test]
    fn gl_has_a_largest_texture() {
        use Way3D::{Float1, Float4, Simple1, Simple4};
        let target = wgpu::TextureFormat::Rgba8UnormSrgb;
        for (size, expected) in [
            ((1920, 1080), &[Float4, Simple4, Float1, Simple1][..]),
            ((5792, 5792), &[Float4, Simple4, Float1, Simple1]),
            ((5793, 5793), &[Simple4, Float1, Simple1]),
            ((8192, 8192), &[Simple4, Float1, Simple1]),
            ((8193, 8192), &[Float1, Simple1]),
            ((16384, 16384), &[Simple1]),
        ] {
            let fits = |backend| {
                let mut ways = Way3D::ALL.to_vec();
                ways.retain(|way| way.fits(backend, target, size));
                ways
            };
            assert_eq!(fits(wgpu::Backend::Gl), expected, "{size:?}");
            // The others tell.
            assert_eq!(fits(wgpu::Backend::Vulkan), Way3D::ALL, "{size:?}");
        }
    }

    /// So that memory that runs out is less of a reason for the next one.
    #[test]
    fn each_way_needs_less_memory_than_the_one_before() {
        let picture = wgpu::TextureFormat::Bgra8UnormSrgb;
        let size = |format: wgpu::TextureFormat| format.block_copy_size(None).unwrap_or(4);
        // For each pixel, beside the picture.
        let bytes = Way3D::ALL.map(|way| {
            let samples = way.samples();
            let many = if samples > 1 {
                size(way.format(picture))
            } else {
                0
            };
            let light = if way.is_float() {
                size(LIGHT_FORMAT)
            } else {
                0
            };
            samples * (many + size(DEPTH_FORMAT)) + light
        });
        assert_eq!(bytes, [56, 32, 12, 4]);
    }

    #[test]
    fn not_all_know_memory_for_a_single_pass() {
        use wgpu::Backend as B;
        let nothing = wgpu::TextureUsages::empty();
        assert_eq!(transient(B::BrowserWebGpu), nothing);
        // Only compiled for the simulator, never run there.
        let here = match cfg!(target_abi = "sim") {
            true => nothing,
            false => wgpu::TextureUsages::TRANSIENT_ATTACHMENT,
        };
        for backend in [B::Vulkan, B::Metal, B::Dx12, B::Gl] {
            assert_eq!(transient(backend), here, "{backend:?}");
        }
    }
}

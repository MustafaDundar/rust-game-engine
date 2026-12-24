//! The ways from a 3D scene to its picture, and what each of them draws into.
//! What the GPU cannot do, or refuses, leaves the next one.

use rge_core::Msaa;

use super::resources::DEPTH_FORMAT;

/// How a 3D scene becomes a picture. All show the same but for the edges.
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

    pub(super) fn is_float(self) -> bool {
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
const LIGHT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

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
        Self {
            float,
            float_4: float && depth_4 && light.flags.contains(resolved),
            target_4: depth_4 && has(target, resolved),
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
}

impl Made {
    /// `target` is the format of the picture.
    fn new(
        device: &wgpu::Device,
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
        Self {
            way,
            many: (samples > 1)
                .then(|| make("rge 3D samples", format, samples, transient(backend))),
            depth: make("rge depth", DEPTH_FORMAT, samples, transient(backend)),
        }
    }
}

/// The targets for all pictures of one size.
struct Targets3D {
    size: (u32, u32),
    msaa: Msaa,
    /// `None`: 3D cannot be drawn at this size, which was reported.
    made: Option<Made>,
    /// Those that there is no room for at this size.
    failed: Vec<Way3D>,
    /// By the last call of `Renderer::render`; by one that drew the window.
    is_used: bool,
    is_for_window: bool,
}

/// What the renderer knows about the ways, and their targets.
pub(crate) struct Ways3D {
    abilities: Abilities,
    /// Out for good.
    refused: Vec<Way3D>,
    targets: Vec<Targets3D>,
    /// How the window was drawn last, and what the log says about that.
    pub last: Option<Way3D>,
    logged: Option<Way3D>,
    /// For tests: those before this one are left out, and these fail.
    first: Way3D,
    failing: Vec<Way3D>,
    /// These have no room for their targets at this size.
    #[cfg(test)]
    pub no_room: Option<((u32, u32), Vec<Way3D>)>,
}

impl Ways3D {
    pub fn new(abilities: Abilities) -> Self {
        Self {
            abilities,
            refused: Vec::new(),
            targets: Vec::new(),
            last: None,
            logged: None,
            first: Way3D::ALL[0],
            failing: Vec::new(),
            #[cfg(test)]
            no_room: None,
        }
    }

    /// See `Renderer::test_3d`.
    pub fn for_test(abilities: Abilities, first: Way3D, failing: &[Way3D]) -> Self {
        Self {
            first,
            failing: failing.to_vec(),
            ..Self::new(abilities)
        }
    }

    pub fn abilities(&self) -> Abilities {
        self.abilities
    }

    pub(super) fn possible(&self, msaa: Msaa) -> impl Iterator<Item = Way3D> {
        let all = ways(self.abilities, msaa).filter(|way| *way >= self.first);
        // Float ones follow.
        let all = all.filter(|way| !way.is_float());
        all.filter(|way| !self.refused.contains(way))
    }

    /// Takes a way out for good. Returns whether there is another one.
    pub fn refuse(&mut self, way: Way3D, msaa: Msaa) -> bool {
        self.refused.push(way);
        self.possible(msaa).next().is_some()
    }

    /// The number of samples for the pipelines of a way: one that no GPU has if a
    /// test wants it to fail.
    pub fn samples(&self, way: Way3D) -> u32 {
        match self.failing.contains(&way) {
            true => 3,
            false => way.samples(),
        }
    }

    pub(super) fn targets(&self, size: (u32, u32), msaa: Msaa) -> Option<&Made> {
        let mut all = self.targets.iter();
        all.find(|t| (t.size, t.msaa) == (size, msaa))?
            .made
            .as_ref()
    }

    /// Drops the targets that nothing was drawn into since the last call. If the
    /// window is hidden for the moment, its own are kept.
    pub fn end_frame(&mut self, is_window_hidden: bool) {
        self.targets.retain_mut(|t| {
            std::mem::take(&mut t.is_used) || (is_window_hidden && t.is_for_window)
        });
    }

    /// Logs how the window is drawn when that is another way.
    pub fn log(&mut self) {
        if self.last.is_some() && self.last != self.logged {
            self.logged = self.last;
            let text = self.last.map(Way3D::text).unwrap_or_default();
            log::info!("3D: {text}");
        }
    }

    #[cfg(test)]
    pub fn sizes(&self) -> Vec<((u32, u32), Option<Way3D>)> {
        let all = self.targets.iter();
        all.map(|t| (t.size, t.made.as_ref().map(|m| m.way)))
            .collect()
    }
}

impl crate::Renderer {
    /// Finds or makes the targets for pictures of `size` pixels, and returns the
    /// way that they are for. `None` if there is no room for any.
    pub(super) fn ensure_targets(&mut self, size: (u32, u32), msaa: Msaa) -> Option<Way3D> {
        let all = &mut self.ways_3d.targets;
        let old = all.iter().position(|t| (t.size, t.msaa) == (size, msaa));
        let mut targets = match old {
            Some(i) => all.swap_remove(i),
            None => Targets3D {
                size,
                msaa,
                made: None,
                failed: Vec::new(),
                is_used: false,
                is_for_window: false,
            },
        };
        let mut error = None;
        let way = loop {
            let mut ways = self.ways_3d.possible(msaa);
            let way = ways.find(|way| !targets.failed.contains(way));
            drop(ways);
            let made = targets.made.as_ref().map(|m| m.way);
            if way == made {
                break way;
            }
            // Before there are others.
            targets.made = None;
            let Some(way) = way else {
                break None;
            };
            #[allow(unused_mut)]
            let mut room = size;
            #[cfg(test)]
            if let Some((full, ways)) = &self.ways_3d.no_room
                && (*full, true) == (size, ways.contains(&way))
            {
                room = (0, 0);
            }
            let (backend, format) = (self.adapter_info.backend, self.target_format);
            let (made, e) = self.catching(|device| Made::new(device, backend, format, way, room));
            match e {
                None => targets.made = Some(made),
                Some(e) => {
                    log::warn!(
                        "3D of {}x{} pixels is not drawn with {}: {e}",
                        size.0,
                        size.1,
                        way.text()
                    );
                    targets.failed.push(way);
                    error = Some(e);
                }
            }
        };
        if let (None, Some(e)) = (way, error) {
            let (width, height) = size;
            self.error(format!(
                "no 3D in a picture of {width}x{height} pixels: {e}"
            ));
        }
        targets.is_used = true;
        // The window is drawn after all other pictures.
        targets.is_for_window = self.canvas.source == 0;
        self.ways_3d.targets.push(targets);
        way
    }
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

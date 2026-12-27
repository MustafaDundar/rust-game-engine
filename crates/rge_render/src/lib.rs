//! # rge_render
//!
//! A small renderer built on [wgpu]. It turns a [`rge_core::DrawList`] into GPU
//! draw calls: first the meshes of a 3D scene, if there is one, then everything
//! 2D on top, batching consecutive quads that share a texture into a single
//! instanced draw.
//!
//! [`Renderer::new`] draws to a window, [`Renderer::new_headless`] into an
//! image without one (for tests, benchmarks and tools).

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2};
use rge_core::{DrawList, TextureId, TextureUpload};
use wgpu::rwh::{HasDisplayHandle, HasWindowHandle};

mod scene3d;
mod surface;

#[doc(hidden)]
pub use scene3d::Way3D;
use scene3d::{Abilities, Canvas3D, LaterError, Support3D, Target3D, Ways3D, plain_background};
use surface::{NoFrame, SurfaceMaker};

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

/// Per-quad data uploaded to the GPU. Layout must match `sprite.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Instance {
    basis: [f32; 4],
    translation: [f32; 2],
    shape: u32,
    /// Bit 0: lit by 2D lights; bit 1: light only; bit 2: has a normal map;
    /// bit 3: a light shading normal maps (with `extra`).
    flags: u32,
    color: [f32; 4],
    uv: [f32; 4],
    /// Lights: `[x, y, height, kind]`, kind 1 a point at (x, y), kind 2 a
    /// direction (x, y) toward the light.
    extra: [f32; 4],
}

impl Instance {
    // Offsets are spelled out (not `vertex_attr_array!`): `shape` and `flags`
    // are separate u32s.
    const ATTRIBUTES: [wgpu::VertexAttribute; 7] = [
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
            format: wgpu::VertexFormat::Uint32,
            offset: std::mem::offset_of!(Instance, flags) as u64,
            shader_location: 5,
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
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: std::mem::offset_of!(Instance, extra) as u64,
            shader_location: 6,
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
    /// The game area in target pixels: origin and size.
    screen: [f32; 4],
    /// The CanvasModulate color (linear).
    ambient: [f32; 4],
    /// x: seconds since the game started.
    time: [f32; 4],
}

/// Bytes of a material's uniform block (16 uniforms of 16 bytes).
const MATERIAL_BLOCK: u64 = 256;

/// The base shader: sprite.wgsl, whose default `fragment` a material's
/// shader replaces.
const SPRITE_WGSL: &str = include_str!("sprite.wgsl");

/// sprite.wgsl with a material shader's uniforms and `fragment` in place of
/// the default one.
pub fn material_wgsl(shader: &rge_core::Shader) -> String {
    let (head, rest) = SPRITE_WGSL
        .split_once("// @fragment-begin")
        .expect("marker in sprite.wgsl");
    let (_, tail) = rest
        .split_once("// @fragment-end")
        .expect("marker in sprite.wgsl");
    let mut out = String::with_capacity(SPRITE_WGSL.len() + shader.code.len() + 256);
    out.push_str(head);
    // The block is an array of 16-byte slots (`uniform_block`), read the same
    // way on every backend (WebGL's std140 included); `u` holds the typed
    // values for the shader's code.
    out.push_str("struct MaterialBlock {\n    slots: array<vec4<f32>, 16>,\n};\n");
    out.push_str("@group(3) @binding(0) var<uniform> material_block: MaterialBlock;\n");
    out.push_str("struct MaterialParams {\n");
    for p in &shader.uniforms {
        out.push_str(&format!("    {}: {},\n", p.name, p.ty.wgsl()));
    }
    out.push_str("    _end: f32,\n};\n");
    out.push_str("var<private> u: MaterialParams;\n");
    out.push_str("fn load_params() {\n");
    for (i, p) in shader.uniforms.iter().enumerate() {
        let swizzle = match p.ty {
            rge_core::UniformType::F32 => ".x",
            rge_core::UniformType::Vec2 => ".xy",
            rge_core::UniformType::Vec3 => ".xyz",
            rge_core::UniformType::Vec4 => "",
        };
        out.push_str(&format!(
            "    u.{} = material_block.slots[{i}]{swizzle};\n",
            p.name
        ));
    }
    out.push_str("}\n");
    out.push_str(&shader.code);
    out.push('\n');
    out.push_str(tail);
    out
}

/// Checks a WGSL module before giving it to the GPU (an invalid shader
/// would otherwise stop the program).
pub fn validate_wgsl(source: &str) -> Result<(), String> {
    let module = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string(source))?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .map_err(|e| e.emit_to_string(source))?;
    Ok(())
}

/// What wgpu's `future` gives, if that is known already (as it is, except with
/// WebGPU in browsers).
fn ready<T>(future: impl Future<Output = T>) -> Option<T> {
    match std::pin::pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
}

/// The same picture with neither side longer than `most`, leaving out pixels.
fn shrink(from: &TextureUpload, most: u32) -> TextureUpload {
    let long = u64::from(from.width.max(from.height));
    let side = |n: u32| (u64::from(n) * u64::from(most) / long).max(1) as u32;
    let (width, height) = (side(from.width), side(from.height));
    let at = |i: u32, new: u32, old: u32| {
        ((2 * u64::from(i) + 1) * u64::from(old) / (2 * u64::from(new))) as usize
    };
    let mut rgba = Vec::with_capacity(4 * width as usize * height as usize);
    for y in 0..height {
        let row = at(y, height, from.height) * from.width as usize;
        for x in 0..width {
            let pixel = 4 * (row + at(x, width, from.width));
            rgba.extend_from_slice(&from.rgba[pixel..pixel + 4]);
        }
    }
    TextureUpload {
        width,
        height,
        rgba,
        ..*from
    }
}

/// An offscreen image to render into and then draw.
/// The normal buffer stores unit normals as `n * 0.5 + 0.5`, so not sRGB.
const NORMAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Shader shape (beyond [`rge_core::DrawShape`]) that adds a shadowed light
/// to the light map: color where alpha is 0, color times the instance color
/// where alpha is 1 (shadow).
const SHADOW_COMPOSE: u32 = 4;
/// [`SHADOW_COMPOSE`] with soft edges: 5 and 13 samples around the light.
const SHADOW_COMPOSE_PCF5: u32 = 5;
const SHADOW_COMPOSE_PCF13: u32 = 6;

struct Target {
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

/// For 2D lighting: lights are drawn into `light` (at half strength, so
/// energies up to 2 fit); lit items multiply their color by it as they are
/// drawn (Godot's canvas lighting works per item too).
struct LightTargets {
    size: (u32, u32),
    light: Target,
    /// One shadow-casting light at a time: light in color, shadow in alpha.
    scratch: Target,
    /// The world's normals (from normal maps) for lights to shade by.
    normal: Target,
}

/// Render target for [`rge_core::StretchMode::Viewport`].
struct Offscreen {
    size: (u32, u32),
    target: Target,
}

struct GpuTexture {
    /// Whether the smaller levels ignore alpha.
    emission_only: bool,
    texture: wgpu::Texture,
    /// Another number for each texture that was ever made: what is bound to one
    /// can tell when there is another behind the same id.
    generation: u64,
    /// Whether it is drawn with crisp pixels in 2D.
    pixelated: bool,
    /// For 2D: only of the first level, if 3D made more.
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
/// Consecutive instances drawn together: (texture, screen space, scissor
/// rectangle in target pixels, material), first instance, end.
type Batch = (
    (TextureId, bool, Option<[u32; 4]>, rge_core::MaterialId),
    u32,
    u32,
);

/// A frame copied into a CPU-readable buffer for a screenshot.
struct Readback {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    bytes_per_row: u32,
    bgra: bool,
}

/// Room for `size` bytes of uniforms, and the group of `layout` that binds them.
fn uniform_block(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    label: &str,
    size: u64,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    });
    (buffer, group)
}

/// What not all pipelines have in common.
struct PipelineParts<'a> {
    label: &'a str,
    /// `None`: whatever the shader uses.
    layout: Option<&'a wgpu::PipelineLayout>,
    module: &'a wgpu::ShaderModule,
    /// The names of the vertex shader and of the fragment shader.
    entries: [&'a str; 2],
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    primitive: wgpu::PrimitiveState,
    depth_stencil: Option<wgpu::DepthStencilState>,
    /// For each pixel.
    samples: u32,
    target: wgpu::ColorTargetState,
}

impl PipelineParts<'_> {
    fn make(self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let [vertex, fragment] = self.entries;
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(self.label),
            layout: self.layout,
            vertex: wgpu::VertexState {
                module: self.module,
                entry_point: Some(vertex),
                compilation_options: Default::default(),
                buffers: self.buffers,
            },
            primitive: self.primitive,
            depth_stencil: self.depth_stencil,
            multisample: wgpu::MultisampleState {
                count: self.samples,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: self.module,
                entry_point: Some(fragment),
                compilation_options: Default::default(),
                targets: &[Some(self.target)],
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

/// What the renderer keeps for one scene tree: ids of textures, shaders and
/// materials only mean something within it.
struct Canvas {
    /// The scene tree (0 for the one in the window).
    source: u64,
    /// Material shaders by id (`None`: it failed to compile; drawn plainly).
    shader_modules: HashMap<rge_core::ShaderId, Option<wgpu::ShaderModule>>,
    /// Pipelines by (shader, blend mode).
    material_pipelines:
        HashMap<(Option<rge_core::ShaderId>, rge_core::BlendMode), wgpu::RenderPipeline>,
    /// Uniform blocks by material.
    material_groups: HashMap<rge_core::MaterialId, (wgpu::Buffer, wgpu::BindGroup)>,
    /// Lighting targets: the lit world and the light map.
    light_targets: Option<LightTargets>,
    /// Camera projection for world items.
    world_globals: (wgpu::Buffer, wgpu::BindGroup),
    /// Window-pixel projection for `CanvasLayer` items.
    screen_globals: (wgpu::Buffer, wgpu::BindGroup),
    /// Projection for copying the offscreen image to the window (viewport stretch mode).
    blit_globals: (wgpu::Buffer, wgpu::BindGroup),
    /// Viewport stretch mode: the game is drawn here, then scaled to the window.
    offscreen: Option<Offscreen>,
    textures: HashMap<TextureId, GpuTexture>,
    /// A second set of levels only for pictures used as both albedo and emission.
    emission_levels: HashMap<TextureId, wgpu::Texture>,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    instances: Vec<Instance>,
    /// `None` until something 3D is drawn. Then it stays.
    scene_3d: Option<Canvas3D>,
}

impl Canvas {
    fn replace_texture(&mut self, id: TextureId, texture: GpuTexture) {
        if self.textures.insert(id, texture).is_some() {
            self.emission_levels.remove(&id);
        }
    }

    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, source: u64) -> Self {
        let make_globals =
            |label: &str| uniform_block(device, layout, label, size_of::<Globals>() as u64);
        let instance_capacity = 1024;
        Self {
            source,
            shader_modules: HashMap::new(),
            material_pipelines: HashMap::new(),
            material_groups: HashMap::new(),
            light_targets: None,
            world_globals: make_globals("rge world globals"),
            screen_globals: make_globals("rge screen globals"),
            blit_globals: make_globals("rge blit globals"),
            offscreen: None,
            textures: HashMap::new(),
            emission_levels: HashMap::new(),
            instance_buffer: Renderer::create_instance_buffer(device, instance_capacity),
            instance_capacity,
            instances: Vec::new(),
            scene_3d: None,
        }
    }
}

/// A texture another scene is drawn into.
struct View {
    canvas: Canvas,
    texture: wgpu::Texture,
}

/// Makes a surface for the window that it holds.
type MakeSurface = Box<
    dyn Fn(&wgpu::Instance) -> Result<wgpu::Surface<'static>, wgpu::CreateSurfaceError>
        + Send
        + Sync,
>;

/// For a window that can lose its surface.
fn make_surface<W>(window: Arc<W>) -> MakeSurface
where
    W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static,
{
    Box::new(move |instance| instance.create_surface(window.clone()))
}

pub struct Renderer {
    instance: wgpu::Instance,
    /// `None` while the app is suspended (Android destroys the window surface),
    /// and after it was lost, until there is a new one.
    surface: Option<wgpu::Surface<'static>>,
    surface_maker: SurfaceMaker<MakeSurface>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    /// Save the next frame (see [`Renderer::capture_next_frame`]).
    capture: bool,
    /// The last captured frame, until taken.
    captured: Option<rge_core::Image>,
    /// What could not be drawn as asked (see [`Renderer::take_errors`]).
    errors: Vec<String>,
    /// Without a window: the texture frames are drawn into.
    headless: Option<wgpu::Texture>,
    adapter_info: wgpu::AdapterInfo,
    /// Draw calls in the last frame.
    draw_calls: u32,
    shadow_passes: u32,
    fail_shadow_texture: bool,
    delay_shadows: bool,
    /// Instances of 3D meshes in the last frame.
    meshes_drawn: u32,
    /// Format of the views we render into (an sRGB view of the surface if needed).
    target_format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    /// Lighting: adds lights into the light map.
    add_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    /// Writes the normal buffer.
    normal_pipeline: wgpu::RenderPipeline,
    pipeline_layout: wgpu::PipelineLayout,
    base_shader: wgpu::ShaderModule,
    material_layout: wgpu::BindGroupLayout,
    /// Bound for items without a material.
    no_material: wgpu::BindGroup,
    globals_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    linear_sampler: wgpu::Sampler,
    nearest_sampler: wgpu::Sampler,
    support_3d: Support3D,
    ways_3d: Ways3D,
    /// Of the last texture (see [`GpuTexture::generation`]).
    last_generation: u64,
    /// What the list being drawn uses.
    canvas: Canvas,
    /// The same for the scenes drawn into textures.
    views: HashMap<TextureId, View>,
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
        let make_surface = make_surface(window);
        let surface = make_surface(&instance).map_err(RendererError::Surface)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            })
            .await
            .map_err(RendererError::Adapter)?;
        let (device, queue) = Self::open_device(&adapter).await?;

        let mut config = surface
            .get_default_config(&adapter, width.max(1), height.max(1))
            .ok_or(RendererError::UnsupportedSurface)?;
        // Prefer an sRGB surface so blending happens in linear space.
        let caps = surface.get_capabilities(&adapter);
        if let Some(srgb) = caps.formats.iter().copied().find(|f| f.has_srgb_suffix()) {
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
        // Screenshots copy the frame out of the surface texture.
        if caps.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        }
        surface.configure(&device, &config);
        let mut renderer = Self::with_device(
            instance,
            Some(surface),
            &adapter,
            device,
            queue,
            config,
            target_format,
        );
        renderer.surface_maker = SurfaceMaker::new(Some(make_surface));
        Ok(renderer)
    }

    /// Creates a renderer without a window. It draws `width` x `height` pixel
    /// frames into a texture, with the same shaders and passes as on screen;
    /// [`Renderer::render_to_image`] returns them.
    ///
    /// `software` asks for a CPU implementation of the graphics API (such as
    /// Mesa's lavapipe on Linux), which draws the same picture on any machine.
    /// Fails with [`RendererError::Adapter`] when there is no fitting adapter.
    /// Not for browsers, which cannot wait for a frame to be read back.
    ///
    /// Do not open or drop one while another thread uses another renderer, as
    /// tests that run in parallel do: the Vulkan loader of Linux can crash then.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn new_headless(
        width: u32,
        height: u32,
        software: bool,
    ) -> Result<Self, RendererError> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::default(),
                force_fallback_adapter: software,
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await
            .map_err(RendererError::Adapter)?;
        let (device, queue) = Self::open_device(&adapter).await?;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            format,
            color_space: Default::default(),
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: Vec::new(),
        };
        let mut renderer =
            Self::with_device(instance, None, &adapter, device, queue, config, format);
        renderer.headless = Some(renderer.create_headless_target());
        Ok(renderer)
    }

    async fn open_device(
        adapter: &wgpu::Adapter,
    ) -> Result<(wgpu::Device, wgpu::Queue), RendererError> {
        log::info!("GPU adapter: {:?}", adapter.get_info());
        adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("rge device"),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(RendererError::Device)
    }

    /// The texture a renderer without a window draws into.
    fn create_headless_target(&self) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rge headless frame"),
            size: wgpu::Extent3d {
                width: self.config.width,
                height: self.config.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: self.config.format,
            usage: self.config.usage,
            view_formats: &[],
        })
    }

    /// Everything that does not depend on where frames end up: pipelines,
    /// samplers and buffers.
    fn with_device(
        instance: wgpu::Instance,
        surface: Option<wgpu::Surface<'static>>,
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        config: wgpu::SurfaceConfiguration,
        target_format: wgpu::TextureFormat,
    ) -> Self {
        let adapter_info = adapter.get_info();
        let ways_3d = Ways3D::new(Abilities::of(adapter, target_format), adapter_info.backend);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rge sprite shader"),
            source: wgpu::ShaderSource::Wgsl(SPRITE_WGSL.into()),
        });

        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rge globals layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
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

        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rge material layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let (_, no_material) =
            uniform_block(&device, &material_layout, "rge no material", MATERIAL_BLOCK);
        // Globals, the item's texture, the light map, the material's uniforms.
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rge pipeline layout"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&texture_layout),
                Some(&texture_layout),
                Some(&material_layout),
            ],
            immediate_size: 0,
        });
        let sprite_target = |blend| wgpu::ColorTargetState {
            format: target_format,
            blend: Some(blend),
            write_mask: wgpu::ColorWrites::ALL,
        };
        let make_pipeline = |label: &str, fragment: &str, target: wgpu::ColorTargetState| {
            PipelineParts {
                label,
                layout: Some(&pipeline_layout),
                module: &shader,
                entries: ["vs_main", fragment],
                buffers: &[Some(Instance::layout())],
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                samples: 1,
                target,
            }
            .make(&device)
        };
        use wgpu::{BlendComponent as C, BlendFactor as F, BlendOperation as Op};
        let keep_alpha = C {
            src_factor: F::Zero,
            dst_factor: F::One,
            operation: Op::Add,
        };
        let pipeline = make_pipeline(
            "rge sprite pipeline",
            "fs_main",
            sprite_target(wgpu::BlendState::ALPHA_BLENDING),
        );
        let add_pipeline = make_pipeline(
            "rge light add pipeline",
            "fs_main",
            sprite_target(wgpu::BlendState {
                color: C {
                    src_factor: F::SrcAlpha,
                    dst_factor: F::One,
                    operation: Op::Add,
                },
                alpha: keep_alpha,
            }),
        );
        // Writes normal-mapped items' normals into the normal buffer.
        let normal_pipeline = make_pipeline(
            "rge normal pipeline",
            "fs_normal",
            wgpu::ColorTargetState {
                format: NORMAL_FORMAT,
                ..sprite_target(wgpu::BlendState::REPLACE)
            },
        );
        // Marks shadowed pixels in alpha, leaving the light's color alone.
        let shadow_pipeline = make_pipeline(
            "rge shadow mask pipeline",
            "fs_main",
            wgpu::ColorTargetState {
                write_mask: wgpu::ColorWrites::ALPHA,
                ..sprite_target(wgpu::BlendState::REPLACE)
            },
        );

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

        let canvas = Canvas::new(&device, &globals_layout, 0);
        let mut renderer = Self {
            instance,
            surface,
            surface_maker: SurfaceMaker::new(None),
            device,
            queue,
            config,
            capture: false,
            captured: None,
            errors: Vec::new(),
            headless: None,
            adapter_info,
            draw_calls: 0,
            shadow_passes: 0,
            fail_shadow_texture: false,
            delay_shadows: false,
            meshes_drawn: 0,
            target_format,
            pipeline,
            add_pipeline,
            shadow_pipeline,
            normal_pipeline,
            pipeline_layout,
            base_shader: shader,
            material_layout,
            no_material,
            texture_layout,
            linear_sampler,
            nearest_sampler,
            support_3d: Support3D::default(),
            ways_3d,
            last_generation: 0,
            canvas,
            views: HashMap::new(),
            globals_layout,
        };
        renderer.upload_white();
        renderer
    }

    fn upload_white(&mut self) {
        self.upload_texture(&TextureUpload {
            id: TextureId::WHITE,
            width: 1,
            height: 1,
            rgba: vec![255; 4],
            pixelated: false,
            linear: false,
        });
    }

    /// Draws another scene into a texture that this frame's items can show.
    fn render_view(&mut self, v: &rge_core::SceneTexture) {
        let most = self.device.limits().max_texture_dimension_2d;
        let (width, height) = (v.size.0.clamp(1, most), v.size.1.clamp(1, most));
        let old = self.views.remove(&v.texture);
        let mut view = match old {
            Some(old) if old.canvas.source == v.source => old,
            _ => {
                let canvas = Canvas::new(&self.device, &self.globals_layout, v.source);
                let texture = self.create_view_texture(v.texture, width, height);
                let mut view = View { canvas, texture };
                std::mem::swap(&mut self.canvas, &mut view.canvas);
                self.upload_white();
                std::mem::swap(&mut self.canvas, &mut view.canvas);
                view
            }
        };
        if (view.texture.width(), view.texture.height()) != (width, height) {
            view.texture = self.create_view_texture(v.texture, width, height);
        }
        std::mem::swap(&mut self.canvas, &mut view.canvas);
        for u in &v.uploads {
            self.upload_texture(u);
        }
        let capture = std::mem::take(&mut self.capture);
        let texture = view.texture.clone();
        self.draw_frame(&v.list, &texture, Some(v.texture));
        self.capture = capture;
        std::mem::swap(&mut self.canvas, &mut view.canvas);
        if let Some(scene) = &mut self.canvas.scene_3d {
            scene.changed(v.texture);
        }
        self.views.insert(v.texture, view);
    }

    fn create_view_texture(&mut self, id: TextureId, width: u32, height: u32) -> wgpu::Texture {
        let target = self.create_target((width, height), "rge scene texture");
        let texture = target.view.texture().clone();
        let generation = self.next_generation();
        self.canvas.replace_texture(
            id,
            GpuTexture {
                emission_only: false,
                texture: texture.clone(),
                generation,
                pixelated: true,
                bind_group: target.bind_group,
            },
        );
        texture
    }

    /// The graphics adapter in use, such as `llvmpipe (LLVM 20.1.2, 256 bits)
    /// (Vulkan, software)`.
    pub fn adapter_name(&self) -> String {
        let info = &self.adapter_info;
        let kind = match info.device_type {
            wgpu::DeviceType::Cpu => ", software",
            _ => "",
        };
        format!("{} ({:?}{kind})", info.name, info.backend)
    }

    /// What could not be drawn as asked since the last call: shaders that do
    /// not compile and pictures the GPU has no room for.
    pub fn take_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.errors)
    }

    fn error(&mut self, error: String) {
        log::error!("{error}");
        self.errors.push(error);
    }

    /// How many draw calls the last frame took.
    pub fn draw_calls(&self) -> u32 {
        self.draw_calls
    }

    /// How many `MeshInstance3D` the last frame showed, also those in the
    /// pictures of other scenes that were drawn for it.
    pub fn meshes_drawn(&self) -> u32 {
        self.meshes_drawn
    }

    /// For tests: draws 3D from now on as if the ways before `first` were not
    /// there and the GPU refused those in `failing`. Forgets all that was made
    /// and all that failed.
    #[doc(hidden)]
    pub fn test_3d(&mut self, first: Way3D, failing: &[Way3D]) {
        self.fail_shadow_texture = false;
        self.delay_shadows = false;
        self.support_3d = Support3D::default();
        self.ways_3d = self
            .ways_3d
            .for_test(self.adapter_info.backend, first, failing);
        self.canvas.scene_3d = None;
        for view in self.views.values_mut() {
            view.canvas.scene_3d = None;
        }
    }

    /// For tests: how the last frame of the window (or the image) got its 3D
    /// scene, if it has one.
    #[doc(hidden)]
    pub fn way_3d(&self) -> Option<Way3D> {
        self.ways_3d.last
    }

    fn next_generation(&mut self) -> u64 {
        self.last_generation += 1;
        self.last_generation
    }

    /// Waits until the GPU has finished everything it was given.
    pub fn wait_for_gpu(&self) {
        if let Err(e) = self.device.poll(wgpu::PollType::wait_indefinitely()) {
            log::warn!("waiting for the GPU failed: {e}");
        }
    }

    /// Godot's blend modes (from its RenderingDevice blend attachments).
    fn blend_state(mode: rge_core::BlendMode) -> wgpu::BlendState {
        use rge_core::BlendMode as B;
        use wgpu::{BlendComponent as C, BlendFactor as F, BlendOperation as Op};
        let c = |src_factor, dst_factor, operation| C {
            src_factor,
            dst_factor,
            operation,
        };
        match mode {
            B::Mix => wgpu::BlendState {
                color: c(F::SrcAlpha, F::OneMinusSrcAlpha, Op::Add),
                alpha: c(F::One, F::OneMinusSrcAlpha, Op::Add),
            },
            B::Add => wgpu::BlendState {
                color: c(F::SrcAlpha, F::One, Op::Add),
                alpha: c(F::SrcAlpha, F::One, Op::Add),
            },
            B::Sub => wgpu::BlendState {
                color: c(F::SrcAlpha, F::One, Op::ReverseSubtract),
                alpha: c(F::SrcAlpha, F::One, Op::ReverseSubtract),
            },
            B::Mul => wgpu::BlendState {
                color: c(F::Dst, F::Zero, Op::Add),
                alpha: c(F::DstAlpha, F::Zero, Op::Add),
            },
            B::PremultAlpha => wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        }
    }

    /// Makes something out of a material's shader, or a large texture, and tells
    /// what the GPU has against it, which would otherwise stop the program:
    /// mistakes only its rules know, such as a binding that is not there, what
    /// the compiler of its driver refuses, and memory that it does not have.
    /// Browsers with WebGPU report them later, in their
    /// console, and draw nothing.
    fn catching<T>(&self, make: impl FnOnce(&wgpu::Device) -> T) -> (T, Option<wgpu::Error>) {
        if self.adapter_info.backend == wgpu::Backend::BrowserWebGpu {
            return (make(&self.device), None);
        }
        let (made, later) = self.catching_later(make);
        (made, ready(later).flatten())
    }

    /// The same for something that can do without: what is wrong is known at once,
    /// or in browsers with WebGPU a few frames later.
    fn catching_later<T>(
        &self,
        make: impl FnOnce(&wgpu::Device) -> T,
    ) -> (T, Pin<Box<dyn LaterError>>) {
        let rules = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let driver = self.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let memory = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let made = make(&self.device);
        // The last one goes first.
        let (memory, driver, rules) = (memory.pop(), driver.pop(), rules.pop());
        let later = async move {
            let (rules, driver, memory) = (rules.await, driver.await, memory.await);
            rules.or(driver).or(memory)
        };
        (made, Box::pin(later))
    }

    /// The module of a material's shader, or what is wrong with it.
    fn load_shader(&self, source: String) -> Result<wgpu::ShaderModule, String> {
        validate_wgsl(&source).map_err(|e| format!("does not compile:\n{e}"))?;
        let (module, error) = self.catching(|device| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("rge material shader"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        });
        let Some(error) = error else {
            return Ok(module);
        };
        // The module knows what is wrong, the error often only that something is.
        let info = ready(module.get_compilation_info()).unwrap_or_default();
        let mut why: Vec<_> = info.messages.into_iter().map(|m| m.message).collect();
        if why.is_empty() {
            why.push(error.to_string());
        }
        Err(format!("cannot be used:\n{}", why.join("\n")))
    }

    /// The pipeline for a shader (or none) and blend mode, made on first use.
    /// A shader that does not compile is logged once and drawn plainly.
    fn prepare_pipeline(
        &mut self,
        materials: &rge_core::RenderMaterials,
        shader: Option<rge_core::ShaderId>,
        blend: rge_core::BlendMode,
    ) {
        let name = |id: rge_core::ShaderId| {
            let path = materials.shaders.get(id.0 as usize)?.path.as_ref()?;
            Some(path.display().to_string())
        };
        let name = |id| name(id).unwrap_or_else(|| format!("shader {}", id.0));
        let shader = shader.filter(|id| {
            if !self.canvas.shader_modules.contains_key(id) {
                let module = materials.shaders.get(id.0 as usize).and_then(|s| {
                    match self.load_shader(material_wgsl(s)) {
                        Ok(module) => Some(module),
                        Err(e) => {
                            self.error(format!("{} {e}", name(*id)));
                            None
                        }
                    }
                });
                self.canvas.shader_modules.insert(*id, module);
            }
            self.canvas.shader_modules[id].is_some()
        });
        if self
            .canvas
            .material_pipelines
            .contains_key(&(shader, blend))
        {
            return;
        }
        let module = match shader {
            Some(id) => self.canvas.shader_modules[&id].as_ref().expect("filtered"),
            None => &self.base_shader,
        };
        let make = |device: &wgpu::Device| {
            PipelineParts {
                label: "rge material pipeline",
                layout: Some(&self.pipeline_layout),
                module,
                entries: ["vs_main", "fs_main"],
                buffers: &[Some(Instance::layout())],
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                samples: 1,
                target: wgpu::ColorTargetState {
                    format: self.target_format,
                    blend: Some(Self::blend_state(blend)),
                    write_mask: wgpu::ColorWrites::ALL,
                },
            }
            .make(device)
        };
        // Without the renderer's own shader there is nothing to fall back to.
        let (pipeline, error) = match shader {
            Some(_) => self.catching(make),
            None => (make(&self.device), None),
        };
        if let (Some(error), Some(id)) = (error, shader) {
            self.error(format!("{} cannot be used:\n{error}", name(id)));
            self.canvas.shader_modules.insert(id, None);
            return self.prepare_pipeline(materials, None, blend);
        }
        self.canvas
            .material_pipelines
            .insert((shader, blend), pipeline);
    }

    /// The (shader, blend) key a material draws with; shaders that failed
    /// draw plainly.
    fn pipeline_key(
        &self,
        materials: &rge_core::RenderMaterials,
        id: rge_core::MaterialId,
    ) -> (Option<rge_core::ShaderId>, rge_core::BlendMode) {
        match materials.get(id) {
            Some(m) => (
                m.shader.filter(|s| {
                    self.canvas
                        .shader_modules
                        .get(s)
                        .is_some_and(Option::is_some)
                }),
                m.blend_mode,
            ),
            None => (None, rge_core::BlendMode::Mix),
        }
    }

    /// Uploads a material's uniform block.
    fn prepare_material(
        &mut self,
        materials: &rge_core::RenderMaterials,
        id: rge_core::MaterialId,
    ) {
        if id == rge_core::MaterialId::NONE {
            return;
        }
        let (device, layout) = (&self.device, &self.material_layout);
        let new = || uniform_block(device, layout, "rge material uniforms", MATERIAL_BLOCK);
        let (buffer, _) = self.canvas.material_groups.entry(id).or_insert_with(new);
        let block = materials.uniform_block(id);
        self.queue
            .write_buffer(buffer, 0, bytemuck::cast_slice(&block));
    }

    fn begin_pass<'a>(
        encoder: &'a mut wgpu::CommandEncoder,
        view: &'a wgpu::TextureView,
        clear: wgpu::Color,
    ) -> wgpu::RenderPass<'a> {
        Self::begin_pass_with(encoder, view, wgpu::LoadOp::Clear(clear))
    }

    fn begin_pass_with<'a>(
        encoder: &'a mut wgpu::CommandEncoder,
        view: &'a wgpu::TextureView,
        load: wgpu::LoadOp<wgpu::Color>,
    ) -> wgpu::RenderPass<'a> {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rge pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }

    /// Draws batches; scissor rectangles are in game-area pixels and are
    /// moved by `offset` (where the game area starts in the target). Lit
    /// items read `light` (the light map, or white). Returns the number of
    /// draw calls.
    fn draw_batches(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        batches: &[Batch],
        full: [u32; 4],
        offset: [u32; 2],
        materials: &rge_core::RenderMaterials,
        light: &wgpu::BindGroup,
    ) -> u32 {
        let mut draw_calls = 0;
        if batches.is_empty() {
            return draw_calls;
        }
        pass.set_vertex_buffer(0, self.canvas.instance_buffer.slice(..));
        pass.set_bind_group(2, light, &[]);
        for &((texture, screen_space, clip, material), start, end) in batches {
            let [x, y, w, h] =
                clip.map_or(full, |[x, y, w, h]| [x + offset[0], y + offset[1], w, h]);
            if w == 0 || h == 0 {
                continue;
            }
            let key = self.pipeline_key(materials, material);
            let pipeline = self
                .canvas
                .material_pipelines
                .get(&key)
                .unwrap_or(&self.pipeline);
            pass.set_pipeline(pipeline);
            pass.set_scissor_rect(x, y, w, h);
            let globals = if screen_space {
                &self.canvas.screen_globals.1
            } else {
                &self.canvas.world_globals.1
            };
            pass.set_bind_group(0, globals, &[]);
            pass.set_bind_group(1, &self.canvas.textures[&texture].bind_group, &[]);
            let group = self
                .canvas
                .material_groups
                .get(&material)
                .map_or(&self.no_material, |(_, g)| g);
            pass.set_bind_group(3, group, &[]);
            pass.draw(0..6, start..end);
            draw_calls += 1;
        }
        draw_calls
    }

    /// Binds the groups the sprite shader needs but a light pass does not use.
    fn bind_unused(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(2, &self.canvas.textures[&TextureId::WHITE].bind_group, &[]);
        pass.set_bind_group(3, &self.no_material, &[]);
    }

    /// (Re)creates the offscreen target used by the viewport stretch mode.
    fn ensure_offscreen(&mut self, size: (u32, u32)) {
        if self
            .canvas
            .offscreen
            .as_ref()
            .is_some_and(|o| o.size == size)
        {
            return;
        }
        let target = self.create_target(size, "rge offscreen");
        self.canvas.offscreen = Some(Offscreen { size, target });
    }

    fn create_target(&self, size: (u32, u32), label: &str) -> Target {
        self.create_target_with_format(size, label, self.target_format)
    }

    fn create_target_with_format(
        &self,
        size: (u32, u32),
        label: &str,
        format: wgpu::TextureFormat,
    ) -> Target {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // Nearest filtering keeps low-resolution pixels square when scaled up.
        let bind_group = self.texture_group(label, &view, true);
        Target { view, bind_group }
    }

    /// Binds a texture for whatever is 2D.
    fn texture_group(
        &self,
        label: &str,
        view: &wgpu::TextureView,
        pixelated: bool,
    ) -> wgpu::BindGroup {
        let sampler = if pixelated {
            &self.nearest_sampler
        } else {
            &self.linear_sampler
        };
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    fn ensure_light_targets(&mut self, size: (u32, u32)) {
        if self
            .canvas
            .light_targets
            .as_ref()
            .is_some_and(|t| t.size == size)
        {
            return;
        }
        self.canvas.light_targets = Some(LightTargets {
            size,
            light: self.create_target(size, "rge light map"),
            scratch: self.create_target(size, "rge shadowed light"),
            normal: self.create_target_with_format(size, "rge normal buffer", NORMAL_FORMAT),
        });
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
        match &self.surface {
            Some(surface) => surface.configure(&self.device, &self.config),
            // It was lost. With another size it may work.
            None => self.try_surface(),
        }
        if self.headless.is_some() {
            self.headless = Some(self.create_headless_target());
        }
    }

    /// Drops the window surface. Call when the app is suspended: Android
    /// destroys the native window then. GPU resources (textures) are kept, but
    /// not the large ones that only drawing 3D needs: the next frame makes them
    /// again.
    pub fn suspend(&mut self) {
        self.ways_3d.drop_targets();
        self.age_shadows(true);
        self.surface = None;
        self.surface_maker = SurfaceMaker::new(None);
    }

    /// Creates a new surface for `window` after [`Self::suspend`].
    pub fn resume<W>(
        &mut self,
        window: Arc<W>,
        width: u32,
        height: u32,
    ) -> Result<(), RendererError>
    where
        W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Send + Sync + 'static,
    {
        if self.headless.is_some() {
            return Err(RendererError::UnsupportedSurface);
        }
        // After a loss the old one may still be here: a window has only one.
        self.surface = None;
        let make_surface = make_surface(window);
        let surface = make_surface(&self.instance).map_err(RendererError::Surface)?;
        self.surface = Some(surface);
        self.surface_maker = SurfaceMaker::new(Some(make_surface));
        self.resize(width.max(1), height.max(1));
        Ok(())
    }

    /// Makes a new surface in place of one that was lost, if there is a window.
    /// Stays without one if that fails.
    fn try_surface(&mut self) {
        // First, since a window can have only one.
        self.surface = None;
        let Some(make) = self.surface_maker.start(surface::now()) else {
            return;
        };
        let made = make(&self.instance).map_err(|e| e.to_string());
        let made = made.and_then(|surface| {
            // A mistake there would stop the program.
            let ((), error) = self.catching(|device| surface.configure(device, &self.config));
            error.map_or(Ok(surface), |e| Err(e.to_string()))
        });
        match made {
            Ok(surface) => {
                log::info!("the window's surface was lost: there is a new one");
                self.surface = Some(surface);
            }
            Err(e) if self.surface_maker.failed() => {
                self.error(format!(
                    "the window's surface was lost, and no new one can be made: {e}"
                ));
            }
            Err(e) => log::debug!("still no surface for the window: {e}"),
        }
    }

    /// Whether there is no surface to draw into (never without a window).
    pub fn is_suspended(&self) -> bool {
        self.surface.is_none() && self.headless.is_none()
    }

    /// Uploads RGBA pixel data for a texture handle (replacing any previous data).
    /// One larger than the GPU allows is made smaller first.
    pub fn upload_texture(&mut self, upload: &TextureUpload) {
        let most = self.device.limits().max_texture_dimension_2d;
        let smaller;
        let upload = if upload.width.max(upload.height) > most {
            self.error(format!(
                "a picture of {}x{} pixels is drawn smaller: this GPU allows {most}x{most}",
                upload.width, upload.height
            ));
            smaller = shrink(upload, most);
            &smaller
        } else {
            upload
        };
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
            texture_binding_view_dimension: None,
            format: if upload.linear {
                wgpu::TextureFormat::Rgba8Unorm
            } else {
                wgpu::TextureFormat::Rgba8UnormSrgb
            },
            // The source of one with mipmaps, should 3D want some.
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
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
        let bind_group = self.texture_group("rge texture", &view, upload.pixelated);
        let generation = self.next_generation();
        self.canvas.replace_texture(
            upload.id,
            GpuTexture {
                emission_only: false,
                texture,
                generation,
                pixelated: upload.pixelated,
                bind_group,
            },
        );
    }

    /// Draws one frame. `textures` are uploaded first.
    pub fn render(&mut self, list: &DrawList, textures: Vec<TextureUpload>) {
        self.shadow_passes = 0;
        for upload in &textures {
            self.views.remove(&upload.id);
            self.ways_3d.want(Some(upload.id), None);
            self.upload_texture(upload);
        }
        // Before looking for a frame: there is none while the window is
        // hidden, and these scenes are not drawn again for the next one.
        let (mut view_draw_calls, mut view_meshes) = (0, 0);
        for v in &list.scene_textures {
            self.render_view(v);
            view_draw_calls += self.draw_calls;
            view_meshes += self.meshes_drawn;
        }
        let is_drawn = self.draw_window(list);
        self.draw_calls += view_draw_calls;
        self.meshes_drawn += view_meshes;
        self.ways_3d.end_frame(!is_drawn && !self.is_suspended());
        self.age_shadows(false);
    }

    /// Draws `list` into the window or the headless texture. Returns whether
    /// there is one to draw into.
    fn draw_window(&mut self, list: &DrawList) -> bool {
        (self.draw_calls, self.meshes_drawn) = (0, 0);

        if let Some(texture) = self.headless.clone() {
            if let Some(readback) = self.draw_frame(list, &texture, None) {
                self.captured = self.read_frame(readback);
            }
            return true;
        }
        let Some(surface) = &self.surface else {
            if self.surface_maker.is_due(surface::now()) {
                self.try_surface();
            }
            return false;
        };
        let status = surface.get_current_texture();
        match NoFrame::of(&status) {
            None | Some(NoFrame::Skip) => {}
            Some(NoFrame::Configure) => surface.configure(&self.device, &self.config),
            Some(NoFrame::Replace) => {
                self.surface = None;
                if self.surface_maker.is_due(surface::now()) {
                    self.try_surface();
                }
            }
            Some(NoFrame::Report) => log::error!("surface validation error, skipping frame"),
        }
        let (frame, suboptimal) = match status {
            wgpu::CurrentSurfaceTexture::Success(frame) => (frame, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => (frame, true),
            _ => return false,
        };
        let readback = self.draw_frame(list, &frame.texture, None);
        self.queue.present(frame);
        self.surface_maker.drawn();
        // Not before: a frame that is still being drawn would be lost.
        if let (true, Some(surface)) = (suboptimal, &self.surface) {
            surface.configure(&self.device, &self.config);
        }
        if let Some(readback) = readback {
            self.captured = self.read_frame(readback);
        }
        true
    }

    /// Draws one frame like [`Renderer::render`] and returns it as an image.
    /// `None` when there was nothing to draw into or the frame could not be
    /// read back (the log says why), which should not happen without a window.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn render_to_image(
        &mut self,
        list: &DrawList,
        textures: Vec<TextureUpload>,
    ) -> Option<rge_core::Image> {
        self.capture_next_frame();
        self.render(list, textures);
        self.take_capture()
    }

    /// Records and submits the passes that draw `list` into `target`: the
    /// window's next frame, the headless texture or, for a scene shown by
    /// others, its texture, which is that of `picture`. That one has to be opaque
    /// afterwards: some blend modes leave holes in its alpha, which a window
    /// ignores.
    fn draw_frame(
        &mut self,
        list: &DrawList,
        target: &wgpu::Texture,
        picture: Option<TextureId>,
    ) -> Option<Readback> {
        let opaque = picture.is_some();
        let (mut draw_calls, mut meshes_drawn) = (0, 0);
        let view = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.target_format),
            ..Default::default()
        });

        // Camera: world units are logical pixels, +y points down (like Godot).
        let stretch = list.stretch;
        let (min, max) = list.view_bounds();
        // What a very thin window shows can be longer than any image: then its
        // pixels are.
        let most = self.device.limits().max_texture_dimension_2d;
        let render_size = stretch.render_size;
        let render_size = render_size.map(|s| (s.x.clamp(1, most), s.y.clamp(1, most)));
        let blit_size = render_size.map_or(Vec2::ONE, |(w, h)| Vec2::new(w as f32, h as f32));
        // Where the game lands in the window, in surface pixels.
        let surface_px = Vec2::new(target.width() as f32, target.height() as f32);
        let to_surface = surface_px / stretch.window.max(Vec2::ONE);
        let rect_min = (stretch.screen_offset * to_surface).clamp(Vec2::ZERO, surface_px - 1.0);
        let rect_size = (stretch.screen_size * to_surface).clamp(Vec2::ONE, surface_px - rect_min);
        let bars = stretch.has_bars();
        // The game area in pixels: the offscreen image, or the window rect.
        let game_px = match render_size {
            Some((w, h)) => Vec2::new(w as f32, h as f32),
            None => rect_size,
        };
        let game_size = (
            game_px.x.round().max(1.0) as u32,
            game_px.y.round().max(1.0) as u32,
        );
        let px_scale = game_px / list.viewport.max(Vec2::ONE);
        // Clip rectangles (viewport units) as scissor rectangles in game-area pixels.
        let scissor = |c: [f32; 4]| -> [u32; 4] {
            let lo = (Vec2::new(c[0], c[1]) * px_scale)
                .clamp(Vec2::ZERO, game_px)
                .floor();
            let hi = (Vec2::new(c[2], c[3]) * px_scale)
                .clamp(Vec2::ZERO, game_px)
                .ceil();
            let size = (hi - lo).max(Vec2::ZERO);
            [lo.x as u32, lo.y as u32, size.x as u32, size.y as u32]
        };
        let full_game = [0, 0, game_size.0, game_size.1];

        // Lit items find their pixel in the light map from where the game
        // area is in the target they are drawn into.
        let screen_rect = match render_size {
            Some(_) => [0.0, 0.0, game_px.x, game_px.y],
            None => [rect_min.x, rect_min.y, rect_size.x, rect_size.y],
        };
        let ambient = list
            .lighting
            .as_ref()
            .map_or([1.0; 4], |l| l.ambient.to_linear());
        for (globals, (min, max)) in [
            (&self.canvas.world_globals.0, (min, max)),
            (&self.canvas.screen_globals.0, (Vec2::ZERO, list.viewport)),
            (&self.canvas.blit_globals.0, (Vec2::ZERO, blit_size)),
        ] {
            self.queue.write_buffer(
                globals,
                0,
                bytemuck::bytes_of(&Globals {
                    view_proj: ortho_y_down(min, max).to_cols_array_2d(),
                    screen: screen_rect,
                    ambient,
                    time: [list.time, 0.0, 0.0, 0.0],
                }),
            );
        }

        // Build instances and batches of consecutive items that share a texture,
        // a coordinate space, a clip rectangle and a material.
        self.canvas.instances.clear();
        let mut batches: Vec<Batch> = Vec::new();
        let lighting = list.lighting.as_ref();
        let push = |instances: &mut Vec<Instance>,
                    item: &rge_core::DrawItem,
                    textures: &HashMap<TextureId, GpuTexture>,
                    flags: u32| {
            let texture = if textures.contains_key(&item.texture) {
                item.texture
            } else {
                TextureId::WHITE
            };
            let m = item.transform.matrix2;
            let t: Vec2 = item.transform.translation;
            instances.push(Instance {
                basis: [m.x_axis.x, m.x_axis.y, m.y_axis.x, m.y_axis.y],
                translation: [t.x, t.y],
                shape: item.shape.id(),
                flags,
                color: item.color.to_linear(),
                uv: item.uv,
                extra: item.shape.params(),
            });
            texture
        };
        // Textures with a normal map, while lighting is on.
        let normal_maps: HashMap<TextureId, TextureId> = lighting
            .map(|l| l.normal_maps.iter().copied().collect())
            .unwrap_or_default();
        let mut any_normals = false;
        for item in &list.items {
            // World items are lit (canvas layers are not), unless their
            // material is unshaded.
            let mode = list
                .materials
                .get(item.material)
                .map_or(rge_core::LightMode::Normal, |m| m.light_mode);
            let mut flags = match (lighting.is_some() && !item.screen_space, mode) {
                (false, _) | (true, rge_core::LightMode::Unshaded) => 0,
                (true, rge_core::LightMode::Normal) => 1,
                (true, rge_core::LightMode::LightOnly) => 3,
            };
            if flags != 0 && normal_maps.contains_key(&item.texture) {
                flags |= 4;
                any_normals = true;
            }
            let texture = push(
                &mut self.canvas.instances,
                item,
                &self.canvas.textures,
                flags,
            );
            let index = (self.canvas.instances.len() - 1) as u32;
            let key = (
                texture,
                item.screen_space,
                item.clip.map(scissor),
                item.material,
            );
            match batches.last_mut() {
                Some((k, _, end)) if *k == key => *end = index + 1,
                _ => batches.push((key, index, index + 1)),
            }
        }
        // Pipelines and uniform blocks for the materials in use.
        let mut used: Vec<rge_core::MaterialId> = batches.iter().map(|b| b.0.3).collect();
        used.sort_unstable();
        used.dedup();
        for id in used {
            let (shader, blend) = match list.materials.get(id) {
                Some(m) => (m.shader, m.blend_mode),
                None => (None, rge_core::BlendMode::Mix),
            };
            self.prepare_pipeline(&list.materials, shader, blend);
            let key = self.pipeline_key(&list.materials, id);
            if key != (shader, blend) {
                self.prepare_pipeline(&list.materials, key.0, key.1);
            }
            self.prepare_material(&list.materials, id);
        }
        // Lights, and a quad covering the game area (for the light passes).
        let mut light_batches: Vec<Batch> = Vec::new();
        // Shadow-casting lights: (light texture, light instance, shadow
        // triangles, the instance that adds the result to the light map).
        let mut shadowed: Vec<(TextureId, u32, std::ops::Range<u32>, u32)> = Vec::new();
        // Lights shade normal maps from where they are.
        let light_extra = |l: &rge_core::Lighting, i: usize| match l.light_normals.get(i) {
            Some(rge_core::LightNormal::Point { position, height }) => {
                [position.x, position.y, *height, 1.0]
            }
            Some(rge_core::LightNormal::Directional { toward, height }) => {
                [toward.x, toward.y, *height, 2.0]
            }
            None => [0.0; 4],
        };
        if let Some(l) = lighting {
            for (i, item) in l.lights.iter().enumerate() {
                if l.shadows.iter().any(|s| s.light == i) {
                    continue;
                }
                let texture = push(&mut self.canvas.instances, item, &self.canvas.textures, 8);
                let index = (self.canvas.instances.len() - 1) as u32;
                self.canvas.instances[index as usize].extra = light_extra(l, i);
                light_batches.push((
                    (texture, false, None, rge_core::MaterialId::NONE),
                    index,
                    index + 1,
                ));
            }
            for shadow in &l.shadows {
                let Some(item) = l.lights.get(shadow.light) else {
                    continue;
                };
                let texture = push(&mut self.canvas.instances, item, &self.canvas.textures, 8);
                let light = (self.canvas.instances.len() - 1) as u32;
                self.canvas.instances[light as usize].extra = light_extra(l, shadow.light);
                for t in &shadow.triangles {
                    push(&mut self.canvas.instances, t, &self.canvas.textures, 0);
                }
                let triangles = light + 1..self.canvas.instances.len() as u32;
                // Shadowed pixels keep this fraction of the light (per channel):
                // shadow_color (its alpha the strength) over the light's color.
                let lc = item.color.to_linear();
                let sc = shadow.color.to_linear();
                let k = |c: usize| {
                    let light = lc[c] * lc[3];
                    if light > 0.0 {
                        (sc[c] * sc[3] * 0.5 / light).clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                };
                // Soft edges (Godot's PCF): samples spread around the light,
                // `step` radians apart; Godot's shadow atlas gives a quarter
                // turn 2048 texels, widened by `1 + filter_smooth`.
                let (shape, step) = match shadow.filter {
                    rge_core::ShadowFilter::None => (SHADOW_COMPOSE, 0.0),
                    rge_core::ShadowFilter::Pcf5 => (SHADOW_COMPOSE_PCF5, 1.0),
                    rge_core::ShadowFilter::Pcf13 => (SHADOW_COMPOSE_PCF13, 1.0),
                };
                let step = step * std::f32::consts::FRAC_PI_2 / 2048.0
                    * (1.0 + shadow.filter_smooth.max(0.0));
                // The light's position as texture coordinates of the light map;
                // the shader reads it from the (constant) uv of this quad.
                let at =
                    (shadow.origin - list.camera_center) * list.camera_zoom + list.viewport * 0.5;
                let at = at / list.viewport.max(Vec2::ONE);
                let compose = self.canvas.instances.len() as u32;
                self.canvas.instances.push(Instance {
                    basis: [list.viewport.x, 0.0, 0.0, list.viewport.y],
                    translation: [0.0, 0.0],
                    shape,
                    flags: 0,
                    color: [k(0), k(1), k(2), step],
                    uv: [at.x, at.y, at.x, at.y],
                    extra: [0.0; 4],
                });
                shadowed.push((texture, light, triangles, compose));
            }
        }
        // What 3D nodes stand in front of, or else everything 2D.
        let background = match &list.scene_3d {
            Some(scene) => scene.background.extend(1.0).to_array(),
            None => list.clear_color.to_linear(),
        };
        // One extra quad: the background behind black bars (canvas_items mode)
        // or the scaled offscreen image (viewport mode), or alpha 1 everywhere.
        let extra = self.canvas.instances.len() as u32;
        let (extra_size, extra_color) = match render_size {
            Some(_) => (blit_size, [1.0; 4]),
            None if opaque => (list.viewport, [1.0; 4]),
            None => (list.viewport, background),
        };
        self.canvas.instances.push(Instance {
            basis: [extra_size.x, 0.0, 0.0, extra_size.y],
            translation: [0.0, 0.0],
            shape: 0,
            flags: 0,
            color: extra_color,
            uv: [0.0, 0.0, 1.0, 1.0],
            extra: [0.0; 4],
        });

        if self.canvas.instances.len() > self.canvas.instance_capacity {
            self.canvas.instance_capacity = self.canvas.instances.len().next_power_of_two();
            self.canvas.instance_buffer =
                Self::create_instance_buffer(&self.device, self.canvas.instance_capacity);
        }
        self.queue.write_buffer(
            &self.canvas.instance_buffer,
            0,
            bytemuck::cast_slice(&self.canvas.instances),
        );

        let clear = |c: [f32; 4]| wgpu::Color {
            r: c[0] as f64,
            g: c[1] as f64,
            b: c[2] as f64,
            a: c[3] as f64,
        };
        let black = wgpu::Color::BLACK;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rge frame"),
            });

        // ---- lighting: the light map, then the world multiplied by it ----
        if let Some(l) = lighting {
            self.ensure_light_targets(game_size);
            let targets = self.canvas.light_targets.as_ref().expect("created above");
            // The normal buffer: "no normal map" everywhere, then the normals
            // of normal-mapped items (and what covers them), in draw order.
            let flat = wgpu::Color {
                r: 0.5,
                g: 0.5,
                b: 1.0,
                a: 0.0,
            };
            let mut pass = Self::begin_pass(&mut encoder, &targets.normal.view, flat);
            if any_normals {
                pass.set_pipeline(&self.normal_pipeline);
                pass.set_vertex_buffer(0, self.canvas.instance_buffer.slice(..));
                pass.set_bind_group(0, &self.canvas.world_globals.1, &[]);
                pass.set_bind_group(3, &self.no_material, &[]);
                for &((texture, screen_space, clip, _), start, end) in &batches {
                    if screen_space {
                        continue;
                    }
                    let [x, y, w, h] = clip.unwrap_or(full_game);
                    if w == 0 || h == 0 {
                        continue;
                    }
                    pass.set_scissor_rect(x, y, w, h);
                    let normal = normal_maps.get(&texture).copied();
                    let normal = normal
                        .filter(|n| self.canvas.textures.contains_key(n))
                        .unwrap_or(TextureId::WHITE);
                    pass.set_bind_group(1, &self.canvas.textures[&texture].bind_group, &[]);
                    pass.set_bind_group(2, &self.canvas.textures[&normal].bind_group, &[]);
                    pass.draw(0..6, start..end);
                    draw_calls += 1;
                }
            }
            drop(pass);
            let ambient = l.ambient.to_linear();
            // Stored at half strength so lights can brighten up to 2x.
            let half = [ambient[0] * 0.5, ambient[1] * 0.5, ambient[2] * 0.5, 1.0];
            let mut pass = Self::begin_pass(&mut encoder, &targets.light.view, clear(half));
            pass.set_pipeline(&self.add_pipeline);
            pass.set_vertex_buffer(0, self.canvas.instance_buffer.slice(..));
            self.bind_unused(&mut pass);
            pass.set_bind_group(2, &targets.normal.bind_group, &[]);
            pass.set_bind_group(0, &self.canvas.world_globals.1, &[]);
            for &((texture, _, _, _), start, end) in &light_batches {
                pass.set_bind_group(1, &self.canvas.textures[&texture].bind_group, &[]);
                pass.draw(0..6, start..end);
                draw_calls += 1;
            }
            drop(pass);

            // Each shadow-casting light: drawn alone, its shadows marked in
            // alpha, then added to the light map minus the shadowed part.
            for (texture, light, triangles, compose) in &shadowed {
                let transparent = wgpu::Color::TRANSPARENT;
                let mut pass = Self::begin_pass(&mut encoder, &targets.scratch.view, transparent);
                pass.set_vertex_buffer(0, self.canvas.instance_buffer.slice(..));
                self.bind_unused(&mut pass);
                pass.set_bind_group(2, &targets.normal.bind_group, &[]);
                pass.set_bind_group(0, &self.canvas.world_globals.1, &[]);
                pass.set_pipeline(&self.add_pipeline);
                pass.set_bind_group(1, &self.canvas.textures[texture].bind_group, &[]);
                pass.draw(0..6, *light..light + 1);
                draw_calls += 1;
                if !triangles.is_empty() {
                    pass.set_pipeline(&self.shadow_pipeline);
                    pass.set_bind_group(
                        1,
                        &self.canvas.textures[&TextureId::WHITE].bind_group,
                        &[],
                    );
                    pass.draw(0..6, triangles.clone());
                    draw_calls += 1;
                }
                drop(pass);

                let mut pass =
                    Self::begin_pass_with(&mut encoder, &targets.light.view, wgpu::LoadOp::Load);
                pass.set_pipeline(&self.add_pipeline);
                pass.set_vertex_buffer(0, self.canvas.instance_buffer.slice(..));
                self.bind_unused(&mut pass);
                pass.set_bind_group(0, &self.canvas.screen_globals.1, &[]);
                pass.set_bind_group(1, &targets.scratch.bind_group, &[]);
                pass.draw(0..6, *compose..compose + 1);
                draw_calls += 1;
            }
        }
        if let Some(size) = render_size {
            self.ensure_offscreen(size);
        }
        // The 3D scene, behind everything 2D and with the background.
        let target_size = render_size.unwrap_or((target.width(), target.height()));
        let scene_3d = list.scene_3d.as_ref();
        self.ways_3d
            .want(picture, scene_3d.map(|s| (target_size, s.msaa)));
        let way = scene_3d.and_then(|s| self.prepare_3d(s, list.time, target_size));
        let scene_3d = scene_3d.filter(|_| way.is_some());
        if self.canvas.source == 0 {
            self.ways_3d.last = way;
            self.ways_3d.log();
        }
        let offscreen = self.canvas.offscreen.as_ref();
        let target_3d = Target3D {
            view: match render_size {
                Some(_) => &offscreen.expect("created above").target.view,
                None => &view,
            },
            size: target_size,
            area: screen_rect,
            // Without bars.
            background: scene_3d
                .filter(|_| render_size.is_some() || !bars)
                .and_then(plain_background),
        };
        if let Some(scene) = scene_3d {
            let drawn = self.draw_3d(&mut encoder, &target_3d, scene);
            draw_calls += drawn.draw_calls;
            self.shadow_passes += drawn.shadow_passes;
            meshes_drawn = drawn.meshes;
        }
        let load = |color| match way {
            // The game area gets its colors as the first thing of the pass.
            Some(way) if way.is_float() => {
                wgpu::LoadOp::Clear(target_3d.background.unwrap_or(black))
            }
            Some(_) => wgpu::LoadOp::Load,
            None => wgpu::LoadOp::Clear(color),
        };
        // Every item; lit ones read the light map.
        let light_group = match (lighting, self.canvas.light_targets.as_ref()) {
            (Some(_), Some(t)) => &t.light.bind_group,
            _ => &self.canvas.textures[&TextureId::WHITE].bind_group,
        };
        let draw_all = |pass: &mut wgpu::RenderPass<'_>, full: [u32; 4], offset: [u32; 2]| {
            self.draw_batches(pass, &batches, full, offset, &list.materials, light_group)
        };

        if render_size.is_some() {
            let offscreen = self.canvas.offscreen.as_ref().expect("created above");
            let mut pass = Self::begin_pass_with(
                &mut encoder,
                &offscreen.target.view,
                load(clear(background)),
            );
            if let Some(scene) = scene_3d {
                self.tonemap_3d(&mut pass, &target_3d, scene);
            }
            draw_calls += draw_all(&mut pass, full_game, [0, 0]);
            drop(pass);

            let mut pass = Self::begin_pass(&mut encoder, &view, black);
            pass.set_viewport(rect_min.x, rect_min.y, rect_size.x, rect_size.y, 0.0, 1.0);
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, self.canvas.instance_buffer.slice(..));
            self.bind_unused(&mut pass);
            pass.set_bind_group(0, &self.canvas.blit_globals.1, &[]);
            pass.set_bind_group(1, &offscreen.target.bind_group, &[]);
            pass.draw(0..6, extra..extra + 1);
            draw_calls += 1;
        } else {
            let around = if bars { black } else { clear(background) };
            let mut pass = Self::begin_pass_with(&mut encoder, &view, load(around));
            if let Some(scene) = scene_3d {
                self.tonemap_3d(&mut pass, &target_3d, scene);
            }
            pass.set_viewport(rect_min.x, rect_min.y, rect_size.x, rect_size.y, 0.0, 1.0);
            if bars && scene_3d.is_none() {
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, self.canvas.instance_buffer.slice(..));
                self.bind_unused(&mut pass);
                pass.set_bind_group(0, &self.canvas.screen_globals.1, &[]);
                pass.set_bind_group(1, &self.canvas.textures[&TextureId::WHITE].bind_group, &[]);
                pass.draw(0..6, extra..extra + 1);
                draw_calls += 1;
            }
            let origin = [rect_min.x.round() as u32, rect_min.y.round() as u32];
            let full = [origin[0], origin[1], game_size.0, game_size.1];
            draw_calls += draw_all(&mut pass, full, origin);
        }
        if opaque {
            let mut pass = Self::begin_pass_with(&mut encoder, &view, wgpu::LoadOp::Load);
            pass.set_pipeline(&self.shadow_pipeline);
            pass.set_vertex_buffer(0, self.canvas.instance_buffer.slice(..));
            self.bind_unused(&mut pass);
            pass.set_bind_group(0, &self.canvas.screen_globals.1, &[]);
            pass.set_bind_group(1, &self.canvas.textures[&TextureId::WHITE].bind_group, &[]);
            pass.draw(0..6, extra..extra + 1);
            draw_calls += 1;
        }
        let readback = self
            .capture
            .then(|| self.copy_frame(&mut encoder, target))
            .flatten();
        self.capture = false;
        self.queue.submit([encoder.finish()]);
        self.draw_calls = draw_calls;
        self.meshes_drawn = meshes_drawn;
        readback
    }

    /// Captures the next rendered frame; get it with [`Renderer::take_capture`].
    pub fn capture_next_frame(&mut self) {
        self.capture = true;
    }

    /// The frame captured after [`Renderer::capture_next_frame`], once drawn.
    pub fn take_capture(&mut self) -> Option<rge_core::Image> {
        self.captured.take()
    }

    /// Records a copy of the frame into a buffer the CPU can read.
    fn copy_frame(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
    ) -> Option<Readback> {
        use wgpu::TextureFormat as F;
        let bgra = match self.config.format {
            F::Bgra8Unorm | F::Bgra8UnormSrgb => true,
            F::Rgba8Unorm | F::Rgba8UnormSrgb => false,
            other => {
                log::warn!("screenshots of a {other:?} surface are not supported");
                return None;
            }
        };
        if !self.config.usage.contains(wgpu::TextureUsages::COPY_SRC) {
            log::warn!("this surface cannot be copied, so no screenshot");
            return None;
        }
        let (width, height) = (texture.width(), texture.height());
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let bytes_per_row = (width * 4).div_ceil(align) * align;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rge screenshot"),
            size: u64::from(bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            texture.size(),
        );
        Some(Readback {
            buffer,
            width,
            height,
            bytes_per_row,
            bgra,
        })
    }

    /// Waits for the copy and turns it into an RGBA image.
    fn read_frame(&self, r: Readback) -> Option<rge_core::Image> {
        let slice = r.buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, |result| {
            if let Err(e) = result {
                log::warn!("screenshot readback failed: {e}");
            }
        });
        if let Err(e) = self.device.poll(wgpu::PollType::wait_indefinitely()) {
            log::warn!("screenshot readback failed: {e}");
            return None;
        }
        let data = match slice.get_mapped_range() {
            Ok(data) => data,
            Err(e) => {
                log::warn!("screenshot readback failed: {e}");
                return None;
            }
        };
        let row = (r.width * 4) as usize;
        let mut rgba = Vec::with_capacity(row * r.height as usize);
        for y in 0..r.height as usize {
            let start = y * r.bytes_per_row as usize;
            rgba.extend_from_slice(&data[start..start + row]);
        }
        drop(data);
        r.buffer.unmap();
        // The surface may not keep alpha; a saved picture should be opaque.
        for px in rgba.as_chunks_mut::<4>().0 {
            if r.bgra {
                px.swap(0, 2);
            }
            px[3] = 255;
        }
        Some(rge_core::Image {
            width: r.width,
            height: r.height,
            rgba,
        })
    }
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

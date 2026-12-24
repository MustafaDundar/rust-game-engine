//! # RGE — a small Godot-inspired 2D game engine in Rust
//!
//! ```no_run
//! use rge::prelude::*;
//!
//! struct Spin;
//! impl Script for Spin {
//!     fn process(&mut self, ctx: &mut Ctx, delta: f32) {
//!         ctx.rotate(delta);
//!     }
//! }
//!
//! fn main() {
//!     rge::run(AppConfig::new("Hello RGE"), |tree| {
//!         let root = tree.root();
//!         tree.add_child(
//!             root,
//!             Node::rect("Box", vec2(80.0, 80.0), Color::hex(0xffa726))
//!                 .with_position(vec2(400.0, 300.0))
//!                 .with_script(Spin),
//!         );
//!     })
//!     .unwrap();
//! }
//! ```
//!
//! The engine is split into crates:
//! * [`rge_core`]: scene tree, nodes, scripts, signals, input, areas, text,
//!   animation and the audio API (no GPU or audio device, fully testable)
//! * [`rge_render`]: wgpu batch renderer
//! * `rge` (this crate): window, main loop, audio playback (kira) and re-exports
//!
//! The same game code runs natively and in the browser (`wasm32-unknown-unknown`,
//! WebGPU with a WebGL2 fallback); see `tools/build_web.sh`.

#[cfg(target_os = "android")]
pub mod android;
mod audio;
mod base64;
mod gamepad;
mod input_queue;
mod keymap;
#[cfg(target_arch = "wasm32")]
mod web_storage;
#[cfg(target_arch = "wasm32")]
mod web_text;

use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

pub use log;
pub use rge_core;
pub use rge_core::*;
pub use rge_render::{Renderer, RendererError};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
#[cfg(not(target_os = "android"))]
use winit::event_loop::EventLoop;
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::window::{Window, WindowId};

/// Everything a game usually needs, in one import.
pub mod prelude {
    pub use crate::AppConfig;
    pub use rge_core::prelude::*;
}

/// Window and loop settings.
#[derive(Clone, Debug)]
pub struct AppConfig {
    pub title: String,
    /// Initial window size in logical pixels.
    pub width: u32,
    pub height: u32,
    pub resizable: bool,
    /// The smallest window size in logical pixels (Godot's `Window.min_size`).
    pub min_size: Option<(u32, u32)>,
    /// macOS: whether the app gets a small menu of its own. Its Quit (Cmd+Q)
    /// ends the app at once, even where [`SceneTree::set_auto_accept_quit`] is
    /// off. Without the menu Cmd+Q does the same as the window's close button.
    pub macos_menu: bool,
    /// Rate of `physics_process` calls per second.
    pub physics_fps: u32,
    /// How the game fills the window (Godot's stretch settings). Disabled by default.
    pub content_scale: ContentScale,
    /// Name of the save folder behind `user://` (defaults to the title).
    pub app_name: Option<String>,
}

impl AppConfig {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    pub fn with_size(mut self, width: u32, height: u32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// Names the save folder (`user://`), e.g. `"My Studio/My Game"`.
    pub fn with_app_name(mut self, name: impl Into<String>) -> Self {
        self.app_name = Some(name.into());
        self
    }

    /// The save folder name: `app_name`, or the title without characters that
    /// are not allowed in folder names.
    pub fn save_folder_name(&self) -> String {
        if let Some(name) = &self.app_name {
            return name.clone();
        }
        let name: String = self
            .title
            .chars()
            .filter(|c| c.is_alphanumeric() || " -_.".contains(*c))
            .collect();
        match name.trim() {
            "" => "rge_game".into(),
            n => n.into(),
        }
    }

    /// Designs the game for a fixed base resolution that is scaled to any
    /// window, e.g. `ContentScale::canvas_items(1280.0, 720.0)` or
    /// `ContentScale::pixel_art(320.0, 180.0)`.
    pub fn with_stretch(mut self, content_scale: ContentScale) -> Self {
        self.content_scale = content_scale;
        self
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            title: "RGE".into(),
            width: 1280,
            height: 720,
            resizable: true,
            min_size: None,
            macos_menu: true,
            physics_fps: 60,
            content_scale: ContentScale::default(),
            app_name: None,
        }
    }
}

/// Errors returned by [`run`].
#[derive(Debug)]
pub enum RunError {
    EventLoop(winit::error::EventLoopError),
    Renderer(RendererError),
    Window(winit::error::OsError),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::EventLoop(e) => write!(f, "event loop error: {e}"),
            RunError::Renderer(e) => write!(f, "renderer error: {e}"),
            RunError::Window(e) => write!(f, "window error: {e}"),
        }
    }
}

impl std::error::Error for RunError {}

type Setup = Box<dyn FnOnce(&mut SceneTree)>;

struct Gfx {
    window: Arc<Window>,
    renderer: Renderer,
}

/// Renderer creation is async; in the browser it finishes on a later tick.
#[cfg(target_arch = "wasm32")]
type PendingRenderer = std::rc::Rc<std::cell::RefCell<Option<Result<Renderer, RendererError>>>>;

struct App {
    config: AppConfig,
    /// Where to save the frame being captured (`SceneTree::save_screenshot`).
    screenshots: Vec<std::path::PathBuf>,
    /// `RGE_SCREENSHOT=path[@seconds]`: save one screenshot after that much game
    /// time (for CI, store pages and the iOS simulator).
    auto_screenshot: Option<(std::path::PathBuf, f64)>,
    audio: Option<audio::AudioBackend>,
    gamepads: Option<gamepad::Gamepads>,
    setup: Option<Setup>,
    tree: SceneTree,
    window: Option<Arc<Window>>,
    gfx: Option<Gfx>,
    #[cfg(target_arch = "wasm32")]
    pending: PendingRenderer,
    last_frame: Option<Instant>,
    accumulator: f32,
    /// Browser text input (a hidden `<input>`) for `LineEdit`s.
    #[cfg(target_arch = "wasm32")]
    web_text: Option<web_text::WebText>,
    /// Whether the on-screen keyboard (Android, iOS) is shown.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    soft_keyboard: bool,
    /// Shift, Ctrl, Alt and Super, for text editing keys.
    modifiers: winit::keyboard::ModifiersState,
    /// Input that waits for its frame (see `Input::use_accumulated_input`).
    queue: input_queue::InputQueue,
    /// The system clipboard (created on first use).
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    clipboard: Option<arboard::Clipboard>,
    error: Option<RunError>,
}

/// The system clipboard, opened on first use (`None` if there is none).
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
fn system_clipboard(slot: &mut Option<arboard::Clipboard>) -> Option<&mut arboard::Clipboard> {
    if slot.is_none() {
        match arboard::Clipboard::new() {
            Ok(c) => *slot = Some(c),
            Err(e) => {
                log::warn!("no system clipboard: {e}");
                return None;
            }
        }
    }
    slot.as_mut()
}

/// Opens a window, calls `setup` once to build the scene, then runs the game loop.
///
/// Natively this returns when the window is closed or a script calls
/// [`SceneTree::quit`]. In the browser it returns immediately and the game keeps
/// running in the page's event loop; errors are logged to the console.
pub fn run(
    config: AppConfig,
    setup: impl FnOnce(&mut SceneTree) + 'static,
) -> Result<(), RunError> {
    init_logging();
    init_user_storage(&config);
    #[cfg(target_os = "android")]
    let event_loop = android::event_loop()?;
    #[cfg(not(target_os = "android"))]
    let event_loop = {
        let mut builder = EventLoop::builder();
        #[cfg(target_os = "macos")]
        {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            builder.with_default_menu(config.macos_menu);
        }
        builder.build().map_err(RunError::EventLoop)?
    };
    event_loop.set_control_flow(ControlFlow::Poll);
    let app = App {
        config,
        audio: None,
        gamepads: None,
        setup: Some(Box::new(setup)),
        tree: SceneTree::new(),
        window: None,
        gfx: None,
        #[cfg(target_arch = "wasm32")]
        pending: Default::default(),
        last_frame: None,
        screenshots: Vec::new(),
        auto_screenshot: auto_screenshot(),
        accumulator: 0.0,
        #[cfg(target_arch = "wasm32")]
        web_text: None,
        #[cfg(any(target_os = "android", target_os = "ios"))]
        soft_keyboard: false,
        modifiers: Default::default(),
        queue: Default::default(),
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        clipboard: None,
        error: None,
    };
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        event_loop.spawn_app(app);
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut app = app;
        event_loop.run_app(&mut app).map_err(RunError::EventLoop)?;
        match app.error.take() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// Puts `user://` (save data) in the right place for this platform.
fn init_user_storage(config: &AppConfig) {
    let name = config.save_folder_name();
    #[cfg(target_arch = "wasm32")]
    let storage: Option<Box<dyn rge_core::fs::UserStorage>> =
        Some(Box::new(web_storage::WebStorage::new(&name)));
    #[cfg(target_os = "android")]
    let storage: Option<Box<dyn rge_core::fs::UserStorage>> = {
        let _ = &name; // the app's private folder is already per-app
        android::app()
            .and_then(|app| app.internal_data_path())
            .map(|dir| Box::new(rge_core::fs::DirStorage::new(dir)) as _)
    };
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    let storage: Option<Box<dyn rge_core::fs::UserStorage>> = rge_core::fs::default_user_dir(&name)
        .map(|dir| Box::new(rge_core::fs::DirStorage::new(dir)) as _);
    match storage {
        Some(s) => {
            if let Some(dir) = s.root() {
                log::info!("user:// is {}", dir.display());
            }
            rge_core::fs::set_user_storage(s);
        }
        None => log::warn!("no save folder found; user:// is kept in memory only"),
    }
}

#[cfg(target_os = "android")]
fn init_logging() {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("rge"),
    );
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
fn init_logging() {
    let _ = env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,wgpu_core=warn,wgpu_hal=warn,naga=warn"),
    )
    .try_init();
}

#[cfg(target_arch = "wasm32")]
fn init_logging() {
    console_error_panic_hook::set_once();
    let _ = console_log::init_with_level(log::Level::Info);
}

/// Browser: render into `<canvas id="rge">` when the page has one, otherwise
/// append a new canvas to `<body>`.
#[cfg(target_arch = "wasm32")]
fn web_attributes(attributes: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    use wasm_bindgen::JsCast;
    use winit::platform::web::WindowAttributesExtWebSys;
    let canvas = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("rge"))
        .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok());
    let append = canvas.is_none();
    attributes.with_canvas(canvas).with_append(append)
}

/// Reads `RGE_SCREENSHOT=path[@seconds]` (one second by default).
fn auto_screenshot() -> Option<(std::path::PathBuf, f64)> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let value = std::env::var("RGE_SCREENSHOT").ok()?;
        let (path, seconds) = match value.rsplit_once('@') {
            Some((path, s)) => match s.parse::<f64>() {
                Ok(s) => (path, s),
                Err(_) => (value.as_str(), 1.0),
            },
            None => (value.as_str(), 1.0),
        };
        Some((path.into(), seconds))
    }
    #[cfg(target_arch = "wasm32")]
    None
}

/// The size of the window's drawing surface in pixels. On iOS winit reports
/// the safe area (without the notch and home indicator) as the inner size, but
/// the game draws edge to edge like `Resized` reports, so use the full size.
#[cfg(target_os = "ios")]
fn surface_size(window: &Window) -> winit::dpi::PhysicalSize<u32> {
    window.outer_size()
}

#[cfg(not(target_os = "ios"))]
fn surface_size(window: &Window) -> winit::dpi::PhysicalSize<u32> {
    window.inner_size()
}

/// The part of the window no notch, rounded corner or home indicator covers,
/// in physical pixels (`None`: all of it). winit reports it on iOS as the inner
/// position and size.
#[cfg(target_os = "ios")]
fn window_safe_area(window: &Window) -> Option<Rect2> {
    let origin = window.outer_position().unwrap_or_default();
    let inner = window.inner_position().unwrap_or_default();
    let size = window.inner_size();
    Some(Rect2::new(
        vec2((inner.x - origin.x) as f32, (inner.y - origin.y) as f32),
        vec2(size.width as f32, size.height as f32),
    ))
}

/// Elsewhere the whole window is safe, unless `RGE_SAFE_AREA_INSETS` is set to
/// `left,top,right,bottom` in pixels to try a phone's notch on a desktop.
#[cfg(not(target_os = "ios"))]
fn window_safe_area(_window: &Window) -> Option<Rect2> {
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    {
        let insets = std::env::var("RGE_SAFE_AREA_INSETS").ok()?;
        let v: Vec<f32> = insets
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .collect();
        let &[left, top, right, bottom] = v.as_slice() else {
            log::warn!("RGE_SAFE_AREA_INSETS should be left,top,right,bottom");
            return None;
        };
        let size = _window.inner_size();
        Some(Rect2::new(
            vec2(left, top),
            vec2(
                size.width as f32 - left - right,
                size.height as f32 - top - bottom,
            ),
        ))
    }
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    None
}

impl App {
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: RunError) {
        log::error!("{error}");
        self.error = Some(error);
        event_loop.exit();
    }

    /// Creates the window and starts creating the renderer.
    fn start(&mut self, event_loop: &ActiveEventLoop) -> Result<(), RunError> {
        let mut attributes = Window::default_attributes()
            .with_title(&self.config.title)
            .with_resizable(self.config.resizable);
        // In the browser a stretched game takes the canvas size from the page's
        // CSS (e.g. the whole browser window) instead of a fixed size. Phones and
        // tablets always use the whole screen (iOS would otherwise make the
        // window exactly the requested size).
        let mobile = cfg!(any(target_os = "ios", target_os = "android"));
        let fixed_size = !mobile
            && (!cfg!(target_arch = "wasm32")
                || self.config.content_scale.mode == StretchMode::Disabled);
        if fixed_size {
            attributes =
                attributes.with_inner_size(LogicalSize::new(self.config.width, self.config.height));
        }
        if let Some((width, height)) = self.config.min_size.filter(|_| !mobile) {
            attributes = attributes.with_min_inner_size(LogicalSize::new(width, height));
        }
        #[cfg(target_arch = "wasm32")]
        let attributes = web_attributes(attributes);
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .map_err(RunError::Window)?,
        );
        self.window = Some(window.clone());
        #[cfg(target_arch = "wasm32")]
        {
            self.web_text = web_text::WebText::new();
        }
        let size = surface_size(&window);
        let (width, height) = (size.width.max(1), size.height.max(1));

        #[cfg(not(target_arch = "wasm32"))]
        {
            let renderer = pollster::block_on(Renderer::new(window, width, height))
                .map_err(RunError::Renderer)?;
            self.finish_init(renderer);
        }
        #[cfg(target_arch = "wasm32")]
        {
            let pending = self.pending.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let result = Renderer::new(window.clone(), width, height).await;
                *pending.borrow_mut() = Some(result);
                window.request_redraw();
            });
        }
        Ok(())
    }

    /// Browser: picks up the renderer once its async creation has finished.
    #[cfg(target_arch = "wasm32")]
    fn poll_pending(&mut self, event_loop: &ActiveEventLoop) {
        let Some(result) = self.pending.borrow_mut().take() else {
            return;
        };
        match result {
            Ok(renderer) => self.finish_init(renderer),
            Err(e) => self.fail(event_loop, RunError::Renderer(e)),
        }
    }

    /// Runs the game's setup once a renderer exists.
    fn finish_init(&mut self, mut renderer: Renderer) {
        let Some(window) = self.window.clone() else {
            return;
        };
        // In the browser the canvas may have been resized while the renderer was
        // being created (those `Resized` events arrived before it existed).
        let size = surface_size(&window);
        renderer.resize(size.width, size.height);
        self.tree.set_content_scale(self.config.content_scale);
        self.tree.set_window_size(
            vec2(size.width as f32, size.height as f32),
            window.scale_factor() as f32,
        );
        self.tree.set_window_safe_area(window_safe_area(&window));
        // Phones and tablets: show touch controls from the start rather than
        // after the first touch.
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            self.tree.input.touchscreen_available = true;
        }

        // Browsers only allow audio after a user gesture, so start silent there
        // and open the real device on the first key or mouse press.
        #[cfg(target_arch = "wasm32")]
        let audio = audio::AudioBackend::silent();
        #[cfg(not(target_arch = "wasm32"))]
        let audio = audio::AudioBackend::new();
        self.audio = Some(audio);
        self.gamepads = Some(gamepad::Gamepads::new());
        #[cfg(target_arch = "wasm32")]
        {
            self.tree.input.touchscreen_available = web_sys::window()
                .map(|w| w.navigator().max_touch_points() > 0)
                .unwrap_or(false);
        }
        if let Some(setup) = self.setup.take() {
            setup(&mut self.tree);
        }
        self.tree.update_transforms();
        window.request_redraw();
        self.gfx = Some(Gfx { window, renderer });
    }

    /// Passes input on, or keeps it for its frame.
    fn input_event(&mut self, event: input_queue::Event) {
        if self.tree.input.use_accumulated_input {
            for waiting in self.queue.take_all() {
                waiting.apply(&mut self.tree);
            }
            event.apply(&mut self.tree);
        } else {
            self.queue.push(event);
        }
    }

    /// The window's close button.
    fn close(&mut self, event_loop: &ActiveEventLoop) {
        self.tree.request_close();
        if self.tree.is_quit_requested() {
            event_loop.exit();
        }
    }

    /// Called on user input; in the browser this unlocks audio.
    fn on_user_gesture(&mut self) {
        #[cfg(target_arch = "wasm32")]
        if let Some(old) = self.audio.as_mut().filter(|a| a.is_silent()) {
            // Start the loops that were waiting for a device.
            let held = old.take_held();
            self.tree.audio.requeue(held);
            self.audio = Some(audio::AudioBackend::new());
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        // Clamp so a stall (e.g. dragging the window) does not explode the simulation.
        let delta = self
            .last_frame
            .map(|t| (now - t).as_secs_f32())
            .unwrap_or(0.0)
            .min(0.25);
        self.last_frame = Some(now);

        for event in self.queue.take_frame() {
            event.apply(&mut self.tree);
        }
        if let Some(pads) = &mut self.gamepads {
            pads.poll(&mut self.tree.input);
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(web_text) = &self.web_text {
            web_text.drain(&mut self.tree.input);
        }
        let fixed = 1.0 / self.config.physics_fps.max(1) as f32;
        self.accumulator += delta;
        while self.accumulator >= fixed {
            self.tree.physics_step(fixed);
            self.accumulator -= fixed;
        }
        self.tree.process_step(delta);
        // Text the game copied goes to the system clipboard.
        if let Some(_text) = self.tree.take_clipboard_update() {
            #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
            if let Some(c) = system_clipboard(&mut self.clipboard)
                && let Err(e) = c.set_text(_text)
            {
                log::warn!("could not copy to the clipboard: {e}");
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(web_text) = &mut self.web_text {
            // What a browser copy or cut event takes.
            if let Some(text) = self.tree.take_copied_text_update() {
                web_text.set_selection(text);
            }
            use winit::platform::web::WindowExtWebSys;
            let canvas = self.window.as_ref().and_then(|w| w.canvas());
            let editing = self.tree.is_editing_text();
            if editing {
                web_text.set_keyboard_wanted(self.tree.wants_virtual_keyboard());
            }
            web_text.set_active(editing, canvas.as_ref());
        }
        // Phones show their on-screen keyboard while a text field is being edited.
        #[cfg(any(target_os = "android", target_os = "ios"))]
        if let Some(gfx) = &mut self.gfx {
            let want = self.tree.wants_virtual_keyboard();
            if want != self.soft_keyboard {
                gfx.window.set_ime_allowed(want);
                self.soft_keyboard = want;
            }
        }
        if let Some(audio) = &mut self.audio {
            audio.update(&mut self.tree);
        }

        if let Some((path, at)) = self.auto_screenshot.take() {
            if self.tree.time() >= at {
                self.tree.save_screenshot(path);
            } else {
                self.auto_screenshot = Some((path, at));
            }
        }
        self.screenshots
            .extend(self.tree.take_screenshot_requests());
        let list = self.tree.draw_list();
        let uploads = self.tree.textures.take_pending();
        if let Some(gfx) = &mut self.gfx {
            if let Some(title) = self.tree.take_window_title() {
                gfx.window.set_title(&title);
            }
            if !self.screenshots.is_empty() {
                gfx.renderer.capture_next_frame();
            }
            gfx.window.pre_present_notify();
            gfx.renderer.render(&list, uploads);
            self.tree.debug.set_draw_calls(gfx.renderer.draw_calls());
            self.tree.add_render_errors(gfx.renderer.take_errors());
            if let Some(image) = gfx.renderer.take_capture() {
                for path in self.screenshots.drain(..) {
                    match image.save_png(&path) {
                        Ok(()) => log::info!(
                            "saved a {}x{} screenshot to {}",
                            image.width,
                            image.height,
                            path.display()
                        ),
                        Err(e) => log::warn!("could not save {}: {e}", path.display()),
                    }
                }
            } else if cfg!(target_arch = "wasm32") && !self.screenshots.is_empty() {
                log::warn!("screenshots are not available in browsers");
                self.screenshots.clear();
            }
        }
        self.tree.input.end_frame();

        if self.tree.is_quit_requested() {
            event_loop.exit();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            if let Err(e) = self.start(event_loop) {
                self.fail(event_loop, e);
            }
            return;
        }
        // Coming back from `suspended` (Android): the native window was
        // destroyed, so give the renderer a new surface.
        let Some(gfx) = &mut self.gfx else { return };
        if gfx.renderer.is_suspended() {
            let size = surface_size(&gfx.window);
            if let Err(e) = gfx
                .renderer
                .resume(gfx.window.clone(), size.width, size.height)
            {
                self.fail(event_loop, RunError::Renderer(e));
                return;
            }
            self.tree.set_window_size(
                vec2(size.width as f32, size.height as f32),
                gfx.window.scale_factor() as f32,
            );
            // Do not simulate the time spent in the background.
            self.last_frame = None;
            gfx.window.request_redraw();
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(gfx) = &mut self.gfx {
            gfx.renderer.suspend();
        }
        self.queue.clear();
        self.tree.input.release_all();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        #[cfg(target_arch = "wasm32")]
        self.poll_pending(event_loop);
        use input_queue::Event;
        let Some(gfx) = &mut self.gfx else { return };
        match event {
            WindowEvent::CloseRequested => self.close(event_loop),
            WindowEvent::Resized(size) => {
                gfx.renderer.resize(size.width, size.height);
                self.tree.set_window_size(
                    vec2(size.width as f32, size.height as f32),
                    gfx.window.scale_factor() as f32,
                );
                self.tree
                    .set_window_safe_area(window_safe_area(&gfx.window));
            }
            WindowEvent::Focused(false) => self.input_event(Event::ReleaseAll),
            WindowEvent::ModifiersChanged(m) => self.modifiers = m.state(),
            WindowEvent::KeyboardInput { event, .. } => {
                let mut text = None;
                if event.state == ElementState::Pressed {
                    let (mods, tree) = (self.modifiers, &self.tree);
                    #[cfg(not(any(
                        target_arch = "wasm32",
                        target_os = "android",
                        target_os = "ios"
                    )))]
                    let clipboard = &mut self.clipboard;
                    let paste = || {
                        // The system clipboard, else what the game copied.
                        #[cfg(not(any(
                            target_arch = "wasm32",
                            target_os = "android",
                            target_os = "ios"
                        )))]
                        if let Some(text) =
                            system_clipboard(clipboard).and_then(|c| c.get_text().ok())
                        {
                            return text;
                        }
                        tree.clipboard_get().to_owned()
                    };
                    text = keymap::text_event(&event, mods, paste);
                }
                if event.repeat {
                    if text.is_some() {
                        self.input_event(Event::Key(text, None));
                    }
                    return;
                }
                #[cfg(target_os = "macos")]
                if !self.config.macos_menu
                    && self.modifiers.super_key()
                    && event.state == ElementState::Pressed
                    && matches!(&event.logical_key, winit::keyboard::Key::Character(c) if c == "q")
                {
                    return self.close(event_loop);
                }
                // Android's back button arrives as a logical key only.
                let back = event.logical_key
                    == winit::keyboard::Key::Named(winit::keyboard::NamedKey::BrowserBack);
                let key = keymap::map_key(event.physical_key).or(back.then_some(Key::Escape));
                let key = key.map(|k| (k, event.state == ElementState::Pressed));
                self.input_event(Event::Key(text, key));
                if event.state == ElementState::Pressed {
                    self.on_user_gesture();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => match delta {
                winit::event::MouseScrollDelta::LineDelta(x, y) => {
                    self.input_event(Event::Wheel(vec2(x, y)));
                }
                winit::event::MouseScrollDelta::PixelDelta(p) => {
                    let scale = gfx.window.scale_factor() as f32;
                    let pixels = vec2(p.x as f32, p.y as f32) / scale;
                    self.input_event(Event::WheelPixels(pixels));
                }
            },
            WindowEvent::CursorMoved { position, .. } => {
                self.input_event(Event::Moved(vec2(position.x as f32, position.y as f32)));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let Some(button) = keymap::map_mouse(button) {
                    let pressed = state == ElementState::Pressed;
                    self.input_event(Event::Button(button, pressed));
                }
                if state == ElementState::Pressed {
                    self.on_user_gesture();
                }
            }
            WindowEvent::Touch(touch) => {
                use winit::event::TouchPhase as P;
                let phase = match touch.phase {
                    P::Started => TouchPhase::Started,
                    P::Moved => TouchPhase::Moved,
                    P::Ended => TouchPhase::Ended,
                    P::Cancelled => TouchPhase::Cancelled,
                };
                let at = vec2(touch.location.x as f32, touch.location.y as f32);
                self.tree.touch_event(touch.id, phase, at);
                if phase == TouchPhase::Ended {
                    self.on_user_gesture();
                }
            }
            WindowEvent::RedrawRequested => self.frame(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_arch = "wasm32")]
        self.poll_pending(event_loop);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = event_loop;
        if let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
    }
}

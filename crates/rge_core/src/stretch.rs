//! Stretch modes: how a game designed for one resolution fills any window.
//!
//! This follows Godot's *Project Settings → Display → Window → Stretch*
//! (`Window::_update_viewport_size` in Godot's `scene/main/window.cpp`):
//!
//! * [`StretchMode::Disabled`]: one game unit is one (logical) window pixel;
//!   a bigger window shows more of the world.
//! * [`StretchMode::CanvasItems`]: the base size is scaled up to the window and
//!   drawn at the window's full resolution (crisp shapes and text).
//! * [`StretchMode::Viewport`]: the game is drawn into a texture of exactly the
//!   base size, which is then scaled to the window (true low-res pixel art).
//!
//! [`StretchAspect`] decides what happens when the window's aspect ratio differs
//! from the base size: black bars ([`Keep`](StretchAspect::Keep)), showing more
//! of the world ([`Expand`](StretchAspect::Expand), …) or distorting
//! ([`Ignore`](StretchAspect::Ignore)). [`ScaleMode::Integer`] restricts the
//! scale to whole numbers so pixel art stays sharp.

use glam::{UVec2, Vec2};

/// How the base size is mapped onto the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StretchMode {
    /// The viewport is the window size (divided by the scale factor).
    #[default]
    Disabled,
    /// Scale 2D content to the window, rendering at full window resolution.
    CanvasItems,
    /// Render at the base size, then scale the image to the window.
    Viewport,
}

/// What to do when the window's aspect ratio differs from the base size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StretchAspect {
    /// Stretch to fill the window; content gets distorted.
    Ignore,
    /// Keep the base size; add black bars (letterbox or pillarbox).
    #[default]
    Keep,
    /// Keep the width; taller windows show more world vertically.
    KeepWidth,
    /// Keep the height; wider windows show more world horizontally.
    KeepHeight,
    /// Never add bars; show more world in whichever direction the window grows.
    Expand,
}

/// Whether the content may be scaled by fractions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScaleMode {
    #[default]
    Fractional,
    /// Only whole-number scales (2×, 3×…), filling the rest with bars.
    Integer,
}

/// Stretch settings, the equivalent of Godot's `display/window/stretch/*`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContentScale {
    pub mode: StretchMode,
    pub aspect: StretchAspect,
    /// The resolution the game is designed for (Godot's viewport width/height).
    pub base_size: Vec2,
    /// Extra multiplier (Godot's `stretch/scale`): >1 makes everything bigger.
    pub factor: f32,
    pub scale_mode: ScaleMode,
}

impl Default for ContentScale {
    fn default() -> Self {
        Self {
            mode: StretchMode::Disabled,
            aspect: StretchAspect::Keep,
            base_size: Vec2::new(1280.0, 720.0),
            factor: 1.0,
            scale_mode: ScaleMode::Fractional,
        }
    }
}

impl ContentScale {
    /// Godot's recommendation for most 2D games: [`StretchMode::CanvasItems`]
    /// with [`StretchAspect::Expand`].
    pub fn canvas_items(width: f32, height: f32) -> Self {
        Self {
            mode: StretchMode::CanvasItems,
            aspect: StretchAspect::Expand,
            base_size: Vec2::new(width, height),
            ..Self::default()
        }
    }

    /// Godot's recommendation for pixel art: [`StretchMode::Viewport`],
    /// [`StretchAspect::Keep`] and [`ScaleMode::Integer`].
    pub fn pixel_art(width: f32, height: f32) -> Self {
        Self {
            mode: StretchMode::Viewport,
            aspect: StretchAspect::Keep,
            base_size: Vec2::new(width, height),
            scale_mode: ScaleMode::Integer,
            ..Self::default()
        }
    }

    pub fn with_aspect(mut self, aspect: StretchAspect) -> Self {
        self.aspect = aspect;
        self
    }

    pub fn with_scale_mode(mut self, scale_mode: ScaleMode) -> Self {
        self.scale_mode = scale_mode;
        self
    }

    pub fn with_factor(mut self, factor: f32) -> Self {
        self.factor = factor;
        self
    }

    /// Lays out the game inside a window of `window` physical pixels.
    /// `dpi_scale` is the OS scale factor (used by [`StretchMode::Disabled`]).
    pub fn compute(&self, window: Vec2, dpi_scale: f32) -> Stretch {
        let window = window.max(Vec2::ONE);
        let mut factor = if self.factor > 0.0 { self.factor } else { 1.0 };
        if self.scale_mode == ScaleMode::Integer {
            // Fractional factors would make pixels wobble.
            factor = factor.floor().max(1.0);
        }
        let full = Stretch {
            viewport: window / (dpi_scale.max(1e-4) * factor),
            screen_offset: Vec2::ZERO,
            screen_size: window,
            window,
            render_size: None,
        };
        let desired = self.base_size;
        if self.mode == StretchMode::Disabled || desired.x <= 0.0 || desired.y <= 0.0 {
            return full;
        }

        let viewport_aspect = desired.x / desired.y;
        let window_aspect = window.x / window.y;
        let (mut viewport, mut screen);
        if self.aspect == StretchAspect::Ignore
            || (viewport_aspect - window_aspect).abs() <= 1e-5 * viewport_aspect.abs().max(1.0)
        {
            viewport = desired;
            screen = window;
        } else if viewport_aspect < window_aspect {
            // The window is wider than the game.
            if matches!(
                self.aspect,
                StretchAspect::KeepHeight | StretchAspect::Expand
            ) {
                viewport = Vec2::new(desired.y * window_aspect, desired.y);
                screen = window;
            } else {
                viewport = desired;
                screen = Vec2::new(window.y * viewport_aspect, window.y);
            }
        } else if matches!(
            self.aspect,
            StretchAspect::KeepWidth | StretchAspect::Expand
        ) {
            // The window is taller than the game.
            viewport = Vec2::new(desired.x, desired.x / window_aspect);
            screen = window;
        } else {
            viewport = desired;
            screen = Vec2::new(window.x, window.x / viewport_aspect);
        }
        screen = screen.floor();
        viewport = viewport.floor().max(Vec2::ONE);

        if self.scale_mode == ScaleMode::Integer {
            let scale = (screen / viewport).floor();
            screen = viewport * scale.x.min(scale.y).max(1.0);
        }

        let mut margin = Vec2::ZERO;
        if screen.x < window.x {
            margin.x = ((window.x - screen.x) / 2.0).round();
        }
        if screen.y < window.y {
            margin.y = ((window.y - screen.y) / 2.0).round();
        }

        match self.mode {
            StretchMode::Disabled => full,
            StretchMode::CanvasItems => Stretch {
                viewport: viewport / factor,
                screen_offset: margin,
                screen_size: screen,
                window,
                render_size: None,
            },
            StretchMode::Viewport => {
                let size = (viewport / factor).floor().max(Vec2::ONE);
                Stretch {
                    viewport: size,
                    screen_offset: margin,
                    screen_size: screen,
                    window,
                    render_size: Some(size.as_uvec2()),
                }
            }
        }
    }
}

/// The result of [`ContentScale::compute`]: where the game's viewport lands in
/// the window. Window values are physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    /// Size of the game's viewport in game units (what scripts see as the screen).
    pub viewport: Vec2,
    /// Top-left of the drawn area inside the window (non-zero with black bars).
    pub screen_offset: Vec2,
    /// Size of the drawn area inside the window.
    pub screen_size: Vec2,
    /// The whole window.
    pub window: Vec2,
    /// [`StretchMode::Viewport`]: the size of the offscreen image the game is
    /// rendered into before it is scaled up.
    pub render_size: Option<UVec2>,
}

impl Stretch {
    /// Converts a window position (physical pixels) into viewport coordinates.
    pub fn window_to_viewport(&self, p: Vec2) -> Vec2 {
        (p - self.screen_offset) * self.viewport / self.screen_size.max(Vec2::ONE)
    }

    /// Converts viewport coordinates into a window position (physical pixels).
    pub fn viewport_to_window(&self, p: Vec2) -> Vec2 {
        p * self.screen_size / self.viewport.max(Vec2::ONE) + self.screen_offset
    }

    /// Whether parts of the window are outside the game (black bars).
    pub fn has_bars(&self) -> bool {
        self.screen_size != self.window
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn disabled_uses_the_window_and_dpi_scale() {
        let s = ContentScale::default().compute(v(2560.0, 1440.0), 2.0);
        assert_eq!(s.viewport, v(1280.0, 720.0));
        assert_eq!(
            (s.screen_offset, s.screen_size),
            (Vec2::ZERO, v(2560.0, 1440.0))
        );
        assert_eq!(s.window_to_viewport(v(200.0, 100.0)), v(100.0, 50.0));
        assert!(!s.has_bars());
    }

    #[test]
    fn keep_adds_pillarbox_or_letterbox() {
        let cs = ContentScale::canvas_items(640.0, 360.0).with_aspect(StretchAspect::Keep);
        // 4:3 window: bars top and bottom.
        let s = cs.compute(v(800.0, 600.0), 1.0);
        assert_eq!(s.viewport, v(640.0, 360.0));
        assert_eq!(s.screen_size, v(800.0, 450.0));
        assert_eq!(s.screen_offset, v(0.0, 75.0));
        assert_eq!(s.window_to_viewport(v(400.0, 300.0)), v(320.0, 180.0));
        // Ultra-wide window: bars left and right.
        let s = cs.compute(v(2560.0, 1080.0), 1.0);
        assert_eq!(s.screen_size, v(1920.0, 1080.0));
        assert_eq!(s.screen_offset, v(320.0, 0.0));
    }

    #[test]
    fn expand_and_keep_width_show_more_world() {
        let cs = ContentScale::canvas_items(1280.0, 720.0);
        let s = cs.compute(v(1280.0, 1024.0), 1.0);
        assert_eq!(s.viewport, v(1280.0, 1024.0));
        assert!(!s.has_bars());
        let s = cs.compute(v(2560.0, 1080.0), 1.0);
        assert_eq!(s.viewport, v(1706.0, 720.0));

        let width = cs.with_aspect(StretchAspect::KeepWidth);
        // Wider window: keep width => pillarbox.
        let s = width.compute(v(2560.0, 1080.0), 1.0);
        assert_eq!(s.viewport, v(1280.0, 720.0));
        assert!(s.has_bars());
        // Taller (phone held upright): more world below.
        let s = width.compute(v(1080.0, 2340.0), 1.0);
        assert_eq!(s.viewport, v(1280.0, 2773.0));
    }

    #[test]
    fn ignore_distorts() {
        let s = ContentScale::canvas_items(640.0, 360.0)
            .with_aspect(StretchAspect::Ignore)
            .compute(v(640.0, 640.0), 1.0);
        assert_eq!(s.viewport, v(640.0, 360.0));
        assert_eq!(s.screen_size, v(640.0, 640.0));
        assert_eq!(s.window_to_viewport(v(320.0, 320.0)), v(320.0, 180.0));
    }

    #[test]
    fn integer_scaling_example_from_the_godot_docs() {
        // "a 640×360 viewport in a 1366×768 window becomes 1280×720 at 2×"
        let s = ContentScale::pixel_art(640.0, 360.0).compute(v(1366.0, 768.0), 1.0);
        assert_eq!(s.viewport, v(640.0, 360.0));
        assert_eq!(s.render_size, Some(UVec2::new(640, 360)));
        assert_eq!(s.screen_size, v(1280.0, 720.0));
        assert_eq!(s.screen_offset, v(43.0, 24.0));
        // Too small a window still shows the game at 1×.
        let s = ContentScale::pixel_art(640.0, 360.0).compute(v(500.0, 300.0), 1.0);
        assert_eq!(s.screen_size, v(640.0, 360.0));
    }

    #[test]
    fn factor_zooms_in() {
        let s = ContentScale::canvas_items(1280.0, 720.0)
            .with_factor(2.0)
            .compute(v(1280.0, 720.0), 1.0);
        assert_eq!(s.viewport, v(640.0, 360.0));
        let s = ContentScale::pixel_art(640.0, 360.0)
            .with_factor(1.5) // floored to 1 in integer mode
            .compute(v(1280.0, 720.0), 1.0);
        assert_eq!(s.viewport, v(640.0, 360.0));
        let s = ContentScale {
            mode: StretchMode::Viewport,
            ..ContentScale::canvas_items(1280.0, 720.0)
        }
        .with_factor(2.0)
        .compute(v(1280.0, 720.0), 1.0);
        assert_eq!(s.render_size, Some(UVec2::new(640, 360)));
    }
}

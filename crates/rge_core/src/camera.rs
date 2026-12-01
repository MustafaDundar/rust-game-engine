//! Camera2D behaviour: limits, position smoothing, drag margins, offset and shake.
//!
//! The update order and formulas follow Godot's `scene/2d/camera_2d.cpp`:
//! drag margins first, then limits (before smoothing if `limit_smoothed`),
//! then smoothing with factor `position_smoothing_speed * delta`.

use glam::Vec2;

/// State of a [`crate::NodeKind::Camera2D`]. Defaults match Godot.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    /// Only the first `current` camera in tree order is used.
    pub current: bool,
    /// Greater than 1 zooms in.
    pub zoom: Vec2,
    /// Shifts the view without moving the node (look-ahead, manual shake...).
    /// The offset may go past the limits, like in Godot.
    pub offset: Vec2,
    pub limit_left: f32,
    pub limit_top: f32,
    pub limit_right: f32,
    pub limit_bottom: f32,
    /// If true, the camera slows down smoothly at the limits instead of stopping hard.
    pub limit_smoothed: bool,
    pub position_smoothing_enabled: bool,
    /// Higher is snappier. Godot's default is 5.
    pub position_smoothing_speed: f32,
    /// If true, the camera only moves horizontally once the target leaves the drag margins.
    pub drag_horizontal_enabled: bool,
    pub drag_vertical_enabled: bool,
    /// Margins as a fraction of half the screen: left, top, right, bottom.
    pub drag_margins: [f32; 4],
    /// Runtime state managed by the engine.
    pub state: CameraState,
}

/// Internal state of a [`Camera`] (position history, smoothing, shake).
#[derive(Clone, Debug, PartialEq)]
pub struct CameraState {
    camera_pos: Option<Vec2>,
    smoothed: Vec2,
    screen_center: Option<Vec2>,
    shake_strength: f32,
    shake_time: f32,
    shake_duration: f32,
    shake_seed: u32,
}

impl Default for CameraState {
    fn default() -> Self {
        Self {
            camera_pos: None,
            smoothed: Vec2::ZERO,
            screen_center: None,
            shake_strength: 0.0,
            shake_time: 0.0,
            shake_duration: 0.0,
            shake_seed: 1,
        }
    }
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            current: true,
            zoom: Vec2::ONE,
            offset: Vec2::ZERO,
            limit_left: -10_000_000.0,
            limit_top: -10_000_000.0,
            limit_right: 10_000_000.0,
            limit_bottom: 10_000_000.0,
            limit_smoothed: false,
            position_smoothing_enabled: false,
            position_smoothing_speed: 5.0,
            drag_horizontal_enabled: false,
            drag_vertical_enabled: false,
            drag_margins: [0.2; 4],
            state: CameraState::default(),
        }
    }
}

impl Camera {
    /// Sets all four limits at once (world coordinates).
    pub fn set_limits(&mut self, left: f32, top: f32, right: f32, bottom: f32) {
        self.limit_left = left;
        self.limit_top = top;
        self.limit_right = right;
        self.limit_bottom = bottom;
    }

    /// Shakes the view by up to `strength` pixels, fading out over `duration` seconds.
    pub fn shake(&mut self, strength: f32, duration: f32) {
        // A stronger shake replaces a weaker one; a weaker one does not cut a strong one short.
        if strength >= self.current_shake() {
            self.state.shake_strength = strength;
            self.state.shake_time = duration.max(0.0);
            self.state.shake_duration = duration.max(1e-4);
        }
    }

    fn current_shake(&self) -> f32 {
        if self.state.shake_time <= 0.0 {
            0.0
        } else {
            self.state.shake_strength * self.state.shake_time / self.state.shake_duration
        }
    }

    /// Jumps straight to the target on the next update (Godot's `reset_smoothing`).
    pub fn reset_smoothing(&mut self) {
        self.state.camera_pos = None;
    }

    /// World position at the center of the screen after the last update.
    pub fn screen_center(&self) -> Option<Vec2> {
        self.state.screen_center
    }

    fn limit(&self, pos: Vec2, view: Vec2) -> Vec2 {
        let half = view * 0.5;
        let axis = |p: f32, lo: f32, hi: f32, size: f32, half: f32| {
            if lo > hi - size {
                // The limits are smaller than the screen: center between them.
                (lo + hi) * 0.5
            } else {
                p.clamp(lo + half, hi - half)
            }
        };
        Vec2::new(
            axis(pos.x, self.limit_left, self.limit_right, view.x, half.x),
            axis(pos.y, self.limit_top, self.limit_bottom, view.y, half.y),
        )
    }

    /// Moves the view toward `target` (the camera node's global position).
    pub(crate) fn update(&mut self, target: Vec2, viewport: Vec2, delta: f32) {
        let view = viewport / self.zoom.max(Vec2::splat(1e-4));
        let mut cam = match self.state.camera_pos {
            None => {
                let start = self.limit(target, view);
                self.state.smoothed = start;
                target
            }
            Some(prev) => prev,
        };

        let [ml, mt, mr, mb] = self.drag_margins;
        if self.drag_horizontal_enabled {
            cam.x = cam.x.min(target.x + view.x * 0.5 * ml);
            cam.x = cam.x.max(target.x - view.x * 0.5 * mr);
        } else {
            cam.x = target.x;
        }
        if self.drag_vertical_enabled {
            cam.y = cam.y.min(target.y + view.y * 0.5 * mt);
            cam.y = cam.y.max(target.y - view.y * 0.5 * mb);
        } else {
            cam.y = target.y;
        }
        let first = self.state.camera_pos.is_none();
        self.state.camera_pos = Some(cam);

        let goal = if self.limit_smoothed {
            self.limit(cam, view)
        } else {
            cam
        };
        if self.position_smoothing_enabled && !first {
            let c = (self.position_smoothing_speed * delta).clamp(0.0, 1.0);
            self.state.smoothed += (goal - self.state.smoothed) * c;
        } else {
            self.state.smoothed = goal;
        }
        let center = if self.limit_smoothed {
            self.state.smoothed
        } else {
            self.limit(self.state.smoothed, view)
        };

        let mut shake = Vec2::ZERO;
        let amount = self.current_shake();
        if amount > 0.0 {
            // Cheap hash noise; changes every frame.
            self.state.shake_seed = self
                .state
                .shake_seed
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            let a =
                (self.state.shake_seed >> 8) as f32 / (1u32 << 24) as f32 * std::f32::consts::TAU;
            shake = Vec2::from_angle(a) * amount;
            self.state.shake_time -= delta;
        }
        self.state.screen_center = Some(center + self.offset + shake);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Vec2 = Vec2::new(800.0, 600.0);

    #[test]
    fn follows_without_smoothing() {
        let mut c = Camera::default();
        c.update(Vec2::new(100.0, 50.0), VIEW, 0.016);
        assert_eq!(c.screen_center(), Some(Vec2::new(100.0, 50.0)));
    }

    #[test]
    fn limits_clamp_the_view_and_center_small_levels() {
        let mut c = Camera::default();
        c.set_limits(0.0, 0.0, 2000.0, 400.0);
        c.update(Vec2::new(50.0, 50.0), VIEW, 0.016);
        // x: left edge at 0 -> center 400. y: level shorter than the view -> centered at 200.
        assert_eq!(c.screen_center(), Some(Vec2::new(400.0, 200.0)));
        c.update(Vec2::new(5000.0, 50.0), VIEW, 0.016);
        assert_eq!(c.screen_center().unwrap().x, 1600.0);
    }

    #[test]
    fn smoothing_approaches_the_target_like_godot() {
        let mut c = Camera {
            position_smoothing_enabled: true,
            ..Default::default()
        };
        c.update(Vec2::ZERO, VIEW, 0.1); // first update snaps
        c.update(Vec2::new(100.0, 0.0), VIEW, 0.1);
        // c = speed * delta = 0.5 -> halfway.
        assert!((c.screen_center().unwrap().x - 50.0).abs() < 1e-4);
        for _ in 0..50 {
            c.update(Vec2::new(100.0, 0.0), VIEW, 0.1);
        }
        assert!((c.screen_center().unwrap().x - 100.0).abs() < 1e-3);
    }

    #[test]
    fn drag_margins_let_the_target_move_inside_without_moving_the_camera() {
        let mut c = Camera {
            drag_horizontal_enabled: true,
            ..Default::default()
        };
        c.update(Vec2::ZERO, VIEW, 0.016);
        // Margin = 0.2 * 400 = 80px each side.
        c.update(Vec2::new(60.0, 0.0), VIEW, 0.016);
        assert_eq!(c.screen_center().unwrap().x, 0.0);
        c.update(Vec2::new(100.0, 0.0), VIEW, 0.016);
        assert_eq!(c.screen_center().unwrap().x, 20.0);
    }

    #[test]
    fn shake_fades_out() {
        let mut c = Camera::default();
        c.update(Vec2::ZERO, VIEW, 0.016);
        c.shake(10.0, 0.5);
        c.update(Vec2::ZERO, VIEW, 0.016);
        let d = c.screen_center().unwrap().length();
        assert!(d > 5.0 && d <= 10.0, "{d}");
        for _ in 0..40 {
            c.update(Vec2::ZERO, VIEW, 0.016);
        }
        assert_eq!(c.screen_center(), Some(Vec2::ZERO));
    }
}

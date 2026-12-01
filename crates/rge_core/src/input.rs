use std::collections::{HashMap, HashSet};

use glam::Vec2;

/// Keyboard keys known to the engine (layout-independent physical keys).
#[rustfmt::skip]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9,
    Left, Right, Up, Down,
    Space, Enter, Escape, Tab, Backspace,
    LeftShift, RightShift, LeftCtrl, RightCtrl, LeftAlt, RightAlt,
    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Gamepad buttons, named by position (Xbox A = `South`, PlayStation ✕ = `South`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GamepadButton {
    South,
    East,
    West,
    North,
    LeftBumper,
    RightBumper,
    LeftTrigger,
    RightTrigger,
    Select,
    Start,
    LeftStick,
    RightStick,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
}

/// Analog gamepad axes. Values are in `-1.0..=1.0`; like the rest of the
/// engine, +Y points **down**.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GamepadAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
}

/// One direction of an axis, so it can be bound to an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AxisDirection {
    Negative,
    Positive,
}

/// Something that can trigger an input action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputEvent {
    Key(Key),
    Mouse(MouseButton),
    GamepadButton(GamepadButton),
    GamepadAxis(GamepadAxis, AxisDirection),
}

impl From<GamepadButton> for InputEvent {
    fn from(b: GamepadButton) -> Self {
        InputEvent::GamepadButton(b)
    }
}

impl From<(GamepadAxis, AxisDirection)> for InputEvent {
    fn from((a, d): (GamepadAxis, AxisDirection)) -> Self {
        InputEvent::GamepadAxis(a, d)
    }
}

impl From<Key> for InputEvent {
    fn from(k: Key) -> Self {
        InputEvent::Key(k)
    }
}

impl From<MouseButton> for InputEvent {
    fn from(b: MouseButton) -> Self {
        InputEvent::Mouse(b)
    }
}

/// Input state plus a Godot-style action map.
///
/// The default map contains `ui_left`, `ui_right`, `ui_up`, `ui_down`
/// (arrows and WASD), `ui_accept` (Enter/Space) and `ui_cancel` (Escape).
#[derive(Debug)]
pub struct Input {
    down: HashSet<InputEvent>,
    just_pressed: HashSet<InputEvent>,
    just_released: HashSet<InputEvent>,
    // Kept separately for physics ticks, like Godot: a press is seen by the next
    // rendered frame *and* by the next physics tick, even when frames run faster
    // than physics (e.g. 144 Hz screen, 60 Hz physics).
    physics_just_pressed: HashSet<InputEvent>,
    physics_just_released: HashSet<InputEvent>,
    pub(crate) in_physics: bool,
    actions: HashMap<String, Vec<InputEvent>>,
    mouse_position: Vec2,
    axes: HashMap<GamepadAxis, f32>,
    /// Axis values below this are treated as 0 (stick drift).
    pub deadzone: f32,
}

impl Default for Input {
    fn default() -> Self {
        let mut input = Self {
            down: HashSet::new(),
            just_pressed: HashSet::new(),
            just_released: HashSet::new(),
            physics_just_pressed: HashSet::new(),
            physics_just_released: HashSet::new(),
            in_physics: false,
            actions: HashMap::new(),
            mouse_position: Vec2::ZERO,
            axes: HashMap::new(),
            deadzone: 0.2,
        };
        use AxisDirection::{Negative, Positive};
        use GamepadAxis::{LeftX, LeftY};
        let both = |keys: [Key; 2],
                    pad: GamepadButton,
                    axis: (GamepadAxis, AxisDirection)|
         -> [InputEvent; 4] {
            [keys[0].into(), keys[1].into(), pad.into(), axis.into()]
        };
        input.add_action(
            "ui_left",
            both(
                [Key::Left, Key::A],
                GamepadButton::DPadLeft,
                (LeftX, Negative),
            ),
        );
        input.add_action(
            "ui_right",
            both(
                [Key::Right, Key::D],
                GamepadButton::DPadRight,
                (LeftX, Positive),
            ),
        );
        input.add_action(
            "ui_up",
            both([Key::Up, Key::W], GamepadButton::DPadUp, (LeftY, Negative)),
        );
        input.add_action(
            "ui_down",
            both(
                [Key::Down, Key::S],
                GamepadButton::DPadDown,
                (LeftY, Positive),
            ),
        );
        input.add_action(
            "ui_accept",
            [
                Key::Enter.into(),
                Key::Space.into(),
                InputEvent::from(GamepadButton::South),
            ],
        );
        input.add_action(
            "ui_cancel",
            [InputEvent::from(Key::Escape), GamepadButton::East.into()],
        );
        input
    }
}

impl Input {
    /// Adds (or extends) an action with the given triggers.
    pub fn add_action<E: Into<InputEvent>>(
        &mut self,
        name: &str,
        events: impl IntoIterator<Item = E>,
    ) {
        let entry = self.actions.entry(name.to_owned()).or_default();
        for e in events {
            let e = e.into();
            if !entry.contains(&e) {
                entry.push(e);
            }
        }
    }

    pub fn erase_action(&mut self, name: &str) {
        self.actions.remove(name);
    }

    pub fn has_action(&self, name: &str) -> bool {
        self.actions.contains_key(name)
    }

    fn action_matches(&self, name: &str, set: &HashSet<InputEvent>) -> bool {
        match self.actions.get(name) {
            Some(events) => events.iter().any(|e| set.contains(e)),
            None => {
                log::warn!("unknown input action '{name}'");
                false
            }
        }
    }

    pub fn is_action_pressed(&self, name: &str) -> bool {
        self.action_matches(name, &self.down)
    }

    /// How strongly an action is pressed, from 0 to 1. Buttons and keys give 0 or 1,
    /// stick directions give their analog value (after the dead zone).
    pub fn get_action_strength(&self, name: &str) -> f32 {
        let Some(events) = self.actions.get(name) else {
            log::warn!("unknown input action '{name}'");
            return 0.0;
        };
        events
            .iter()
            .map(|e| match e {
                InputEvent::GamepadAxis(axis, dir) => {
                    let v = self.axis(*axis);
                    match dir {
                        AxisDirection::Negative => (-v).max(0.0),
                        AxisDirection::Positive => v.max(0.0),
                    }
                }
                other => {
                    if self.down.contains(other) {
                        1.0
                    } else {
                        0.0
                    }
                }
            })
            .fold(0.0, f32::max)
    }

    fn pressed_set(&self) -> &HashSet<InputEvent> {
        if self.in_physics {
            &self.physics_just_pressed
        } else {
            &self.just_pressed
        }
    }

    fn released_set(&self) -> &HashSet<InputEvent> {
        if self.in_physics {
            &self.physics_just_released
        } else {
            &self.just_released
        }
    }

    /// True on the first frame (in `process`) or the first physics tick (in
    /// `physics_process`) after the action was pressed. A quick tap that is pressed
    /// and released between two ticks still counts.
    pub fn is_action_just_pressed(&self, name: &str) -> bool {
        self.action_matches(name, self.pressed_set())
    }

    pub fn is_action_just_released(&self, name: &str) -> bool {
        self.action_matches(name, self.released_set())
    }

    /// `strength(positive) - strength(negative)`: -1..1, analog with a stick.
    pub fn get_axis(&self, negative: &str, positive: &str) -> f32 {
        self.get_action_strength(positive) - self.get_action_strength(negative)
    }

    /// A direction from four actions, like Godot's `Input.get_vector`: length at most 1,
    /// so diagonals on a keyboard are not faster and sticks stay analog.
    pub fn get_vector(&self, left: &str, right: &str, up: &str, down: &str) -> Vec2 {
        Vec2::new(self.get_axis(left, right), self.get_axis(up, down)).clamp_length_max(1.0)
    }

    /// Current value of a gamepad axis after the dead zone, in -1..1 (+Y is down).
    pub fn axis(&self, axis: GamepadAxis) -> f32 {
        let raw = self.axes.get(&axis).copied().unwrap_or(0.0);
        let dz = self.deadzone.clamp(0.0, 0.99);
        if raw.abs() <= dz {
            0.0
        } else {
            raw.signum() * ((raw.abs() - dz) / (1.0 - dz)).min(1.0)
        }
    }

    pub fn is_gamepad_button_pressed(&self, button: GamepadButton) -> bool {
        self.down.contains(&InputEvent::GamepadButton(button))
    }

    pub fn is_key_pressed(&self, key: Key) -> bool {
        self.down.contains(&InputEvent::Key(key))
    }

    pub fn is_mouse_button_just_pressed(&self, button: MouseButton) -> bool {
        self.pressed_set().contains(&InputEvent::Mouse(button))
    }

    pub fn is_mouse_button_just_released(&self, button: MouseButton) -> bool {
        self.released_set().contains(&InputEvent::Mouse(button))
    }

    pub fn is_key_just_pressed(&self, key: Key) -> bool {
        self.pressed_set().contains(&InputEvent::Key(key))
    }

    pub fn is_mouse_button_pressed(&self, button: MouseButton) -> bool {
        self.down.contains(&InputEvent::Mouse(button))
    }

    /// Mouse position in window coordinates (logical pixels, origin top-left).
    pub fn mouse_position(&self) -> Vec2 {
        self.mouse_position
    }

    // ----- called by the platform layer -----

    pub fn press(&mut self, event: impl Into<InputEvent>) {
        let event = event.into();
        if self.down.insert(event) {
            self.just_pressed.insert(event);
            self.physics_just_pressed.insert(event);
        }
    }

    pub fn release(&mut self, event: impl Into<InputEvent>) {
        let event = event.into();
        if self.down.remove(&event) {
            self.just_released.insert(event);
            self.physics_just_released.insert(event);
        }
    }

    pub fn set_mouse_position(&mut self, pos: Vec2) {
        self.mouse_position = pos;
    }

    /// Sets a gamepad axis (raw, before the dead zone). Pushing a stick past half
    /// way also "presses" that direction, so `is_action_just_pressed` works with sticks.
    pub fn set_axis(&mut self, axis: GamepadAxis, value: f32) {
        let value = value.clamp(-1.0, 1.0);
        self.axes.insert(axis, value);
        for (dir, active) in [
            (AxisDirection::Negative, value < -0.5),
            (AxisDirection::Positive, value > 0.5),
        ] {
            let event = InputEvent::GamepadAxis(axis, dir);
            if active {
                self.press(event);
            } else {
                self.release(event);
            }
        }
    }

    /// Releases everything, e.g. when the window loses focus.
    pub fn release_all(&mut self) {
        for e in self.down.drain() {
            self.just_released.insert(e);
            self.physics_just_released.insert(e);
        }
        self.axes.clear();
    }

    /// Clears the "just pressed/released" state. Call once at the end of every frame.
    pub fn end_frame(&mut self) {
        self.just_pressed.clear();
        self.just_released.clear();
    }

    /// Clears the physics-tick "just pressed/released" state. Called by the scene
    /// tree after every physics step.
    pub fn end_physics_step(&mut self) {
        self.physics_just_pressed.clear();
        self.physics_just_released.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_and_just_pressed() {
        let mut input = Input::default();
        input.add_action("jump", [Key::Space]);
        input.press(Key::Space);
        assert!(input.is_action_pressed("jump"));
        assert!(input.is_action_just_pressed("jump"));
        input.end_frame();
        assert!(input.is_action_pressed("jump"));
        assert!(!input.is_action_just_pressed("jump"));
        input.release(Key::Space);
        assert!(input.is_action_just_released("jump"));
    }

    #[test]
    fn gamepad_sticks_are_analog_with_a_deadzone() {
        let mut input = Input::default();
        input.set_axis(GamepadAxis::LeftX, 0.1);
        assert_eq!(
            input.get_axis("ui_left", "ui_right"),
            0.0,
            "inside the dead zone"
        );
        input.set_axis(GamepadAxis::LeftX, 0.6);
        assert!(
            (input.get_axis("ui_left", "ui_right") - 0.5).abs() < 1e-5,
            "rescaled past the dead zone"
        );
        assert!(
            input.is_action_just_pressed("ui_right"),
            "past half way counts as a press"
        );
        input.end_frame();
        input.set_axis(GamepadAxis::LeftX, -1.0);
        assert_eq!(input.get_axis("ui_left", "ui_right"), -1.0);
        assert!(
            input.is_action_just_released("ui_right") && input.is_action_just_pressed("ui_left")
        );
        // Diagonal stick: length capped at 1.
        input.set_axis(GamepadAxis::LeftY, 1.0);
        let v = input.get_vector("ui_left", "ui_right", "ui_up", "ui_down");
        assert!((v.length() - 1.0).abs() < 1e-5 && v.y > 0.0);
    }

    #[test]
    fn gamepad_buttons_trigger_default_actions() {
        let mut input = Input::default();
        input.press(GamepadButton::South);
        assert!(input.is_action_just_pressed("ui_accept"));
        input.press(GamepadButton::DPadLeft);
        assert_eq!(input.get_axis("ui_left", "ui_right"), -1.0);
        assert!(input.is_gamepad_button_pressed(GamepadButton::South));
    }

    #[test]
    fn vector_is_normalized() {
        let mut input = Input::default();
        input.press(Key::D);
        input.press(Key::Down);
        let v = input.get_vector("ui_left", "ui_right", "ui_up", "ui_down");
        assert!((v.length() - 1.0).abs() < 1e-6);
        assert!(v.x > 0.0 && v.y > 0.0);
    }
}

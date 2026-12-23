use std::collections::{HashMap, HashSet};

use glam::Vec2;

/// Keyboard keys known to the engine (layout-independent physical keys).
#[rustfmt::skip]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9,
    Left, Right, Up, Down,
    Space, Enter, Escape, Tab, Backspace, Delete, Home, End,
    LeftShift, RightShift, LeftCtrl, RightCtrl, LeftAlt, RightAlt,
    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
}

/// What was typed this frame, for text fields: characters (from the keyboard
/// layout, the soft keyboard or an input method) and editing keys, including
/// key repeats.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextEvent {
    Text(String),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    /// Only for multi-line fields, like the next six.
    Up,
    Down,
    PageUp,
    PageDown,
    Tab,
    /// Ctrl+Z, and Ctrl+Shift+Z or Ctrl+Y.
    Undo,
    Redo,
    Enter,
    Escape,
    /// Ctrl+Backspace / Ctrl+Delete.
    DeleteWordLeft,
    DeleteWordRight,
    /// Ctrl+Home / Ctrl+End.
    DocumentStart,
    DocumentEnd,
    /// Ctrl+Left / Ctrl+Right: to the previous / next word.
    WordLeft,
    WordRight,
    /// Shift+arrows, Shift+Home / End and Ctrl+Shift+arrows: move the caret
    /// and extend the selection.
    SelectLeft,
    SelectRight,
    SelectHome,
    SelectEnd,
    SelectWordLeft,
    SelectWordRight,
    SelectUp,
    SelectDown,
    SelectPageUp,
    SelectPageDown,
    SelectDocumentStart,
    SelectDocumentEnd,
    /// Ctrl+A.
    SelectAll,
    /// Ctrl+C: the selection goes to the clipboard.
    Copy,
    /// Ctrl+X.
    Cut,
    /// Ctrl+V with the clipboard's text (the platform reads the clipboard).
    Paste(String),
    /// Ctrl (Cmd on macOS) with another letter or digit, for shortcuts of the
    /// app such as Ctrl+S; text fields ignore it. Unlike [`Key`], `key` is what
    /// the keyboard layout has there (in lower case), except where that is no
    /// Latin letter. Key repeats are left out.
    Shortcut {
        key: char,
        shift: bool,
    },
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
    /// An action pressed directly with [`Input::action_press`] (e.g. by a
    /// `TouchScreenButton`); the number identifies the action.
    Action(u32),
}

/// Phase of a finger on a touch screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    Started,
    Moved,
    Ended,
    /// The OS took the touch away (e.g. a system gesture); handled like `Ended`.
    Cancelled,
}

/// A finger on the screen, in viewport coordinates (like the mouse position).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchPoint {
    /// Stays the same while the finger is down (Godot's touch `index`).
    pub id: u64,
    pub position: Vec2,
    /// Where the finger first touched.
    pub start_position: Vec2,
    /// Position at the end of the previous frame (`position - previous` is the drag).
    pub previous_position: Vec2,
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
    touches: Vec<TouchPoint>,
    touches_started: Vec<u64>,
    touches_ended: Vec<TouchPoint>,
    action_ids: HashMap<String, u32>,
    action_strengths: HashMap<u32, f32>,
    /// The first finger also acts as the left mouse button, so mouse-driven UI
    /// (`Button`) works on phones. On by default, like Godot's
    /// `input_devices/pointing/emulate_mouse_from_touch`.
    pub emulate_mouse_from_touch: bool,
    /// The left mouse button also acts as a finger, for testing touch controls
    /// on a desktop. Off by default (Godot's `emulate_touch_from_mouse`).
    pub emulate_touch_from_mouse: bool,
    /// Whether a frame gets all input since the last one at once. Tools can turn
    /// it off: the mouse is then where it was when a button went down or up, and
    /// what came later waits for the next frame, so that a press followed by a
    /// quick move does not land elsewhere. Desktops and browsers. (Named after
    /// Godot's `use_accumulated_input`.)
    pub use_accumulated_input: bool,
    /// Whether this device has a touch screen. Set by the platform layer and
    /// whenever a real touch arrives; touch controls set to
    /// `TouchVisibility::TouchscreenOnly` only show when it is true.
    pub touchscreen_available: bool,
    text_events: Vec<TextEvent>,
    /// Mouse wheel this frame, in notches (+y: away from the user, scrolls up).
    wheel: Vec2,
    /// Precise scrolling (touchpads) this frame, in pixels.
    wheel_pixels: Vec2,
    /// True while a text field is being edited: keyboard keys then type text
    /// instead of triggering actions (gamepad and touch still work).
    pub(crate) keyboard_captured: bool,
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
            touches: Vec::new(),
            touches_started: Vec::new(),
            touches_ended: Vec::new(),
            action_ids: HashMap::new(),
            action_strengths: HashMap::new(),
            emulate_mouse_from_touch: true,
            emulate_touch_from_mouse: false,
            use_accumulated_input: true,
            touchscreen_available: false,
            text_events: Vec::new(),
            wheel: Vec2::ZERO,
            wheel_pixels: Vec2::ZERO,
            keyboard_captured: false,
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

    /// Whether `e` currently counts toward actions (keys don't while typing).
    fn counts(&self, e: &InputEvent) -> bool {
        !(self.keyboard_captured && matches!(e, InputEvent::Key(_)))
    }

    fn action_matches(&self, name: &str, set: &HashSet<InputEvent>) -> bool {
        let direct = self
            .action_ids
            .get(name)
            .is_some_and(|id| set.contains(&InputEvent::Action(*id)));
        match self.actions.get(name) {
            Some(events) => direct || events.iter().any(|e| self.counts(e) && set.contains(e)),
            None if direct => true,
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
        let direct = self
            .action_ids
            .get(name)
            .and_then(|id| self.action_strengths.get(id))
            .copied()
            .unwrap_or(0.0);
        let Some(events) = self.actions.get(name) else {
            if direct == 0.0 && !self.action_ids.contains_key(name) {
                log::warn!("unknown input action '{name}'");
            }
            return direct;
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
                    if self.counts(other) && self.down.contains(other) {
                        1.0
                    } else {
                        0.0
                    }
                }
            })
            .fold(direct, f32::max)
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

    pub fn is_key_just_released(&self, key: Key) -> bool {
        self.released_set().contains(&InputEvent::Key(key))
    }

    pub fn is_mouse_button_pressed(&self, button: MouseButton) -> bool {
        self.down.contains(&InputEvent::Mouse(button))
    }

    /// Mouse position in window coordinates (logical pixels, origin top-left).
    pub fn mouse_position(&self) -> Vec2 {
        self.mouse_position
    }

    /// Fingers currently on the screen, oldest first.
    pub fn touches(&self) -> &[TouchPoint] {
        &self.touches
    }

    pub fn touch(&self, id: u64) -> Option<&TouchPoint> {
        self.touches.iter().find(|t| t.id == id)
    }

    /// Fingers that touched down this frame.
    pub fn just_started_touches(&self) -> impl Iterator<Item = &TouchPoint> {
        self.touches
            .iter()
            .filter(|t| self.touches_started.contains(&t.id))
    }

    /// Fingers lifted this frame, with their last position.
    pub fn just_ended_touches(&self) -> &[TouchPoint] {
        &self.touches_ended
    }

    /// Presses an action from code, like Godot's `Input.action_press`.
    /// `strength` (0..1) is what `get_action_strength` / `get_vector` report.
    pub fn action_press(&mut self, name: &str, strength: f32) {
        let next = self.action_ids.len() as u32;
        let id = *self.action_ids.entry(name.to_owned()).or_insert(next);
        self.action_strengths.insert(id, strength.clamp(0.0, 1.0));
        self.press(InputEvent::Action(id));
    }

    /// Releases an action pressed with [`Self::action_press`].
    pub fn action_release(&mut self, name: &str) {
        if let Some(&id) = self.action_ids.get(name) {
            self.action_strengths.remove(&id);
            self.release(InputEvent::Action(id));
        }
    }

    // ----- called by the platform layer -----

    /// A finger touched down at `position` (viewport coordinates). Most games
    /// get this through [`crate::SceneTree::touch_event`], which also emulates
    /// the mouse.
    pub fn touch_start(&mut self, id: u64, position: Vec2) {
        self.touches.retain(|t| t.id != id);
        self.touches.push(TouchPoint {
            id,
            position,
            start_position: position,
            previous_position: position,
        });
        self.touches_started.push(id);
    }

    pub fn touch_move(&mut self, id: u64, position: Vec2) {
        if let Some(t) = self.touches.iter_mut().find(|t| t.id == id) {
            t.position = position;
        }
    }

    pub fn touch_end(&mut self, id: u64, position: Vec2) {
        if let Some(i) = self.touches.iter().position(|t| t.id == id) {
            let mut t = self.touches.remove(i);
            t.position = position;
            self.touches_ended.push(t);
        }
    }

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

    /// Mouse wheel notches this frame (+y: rolled away from the user).
    pub fn wheel_delta(&self) -> Vec2 {
        self.wheel
    }

    /// Touchpad scrolling this frame, in pixels (+y: content moves down).
    pub fn wheel_pixel_delta(&self) -> Vec2 {
        self.wheel_pixels
    }

    /// Adds mouse wheel notches (the platform layer calls this).
    pub fn scroll_wheel(&mut self, notches: Vec2) {
        self.wheel += notches;
    }

    /// Adds precise touchpad scrolling, in pixels.
    pub fn scroll_pixels(&mut self, pixels: Vec2) {
        self.wheel_pixels += pixels;
    }

    /// Text typed this frame (see [`TextEvent`]).
    pub fn text_events(&self) -> &[TextEvent] {
        &self.text_events
    }

    /// Adds typed text or an editing key; the platform layer calls this, and
    /// tests can too.
    pub fn push_text_event(&mut self, event: TextEvent) {
        if let TextEvent::Text(t) = &event {
            let t: String = t.chars().filter(|c| !c.is_control()).collect();
            if !t.is_empty() {
                self.text_events.push(TextEvent::Text(t));
            }
        } else {
            self.text_events.push(event);
        }
    }

    /// Types `text` as if from the keyboard.
    pub fn type_text(&mut self, text: &str) {
        self.push_text_event(TextEvent::Text(text.to_owned()));
    }

    /// True while a text field is being edited (keys then don't trigger actions).
    pub fn is_keyboard_captured(&self) -> bool {
        self.keyboard_captured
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
        self.action_strengths.clear();
        self.touches_ended.append(&mut self.touches);
    }

    /// Clears the "just pressed/released" state. Call once at the end of every frame.
    pub fn end_frame(&mut self) {
        self.text_events.clear();
        self.wheel = Vec2::ZERO;
        self.wheel_pixels = Vec2::ZERO;
        self.just_pressed.clear();
        self.just_released.clear();
        self.touches_started.clear();
        self.touches_ended.clear();
        for t in &mut self.touches {
            t.previous_position = t.position;
        }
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
    fn keys_are_released_for_one_frame() {
        let mut input = Input::default();
        input.press(Key::A);
        input.end_frame();
        input.release(Key::A);
        assert!(input.is_key_just_released(Key::A) && !input.is_key_pressed(Key::A));
        input.end_frame();
        assert!(!input.is_key_just_released(Key::A));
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

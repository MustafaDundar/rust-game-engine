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

/// Something that can trigger an input action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InputEvent {
    Key(Key),
    Mouse(MouseButton),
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
    actions: HashMap<String, Vec<InputEvent>>,
    mouse_position: Vec2,
}

impl Default for Input {
    fn default() -> Self {
        let mut input = Self {
            down: HashSet::new(),
            just_pressed: HashSet::new(),
            just_released: HashSet::new(),
            actions: HashMap::new(),
            mouse_position: Vec2::ZERO,
        };
        input.add_action("ui_left", [Key::Left, Key::A]);
        input.add_action("ui_right", [Key::Right, Key::D]);
        input.add_action("ui_up", [Key::Up, Key::W]);
        input.add_action("ui_down", [Key::Down, Key::S]);
        input.add_action("ui_accept", [Key::Enter, Key::Space]);
        input.add_action("ui_cancel", [Key::Escape]);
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

    pub fn is_action_just_pressed(&self, name: &str) -> bool {
        self.action_matches(name, &self.just_pressed)
    }

    pub fn is_action_just_released(&self, name: &str) -> bool {
        self.action_matches(name, &self.just_released)
    }

    /// `-1.0`, `0.0` or `1.0` depending on which of two actions is held.
    pub fn get_axis(&self, negative: &str, positive: &str) -> f32 {
        (self.is_action_pressed(positive) as i32 - self.is_action_pressed(negative) as i32) as f32
    }

    /// A normalized direction from four actions, like Godot's `Input.get_vector`.
    pub fn get_vector(&self, left: &str, right: &str, up: &str, down: &str) -> Vec2 {
        Vec2::new(self.get_axis(left, right), self.get_axis(up, down)).normalize_or_zero()
    }

    pub fn is_key_pressed(&self, key: Key) -> bool {
        self.down.contains(&InputEvent::Key(key))
    }

    pub fn is_mouse_button_just_pressed(&self, button: MouseButton) -> bool {
        self.just_pressed.contains(&InputEvent::Mouse(button))
    }

    pub fn is_mouse_button_just_released(&self, button: MouseButton) -> bool {
        self.just_released.contains(&InputEvent::Mouse(button))
    }

    pub fn is_key_just_pressed(&self, key: Key) -> bool {
        self.just_pressed.contains(&InputEvent::Key(key))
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
        }
    }

    pub fn release(&mut self, event: impl Into<InputEvent>) {
        let event = event.into();
        if self.down.remove(&event) {
            self.just_released.insert(event);
        }
    }

    pub fn set_mouse_position(&mut self, pos: Vec2) {
        self.mouse_position = pos;
    }

    /// Releases everything, e.g. when the window loses focus.
    pub fn release_all(&mut self) {
        for e in self.down.drain() {
            self.just_released.insert(e);
        }
    }

    /// Clears the "just pressed/released" state. Call once at the end of every frame.
    pub fn end_frame(&mut self) {
        self.just_pressed.clear();
        self.just_released.clear();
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
    fn vector_is_normalized() {
        let mut input = Input::default();
        input.press(Key::D);
        input.press(Key::Down);
        let v = input.get_vector("ui_left", "ui_right", "ui_up", "ui_down");
        assert!((v.length() - 1.0).abs() < 1e-6);
        assert!(v.x > 0.0 && v.y > 0.0);
    }
}

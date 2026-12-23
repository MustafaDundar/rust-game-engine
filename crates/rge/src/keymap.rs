use rge_core::{Key, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};

/// Maps a physical winit key to an engine key. Unknown keys are ignored.
#[rustfmt::skip]
pub(crate) fn map_key(key: PhysicalKey) -> Option<Key> {
    let PhysicalKey::Code(code) = key else {
        return None;
    };
    use KeyCode as C;
    Some(match code {
        C::KeyA => Key::A, C::KeyB => Key::B, C::KeyC => Key::C, C::KeyD => Key::D,
        C::KeyE => Key::E, C::KeyF => Key::F, C::KeyG => Key::G, C::KeyH => Key::H,
        C::KeyI => Key::I, C::KeyJ => Key::J, C::KeyK => Key::K, C::KeyL => Key::L,
        C::KeyM => Key::M, C::KeyN => Key::N, C::KeyO => Key::O, C::KeyP => Key::P,
        C::KeyQ => Key::Q, C::KeyR => Key::R, C::KeyS => Key::S, C::KeyT => Key::T,
        C::KeyU => Key::U, C::KeyV => Key::V, C::KeyW => Key::W, C::KeyX => Key::X,
        C::KeyY => Key::Y, C::KeyZ => Key::Z,
        C::Digit0 => Key::Num0, C::Digit1 => Key::Num1, C::Digit2 => Key::Num2,
        C::Digit3 => Key::Num3, C::Digit4 => Key::Num4, C::Digit5 => Key::Num5,
        C::Digit6 => Key::Num6, C::Digit7 => Key::Num7, C::Digit8 => Key::Num8,
        C::Digit9 => Key::Num9,
        C::ArrowLeft => Key::Left, C::ArrowRight => Key::Right,
        C::ArrowUp => Key::Up, C::ArrowDown => Key::Down,
        C::Space => Key::Space, C::Enter | C::NumpadEnter => Key::Enter,
        C::Escape => Key::Escape, C::Tab => Key::Tab, C::Backspace => Key::Backspace,
        C::Delete => Key::Delete, C::Home => Key::Home, C::End => Key::End,
        C::ShiftLeft => Key::LeftShift, C::ShiftRight => Key::RightShift,
        C::ControlLeft => Key::LeftCtrl, C::ControlRight => Key::RightCtrl,
        C::AltLeft => Key::LeftAlt, C::AltRight => Key::RightAlt,
        C::F1 => Key::F1, C::F2 => Key::F2, C::F3 => Key::F3, C::F4 => Key::F4,
        C::F5 => Key::F5, C::F6 => Key::F6, C::F7 => Key::F7, C::F8 => Key::F8,
        C::F9 => Key::F9, C::F10 => Key::F10, C::F11 => Key::F11, C::F12 => Key::F12,
        _ => return None,
    })
}

/// Typed text or a text-editing key from a key press (repeats included).
/// `paste` reads the clipboard, only when the key asks for it.
pub(crate) fn text_event(
    event: &winit::event::KeyEvent,
    mods: winit::keyboard::ModifiersState,
    paste: impl FnOnce() -> String,
) -> Option<rge_core::TextEvent> {
    use rge_core::TextEvent as T;
    use winit::keyboard::{Key as L, NamedKey as N};
    // Command keys are Cmd on macOS and Ctrl elsewhere; word jumps are
    // Option+arrow on macOS and Ctrl+arrow elsewhere.
    let (command, word) = if cfg!(target_os = "macos") {
        (mods.super_key(), mods.alt_key())
    } else {
        (mods.control_key(), mods.control_key())
    };
    let shift = mods.shift_key();
    // Cmd+arrow goes to the ends of a line or of the text on macOS.
    let mac_command = cfg!(target_os = "macos") && command;
    Some(match &event.logical_key {
        L::Named(N::Backspace) if word => T::DeleteWordLeft,
        L::Named(N::Delete) if word => T::DeleteWordRight,
        L::Named(N::Backspace) => T::Backspace,
        L::Named(N::Delete) => T::Delete,
        L::Named(N::ArrowLeft) if mac_command && shift => T::SelectHome,
        L::Named(N::ArrowRight) if mac_command && shift => T::SelectEnd,
        L::Named(N::ArrowLeft) if mac_command => T::Home,
        L::Named(N::ArrowRight) if mac_command => T::End,
        L::Named(N::ArrowUp) if mac_command && shift => T::SelectDocumentStart,
        L::Named(N::ArrowDown) if mac_command && shift => T::SelectDocumentEnd,
        L::Named(N::ArrowUp) if mac_command => T::DocumentStart,
        L::Named(N::ArrowDown) if mac_command => T::DocumentEnd,
        L::Named(N::ArrowUp) if shift => T::SelectUp,
        L::Named(N::ArrowDown) if shift => T::SelectDown,
        L::Named(N::ArrowUp) => T::Up,
        L::Named(N::ArrowDown) => T::Down,
        L::Named(N::PageUp) if shift => T::SelectPageUp,
        L::Named(N::PageDown) if shift => T::SelectPageDown,
        L::Named(N::PageUp) => T::PageUp,
        L::Named(N::PageDown) => T::PageDown,
        // Not Alt+Tab and the like.
        L::Named(N::Tab) if mods.is_empty() => T::Tab,
        L::Named(N::ArrowLeft) => match (shift, word) {
            (false, false) => T::Left,
            (true, false) => T::SelectLeft,
            (false, true) => T::WordLeft,
            (true, true) => T::SelectWordLeft,
        },
        L::Named(N::ArrowRight) => match (shift, word) {
            (false, false) => T::Right,
            (true, false) => T::SelectRight,
            (false, true) => T::WordRight,
            (true, true) => T::SelectWordRight,
        },
        L::Named(N::Home) if command && shift => T::SelectDocumentStart,
        L::Named(N::End) if command && shift => T::SelectDocumentEnd,
        L::Named(N::Home) if command => T::DocumentStart,
        L::Named(N::End) if command => T::DocumentEnd,
        L::Named(N::Home) if shift => T::SelectHome,
        L::Named(N::End) if shift => T::SelectEnd,
        L::Named(N::Home) => T::Home,
        L::Named(N::End) => T::End,
        L::Named(N::Enter) => T::Enter,
        L::Named(N::Escape) => T::Escape,
        L::Character(c) if command => match c.to_lowercase().as_str() {
            "a" => T::SelectAll,
            "c" => T::Copy,
            "x" => T::Cut,
            "v" => T::Paste(paste()),
            "z" if shift => T::Redo,
            "z" => T::Undo,
            "y" => T::Redo,
            c => return shortcut(c, event.physical_key, mods).filter(|_| !event.repeat),
        },
        _ => {
            let text = event.text.as_ref()?;
            if text.chars().all(char::is_control) {
                return None;
            }
            T::Text(text.to_string())
        }
    })
}

/// Ctrl or Cmd with a letter or digit, which the layout names or, where that
/// is not a Latin one, the key's place. Ctrl+Alt is AltGr on some keyboards.
fn shortcut(
    layout: &str,
    physical: PhysicalKey,
    mods: winit::keyboard::ModifiersState,
) -> Option<rge_core::TextEvent> {
    if mods.alt_key() {
        return None;
    }
    let mut chars = layout.chars();
    let key = match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => c.to_ascii_lowercase(),
        _ => {
            // `A` or `Num1`.
            let name = format!("{:?}", map_key(physical)?);
            let name = name.strip_prefix("Num").unwrap_or(&name);
            let mut chars = name.chars();
            let c = chars.next().filter(|_| chars.next().is_none())?;
            c.to_ascii_lowercase()
        }
    };
    Some(rge_core::TextEvent::Shortcut {
        key,
        shift: mods.shift_key(),
    })
}

pub(crate) fn map_mouse(button: winit::event::MouseButton) -> Option<MouseButton> {
    match button {
        winit::event::MouseButton::Left => Some(MouseButton::Left),
        winit::event::MouseButton::Right => Some(MouseButton::Right),
        winit::event::MouseButton::Middle => Some(MouseButton::Middle),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::ModifiersState;

    #[test]
    fn shortcuts_follow_the_layout_or_the_key() {
        let press = |layout: &str, code: KeyCode, mods: ModifiersState| match shortcut(
            layout,
            PhysicalKey::Code(code),
            mods,
        ) {
            Some(rge_core::TextEvent::Shortcut { key, shift }) => Some((key, shift)),
            _ => None,
        };
        let ctrl = ModifiersState::CONTROL;
        let shift = ctrl | ModifiersState::SHIFT;
        assert_eq!(press("s", KeyCode::KeyS, ctrl), Some(('s', false)));
        assert_eq!(press("s", KeyCode::KeyS, shift), Some(('s', true)));
        // Dvorak has its S elsewhere, Russian has none.
        assert_eq!(press("s", KeyCode::Semicolon, ctrl), Some(('s', false)));
        assert_eq!(press("\u{44b}", KeyCode::KeyS, ctrl), Some(('s', false)));
        assert_eq!(press("!", KeyCode::Digit1, shift), Some(('1', true)));
        assert_eq!(press("\u{15f}", KeyCode::Semicolon, ctrl), None);
        assert_eq!(press("-", KeyCode::Minus, ctrl), None);
        let alt_gr = ctrl | ModifiersState::ALT;
        assert_eq!(press("s", KeyCode::KeyS, alt_gr), None);
    }
}

//! Input events in the order they came, for games that turn
//! [`Input::use_accumulated_input`](rge_core::Input::use_accumulated_input) off.

use std::collections::VecDeque;

use rge_core::{Key, MouseButton, SceneTree, TextEvent, Vec2};

/// What the window reports, ready for the scene tree.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Event {
    /// The mouse, in window pixels.
    Moved(Vec2),
    Button(MouseButton, bool),
    /// What a key types and its press or release.
    Key(Option<TextEvent>, Option<(Key, bool)>),
    Wheel(Vec2),
    WheelPixels(Vec2),
    ReleaseAll,
}

impl Event {
    pub(crate) fn apply(self, tree: &mut SceneTree) {
        match self {
            Event::Moved(at) => tree.set_mouse_window_position(at),
            Event::Button(button, pressed) => tree.mouse_button_event(button, pressed),
            Event::Key(text, key) => {
                if let Some(text) = text {
                    tree.input.push_text_event(text);
                }
                match key {
                    Some((key, true)) => tree.input.press(key),
                    Some((key, false)) => tree.input.release(key),
                    None => {}
                }
            }
            Event::Wheel(notches) => tree.input.scroll_wheel(notches),
            Event::WheelPixels(pixels) => tree.input.scroll_pixels(pixels),
            Event::ReleaseAll => tree.input.release_all(),
        }
    }
}

/// Events waiting for their frame.
#[derive(Debug, Default)]
pub(crate) struct InputQueue(VecDeque<Event>);

impl InputQueue {
    pub(crate) fn push(&mut self, event: Event) {
        // A frame sees only the last of several moves.
        if let (Event::Moved(at), Some(Event::Moved(last))) = (&event, self.0.back_mut()) {
            *last = *at;
        } else {
            self.0.push_back(event);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    pub(crate) fn take_all(&mut self) -> impl Iterator<Item = Event> + '_ {
        self.0.drain(..)
    }

    /// The next frame's events. The mouse stays where a button went down or up,
    /// and nothing is pressed twice, so a slow frame misses nothing.
    pub(crate) fn take_frame(&mut self) -> impl Iterator<Item = Event> + '_ {
        let mut buttons = Vec::new();
        let mut keys = Vec::new();
        let end = self.0.iter().position(|event| match event {
            Event::Moved(_) | Event::ReleaseAll => !buttons.is_empty(),
            Event::Button(button, pressed) => {
                let again = *pressed && buttons.contains(button);
                buttons.push(*button);
                again
            }
            Event::Key(_, Some((key, pressed))) => {
                let again = *pressed && keys.contains(key);
                keys.push(*key);
                again
            }
            Event::Key(_, None) | Event::Wheel(_) | Event::WheelPixels(_) => false,
        });
        let end = end.unwrap_or(self.0.len());
        self.0.drain(..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rge_core::vec2;

    #[test]
    fn a_frame_ends_before_the_mouse_leaves_a_press() {
        let moved = |x: f32| Event::Moved(vec2(x, 0.0));
        let left = |pressed| Event::Button(MouseButton::Left, pressed);
        let mut queue = InputQueue::default();
        let events = [
            moved(1.0),
            moved(2.0),
            left(true),
            moved(3.0),
            moved(4.0),
            left(false),
            left(true),
            left(false),
            moved(5.0),
            Event::Wheel(vec2(0.0, 1.0)),
            moved(6.0),
        ];
        for event in events {
            queue.push(event);
        }
        let mut frame = || queue.take_frame().collect::<Vec<_>>();
        assert_eq!(frame(), [moved(2.0), left(true)]);
        assert_eq!(frame(), [moved(4.0), left(false)]);
        assert_eq!(frame(), [left(true), left(false)]);
        let last = [moved(5.0), Event::Wheel(vec2(0.0, 1.0)), moved(6.0)];
        assert_eq!(frame(), last);
        assert!(frame().is_empty());
    }

    #[test]
    fn a_key_pressed_twice_takes_two_frames() {
        let undo = TextEvent::Shortcut {
            key: 'z',
            shift: false,
        };
        let z = |pressed: bool| {
            let text = pressed.then(|| undo.clone());
            Event::Key(text, Some((Key::Z, pressed)))
        };
        let mut queue = InputQueue::default();
        for event in [z(true), z(false), z(true), Event::ReleaseAll] {
            queue.push(event);
        }
        let mut tree = SceneTree::new();
        for _ in 0..2 {
            for event in queue.take_frame() {
                event.apply(&mut tree);
            }
            assert!(tree.input.is_key_just_pressed(Key::Z));
            assert!(tree.input.is_key_just_released(Key::Z));
            assert_eq!(tree.input.text_events(), std::slice::from_ref(&undo));
            tree.input.end_frame();
        }
        assert_eq!(queue.take_frame().count(), 0);
    }
}

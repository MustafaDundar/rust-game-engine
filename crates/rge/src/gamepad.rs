//! Feeds gamepad events from `gilrs` into the engine's `Input`.

use gilrs::{Axis, Button, EventType, Gilrs};
use rge_core::{GamepadAxis, GamepadButton, Input};

pub(crate) struct Gamepads {
    /// `None` if gamepads are unsupported here; the game still runs.
    gilrs: Option<Gilrs>,
}

fn map_button(b: Button) -> Option<GamepadButton> {
    use GamepadButton as G;
    Some(match b {
        Button::South => G::South,
        Button::East => G::East,
        Button::West => G::West,
        Button::North => G::North,
        // gilrs calls the bumpers LeftTrigger/RightTrigger and the triggers *2.
        Button::LeftTrigger => G::LeftBumper,
        Button::RightTrigger => G::RightBumper,
        Button::LeftTrigger2 => G::LeftTrigger,
        Button::RightTrigger2 => G::RightTrigger,
        Button::Select => G::Select,
        Button::Start => G::Start,
        Button::LeftThumb => G::LeftStick,
        Button::RightThumb => G::RightStick,
        Button::DPadUp => G::DPadUp,
        Button::DPadDown => G::DPadDown,
        Button::DPadLeft => G::DPadLeft,
        Button::DPadRight => G::DPadRight,
        _ => return None,
    })
}

/// Pressing a D-pad that reports as an axis.
fn dpad_axis(input: &mut Input, value: f32, negative: GamepadButton, positive: GamepadButton) {
    for (button, active) in [(negative, value < -0.5), (positive, value > 0.5)] {
        if active {
            input.press(button);
        } else {
            input.release(button);
        }
    }
}

impl Gamepads {
    pub(crate) fn new() -> Self {
        let gilrs = match Gilrs::new() {
            Ok(g) => {
                for (_, pad) in g.gamepads() {
                    log::info!("gamepad connected: {}", pad.name());
                }
                Some(g)
            }
            // iOS and Android: gilrs has no backend there yet.
            Err(e @ gilrs::Error::NotImplemented(_)) => {
                log::info!("gamepads disabled: {e}");
                None
            }
            Err(e) => {
                log::warn!("gamepads disabled: {e}");
                None
            }
        };
        Self { gilrs }
    }

    /// Applies all pending gamepad events. All connected pads drive the same input.
    pub(crate) fn poll(&mut self, input: &mut Input) {
        let Some(gilrs) = &mut self.gilrs else { return };
        while let Some(event) = gilrs.next_event() {
            match event.event {
                EventType::ButtonPressed(b, _) => {
                    if let Some(b) = map_button(b) {
                        input.press(b);
                    }
                }
                EventType::ButtonReleased(b, _) => {
                    if let Some(b) = map_button(b) {
                        input.release(b);
                    }
                }
                EventType::AxisChanged(axis, value, _) => match axis {
                    Axis::LeftStickX => input.set_axis(GamepadAxis::LeftX, value),
                    // gilrs reports +Y as up; the engine uses +Y as down.
                    Axis::LeftStickY => input.set_axis(GamepadAxis::LeftY, -value),
                    Axis::RightStickX => input.set_axis(GamepadAxis::RightX, value),
                    Axis::RightStickY => input.set_axis(GamepadAxis::RightY, -value),
                    Axis::DPadX => dpad_axis(
                        input,
                        value,
                        GamepadButton::DPadLeft,
                        GamepadButton::DPadRight,
                    ),
                    Axis::DPadY => dpad_axis(
                        input,
                        -value,
                        GamepadButton::DPadUp,
                        GamepadButton::DPadDown,
                    ),
                    _ => {}
                },
                EventType::Connected => {
                    log::info!("gamepad connected: {}", gilrs.gamepad(event.id).name());
                }
                EventType::Disconnected => {
                    log::info!("gamepad disconnected");
                    input.release_all();
                }
                _ => {}
            }
        }
    }
}

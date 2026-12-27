use std::ffi::c_char;

use euclid::Point2D;
use servo::{
    Code, InputEvent, Key, KeyState, KeyboardEvent, Location, Modifiers, MouseButton,
    MouseButtonAction, MouseButtonEvent, MouseMoveEvent, WebViewPoint, WheelDelta, WheelEvent,
    WheelMode,
};

use crate::page::OdinPage;
use crate::{guard, text};

fn modifiers(bits: u32) -> Modifiers {
    let mut flags = Modifiers::empty();
    flags.set(Modifiers::SHIFT, bits & 1 != 0);
    flags.set(Modifiers::CONTROL, bits & 2 != 0);
    flags.set(Modifiers::ALT, bits & 4 != 0);
    flags.set(Modifiers::META, bits & 8 != 0);
    flags
}

#[no_mangle]
unsafe extern "C" fn odin_pointer(
    page: *const OdinPage,
    action: i32,
    x: f32,
    y: f32,
    button: u16,
    dx: f64,
    dy: f64,
    flags: u32,
) -> bool {
    guard(|| {
        let page = &*page;
        if !x.is_finite() || !y.is_finite() || !dx.is_finite() || !dy.is_finite() {
            return Err("Invalid pointer coordinates".into());
        }
        let point = WebViewPoint::Page(Point2D::new(x, y));
        let event = match action {
            1 => InputEvent::MouseMove(MouseMoveEvent::new(point)),
            2 | 3 => InputEvent::MouseButton(MouseButtonEvent::new(
                if action == 2 {
                    MouseButtonAction::Down
                } else {
                    MouseButtonAction::Up
                },
                MouseButton::from(button),
                point,
            )),
            4 => InputEvent::MouseLeftViewport(Default::default()),
            5 => {
                // Servo takes positive-up wheel deltas in device pixels and
                // performs default scrolling only if DOM listeners allow it.
                let scale = f64::from(page.view.device_pixels_per_css_pixel().get());
                InputEvent::Wheel(WheelEvent::new(
                    WheelDelta {
                        x: -dx * scale,
                        y: -dy * scale,
                        z: 0.,
                        mode: WheelMode::DeltaPixel,
                    },
                    point,
                    modifiers(flags),
                ))
            }
            _ => return Err("Unknown pointer action".into()),
        };
        page.input(event, matches!(action, 2 | 3))
    })
}

#[no_mangle]
unsafe extern "C" fn odin_key(
    page: *const OdinPage,
    down: bool,
    key: *const c_char,
    code: *const c_char,
    flags: u32,
    repeat: bool,
) -> bool {
    guard(|| {
        let value = text(key)?;
        // The embedding API does not expose a reliable dirty form bit.
        // Treat editing keystrokes as possible changes, without retaining text.
        let shortcut = modifiers(flags).intersects(Modifiers::CONTROL | Modifiers::META);
        let editing = down
            && (matches!(value, "Backspace" | "Delete" | "Enter")
                || (value.chars().count() == 1
                    && (!shortcut || matches!(value, "v" | "V" | "x" | "X" | "z" | "Z"))));
        let key = value.parse::<Key>().map_err(|_| "Invalid keyboard key")?;
        let code = text(code)?
            .parse::<Code>()
            .map_err(|_| "Invalid keyboard code")?;
        let page = &*page;
        let accepted = page.input(
            InputEvent::Keyboard(KeyboardEvent::new_without_event(
                if down { KeyState::Down } else { KeyState::Up },
                key,
                code,
                Location::Standard,
                modifiers(flags),
                repeat,
                false,
            )),
            true,
        )?;
        if accepted && editing {
            page.note_possible_edit();
        }
        Ok(accepted)
    })
}

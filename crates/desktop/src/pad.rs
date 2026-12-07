//! Game controllers: one thread reads them through gilrs and sends each button, stick and
//! plug event to the window as `Msg::Pad`. The thread sleeps inside the library's blocking
//! wait, so with no controller moving it uses no time and the window draws nothing.
//! The Mac build reads none.

use crate::host::Sender;
#[cfg(any(target_os = "linux", windows))]
use manga_core::ui::{Dir, PadButton};

/// Which of our buttons a controller button is, if any.
#[cfg(any(target_os = "linux", windows))]
pub fn map_button(b: gilrs::Button) -> Option<PadButton> {
    use gilrs::Button as G;
    Some(match b {
        G::South => PadButton::A,
        G::East => PadButton::B,
        G::West => PadButton::X,
        G::North => PadButton::Y,
        G::LeftTrigger => PadButton::LB,
        G::RightTrigger => PadButton::RB,
        G::LeftTrigger2 => PadButton::LT,
        G::RightTrigger2 => PadButton::RT,
        G::Start => PadButton::Menu,
        G::Select => PadButton::View,
        G::DPadUp => PadButton::Pad(Dir::Up),
        G::DPadDown => PadButton::Pad(Dir::Down),
        G::DPadLeft => PadButton::Pad(Dir::Left),
        G::DPadRight => PadButton::Pad(Dir::Right),
        _ => return None,
    })
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn start(_send: Sender) {}

/// An analogue trigger counts as pressed beyond this, and as let go below the second.
#[cfg(any(target_os = "linux", windows))]
const TRIGGER_ON: f32 = 0.5;
#[cfg(any(target_os = "linux", windows))]
const TRIGGER_OFF: f32 = 0.35;

/// Starts the reading thread. No controller, or a system that gives none: it just waits.
#[cfg(any(target_os = "linux", windows))]
pub fn start(send: Sender) {
    let _ = std::thread::Builder::new().name("controllers".into()).spawn(move || run(send));
}

#[cfg(any(target_os = "linux", windows))]
fn run(send: Sender) {
    use crate::host::Msg;
    use gilrs::{Axis, EventType as E, Gilrs};
    use manga_core::ui::PadEvent;
    use std::collections::HashMap;
    let mut gilrs = match Gilrs::new() {
        Ok(g) => g,
        Err(gilrs::Error::NotImplemented(g)) => g,
        Err(e) => {
            log::warn!("controllers are not available: {e}");
            return;
        }
    };
    // Each controller's left and right stick (the stick events carry one axis at a time),
    // and which analogue triggers count as down.
    let mut sticks: HashMap<usize, [f32; 4]> = HashMap::new();
    let mut triggers: HashMap<(usize, bool), bool> = HashMap::new();
    // The library's own wait: sleeps until something happens, no timer.
    while let Some(ev) = gilrs.next_event_blocking(None) {
        let pad = usize::from(ev.id);
        match ev.event {
            E::Connected => {
                log::info!("controller connected: {}", gilrs.gamepad(ev.id).name());
            }
            E::Disconnected => {
                log::info!("controller left: {}", gilrs.gamepad(ev.id).name());
                sticks.remove(&pad);
                triggers.retain(|(p, _), _| *p != pad);
                send(Msg::Pad(PadEvent::ReleaseAll));
            }
            E::ButtonPressed(b, _) => match map_button(b) {
                // The triggers are read from their analogue value below.
                Some(PadButton::LT | PadButton::RT) | None => {}
                Some(p) => send(Msg::Pad(PadEvent::Down(p))),
            },
            E::ButtonReleased(b, _) => match map_button(b) {
                Some(PadButton::LT | PadButton::RT) | None => {}
                Some(p) => send(Msg::Pad(PadEvent::Up(p))),
            },
            E::ButtonChanged(b, v, _) => {
                if let Some(p @ (PadButton::LT | PadButton::RT)) = map_button(b) {
                    let down = triggers.entry((pad, p == PadButton::RT)).or_insert(false);
                    if !*down && v > TRIGGER_ON {
                        *down = true;
                        send(Msg::Pad(PadEvent::Down(p)));
                    } else if *down && v < TRIGGER_OFF {
                        *down = false;
                        send(Msg::Pad(PadEvent::Up(p)));
                    }
                }
            }
            E::AxisChanged(axis, v, _) => {
                let slot = match axis {
                    Axis::LeftStickX => Some((0, false)),
                    Axis::LeftStickY => Some((1, false)),
                    Axis::RightStickX => Some((2, true)),
                    Axis::RightStickY => Some((3, true)),
                    _ => None,
                };
                if let Some((i, right)) = slot {
                    let s = sticks.entry(pad).or_insert([0.0; 4]);
                    s[i] = v;
                    // gilrs already has up as positive, as the app does.
                    let (x, y) = if right { (s[2], s[3]) } else { (s[0], s[1]) };
                    send(Msg::Pad(PadEvent::Stick { pad: pad as u32, right, x, y }));
                }
            }
            _ => {}
        }
    }
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests {
    use super::*;
    use gilrs::Button as G;

    #[test]
    fn controller_buttons_map_to_pad_buttons() {
        use PadButton as P;
        let pairs = [
            (G::South, P::A),
            (G::East, P::B),
            (G::West, P::X),
            (G::North, P::Y),
            (G::LeftTrigger, P::LB),
            (G::RightTrigger, P::RB),
            (G::LeftTrigger2, P::LT),
            (G::RightTrigger2, P::RT),
            (G::Start, P::Menu),
            (G::Select, P::View),
            (G::DPadUp, P::Pad(Dir::Up)),
            (G::DPadDown, P::Pad(Dir::Down)),
            (G::DPadLeft, P::Pad(Dir::Left)),
            (G::DPadRight, P::Pad(Dir::Right)),
        ];
        for (g, p) in pairs {
            assert_eq!(map_button(g), Some(p), "{g:?}");
        }
        for g in [G::C, G::Z, G::Mode, G::LeftThumb, G::RightThumb, G::Unknown] {
            assert_eq!(map_button(g), None, "{g:?}");
        }
    }
}

//! Game controllers: one thread reads them through gilrs and sends each button, stick and
//! plug event to the window as `Msg::Pad`. The thread sleeps inside the library's blocking
//! wait, so with no controller moving it uses no time and the window draws nothing.
//! The Mac reads them through the library's own IOKit reader, which keeps its own thread and
//! hands events over a channel, so it too waits without a timer.
//!
//! Two things keep it quiet when nobody is using a controller: stick movement is only sent to
//! the window while big-screen mode is on (or a first start waits for a first press) and the
//! window has the keyboard, and on Windows the library's own polling (it wakes every 8 ms for as
//! long as it is held) is only held while the window has the keyboard.

use crate::host::Sender;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

/// Whether the window has the keyboard (true until it is told otherwise).
static FOCUSED: Mutex<bool> = Mutex::new(true);
static FOCUS_CHANGED: Condvar = Condvar::new();
/// Whether stick movement is wanted by the window now.
static AXES_WANTED: AtomicBool = AtomicBool::new(false);

/// Stick movement matters only to big-screen mode (or the first press of a first start, which
/// the window listens for) and only while the window is the one in front.
pub fn axes_wanted(big_on: bool, first_start_waiting: bool, focused: bool) -> bool {
    focused && (big_on || first_start_waiting)
}

/// Whether the library's polling is held: on Windows only while the window has the keyboard
/// (in any mode); the other systems wait without a timer and hold it throughout.
pub fn hold_controllers(windows: bool, focused: bool) -> bool {
    !windows || focused
}

/// How long one wait for a controller event may last before the thread looks round: Windows
/// asks every so often whether the window is still in front; the other systems (the Mac
/// included) wait with no timer at all, so with nothing happening nothing wakes.
pub fn wait_limit(windows: bool) -> Option<std::time::Duration> {
    windows.then(|| std::time::Duration::from_millis(250))
}

/// The window tells the reader how things stand (cheap: a call each time round the loop).
pub fn set_state(big_on: bool, first_start_waiting: bool, focused: bool) {
    AXES_WANTED.store(axes_wanted(big_on, first_start_waiting, focused), Ordering::Relaxed);
    let mut f = FOCUSED.lock().unwrap_or_else(|e| e.into_inner());
    if *f != focused {
        *f = focused;
        FOCUS_CHANGED.notify_all();
    }
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn is_focused() -> bool {
    *FOCUSED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Sleeps until the window has the keyboard.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn wait_until_focused() {
    let mut f = FOCUSED.lock().unwrap_or_else(|e| e.into_inner());
    while !*f {
        f = FOCUS_CHANGED.wait(f).unwrap_or_else(|e| e.into_inner());
    }
}
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
use manga_core::ui::{Dir, PadButton};

/// Which of our buttons a controller button is, if any.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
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

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
pub fn start(_send: Sender) {}

/// An analogue trigger counts as pressed beyond this, and as let go below the second.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
const TRIGGER_ON: f32 = 0.5;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
const TRIGGER_OFF: f32 = 0.35;

/// The next event the library gives. Its blocking wait can come back with nothing even with no
/// time limit (a device that appeared and could not be opened yet, a wake-up with nothing to
/// report); that must not end the thread, or a controller plugged in later is never seen. Each
/// empty answer waits a moment (so a library that fails over and over cannot spin) and asks again.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn next_real_event<E>(mut next: impl FnMut() -> Option<E>, mut pause: impl FnMut()) -> E {
    loop {
        if let Some(e) = next() {
            return e;
        }
        pause();
    }
}

/// Starts the reading thread. No controller, or a system that gives none: it just waits.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub fn start(send: Sender) {
    let _ = std::thread::Builder::new().name("controllers".into()).spawn(move || run(send));
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn run(send: Sender) {
    let windows = cfg!(windows);
    log::debug!("controllers: reader thread started");
    loop {
        // Windows polls for as long as the library is held, so it is only held with the
        // window in front.
        if windows {
            wait_until_focused();
        }
        let gilrs = match gilrs::Gilrs::new() {
            Ok(g) => g,
            Err(gilrs::Error::NotImplemented(g)) => g,
            Err(e) => {
                log::warn!("controllers are not available: {e}");
                return;
            }
        };
        hold(gilrs, &send, windows);
        // Only Windows comes back here: the window lost the keyboard and the library is dropped.
    }
}

/// Reads the controllers until the library should be let go (Windows, window behind).
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn hold(mut gilrs: gilrs::Gilrs, send: &Sender, windows: bool) {
    use crate::host::Msg;
    use gilrs::{Axis, EventType as E};
    use manga_core::ui::PadEvent;
    use std::collections::HashMap;
    // Each controller's left and right stick (the stick events carry one axis at a time),
    // and which analogue triggers count as down.
    let mut sticks: HashMap<usize, [f32; 4]> = HashMap::new();
    let mut triggers: HashMap<(usize, bool), bool> = HashMap::new();
    loop {
        if !hold_controllers(windows, is_focused()) {
            return;
        }
        let ev = if let Some(limit) = wait_limit(windows) {
            // Windows asks every so often whether the window is still in front.
            match gilrs.next_event_blocking(Some(limit)) {
                Some(e) => e,
                None => continue,
            }
        } else {
            // The library's own wait: sleeps until something happens, no timer.
            next_real_event(|| gilrs.next_event_blocking(None), || std::thread::sleep(std::time::Duration::from_millis(20)))
        };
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
                    // gilrs already has up as positive, as the app does. Sticks only matter
                    // to big-screen mode: they are not sent (and the window not woken) otherwise.
                    if AXES_WANTED.load(Ordering::Relaxed) {
                        let (x, y) = if right { (s[2], s[3]) } else { (s[0], s[1]) };
                        send(Msg::Pad(PadEvent::Stick { pad: pad as u32, right, x, y }));
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(all(test, any(target_os = "linux", windows, target_os = "macos")))]
mod tests {
    use super::*;
    use gilrs::Button as G;

    #[test]
    fn an_empty_wake_up_does_not_end_the_reading() {
        let mut answers = vec![None, None, Some(7)].into_iter();
        let mut pauses = 0;
        let got = next_real_event(|| answers.next().unwrap(), || pauses += 1);
        assert_eq!((got, pauses), (7, 2), "two empty answers were waited out, then the event came");
    }

    #[test]
    fn sticks_are_wanted_only_in_big_screen_mode_or_a_first_start_and_only_in_front() {
        assert!(!axes_wanted(false, false, true), "mode off: not wanted");
        assert!(axes_wanted(true, false, true));
        assert!(axes_wanted(false, true, true), "a first start waits for a press");
        assert!(!axes_wanted(true, false, false), "behind another window: not wanted");
        assert!(!axes_wanted(false, true, false));
    }

    #[test]
    fn windows_holds_the_library_only_while_the_window_is_in_front() {
        assert!(hold_controllers(true, true));
        assert!(!hold_controllers(true, false));
        assert!(hold_controllers(false, false), "the other systems wait without a timer");
    }

    #[test]
    fn only_windows_wakes_on_a_timer_so_the_mac_at_rest_polls_nothing() {
        assert_eq!(wait_limit(true), Some(std::time::Duration::from_millis(250)));
        assert_eq!(wait_limit(false), None, "Linux and the Mac wait with no time limit");
    }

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

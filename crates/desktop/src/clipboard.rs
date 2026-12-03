//! Copy and paste. On Wayland the clipboard goes through the window's own connection, as
//! in every normal app: arboard's Wayland route needs a clipboard-manager protocol GNOME
//! doesn't have, and its X11 fallback only works while X11 compatibility runs. Windows and
//! X11 desktops use arboard.

use winit::window::Window;

pub struct Clipboard {
    #[cfg(target_os = "linux")]
    wayland: Option<smithay_clipboard::Clipboard>,
    other: Option<arboard::Clipboard>,
}

impl Clipboard {
    pub fn new(window: &Window) -> Clipboard {
        #[cfg(target_os = "linux")]
        {
            use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
            if let Ok(RawDisplayHandle::Wayland(h)) = window.display_handle().map(|d| d.as_raw()) {
                // The connection belongs to the event loop, which outlives the app's state.
                let wayland = unsafe { smithay_clipboard::Clipboard::new(h.display.as_ptr()) };
                return Clipboard { wayland: Some(wayland), other: None };
            }
        }
        let _ = window;
        let other = arboard::Clipboard::new().map_err(|e| log::warn!("no clipboard: {e}")).ok();
        Clipboard {
            #[cfg(target_os = "linux")]
            wayland: None,
            other,
        }
    }

    /// The clipboard's text, if it holds any.
    pub fn text(&mut self) -> Option<String> {
        #[cfg(target_os = "linux")]
        if let Some(c) = &self.wayland {
            return c.load().map_err(|e| log::info!("nothing to paste: {e}")).ok();
        }
        self.other.as_mut()?.get_text().map_err(|e| log::info!("nothing to paste: {e}")).ok()
    }

    /// Puts text on the clipboard; false when there's no clipboard to use.
    pub fn set_text(&mut self, text: &str) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(c) = &self.wayland {
            c.store(text);
            return true;
        }
        self.other.as_mut().is_some_and(|c| c.set_text(text.to_string()).is_ok())
    }
}

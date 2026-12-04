//! Holo Manga's screens, drawn from the shared app state. Used by the phone app and the
//! desktop app alike; each gives it a GL context and passes in input.

pub mod draw_ui;
pub mod palette;
pub(crate) mod glass;
pub(crate) mod parts;

//! Holo Manga on iPhone. The screens and the drawing are the desktop app's (`manga-ui` on
//! `manga-platform`'s wgpu engine, which draws through Metal); this crate is only the iOS
//! window, the finger events, the safe areas and the light/dark setting.
//!
//! Launch arguments (all optional, for testing):
//! - `--frame-log`: print drawing times every few seconds while the screen moves.
//! - `--dp-width=360`: lay the page out as if the screen were that many dp wide (an Android-style
//!   board), by choosing the density instead of using the screen's own scale.
//! - `--script="wait:2500;drag:0.5,0.8,0.5,0.3,400;tab:2"`: touch events made by the app itself
//!   and fed through the same function real touches use (see `Touches`). Positions are fractions
//!   of the screen; `tab:N` taps the Nth bottom-bar tab. `END` is printed when it is done.

#[cfg(not(target_os = "ios"))]
fn main() {
    eprintln!("holo-ios runs on iOS only (build with --target aarch64-apple-ios-sim or aarch64-apple-ios)");
}

#[cfg(target_os = "ios")]
mod ios;

#[cfg(target_os = "ios")]
fn main() {
    ios::run();
}

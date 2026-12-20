//! Holo Manga on iPhone. The screens and the drawing are the desktop app's (`manga-ui` on
//! `manga-platform`'s wgpu engine, which draws through Metal); this crate is the app's own
//! UIKit entry (app and scene delegates, a view with a Metal layer, finger events, safe areas,
//! the keyboard, light/dark), where the app keeps its files, and the web requests.
//!
//! Launch arguments (all optional, for testing):
//! - `--frame-log`: print drawing times every few seconds while the screen moves.
//! - `--dp-width=360`: lay the page out as if the screen were that many dp wide (an Android-style
//!   board), by choosing the density instead of using the screen's own scale.
//! - `--script="wait:2500;drag:0.5,0.8,0.5,0.3,400;tab:2"`: touch events made by the app itself
//!   and fed through the same function real touches use. Positions are fractions of the screen;
//!   `tab:N` taps the Nth bottom-bar tab. `END` is printed when it is done.
//! - `--log-file=PATH`: also append the log to that file, each line with the seconds since start.
//! - `--samples`: with a build that has the `samples` feature, the Library filled with sample titles.

mod backups;
mod bars;
mod cmds;
mod episodes;
mod download_net;
mod fallback;
mod playback;
mod bg;
mod testserve;
mod privacy;
mod hls;
mod host;
mod js;
mod native_net;
mod local_files;
mod paths;
mod qr;
mod save_image;
#[cfg(any(target_os = "ios", test))]
mod pacing;
mod runner;
mod script;
mod subs;
mod start;
mod ble;
mod sync;
mod tracking;
mod translator;
mod web;

#[cfg(target_os = "ios")]
mod app;
#[cfg(target_os = "ios")]
mod bench;
#[cfg(target_os = "ios")]
mod hinge;
#[cfg(target_os = "ios")]
mod probe;
#[cfg(target_os = "ios")]
mod picker;
#[cfg(target_os = "ios")]
mod sheets;
#[cfg(target_os = "ios")]
mod uikit;
#[cfg(target_os = "ios")]
mod video;

#[cfg(not(target_os = "ios"))]
fn main() {
    eprintln!("holo-ios runs on iOS only (build with --target aarch64-apple-ios-sim or aarch64-apple-ios)");
}

#[cfg(target_os = "ios")]
fn main() {
    uikit::main();
}

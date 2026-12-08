//! Runs Mihon and Aniyomi extensions on desktop.
//!
//! Extensions are Android code, so they run in a small Java helper
//! (`desktop/ext-helper`) that this crate starts and talks to. Everything around them
//! is here: reading an extension's details from its APK, reading repo lists,
//! downloading and checking extensions, and (with the `window` feature) the browser
//! window a site's bot check is passed in.

pub mod apk;
pub mod repo;
pub mod helper;
pub mod store;
pub mod extensions;
#[cfg(feature = "js")]
pub mod js;
#[cfg(feature = "window")]
pub mod window;

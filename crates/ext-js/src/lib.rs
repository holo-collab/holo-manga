//! Mihon/Aniyomi extensions compiled ahead of time to JavaScript (`build: "jsc"`), run in-process
//! via QuickJS (Linux/Windows) or Apple JavaScriptCore (iOS/macOS) without spawning a separate JVM.
//!
//! - `vm`: the host import trait and limits implemented by JS runners.
//! - `net`: the module's web requests, sent with the app's web code.
//! - `js`: scripts for extensions (the `holo.js_eval` import and JS module runners).
//! - `jar`: cookies earned in the app's web view, added to those requests.
//! - `instance`: one module running on its own thread, one command at a time.
//! - `index`: the list format extensions are installed from.
//! - `store`: installed modules on disk.
//! - `engine`: all of it together, as the app uses it.

pub mod anime;
pub mod challenge;
pub mod engine;
pub mod episodes;
pub mod html;
pub mod img;
pub mod index;
pub mod jar;
pub mod js;
pub mod lnreader;
pub mod instance;
pub mod net;
pub mod store;
pub mod stream;
#[doc(hidden)]
pub mod testing;
pub mod vm;

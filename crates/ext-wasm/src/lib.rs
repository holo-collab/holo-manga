//! Mihon extensions converted ahead of time to WebAssembly, run inside the app by the wasm3
//! interpreter (no executable memory is made, no separate process is started). Used where the
//! Java helper or Android cannot run: the iPhone app. Its tests run on any system.
//!
//! - `vm`: the interpreter and the module's imports.
//! - `net`: the module's web requests, sent with the app's web code.
//! - `js`: scripts for extensions (the `holo.js_eval` import), run by an engine the app supplies.
//! - `jar`: cookies earned in the app's web view, added to those requests.
//! - `instance`: one module running on its own thread, one command at a time.
//! - `index`: the list format extensions are installed from.
//! - `store`: installed modules on disk.
//! - `engine`: all of it together, as the app uses it.

pub mod challenge;
pub mod engine;
pub mod img;
pub mod index;
pub mod jar;
pub mod js;
pub mod instance;
pub mod net;
pub mod store;
#[doc(hidden)]
pub mod testing;
pub mod vm;

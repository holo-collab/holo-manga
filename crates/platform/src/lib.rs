//! Graphics for Holo Manga (`manga-reader-rs`): the renderer, page drawing and fonts work
//! on any system with OpenGL ES 3 (or a translation of it); `gl_surface` is the phone's screen.

pub mod fonts;
#[cfg(not(feature = "wgpu"))]
#[path = "gpu_gl.rs"]
pub mod gpu;
#[cfg(feature = "wgpu")]
#[path = "gpu_wgpu.rs"]
pub mod gpu;
pub use gpu::Gl;
#[cfg(feature = "wgpu")]
mod nis_coef;
#[cfg(target_os = "android")]
pub mod gl_surface;
pub mod holo;
pub mod page_pass;
pub mod render;

//! Graphics for Holo Manga (`manga-reader-rs`): delegates shared UI/render primitives to
//! `holo-glass-platform`, keeping Manga-only HDR, upscaling, `holo`, and `page_pass`.

#[cfg(target_os = "android")]
pub use holo_glass_platform::gl_surface;
pub use holo_glass_platform::{AutoTierGuard, GlassTier, classify_gpu, fonts, render, tier};

pub mod gpu;
pub use gpu::Gl;
#[cfg(feature = "wgpu")]
mod nis_coef;
pub mod holo;
pub mod page_pass;

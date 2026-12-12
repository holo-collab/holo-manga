//! The desktop app's video engine, with mpv's engine inside, and NVIDIA's RTX Video Super
//! Resolution and Frame Generation for it and for pages. NVIDIA's libraries are downloaded
//! when first chosen, not shipped.
pub mod cuda;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub mod engine;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub mod ff;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub mod holo_backend;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub mod mpv;
pub mod page;
pub mod subqueue;
pub mod vfx;
pub mod wasapi;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub mod wgl_dx;

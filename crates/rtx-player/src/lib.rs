//! The desktop app's video engine, with mpv's engine inside, and NVIDIA's RTX Video Super
//! Resolution and Frame Generation for it and for pages. NVIDIA's libraries are downloaded
//! when first chosen, not shipped.
pub mod anime4k_wgpu;
pub mod cuda;
pub mod engine;
pub mod ff;
pub mod holo_backend;
pub mod holo_session;
pub mod holo_sw_backend;
pub mod holo_wgpu_backend;
pub mod libass_win;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub mod mpv;
pub mod page;
pub mod smooth_wgpu;
pub mod subqueue;
pub mod vfx;
pub mod video_wgpu;
pub mod vk_d3d11;
pub mod hw_interop;
pub mod wasapi;
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub mod wgl_dx;

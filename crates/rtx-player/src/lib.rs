//! NVIDIA's RTX Video Super Resolution and Frame Generation for the app: pages on Linux and
//! Windows, and on Linux a video player that runs them on each frame. NVIDIA's libraries are
//! downloaded when first chosen, not shipped.
pub mod cuda;
#[cfg(target_os = "linux")]
pub mod mpv;
pub mod page;
#[cfg(target_os = "linux")]
pub mod play;
pub mod vfx;

//! The desktop app's video player, with mpv's engine inside, and NVIDIA's RTX Video Super
//! Resolution and Frame Generation for it and for pages. NVIDIA's libraries are downloaded
//! when first chosen, not shipped.
pub mod cuda;
#[cfg(any(target_os = "linux", windows))]
pub mod mpv;
pub mod page;
#[cfg(any(target_os = "linux", windows))]
pub mod play;
pub mod vfx;

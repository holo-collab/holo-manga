//! GPU backend shared with `holo-glass-platform`, extended with Manga-only video upscaling and HDR.

pub use holo_glass_platform::gpu::*;

#[cfg(feature = "wgpu")]
#[path = "upscale.rs"]
mod upscale;
#[cfg(feature = "wgpu")]
pub use upscale::{Upscaler, VideoUpscale};

#[cfg(feature = "wgpu")]
#[path = "hdr.rs"]
mod hdr;
#[cfg(feature = "wgpu")]
pub use hdr::{HdrFrame, HdrOut};

#[cfg(all(feature = "wgpu", any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim")))))]
#[path = "metalfx.rs"]
mod metalfx;
#[cfg(all(feature = "wgpu", any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim")))))]
pub use metalfx::MetalFx;

#[cfg(all(feature = "wgpu", any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim")))))]
#[path = "apple_sr.rs"]
mod apple_sr;
#[cfg(all(feature = "wgpu", any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim")))))]
pub use apple_sr::AppleAiVideo;

/// True when Apple's real-time VideoToolbox AI video upscaler is supported on this OS and chip.
pub fn apple_ai_video_supported() -> bool {
    #[cfg(all(feature = "wgpu", any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim")))))]
    {
        return apple_sr::supported();
    }
    #[cfg(not(all(feature = "wgpu", any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))))]
    false
}

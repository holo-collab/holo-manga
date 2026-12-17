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

/// Builds a standard non-sRGB 8-bit `Fifo`/`Opaque` surface configuration with 2-frame latency.
#[cfg(feature = "wgpu")]
pub fn unorm_surface_config(
    adapter: &wgpu::Adapter,
    surface: &wgpu::Surface<'_>,
    width: u32,
    height: u32,
) -> Option<(wgpu::SurfaceConfiguration, wgpu::SurfaceCapabilities)> {
    let mut config = surface.get_default_config(adapter, width.max(1), height.max(1))?;
    let caps = surface.get_capabilities(adapter);
    // Plain 8-bit colour, not the sRGB kind: the app's colours are already final.
    config.format = [wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureFormat::Rgba8Unorm]
        .into_iter()
        .find(|f| caps.formats.contains(f))
        .unwrap_or(config.format.remove_srgb_suffix());
    config.present_mode = wgpu::PresentMode::Fifo;
    config.alpha_mode = wgpu::CompositeAlphaMode::Opaque;
    config.desired_maximum_frame_latency = 2;
    Some((config, caps))
}

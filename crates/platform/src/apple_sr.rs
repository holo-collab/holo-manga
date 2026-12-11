//! Apple VideoToolbox AI real-time video upscaling (`VTLowLatencySuperResolutionScaler`),
//! reached through wgpu's own Metal device, queue and textures on macOS 26+ / iOS 26+.

use super::Gl;
use objc2::Message;
use objc2::rc::Retained;
use std::ffi::c_void;

type Metal = wgpu::hal::api::Metal;

unsafe extern "C" {
    fn apple_vt_llsr_supported() -> i32;
    fn apple_vt_llsr_pick_scale(in_w: u32, in_h: u32, want_w: u32, want_h: u32, out_w: *mut u32, out_h: *mut u32) -> f32;
    fn apple_vt_llsr_create(mtl_device_ptr: *mut c_void, in_w: u32, in_h: u32, scale: f32, out_w: *mut u32, out_h: *mut u32) -> *mut c_void;
    fn apple_vt_llsr_run(handle: *mut c_void, mtl_queue_ptr: *mut c_void, src_tex_ptr: *mut c_void, dst_tex_ptr: *mut c_void, pts_idx: i64) -> i32;
    fn apple_vt_llsr_destroy(handle: *mut c_void);
}

/// True when Apple's real-time VideoToolbox AI scaler is supported on this OS and chip.
pub fn supported() -> bool {
    // SAFETY: plain read-only OS/hardware availability query.
    unsafe { apple_vt_llsr_supported() != 0 }
}

/// Picks the best supported AI scale factor and exact output resolution for `from -> to`,
/// or `None` when the input size has no supported AI scale factor (for example 1080p on M2).
pub fn pick_scale(from: (u32, u32), to: (u32, u32)) -> Option<(f32, (u32, u32))> {
    let (mut ow, mut oh) = (0u32, 0u32);
    // SAFETY: writes into `ow`/`oh` only when returning a positive scale.
    let sf = unsafe { apple_vt_llsr_pick_scale(from.0, from.1, to.0, to.1, &mut ow, &mut oh) };
    (sf > 1.0 && ow > 0 && oh > 0).then_some((sf, (ow, oh)))
}

/// Active VideoToolbox AI video upscaling session bound to one input size and scale factor.
pub struct AppleAiVideo {
    raw: *mut c_void,
    pub from: (u32, u32),
    pub to: (u32, u32),
    pub scale: f32,
    frame: i64,
}

impl AppleAiVideo {
    /// Starts an AI upscaling session on `gl`'s Metal device, or `None` if unavailable.
    pub fn new(gl: &Gl, from: (u32, u32), scale: f32) -> Option<AppleAiVideo> {
        // SAFETY: `dev` guard keeps the Metal device reference alive across `apple_vt_llsr_create`.
        let dev = unsafe { gl.device.as_hal::<Metal>() }?;
        let raw_dev = Retained::as_ptr(dev.raw_device()) as *mut c_void;
        let (mut ow, mut oh) = (0u32, 0u32);
        // SAFETY: valid Metal device pointer and writable `ow`/`oh`.
        let raw = unsafe { apple_vt_llsr_create(raw_dev, from.0, from.1, scale, &mut ow, &mut oh) };
        drop(dev);
        if raw.is_null() {
            return None;
        }
        Some(AppleAiVideo { raw, from, to: (ow, oh), scale, frame: 0 })
    }

    /// Encodes RGBA->NV12, AI Super-Resolution, and NV12->RGBA into Metal's command queue.
    pub fn run(&mut self, gl: &Gl, src: &wgpu::Texture, dst: &wgpu::Texture) -> bool {
        // Pending texture uploads on wgpu's queue must land before our Metal command buffer runs.
        gl.queue.submit([]);
        // SAFETY: each wgpu `as_hal` guard is held only long enough to retain its underlying Objective-C pointer.
        unsafe {
            let Some(queue) = gl.queue.as_hal::<Metal>().map(|q| q.as_raw().retain()) else {
                return false;
            };
            let Some(s) = src.as_hal::<Metal>().map(|t| t.raw_handle().retain()) else {
                return false;
            };
            let Some(d) = dst.as_hal::<Metal>().map(|t| t.raw_handle().retain()) else {
                return false;
            };
            let ok = apple_vt_llsr_run(
                self.raw,
                Retained::as_ptr(&queue) as *mut c_void,
                Retained::as_ptr(&s) as *mut c_void,
                Retained::as_ptr(&d) as *mut c_void,
                self.frame,
            ) != 0;
            self.frame = self.frame.wrapping_add(1);
            ok
        }
    }
}

impl Drop for AppleAiVideo {
    fn drop(&mut self) {
        // SAFETY: `self.raw` came from `apple_vt_llsr_create` and is released once here.
        unsafe { apple_vt_llsr_destroy(self.raw) };
    }
}

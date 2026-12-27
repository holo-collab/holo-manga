//! Native FP16 MPSGraph XLSR 4x page upscaler + Accelerate vImage resizer on macOS & iOS.

#[cfg(any(target_os = "macos", target_os = "ios"))]
use std::ffi::{CStr, c_char, c_void};

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub const APPLE_XLSR_TILE_W: usize = 768;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub const APPLE_XLSR_TILE_H: usize = 568;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub const APPLE_XLSR_OVERLAP: usize = 8;

#[cfg(any(target_os = "macos", target_os = "ios"))]
const WEIGHT_NAMES: [&str; 22] = [
    "residual.weight", "residual.bias",
    "cnn.0.weight", "cnn.0.bias",
    "cnn.2.weight", "cnn.2.bias",
    "cnn.3.net.0.weight", "cnn.3.net.0.bias",
    "cnn.3.net.2.weight", "cnn.3.net.2.bias",
    "cnn.4.net.0.weight", "cnn.4.net.0.bias",
    "cnn.4.net.2.weight", "cnn.4.net.2.bias",
    "cnn.5.net.0.weight", "cnn.5.net.0.bias",
    "cnn.5.net.2.weight", "cnn.5.net.2.bias",
    "tail.0.weight", "tail.0.bias",
    "tail.2.weight", "tail.2.bias",
];

#[cfg(any(target_os = "macos", target_os = "ios"))]
unsafe extern "C" {
    fn holo_apple_xlsr_create(
        weights: *const f32,
        weight_count: usize,
        tile_w: u32,
        tile_h: u32,
        dev_name_out: *mut c_char,
        dev_name_cap: usize,
    ) -> *mut c_void;
    fn holo_apple_xlsr_run_tile(
        handle: *mut c_void,
        rgba_in: *const u8,
        tw: u32,
        th: u32,
        rgba_out: *mut u8,
    ) -> i32;
    fn holo_apple_xlsr_destroy(handle: *mut c_void);
    fn holo_apple_vimage_resize(
        src: *const u8,
        sw: u32,
        sh: u32,
        dst: *mut u8,
        dw: u32,
        dh: u32,
    ) -> i32;
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub struct AppleXlsr {
    raw: *mut c_void,
    pub device_name: String,
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
// SAFETY: `HoloAppleXlsrSession` is owned and invoked strictly sequentially on the `holo-sharpen` worker thread.
unsafe impl Send for AppleXlsr {}

#[cfg(any(target_os = "macos", target_os = "ios"))]
impl AppleXlsr {
    pub fn open(onnx_bytes: &[u8]) -> Result<AppleXlsr, String> {
        let g = holo_infer::onnx::parse(onnx_bytes)?;
        let mut packed = Vec::with_capacity(28016);
        for name in WEIGHT_NAMES {
            let t = g.weights.get(name).ok_or_else(|| format!("missing XLSR weight {name}"))?;
            packed.extend_from_slice(&t.data);
        }
        let mut dev_buf = [0 as c_char; 128];
        // SAFETY: `packed` is valid for the duration of `holo_apple_xlsr_create` (copied into MPSGraph constants).
        let raw = unsafe {
            holo_apple_xlsr_create(
                packed.as_ptr(),
                packed.len(),
                APPLE_XLSR_TILE_W as u32,
                APPLE_XLSR_TILE_H as u32,
                dev_buf.as_mut_ptr(),
                dev_buf.len(),
            )
        };
        if raw.is_null() {
            return Err("MPSGraph XLSR session failed to initialize".into());
        }
        let device_name = unsafe { CStr::from_ptr(dev_buf.as_ptr()) }.to_string_lossy().into_owned();
        Ok(AppleXlsr { raw, device_name })
    }

    pub fn run_tile(&mut self, rgba_in: &[u8], tw: usize, th: usize) -> Result<Vec<u8>, String> {
        if rgba_in.len() < tw * th * 4 {
            return Err("XLSR tile input smaller than dimensions".into());
        }
        let mut out = vec![0u8; (tw * 4) * (th * 4) * 4];
        // SAFETY: `rgba_in` has `tw * th * 4` bytes and `out` has `(tw*4)*(th*4)*4` bytes.
        let ok = unsafe {
            holo_apple_xlsr_run_tile(self.raw, rgba_in.as_ptr(), tw as u32, th as u32, out.as_mut_ptr())
        };
        if ok == 0 {
            return Err("MPSGraph XLSR tile execution failed".into());
        }
        Ok(out)
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
impl Drop for AppleXlsr {
    fn drop(&mut self) {
        // SAFETY: `self.raw` was allocated by `holo_apple_xlsr_create` and is released once here.
        unsafe { holo_apple_xlsr_destroy(self.raw) };
    }
}

/// Fast Accelerate `vImageScale_ARGB8888` RGBA8 resize on Apple (NEON/AMX SIMD).
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub fn vimage_resize_rgba(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Option<Vec<u8>> {
    let need = (sw as usize).checked_mul(sh as usize)?.checked_mul(4)?;
    if src.len() < need || dw == 0 || dh == 0 {
        return None;
    }
    let out_len = (dw as usize).checked_mul(dh as usize)?.checked_mul(4)?;
    let mut dst = vec![0u8; out_len];
    // SAFETY: input & output slices match exact byte lengths for `sw x sh x 4` and `dw x dh x 4`.
    let ok = unsafe { holo_apple_vimage_resize(src.as_ptr(), sw, sh, dst.as_mut_ptr(), dw, dh) };
    (ok != 0).then_some(dst)
}

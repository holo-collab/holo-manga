//! Apple VideoToolbox 4x AI image super-resolution (`VTSuperResolutionScalerConfiguration`),
//! available on macOS 26+ and physical iOS 26+ devices.

#[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
use std::ffi::{CStr, c_char, c_void};

#[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
unsafe extern "C" {
    fn apple_vt_img_sr_supported() -> i32;
    fn apple_vt_img_sr_create(tile: u32, err_buf: *mut c_char, err_len: usize) -> *mut c_void;
    fn apple_vt_img_sr_run_tile(handle: *mut c_void, rgba_in: *const u8, tw: u32, th: u32, rgba_out: *mut u8, err_buf: *mut c_char, err_len: usize) -> i32;
    fn apple_vt_img_sr_destroy(handle: *mut c_void);
}

/// True when Apple VideoToolbox 4x AI image super-resolution is supported on this OS and device.
pub fn supported() -> bool {
    #[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
    {
        // SAFETY: plain read-only OS/hardware availability check.
        return unsafe { apple_vt_img_sr_supported() != 0 };
    }
    #[cfg(not(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim")))))]
    false
}

/// Active VideoToolbox image super-resolution session sized for tiles up to `tile x tile`.
#[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
pub struct AppleSr {
    raw: *mut c_void,
}

#[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
// SAFETY: `HoloVtImgSrSession` is only ever used on the single `holo-sharpen` worker thread at a time.
unsafe impl Send for AppleSr {}

#[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
impl AppleSr {
    /// Opens a `tile x tile -> (tile*4) x (tile*4)` session, downloading Apple's ML model if required.
    pub fn open(tile: usize) -> Result<AppleSr, String> {
        let mut err = [0 as c_char; 512];
        // SAFETY: passes valid error buffer and positive tile size.
        let raw = unsafe { apple_vt_img_sr_create(tile as u32, err.as_mut_ptr(), err.len()) };
        if raw.is_null() {
            let msg = unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned();
            return Err(if msg.is_empty() { "Apple AI session failed to start".into() } else { msg });
        }
        Ok(AppleSr { raw })
    }

    /// Upscales one `tw x th` RGBA8 tile (`tw <= tile`, `th <= tile`) by 4x.
    pub fn run_tile(&mut self, rgba_in: &[u8], tw: usize, th: usize) -> Result<Vec<u8>, String> {
        let expected_in = tw * th * 4;
        if rgba_in.len() < expected_in {
            return Err("tile buffer smaller than dimensions".into());
        }
        let mut out = vec![0u8; tw * 4 * th * 4 * 4];
        let mut err = [0 as c_char; 512];
        // SAFETY: `rgba_in` holds at least `tw * th * 4` bytes and `out` holds `(tw*4)*(th*4)*4` bytes.
        let ok = unsafe {
            apple_vt_img_sr_run_tile(self.raw, rgba_in.as_ptr(), tw as u32, th as u32, out.as_mut_ptr(), err.as_mut_ptr(), err.len())
        };
        if ok == 0 {
            let msg = unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().into_owned();
            return Err(if msg.is_empty() { "Apple AI tile upscaling failed".into() } else { msg });
        }
        Ok(out)
    }
}

#[cfg(any(target_os = "macos", all(target_os = "ios", not(target_abi = "sim"))))]
impl Drop for AppleSr {
    fn drop(&mut self) {
        // SAFETY: `self.raw` came from `apple_vt_img_sr_create` and is released once here.
        unsafe { apple_vt_img_sr_destroy(self.raw) };
    }
}

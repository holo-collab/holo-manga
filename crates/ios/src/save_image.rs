//! Save a page image to the iPhone Photos library via `csrc/save_image.m`.

#[cfg(target_os = "ios")]
mod imp {
    use std::ffi::{CStr, CString, c_char, c_int, c_void};
    use std::sync::mpsc::{self, Sender};
    use std::time::Duration;

    unsafe extern "C" {
        fn hsi_save_photo(
            bytes: *const u8,
            len: usize,
            filename: *const c_char,
            ctx: *mut c_void,
            done: extern "C" fn(*mut c_void, c_int, *const c_char),
        );
    }

    extern "C" fn on_done(ctx: *mut c_void, ok: c_int, err: *const c_char) {
        let tx = unsafe { Box::from_raw(ctx as *mut Sender<Result<(), String>>) };
        let res = if ok != 0 {
            Ok(())
        } else {
            let msg = if err.is_null() {
                "Photos save failed".to_string()
            } else {
                unsafe { CStr::from_ptr(err) }.to_string_lossy().into_owned()
            };
            Err(msg)
        };
        let _ = tx.send(res);
    }

    pub fn save_to_photos(bytes: &[u8], filename: &str) -> Result<(), String> {
        let cname = CString::new(filename.replace('\0', "")).map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::channel::<Result<(), String>>();
        let ctx = Box::into_raw(Box::new(tx)) as *mut c_void;
        unsafe { hsi_save_photo(bytes.as_ptr(), bytes.len(), cname.as_ptr(), ctx, on_done) };
        rx.recv_timeout(Duration::from_secs(60))
            .map_err(|_| "Timed out waiting to save to Photos".to_string())?
    }
}

#[cfg(not(target_os = "ios"))]
mod imp {
    pub fn save_to_photos(_bytes: &[u8], _filename: &str) -> Result<(), String> {
        Err("Photos unavailable".to_string())
    }
}

pub use imp::save_to_photos;

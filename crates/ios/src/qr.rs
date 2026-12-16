//! Native iOS QR scanner bridge (`csrc/qr.m`).

#[cfg(target_os = "ios")]
mod imp {
    use std::ffi::{CStr, CString, c_char, c_int};

    unsafe extern "C" {
        fn hqr_open(
            title: *const c_char,
            cancel: *const c_char,
            manual: *const c_char,
            no_cam: *const c_char,
            denied: *const c_char,
            done: extern "C" fn(*const c_char, c_int),
        ) -> c_int;
    }

    extern "C" fn on_done(code: *const c_char, manual_requested: c_int) {
        if manual_requested != 0 {
            crate::uikit::post(crate::uikit::Ev::QrManual);
            crate::uikit::wake();
            return;
        }
        if !code.is_null() {
            let s = unsafe { CStr::from_ptr(code) }.to_string_lossy().into_owned();
            if !s.trim().is_empty() {
                crate::uikit::post(crate::uikit::Ev::QrScanned(s));
                crate::uikit::wake();
            }
        }
    }

    pub fn open(title: &str, cancel: &str, manual: &str, no_cam: &str, denied: &str) -> bool {
        let Ok(t) = CString::new(title.replace('\0', "")) else { return false };
        let Ok(c) = CString::new(cancel.replace('\0', "")) else { return false };
        let Ok(m) = CString::new(manual.replace('\0', "")) else { return false };
        let Ok(n) = CString::new(no_cam.replace('\0', "")) else { return false };
        let Ok(d) = CString::new(denied.replace('\0', "")) else { return false };
        unsafe { hqr_open(t.as_ptr(), c.as_ptr(), m.as_ptr(), n.as_ptr(), d.as_ptr(), on_done) != 0 }
    }
}

#[cfg(not(target_os = "ios"))]
mod imp {
    pub fn open(_title: &str, _cancel: &str, _manual: &str, _no_cam: &str, _denied: &str) -> bool {
        false
    }
}

pub use imp::open;

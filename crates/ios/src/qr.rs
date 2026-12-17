//! Native iOS QR scanner bridge (`csrc/qr.m`).

#[cfg(target_os = "ios")]
mod imp {
    use std::ffi::{CStr, CString, c_char, c_int};
    use std::sync::{Mutex, OnceLock};

    use holo_sync_client::qr_fountain::{QrDecodeStatus, QrFountainDecoder};

    const OFFLINE_DONE_MARKER: &str = "__HOLO_OFFLINE_BACKUP__";

    struct QrStreamSession {
        decoder: QrFountainDecoder,
        completed: Option<Vec<u8>>,
    }

    static QR_STREAM: OnceLock<Mutex<QrStreamSession>> = OnceLock::new();

    fn qr_stream() -> &'static Mutex<QrStreamSession> {
        QR_STREAM.get_or_init(|| {
            Mutex::new(QrStreamSession {
                decoder: QrFountainDecoder::new(),
                completed: None,
            })
        })
    }

    unsafe extern "C" {
        fn hqr_open(
            title: *const c_char,
            cancel: *const c_char,
            manual: *const c_char,
            no_cam: *const c_char,
            denied: *const c_char,
            done: extern "C" fn(*const c_char, c_int),
            on_frame: extern "C" fn(*const c_char, *mut c_char, c_int, *mut f32) -> c_int,
        ) -> c_int;
    }

    extern "C" fn on_frame(
        code: *const c_char,
        status_buf: *mut c_char,
        status_cap: c_int,
        progress_out: *mut f32,
    ) -> c_int {
        if code.is_null() {
            return 0;
        }
        let s = unsafe { CStr::from_ptr(code) }.to_string_lossy();
        let trimmed = s.trim();
        if !QrFountainDecoder::is_fountain_frame(trimmed) {
            return 0;
        }
        let Ok(mut slot) = qr_stream().lock() else { return 0 };
        match slot.decoder.feed(trimmed) {
            Ok(QrDecodeStatus::Progress { solved, total, .. }) => {
                let pct = if total > 0 { (solved * 100 / total).min(100) } else { 0 };
                if !progress_out.is_null() {
                    unsafe {
                        *progress_out = (solved as f32 / total.max(1) as f32).clamp(0.0, 1.0);
                    }
                }
                if !status_buf.is_null() && status_cap > 1 {
                    let msg = format!("Receiving offline backup: {solved} / {total} ({pct}%)");
                    let bytes = msg.as_bytes();
                    let n = bytes.len().min((status_cap as usize).saturating_sub(1));
                    unsafe {
                        std::ptr::copy_nonoverlapping(bytes.as_ptr(), status_buf as *mut u8, n);
                        *status_buf.add(n) = 0;
                    }
                }
                1
            }
            Ok(QrDecodeStatus::Complete { bytes, .. }) => {
                slot.completed = Some(bytes);
                slot.decoder.reset();
                2
            }
            Err(_) => 1,
        }
    }

    extern "C" fn on_done(code: *const c_char, manual_requested: c_int) {
        if manual_requested != 0 {
            crate::uikit::post(crate::uikit::Ev::QrManual);
            crate::uikit::wake();
            return;
        }
        if !code.is_null() {
            let s = unsafe { CStr::from_ptr(code) }.to_string_lossy().into_owned();
            if s == OFFLINE_DONE_MARKER {
                if let Ok(mut slot) = qr_stream().lock() {
                    if let Some(bytes) = slot.completed.take() {
                        crate::uikit::post(crate::uikit::Ev::OfflineQrBackup(bytes));
                        crate::uikit::wake();
                    }
                }
                return;
            }
            if !s.trim().is_empty() {
                crate::uikit::post(crate::uikit::Ev::QrScanned(s));
                crate::uikit::wake();
            }
        }
    }

    pub fn open(title: &str, cancel: &str, manual: &str, no_cam: &str, denied: &str) -> bool {
        // Keep partial multi-QR fountain decoder progress across accidental closes;
        // only clear any stale completed buffer.
        if let Ok(mut slot) = qr_stream().lock() {
            slot.completed = None;
        }
        let Ok(t) = CString::new(title.replace('\0', "")) else { return false };
        let Ok(c) = CString::new(cancel.replace('\0', "")) else { return false };
        let Ok(m) = CString::new(manual.replace('\0', "")) else { return false };
        let Ok(n) = CString::new(no_cam.replace('\0', "")) else { return false };
        let Ok(d) = CString::new(denied.replace('\0', "")) else { return false };
        unsafe {
            hqr_open(t.as_ptr(), c.as_ptr(), m.as_ptr(), n.as_ptr(), d.as_ptr(), on_done, on_frame) != 0
        }
    }
}

#[cfg(not(target_os = "ios"))]
mod imp {
    pub fn open(_title: &str, _cancel: &str, _manual: &str, _no_cam: &str, _denied: &str) -> bool {
        false
    }
}

pub use imp::open;

//! The private library's lock on iPhone: Face ID unlock (the vault's key kept in the keychain behind
//! the face, `csrc/privacy.m`) and the cover over the app in the task switcher.

use std::sync::Mutex;

/// What the system said to a Face ID request: (kind, the key when there is one, words).
/// Kinds follow the shared app's: 1 turned on, 2 unlocked, 3 try the password, 0 stopped.
pub type Answer = (i32, Option<Vec<u8>>, String);

static ANSWERS: Mutex<Vec<Answer>> = Mutex::new(Vec::new());

/// The answers that came since the last call.
pub fn take() -> Vec<Answer> {
    std::mem::take(&mut *ANSWERS.lock().unwrap())
}

#[cfg(target_os = "ios")]
mod sys {
    use super::ANSWERS;
    use std::ffi::{CStr, CString, c_char, c_int};
    unsafe extern "C" {
        fn hbio_can(why: *mut c_char, cap: usize) -> c_int;
        fn hbio_has() -> c_int;
        fn hbio_has_status() -> c_int;
        fn hbio_clear();
        fn hbio_enroll(key: *const u8, len: c_int, reason: *const c_char, cb: extern "C" fn(c_int, *const u8, c_int, *const c_char));
        fn hbio_unlock(reason: *const c_char, cb: extern "C" fn(c_int, *const u8, c_int, *const c_char));
        fn hs_secure(on: c_int);
        fn hs_test_cover(on: c_int) -> c_int;
    }
    extern "C" fn answer(kind: c_int, key: *const u8, len: c_int, err: *const c_char) {
        let key = (!key.is_null() && len > 0).then(|| unsafe { std::slice::from_raw_parts(key, len as usize) }.to_vec());
        let err = if err.is_null() { String::new() } else { unsafe { CStr::from_ptr(err) }.to_string_lossy().into_owned() };
        ANSWERS.lock().unwrap().push((kind, key, err));
        crate::uikit::wake();
    }
    pub fn can() -> (bool, String) {
        let mut b = vec![0 as c_char; 256];
        let ok = unsafe { hbio_can(b.as_mut_ptr(), b.len()) } != 0;
        (ok, unsafe { CStr::from_ptr(b.as_ptr()) }.to_string_lossy().into_owned())
    }
    pub fn has() -> bool {
        unsafe { hbio_has() != 0 }
    }
    pub fn has_status() -> (bool, i32) {
        let s = unsafe { hbio_has_status() };
        (s == 0 || s == -25308, s)
    }
    pub fn clear() {
        unsafe { hbio_clear() }
    }
    pub fn enroll(key: &[u8], reason: &str) {
        let reason = CString::new(reason).unwrap_or_default();
        unsafe { hbio_enroll(key.as_ptr(), key.len() as c_int, reason.as_ptr(), answer) }
    }
    pub fn unlock(reason: &str) {
        let reason = CString::new(reason).unwrap_or_default();
        unsafe { hbio_unlock(reason.as_ptr(), answer) }
    }
    pub fn secure(on: bool) {
        unsafe { hs_secure(on as c_int) }
    }
    pub fn test_cover(on: bool) -> bool {
        unsafe { hs_test_cover(on as c_int) != 0 }
    }
}

#[cfg(not(target_os = "ios"))]
mod sys {
    pub fn can() -> (bool, String) {
        (false, "not an iPhone".into())
    }
    pub fn has() -> bool {
        false
    }
    pub fn has_status() -> (bool, i32) {
        (false, -25300)
    }
    pub fn clear() {}
    pub fn enroll(_: &[u8], _: &str) {}
    pub fn unlock(_: &str) {}
    pub fn secure(_: bool) {}
    pub fn test_cover(_: bool) -> bool {
        false
    }
}

pub use sys::{can, clear, enroll, has, has_status, secure, test_cover, unlock};

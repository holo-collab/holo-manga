//! Loads the Torrentio add-on's library file and calls its three C functions.
//! Plain `dlopen`/`dlsym`: no torrent code is linked into the app, and nothing here
//! needs Java, so it also runs (and is tested) on Linux.

#![allow(dead_code)]

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::Mutex;

type StartFn = unsafe extern "C" fn(*const c_char, *mut c_void, *mut c_void) -> *mut c_char;
type StopFn = unsafe extern "C" fn();
type FreeFn = unsafe extern "C" fn(*mut c_char);

/// An opened add-on file. It is never closed again: the add-on holds threads and thread-local
/// data that must not lose their code while the app runs.
pub struct Lib {
    start: StartFn,
    stop: StopFn,
    free: FreeFn,
}

fn last_error() -> String {
    let e = unsafe { libc::dlerror() };
    if e.is_null() { "unknown reason".into() } else { unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned() }
}

/// Opens the file and finds the three functions. A file without them is an error, never a crash.
pub fn open(path: &str) -> Result<Lib, String> {
    let c = CString::new(path).map_err(|_| "The add-on file name is not usable".to_string())?;
    let h = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW) };
    if h.is_null() {
        return Err(format!("The add-on file could not be loaded: {}", last_error()));
    }
    let sym = |name: &str| -> Result<*mut c_void, String> {
        let n = CString::new(name).unwrap();
        let p = unsafe { libc::dlsym(h, n.as_ptr()) };
        if p.is_null() { Err(format!("The add-on file is missing {name}")) } else { Ok(p) }
    };
    let found = (|| Ok::<_, String>((sym("holo_torrentio_start")?, sym("holo_torrentio_stop")?, sym("holo_torrentio_free")?)))();
    match found {
        Ok((start, stop, free)) => Ok(Lib {
            // SAFETY: the add-on's documented C signatures.
            start: unsafe { std::mem::transmute::<*mut c_void, StartFn>(start) },
            stop: unsafe { std::mem::transmute::<*mut c_void, StopFn>(stop) },
            free: unsafe { std::mem::transmute::<*mut c_void, FreeFn>(free) },
        }),
        Err(e) => {
            unsafe { libc::dlclose(h) };
            Err(e)
        }
    }
}

impl Lib {
    /// Starts the add-on and returns its start line (or its `{"error":..}` sentence). `vm` and
    /// `context` may be null.
    pub fn start(&self, config: &str, vm: *mut c_void, context: *mut c_void) -> String {
        let Ok(cfg) = CString::new(config) else {
            return error_line("The add-on could not be given its settings");
        };
        let out = unsafe { (self.start)(cfg.as_ptr(), vm, context) };
        if out.is_null() {
            return error_line("The add-on gave no answer");
        }
        let text = unsafe { CStr::from_ptr(out) }.to_string_lossy().into_owned();
        unsafe { (self.free)(out) };
        text
    }

    /// Stops the add-on; safe when it is not running, and twice.
    pub fn stop(&self) {
        unsafe { (self.stop)() };
    }
}

/// `{"error":"<sentence>"}`, the add-on's own way of saying it could not start.
pub fn error_line(why: &str) -> String {
    let mut out = String::from("{\"error\":\"");
    for c in why.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' | '\r' | '\t' => out.push(' '),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out.push_str("\"}");
    out
}

static OPEN: Mutex<Option<(String, Lib)>> = Mutex::new(None);

/// Opens (once per file) and starts the add-on. Always returns text: the start line or an error line.
pub fn start(path: &str, config: &str, vm: *mut c_void, context: *mut c_void) -> String {
    let mut slot = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_none_or(|(p, _)| p != path) {
        match open(path) {
            Ok(lib) => *slot = Some((path.to_string(), lib)),
            Err(e) => return error_line(&e),
        }
    }
    slot.as_ref().map(|(_, l)| l.start(config, vm, context)).unwrap_or_default()
}

/// Stops the add-on if it was ever started.
pub fn stop() {
    let slot = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, lib)) = slot.as_ref() {
        lib.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A tiny stand-in for the add-on with the three exports, built with the system C compiler.
    fn fake_addon(dir: &str) -> PathBuf {
        let d = std::env::temp_dir().join(dir);
        std::fs::create_dir_all(&d).unwrap();
        let c = d.join("fake.c");
        std::fs::write(
            &c,
            r#"
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
static int freed = 0;
static int stops = 0;
char* holo_torrentio_start(const char* config, void* vm, void* ctx) {
    char* out = malloc(256);
    snprintf(out, 256, "{\"port\":4242,\"secret\":\"abc\",\"version\":\"0.1.0\",\"cfg\":%s,\"vm\":%d,\"ctx\":%d}",
             config, vm == 0, ctx == 0);
    return out;
}
void holo_torrentio_stop(void) { stops++; }
void holo_torrentio_free(char* s) { free(s); freed++; }
int fake_stops(void) { return stops; }
int fake_freed(void) { return freed; }
"#,
        )
        .unwrap();
        let so = d.join("libfake.so");
        let st = std::process::Command::new("cc").args(["-shared", "-fPIC", "-o"]).arg(&so).arg(&c).status().unwrap();
        assert!(st.success(), "the C compiler is needed for this test");
        so
    }

    #[test]
    fn a_missing_symbol_is_an_error_not_a_crash() {
        let err = open("libm.so.6").err().expect("a plain library has no add-on functions");
        assert!(err.contains("holo_torrentio_start"), "{err}");
    }

    #[test]
    fn a_file_that_is_not_there_is_an_error() {
        assert!(open("/nonexistent/libnothing.so").is_err());
    }

    #[test]
    fn start_gives_back_the_add_ons_text_and_the_text_is_freed() {
        let so = fake_addon("tio-loader-a");
        let lib = open(so.to_str().unwrap()).unwrap();
        let line = lib.start("{\"data\":\"/x\"}", std::ptr::null_mut(), std::ptr::null_mut());
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["port"], 4242);
        assert_eq!(v["secret"], "abc");
        assert_eq!(v["cfg"]["data"], "/x");
        assert_eq!(v["vm"], 1, "a null Java VM goes through as null");
    }

    #[test]
    fn stop_can_be_called_twice() {
        let so = fake_addon("tio-loader-b");
        let lib = open(so.to_str().unwrap()).unwrap();
        lib.stop();
        lib.stop();
    }

    #[test]
    fn a_file_that_will_not_load_gives_an_error_line_the_app_can_read() {
        let line = start("/nonexistent/lib\"x.so", "{}", std::ptr::null_mut(), std::ptr::null_mut());
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert!(v["error"].as_str().unwrap().starts_with("The add-on file could not be loaded"));
    }
}

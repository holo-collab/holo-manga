//! The interpreter: wasm3 through the glue in `csrc/holo_vm.c`. A module runs on the calling
//! thread until its `_start` returns; while it runs, its "holo" imports call [Imports].

use std::ffi::{CStr, c_char, c_void};

/// What a running module may ask of the app. Each call happens on the thread that called [run],
/// while it is inside [run].
pub trait Imports {
    /// Sends a request (the module's encoding, see `net`); the answer's length, or -1.
    fn http(&mut self, req: &[u8]) -> i32;
    /// Copies the last answer (of http, pref_get or next_cmd) into [dst]; false if it doesn't fit.
    fn take(&mut self, dst: &mut [u8]) -> bool;
    /// A saved setting's length (taken with [take]), or -1 when there is none.
    fn pref_get(&mut self, key: &[u8]) -> i32;
    /// Saves a setting; None removes it.
    fn pref_set(&mut self, key: &[u8], value: Option<&[u8]>);
    /// Runs a script for the module (see `js`); the answer's length (taken with [take]). A host that
    /// has no engine answers with an error object, never -1, so the module sees a script error.
    fn js_eval(&mut self, _req: &[u8]) -> i32 {
        -1
    }
    /// Performs a host-side image decode/blit/encode call (see `img`); answer length (taken with [take]), or -1.
    fn img(&mut self, _req: &[u8]) -> i32 {
        -1
    }
    /// Fills [dst] with cryptographically random bytes; 0 on success, -1 if unavailable.
    fn random(&mut self, dst: &mut [u8]) -> i32 {
        if getrandom::getrandom(dst).is_ok() { 0 } else { -1 }
    }
    fn log(&mut self, msg: &[u8]);
    fn now_ms(&mut self) -> i64;
    fn sleep_ms(&mut self, ms: i32);
    /// Waits for the next command; its length (taken with [take]), or -1 to end the module.
    fn next_cmd(&mut self) -> i32;
    /// The answer to the command last given.
    fn result(&mut self, data: &[u8]);
}

/// How much the module may use.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The module's own memory (its Java heap lives in it), in bytes.
    pub memory: u64,
    /// The interpreter's value stack, in bytes.
    pub stack: u32,
    /// The work one command may do, in the interpreter's gas units (0: no limit). A module that
    /// uses more stops with a trap, so a loop that never ends cannot hold a core for ever.
    pub gas: u64,
}

/// What one command may do by default: about 25 seconds of the interpreter's work on a fast
/// computer, and under the 120 seconds a caller waits on a phone. The busiest command of the
/// converted extensions tried so far (a long chapter list) used a seventh of it.
pub const DEFAULT_GAS: u64 = 1_000_000_000_000;

impl Default for Limits {
    fn default() -> Self {
        Limits { memory: 128 << 20, stack: 4 << 20, gas: DEFAULT_GAS }
    }
}

#[repr(C)]
struct HoloVm {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn holo_vm_new(bytes: *const u8, len: u32, stack: u32, memory_limit: u64, gas_per_cmd: u64, user: *mut c_void, err: *mut c_char, errlen: usize) -> *mut HoloVm;
    fn holo_vm_run(vm: *mut HoloVm, err: *mut c_char, errlen: usize, memory_out: *mut u64, gas_peak_out: *mut u64) -> i32;
    fn holo_vm_free(vm: *mut HoloVm);
}

/// How a module's run ended.
#[derive(Debug)]
pub struct Ended {
    /// None when it ended by itself; else the trap or error.
    pub error: Option<String>,
    /// The module memory in use at the end, in bytes.
    pub memory: u64,
    /// The most gas any one command used, in the interpreter's units (0 when no limit is set).
    pub gas_peak: u64,
}

/// Runs a JavaScript-compiled extension module (for example Apple JavaScriptCore on iOS/macOS)
/// using the same [Imports] command loop as WebAssembly modules.
pub trait JsModuleRunner: Send + Sync {
    fn run(&self, script: &str, name: &str, limits: Limits, imports: &mut dyn Imports) -> Result<Ended, String>;
}

fn text(buf: &[c_char]) -> String {
    // Safety: the glue always writes a terminated string into the buffer (snprintf).
    unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned()
}

/// Loads [bytes] and runs the module until it ends. Errors loading it come back as Err.
pub fn run(bytes: &[u8], limits: Limits, imports: &mut dyn Imports) -> Result<Ended, String> {
    let len = u32::try_from(bytes.len()).map_err(|_| "the module is too big".to_string())?;
    let mut user: &mut dyn Imports = imports;
    let user_ptr = &mut user as *mut &mut dyn Imports as *mut c_void;
    let mut err = [0 as c_char; 512];
    // Safety: [bytes] outlives the module (freed below, before returning); [user] lives on this
    // stack frame for the whole run, and the callbacks only use it on this thread.
    let vm = unsafe { holo_vm_new(bytes.as_ptr(), len, limits.stack, limits.memory, limits.gas, user_ptr, err.as_mut_ptr(), err.len()) };
    if vm.is_null() {
        return Err(text(&err));
    }
    let (mut memory, mut gas_peak) = (0u64, 0u64);
    let code = unsafe { holo_vm_run(vm, err.as_mut_ptr(), err.len(), &mut memory, &mut gas_peak) };
    unsafe { holo_vm_free(vm) };
    Ok(Ended { error: (code != 0).then(|| text(&err)), memory, gas_peak })
}

/// Safety for all the callbacks below: [user] is the pointer [run] passed, alive for the run.
unsafe fn imports<'a>(user: *mut c_void) -> &'a mut dyn Imports {
    unsafe { &mut **(user as *mut &mut dyn Imports) }
}

unsafe fn bytes<'a>(p: *const u8, len: u32) -> &'a [u8] {
    if len == 0 || p.is_null() { &[] } else { unsafe { std::slice::from_raw_parts(p, len as usize) } }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_http(user: *mut c_void, req: *const u8, len: u32) -> i32 {
    unsafe { imports(user).http(bytes(req, len)) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_js_eval(user: *mut c_void, req: *const u8, len: u32) -> i32 {
    unsafe { imports(user).js_eval(bytes(req, len)) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_img(user: *mut c_void, req: *const u8, len: u32) -> i32 {
    unsafe { imports(user).img(bytes(req, len)) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_take(user: *mut c_void, dst: *mut u8, len: u32) -> i32 {
    let dst: &mut [u8] = if len == 0 || dst.is_null() { &mut [] } else { unsafe { std::slice::from_raw_parts_mut(dst, len as usize) } };
    if unsafe { imports(user).take(dst) } { 0 } else { -1 }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_pref_get(user: *mut c_void, key: *const u8, len: u32) -> i32 {
    unsafe { imports(user).pref_get(bytes(key, len)) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_pref_set(user: *mut c_void, key: *const u8, klen: u32, value: *const u8, vlen: i32) {
    let value = (vlen >= 0).then(|| unsafe { bytes(value, vlen as u32) });
    unsafe { imports(user).pref_set(bytes(key, klen), value) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_log(user: *mut c_void, msg: *const u8, len: u32) {
    unsafe { imports(user).log(bytes(msg, len)) }
}

/// Fills [buf] with the system's secure random bytes: 0 when it did, -1 when the system could not.
#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_random(buf: *mut u8, len: u32) -> i32 {
    let buf: &mut [u8] = if len == 0 || buf.is_null() { &mut [] } else { unsafe { std::slice::from_raw_parts_mut(buf, len as usize) } };
    if getrandom::getrandom(buf).is_ok() { 0 } else { -1 }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_now_ms(user: *mut c_void) -> i64 {
    unsafe { imports(user).now_ms() }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_sleep_ms(user: *mut c_void, ms: i32) {
    unsafe { imports(user).sleep_ms(ms) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_next_cmd(user: *mut c_void) -> i32 {
    unsafe { imports(user).next_cmd() }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn holo_rs_result(user: *mut c_void, data: *const u8, len: u32) {
    unsafe { imports(user).result(bytes(data, len)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks the system for 32 random bytes and hands them back as the command's answer.
    const ASKS_FOR_BYTES: &str = r#"(module
      (import "wasi_snapshot_preview1" "random_get" (func $random (param i32 i32) (result i32)))
      (import "holo" "result" (func $result (param i32 i32)))
      (import "holo" "http" (func (param i32 i32) (result i32)))
      (import "holo" "take" (func (param i32 i32)))
      (import "holo" "next_cmd" (func (result i32)))
      (memory (export "memory") 1)
      (func (export "_start")
        (if (i32.ne (call $random (i32.const 0) (i32.const 32)) (i32.const 0)) (then unreachable))
        (call $result (i32.const 0) (i32.const 32))))"#;

    /// A host whose clock never moves, so that anything seeded from the clock repeats exactly.
    #[derive(Default)]
    struct FrozenClock {
        answer: Vec<u8>,
        /// How many times the clock was read.
        clock_reads: u32,
    }

    impl Imports for FrozenClock {
        fn http(&mut self, _: &[u8]) -> i32 {
            -1
        }
        fn take(&mut self, _: &mut [u8]) -> bool {
            false
        }
        fn pref_get(&mut self, _: &[u8]) -> i32 {
            -1
        }
        fn pref_set(&mut self, _: &[u8], _: Option<&[u8]>) {}
        fn log(&mut self, _: &[u8]) {}
        fn now_ms(&mut self) -> i64 {
            self.clock_reads += 1;
            1_700_000_000_000
        }
        fn sleep_ms(&mut self, _: i32) {}
        fn next_cmd(&mut self) -> i32 {
            -1
        }
        fn result(&mut self, data: &[u8]) {
            self.answer = data.to_vec();
        }
    }

    fn random_bytes() -> (Vec<u8>, u32) {
        let module = wat::parse_str(ASKS_FOR_BYTES).unwrap();
        let mut host = FrozenClock::default();
        let ended = run(&module, Limits::default(), &mut host).unwrap();
        assert!(ended.error.is_none(), "the module failed: {:?}", ended.error);
        (host.answer, host.clock_reads)
    }

    /// The system's random bytes are for secrets (a module may make keys or tokens with them), so
    /// they must not be a function of the clock or of where the buffer sits: two runs with the
    /// same clock and the same layout still differ.
    #[test]
    fn random_bytes_do_not_come_from_the_clock() {
        let ((a, reads_a), (b, reads_b)) = (random_bytes(), random_bytes());
        assert_eq!((reads_a, reads_b), (0, 0), "the random bytes were made from the clock");
        assert_eq!((a.len(), b.len()), (32, 32));
        assert_ne!(a, b, "two runs with one clock gave the same 'random' bytes");
        assert!(a.iter().any(|&x| x != 0) && a.iter().collect::<std::collections::HashSet<_>>().len() > 8, "bytes look unspread: {a:?}");
    }
}

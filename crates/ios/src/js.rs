//! Scripts for extension modules, run by the system's JavaScriptCore through its C interface
//! (`holo_ext_wasm::js::JsEngine`). A bare context has no network, no files, no timers and no
//! way into the app: the script gets the language and nothing else. JavaScriptCore does not
//! make code at run time here (no JIT is needed), so this runs where the app may not.
//!
//! The time limit uses JavaScriptCore's execution time limit for a context group, which is not
//! in its public headers (found by name when the app starts; if it is ever missing, the script
//! is run on a thread of its own and given up on when its time is up, the thread then finishing
//! by itself or not). Memory cannot be capped through JavaScriptCore's interface: the size of
//! a script (4 MB) and the time are the only brakes on it.

use holo_ext_wasm::js::{JsEngine, JsLimits};
use holo_ext_wasm::vm::{Ended, Imports, JsModuleRunner, Limits};

#[derive(Default)]
pub struct Jsc;

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
impl JsEngine for Jsc {
    fn eval(&self, _: &str, _: &str, _: &JsLimits) -> Result<String, String> {
        Err("this system has no script engine for extensions".into())
    }
}

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
impl JsModuleRunner for Jsc {
    fn run(&self, _: &str, _: &str, _: Limits, _: &mut dyn Imports) -> Result<Ended, String> {
        Err("this system has no JavaScript extension runtime".into())
    }
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
mod apple {
    use super::*;
    use std::ffi::{CString, c_char, c_double, c_int, c_uint, c_void};
    use std::sync::OnceLock;

    type Group = *const c_void;
    type Context = *mut c_void;
    type Value = *const c_void;
    type Object = *mut c_void;
    type JsString = *mut c_void;
    type JsClass = *const c_void;
    type Terminate = extern "C" fn(Context) -> bool;
    type SetLimit = unsafe extern "C" fn(Group, c_double, Option<Terminate>, *mut c_void);
    type JsCallback = unsafe extern "C" fn(Context, Object, Object, usize, *const Value, *mut Value) -> Value;

    const TYPED_ARRAY_NONE: c_int = 10;
    const TYPED_ARRAY_BUFFER: c_int = 9;

    #[repr(C)]
    struct JsClassDefinition {
        version: c_int,
        attributes: c_uint,
        class_name: *const c_char,
        parent_class: JsClass,
        static_values: *const c_void,
        static_functions: *const c_void,
        initialize: Option<unsafe extern "C" fn(Context, Object)>,
        finalize: Option<unsafe extern "C" fn(Object)>,
        has_property: *const c_void,
        get_property: *const c_void,
        set_property: *const c_void,
        delete_property: *const c_void,
        get_property_names: *const c_void,
        call_as_function: Option<JsCallback>,
        call_as_constructor: *const c_void,
        has_instance: *const c_void,
        convert_to_type: *const c_void,
    }

    #[link(name = "JavaScriptCore", kind = "framework")]
    unsafe extern "C" {
        fn JSContextGroupCreate() -> Group;
        fn JSContextGroupRelease(group: Group);
        fn JSGlobalContextCreateInGroup(group: Group, class: *const c_void) -> Context;
        fn JSGlobalContextRelease(ctx: Context);
        fn JSContextGetGlobalObject(ctx: Context) -> Object;
        fn JSStringCreateWithUTF8CString(s: *const c_char) -> JsString;
        fn JSStringRelease(s: JsString);
        fn JSStringGetMaximumUTF8CStringSize(s: JsString) -> usize;
        fn JSStringGetUTF8CString(s: JsString, buf: *mut c_char, size: usize) -> usize;
        fn JSEvaluateScript(ctx: Context, script: JsString, this: *const c_void, source: JsString, line: c_int, exception: *mut Value) -> Value;
        fn JSValueCreateJSONString(ctx: Context, value: Value, indent: u32, exception: *mut Value) -> JsString;
        fn JSValueToStringCopy(ctx: Context, value: Value, exception: *mut Value) -> JsString;
        fn JSValueIsUndefined(ctx: Context, value: Value) -> bool;
        fn JSValueIsNull(ctx: Context, value: Value) -> bool;
        fn JSValueIsNumber(ctx: Context, value: Value) -> bool;
        fn JSValueIsObject(ctx: Context, value: Value) -> bool;
        fn JSValueIsSymbol(ctx: Context, value: Value) -> bool;
        fn JSValueToNumber(ctx: Context, value: Value, exception: *mut Value) -> c_double;
        fn JSValueToObject(ctx: Context, value: Value, exception: *mut Value) -> Object;
        fn JSValueMakeUndefined(ctx: Context) -> Value;
        fn JSValueMakeBoolean(ctx: Context, boolean: bool) -> Value;
        fn JSValueMakeNumber(ctx: Context, number: c_double) -> Value;
        fn JSValueMakeString(ctx: Context, string: JsString) -> Value;
        fn JSValueGetTypedArrayType(ctx: Context, value: Value, exception: *mut Value) -> c_int;
        fn JSClassCreate(definition: *const JsClassDefinition) -> JsClass;
        fn JSObjectMake(ctx: Context, js_class: JsClass, data: *mut c_void) -> Object;
        fn JSObjectGetPrivate(object: Object) -> *mut c_void;
        fn JSObjectMakeFunctionWithCallback(ctx: Context, name: JsString, call_as_function: JsCallback) -> Object;
        fn JSObjectSetProperty(ctx: Context, object: Object, property_name: JsString, value: Value, attributes: c_uint, exception: *mut Value);
        fn JSObjectGetProperty(ctx: Context, object: Object, property_name: JsString, exception: *mut Value) -> Value;
        fn JSObjectIsFunction(ctx: Context, object: *const c_void) -> bool;
        fn JSObjectGetTypedArrayBytesPtr(ctx: Context, object: Object, exception: *mut Value) -> *mut u8;
        fn JSObjectGetTypedArrayByteLength(ctx: Context, object: Object, exception: *mut Value) -> usize;
        fn JSObjectGetTypedArrayByteOffset(ctx: Context, object: Object, exception: *mut Value) -> usize;
        fn JSObjectGetArrayBufferBytesPtr(ctx: Context, object: Object, exception: *mut Value) -> *mut u8;
        fn JSObjectGetArrayBufferByteLength(ctx: Context, object: Object, exception: *mut Value) -> usize;
    }

    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    extern "C" fn stop(_: Context) -> bool {
        true
    }

    /// JavaScriptCore's `JSContextGroupSetExecutionTimeLimit`, if this system has it.
    fn limit_fn() -> Option<SetLimit> {
        static F: OnceLock<Option<usize>> = OnceLock::new();
        let p = *F.get_or_init(|| {
            // RTLD_DEFAULT on Apple systems is -2.
            let p = unsafe { dlsym(-2isize as *mut c_void, c"JSContextGroupSetExecutionTimeLimit".as_ptr()) };
            (!p.is_null()).then_some(p as usize)
        });
        p.map(|p| unsafe { std::mem::transmute::<usize, SetLimit>(p) })
    }

    /// Owns a JavaScriptCore string.
    struct S(JsString);

    impl S {
        fn new(text: &str) -> Option<S> {
            let c = CString::new(text.replace('\0', "\u{fffd}")).ok()?;
            let s = unsafe { JSStringCreateWithUTF8CString(c.as_ptr()) };
            (!s.is_null()).then_some(S(s))
        }

        /// Takes over a string the system returned (None for null).
        fn own(s: JsString) -> Option<S> {
            (!s.is_null()).then_some(S(s))
        }

        fn text(&self) -> String {
            let size = unsafe { JSStringGetMaximumUTF8CStringSize(self.0) };
            let mut buf = vec![0u8; size];
            let n = unsafe { JSStringGetUTF8CString(self.0, buf.as_mut_ptr() as *mut c_char, size) };
            // [n] counts the end mark.
            buf.truncate(n.saturating_sub(1));
            String::from_utf8_lossy(&buf).into_owned()
        }
    }

    impl Drop for S {
        fn drop(&mut self) {
            unsafe { JSStringRelease(self.0) }
        }
    }

    struct Group_(Group);
    impl Drop for Group_ {
        fn drop(&mut self) {
            unsafe { JSContextGroupRelease(self.0) }
        }
    }

    struct Ctx(Context);
    impl Drop for Ctx {
        fn drop(&mut self) {
            unsafe { JSGlobalContextRelease(self.0) }
        }
    }

    fn run(script: &str, file_name: &str, limits: &JsLimits, timed: bool) -> Result<String, String> {
        let group = Group_(unsafe { JSContextGroupCreate() });
        if timed && let Some(set) = limit_fn() {
            unsafe { set(group.0, limits.time.as_secs_f64(), Some(stop), std::ptr::null_mut()) };
        }
        let ctx = Ctx(unsafe { JSGlobalContextCreateInGroup(group.0, std::ptr::null()) });
        if ctx.0.is_null() {
            return Err("the script engine could not start".into());
        }
        let (Some(code), Some(name)) = (S::new(script), S::new(file_name)) else {
            return Err("the script could not be read".into());
        };
        let mut thrown: Value = std::ptr::null();
        let value = unsafe { JSEvaluateScript(ctx.0, code.0, std::ptr::null(), name.0, 1, &mut thrown) };
        if value.is_null() {
            let mut ignore: Value = std::ptr::null();
            let text = if thrown.is_null() { None } else { S::own(unsafe { JSValueToStringCopy(ctx.0, thrown, &mut ignore) }) };
            let text = text.map(|s| s.text()).unwrap_or_else(|| "the script failed".into());
            return Err(if text.contains("execution terminated") { format!("the script ran longer than {} s", limits.time.as_secs_f64()) } else { text });
        }
        // Nothing JSON can hold: undefined, functions, symbols.
        if unsafe { JSValueIsUndefined(ctx.0, value) || JSValueIsSymbol(ctx.0, value) } {
            return Ok("null".into());
        }
        if unsafe { JSValueIsObject(ctx.0, value) } {
            let mut ignore: Value = std::ptr::null();
            let object = unsafe { JSValueToObject(ctx.0, value, &mut ignore) };
            if !object.is_null() && unsafe { JSObjectIsFunction(ctx.0, object) } {
                return Ok("null".into());
            }
        }
        let mut bad: Value = std::ptr::null();
        match S::own(unsafe { JSValueCreateJSONString(ctx.0, value, 0, &mut bad) }) {
            Some(json) => Ok(json.text()),
            // A function, a symbol: nothing JSON can hold. (A cycle throws: also nothing.)
            None => Ok("null".into()),
        }
    }

    impl JsEngine for Jsc {
        fn eval(&self, script: &str, file_name: &str, limits: &JsLimits) -> Result<String, String> {
            if limit_fn().is_some() {
                return run(script, file_name, limits, true);
            }
            // No time limit in this system's JavaScriptCore: run it on a thread, give up on time.
            let (tx, rx) = std::sync::mpsc::channel();
            let (script, name, lim) = (script.to_string(), file_name.to_string(), *limits);
            std::thread::Builder::new()
                .name("script".into())
                .spawn(move || {
                    let _ = tx.send(run(&script, &name, &lim, false));
                })
                .map_err(|e| e.to_string())?;
            rx.recv_timeout(limits.time).unwrap_or_else(|_| Err(format!("the script ran longer than {} s", limits.time.as_secs_f64())))
        }
    }

    fn host_class() -> JsClass {
        static CLASS: OnceLock<usize> = OnceLock::new();
        *CLASS.get_or_init(|| {
            let def = JsClassDefinition {
                version: 0,
                attributes: 0,
                class_name: c"HoloHost".as_ptr(),
                parent_class: std::ptr::null(),
                static_values: std::ptr::null(),
                static_functions: std::ptr::null(),
                initialize: None,
                finalize: None,
                has_property: std::ptr::null(),
                get_property: std::ptr::null(),
                set_property: std::ptr::null(),
                delete_property: std::ptr::null(),
                get_property_names: std::ptr::null(),
                call_as_function: None,
                call_as_constructor: std::ptr::null(),
                has_instance: std::ptr::null(),
                convert_to_type: std::ptr::null(),
            };
            unsafe { JSClassCreate(&def) as usize }
        }) as JsClass
    }

    unsafe fn host_imports<'a>(ctx: Context, this_object: Object) -> Option<&'a mut dyn Imports> {
        let mut p = if !this_object.is_null() { unsafe { JSObjectGetPrivate(this_object) } } else { std::ptr::null_mut() };
        if p.is_null() {
            let global = unsafe { JSContextGetGlobalObject(ctx) };
            let key = S::new("holoHost")?;
            let mut exc: Value = std::ptr::null();
            let val = unsafe { JSObjectGetProperty(ctx, global, key.0, &mut exc) };
            let obj = unsafe { JSValueToObject(ctx, val, &mut exc) };
            if !obj.is_null() {
                p = unsafe { JSObjectGetPrivate(obj) };
            }
        }
        (!p.is_null()).then(|| unsafe { &mut **(p as *mut &mut dyn Imports) })
    }

    unsafe fn arg(argc: usize, argv: *const Value, idx: usize) -> Option<Value> {
        (idx < argc && !argv.is_null()).then(|| unsafe { *argv.add(idx) })
    }

    unsafe fn arg_len(ctx: Context, argc: usize, argv: *const Value, idx: usize) -> Option<usize> {
        let v = unsafe { arg(argc, argv, idx)? };
        if !unsafe { JSValueIsNumber(ctx, v) } {
            return None;
        }
        let mut exc: Value = std::ptr::null();
        let n = unsafe { JSValueToNumber(ctx, v, &mut exc) };
        if !exc.is_null() || !n.is_finite() || n < 0.0 {
            None
        } else {
            Some(n as usize)
        }
    }

    /// Reads raw bytes from a JS TypedArray, ArrayBuffer, or UTF-8 String; if an explicit non-negative
    /// byte length is given in the next argument, truncates to `min(actual, limit)`.
    unsafe fn read_bytes(ctx: Context, val: Value, max_len: Option<usize>) -> Option<Vec<u8>> {
        if unsafe { JSValueIsUndefined(ctx, val) || JSValueIsNull(ctx, val) } {
            return None;
        }
        let mut exc: Value = std::ptr::null();
        let ty = unsafe { JSValueGetTypedArrayType(ctx, val, &mut exc) };
        if exc.is_null() && ty != TYPED_ARRAY_NONE {
            let obj = unsafe { JSValueToObject(ctx, val, &mut exc) };
            if obj.is_null() || !exc.is_null() {
                return None;
            }
            let (ptr, len) = if ty == TYPED_ARRAY_BUFFER {
                (
                    unsafe { JSObjectGetArrayBufferBytesPtr(ctx, obj, &mut exc) } as *const u8,
                    unsafe { JSObjectGetArrayBufferByteLength(ctx, obj, &mut exc) },
                )
            } else {
                // JSObjectGetTypedArrayBytesPtr returns the backing buffer base pointer; add
                // JSObjectGetTypedArrayByteOffset so TypedArray slices/subarrays read at their view start.
                let base = unsafe { JSObjectGetTypedArrayBytesPtr(ctx, obj, &mut exc) } as *const u8;
                let off = unsafe { JSObjectGetTypedArrayByteOffset(ctx, obj, &mut exc) };
                let len = unsafe { JSObjectGetTypedArrayByteLength(ctx, obj, &mut exc) };
                ((!base.is_null()).then(|| unsafe { base.add(off) }).unwrap_or(std::ptr::null()), len)
            };
            if !exc.is_null() || (len > 0 && ptr.is_null()) {
                return None;
            }
            let take = max_len.map_or(len, |m| m.min(len));
            let slice = if take == 0 { &[] } else { unsafe { std::slice::from_raw_parts(ptr, take) } };
            return Some(slice.to_vec());
        }
        let s = S::own(unsafe { JSValueToStringCopy(ctx, val, &mut exc) })?;
        if !exc.is_null() {
            return None;
        }
        let mut bytes = s.text().into_bytes();
        if let Some(m) = max_len {
            bytes.truncate(m.min(bytes.len()));
        }
        Some(bytes)
    }

    /// Mutable byte slice view into a JS TypedArray (`Int8Array`, `Uint8Array`, etc.) or `ArrayBuffer`.
    unsafe fn write_typed_slice<'a>(ctx: Context, val: Value, max_len: Option<usize>) -> Option<&'a mut [u8]> {
        let mut exc: Value = std::ptr::null();
        let ty = unsafe { JSValueGetTypedArrayType(ctx, val, &mut exc) };
        if !exc.is_null() || ty == TYPED_ARRAY_NONE {
            return None;
        }
        let obj = unsafe { JSValueToObject(ctx, val, &mut exc) };
        if obj.is_null() || !exc.is_null() {
            return None;
        }
        let (ptr, len) = if ty == TYPED_ARRAY_BUFFER {
            (
                unsafe { JSObjectGetArrayBufferBytesPtr(ctx, obj, &mut exc) },
                unsafe { JSObjectGetArrayBufferByteLength(ctx, obj, &mut exc) },
            )
        } else {
            let base = unsafe { JSObjectGetTypedArrayBytesPtr(ctx, obj, &mut exc) };
            let off = unsafe { JSObjectGetTypedArrayByteOffset(ctx, obj, &mut exc) };
            let len = unsafe { JSObjectGetTypedArrayByteLength(ctx, obj, &mut exc) };
            ((!base.is_null()).then(|| unsafe { base.add(off) }).unwrap_or(std::ptr::null_mut()), len)
        };
        if !exc.is_null() || (len > 0 && ptr.is_null()) {
            return None;
        }
        let take = max_len.map_or(len, |m| m.min(len));
        Some(if take == 0 { &mut [] } else { unsafe { std::slice::from_raw_parts_mut(ptr, take) } })
    }

    unsafe extern "C" fn host_next_cmd(ctx: Context, _: Object, this: Object, _: usize, _: *const Value, _: *mut Value) -> Value {
        let n = unsafe { host_imports(ctx, this) }.map_or(-1, |imp| imp.next_cmd());
        unsafe { JSValueMakeNumber(ctx, n as f64) }
    }

    unsafe extern "C" fn host_take(ctx: Context, _: Object, this: Object, argc: usize, argv: *const Value, _: *mut Value) -> Value {
        let ok = unsafe {
            arg(argc, argv, 0)
                .and_then(|v| write_typed_slice(ctx, v, arg_len(ctx, argc, argv, 1)))
                .zip(host_imports(ctx, this))
                .is_some_and(|(dst, imp)| imp.take(dst))
        };
        unsafe { JSValueMakeBoolean(ctx, ok) }
    }

    unsafe extern "C" fn host_take_text(ctx: Context, _: Object, this: Object, argc: usize, argv: *const Value, _: *mut Value) -> Value {
        let Some(len) = (unsafe { arg_len(ctx, argc, argv, 0) }) else {
            return unsafe { JSValueMakeUndefined(ctx) };
        };
        let Some(imp) = (unsafe { host_imports(ctx, this) }) else {
            return unsafe { JSValueMakeUndefined(ctx) };
        };
        let mut buf = vec![0u8; len];
        if !imp.take(&mut buf) {
            return unsafe { JSValueMakeUndefined(ctx) };
        }
        let text = String::from_utf8_lossy(&buf);
        match S::new(&text) {
            Some(s) => unsafe { JSValueMakeString(ctx, s.0) },
            None => unsafe { JSValueMakeUndefined(ctx) },
        }
    }

    unsafe extern "C" fn host_result(ctx: Context, _: Object, this: Object, argc: usize, argv: *const Value, _: *mut Value) -> Value {
        if let (Some(bytes), Some(imp)) = (
            unsafe { arg(argc, argv, 0).and_then(|v| read_bytes(ctx, v, arg_len(ctx, argc, argv, 1))) },
            unsafe { host_imports(ctx, this) },
        ) {
            imp.result(&bytes);
        }
        unsafe { JSValueMakeUndefined(ctx) }
    }

    unsafe extern "C" fn host_http(ctx: Context, _: Object, this: Object, argc: usize, argv: *const Value, _: *mut Value) -> Value {
        let n = match unsafe {
            (
                arg(argc, argv, 0).and_then(|v| read_bytes(ctx, v, arg_len(ctx, argc, argv, 1))),
                host_imports(ctx, this),
            )
        } {
            (Some(req), Some(imp)) => imp.http(&req),
            _ => -1,
        };
        unsafe { JSValueMakeNumber(ctx, n as f64) }
    }

    unsafe extern "C" fn host_js_eval(ctx: Context, _: Object, this: Object, argc: usize, argv: *const Value, _: *mut Value) -> Value {
        let n = match unsafe {
            (
                arg(argc, argv, 0).and_then(|v| read_bytes(ctx, v, arg_len(ctx, argc, argv, 1))),
                host_imports(ctx, this),
            )
        } {
            (Some(req), Some(imp)) => imp.js_eval(&req),
            _ => -1,
        };
        unsafe { JSValueMakeNumber(ctx, n as f64) }
    }

    unsafe extern "C" fn host_img(ctx: Context, _: Object, this: Object, argc: usize, argv: *const Value, _: *mut Value) -> Value {
        let n = match unsafe {
            (
                arg(argc, argv, 0).and_then(|v| read_bytes(ctx, v, arg_len(ctx, argc, argv, 1))),
                host_imports(ctx, this),
            )
        } {
            (Some(req), Some(imp)) => imp.img(&req),
            _ => -1,
        };
        unsafe { JSValueMakeNumber(ctx, n as f64) }
    }

    unsafe extern "C" fn host_pref_get(ctx: Context, _: Object, this: Object, argc: usize, argv: *const Value, _: *mut Value) -> Value {
        let n = match unsafe {
            (
                arg(argc, argv, 0).and_then(|v| read_bytes(ctx, v, arg_len(ctx, argc, argv, 1))),
                host_imports(ctx, this),
            )
        } {
            (Some(key), Some(imp)) => imp.pref_get(&key),
            _ => -1,
        };
        unsafe { JSValueMakeNumber(ctx, n as f64) }
    }

    unsafe extern "C" fn host_pref_set(ctx: Context, _: Object, this: Object, argc: usize, argv: *const Value, _: *mut Value) -> Value {
        unsafe {
            let key_len = if argc >= 3 && JSValueIsNumber(ctx, arg(argc, argv, 1).unwrap()) {
                arg_len(ctx, argc, argv, 1)
            } else {
                None
            };
            let (val_idx, val_len_idx) = if key_len.is_some() { (2, Some(3)) } else { (1, None) };
            let val_len = val_len_idx.and_then(|i| arg(argc, argv, i).filter(|&v| JSValueIsNumber(ctx, v)).map(|v| {
                let mut exc: Value = std::ptr::null();
                JSValueToNumber(ctx, v, &mut exc) as i32
            }));
            if let (Some(key), Some(imp)) = (arg(argc, argv, 0).and_then(|v| read_bytes(ctx, v, key_len)), host_imports(ctx, this)) {
                let value = match val_len {
                    Some(n) if n < 0 => None,
                    Some(n) => arg(argc, argv, val_idx).and_then(|v| read_bytes(ctx, v, Some(n as usize))),
                    None => arg(argc, argv, val_idx).and_then(|v| read_bytes(ctx, v, None)),
                };
                imp.pref_set(&key, value.as_deref());
            }
            JSValueMakeUndefined(ctx)
        }
    }

    unsafe extern "C" fn host_log(ctx: Context, _: Object, this: Object, argc: usize, argv: *const Value, _: *mut Value) -> Value {
        if let (Some(msg), Some(imp)) = (
            unsafe { arg(argc, argv, 0).and_then(|v| read_bytes(ctx, v, arg_len(ctx, argc, argv, 1))) },
            unsafe { host_imports(ctx, this) },
        ) {
            imp.log(&msg);
        }
        unsafe { JSValueMakeUndefined(ctx) }
    }

    unsafe extern "C" fn host_now_ms(ctx: Context, _: Object, this: Object, _: usize, _: *const Value, _: *mut Value) -> Value {
        let ms = unsafe { host_imports(ctx, this) }.map_or(0, |imp| imp.now_ms());
        unsafe { JSValueMakeNumber(ctx, ms as f64) }
    }

    unsafe extern "C" fn host_sleep_ms(ctx: Context, _: Object, this: Object, argc: usize, argv: *const Value, _: *mut Value) -> Value {
        if let (Some(ms), Some(imp)) = (unsafe { arg_len(ctx, argc, argv, 0) }, unsafe { host_imports(ctx, this) }) {
            imp.sleep_ms(ms.min(i32::MAX as usize) as i32);
        }
        unsafe { JSValueMakeUndefined(ctx) }
    }

    unsafe extern "C" fn host_random(ctx: Context, _: Object, this: Object, argc: usize, argv: *const Value, _: *mut Value) -> Value {
        let n = match unsafe {
            (
                arg(argc, argv, 0).and_then(|v| write_typed_slice(ctx, v, arg_len(ctx, argc, argv, 1))),
                host_imports(ctx, this),
            )
        } {
            (Some(dst), Some(imp)) => imp.random(dst),
            _ => -1,
        };
        unsafe { JSValueMakeNumber(ctx, n as f64) }
    }

    /// Lightweight `globalThis.holo` compatibility shim for offline-PoC scripts (`poc/jsc`)
    /// built before `holoHost` TypedArray bindings. New JS builds call `holoHost` directly.
    const HOLO_COMPAT_SHIM: &str = r#"(function(){
        if (typeof globalThis.holo !== 'undefined') return;
        var pendingCmd = undefined;
        function pullCmd() {
            if (pendingCmd !== undefined) return pendingCmd !== null;
            var len = holoHost.nextCmd();
            if (len < 0) { pendingCmd = null; return false; }
            var text = holoHost.takeText(len);
            if (text === undefined) { pendingCmd = null; return false; }
            pendingCmd = text;
            return true;
        }
        globalThis.holo = {
            commands: {
                get length() { return pullCmd() ? 1 : 0; },
                shift: function() {
                    if (!pullCmd()) return null;
                    var s = pendingCmd;
                    pendingCmd = undefined;
                    return s;
                }
            },
            results: {
                push: function(s) { holoHost.result(String(s)); }
            },
            prefs: new Proxy({}, {
                has: function(_, k) { return holoHost.prefGet(String(k)) >= 0; },
                get: function(_, k) {
                    var n = holoHost.prefGet(String(k));
                    return n < 0 ? undefined : holoHost.takeText(n);
                },
                set: function(_, k, v) {
                    holoHost.prefSet(String(k), v === null || v === undefined ? null : String(v));
                    return true;
                },
                deleteProperty: function(_, k) {
                    holoHost.prefSet(String(k), null);
                    return true;
                }
            }),
            replay: function(req) {
                var n = holoHost.http(String(req));
                if (n < 0) return null;
                return holoHost.takeText(n);
            }
        };
    })();"#;

    fn eval_js(ctx: Context, script: &str, file_name: &str) -> Result<(), String> {
        let (Some(code), Some(name)) = (S::new(script), S::new(file_name)) else {
            return Err("the JS extension could not be read".into());
        };
        let mut thrown: Value = std::ptr::null();
        let value = unsafe { JSEvaluateScript(ctx, code.0, std::ptr::null(), name.0, 1, &mut thrown) };
        if value.is_null() {
            let mut ignore: Value = std::ptr::null();
            let msg = if thrown.is_null() {
                None
            } else {
                S::own(unsafe { JSValueToStringCopy(ctx, thrown, &mut ignore) }).map(|s| s.text())
            };
            return Err(msg.unwrap_or_else(|| "the JS extension failed".into()));
        }
        Ok(())
    }

    fn bind_host(ctx: Context, user_ptr: *mut c_void) -> Option<()> {
        let global = unsafe { JSContextGetGlobalObject(ctx) };
        let host = unsafe { JSObjectMake(ctx, host_class(), user_ptr) };
        let methods: [(&str, JsCallback); 13] = [
            ("nextCmd", host_next_cmd),
            ("take", host_take),
            ("takeText", host_take_text),
            ("result", host_result),
            ("http", host_http),
            ("jsEval", host_js_eval),
            ("img", host_img),
            ("prefGet", host_pref_get),
            ("prefSet", host_pref_set),
            ("log", host_log),
            ("nowMs", host_now_ms),
            ("sleepMs", host_sleep_ms),
            ("random", host_random),
        ];
        for (name, cb) in methods {
            let k = S::new(name)?;
            let f = unsafe { JSObjectMakeFunctionWithCallback(ctx, k.0, cb) };
            let mut exc: Value = std::ptr::null();
            unsafe { JSObjectSetProperty(ctx, host, k.0, f, 0, &mut exc) };
            if !exc.is_null() {
                return None;
            }
        }
        let hk = S::new("holoHost")?;
        let mut exc: Value = std::ptr::null();
        unsafe { JSObjectSetProperty(ctx, global, hk.0, host, 0, &mut exc) };
        exc.is_null().then_some(())
    }

    impl JsModuleRunner for Jsc {
        fn run(&self, script: &str, name: &str, _limits: Limits, imports: &mut dyn Imports) -> Result<Ended, String> {
            let group = Group_(unsafe { JSContextGroupCreate() });
            let ctx = Ctx(unsafe { JSGlobalContextCreateInGroup(group.0, std::ptr::null()) });
            if ctx.0.is_null() {
                return Err("the JS extension engine could not start".into());
            }
            let mut user: &mut dyn Imports = imports;
            let user_ptr = &mut user as *mut &mut dyn Imports as *mut c_void;
            if bind_host(ctx.0, user_ptr).is_none() {
                return Err("couldn't bind the JS extension host".into());
            }
            eval_js(ctx.0, HOLO_COMPAT_SHIM, "holo-compat.js")?;
            if let Err(err) = eval_js(ctx.0, script, name) {
                return Ok(Ended { error: Some(err), memory: 0, gas_peak: 0 });
            }
            let err = eval_js(ctx.0, "if (typeof holoMain === 'function') { holoMain([], function(){}); }", name).err();
            Ok(Ended { error: err, memory: 0, gas_peak: 0 })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::{Duration, Instant};

        fn go(script: &str) -> Result<String, String> {
            Jsc.eval(script, "t.js", &JsLimits::default())
        }

        #[test]
        fn numbers_and_strings_come_back_as_json() {
            assert_eq!(go("1+2").unwrap(), "3");
            assert_eq!(go("'abc'").unwrap(), "\"abc\"");
            assert_eq!(go("1.5").unwrap(), "1.5");
            assert_eq!(go("var a = 40; a + 2").unwrap(), "42");
        }

        #[test]
        fn arrays_and_objects_come_back_as_json() {
            assert_eq!(go("[1,'a',null]").unwrap(), "[1,\"a\",null]");
            assert_eq!(go("({k:1})").unwrap(), "{\"k\":1}");
        }

        #[test]
        fn text_that_is_not_ascii_comes_back_whole() {
            assert_eq!(go("'h\u{e9}llo \u{65e5}\u{672c}'").unwrap(), "\"h\u{e9}llo \u{65e5}\u{672c}\"");
        }

        #[test]
        fn undefined_and_functions_are_null() {
            assert_eq!(go("undefined").unwrap(), "null");
            assert_eq!(go("(function(){})").unwrap(), "null");
        }

        #[test]
        fn an_error_names_itself() {
            assert_eq!(go("nope()").unwrap_err(), "ReferenceError: Can't find variable: nope");
            assert!(go("1 +").unwrap_err().starts_with("SyntaxError"));
        }

        #[test]
        fn a_script_has_nothing_but_the_language() {
            for name in ["fetch", "XMLHttpRequest", "setTimeout", "require", "process", "window", "document"] {
                assert_eq!(go(&format!("typeof {name}")).unwrap(), "\"undefined\"", "{name} should not exist");
            }
        }

        #[test]
        fn a_context_is_fresh_every_time() {
            go("var left = 1").unwrap();
            assert_eq!(go("typeof left").unwrap(), "\"undefined\"");
        }

        #[test]
        fn a_script_that_never_ends_is_stopped() {
            let t = Instant::now();
            let e = Jsc.eval("while(true){}", "t.js", &JsLimits { time: Duration::from_millis(500), memory: 0 }).unwrap_err();
            assert!(e.contains("ran longer than"), "{e}");
            assert!(t.elapsed() < Duration::from_secs(4), "{:?}", t.elapsed());
        }

        #[test]
        fn a_packed_player_script_unpacks() {
            let packed = r#"eval(function(p,a,c,k,e,d){while(c--)if(k[c])p=p.replace(new RegExp('\\b'+c.toString(a)+'\\b','g'),k[c]);return p}('0 1={2:"3://4.5/6/7.8"}',9,9,'var|player|file|https|cdn|example|v|master|m3u8'.split('|'),0,{}))"#;
            let unpacked = go(&format!("(function(){{ var out; var eval = function(s){{ out = s; }}; {packed}; return out; }})()")).unwrap();
            assert_eq!(unpacked, "\"var player={file:\\\"https://cdn.example/v/master.m3u8\\\"}\"");
        }

        #[test]
        fn the_unlisted_time_limit_is_there() {
            assert!(limit_fn().is_some(), "this system's JavaScriptCore has no execution time limit: scripts run on a thread and are only given up on");
        }

        #[test]
        fn js_module_host_binary_typed_arrays_and_subarrays() {
            use holo_ext_wasm::instance::{Code, Instance, Prefs, Setup};
            use holo_ext_wasm::net::{Net, Request, Response};
            use std::sync::Arc;

            struct BinNet;
            impl Net for BinNet {
                fn send(&self, req: &Request) -> Result<Response, String> {
                    assert_eq!(req.url, "https://bin.example/img");
                    assert_eq!(req.body, vec![0xff, 0x00, 0xab]);
                    Ok(Response {
                        status: 200,
                        headers: vec![("content-type".into(), "image/png".into())],
                        body: vec![0x89, 0x50, 0x4e, 0x47, 0x00, 0xff],
                        ..Default::default()
                    })
                }
            }

            let script = r#"
                function holoMain() {
                    var rng = new Int8Array(16);
                    if (holoHost.random(rng) !== 0) throw new Error("random failed");
                    holoHost.prefSet("k1", "v1");
                    holoHost.prefSet("drop", "bye");
                    holoHost.prefSet("drop", null);
                    while (true) {
                        var n = holoHost.nextCmd();
                        if (n < 0) break;
                        var cmdBuf = new Uint8Array(n);
                        if (!holoHost.take(cmdBuf, n)) throw new Error("take failed");
                        var cmd = "";
                        for (var i = 0; i < cmdBuf.length; i++) cmd += String.fromCharCode(cmdBuf[i]);
                        if (cmd === "version") {
                            holoHost.result("OK\n5\n");
                        } else if (cmd === "sources") {
                            holoHost.result("OK\n42\ten\tBinSrc\tfalse\thttps://bin.example\n");
                        } else if (cmd === "bin") {
                            // Verify subarray byteOffset handling + raw non-UTF8 binary body in both directions.
                            var full = new Uint8Array([1, 2, 0xff, 0x00, 0xab, 9]);
                            var sub = full.subarray(2, 5);
                            var req = "POST\nhttps://bin.example/img\n0\n" + sub.byteLength + "\n";
                            var pre = new Uint8Array(req.length + sub.byteLength);
                            for (var j = 0; j < req.length; j++) pre[j] = req.charCodeAt(j);
                            pre.set(sub, req.length);
                            var rlen = holoHost.http(pre, pre.byteLength);
                            if (rlen <= 0) throw new Error("http failed: " + rlen);
                            var respCarrier = new Uint8Array(rlen + 4);
                            respCarrier.fill(0x5a);
                            var resp = respCarrier.subarray(2, 2 + rlen);
                            holoHost.take(resp, rlen);
                            if (respCarrier[0] !== 0x5a || respCarrier[1] !== 0x5a || respCarrier[rlen + 2] !== 0x5a) {
                                throw new Error("take subarray corrupted adjacent bytes");
                            }
                            // Verify read_bytes directly on a non-zero byteOffset subarray view too.
                            var subKeyBuf = new Uint8Array([0, 0, 115, 117, 98, 9]); // "sub" at [2..5]
                            holoHost.prefSet(subKeyBuf.subarray(2, 5), "oksub");
                            var skLen = holoHost.prefGet("sub");
                            var skVal = skLen >= 0 ? holoHost.takeText(skLen) : "";
                            if (skVal !== "oksub") throw new Error("subarray pref failed: " + skVal);
                            // Also verify prefGet/prefSet + jsEval + detached host fn call (no `this`).
                            var pf = holoHost.prefGet;
                            var plen = pf("k1");
                            var pv = plen >= 0 ? holoHost.takeText(plen) : "";
                            var missing = pf("drop");
                            var jreq = "t.js\n1+2";
                            var jlen = holoHost.jsEval(jreq);
                            var jans = jlen > 0 ? holoHost.takeText(jlen) : "";
                            if (pv !== "v1" || missing !== -1 || jans.indexOf("3") === -1) {
                                throw new Error("host check failed: " + pv + "/" + missing + "/" + jans);
                            }
                            var okPrefix = [79, 75, 10]; // "OK\n"
                            var out = new Int8Array(okPrefix.length + resp.length);
                            for (var k = 0; k < okPrefix.length; k++) out[k] = okPrefix[k];
                            for (var k = 0; k < resp.length; k++) out[okPrefix.length + k] = resp[k];
                            holoHost.result(out, out.byteLength);
                        } else {
                            holoHost.result("ERROR unknown\n");
                        }
                    }
                }
            "#;

            let inst = Instance::start(Setup {
                name: "binjs".into(),
                code: Arc::new(Code::Owned(script.as_bytes().to_vec())),
                limits: Default::default(),
                net: Arc::new(BinNet),
                prefs: Prefs::default(),
                thread_stack: 16 << 20,
                max_sleep: Duration::from_secs(1),
                js: Some(Arc::new(Jsc)),
                js_limits: JsLimits::default(),
                js_module: Some(Arc::new(Jsc)),
            })
            .unwrap();

            assert_eq!(inst.ask("version", Duration::from_secs(10)).unwrap().trim(), "5");
            assert!(inst.ask("sources", Duration::from_secs(10)).unwrap().contains("BinSrc"));
            let raw = inst.ask_bytes("bin", Duration::from_secs(10)).unwrap();
            assert!(raw.ends_with(&[0x89, 0x50, 0x4e, 0x47, 0x00, 0xff]), "binary bytes corrupted: {raw:?}");
        }

        #[test]
        fn js_module_compat_shim_runs_holomain() {
            use holo_ext_wasm::instance::{Code, Instance, Prefs, Setup};
            use holo_ext_wasm::net::{Net, Request, Response};
            use std::sync::Arc;

            struct TextNet;
            impl Net for TextNet {
                fn send(&self, req: &Request) -> Result<Response, String> {
                    assert_eq!(req.url, "https://site.example/hi");
                    Ok(Response { status: 200, headers: vec![], body: b"hello".to_vec(), ..Default::default() })
                }
            }

            let script = r#"
                function holoMain(args, cb) {
                    holo.prefs["token"] = "abc";
                    while (holo.commands.length) {
                        var cmd = holo.commands.shift();
                        if (cmd === "version") {
                            holo.results.push("OK\n3\n");
                        } else if (cmd === "ping") {
                            var resp = holo.replay("GET\nhttps://site.example/hi\n0\n0\n");
                            var has = ("token" in holo.prefs) + ":" + holo.prefs["token"];
                            holo.results.push("OK\n" + has + "|" + (resp && resp.indexOf("hello") !== -1) + "\n");
                        } else {
                            holo.results.push("ERROR nope\n");
                        }
                    }
                    if (cb) cb();
                }
            "#;

            let inst = Instance::start(Setup {
                name: "compat".into(),
                code: Arc::new(Code::Owned(script.as_bytes().to_vec())),
                limits: Default::default(),
                net: Arc::new(TextNet),
                prefs: Prefs::default(),
                thread_stack: 16 << 20,
                max_sleep: Duration::from_secs(1),
                js: None,
                js_limits: JsLimits::default(),
                js_module: Some(Arc::new(Jsc)),
            })
            .unwrap();

            assert_eq!(inst.ask("version", Duration::from_secs(10)).unwrap().trim(), "3");
            assert_eq!(inst.ask("ping", Duration::from_secs(10)).unwrap().trim(), "true:abc|true");
        }

        #[test]
        fn js_module_exception_reports_failure() {
            use holo_ext_wasm::instance::{Code, Instance, Prefs, Setup};
            use holo_ext_wasm::net::{Net, Request, Response};
            use std::sync::Arc;

            struct NoNet;
            impl Net for NoNet {
                fn send(&self, _: &Request) -> Result<Response, String> {
                    Err("offline".into())
                }
            }

            let inst = Instance::start(Setup {
                name: "badjs".into(),
                code: Arc::new(Code::Owned(b"function holoMain() { boom(); }".to_vec())),
                limits: Default::default(),
                net: Arc::new(NoNet),
                prefs: Prefs::default(),
                thread_stack: 16 << 20,
                max_sleep: Duration::from_secs(1),
                js: None,
                js_limits: JsLimits::default(),
                js_module: Some(Arc::new(Jsc)),
            })
            .unwrap();

            let err = inst.ask("version", Duration::from_secs(10)).unwrap_err();
            assert!(err.contains("boom"), "{err}");
        }

        /// By hand, on a Mac: runs a converted anime module's chain (popular, details, episodes, videos, hoster) over the real
        /// network with this engine behind its script call, and prints what each step gave.
        /// `HOLO_JS_MODULE=/path/module.wasm HOLO_JS_LANG=ru cargo test -p holo-ios --bin holo-ios js_chain -- --ignored --nocapture`
        #[test]
        #[ignore]
        fn js_chain_by_hand() {
            use holo_ext_wasm::instance::{Code, Instance, Prefs, Setup};
            use std::sync::Arc;
            let path = std::env::var("HOLO_JS_MODULE").expect("HOLO_JS_MODULE");
            let lang = std::env::var("HOLO_JS_LANG").unwrap_or_else(|_| "en".into());
            let inst = Instance::start(Setup {
                name: "chain".into(),
                code: Arc::new(Code::Owned(std::fs::read(&path).unwrap())),
                limits: Default::default(),
                net: Arc::new(holo_ext_wasm::net::Web::default()),
                prefs: Prefs::default(),
                thread_stack: 16 << 20,
                max_sleep: Duration::from_secs(10),
                js: Some(Arc::new(Jsc)),
                js_limits: JsLimits::default(),
                js_module: Some(Arc::new(Jsc)),
            })
            .unwrap();
            let ask = |c: &str| {
                let r = inst.ask(c, Duration::from_secs(90));
                println!("{c} -> {}", r.as_ref().map(|t| t.chars().take(300).collect::<String>()).unwrap_or_else(|e| format!("ERROR {e}")));
                r
            };
            let feed = ask(&format!("popular {lang} 1")).unwrap();
            let first = feed.lines().nth(1).and_then(|l| l.split('\t').next()).unwrap().to_string();
            ask(&format!("details {lang} {first}")).unwrap();
            let eps = ask(&format!("episodes {lang} {first}")).unwrap();
            let ep = eps.lines().next().and_then(|l| l.split('\t').next()).unwrap().to_string();
            let videos = ask(&format!("videos {lang} {ep}")).unwrap();
            println!("videos: {videos}");
        }
    }
}
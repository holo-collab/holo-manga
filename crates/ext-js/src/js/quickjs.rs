//! A script engine made of QuickJS (the engine Mihon gives extensions), through `rquickjs`.
//! Supports both one-shot `JsEngine::eval` (for `holo.js_eval`) and full TeaVM-compiled
//! JavaScript extension modules via `JsModuleRunner`, with memory and stack limits enforced by
//! QuickJS for Linux, Windows, macOS (when selected), and the converter's CI `holo-check` runner.

use super::{HOLO_COMPAT_SHIM, JsEngine, JsLimits};
use crate::vm::{Ended, Imports, JsModuleRunner, Limits};
use rquickjs::context::EvalOptions;
use rquickjs::function::Rest;
use rquickjs::{ArrayBuffer, Coerced, Context, Ctx, FromJs, Function, Object, Runtime, TypedArray, U8Clamped, Value, qjs};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::ffi::{CString, c_void};
use std::path::Path;
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::Instant;

#[derive(Default)]
pub struct QuickJsEngine;

impl JsEngine for QuickJsEngine {
    fn eval(&self, script: &str, file_name: &str, limits: &JsLimits) -> Result<String, String> {
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        if limits.memory > 0 {
            runtime.set_memory_limit(limits.memory);
        }
        runtime.set_max_stack_size(1 << 20);
        let deadline = Instant::now() + limits.time;
        let stopped: Rc<Cell<bool>> = Rc::default();
        let flag = stopped.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            let late = Instant::now() > deadline;
            if late {
                flag.set(true);
            }
            late
        })));
        let context = Context::full(&runtime).map_err(|e| e.to_string())?;
        context.with(|ctx| {
            let mut options = EvalOptions::default();
            options.global = true;
            options.strict = false;
            options.filename = Some(file_name.to_string());
            match ctx.eval_with_options::<Value, _>(script, options) {
                Ok(v) => match ctx.json_stringify(&v) {
                    Ok(Some(s)) => s.to_string().map_err(|e| e.to_string()),
                    Ok(None) => Ok("null".to_string()),
                    Err(_) => Err(text(&ctx, &stopped, limits)),
                },
                Err(rquickjs::Error::Exception) => Err(text(&ctx, &stopped, limits)),
                Err(e) => Err(e.to_string()),
            }
        })
    }
}

struct StateGuard(Rc<Cell<*mut c_void>>);
impl Drop for StateGuard {
    fn drop(&mut self) {
        self.0.set(std::ptr::null_mut());
    }
}

fn with_imports<R>(state: &Cell<*mut c_void>, default: R, f: impl FnOnce(&mut dyn Imports) -> R) -> R {
    let p = state.get();
    if p.is_null() {
        default
    } else {
        // Safety: `p` stays valid for the `context.with(...)` scope guarded by `StateGuard`,
        // and QuickJS calls host functions synchronously on the same worker thread.
        unsafe { f(&mut **(p as *mut &mut dyn Imports)) }
    }
}

fn val_f64<'js>(v: &Value<'js>) -> Option<f64> {
    if let Some(i) = v.as_int() {
        Some(i as f64)
    } else {
        v.as_float()
    }
}

fn arg_len<'js>(args: &[Value<'js>], idx: usize) -> Option<usize> {
    let n = val_f64(args.get(idx)?)?;
    (n.is_finite() && n >= 0.0).then_some(n as usize)
}

fn arg_i32<'js>(args: &[Value<'js>], idx: usize) -> Option<i32> {
    let n = val_f64(args.get(idx)?)?;
    n.is_finite().then_some(n as i32)
}

fn raw_typed_or_buffer<'js>(val: Value<'js>) -> Option<NonNull<[u8]>> {
    if let Ok(t) = TypedArray::<i8>::from_value(val.clone()) {
        return t.as_raw();
    }
    if let Ok(t) = TypedArray::<u8>::from_value(val.clone()) {
        return t.as_raw();
    }
    if let Ok(t) = TypedArray::<U8Clamped>::from_value(val.clone()) {
        return t.as_raw();
    }
    ArrayBuffer::from_value(val).and_then(|b| b.as_raw())
}

fn arg_str<'js>(ctx: &Ctx<'js>, args: &[Value<'js>], idx: usize) -> String {
    let Some(v) = args.get(idx) else {
        return String::new();
    };
    if v.is_null() || v.is_undefined() {
        return String::new();
    }
    Coerced::<String>::from_js(ctx, v.clone()).map(|c| c.0).unwrap_or_default()
}

fn with_bytes_ref<'js, R>(
    ctx: &Ctx<'js>,
    val: Value<'js>,
    off: usize,
    max_len: Option<usize>,
    f: impl FnOnce(&[u8]) -> R,
) -> Option<R> {
    if val.is_null() || val.is_undefined() {
        return None;
    }
    if let Some(raw) = raw_typed_or_buffer(val.clone()) {
        // Safety: QuickJS is paused inside this synchronous callback; slice does not escape.
        let slice = unsafe { raw.as_ref() };
        let start = off.min(slice.len());
        let avail = slice.len() - start;
        let take = max_len.map_or(avail, |m| m.min(avail));
        return Some(f(&slice[start..start + take]));
    }
    let Coerced(s) = Coerced::<String>::from_js(ctx, val).ok()?;
    let bytes = s.as_bytes();
    let start = off.min(bytes.len());
    let avail = bytes.len() - start;
    let take = max_len.map_or(avail, |m| m.min(avail));
    Some(f(&bytes[start..start + take]))
}

fn read_bytes<'js>(ctx: &Ctx<'js>, val: Value<'js>, max_len: Option<usize>) -> Option<Vec<u8>> {
    if val.is_null() || val.is_undefined() {
        return None;
    }
    if let Some(raw) = raw_typed_or_buffer(val.clone()) {
        // Safety: QuickJS is paused inside the synchronous host callback; slice doesn't escape.
        let slice = unsafe { raw.as_ref() };
        let take = max_len.map_or(slice.len(), |m| m.min(slice.len()));
        return Some(slice[..take].to_vec());
    }
    let Coerced(s) = Coerced::<String>::from_js(ctx, val).ok()?;
    let mut bytes = s.into_bytes();
    if let Some(m) = max_len {
        bytes.truncate(m.min(bytes.len()));
    }
    Some(bytes)
}

fn with_typed_slice_mut<'js, R>(val: Value<'js>, max_len: Option<usize>, f: impl FnOnce(&mut [u8]) -> R) -> Option<R> {
    let mut raw = raw_typed_or_buffer(val)?;
    // Safety: QuickJS executes host functions synchronously; mutable slice is dropped before returning to JS.
    let slice = unsafe { raw.as_mut() };
    let take = max_len.map_or(slice.len(), |m| m.min(slice.len()));
    Some(f(&mut slice[..take]))
}

fn register<'js, F, R>(ctx: &Ctx<'js>, host: &Object<'js>, name: &str, f: F) -> rquickjs::Result<()>
where
    F: Fn(Ctx<'js>, Rest<Value<'js>>) -> R + 'js,
    R: rquickjs::IntoJs<'js> + 'js,
{
    let func = Function::new(ctx.clone(), f)?;
    host.set(name, func)
}

fn bind_host<'js>(
    ctx: &Ctx<'js>,
    state: &Rc<Cell<*mut c_void>>,
    budget: &Rc<Cell<u64>>,
    peak: &Rc<Cell<u64>>,
) -> rquickjs::Result<()> {
    let host = Object::new(ctx.clone())?;

    macro_rules! reg {
        ($name:expr, |$c:ident, $args:ident, $st:ident| -> $ret:ty $body:block) => {{
            let $st = state.clone();
            register(ctx, &host, $name, move |$c, args| -> $ret {
                let $args = args.0;
                $body
            })?;
        }};
        ($name:expr, |$c:ident, $args:ident, $st:ident| $body:block) => {{
            let $st = state.clone();
            register(ctx, &host, $name, move |$c, args| {
                let $args = args.0;
                $body
            })?;
        }};
    }

    {
        let st = state.clone();
        let b = budget.clone();
        let pk = peak.clone();
        register(ctx, &host, "nextCmd", move |_ctx, _args| -> i32 {
            let n = with_imports(&st, -1, |imp| imp.next_cmd());
            pk.set(pk.get().max(b.get()));
            b.set(0);
            n
        })?;
    }

    reg!("take", |_ctx, args, st| -> bool {
        args.first()
            .cloned()
            .and_then(|v| with_typed_slice_mut(v, arg_len(&args, 1), |dst| with_imports(&st, false, |imp| imp.take(dst))))
            .unwrap_or(false)
    });

    reg!("takeText", |ctx, args, st| -> Value<'_> {
        let Some(len) = arg_len(&args, 0) else {
            return Value::new_undefined(ctx);
        };
        let mut buf = vec![0u8; len];
        if !with_imports(&st, false, |imp| imp.take(&mut buf)) {
            return Value::new_undefined(ctx);
        }
        let s = String::from_utf8_lossy(&buf);
        rquickjs::String::from_str(ctx.clone(), &s).map(|js| js.into_value()).unwrap_or_else(|_| Value::new_undefined(ctx))
    });

    reg!("result", |ctx, args, st| {
        if let Some(bytes) = args.first().cloned().and_then(|v| read_bytes(&ctx, v, arg_len(&args, 1))) {
            with_imports(&st, (), |imp| imp.result(&bytes));
        }
    });

    reg!("http", |ctx, args, st| -> i32 {
        args.first()
            .cloned()
            .and_then(|v| read_bytes(&ctx, v, arg_len(&args, 1)))
            .map_or(-1, |req| with_imports(&st, -1, |imp| imp.http(&req)))
    });

    reg!("jsEval", |ctx, args, st| -> i32 {
        args.first()
            .cloned()
            .and_then(|v| read_bytes(&ctx, v, arg_len(&args, 1)))
            .map_or(-1, |req| with_imports(&st, -1, |imp| imp.js_eval(&req)))
    });

    reg!("img", |ctx, args, st| -> i32 {
        args.first()
            .cloned()
            .and_then(|v| read_bytes(&ctx, v, arg_len(&args, 1)))
            .map_or(-1, |req| with_imports(&st, -1, |imp| imp.img(&req)))
    });

    reg!("prefGet", |ctx, args, st| -> i32 {
        args.first()
            .cloned()
            .and_then(|v| read_bytes(&ctx, v, arg_len(&args, 1)))
            .map_or(-1, |key| with_imports(&st, -1, |imp| imp.pref_get(&key)))
    });

    reg!("prefSet", |ctx, args, st| {
        let key_len = if args.len() >= 3 && args.get(1).is_some_and(|v| v.is_number()) {
            arg_len(&args, 1)
        } else {
            None
        };
        let (val_idx, val_len_idx) = if key_len.is_some() { (2, Some(3)) } else { (1, None) };
        let val_len = val_len_idx.and_then(|i| arg_i32(&args, i));
        if let Some(key) = args.first().cloned().and_then(|v| read_bytes(&ctx, v, key_len)) {
            let value = match val_len {
                Some(n) if n < 0 => None,
                Some(n) => args.get(val_idx).cloned().and_then(|v| read_bytes(&ctx, v, Some(n as usize))),
                None => args.get(val_idx).cloned().and_then(|v| read_bytes(&ctx, v, None)),
            };
            with_imports(&st, (), |imp| imp.pref_set(&key, value.as_deref()));
        }
    });

    reg!("log", |ctx, args, st| {
        if let Some(msg) = args.first().cloned().and_then(|v| read_bytes(&ctx, v, arg_len(&args, 1))) {
            with_imports(&st, (), |imp| imp.log(&msg));
        }
    });

    reg!("nowMs", |_ctx, _args, st| -> f64 {
        with_imports(&st, 0, |imp| imp.now_ms()) as f64
    });

    reg!("sleepMs", |_ctx, args, st| {
        if let Some(ms) = arg_len(&args, 0) {
            with_imports(&st, (), |imp| imp.sleep_ms(ms.min(i32::MAX as usize) as i32));
        }
    });

    reg!("random", |_ctx, args, st| -> i32 {
        args.first()
            .cloned()
            .and_then(|v| with_typed_slice_mut(v, arg_len(&args, 1), |dst| with_imports(&st, -1, |imp| imp.random(dst))))
            .unwrap_or(-1)
    });

    reg!("htmlParse", |ctx, args, st| -> i32 {
        let Some(input) = args.first().cloned() else {
            return -1;
        };
        let off = arg_len(&args, 1).unwrap_or(0);
        let len = arg_i32(&args, 2).and_then(|n| (n >= 0).then_some(n as usize));
        let base_uri = arg_str(&ctx, &args, 3);
        let flags = arg_i32(&args, 4).unwrap_or(0);
        with_bytes_ref(&ctx, input, off, len, |bytes| {
            with_imports(&st, -1, |imp| imp.html_parse(bytes, &base_uri, flags))
        })
        .unwrap_or(-1)
    });

    reg!("htmlInt", |ctx, args, st| -> i32 {
        let (Some(doc), Some(node), Some(op)) = (arg_i32(&args, 0), arg_i32(&args, 1), arg_i32(&args, 2)) else {
            return -2;
        };
        let arg = arg_str(&ctx, &args, 3);
        with_imports(&st, -2, |imp| imp.html_int(doc, node, op, &arg))
    });

    reg!("htmlIds", |ctx, args, st| -> Value<'_> {
        let (Some(doc), Some(op)) = (arg_i32(&args, 0), arg_i32(&args, 2)) else {
            return Value::new_null(ctx);
        };
        let arg = arg_str(&ctx, &args, 3);
        let res = if let Some(single) = arg_i32(&args, 1) {
            with_imports(&st, None, |imp| imp.html_ids(doc, &[single], op, &arg))
        } else if let Some(v) = args.get(1).cloned() {
            if let Ok(ta) = TypedArray::<i32>::from_value(v)
                && let Some(raw) = ta.as_raw()
            {
                let bytes = unsafe { raw.as_ref() };
                let count = bytes.len() / 4;
                let mut ids = Vec::with_capacity(count);
                for chunk in bytes.chunks_exact(4) {
                    ids.push(i32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                }
                with_imports(&st, None, |imp| imp.html_ids(doc, &ids, op, &arg))
            } else {
                None
            }
        } else {
            None
        };
        match res {
            Some(ids) => TypedArray::<i32>::new(ctx.clone(), ids)
                .map(|t| t.into_value())
                .unwrap_or_else(|_| Value::new_null(ctx)),
            None => Value::new_null(ctx),
        }
    });

    reg!("htmlStr", |ctx, args, st| -> Value<'_> {
        let (Some(doc), Some(node), Some(op)) = (arg_i32(&args, 0), arg_i32(&args, 1), arg_i32(&args, 2)) else {
            return Value::new_null(ctx);
        };
        let arg1 = arg_str(&ctx, &args, 3);
        let arg2 = arg_str(&ctx, &args, 4);
        match with_imports(&st, None, |imp| imp.html_str(doc, node, op, &arg1, &arg2)) {
            Some(s) => rquickjs::String::from_str(ctx.clone(), &s)
                .map(|js| js.into_value())
                .unwrap_or_else(|_| Value::new_null(ctx)),
            None => Value::new_null(ctx),
        }
    });

    reg!("utf8Decode", |ctx, args, _st| -> Value<'_> {
        let Some(input) = args.first().cloned() else {
            return Value::new_null(ctx);
        };
        let off = arg_len(&args, 1).unwrap_or(0);
        let len = arg_i32(&args, 2).and_then(|n| (n >= 0).then_some(n as usize));
        let decoded = with_bytes_ref(&ctx, input, off, len, |bytes| String::from_utf8_lossy(bytes).into_owned());
        match decoded {
            Some(s) => rquickjs::String::from_str(ctx.clone(), &s)
                .map(|js| js.into_value())
                .unwrap_or_else(|_| Value::new_null(ctx)),
            None => Value::new_null(ctx),
        }
    });

    ctx.globals().set("holoHost", host)
}

const QJSB_MAGIC: [u8; 8] = [
    b'H',
    b'Q',
    b'J',
    b'S',
    b'0',
    b'1',
    std::mem::size_of::<usize>() as u8,
    cfg!(target_endian = "big") as u8,
];
const QJSB_HEADER_LEN: usize = 8 + 32 + 4;

fn eval_module_js<'js>(ctx: &Ctx<'js>, script: &str, file_name: &str) -> Result<(), String> {
    let mut options = EvalOptions::default();
    options.global = true;
    options.strict = false;
    options.filename = Some(file_name.to_string());
    match ctx.eval_with_options::<Value, _>(script, options) {
        Ok(_) => Ok(()),
        Err(rquickjs::Error::Exception) => Err(format_exception(ctx)),
        Err(e) => {
            let msg = e.to_string();
            if msg.contains("out of memory") {
                Err("out of memory".into())
            } else {
                Err(msg)
            }
        }
    }
}

fn eval_compiled_function<'js>(ctx: &Ctx<'js>, func: qjs::JSValue) -> Result<(), String> {
    let raw = ctx.as_raw().as_ptr();
    // Safety: `JS_EvalFunction` always consumes `func` and returns the evaluated JSValue (or JS_EXCEPTION).
    let res = unsafe { qjs::JS_EvalFunction(raw, func) };
    if unsafe { qjs::JS_VALUE_GET_TAG(res) } == qjs::JS_TAG_EXCEPTION {
        return Err(format_exception(ctx));
    }
    unsafe { qjs::JS_FreeValue(raw, res) };
    Ok(())
}

fn eval_cached_module_js<'js>(
    ctx: &Ctx<'js>,
    script: &str,
    file_name: &str,
    cache_path: Option<&Path>,
) -> Result<(), String> {
    let Some(path) = cache_path else {
        return eval_module_js(ctx, script, file_name);
    };
    let raw_ctx = ctx.as_raw().as_ptr();
    let digest: [u8; 32] = Sha256::digest(script.as_bytes()).into();

    // Fast path: load precompiled QuickJS bytecode from `<pkg>.qjsb` if magic, arch, hash, and length match.
    if let Ok(raw) = std::fs::read(path)
        && raw.len() > QJSB_HEADER_LEN
        && raw[..8] == QJSB_MAGIC
        && raw[8..40] == digest
    {
        let payload_len = u32::from_le_bytes([raw[40], raw[41], raw[42], raw[43]]) as usize;
        let payload = &raw[QJSB_HEADER_LEN..];
        if payload.len() == payload_len {
            let obj = unsafe {
                qjs::JS_ReadObject(
                    raw_ctx,
                    payload.as_ptr(),
                    payload.len() as _,
                    qjs::JS_READ_OBJ_BYTECODE as i32,
                )
            };
            if unsafe { qjs::JS_VALUE_GET_TAG(obj) } != qjs::JS_TAG_EXCEPTION {
                log::debug!("{file_name}: loaded QuickJS bytecode cache ({} KB)", payload.len() >> 10);
                return eval_compiled_function(ctx, obj);
            }
            // Corrupt or incompatible bytecode cache: clear exception, drop file, fall back to source.
            let _ = ctx.catch();
            let _ = std::fs::remove_file(path);
        } else {
            let _ = std::fs::remove_file(path);
        }
    }

    // Slow path: compile global script once, persist `.qjsb` atomically, then evaluate the compiled function.
    let (Ok(c_script), Ok(c_name)) = (CString::new(script), CString::new(file_name)) else {
        return eval_module_js(ctx, script, file_name);
    };
    let func = unsafe {
        qjs::JS_Eval(
            raw_ctx,
            c_script.as_ptr(),
            script.len() as _,
            c_name.as_ptr(),
            (qjs::JS_EVAL_TYPE_GLOBAL | qjs::JS_EVAL_FLAG_COMPILE_ONLY) as i32,
        )
    };
    if unsafe { qjs::JS_VALUE_GET_TAG(func) } == qjs::JS_TAG_EXCEPTION {
        return Err(format_exception(ctx));
    }

    let mut out_len: qjs::size_t = 0;
    let flags = (qjs::JS_WRITE_OBJ_BYTECODE | qjs::JS_WRITE_OBJ_STRIP_SOURCE) as i32;
    let buf_ptr = unsafe { qjs::JS_WriteObject(raw_ctx, &mut out_len, func, flags) };
    if !buf_ptr.is_null() {
        let len_usize = out_len as usize;
        if len_usize > 0 && len_usize <= u32::MAX as usize {
            let bc = unsafe { std::slice::from_raw_parts(buf_ptr, len_usize) };
            let mut blob = Vec::with_capacity(QJSB_HEADER_LEN + bc.len());
            blob.extend_from_slice(&QJSB_MAGIC);
            blob.extend_from_slice(&digest);
            blob.extend_from_slice(&(bc.len() as u32).to_le_bytes());
            blob.extend_from_slice(bc);
            let tmp = path.with_extension(format!("qjsb.{}.tmp", std::process::id()));
            if std::fs::write(&tmp, &blob).is_ok() {
                if std::fs::rename(&tmp, path).is_err() {
                    let _ = std::fs::remove_file(&tmp);
                } else {
                    log::debug!("{file_name}: wrote QuickJS bytecode cache ({} KB)", bc.len() >> 10);
                }
            }
        }
        unsafe { qjs::js_free(raw_ctx, buf_ptr.cast()) };
    } else {
        // Ignore write error (e.g. tight memory limit during compilation) and still execute compiled script.
        let _ = ctx.catch();
    }

    eval_compiled_function(ctx, func)
}

impl JsModuleRunner for QuickJsEngine {
    fn run(&self, script: &str, name: &str, limits: Limits, imports: &mut dyn Imports) -> Result<Ended, String> {
        self.run_cached(script, name, None, limits, imports)
    }

    fn run_cached(
        &self,
        script: &str,
        name: &str,
        cache_path: Option<&Path>,
        limits: Limits,
        imports: &mut dyn Imports,
    ) -> Result<Ended, String> {
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        if limits.memory > 0 {
            runtime.set_memory_limit(limits.memory as usize);
        }
        // QuickJS defaults to a 256 KiB GC threshold, which causes constant stop-the-world GC sweeps
        // on 20-30 MiB TeaVM heaps. Raising it proportionally to the memory ceiling cuts JS CPU time.
        let gc_threshold = if limits.memory > 0 {
            (limits.memory as usize / 4).clamp(2 << 20, 24 << 20)
        } else {
            24 << 20
        };
        runtime.set_gc_threshold(gc_threshold);
        runtime.set_max_stack_size((limits.stack as usize).max(4 << 20));
        let budget = Rc::new(Cell::new(0u64));
        let peak = Rc::new(Cell::new(0u64));
        let timed_out = Rc::new(Cell::new(false));
        if limits.gas > 0 {
            let max_ticks = (limits.gas / 1_000_000).max(1);
            let b = budget.clone();
            let to = timed_out.clone();
            runtime.set_interrupt_handler(Some(Box::new(move || {
                let next = b.get().saturating_add(1);
                b.set(next);
                if next > max_ticks {
                    to.set(true);
                    true
                } else {
                    false
                }
            })));
        }
        let context = Context::full(&runtime).map_err(|e| e.to_string())?;
        let mut user: &mut dyn Imports = imports;
        let state = Rc::new(Cell::new(&mut user as *mut &mut dyn Imports as *mut c_void));
        let _guard = StateGuard(state.clone());

        let mut err = context.with(|ctx| -> Result<Option<String>, String> {
            bind_host(&ctx, &state, &budget, &peak).map_err(|e| format!("couldn't bind the JS extension host: {e}"))?;
            eval_module_js(&ctx, HOLO_COMPAT_SHIM, "holo-compat.js")?;
            if let Err(err) = eval_cached_module_js(&ctx, script, name, cache_path) {
                return Ok(Some(err));
            }
            let mut run_err = eval_module_js(&ctx, "if (typeof holoMain === 'function') { holoMain([], function(){}); }", name).err();
            if run_err.is_none() {
                // Safety: `context.with` holds the runtime lock and `ctx` stays alive for this entire scope.
                let rt_ptr = unsafe { qjs::JS_GetRuntime(ctx.as_raw().as_ptr()) };
                while !timed_out.get() {
                    let mut job_ctx: *mut qjs::JSContext = std::ptr::null_mut();
                    let status = unsafe { qjs::JS_ExecutePendingJob(rt_ptr, &mut job_ctx) };
                    if status == 0 {
                        break;
                    }
                    if status < 0 {
                        run_err = Some(format_exception(&ctx));
                        break;
                    }
                }
            }
            Ok(run_err)
        })?;
        drop(_guard);

        let gas_peak = peak.get().max(budget.get());
        if timed_out.get() {
            err = Some("out of gas".to_string());
        }
        let used = runtime.memory_usage().malloc_size.max(0) as u64;
        let memory = if err.as_ref().is_some_and(|e| e.contains("out of memory") || e.contains("used more memory")) {
            used.max(limits.memory)
        } else {
            used
        };
        Ok(Ended { error: err, memory, gas_peak })
    }
}

fn format_exception(ctx: &Ctx<'_>) -> String {
    let thrown = ctx.catch();
    if let Some(e) = thrown.as_exception() {
        let msg = e.message().unwrap_or_default();
        let name = e.get::<_, String>("name").unwrap_or_else(|_| "Error".into());
        if msg.contains("out of memory") {
            return "out of memory".into();
        }
        return format!("{name}: {msg}");
    }
    match thrown.as_string().and_then(|s| s.to_string().ok()) {
        Some(s) if s.contains("out of memory") => "out of memory".into(),
        Some(s) => s,
        None => "the JS extension failed".into(),
    }
}

fn text(ctx: &rquickjs::Ctx<'_>, stopped: &Cell<bool>, limits: &JsLimits) -> String {
    let thrown = ctx.catch();
    if stopped.get() {
        return format!("the script ran longer than {} s", limits.time.as_secs_f64());
    }
    if let Some(e) = thrown.as_exception() {
        let msg = e.message().unwrap_or_default();
        let name = e.get::<_, String>("name").unwrap_or_else(|_| "Error".into());
        if msg.contains("out of memory") {
            return "the script used more memory than it may".into();
        }
        return format!("{name}: {msg}");
    }
    match thrown.as_string().and_then(|s| s.to_string().ok()) {
        Some(s) => s,
        None => "the script threw something that is not an error".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn run(script: &str) -> Result<String, String> {
        QuickJsEngine.eval(script, "t.js", &JsLimits::default())
    }

    #[test]
    fn values_come_back_as_json() {
        assert_eq!(run("1+2").unwrap(), "3");
        assert_eq!(run("'abc'").unwrap(), "\"abc\"");
        assert_eq!(run("[1,'a',null]").unwrap(), "[1,\"a\",null]");
        assert_eq!(run("({k:1})").unwrap(), "{\"k\":1}");
        assert_eq!(run("1.5").unwrap(), "1.5");
        assert_eq!(run("undefined").unwrap(), "null");
        assert_eq!(run("(function(){})").unwrap(), "null");
        assert_eq!(run("var a = 40; a + 2").unwrap(), "42", "global code, the last value");
    }

    #[test]
    fn an_error_names_itself() {
        assert_eq!(run("nope()").unwrap_err(), "ReferenceError: nope is not defined");
        assert!(run("1 +").unwrap_err().starts_with("SyntaxError"));
        assert_eq!(run("throw 'plain'").unwrap_err(), "plain");
    }

    #[test]
    fn a_script_has_nothing_but_the_language() {
        for name in ["fetch", "XMLHttpRequest", "setTimeout", "require", "process", "window", "document", "std", "os"] {
            assert_eq!(run(&format!("typeof {name}")).unwrap(), "\"undefined\"", "{name} should not exist");
        }
    }

    #[test]
    fn a_context_is_fresh_every_time() {
        run("var left = 1").unwrap();
        assert_eq!(run("typeof left").unwrap(), "\"undefined\"");
    }

    #[test]
    fn a_script_that_never_ends_is_stopped() {
        let t = Instant::now();
        let e = QuickJsEngine.eval("while(true){}", "t.js", &JsLimits { time: Duration::from_millis(300), memory: 64 << 20 }).unwrap_err();
        assert!(e.contains("ran longer than"), "{e}");
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    }

    #[test]
    fn a_script_that_takes_too_much_memory_is_stopped() {
        let e = QuickJsEngine.eval("var a=[]; while(true){ a.push('x'.repeat(1000000)); }", "t.js", &JsLimits { time: Duration::from_secs(5), memory: 16 << 20 }).unwrap_err();
        assert!(e.contains("memory"), "{e}");
    }

    /// The kind of script extensions evaluate: a site's packed player (Dean Edwards' packer), whose
    /// result is the unpacked player code. The sample packs `var player = {file: "https://cdn.example/v/master.m3u8"}`.
    #[test]
    fn a_packed_player_script_unpacks() {
        let packed = r#"eval(function(p,a,c,k,e,d){while(c--)if(k[c])p=p.replace(new RegExp('\\b'+c.toString(a)+'\\b','g'),k[c]);return p}('0 1={2:"3://4.5/6/7.8"}',9,9,'var|player|file|https|cdn|example|v|master|m3u8'.split('|'),0,{}))"#;
        let unpacked = run(&format!("(function(){{ var out; var eval = function(s){{ out = s; }}; {packed}; return out; }})()")).unwrap();
        assert_eq!(unpacked, "\"var player={file:\\\"https://cdn.example/v/master.m3u8\\\"}\"");
    }

    #[test]
    fn a_big_script_and_a_big_answer() {
        let s = format!("var s = '{}'; s.length", "a".repeat(300_000));
        assert_eq!(run(&s).unwrap(), "300000");
        assert_eq!(run("'ab'.repeat(200000)").unwrap().len(), 400_002);
    }

    #[test]
    fn js_module_host_binary_typed_arrays_and_subarrays() {
        use crate::instance::{Code, Instance, Prefs, Setup};
        use crate::net::{Net, Request, Response};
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
                        var subKeyBuf = new Uint8Array([0, 0, 115, 117, 98, 9]);
                        holoHost.prefSet(subKeyBuf.subarray(2, 5), "oksub");
                        var skLen = holoHost.prefGet("sub");
                        var skVal = skLen >= 0 ? holoHost.takeText(skLen) : "";
                        if (skVal !== "oksub") throw new Error("subarray pref failed: " + skVal);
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
                        holoHost.log("quickjs bin ok");
                        var okPrefix = [79, 75, 10];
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
            name: "binqjs".into(),
            code: Arc::new(Code::Owned(script.as_bytes().to_vec())),
            limits: Default::default(),
            net: Arc::new(BinNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: Some(Arc::new(QuickJsEngine)),
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();

        assert_eq!(inst.ask("version", Duration::from_secs(10)).unwrap().trim(), "5");
        assert!(inst.ask("sources", Duration::from_secs(10)).unwrap().contains("BinSrc"));
        let raw = inst.ask_bytes("bin", Duration::from_secs(10)).unwrap();
        assert!(raw.ends_with(&[0x89, 0x50, 0x4e, 0x47, 0x00, 0xff]), "binary bytes corrupted: {raw:?}");
    }

    #[test]
    fn js_module_compat_shim_runs_holomain() {
        use crate::instance::{Code, Instance, Prefs, Setup};
        use crate::net::{Net, Request, Response};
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
                        var hasTimers = (typeof performance !== "undefined" && typeof performance.now === "function" && performance.now() >= 0 && typeof setTimeout === "function");
                        holo.results.push("OK\n" + has + "|" + (resp && resp.indexOf("hello") !== -1) + "|" + hasTimers + "\n");
                    } else {
                        holo.results.push("ERROR nope\n");
                    }
                }
                if (cb) cb();
            }
        "#;

        let inst = Instance::start(Setup {
            name: "compatqjs".into(),
            code: Arc::new(Code::Owned(script.as_bytes().to_vec())),
            limits: Default::default(),
            net: Arc::new(TextNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: None,
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();

        assert_eq!(inst.ask("version", Duration::from_secs(10)).unwrap().trim(), "3");
        assert_eq!(inst.ask("ping", Duration::from_secs(10)).unwrap().trim(), "true:abc|true|true");
    }

    #[test]
    fn js_module_exception_and_memory_limit_report_failure() {
        use crate::instance::{Code, Instance, Prefs, Setup};
        use crate::net::{Net, Request, Response};
        use std::sync::Arc;

        struct NoNet;
        impl Net for NoNet {
            fn send(&self, _: &Request) -> Result<Response, String> {
                Err("offline".into())
            }
        }

        let inst = Instance::start(Setup {
            name: "badqjs".into(),
            code: Arc::new(Code::Owned(b"function holoMain() { boom(); }".to_vec())),
            limits: Default::default(),
            net: Arc::new(NoNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: None,
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();
        let err = inst.ask("version", Duration::from_secs(10)).unwrap_err();
        assert!(err.contains("boom"), "{err}");

        let oom = Instance::start(Setup {
            name: "oomqjs".into(),
            code: Arc::new(Code::Owned(b"function holoMain() { var a=[]; while(true) a.push('x'.repeat(1<<20)); }".to_vec())),
            limits: Limits { memory: 8 << 20, ..Limits::default() },
            net: Arc::new(NoNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: None,
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();
        let oom_err = oom.ask("version", Duration::from_secs(10)).unwrap_err();
        assert!(oom_err.contains("memory"), "{oom_err}");
    }

    #[test]
    fn js_module_bytecode_cache_roundtrip_invalidation_and_corrupt_fallback() {
        use crate::instance::{Code, Instance, Prefs, Setup};
        use crate::net::{Net, Request, Response};
        use std::sync::Arc;

        struct NoNet;
        impl Net for NoNet {
            fn send(&self, _: &Request) -> Result<Response, String> {
                Err("offline".into())
            }
        }

        let dir = std::env::temp_dir().join(format!("holo-qjsb-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let js_path = dir.join("ext.js");
        let qjsb_path = dir.join("ext.qjsb");

        let make_script = |ver: &str| {
            format!(
                r#"function holoMain() {{
                    while (true) {{
                        var n = holoHost.nextCmd();
                        if (n < 0) break;
                        var cmd = holoHost.takeText(n);
                        if (cmd === "version") holoHost.result("OK\n{ver}\n");
                        else holoHost.result("ERROR unknown\n");
                    }}
                }}"#
            )
        };
        let run_ver = |path: &Path| {
            let inst = Instance::start(Setup {
                name: "qjsb".into(),
                code: Arc::new(Code::map(path).unwrap()),
                limits: Default::default(),
                net: Arc::new(NoNet),
                prefs: Prefs::default(),
                thread_stack: 16 << 20,
                max_sleep: Duration::from_secs(1),
                js: None,
                js_limits: JsLimits::default(),
                js_module: Some(Arc::new(QuickJsEngine)),
            })
            .unwrap();
            inst.ask("version", Duration::from_secs(10)).unwrap().trim().to_string()
        };

        std::fs::write(&js_path, make_script("v1")).unwrap();
        assert_eq!(run_ver(&js_path), "v1");
        assert!(qjsb_path.is_file(), "first boot should write .qjsb cache");

        // Second boot hits .qjsb cache cleanly.
        assert_eq!(run_ver(&js_path), "v1");

        // Corrupt bytecode payload falls back to source and rewrites valid cache.
        let mut corrupt = std::fs::read(&qjsb_path).unwrap();
        for b in &mut corrupt[QJSB_HEADER_LEN..] {
            *b ^= 0xFF;
        }
        std::fs::write(&qjsb_path, &corrupt).unwrap();
        assert_eq!(run_ver(&js_path), "v1");
        assert!(qjsb_path.is_file(), "corrupt cache should be regenerated");

        // Updated JS source invalidates old hash and caches new version.
        std::fs::write(&js_path, make_script("v2")).unwrap();
        assert_eq!(run_ver(&js_path), "v2");
        assert_eq!(run_ver(&js_path), "v2");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn js_module_drains_async_promise_microtasks() {
        use crate::instance::{Code, Instance, Prefs, Setup};
        use crate::net::{Net, Request, Response};
        use std::sync::Arc;

        struct NoNet;
        impl Net for NoNet {
            fn send(&self, _: &Request) -> Result<Response, String> {
                Err("offline".into())
            }
        }

        let script = r#"
            function holoMain() {
                function pump() {
                    var n = holoHost.nextCmd();
                    if (n < 0) return;
                    var cmd = holoHost.takeText(n);
                    Promise.resolve(cmd).then(function(c) {
                        return Promise.resolve("async:" + c);
                    }).then(function(val) {
                        holoHost.result("OK\n" + val + "\n");
                        pump();
                    }).catch(function(e) {
                        holoHost.result("ERROR " + String(e) + "\n");
                        pump();
                    });
                }
                pump();
            }
        "#;

        let inst = Instance::start(Setup {
            name: "async_test".into(),
            code: Arc::new(Code::Owned(script.as_bytes().to_vec())),
            limits: Default::default(),
            net: Arc::new(NoNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: None,
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();

        assert_eq!(inst.ask("one", Duration::from_secs(10)).unwrap().trim(), "async:one");
        assert_eq!(inst.ask("two", Duration::from_secs(10)).unwrap().trim(), "async:two");
    }

    #[test]
    fn js_module_native_html_and_utf8_host_bindings() {
        use crate::instance::{Code, Instance, Prefs, Setup};
        use crate::net::{Net, Request, Response};
        use std::sync::Arc;

        struct NoNet;
        impl Net for NoNet {
            fn send(&self, _: &Request) -> Result<Response, String> {
                Err("offline".into())
            }
        }

        let script = r#"
        function holoMain() {
            while (true) {
                var n = holoHost.nextCmd();
                if (n < 0) break;
                var cmd = holoHost.takeText(n);
                if (cmd === "test") {
                    var html = '<div class="row"><a href="/ch/1">Ch 1</a></div><div class="row"><a href="/ch/2">Ch 2</a></div>';
                    var bytes = new Int8Array(html.length);
                    for (var i = 0; i < html.length; i++) bytes[i] = html.charCodeAt(i);
                    var decoded = holoHost.utf8Decode(bytes, 0, bytes.length);
                    var doc = holoHost.htmlParse(bytes, 0, bytes.length, 'https://ex.test/m/', 0);
                    var rows = holoHost.htmlIds(doc, 0, 0, 'div.row');
                    var links = holoHost.htmlIds(doc, rows, 0, '> a');
                    var out = [decoded === html ? 'utf8ok' : 'bad', rows.length, links.length];
                    for (var j = 0; j < links.length; j++) {
                        out.push(holoHost.htmlStr(doc, links[j], 1, 'href', ''));
                        out.push(holoHost.htmlStr(doc, links[j], 2, '', ''));
                    }
                    holoHost.result('OK\n' + out.join('|') + '\n');
                } else {
                    holoHost.result('OK\n4\n');
                }
            }
        }
        "#;
        let inst = Instance::start(Setup {
            name: "html".into(),
            code: Arc::new(Code::Owned(script.as_bytes().to_vec())),
            limits: Default::default(),
            net: Arc::new(NoNet),
            prefs: Prefs::default(),
            thread_stack: 16 << 20,
            max_sleep: Duration::from_secs(1),
            js: None,
            js_limits: JsLimits::default(),
            js_module: Some(Arc::new(QuickJsEngine)),
        })
        .unwrap();
        assert_eq!(
            inst.ask("test", Duration::from_secs(10)).unwrap().trim(),
            "utf8ok|2|2|https://ex.test/ch/1|Ch 1|https://ex.test/ch/2|Ch 2"
        );
    }
}

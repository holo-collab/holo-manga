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

#[derive(Default)]
pub struct Jsc;

#[cfg(not(any(target_os = "ios", target_os = "macos")))]
impl JsEngine for Jsc {
    fn eval(&self, _: &str, _: &str, _: &JsLimits) -> Result<String, String> {
        Err("this system has no script engine for extensions".into())
    }
}

#[cfg(any(target_os = "ios", target_os = "macos"))]
mod apple {
    use super::*;
    use std::ffi::{CStr, CString, c_char, c_double, c_int, c_void};
    use std::sync::OnceLock;

    type Group = *const c_void;
    type Context = *mut c_void;
    type Value = *const c_void;
    type JsString = *mut c_void;
    type Terminate = extern "C" fn(Context) -> bool;
    type SetLimit = unsafe extern "C" fn(Group, c_double, Option<Terminate>, *mut c_void);

    #[link(name = "JavaScriptCore", kind = "framework")]
    unsafe extern "C" {
        fn JSContextGroupCreate() -> Group;
        fn JSContextGroupRelease(group: Group);
        fn JSGlobalContextCreateInGroup(group: Group, class: *const c_void) -> Context;
        fn JSGlobalContextRelease(ctx: Context);
        fn JSStringCreateWithUTF8CString(s: *const c_char) -> JsString;
        fn JSStringRelease(s: JsString);
        fn JSStringGetMaximumUTF8CStringSize(s: JsString) -> usize;
        fn JSStringGetUTF8CString(s: JsString, buf: *mut c_char, size: usize) -> usize;
        fn JSEvaluateScript(ctx: Context, script: JsString, this: *const c_void, source: JsString, line: c_int, exception: *mut Value) -> Value;
        fn JSValueCreateJSONString(ctx: Context, value: Value, indent: u32, exception: *mut Value) -> JsString;
        fn JSValueToStringCopy(ctx: Context, value: Value, exception: *mut Value) -> JsString;
        fn JSValueIsUndefined(ctx: Context, value: Value) -> bool;
        fn JSValueIsObject(ctx: Context, value: Value) -> bool;
        fn JSValueIsSymbol(ctx: Context, value: Value) -> bool;
        fn JSValueToObject(ctx: Context, value: Value, exception: *mut Value) -> *const c_void;
        fn JSObjectIsFunction(ctx: Context, object: *const c_void) -> bool;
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
//! Scripts for extensions. Mihon gives extensions a JavaScript engine (QuickJS): an extension
//! evaluates a site's script, often a packed player script, and reads a string back. A module
//! cannot carry an engine, so it asks the app through the import `holo.js_eval`, shaped like
//! `holo.http`: the request goes in, the length of the answer comes back, `holo.take` reads it.
//!
//! - request: the script's file name (for error messages; `?` when unknown), a line break,
//!   then the script, all UTF-8. At most [MAX_SCRIPT] bytes.
//! - answer: one JSON object, `{"ok":true,"value":<json>}` or `{"ok":false,"error":"<text>"}`.
//!   The value is the script's last value with `JSON.stringify` rules (strings, numbers,
//!   booleans, null, arrays, objects; undefined and functions are `null`). At most
//!   [MAX_ANSWER] bytes.
//!
//! Each call runs in a fresh context that is dropped afterwards: the extensions' scripts do not
//! depend on state left by an earlier call (each `QuickJs.create()` in the converted extensions
//! evaluates once). The script has no network, no files, no timers and no access to the app: the
//! host gives the engine nothing but the language itself. The time it may run and the memory it
//! may take are in [JsLimits]; an engine that cannot enforce one says so in its docs.

use std::time::Duration;

/// The largest script a module may send.
pub const MAX_SCRIPT: usize = 4 << 20;
/// The largest answer a script may give back.
pub const MAX_ANSWER: usize = 1 << 20;

/// What one script may use.
#[derive(Clone, Copy, Debug)]
pub struct JsLimits {
    /// How long it may run; the engine stops it after that.
    pub time: Duration,
    /// How much memory its engine may take, in bytes (0: the engine's own limit).
    pub memory: usize,
}

impl Default for JsLimits {
    fn default() -> Self {
        JsLimits { time: Duration::from_secs(5), memory: 64 << 20 }
    }
}

/// What the app implements. Called on the module's thread, one call at a time per module (modules
/// run on threads of their own, so several calls may be running at once).
pub trait JsEngine: Send + Sync {
    /// Runs [script] in a fresh context. Ok: the last value as JSON text (`null` for a value JSON
    /// cannot hold); Err: the error's text, a thrown error's `name: message` or a limit's reason.
    fn eval(&self, script: &str, file_name: &str, limits: &JsLimits) -> Result<String, String>;
}

fn fail(text: &str) -> Vec<u8> {
    serde_json::json!({"ok": false, "error": text}).to_string().into_bytes()
}

/// The answer to one `js_eval` request: always an answer (a refusal is an `ok: false` object, so
/// the module throws a normal script error).
pub fn answer(engine: Option<&dyn JsEngine>, request: &[u8], limits: &JsLimits) -> Vec<u8> {
    let Some(engine) = engine else {
        return fail("js_eval is not available: this app does not run scripts for modules");
    };
    if request.len() > MAX_SCRIPT {
        return fail("the script is larger than 4 MB");
    }
    let Ok(text) = std::str::from_utf8(request) else {
        return fail("the script is not text");
    };
    let (file, script) = text.split_once('\n').unwrap_or(("?", text));
    let file = if file.is_empty() || file.len() > 200 { "?" } else { file };
    match engine.eval(script, file, limits) {
        Ok(value) => {
            if serde_json::from_str::<serde_json::Value>(&value).is_err() {
                return fail("the script engine gave something that is not JSON");
            }
            let out = format!("{{\"ok\":true,\"value\":{value}}}");
            if out.len() > MAX_ANSWER { fail("the script's result is larger than 1 MB") } else { out.into_bytes() }
        }
        Err(e) => fail(&e.chars().take(2000).collect::<String>()),
    }
}

/// For tests: answers from a table of scripts and counts the calls. A script that is not in the
/// table is an error "no such script".
#[derive(Default)]
pub struct FakeJs {
    pub table: std::collections::HashMap<String, Result<String, String>>,
    pub seen: std::sync::Mutex<Vec<(String, String, JsLimitsRecord)>>,
}

/// What a fake engine remembers of the limits it was given.
pub type JsLimitsRecord = (Duration, usize);

impl FakeJs {
    pub fn with(mut self, script: &str, result: Result<&str, &str>) -> FakeJs {
        self.table.insert(script.to_string(), result.map(str::to_string).map_err(str::to_string));
        self
    }
}

impl JsEngine for FakeJs {
    fn eval(&self, script: &str, file_name: &str, limits: &JsLimits) -> Result<String, String> {
        self.seen.lock().unwrap().push((script.to_string(), file_name.to_string(), (limits.time, limits.memory)));
        self.table.get(script).cloned().unwrap_or_else(|| Err("no such script".into()))
    }
}

/// Lightweight `globalThis.holo` compatibility shim for offline-PoC scripts (`poc/jsc`)
/// built before `holoHost` TypedArray bindings. New JS builds call `holoHost` directly.
#[cfg(any(feature = "quickjs", feature = "jsc"))]
pub(crate) const HOLO_COMPAT_SHIM: &str = r#"(function(){
    if (typeof globalThis.performance === 'undefined') {
        var t0 = holoHost.nowMs();
        globalThis.performance = { now: function() { return holoHost.nowMs() - t0; } };
    }
    if (typeof globalThis.setTimeout === 'undefined') {
        globalThis.setTimeout = function() { return 0; };
        globalThis.clearTimeout = function() {};
    }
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

#[cfg(feature = "quickjs")]
pub mod quickjs;
#[cfg(feature = "jsc")]
pub mod jsc;

#[cfg(test)]
mod tests {
    use super::*;

    fn run(js: &FakeJs, req: &str) -> serde_json::Value {
        serde_json::from_slice(&answer(Some(js), req.as_bytes(), &JsLimits::default())).unwrap()
    }

    #[test]
    fn a_value_comes_back_as_json() {
        let js = FakeJs::default().with("1+2", Ok("3")).with("'abc'", Ok("\"abc\"")).with("[1,'a',null]", Ok("[1,\"a\",null]"));
        assert_eq!(run(&js, "main.js\n1+2"), serde_json::json!({"ok": true, "value": 3}));
        assert_eq!(run(&js, "?\n'abc'"), serde_json::json!({"ok": true, "value": "abc"}));
        assert_eq!(run(&js, "?\n[1,'a',null]"), serde_json::json!({"ok": true, "value": [1, "a", null]}));
    }

    #[test]
    fn the_file_name_and_the_limits_reach_the_engine() {
        let js = FakeJs::default().with("x", Ok("null"));
        run(&js, "player.js\nx");
        run(&js, "x"); // no file name line at all: the whole request is the script
        let seen = js.seen.lock().unwrap();
        assert_eq!(seen[0].1, "player.js");
        assert_eq!(seen[1].1, "?");
        assert_eq!(seen[0].2, (Duration::from_secs(5), 64 << 20));
    }

    #[test]
    fn an_error_is_an_error_answer() {
        let js = FakeJs::default().with("boom", Err("ReferenceError: nope is not defined"));
        assert_eq!(run(&js, "?\nboom"), serde_json::json!({"ok": false, "error": "ReferenceError: nope is not defined"}));
    }

    #[test]
    fn no_engine_says_so() {
        let a: serde_json::Value = serde_json::from_slice(&answer(None, b"?\n1", &JsLimits::default())).unwrap();
        assert_eq!(a["ok"], false);
        assert!(a["error"].as_str().unwrap().starts_with("js_eval is not available"));
    }

    #[test]
    fn limits_on_what_goes_in_and_comes_out() {
        let big = format!("?\n{}", "a".repeat(MAX_SCRIPT));
        let js = FakeJs::default();
        assert_eq!(run(&js, &big)["ok"], false);
        assert!(js.seen.lock().unwrap().is_empty(), "a script over the limit never reaches the engine");
        let huge = format!("\"{}\"", "b".repeat(MAX_ANSWER));
        let js = FakeJs::default().with("long", Ok(&huge));
        let a = run(&js, "?\nlong");
        assert_eq!(a["ok"], false);
        assert!(a["error"].as_str().unwrap().contains("larger than 1 MB"));
        // not text, and an engine that returns junk
        let a: serde_json::Value = serde_json::from_slice(&answer(Some(&js), &[0xff, 0xfe], &JsLimits::default())).unwrap();
        assert_eq!(a["ok"], false);
        let js = FakeJs::default().with("junk", Ok("{oops"));
        assert_eq!(run(&js, "?\njunk")["ok"], false);
    }

    #[test]
    fn a_long_error_text_is_cut() {
        let js = FakeJs::default().with("e", Err(&"x".repeat(5000)));
        assert_eq!(run(&js, "?\ne")["error"].as_str().unwrap().len(), 2000);
    }
}

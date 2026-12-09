//! A script engine made of QuickJS (the engine Mihon gives extensions), through `rquickjs`.
//! One runtime and context per call: a memory cap, a stack cap, and an interrupt handler that
//! stops the script when its time is up. For Linux and desktop and for the tests; the iPhone
//! uses the system's JavaScriptCore instead (no code generation, nothing to build).

use super::{JsEngine, JsLimits};
use rquickjs::context::EvalOptions;
use rquickjs::{Context, Runtime, Value};
use std::cell::Cell;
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
}

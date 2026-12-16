//! The script call as a module uses it: a module sends a script, the app's engine answers.

use holo_ext_wasm::instance::{Code, Instance, Prefs, Setup};
use holo_ext_wasm::js::quickjs::QuickJsEngine;
use holo_ext_wasm::js::{FakeJs, JsEngine};
use holo_ext_wasm::net::{Net, Request, Response};
use holo_ext_wasm::testing::js_module_js;
use holo_ext_wasm::vm::Limits;
use std::sync::Arc;
use std::time::Duration;

struct NoNet;
impl Net for NoNet {
    fn send(&self, _: &Request) -> Result<Response, String> {
        Err("offline".into())
    }
}

fn instance(js: Option<Arc<dyn JsEngine>>) -> Instance {
    Instance::start(Setup {
        name: "jsmod".into(),
        code: Arc::new(Code::Owned(js_module_js().as_bytes().to_vec())),
        limits: Limits::default(),
        net: Arc::new(NoNet),
        prefs: Prefs::default(),
        thread_stack: 16 << 20,
        max_sleep: Duration::from_secs(1),
        js,
        js_limits: Default::default(),
        js_module: Some(Arc::new(QuickJsEngine)),
    })
    .unwrap()
}

fn ask(inst: &Instance, cmd: &str) -> serde_json::Value {
    serde_json::from_str(&inst.ask(cmd, Duration::from_secs(20)).unwrap()).unwrap()
}

#[test]
fn a_module_gets_the_engine_answer() {
    let js = FakeJs::default().with("1+2", Ok("3")).with("bad", Err("SyntaxError: unexpected token"));
    let inst = instance(Some(Arc::new(js)));
    assert_eq!(ask(&inst, "main.js\n1+2"), serde_json::json!({"ok": true, "value": 3}));
    assert_eq!(ask(&inst, "?\nbad"), serde_json::json!({"ok": false, "error": "SyntaxError: unexpected token"}));
    assert!(inst.alive(), "a script error does not end the module");
}

#[test]
fn a_module_with_no_engine_behind_it_gets_a_clear_error() {
    let inst = instance(None);
    let a = ask(&inst, "?\n1+2");
    assert_eq!(a["ok"], false);
    assert!(a["error"].as_str().unwrap().contains("not available"), "{a}");
}

#[test]
fn a_big_script_goes_through_whole() {
    // A packed player script is tens of kilobytes; the module's memory is 40 pages here.
    let script = format!("{}", "x".repeat(100_000));
    let js = FakeJs::default().with(&script, Ok("\"ok\""));
    let inst = instance(Some(Arc::new(js)));
    assert_eq!(ask(&inst, &format!("p.js\n{script}")), serde_json::json!({"ok": true, "value": "ok"}));
}

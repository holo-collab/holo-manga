//! The JavaScript engines extensions use through the helper (QuickJS, as on phones).

use manga_ext_host::helper::{Handlers, Helper, Launch};
use manga_ext_host::js::Engines;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn eval(js: &Engines, engine: u64, script: &str) -> Value {
    js.handle(&json!({"op": "eval", "engine": engine, "script": script}))
}

#[test]
fn values_come_back_as_json_with_fractions_marked() {
    let js = Engines::new(Duration::from_secs(5));
    assert_eq!(eval(&js, 1, "'a' + 'b'"), json!({"value": "ab"}));
    assert_eq!(eval(&js, 1, "40 + 2"), json!({"value": 42}));
    assert_eq!(eval(&js, 1, "5 / 2"), json!({"value": {"f": 2.5}}));
    assert_eq!(eval(&js, 1, "1 < 2"), json!({"value": true}));
    assert_eq!(eval(&js, 1, "undefined"), json!({"value": null}));
    assert_eq!(eval(&js, 1, "['x', 1, [true]]"), json!({"value": ["x", 1, [true]]}));
}

#[test]
fn an_engine_keeps_what_it_defined_and_engines_are_separate() {
    let js = Engines::new(Duration::from_secs(5));
    eval(&js, 1, "globalThis.key = 'one'");
    eval(&js, 2, "globalThis.key = 'two'");
    assert_eq!(eval(&js, 1, "key"), json!({"value": "one"}));
    assert_eq!(eval(&js, 2, "key"), json!({"value": "two"}));
    js.handle(&json!({"op": "close", "engine": 1}));
    assert_eq!(eval(&js, 1, "typeof key"), json!({"value": "undefined"}));
}

#[test]
fn modern_javascript_runs() {
    let js = Engines::new(Duration::from_secs(5));
    let script = "class A { #x = 2; get x() { return this.#x } }; const o = {a: {b: [1, 2]}}; \
                  const f = async () => 1; [new A().x, o?.a?.b.at(-1), ...[3]].join(',') + (0n + 5n)";
    assert_eq!(eval(&js, 1, script), json!({"value": "2,2,35"}));
}

#[test]
fn script_errors_come_back_as_messages() {
    let js = Engines::new(Duration::from_secs(5));
    let syntax = eval(&js, 1, "nope(");
    assert!(syntax["err"].as_str().unwrap().contains("SyntaxError") || syntax["err"].as_str().unwrap().contains("expecting"), "{syntax}");
    let thrown = eval(&js, 1, "throw new Error('broken key')");
    assert!(thrown["err"].as_str().unwrap().contains("broken key"), "{thrown}");
}

#[test]
fn a_script_that_never_ends_is_stopped_at_the_limit() {
    let js = Engines::new(Duration::from_millis(300));
    let started = Instant::now();
    let answer = eval(&js, 1, "for (;;) {}");
    assert!(answer["err"].is_string(), "{answer}");
    assert!(started.elapsed() < Duration::from_secs(5));
    // The engine still works afterwards.
    assert_eq!(eval(&js, 1, "1 + 1"), json!({"value": 2}));
}

#[test]
fn the_helper_s_javascript_questions_are_answered_by_the_engines() {
    let fake = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/fake_helper.py");
    let launch = Launch { program: "python3".into(), args: vec![fake.display().to_string()], ready_limit: Duration::from_secs(10) };
    let h = Helper::start(&launch, Handlers::default().with_javascript(Duration::from_secs(5))).unwrap();
    let body = json!({"op": "eval", "engine": 1, "script": "6 * 7"});
    let reply = h.ask("ask_app", json!({"kind": "js", "body": body}), Duration::from_secs(10)).unwrap();
    assert_eq!(reply["value"], 42);
    // Other questions still go to the app's own handler.
    let other = h.ask("ask_app", json!({"url": "https://site/check"}), Duration::from_secs(10)).unwrap();
    assert!(other["err"].as_str().unwrap().contains("page"), "{other}");
}

use manga_ext_host::helper::{Handlers, Helper, Launch};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(10);

fn fake(extra: &[&str]) -> Launch {
    let script = format!("{}/tests/data/fake_helper.py", env!("CARGO_MANIFEST_DIR"));
    let mut args = vec!["-u".to_string(), script];
    args.extend(extra.iter().map(|s| s.to_string()));
    Launch { program: "python3".into(), args, ready_limit: Duration::from_secs(5) }
}

fn start(extra: &[&str], handlers: Handlers) -> Helper {
    Helper::start(&fake(extra), handlers).unwrap()
}

#[test]
fn requests_get_their_own_answers_even_side_by_side() {
    let h = Arc::new(start(&[], Handlers::default()));
    let threads: Vec<_> = (0..8)
        .map(|n| {
            let h = h.clone();
            std::thread::spawn(move || h.ask("echo", json!({"value": n}), LIMIT).unwrap())
        })
        .collect();
    let answers: Vec<Value> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(answers, (0..8).map(|n| json!(n)).collect::<Vec<_>>());
}

#[test]
fn a_failed_request_gives_its_reason() {
    let h = start(&[], Handlers::default());
    assert_eq!(h.ask("fail", json!({}), LIMIT).unwrap_err(), "the site answered HTTP 500");
}

#[test]
fn the_helper_can_ask_the_app_and_gets_the_reply() {
    let notices = Arc::new(Mutex::new(Vec::new()));
    let seen = notices.clone();
    let handlers = Handlers {
        on_call: Arc::new(|kind, msg| json!({"kind": kind, "url": msg["url"], "cookies": []})),
        on_event: Arc::new(move |e| seen.lock().unwrap().push(e["text"].clone())),
        ..Handlers::default()
    };
    let h = start(&[], handlers);
    let reply = h.ask("ask_app", json!({"url": "https://site/check"}), LIMIT).unwrap();
    assert_eq!(reply["kind"], "page");
    assert_eq!(reply["url"], "https://site/check");
    assert_eq!(reply["reply"], 77, "the reply carries the question's number");
    assert_eq!(*notices.lock().unwrap(), vec![json!("asked")]);
}

#[test]
fn requests_waiting_when_the_helper_stops_fail_at_once() {
    let h = Arc::new(start(&[], Handlers::default()));
    let waiting = {
        let h = h.clone();
        std::thread::spawn(move || h.ask("slow", json!({}), LIMIT))
    };
    std::thread::sleep(Duration::from_millis(200));
    let t = Instant::now();
    // The helper crashes while a request is waiting.
    std::process::Command::new("kill").arg("-9").arg(h.pid().to_string()).status().unwrap();
    assert_eq!(waiting.join().unwrap().unwrap_err(), "the extension helper stopped");
    assert!(t.elapsed() < Duration::from_secs(3));
    assert_eq!(h.ask("echo", json!({"value": 1}), LIMIT).unwrap_err(), "the extension helper stopped");
}

#[test]
fn a_request_with_no_answer_gives_up_at_its_limit() {
    let h = start(&[], Handlers::default());
    let t = Instant::now();
    let err = h.ask("slow", json!({}), Duration::from_millis(300)).unwrap_err();
    assert_eq!(err, "slow got no answer within 0.3 s");
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_helper_that_never_gets_ready_is_reported() {
    let mut launch = fake(&["--never-ready"]);
    launch.ready_limit = Duration::from_millis(500);
    let err = Helper::start(&launch, Handlers::default()).err().unwrap();
    assert_eq!(err, "the extension helper didn't start within 0.5 s");
}

#[test]
fn a_missing_java_is_reported() {
    let launch = Launch { program: "/nonexistent/java".into(), args: vec![], ready_limit: LIMIT };
    assert!(Helper::start(&launch, Handlers::default()).err().unwrap().starts_with("couldn't start the extension helper (/nonexistent/java)"));
}

#[test]
fn the_helpers_log_reaches_the_app() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let seen = lines.clone();
    let h = start(&[], Handlers { on_log: Arc::new(move |l| seen.lock().unwrap().push(l.to_string())), ..Handlers::default() });
    h.ask("echo", json!({"value": 0}), LIMIT).unwrap();
    let t = Instant::now();
    while lines.lock().unwrap().is_empty() && t.elapsed() < LIMIT {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(*lines.lock().unwrap(), vec!["I/fake: started"]);
}

#[test]
fn closing_the_helper_stops_its_process() {
    let h = start(&[], Handlers::default());
    let pid = h.pid();
    drop(h);
    let gone = !std::path::Path::new(&format!("/proc/{pid}")).exists()
        || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| s.contains(") Z "));
    assert!(gone, "process {pid} still running");
}

#[test]
fn the_java_launch_has_the_settings_extensions_need() {
    let l = Launch::java("/opt/java/bin/java".as_ref(), "/app/helper".as_ref(), "/home/me/.local/share/holo".as_ref());
    assert_eq!(l.program, std::path::PathBuf::from("/opt/java/bin/java"));
    assert!(l.args.contains(&"-XX:-BytecodeVerificationRemote".to_string()));
    assert!(l.args.contains(&"-Dholo.data=/home/me/.local/share/holo".to_string()));
    assert_eq!(l.args[l.args.len() - 3..], ["-cp".to_string(), "/app/helper/*".to_string(), "holo.MainKt".to_string()]);
}

#[test]
fn the_java_launch_starts_small_and_grows_only_when_needed() {
    let l = Launch::java("java".as_ref(), "/app/helper".as_ref(), "/d".as_ref());
    let has = |a: &str| l.args.iter().any(|x| x == a);
    assert!(has("-Xms16m") && has("-Xmx512m"), "a small heap to start, with room to grow");
    assert!(has("-XX:+UseSerialGC"), "the simple collector keeps little memory around");
    assert!(has("-XX:TieredStopAtLevel=1"), "the quick compiler only");
    let ignore = l.args.iter().position(|x| x == "-XX:+IgnoreUnrecognizedVMOptions");
    let newer = l.args.iter().position(|x| x == "-XX:+UseCompactObjectHeaders");
    assert!(ignore.is_some() && ignore < newer, "an older Java skips settings it doesn't know instead of refusing to start");
}

#[test]
fn the_helper_says_which_converter_it_has() {
    assert_eq!(start(&[], Handlers::default()).converter(), 5);
}

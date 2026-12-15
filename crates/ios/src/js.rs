//! Apple JavaScriptCore engine re-exported from `holo_ext_wasm::js::jsc`.

pub use holo_ext_wasm::js::jsc::Jsc;

#[cfg(all(test, any(target_os = "ios", target_os = "macos")))]
mod tests {
    use super::Jsc;
    use holo_ext_wasm::js::JsLimits;

    /// By hand, on a Mac: runs a converted anime module's chain (popular, details, episodes, videos, hoster) over the real
    /// network with this engine behind its script call, and prints what each step gave.
    /// `HOLO_JS_MODULE=/path/module.js HOLO_JS_LANG=ru cargo test -p holo-ios --bin holo-ios js_chain -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn js_chain_by_hand() {
        use holo_ext_wasm::instance::{Code, Instance, Prefs, Setup};
        use std::sync::Arc;
        use std::time::Duration;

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

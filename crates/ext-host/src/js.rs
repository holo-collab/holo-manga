//! JavaScript for extensions. Mihon gives extensions the QuickJS engine; the helper
//! sends their scripts here, where the same engine runs them, and gets plain values
//! back. Each engine (one per `QuickJs.create()` in the extension) keeps what its
//! scripts define until it's closed. A script gets a time limit and the engine a
//! memory cap, so a broken or hostile site script can't hang or swamp the app.
//!
//! Requests: `{"op": "eval", "engine": n, "script": "..."}` and `{"op": "close", "engine": n}`.
//! Answers: `{"value": v}` or `{"err": "message"}`. Values are JSON, except that numbers
//! with a fraction come as `{"f": 2.5}`, so whole numbers stay whole on the Java side,
//! as QuickJS gives them.

use rquickjs::{Context, Runtime, Type, Value as Js};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

const MEMORY_CAP: usize = 256 << 20;

type Job = (Value, Sender<Value>);

/// The engines, all on one thread of their own (QuickJS engines stay on the thread that made them).
pub struct Engines {
    jobs: Mutex<Sender<Job>>,
    reply_limit: Duration,
}

struct Engine {
    // Kept alive as long as its context.
    _runtime: Runtime,
    context: Context,
    deadline: Rc<Cell<Option<Instant>>>,
}

impl Engine {
    fn new() -> Result<Engine, String> {
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        runtime.set_memory_limit(MEMORY_CAP);
        let deadline: Rc<Cell<Option<Instant>>> = Rc::default();
        let watch = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || watch.get().is_some_and(|d| Instant::now() > d))));
        let context = Context::full(&runtime).map_err(|e| e.to_string())?;
        Ok(Engine { _runtime: runtime, context, deadline })
    }

    fn eval(&self, script: &str, limit: Duration) -> Value {
        self.deadline.set(Some(Instant::now() + limit));
        let answer = self.context.with(|ctx| {
            let answer = match ctx.eval::<Js, _>(script) {
                Ok(v) => json!({"value": to_json(&v)}),
                Err(rquickjs::Error::Exception) => json!({"err": message(ctx.catch(), limit)}),
                Err(e) => json!({"err": e.to_string()}),
            };
            // Let the engine finish the jobs the script queued (promise callbacks), still within the limit.
            let _ = ctx.drain_jobs();
            answer
        });
        self.deadline.set(None);
        answer
    }
}

fn message(thrown: Js<'_>, limit: Duration) -> String {
    if let Some(e) = thrown.as_exception() {
        let text = e.message().unwrap_or_default();
        if text.contains("interrupted") {
            return format!("the script ran longer than {} s", limit.as_secs_f64());
        }
        let name = e.get::<_, String>("name").unwrap_or_else(|_| "Error".into());
        return format!("{name}: {text}");
    }
    match thrown.as_string().and_then(|s| s.to_string().ok()) {
        Some(s) => s,
        None => "the script threw something that isn't an error".into(),
    }
}

/// QuickJS's values as the helper's QuickJs gives them to extensions; other objects become null.
fn to_json(v: &Js) -> Value {
    match v.type_of() {
        Type::Bool => json!(v.as_bool()),
        Type::Int => json!(v.as_int()),
        Type::Float => {
            let f = v.as_float().unwrap_or(f64::NAN);
            if f.fract() == 0.0 && f.abs() <= f64::from(i32::MAX) { json!(f as i32) } else { json!({"f": f}) }
        }
        Type::String => json!(v.as_string().and_then(|s| s.to_string().ok())),
        Type::Array => Value::Array(v.as_array().map(|a| a.iter::<Js>().map(|x| x.map_or(Value::Null, |x| to_json(&x))).collect()).unwrap_or_default()),
        _ => Value::Null,
    }
}

impl Engines {
    /// Engines whose scripts may each run for at most [limit].
    pub fn new(limit: Duration) -> Engines {
        let (tx, rx) = channel::<Job>();
        std::thread::Builder::new()
            .name("javascript".into())
            .stack_size(8 << 20)
            .spawn(move || {
                let mut engines: HashMap<u64, Engine> = HashMap::new();
                for (msg, reply) in rx {
                    let id = msg["engine"].as_u64().unwrap_or(0);
                    let answer = match msg["op"].as_str() {
                        Some("eval") => {
                            let script = msg["script"].as_str().unwrap_or_default();
                            match engines.entry(id) {
                                std::collections::hash_map::Entry::Occupied(e) => e.get().eval(script, limit),
                                std::collections::hash_map::Entry::Vacant(e) => match Engine::new() {
                                    Ok(engine) => e.insert(engine).eval(script, limit),
                                    Err(err) => json!({"err": format!("couldn't start a JavaScript engine: {err}")}),
                                },
                            }
                        }
                        Some("close") => {
                            engines.remove(&id);
                            json!({"value": null})
                        }
                        other => json!({"err": format!("unknown JavaScript request {other:?}")}),
                    };
                    let _ = reply.send(answer);
                }
            })
            .expect("couldn't start the JavaScript thread");
        Engines { jobs: Mutex::new(tx), reply_limit: limit.saturating_mul(2) }
    }

    /// Answers one request from the helper (see the module notes).
    pub fn handle(&self, msg: &Value) -> Value {
        let (tx, rx) = channel();
        if self.jobs.lock().unwrap().send((msg.clone(), tx)).is_err() {
            return json!({"err": "the JavaScript engine stopped"});
        }
        rx.recv_timeout(self.reply_limit).unwrap_or_else(|_| json!({"err": "the JavaScript engine did not answer"}))
    }
}

impl crate::helper::Handlers {
    /// These handlers, with the helper's JavaScript questions ("js") answered by QuickJS
    /// engines whose scripts may each run for at most [limit]; other questions go on as before.
    pub fn with_javascript(self, limit: Duration) -> crate::helper::Handlers {
        let engines = std::sync::Arc::new(Engines::new(limit));
        let others = self.on_call.clone();
        crate::helper::Handlers {
            on_call: std::sync::Arc::new(move |kind, msg| if kind == "js" { engines.handle(msg) } else { others(kind, msg) }),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_javascript_worker_that_does_not_reply_returns_an_error() {
        let (jobs, _pending) = channel();
        let engines = Engines { jobs: Mutex::new(jobs), reply_limit: Duration::from_millis(1) };
        assert!(engines.handle(&json!({"op": "eval", "script": "true"}))["err"].is_string());
    }
}

//! Hands tracking commands to the list-site worker, and its reports back to the app as
//! messages. The worker itself lives in `holo_track::worker`. It is made but not started until
//! the first tracking command, so a person who never signs in has no thread, no connection and
//! no listener. The phone has no listener at all: the sign-in comes back as `holomanga://` links.

use crate::{Msg, send};
use holo_track::{Lazy, Platform, UreqNet, WorkerConfig};
use jni::objects::{Global, JObject};
use jni::{jni_sig, jni_str};
use manga_core::ui::AppCmd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

static WORKER: OnceLock<Mutex<Lazy>> = OnceLock::new();

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Makes the worker's holder once the app knows its folder. Starts nothing.
pub fn init(data_dir: &Path) {
    let data: PathBuf = data_dir.to_path_buf();
    WORKER.get_or_init(|| {
        let make = move || WorkerConfig {
            data_dir: data.clone(),
            db_path: data.join("manga.db"),
            on: Platform::Phone,
            net: Box::new(UreqNet),
            clients: holo_track::client,
            clock: now_ms,
            loopback_port: 0,
            loopback_wait: holo_track::loopback::LOOPBACK_WAIT,
            gate: Some(Arc::new(crate::tracking_gate::PhoneGate)),
        };
        Mutex::new(Lazy::new(make, Arc::new(|e| send(Msg::Tracking(e)))))
    });
}

/// Handles a tracking command. False for every other command.
pub fn handle(cmd: &AppCmd) -> bool {
    let AppCmd::Tracking(job) = cmd else { return false };
    if let Some(w) = WORKER.get() {
        if let Ok(mut w) = w.lock() {
            w.send(job.clone());
        }
    }
    true
}

/// Tells the job's service the worker has nothing left to do now; `retry` when updates still
/// wait. Both the open app and a window-less run have the same method.
pub fn report_idle(host: &Global<JObject<'static>>, retry: bool) {
    let Some(vm) = crate::JVM.get() else { return };
    let _ = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
        env.call_method(host.as_obj(), jni_str!("onTrackingIdle"), jni_sig!("(Z)V"), &[jni::objects::JValue::Bool(retry)])?;
        Ok(())
    });
}

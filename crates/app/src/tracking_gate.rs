//! How a self-hosted server's tracker updates leave the phone: a call to `TrackerGate` in the
//! app, which sends them with the extension's own connection (30 seconds at most) and reads the
//! extension's saved settings. The class is found once, from a thread that knows the app's
//! classes, because the worker's own thread cannot look it up. Nothing here is logged: addresses
//! and keys pass through.

use holo_track::error::EXTENSION_MISSING;
use holo_track::http::{reply_from_gate, COULD_NOT_REACH, HttpReply, HttpRequest, SourceGate};
use holo_track::Token;
use jni::objects::{Global, JClass, JObject, JString, JValue};
use jni::{jni_sig, jni_str};
use std::sync::OnceLock;

static CLASS: OnceLock<Global<JClass<'static>>> = OnceLock::new();

/// Keeps the gate's class for the worker's thread. Called from the app's own threads (start-up of
/// the window, of a closed-app run, and of the tracking job).
pub fn cache_class(env: &mut jni::Env<'_>) {
    if CLASS.get().is_some() {
        return;
    }
    if let Ok(cls) = env.find_class(jni_str!("dev/mangareader/app/TrackerGate")) {
        if let Ok(global) = env.new_global_ref(&cls) {
            let _ = CLASS.set(global);
        }
    }
}

pub struct PhoneGate;

fn text(env: &mut jni::Env<'_>, v: jni::objects::JValueOwned<'_>) -> jni::errors::Result<Option<String>> {
    let obj: JObject = v.l()?;
    if obj.is_null() {
        return Ok(None);
    }
    let s: JString = env.cast_local::<JString>(obj)?;
    Ok(Some(s.try_to_string(env)?))
}

impl SourceGate for PhoneGate {
    fn send(&self, source: i64, r: &HttpRequest) -> Result<HttpReply, String> {
        let (Some(cls), Some(vm)) = (CLASS.get(), crate::JVM.get()) else { return Err(EXTENSION_MISSING.to_string()) };
        let headers: serde_json::Map<String, serde_json::Value> = r.headers.iter().map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone()))).collect();
        let headers = serde_json::Value::Object(headers).to_string();
        let answer = vm
            .attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
                let m = env.new_string(r.method)?;
                let u = env.new_string(&r.url)?;
                let h = env.new_string(&headers)?;
                let b = match &r.body {
                    Some(b) => JObject::from(env.new_string(b)?),
                    None => JObject::null(),
                };
                let v = env.call_static_method(
                    cls,
                    jni_str!("request"),
                    jni_sig!("(JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                    &[JValue::Long(source), JValue::Object(&m), JValue::Object(&u), JValue::Object(&h), JValue::Object(&b)],
                )?;
                text(env, v)
            })
            .map_err(|_| COULD_NOT_REACH.to_string())?;
        reply_from_gate(&answer.ok_or_else(|| COULD_NOT_REACH.to_string())?)
    }

    fn setting(&self, source: i64, key: &str) -> Option<Token> {
        let (cls, vm) = (CLASS.get()?, crate::JVM.get()?);
        let value = vm
            .attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
                let k = env.new_string(key)?;
                let v = env.call_static_method(cls, jni_str!("setting"), jni_sig!("(JLjava/lang/String;)Ljava/lang/String;"), &[JValue::Long(source), JValue::Object(&k)])?;
                text(env, v)
            })
            .ok()??;
        (!value.is_empty()).then(|| Token::new(value))
    }
}

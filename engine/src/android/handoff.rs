//! Lee lo que el launcher entrega en el Intent (contrato v1, ver docs/NOTAS_TECNICAS.md del launcher).

use crate::paths;
use jni::objects::{JObject, JString, JValue};
use jni::JavaVM;
use std::path::PathBuf;
use winit::platform::android::activity::AndroidApp;

pub const EXTRA_GAME_DIR: &str = "com.gtasapc.engine.extra.GAME_DIR";
pub const EXTRA_ROOT_SUBPATH: &str = "com.gtasapc.engine.extra.ROOT_SUBPATH";
pub const EXTRA_CONFIG_JSON: &str = "com.gtasapc.engine.extra.CONFIG_JSON";

/// Llama a `getIntent().<method>(arg?)` y devuelve un String si existe.
fn intent_string(app: &AndroidApp, method: &str, key: Option<&str>) -> Option<String> {
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut _) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr() as *mut _) };
    let intent = env.call_method(&activity, "getIntent", "()Landroid/content/Intent;", &[]).ok()?.l().ok()?;
    if intent.is_null() {
        return None;
    }
    let result = match key {
        Some(k) => {
            let jk = env.new_string(k).ok()?;
            env.call_method(&intent, method, "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&jk)])
        }
        None => env.call_method(&intent, method, "()Ljava/lang/String;", &[]),
    };
    let obj = match result.and_then(|v| v.l()) {
        Ok(o) => o,
        Err(_) => {
            let _ = env.exception_clear();
            return None;
        }
    };
    if obj.is_null() {
        return None;
    }
    let js = JString::from(obj);
    let s: String = env.get_string(&js).ok()?.into();
    Some(s)
}

pub fn config_json(app: &AndroidApp) -> Option<String> {
    intent_string(app, "getStringExtra", Some(EXTRA_CONFIG_JSON))
}

/// Ruta de la carpeta del juego: primero el extra GAME_DIR; si no, deduce la ruta del URI del árbol.
pub fn game_dir(app: &AndroidApp) -> Option<PathBuf> {
    if let Some(dir) = intent_string(app, "getStringExtra", Some(EXTRA_GAME_DIR)).filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let uri = intent_string(app, "getDataString", None)?;
    let base = paths::tree_uri_to_path(&uri)?;
    let sub = intent_string(app, "getStringExtra", Some(EXTRA_ROOT_SUBPATH)).unwrap_or_default();
    Some(if sub.is_empty() { PathBuf::from(base) } else { PathBuf::from(base).join(sub) })
}

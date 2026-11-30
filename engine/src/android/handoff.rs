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

/// ¿Tiene esta app el permiso "acceso a todos los archivos"? (Environment.isExternalStorageManager)
pub fn has_all_files_access(app: &AndroidApp) -> Option<bool> {
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut _) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let cls = env.find_class("android/os/Environment").ok()?;
    let granted = match env.call_static_method(cls, "isExternalStorageManager", "()Z", &[]) {
        Ok(v) => v.z().ok()?,
        Err(_) => {
            let _ = env.exception_clear();
            return None;
        }
    };
    Some(granted)
}

/// Abre la pantalla de Ajustes donde se concede "acceso a todos los archivos" a esta app.
pub fn open_all_files_settings(app: &AndroidApp) -> bool {
    fn go(app: &AndroidApp) -> Option<()> {
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr() as *mut _) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        let activity = unsafe { JObject::from_raw(app.activity_as_ptr() as *mut _) };

        let pkg = env.new_string("package:com.gtasapc.engine").ok()?;
        let uri_cls = env.find_class("android/net/Uri").ok()?;
        let uri = env
            .call_static_method(uri_cls, "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&pkg)])
            .ok()?
            .l()
            .ok()?;

        let action = env.new_string("android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION").ok()?;
        let intent_cls = env.find_class("android/content/Intent").ok()?;
        let intent = env
            .new_object(intent_cls, "(Ljava/lang/String;Landroid/net/Uri;)V", &[JValue::Object(&action), JValue::Object(&uri)])
            .ok()?;

        match env.call_method(&activity, "startActivity", "(Landroid/content/Intent;)V", &[JValue::Object(&intent)]) {
            Ok(_) => Some(()),
            Err(_) => {
                let _ = env.exception_clear();
                None
            }
        }
    }
    go(app).is_some()
}

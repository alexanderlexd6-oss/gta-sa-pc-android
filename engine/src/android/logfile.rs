//! Registro doble: Logcat + archivo legible desde el gestor de archivos del móvil.

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

const LOG_DIR: &str = "/storage/emulated/0/GTASA-engine-logs";

pub fn line(msg: &str) {
    log::info!("{msg}");
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let _ = std::fs::create_dir_all(LOG_DIR);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(format!("{LOG_DIR}/engine.log")) {
        let _ = writeln!(f, "[{secs}] {msg}");
    }
}

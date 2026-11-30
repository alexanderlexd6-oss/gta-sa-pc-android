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

const LAST_DIR_FILE: &str = "/storage/emulated/0/GTASA-engine-logs/last_game_dir.txt";

/// Recuerda la última carpeta de juego que se leyó bien (para abrir el motor desde su icono).
pub fn remember_dir(dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(LOG_DIR);
    let _ = std::fs::write(LAST_DIR_FILE, dir.to_string_lossy().as_bytes());
}

pub fn remembered_dir() -> Option<std::path::PathBuf> {
    let text = std::fs::read_to_string(LAST_DIR_FILE).ok()?;
    let p = std::path::PathBuf::from(text.trim());
    p.is_dir().then_some(p)
}

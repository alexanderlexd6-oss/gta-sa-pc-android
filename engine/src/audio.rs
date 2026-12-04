//! Audio del juego: por ahora solo una sonda que lista los archivos de `audio/` y muestra sus primeros bytes,
//! para descubrir el formato de los bancos de sonido (SFX) a partir de los datos reales.

use std::fs;
use std::io::Read;
use std::path::Path;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
}

/// Texto con el contenido de una carpeta de audio: nombre, tamaño y primeros 48 bytes de cada archivo.
pub fn probe_dir(dir: &Path, label: &str) -> String {
    let mut out = format!("AUDIO {label}:");
    let Ok(rd) = fs::read_dir(dir) else {
        out.push_str(" no existe\n");
        return out;
    };
    out.push('\n');
    let mut files: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    files.sort_by_key(|e| e.file_name());
    for e in files.iter().take(80) {
        let Ok(meta) = e.metadata() else { continue };
        if !meta.is_file() {
            out.push_str(&format!("  {}/ (carpeta)\n", e.file_name().to_string_lossy()));
            continue;
        }
        let mut head = [0u8; 48];
        let n = fs::File::open(e.path()).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
        out.push_str(&format!("  {} {} bytes: {}\n", e.file_name().to_string_lossy(), meta.len(), hex(&head[..n])));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_dir_is_reported_not_fatal() {
        assert!(probe_dir(Path::new("/no/existe/seguro"), "x").contains("no existe"));
    }

    #[test]
    fn lists_files_with_size_and_head() {
        let d = std::env::temp_dir().join(format!("gtasa_audio_probe_{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("PAIN_A"), [1u8, 2, 3]).unwrap();
        let s = probe_dir(&d, "t");
        assert!(s.contains("PAIN_A 3 bytes: 01 02 03"), "{s}");
        let _ = fs::remove_dir_all(&d);
    }
}

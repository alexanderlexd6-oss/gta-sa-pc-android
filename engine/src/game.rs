//! Análisis de una carpeta de GTA San Andreas (PC): ¿se puede leer?, ¿están los archivos base?,
//! ¿el directorio de los .img se interpreta bien? No carga recursos todavía.

use crate::img::{self, ImgEntry};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

/// Busca `rel` (con '/') bajo `root` sin distinguir mayúsculas/minúsculas.
pub fn find_ci(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut cur = root.to_path_buf();
    for part in rel.split(['/', '\\']).filter(|p| !p.is_empty()) {
        let exact = cur.join(part);
        if exact.exists() {
            cur = exact;
            continue;
        }
        let found = fs::read_dir(&cur)
            .ok()?
            .filter_map(Result::ok)
            .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(part))?;
        cur = found.path();
    }
    Some(cur)
}

#[derive(Debug, Clone)]
pub struct ImgSummary {
    pub path: PathBuf,
    pub file_len: u64,
    pub entries: usize,
    /// Conteo por extensión en minúsculas (dff, txd, col, ifp, ...).
    pub by_extension: BTreeMap<String, usize>,
    /// Entradas cuyo rango cae fuera del archivo (señal de copia truncada).
    pub out_of_range: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// La carpeta no se pudo leer por permisos.
    PermissionDenied,
    /// Faltan archivos o están dañados.
    Incomplete,
    /// Archivos base presentes y directorios .img legibles.
    DataReadable,
}

#[derive(Debug, Clone)]
pub struct GameReport {
    pub dir: PathBuf,
    pub status: Status,
    pub exe_size: Option<u64>,
    pub images: Vec<ImgSummary>,
    pub problems: Vec<String>,
}

impl GameReport {
    pub fn describe(&self) -> String {
        let mut s = format!("Carpeta: {}\nEstado: {:?}\n", self.dir.display(), self.status);
        s += &match self.exe_size {
            Some(n) => format!("gta_sa.exe: {n} bytes\n"),
            None => "gta_sa.exe: no encontrado\n".to_string(),
        };
        for i in &self.images {
            s += &format!(
                "{}: {} entradas, {} bytes, fuera de rango: {}, por tipo: {:?}\n",
                i.path.display(), i.entries, i.file_len, i.out_of_range, i.by_extension
            );
        }
        for p in &self.problems {
            s += &format!("PROBLEMA: {p}\n");
        }
        s
    }
}

/// Busca una carpeta que contenga `gta_sa.exe` bajo `root`, hasta `max_depth` niveles y `max_listings`
/// directorios listados (para no tardar). Ignora carpetas ocultas y `Android`.
pub fn find_game_dir(root: &Path, max_depth: usize, max_listings: usize) -> Option<PathBuf> {
    let mut queue = std::collections::VecDeque::new();
    queue.push_back((root.to_path_buf(), 0usize));
    let mut listings = 0;
    while let Some((dir, depth)) = queue.pop_front() {
        if find_ci(&dir, "gta_sa.exe").map(|p| p.is_file()).unwrap_or(false) {
            return Some(dir);
        }
        if depth >= max_depth || listings >= max_listings {
            continue;
        }
        listings += 1;
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        let mut subdirs: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .filter(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                !n.starts_with('.') && !n.eq_ignore_ascii_case("android")
            })
            .map(|e| e.path())
            .collect();
        subdirs.sort();
        for d in subdirs {
            queue.push_back((d, depth + 1));
        }
    }
    None
}

/// Archivos .img que el motor necesitará leer; el primero es el imprescindible.
pub const IMAGES: [&str; 4] = ["models/gta3.img", "models/gta_int.img", "models/player.img", "anim/anim.img"];

pub fn summarize_img(path: &Path) -> Result<ImgSummary, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let file_len = file.metadata().map_err(|e| e.to_string())?.len();
    let entries: Vec<ImgEntry> =
        img::read_directory(&mut BufReader::new(file)).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut by_extension = BTreeMap::new();
    let mut out_of_range = 0;
    for e in &entries {
        *by_extension.entry(e.extension().unwrap_or_default()).or_insert(0) += 1;
        if e.end() > file_len {
            out_of_range += 1;
        }
    }
    Ok(ImgSummary { path: path.to_path_buf(), file_len, entries: entries.len(), by_extension, out_of_range })
}

pub fn analyze(dir: &Path) -> GameReport {
    let mut report = GameReport {
        dir: dir.to_path_buf(),
        status: Status::DataReadable,
        exe_size: None,
        images: Vec::new(),
        problems: Vec::new(),
    };

    match fs::read_dir(dir) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            report.status = Status::PermissionDenied;
            report.problems.push(
                "Android no deja leer la carpeta: concede 'Acceso a todos los archivos' a esta app".into(),
            );
            return report;
        }
        Err(e) => {
            report.status = Status::Incomplete;
            report.problems.push(format!("No se puede leer la carpeta: {e}"));
            return report;
        }
    }

    report.exe_size = find_ci(dir, "gta_sa.exe").and_then(|p| fs::metadata(p).ok()).map(|m| m.len());
    if report.exe_size.is_none() {
        report.problems.push("Falta gta_sa.exe".into());
    }

    for rel in IMAGES.iter() {
        match find_ci(dir, rel) {
            None => report.problems.push(format!("Falta {rel}")),
            Some(p) => match summarize_img(&p) {
                Ok(s) => {
                    if s.out_of_range > 0 {
                        report.problems.push(format!("{rel}: {} entradas fuera del archivo (¿truncado?)", s.out_of_range));
                    }
                    report.images.push(s);
                }
                Err(e) => report.problems.push(e),
            },
        }
    }

    if !report.problems.is_empty() {
        report.status = Status::Incomplete;
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::img::test_util::synthetic_img;
    use std::sync::atomic::{AtomicU32, Ordering};

    static N: AtomicU32 = AtomicU32::new(0);

    fn temp_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("gtasa-engine-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        // Carpeta siempre vacía: un proceso anterior con el mismo número pudo dejar archivos.
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(root: &Path, rel: &str, data: &[u8]) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }

    /// Instalación sintética: IMG con 2 entradas cuyo contenido cabe en el archivo.
    fn fake_install(root: &Path, upper: bool) {
        let name = |s: &str| if upper { s.to_uppercase() } else { s.to_string() };
        let mut img = synthetic_img(&[("a.dff", 1, 1), ("b.txd", 2, 1)]);
        img.resize(3 * 2048, 0); // las entradas terminan en el sector 3
        write(root, &name("gta_sa.exe"), &[0u8; 100]);
        for rel in IMAGES {
            write(root, &name(rel), &img);
        }
    }

    #[test]
    fn complete_install_is_readable() {
        let d = temp_dir();
        fake_install(&d, false);
        let r = analyze(&d);
        assert_eq!(r.status, Status::DataReadable, "{}", r.describe());
        assert_eq!(r.images.len(), 4);
        assert_eq!(r.images[0].by_extension.get("dff"), Some(&1));
        assert_eq!(r.images[0].by_extension.get("txd"), Some(&1));
        assert_eq!(r.exe_size, Some(100));
    }

    #[test]
    fn lookup_ignores_case() {
        let d = temp_dir();
        fake_install(&d, true);
        assert_eq!(analyze(&d).status, Status::DataReadable);
    }

    #[test]
    fn missing_image_and_exe_are_reported() {
        let d = temp_dir();
        fake_install(&d, false);
        fs::remove_file(d.join("models/gta3.img")).unwrap();
        fs::remove_file(d.join("gta_sa.exe")).unwrap();
        let r = analyze(&d);
        assert_eq!(r.status, Status::Incomplete);
        assert!(r.problems.iter().any(|p| p.contains("gta3.img")));
        assert!(r.problems.iter().any(|p| p.contains("gta_sa.exe")));
    }

    #[test]
    fn truncated_archive_is_flagged() {
        let d = temp_dir();
        fake_install(&d, false);
        // Directorio dice que hay datos hasta el sector 3 pero el archivo solo tiene el directorio.
        write(&d, "models/gta3.img", &synthetic_img(&[("a.dff", 1, 1), ("b.txd", 2, 1)]));
        let r = analyze(&d);
        assert_eq!(r.status, Status::Incomplete);
        assert!(r.problems.iter().any(|p| p.contains("fuera del archivo")));
    }

    #[test]
    fn corrupt_header_is_reported() {
        let d = temp_dir();
        fake_install(&d, false);
        write(&d, "anim/anim.img", b"NOPE0000");
        let r = analyze(&d);
        assert_eq!(r.status, Status::Incomplete);
        assert!(r.problems.iter().any(|p| p.contains("VER2")));
    }

    #[test]
    fn find_game_dir_locates_nested_install_and_skips_android_dir() {
        let root = temp_dir();
        write(&root, "Android/data/otra/gta_sa.exe", &[1]);
        assert_eq!(find_game_dir(&root, 2, 100), None);
        write(&root, "Download/Mi Juego/GTA_SA.EXE", &[1]);
        assert_eq!(find_game_dir(&root, 2, 100), Some(root.join("Download/Mi Juego")));
        assert_eq!(find_game_dir(&root, 1, 100), None, "fuera de la profundidad");
    }

    #[test]
    fn nonexistent_dir_is_incomplete() {
        let r = analyze(Path::new("/no/existe/seguro"));
        assert_eq!(r.status, Status::Incomplete);
    }
}

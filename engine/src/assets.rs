//! Informes sobre los recursos del juego (por ahora: muestra de texturas de gta3.img).

use crate::dff;
use crate::game::find_ci;
use crate::img;
use crate::txd::{self, TexInfo};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Instant;

const MAX_TXD_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct TxdStats {
    pub txds_total: usize,
    pub txds_read: usize,
    pub txds_failed: usize,
    pub first_error: Option<String>,
    pub textures: usize,
    pub formats: BTreeMap<String, usize>,
    pub max_w: u16,
    pub max_h: u16,
    pub mip_sum: u64,
    pub data_bytes: u64,
    pub inconsistent: usize,
    pub example_txd: Option<String>,
    pub example: Vec<TexInfo>,
}

pub fn add_texture(s: &mut TxdStats, t: &TexInfo) {
    s.textures += 1;
    *s.formats.entry(t.format_name()).or_insert(0) += 1;
    if (t.width as u32) * (t.height as u32) > (s.max_w as u32) * (s.max_h as u32) {
        s.max_w = t.width;
        s.max_h = t.height;
    }
    s.mip_sum += t.mip_levels as u64;
    s.data_bytes += t.data_bytes;
    if !t.data_consistent {
        s.inconsistent += 1;
    }
}

/// Lee hasta `sample` TXD repartidos uniformemente por el IMG `img_path`.
pub fn sample_txds(img_path: &Path, sample: usize) -> Result<TxdStats, String> {
    let file = File::open(img_path).map_err(|e| format!("{}: {e}", img_path.display()))?;
    let mut r = BufReader::new(file);
    let entries = img::read_directory(&mut r).map_err(|e| e.to_string())?;
    let txds: Vec<_> = entries.iter().filter(|e| e.extension().as_deref() == Some("txd")).collect();

    let mut st = TxdStats { txds_total: txds.len(), ..Default::default() };
    if txds.is_empty() || sample == 0 {
        return Ok(st);
    }
    let stride = (txds.len() / sample).max(1);
    for e in txds.iter().step_by(stride).take(sample) {
        if e.size > MAX_TXD_BYTES {
            st.txds_failed += 1;
            st.first_error.get_or_insert_with(|| format!("{}: tamaño absurdo", e.name));
            continue;
        }
        let parsed = img::read_entry(&mut r, e).map_err(|x| x.to_string()).and_then(|b| txd::parse_txd(&b).map_err(|x| x.to_string()));
        match parsed {
            Ok(texs) => {
                st.txds_read += 1;
                for t in &texs {
                    add_texture(&mut st, t);
                }
                if st.example_txd.is_none() && !texs.is_empty() {
                    st.example_txd = Some(e.name.clone());
                    st.example = texs.into_iter().take(5).collect();
                }
            }
            Err(msg) => {
                st.txds_failed += 1;
                st.first_error.get_or_insert_with(|| format!("{}: {msg}", e.name));
            }
        }
    }
    Ok(st)
}

pub fn report_lines(st: &TxdStats, seconds: f32) -> Vec<String> {
    let mut l = vec![format!(
        "TEXTURAS (MUESTRA {} DE {} TXD, {:.1} S): LEIDOS {} FALLOS {}",
        st.txds_read + st.txds_failed, st.txds_total, seconds, st.txds_read, st.txds_failed
    )];
    if let Some(e) = &st.first_error {
        l.push(format!("PRIMER ERROR: {e}"));
    }
    if st.textures == 0 {
        return l;
    }
    let mut fm: Vec<(&String, &usize)> = st.formats.iter().collect();
    fm.sort_by(|a, b| b.1.cmp(a.1));
    let fm: Vec<String> = fm.iter().take(6).map(|(k, v)| format!("{k} {v}")).collect();
    l.push(format!("{} TEXTURAS. FORMATOS: {}", st.textures, fm.join(", ")));
    l.push(format!(
        "MAYOR: {}X{}  MIPS MEDIOS: {:.1}  DATOS DE LA MUESTRA: {:.1} MB{}",
        st.max_w,
        st.max_h,
        st.mip_sum as f32 / st.textures as f32,
        st.data_bytes as f32 / 1_048_576.0,
        if st.inconsistent > 0 { format!("  (DUDOSAS: {})", st.inconsistent) } else { String::new() }
    ));
    let read = st.txds_read.max(1) as f32;
    l.push(format!(
        "ESTIMACION TODOS LOS TXD DE GTA3.IMG: {:.0} MB (SOLO ARCHIVO, SIN CONTAR RELLENO)",
        st.data_bytes as f32 / 1_048_576.0 * st.txds_total as f32 / read
    ));
    if let Some(name) = &st.example_txd {
        l.push(format!("EJEMPLO {name}:"));
        for t in &st.example {
            l.push(format!("  {} {}X{} {} MIPS {}", t.name, t.width, t.height, t.format_name(), t.mip_levels));
        }
    }
    l
}

/// Informe completo sobre la carpeta del juego; pensado para ejecutarse en un hilo de fondo.
pub fn txd_report(game_dir: &Path, sample: usize) -> Vec<String> {
    let Some(path) = find_ci(game_dir, "models/gta3.img") else {
        return vec!["TEXTURAS: NO SE ENCONTRO MODELS/GTA3.IMG".into()];
    };
    let t0 = Instant::now();
    match sample_txds(&path, sample) {
        Ok(st) => report_lines(&st, t0.elapsed().as_secs_f32()),
        Err(e) => vec![format!("TEXTURAS: ERROR {e}")],
    }
}

const MAX_DFF_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct DffStats {
    pub total: usize,
    pub read: usize,
    pub failed: usize,
    pub first_error: Option<String>,
    pub geometries: usize,
    pub vertices: u64,
    pub triangles: u64,
    pub max_vertices: usize,
    pub max_triangles: usize,
    pub materials: u64,
    pub textured_materials: u64,
    pub with_normals: usize,
    pub with_prelit: usize,
    pub with_uv: usize,
    pub bad_geometries: usize,
    pub example_name: Option<String>,
    pub example: Option<dff::Dff>,
}

/// Bytes por vertice / triangulo que usaria el motor en memoria (pos 12 + normal 12 + UV 8 + color 4; 3 x u16).
const BYTES_PER_VERTEX: f64 = 36.0;
const BYTES_PER_TRIANGLE: f64 = 6.0;

pub fn add_dff(s: &mut DffStats, name: &str, d: dff::Dff) {
    for g in &d.geometries {
        s.geometries += 1;
        s.vertices += g.positions.len() as u64;
        s.triangles += g.triangles.len() as u64;
        s.max_vertices = s.max_vertices.max(g.positions.len());
        s.max_triangles = s.max_triangles.max(g.triangles.len());
        s.materials += g.materials.len() as u64;
        s.textured_materials += g.materials.iter().filter(|m| m.texture.is_some()).count() as u64;
        if !g.normals.is_empty() {
            s.with_normals += 1;
        }
        if !g.colors.is_empty() {
            s.with_prelit += 1;
        }
        if !g.uvs.is_empty() {
            s.with_uv += 1;
        }
        if g.bad_triangles() > 0 || g.bad_material_ids() > 0 {
            s.bad_geometries += 1;
        }
    }
    if s.example.is_none() && d.geometries.iter().any(|g| !g.materials.is_empty() && g.positions.len() > 3) {
        s.example_name = Some(name.to_string());
        s.example = Some(d);
    }
}

/// Lee hasta `sample` DFF repartidos uniformemente por el IMG `img_path`.
pub fn sample_dffs(img_path: &Path, sample: usize) -> Result<DffStats, String> {
    let file = File::open(img_path).map_err(|e| format!("{}: {e}", img_path.display()))?;
    let mut r = BufReader::new(file);
    let entries = img::read_directory(&mut r).map_err(|e| e.to_string())?;
    let dffs: Vec<_> = entries.iter().filter(|e| e.extension().as_deref() == Some("dff")).collect();
    let mut st = DffStats { total: dffs.len(), ..Default::default() };
    if dffs.is_empty() || sample == 0 {
        return Ok(st);
    }
    let stride = (dffs.len() / sample).max(1);
    for e in dffs.iter().step_by(stride).take(sample) {
        if e.size > MAX_DFF_BYTES {
            st.failed += 1;
            st.first_error.get_or_insert_with(|| format!("{}: tamano absurdo", e.name));
            continue;
        }
        let parsed = img::read_entry(&mut r, e).map_err(|x| x.to_string()).and_then(|b| dff::parse_dff(&b).map_err(|x| x.to_string()));
        match parsed {
            Ok(d) => {
                st.read += 1;
                add_dff(&mut st, &e.name, d);
            }
            Err(msg) => {
                st.failed += 1;
                st.first_error.get_or_insert_with(|| format!("{}: {msg}", e.name));
            }
        }
    }
    Ok(st)
}

pub fn dff_report_lines(st: &DffStats, seconds: f32) -> Vec<String> {
    let mut l = vec![format!(
        "MODELOS (MUESTRA {} DE {} DFF, {:.1} S): LEIDOS {} FALLOS {}",
        st.read + st.failed, st.total, seconds, st.read, st.failed
    )];
    if let Some(e) = &st.first_error {
        l.push(format!("PRIMER ERROR: {e}"));
    }
    if st.geometries == 0 {
        return l;
    }
    let n = st.geometries as f64;
    l.push(format!(
        "{} GEOMETRIAS. VERTICES MEDIOS {:.0} (MAX {}), TRIANGULOS MEDIOS {:.0} (MAX {})",
        st.geometries,
        st.vertices as f64 / n,
        st.max_vertices,
        st.triangles as f64 / n,
        st.max_triangles
    ));
    l.push(format!(
        "MATERIALES {} ({} CON TEXTURA). CON UV {}, NORMALES {}, COLOR PRECALC. {}{}",
        st.materials,
        st.textured_materials,
        st.with_uv,
        st.with_normals,
        st.with_prelit,
        if st.bad_geometries > 0 { format!("  (INDICES MALOS: {})", st.bad_geometries) } else { String::new() }
    ));
    let read = st.read.max(1) as f64;
    let bytes = (st.vertices as f64 * BYTES_PER_VERTEX + st.triangles as f64 * BYTES_PER_TRIANGLE) * st.total as f64 / read;
    l.push(format!("ESTIMACION GEOMETRIA DE TODOS LOS DFF DE GTA3.IMG: {:.0} MB", bytes / 1_048_576.0));
    if let (Some(name), Some(d)) = (&st.example_name, &st.example) {
        if let Some(g) = d.geometries.iter().find(|g| !g.materials.is_empty()) {
            let tex: Vec<String> = g.materials.iter().take(3).map(|m| m.texture.clone().unwrap_or_else(|| "-".into())).collect();
            l.push(format!(
                "EJEMPLO {name}: {} VERT, {} TRI, TEXTURAS {}",
                g.positions.len(),
                g.triangles.len(),
                tex.join(" ")
            ));
        }
    }
    l
}

/// Informe completo (texturas + modelos) sobre la carpeta del juego; pensado para un hilo de fondo.
pub fn full_report(game_dir: &Path, sample: usize) -> Vec<String> {
    let mut lines = txd_report(game_dir, sample);
    lines.push(String::new());
    lines.extend(dff_report(game_dir, sample));
    lines.push(String::new());
    lines.extend(col_report(game_dir));
    lines.push(String::new());
    lines.extend(plants_report(game_dir));
    lines.push(String::new());
    lines.extend(crate::world::world_report(game_dir));
    lines
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct ColStats {
    pub files: usize,
    pub indexed: usize,
    pub parsed: usize,
    pub failed: usize,
    pub by_version: [usize; 4],
    pub triangles: usize,
    pub boxes: usize,
    pub spheres: usize,
    pub empty: usize,
    pub first_error: Option<String>,
}

/// Cuenta e intenta leer todos los modelos de colision de los .col dados (bytes de cada archivo).
pub fn col_stats(files: &[Vec<u8>]) -> ColStats {
    let mut st = ColStats { files: files.len(), ..Default::default() };
    for f in files {
        for e in crate::col::index_col_file(f) {
            st.indexed += 1;
            match crate::col::parse_col_entry(&f[e.start..e.start + e.len]) {
                Ok(m) => {
                    st.parsed += 1;
                    st.by_version[(m.version as usize).min(3)] += 1;
                    st.triangles += m.triangles.len();
                    st.boxes += m.boxes.len();
                    st.spheres += m.spheres.len();
                    if m.triangles.is_empty() && m.boxes.is_empty() {
                        st.empty += 1;
                    }
                }
                Err(err) => {
                    st.failed += 1;
                    st.first_error.get_or_insert_with(|| format!("{}: {err:?}", e.name));
                }
            }
        }
    }
    st
}

pub fn col_report_lines(st: &ColStats, seconds: f32) -> Vec<String> {
    let mut l = vec![format!(
        "COLISIONES ({} ARCHIVOS COL, {:.1} S): {} MODELOS, LEIDOS {} FALLOS {}",
        st.files, seconds, st.indexed, st.parsed, st.failed
    )];
    if let Some(e) = &st.first_error {
        l.push(format!("PRIMER ERROR: {e}"));
    }
    l.push(format!(
        "VERSIONES COL1 {} COL2 {} COL3 {}. TRIANGULOS {}, CAJAS {}, ESFERAS {}, SIN SUELO {}",
        st.by_version[1], st.by_version[2], st.by_version[3], st.triangles, st.boxes, st.spheres, st.empty
    ));
    l
}

/// Césped y plantas: `data/plants.dat` y los modelos de `models/grass/`. Solo lee y cuenta (la colocación va aparte).
pub fn plants_report(game_dir: &Path) -> Vec<String> {
    let mut l = Vec::new();
    match find_ci(game_dir, "data/plants.dat").and_then(|p| std::fs::read_to_string(p).ok()) {
        None => l.push("PLANTAS: NO SE ENCONTRO DATA/PLANTS.DAT".to_string()),
        Some(text) => {
            let data: Vec<&str> = text.lines().map(str::trim).filter(|x| !x.is_empty() && !x.starts_with('#') && !x.starts_with(';')).collect();
            l.push(format!("PLANTAS: PLANTS.DAT TIENE {} LINEAS DE DATOS", data.len()));
            for row in data.iter().take(3) {
                l.push(format!("  {}", row.chars().take(110).collect::<String>().to_ascii_uppercase()));
            }
        }
    }
    let Some(dir) = find_ci(game_dir, "models/grass") else {
        l.push("MODELS/GRASS: NO EXISTE".to_string());
        return l;
    };
    let (mut ok, mut failed, mut txds, mut verts) = (0usize, 0usize, 0usize, 0usize);
    let mut names = Vec::new();
    let mut first_err: Option<String> = None;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut files: Vec<_> = rd.filter_map(Result::ok).collect();
        files.sort_by_key(|e| e.file_name());
        for e in files {
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            if name.ends_with(".txd") {
                txds += 1;
            } else if name.ends_with(".dff") {
                match std::fs::read(e.path()).map_err(|x| x.to_string()).and_then(|b| dff::parse_dff(&b).map_err(|x| x.to_string())) {
                    Ok(d) => {
                        ok += 1;
                        verts += d.geometries.iter().map(|g| g.positions.len()).sum::<usize>();
                        names.push(name.trim_end_matches(".dff").to_string());
                    }
                    Err(x) => {
                        failed += 1;
                        first_err.get_or_insert(format!("{name}: {x}"));
                    }
                }
            }
        }
    }
    l.push(format!("MODELS/GRASS: {ok} DFF LEIDOS, {failed} FALLOS, {txds} TXD, {verts} VERTICES EN TOTAL"));
    if !names.is_empty() {
        l.push(format!("  {}", names.iter().take(16).cloned().collect::<Vec<_>>().join(" ").to_ascii_uppercase()));
    }
    if let Some(e) = first_err {
        l.push(format!("  PRIMER ERROR: {}", e.to_ascii_uppercase()));
    }
    l
}

pub fn col_report(game_dir: &Path) -> Vec<String> {
    let Some(path) = find_ci(game_dir, "models/gta3.img") else {
        return vec!["COLISIONES: NO SE ENCONTRO MODELS/GTA3.IMG".into()];
    };
    let t0 = Instant::now();
    let run = || -> Result<ColStats, String> {
        let mut r = BufReader::new(File::open(&path).map_err(|e| e.to_string())?);
        let entries = img::read_directory(&mut r).map_err(|e| e.to_string())?;
        let mut files = Vec::new();
        for e in entries.iter().filter(|e| e.extension().as_deref() == Some("col") && e.size < 8 * 1024 * 1024) {
            if let Ok(b) = img::read_entry(&mut r, e) {
                files.push(b);
            }
        }
        Ok(col_stats(&files))
    };
    match run() {
        Ok(st) => col_report_lines(&st, t0.elapsed().as_secs_f32()),
        Err(e) => vec![format!("COLISIONES: ERROR {e}")],
    }
}

pub fn dff_report(game_dir: &Path, sample: usize) -> Vec<String> {
    let Some(path) = find_ci(game_dir, "models/gta3.img") else {
        return vec!["MODELOS: NO SE ENCONTRO MODELS/GTA3.IMG".into()];
    };
    let t0 = Instant::now();
    match sample_dffs(&path, sample) {
        Ok(st) => dff_report_lines(&st, t0.elapsed().as_secs_f32()),
        Err(e) => vec![format!("MODELOS: ERROR {e}")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::txd::test_util::{dxt1, txd};
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    static N: AtomicU32 = AtomicU32::new(0);

    /// IMG sintético con TXD sintéticos (no son datos del juego).
    fn fake_img(txds: &[Vec<u8>], extra_non_txd: usize) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("gtasa-assets-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(dir.join("models")).unwrap();
        let count = txds.len() + extra_non_txd;
        let dir_sectors = (8 + 32 * count as u64).div_ceil(2048);
        let mut payload = Vec::new();
        let mut entries: Vec<(String, u32, u16)> = Vec::new();
        let mut next = dir_sectors as u32;
        for (i, t) in txds.iter().enumerate() {
            let sectors = (t.len() as u32).div_ceil(2048).max(1);
            let mut padded = t.clone();
            padded.resize(sectors as usize * 2048, 0);
            payload.extend(padded);
            entries.push((format!("t{i}.txd"), next, sectors as u16));
            next += sectors;
        }
        for i in 0..extra_non_txd {
            payload.extend(vec![0u8; 2048]);
            entries.push((format!("m{i}.dff"), next, 1));
            next += 1;
        }
        let mut file = Vec::new();
        file.extend_from_slice(b"VER2");
        file.extend_from_slice(&(count as u32).to_le_bytes());
        for (name, off, size) in &entries {
            file.extend_from_slice(&off.to_le_bytes());
            file.extend_from_slice(&size.to_le_bytes());
            file.extend_from_slice(&0u16.to_le_bytes());
            let mut n = [0u8; 24];
            n[..name.len()].copy_from_slice(name.as_bytes());
            file.extend_from_slice(&n);
        }
        file.resize(dir_sectors as usize * 2048, 0);
        file.extend(payload);
        fs::write(dir.join("models/gta3.img"), file).unwrap();
        dir
    }

    #[test]
    fn samples_txds_from_img_and_counts_textures() {
        let a = txd(&[dxt1("a1", 64, 64, 3), dxt1("a2", 32, 32, 1)]);
        let b = txd(&[dxt1("b1", 128, 64, 2)]);
        let dir = fake_img(&[a, b], 3);
        let st = sample_txds(&dir.join("models/gta3.img"), 10).unwrap();
        assert_eq!((st.txds_total, st.txds_read, st.txds_failed), (2, 2, 0));
        assert_eq!(st.textures, 3);
        assert_eq!(st.formats.get("DXT1"), Some(&3));
        assert_eq!((st.max_w, st.max_h), (128, 64));
        assert_eq!(st.example_txd.as_deref(), Some("t0.txd"));
        let lines = report_lines(&st, 0.1).join("\n");
        assert!(lines.contains("3 TEXTURAS"), "{lines}");
        assert!(lines.contains("DXT1 3"));
    }

    #[test]
    fn corrupt_txd_counts_as_failure_with_message() {
        let good = txd(&[dxt1("a", 16, 16, 1)]);
        let dir = fake_img(&[good, vec![0xFFu8; 100]], 0);
        let st = sample_txds(&dir.join("models/gta3.img"), 10).unwrap();
        assert_eq!((st.txds_read, st.txds_failed), (1, 1));
        assert!(st.first_error.as_deref().unwrap().contains("t1.txd"));
    }

    #[test]
    fn sampling_respects_limit_and_missing_img_is_reported() {
        let txds: Vec<Vec<u8>> = (0..20).map(|i| txd(&[dxt1(&format!("x{i}"), 16, 16, 1)])).collect();
        let dir = fake_img(&txds, 0);
        let st = sample_txds(&dir.join("models/gta3.img"), 5).unwrap();
        assert_eq!(st.txds_total, 20);
        assert_eq!(st.txds_read, 5);
        let lines = txd_report(Path::new("/no/existe"), 5);
        assert!(lines[0].contains("NO SE ENCONTRO"));
    }

    #[test]
    fn col_stats_counts_models_versions_and_failures() {
        use crate::col::test_util::{col1, col23};
        let v = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let mut a = col1("one", &v, &[[0, 1, 2]], &[]);
        a.extend(col23(3, "three", &v, &[[0, 1, 2]], &[([0.0; 3], [1.0; 3])]));
        let st = col_stats(&[a, vec![1, 2, 3]]);
        assert_eq!((st.files, st.indexed, st.parsed, st.failed), (2, 2, 2, 0));
        assert_eq!((st.by_version[1], st.by_version[3]), (1, 1));
        assert_eq!((st.triangles, st.boxes), (2, 1));
        let text = col_report_lines(&st, 0.1).join("\n");
        assert!(text.contains("2 MODELOS"), "{text}");
        assert!(col_report(Path::new("/no/existe"))[0].contains("NO SE ENCONTRO"));
    }

    #[test]
    fn samples_dffs_and_reports() {
        use crate::dff::test_util::{clump, geometry};
        let ok = clump(&[geometry(&[[0.0; 3], [1.0; 3], [2.0; 3], [3.0; 3]], &[(0, 1, 2, 0), (1, 2, 3, 0)], &[Some("wall")])]);
        let dir = fake_img(&[], 0);
        // IMG propio con DFF: reutilizamos el constructor poniendo los DFF como "txd" y renombrando.
        let dir2 = fake_img(&[ok.clone(), vec![1u8; 50]], 0);
        let _ = dir;
        let img_path = dir2.join("models/gta3.img");
        let mut bytes = std::fs::read(&img_path).unwrap();
        // renombra t0.txd/t1.txd -> t0.dff/t1.dff en el directorio
        for i in 0..2 {
            let off = 8 + 32 * i + 8;
            bytes[off..off + 6].copy_from_slice(format!("t{i}.dff").as_bytes());
        }
        std::fs::write(&img_path, bytes).unwrap();
        let st = sample_dffs(&img_path, 10).unwrap();
        assert_eq!((st.total, st.read, st.failed), (2, 1, 1));
        assert_eq!((st.vertices, st.triangles), (4, 2));
        assert_eq!(st.textured_materials, 1);
        let text = dff_report_lines(&st, 0.1).join("\n");
        assert!(text.contains("LEIDOS 1 FALLOS 1"), "{text}");
        assert!(text.contains("TEXTURAS wall"), "{text}");
    }

    #[test]
    fn plants_report_handles_missing_files() {
        let t = plants_report(Path::new("/no/existe")).join("\n");
        assert!(t.contains("NO SE ENCONTRO DATA/PLANTS.DAT") && t.contains("MODELS/GRASS: NO EXISTE"), "{t}");
    }
}

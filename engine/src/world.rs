//! Definición y colocación de objetos del mapa: `data/gta.dat` (lista de IDE/IPL), IDE (qué modelo y
//! textura tiene cada id) e IPL (dónde está cada objeto), tanto en texto como en binario (streaming).
//!
//! Todo se lee de forma tolerante: una línea o archivo raro se descarta, nunca provoca pánico.

use crate::game::find_ci;
use crate::img;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GtaDat {
    pub ide: Vec<String>,
    pub ipl: Vec<String>,
}

/// Lee `gta.dat`: líneas `IDE ruta` e `IPL ruta` (rutas con `\`, relativas a la carpeta del juego).
pub fn parse_gta_dat(text: &str) -> GtaDat {
    let mut d = GtaDat::default();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        let Some((kind, rest)) = line.split_once(char::is_whitespace) else { continue };
        let path = rest.trim().replace('\\', "/");
        if path.is_empty() {
            continue;
        }
        match kind.to_ascii_uppercase().as_str() {
            "IDE" => d.ide.push(path),
            "IPL" => d.ipl.push(path),
            _ => {}
        }
    }
    d
}

#[derive(Debug, Clone, PartialEq)]
pub struct ObjDef {
    pub id: i32,
    pub model: String,
    pub txd: String,
    pub draw_dist: f32,
    pub flags: u32,
    pub timed: bool,
    /// Hora de inicio y fin (0-24) de los objetos con horario.
    pub hours: Option<(u8, u8)>,
}

/// ¿Se ve a esa hora un objeto con horario `(desde, hasta)`? Si desde > hasta cruza la medianoche.
pub fn hour_visible(hours: (u8, u8), hour: u8) -> bool {
    let (on, off) = hours;
    if on == off {
        true
    } else if on < off {
        hour >= on && hour < off
    } else {
        hour >= on || hour < off
    }
}

fn fields(line: &str) -> Vec<&str> {
    line.split(',').map(str::trim).collect()
}

fn parse_obj_line(line: &str, timed: bool) -> Option<ObjDef> {
    let mut f = fields(line);
    let mut hours = None;
    if timed {
        // Los objetos con horario terminan con hora de inicio y de fin.
        if f.len() < 7 {
            return None;
        }
        hours = f[f.len() - 2].parse::<u8>().ok().zip(f[f.len() - 1].parse::<u8>().ok());
        f.truncate(f.len() - 2);
    }
    if f.len() < 5 {
        return None;
    }
    let id: i32 = f[0].parse().ok()?;
    let (dist, flags) = match f[3].parse::<u32>() {
        // Forma con nº de mallas: id, modelo, txd, n, dist1..distn, flags.
        Ok(n) if (1..=3).contains(&n) && f.len() >= 5 + n as usize => (f[4].parse::<f32>().ok()?, f[f.len() - 1].parse::<u32>().ok()?),
        _ => (f[3].parse::<f32>().ok()?, f[f.len() - 1].parse::<u32>().ok()?),
    };
    Some(ObjDef { id, model: f[1].to_string(), txd: f[2].to_string(), draw_dist: dist, flags, timed, hours })
}

/// Línea de la sección `anim` (objetos animados): id, modelo, txd, animación, distancia, flags.
fn parse_anim_line(line: &str) -> Option<ObjDef> {
    let f = fields(line);
    if f.len() < 6 {
        return None;
    }
    let id: i32 = f[0].parse().ok()?;
    Some(ObjDef { id, model: f[1].to_string(), txd: f[2].to_string(), draw_dist: f[4].parse::<f32>().ok()?, flags: f[f.len() - 1].parse::<u32>().ok()?, timed: false, hours: None })
}

/// Lee las secciones `objs`, `tobj` y `anim` de un IDE.
pub fn parse_ide(text: &str) -> Vec<ObjDef> {
    let mut out = Vec::new();
    let mut section: Option<String> = None;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        match section.as_deref() {
            None => section = Some(line.to_ascii_lowercase()),
            Some(s) => {
                if line.eq_ignore_ascii_case("end") {
                    section = None;
                } else if s == "objs" || s == "tobj" {
                    if let Some(d) = parse_obj_line(line, s == "tobj") {
                        out.push(d);
                    }
                } else if s == "anim" {
                    if let Some(d) = parse_anim_line(line) {
                        out.push(d);
                    }
                }
            }
        }
    }
    out
}

/// Lee la sección `txdp` de un IDE: pares (hijo, padre). Un TXD hijo usa también las texturas de su padre.
pub fn parse_txd_parents(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut in_txdp = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if !in_txdp {
            in_txdp = line.eq_ignore_ascii_case("txdp");
            continue;
        }
        if line.eq_ignore_ascii_case("end") {
            in_txdp = false;
            continue;
        }
        let f: Vec<&str> = line.split(',').map(str::trim).collect();
        if f.len() >= 2 && !f[0].is_empty() && !f[1].is_empty() {
            out.push((f[0].to_ascii_lowercase(), f[1].to_ascii_lowercase()));
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Inst {
    pub id: i32,
    /// Solo en IPL de texto (el binario no guarda el nombre).
    pub model: Option<String>,
    pub interior: i32,
    pub pos: [f32; 3],
    /// Cuaternión x, y, z, w.
    pub rot: [f32; 4],
    pub lod: i32,
}

/// Instancia del mundo exterior. En el IPL de texto el campo "interior" lleva banderas en los bits altos (256, 1024, 4096...)
/// y el numero de interior en el byte bajo; solo un byte bajo distinto de 0 es un interior de verdad (18 = hotel, etc.).
/// El 13 aparece en calles y LOD del exterior (Roads05_LAn, LODRoads15_LAn...), asi que tampoco cuenta.
/// En los IPL binarios de gta3.img ese campo no marca interiores.
pub fn is_exterior(i: &Inst) -> bool {
    i.model.is_none() || i.interior & 0xFF == 0 || i.interior == 13
}

/// Lee la sección `inst` de un IPL de texto: id, modelo, interior, x, y, z, rx, ry, rz, rw, lod.
pub fn parse_ipl_text(text: &str) -> Vec<Inst> {
    let mut out = Vec::new();
    let mut in_inst = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if !in_inst {
            in_inst = line.eq_ignore_ascii_case("inst");
            continue;
        }
        if line.eq_ignore_ascii_case("end") {
            in_inst = false;
            continue;
        }
        let f = fields(line);
        if f.len() < 10 {
            continue;
        }
        let num = |i: usize| f[i].parse::<f32>().ok();
        let (Ok(id), Ok(interior)) = (f[0].parse::<i32>(), f[2].parse::<i32>()) else { continue };
        let (Some(x), Some(y), Some(z), Some(rx), Some(ry), Some(rz), Some(rw)) = (num(3), num(4), num(5), num(6), num(7), num(8), num(9)) else {
            continue;
        };
        let lod = f.get(10).and_then(|s| s.parse().ok()).unwrap_or(-1);
        out.push(Inst { id, model: Some(f[1].to_string()), interior, pos: [x, y, z], rot: [rx, ry, rz, rw], lod });
    }
    out
}

const BIN_HEADER: usize = 0x4C;
const BIN_INST_SIZE: usize = 40;

pub fn is_binary_ipl(d: &[u8]) -> bool {
    d.len() >= 4 && &d[0..4] == b"bnry"
}

/// IPL binario (los `*_stream*.ipl` de gta3.img): cabecera de 0x4C bytes con nº de instancias (+4) y
/// posición de la tabla (+0x1C); cada instancia son 40 bytes: pos f32x3, rot f32x4, id, interior, lod (i32).
pub fn parse_ipl_binary(d: &[u8]) -> Result<Vec<Inst>, String> {
    if !is_binary_ipl(d) || d.len() < BIN_HEADER {
        return Err("no es un IPL binario".into());
    }
    let rd = |o: usize| u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    let n = rd(4) as usize;
    let off = rd(0x1C) as usize;
    if n > 200_000 {
        return Err(format!("numero de instancias absurdo ({n})"));
    }
    let end = off.checked_add(n * BIN_INST_SIZE).ok_or("desbordamiento")?;
    if off < BIN_HEADER || end > d.len() {
        return Err("tabla de instancias fuera del archivo".into());
    }
    let f = |o: usize| f32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    let i = |o: usize| i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    Ok((0..n)
        .map(|k| {
            let b = off + k * BIN_INST_SIZE;
            Inst { id: i(b + 28), model: None, interior: i(b + 32), pos: [f(b), f(b + 4), f(b + 8)], rot: [f(b + 12), f(b + 16), f(b + 20), f(b + 24)], lod: i(b + 36) }
        })
        .collect())
}

#[derive(Debug, Default)]
pub struct World {
    pub ide_listed: usize,
    pub ide_missing: Vec<String>,
    pub defs: HashMap<i32, ObjDef>,
    pub timed_defs: usize,
    /// TXD hijo -> TXD padre (en minúsculas).
    pub txd_parents: HashMap<String, String>,
    pub ipl_listed: usize,
    pub ipl_missing: Vec<String>,
    pub text_instances: Vec<Inst>,
    pub binary_files: usize,
    pub binary_failed: usize,
    pub binary_first_error: Option<String>,
    pub binary_instances: Vec<Inst>,
}

fn read_text(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// Carga `gta.dat`, todos los IDE y los IPL (de texto y los binarios de gta3.img).
pub fn load_world(game_dir: &Path) -> Result<World, String> {
    let dat_path = find_ci(game_dir, "data/gta.dat").ok_or("no se encontro data/gta.dat")?;
    let dat = parse_gta_dat(&read_text(&dat_path).ok_or("no se pudo leer gta.dat")?);
    let mut w = World { ide_listed: dat.ide.len(), ipl_listed: dat.ipl.len(), ..Default::default() };

    for rel in &dat.ide {
        match find_ci(game_dir, rel).and_then(|p| read_text(&p)) {
            Some(t) => {
                w.txd_parents.extend(parse_txd_parents(&t));
                for d in parse_ide(&t) {
                    if d.timed {
                        w.timed_defs += 1;
                    }
                    w.defs.insert(d.id, d);
                }
            }
            None => w.ide_missing.push(rel.clone()),
        }
    }
    for rel in &dat.ipl {
        match find_ci(game_dir, rel).and_then(|p| std::fs::read(p).ok()) {
            Some(b) if is_binary_ipl(&b) => match parse_ipl_binary(&b) {
                Ok(v) => w.binary_instances.extend(v),
                Err(_) => w.binary_failed += 1,
            },
            Some(b) => w.text_instances.extend(parse_ipl_text(&String::from_utf8_lossy(&b))),
            None => w.ipl_missing.push(rel.clone()),
        }
    }

    // IPL binarios de streaming dentro de gta3.img.
    if let Some(img_path) = find_ci(game_dir, "models/gta3.img") {
        let file = File::open(&img_path).map_err(|e| e.to_string())?;
        let mut r = BufReader::new(file);
        let entries = img::read_directory(&mut r).map_err(|e| e.to_string())?;
        for e in entries.iter().filter(|e| e.extension().as_deref() == Some("ipl") && e.size < 8 * 1024 * 1024) {
            let Ok(bytes) = img::read_entry(&mut r, e) else { continue };
            w.binary_files += 1;
            match parse_ipl_binary(&bytes) {
                Ok(v) => w.binary_instances.extend(v),
                Err(msg) => {
                    w.binary_failed += 1;
                    w.binary_first_error.get_or_insert_with(|| format!("{}: {msg}", e.name));
                }
            }
        }
    }
    Ok(w)
}

/// Resumen para la pantalla de estado.
pub fn report_lines(w: &World, dff_names: &HashSet<String>, txd_names: &HashSet<String>) -> Vec<String> {
    let mut l = vec![format!(
        "MAPA: IDE {} ARCHIVOS ({} FALTAN), {} OBJETOS ({} CON HORARIO)",
        w.ide_listed,
        w.ide_missing.len(),
        w.defs.len(),
        w.timed_defs
    )];
    l.push(format!(
        "IPL {} ARCHIVOS ({} FALTAN): {} INSTANCIAS TEXTO; GTA3.IMG {} BINARIOS ({} FALLOS): {} INSTANCIAS",
        w.ipl_listed,
        w.ipl_missing.len(),
        w.text_instances.len(),
        w.binary_files,
        w.binary_failed,
        w.binary_instances.len()
    ));
    if let Some(e) = &w.binary_first_error {
        l.push(format!("PRIMER ERROR IPL: {e}"));
    }
    let all = || w.text_instances.iter().chain(w.binary_instances.iter());
    let total = all().count();
    if total == 0 {
        return l;
    }
    let unresolved = all().filter(|i| !w.defs.contains_key(&i.id)).count();
    let exterior = all().filter(|i| is_exterior(i)).count();
    l.push(format!(
        "TOTAL {} INSTANCIAS: {} EXTERIORES, {} SIN DEFINICION IDE ({:.1}%)",
        total,
        exterior,
        unresolved,
        100.0 * unresolved as f32 / total as f32
    ));
    if unresolved > 0 {
        let mut ids: Vec<i32> = all().filter(|i| !w.defs.contains_key(&i.id)).map(|i| i.id).collect();
        ids.sort_unstable();
        ids.dedup();
        l.push(format!("IDS SIN DEFINICION ({}): {}", ids.len(), ids.iter().take(14).map(|i| i.to_string()).collect::<Vec<_>>().join(" ")));
    }
    let defs_with_dff = w.defs.values().filter(|d| dff_names.contains(&d.model.to_ascii_lowercase())).count();
    let defs_with_txd = w.defs.values().filter(|d| txd_names.contains(&d.txd.to_ascii_lowercase())).count();
    l.push(format!(
        "OBJETOS CON DFF EN GTA3.IMG: {}/{}   CON TXD: {}/{}",
        defs_with_dff,
        w.defs.len(),
        defs_with_txd,
        w.defs.len()
    ));
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for i in all().filter(|i| is_exterior(i)) {
        for k in 0..2 {
            lo[k] = lo[k].min(i.pos[k]);
            hi[k] = hi[k].max(i.pos[k]);
        }
    }
    if lo[0] <= hi[0] {
        l.push(format!("AREA EXTERIOR: X {:.0}..{:.0}  Y {:.0}..{:.0}", lo[0], hi[0], lo[1], hi[1]));
    }
    l
}

/// Informe completo del mapa (carga + resumen). Pensado para un hilo de fondo.
pub fn world_report(game_dir: &Path) -> Vec<String> {
    let t0 = std::time::Instant::now();
    let world = match load_world(game_dir) {
        Ok(w) => w,
        Err(e) => return vec![format!("MAPA: ERROR {e}")],
    };
    let (mut dffs, mut txds) = (HashSet::new(), HashSet::new());
    if let Some(p) = find_ci(game_dir, "models/gta3.img") {
        if let Ok(f) = File::open(p) {
            if let Ok(entries) = img::read_directory(&mut BufReader::new(f)) {
                for e in &entries {
                    let stem = e.name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&e.name).to_ascii_lowercase();
                    match e.extension().as_deref() {
                        Some("dff") => {
                            dffs.insert(stem);
                        }
                        Some("txd") => {
                            txds.insert(stem);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    let mut lines = report_lines(&world, &dffs, &txds);
    lines.push(format!("(MAPA LEIDO EN {:.1} S)", t0.elapsed().as_secs_f32()));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interior_flags_in_high_bits_still_count_as_exterior() {
        let mk = |interior: i32| Inst { id: 1, model: Some("x".into()), interior, pos: [0.0; 3], rot: [0.0, 0.0, 0.0, 1.0], lod: -1 };
        for ext in [0, 256, 1024, 4096, 13] {
            assert!(is_exterior(&mk(ext)), "{ext}");
        }
        for int in [18, 274, 5] {
            assert!(!is_exterior(&mk(int)), "{int}");
        }
    }

    #[test]
    fn gta_dat_lists_ide_and_ipl_with_normalized_paths() {
        let d = parse_gta_dat("# comentario\nIMG MODELS\\GTA3.IMG\nIDE DATA\\MAPS\\generic\\vegepart.IDE\r\nIPL DATA\\MAPS\\LA\\LAn.IPL # fin\nSPLASH x\nide  a.ide\n");
        assert_eq!(d.ide, vec!["DATA/MAPS/generic/vegepart.IDE", "a.ide"]);
        assert_eq!(d.ipl, vec!["DATA/MAPS/LA/LAn.IPL"]);
    }

    #[test]
    fn ide_objs_and_tobj_in_both_forms() {
        let t = "objs\n1100, kb_bandit, kbs, 299, 0\n1101, multi, mtxd, 2, 100, 200, 4 # c\n bad line\nend\ncars\n400, landstal, landstal, car\nend\ntobj\n2000, lamp, lamptxd, 150, 0, 20, 6\nend\n";
        let v = parse_ide(t);
        assert_eq!(v.len(), 3);
        assert_eq!((v[0].id, v[0].model.as_str(), v[0].txd.as_str(), v[0].draw_dist, v[0].flags, v[0].timed), (1100, "kb_bandit", "kbs", 299.0, 0, false));
        assert_eq!((v[1].draw_dist, v[1].flags), (100.0, 4));
        assert!(v[2].timed && v[2].flags == 0 && v[2].draw_dist == 150.0);
    }

    #[test]
    fn ipl_text_inst_only() {
        let t = "inst\n1100, kb_bandit, 0, 10.5, -20.0, 3.25, 0, 0, 0.707, 0.707, -1\n2000, lamp, 5, 1, 2, 3, 0, 0, 0, 1\nbroken, line\nend\ncull\n1,2,3,4,5,6,7,8,9,10\nend\n";
        let v = parse_ipl_text(t);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].id, v[0].interior, v[0].pos, v[0].lod), (1100, 0, [10.5, -20.0, 3.25], -1));
        assert_eq!(v[0].rot[3], 0.707);
        assert_eq!((v[1].interior, v[1].lod), (5, -1));
        assert_eq!(v[1].model.as_deref(), Some("lamp"));
    }

    fn bin_ipl(items: &[(i32, [f32; 3], i32)]) -> Vec<u8> {
        let mut d = vec![0u8; BIN_HEADER];
        d[0..4].copy_from_slice(b"bnry");
        d[4..8].copy_from_slice(&(items.len() as u32).to_le_bytes());
        d[0x1C..0x20].copy_from_slice(&(BIN_HEADER as u32).to_le_bytes());
        for (id, p, interior) in items {
            for f in p {
                d.extend_from_slice(&f.to_le_bytes());
            }
            for f in [0.0f32, 0.0, 0.0, 1.0] {
                d.extend_from_slice(&f.to_le_bytes());
            }
            d.extend_from_slice(&id.to_le_bytes());
            d.extend_from_slice(&interior.to_le_bytes());
            d.extend_from_slice(&(-1i32).to_le_bytes());
        }
        d
    }

    #[test]
    fn ipl_binary_roundtrip_and_validation() {
        let d = bin_ipl(&[(1100, [1.0, 2.0, 3.0], 0), (1101, [4.0, 5.0, 6.0], 7)]);
        let v = parse_ipl_binary(&d).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[1].id, v[1].interior, v[1].pos, v[1].rot[3], v[1].lod), (1101, 7, [4.0, 5.0, 6.0], 1.0, -1));
        assert!(v[0].model.is_none());
        assert!(parse_ipl_binary(&d[..d.len() - 5]).is_err());
        assert!(parse_ipl_binary(b"inst\n").is_err());
        let mut absurd = d.clone();
        absurd[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_ipl_binary(&absurd).is_err());
        for n in 0..d.len() {
            let _ = parse_ipl_binary(&d[..n]); // nunca debe entrar en pánico
        }
    }

    #[test]
    fn report_counts_unresolved_and_missing() {
        let mut w = World { ide_listed: 2, ipl_listed: 1, ..Default::default() };
        w.ide_missing.push("x.ide".into());
        w.defs.insert(1, ObjDef { id: 1, model: "Mod1".into(), txd: "T1".into(), draw_dist: 100.0, flags: 0, timed: false, hours: None });
        w.text_instances.push(Inst { id: 1, model: None, interior: 0, pos: [-10.0, 5.0, 0.0], rot: [0.0, 0.0, 0.0, 1.0], lod: -1 });
        w.binary_instances.push(Inst { id: 99, model: None, interior: 0, pos: [30.0, 40.0, 0.0], rot: [0.0, 0.0, 0.0, 1.0], lod: -1 });
        let dffs: HashSet<String> = ["mod1".to_string()].into();
        let txds = HashSet::new();
        let t = report_lines(&w, &dffs, &txds).join("\n");
        assert!(t.contains("IDE 2 ARCHIVOS (1 FALTAN)"), "{t}");
        assert!(t.contains("1 SIN DEFINICION IDE (50.0%)"), "{t}");
        assert!(t.contains("DFF EN GTA3.IMG: 1/1   CON TXD: 0/1"), "{t}");
        assert!(t.contains("X -10..30  Y 5..40"), "{t}");
    }

    #[test]
    fn timed_objects_know_their_hours() {
        let v = parse_ide("tobj\n5, lit_win, txd, 100, 0, 20, 6\n6, day_win, txd, 100, 0, 6, 20\nend\n");
        assert_eq!(v[0].hours, Some((20, 6)));
        assert_eq!(v[1].hours, Some((6, 20)));
        assert!(hour_visible((20, 6), 23) && hour_visible((20, 6), 3) && !hour_visible((20, 6), 12));
        assert!(hour_visible((6, 20), 12) && !hour_visible((6, 20), 23));
        assert!(hour_visible((0, 0), 5), "sin horario real: siempre");
    }

    #[test]
    fn txd_parents_are_read_and_lowercased() {
        let v = parse_txd_parents("objs
1, a, b, 100, 0
end
txdp
Child, Parent # c
end
");
        assert_eq!(v, vec![("child".to_string(), "parent".to_string())]);
    }

    #[test]
    fn anim_section_objects_are_defined() {
        let v = parse_ide("anim\n1655, crane, txd, crane_anim, 299, 0\nend\n");
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].id, v[0].draw_dist), (1655, 299.0));
    }
}

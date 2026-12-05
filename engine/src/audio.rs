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

// ---------------------------------------------------------------------------------------------------------------
// Bancos de sonido (audio/SFX + audio/CONFIG). Formato deducido de los datos reales:
//  * PakFiles.dat: entradas de 52 bytes, el nombre del archivo SFX (FEET, GENRL, PAIN_A...) al principio.
//  * BankLkup.dat: entradas de 12 bytes: [u8 archivo][3 de relleno][u32 desplazamiento][u32 longitud de datos].
//  * Cada banco empieza con una cabecera fija de 4 + 400 * 12 bytes: u32 nº de sonidos y, por sonido,
//    u32 desplazamiento (respecto al fin de la cabecera), i32 inicio del bucle (-1 = sin bucle), u16 frecuencia y
//    i16 margen. Después van los datos: PCM de 16 bits con signo, mono.
// ---------------------------------------------------------------------------------------------------------------

use std::io::{Seek, SeekFrom};
use std::path::PathBuf;

pub const MAX_SOUNDS_PER_BANK: usize = 400;
pub const BANK_ENTRY: usize = 12;
pub const BANK_HEADER: usize = 4 + MAX_SOUNDS_PER_BANK * BANK_ENTRY;

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

/// Nombres de los archivos SFX en el orden de PakFiles.dat.
pub fn parse_pak_names(b: &[u8]) -> Vec<String> {
    b.chunks_exact(52)
        .map(|c| {
            let end = c.iter().position(|&x| x == 0).unwrap_or(c.len());
            String::from_utf8_lossy(&c[..end]).trim().to_string()
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BankEntry {
    pub pak: u8,
    pub offset: u32,
    pub length: u32,
}

pub fn parse_lookup(b: &[u8]) -> Vec<BankEntry> {
    b.chunks_exact(12).map(|c| BankEntry { pak: c[0], offset: u32_at(c, 4), length: u32_at(c, 8) }).collect()
}

/// Un sonido: dónde empiezan sus muestras en el archivo, cuántos bytes ocupa y a qué frecuencia suena.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sound {
    pub start: u64,
    pub bytes: u32,
    pub rate: u32,
    pub looped: bool,
}

impl Sound {
    pub fn seconds(&self) -> f32 {
        self.bytes as f32 / 2.0 / self.rate.max(1) as f32
    }
}

/// Sonidos de un banco a partir de su cabecera. `bank.offset` es donde está la cabecera en el archivo.
pub fn parse_bank(header: &[u8], bank: &BankEntry) -> Vec<Sound> {
    if header.len() < BANK_HEADER {
        return Vec::new();
    }
    let n = u32_at(header, 0) as usize;
    if n == 0 || n > MAX_SOUNDS_PER_BANK {
        return Vec::new();
    }
    let raw: Vec<(u32, i32, u32)> = (0..n)
        .map(|i| {
            let o = 4 + i * BANK_ENTRY;
            (u32_at(header, o), u32_at(header, o + 4) as i32, u16_at(header, o + 8) as u32)
        })
        .collect();
    let mut offs: Vec<u32> = raw.iter().map(|r| r.0).collect();
    offs.sort_unstable();
    let data_start = bank.offset as u64 + BANK_HEADER as u64;
    raw.iter()
        .filter_map(|&(off, lp, rate)| {
            if !(2000..=48000).contains(&rate) || off >= bank.length {
                return None;
            }
            let end = offs.iter().copied().find(|&o| o > off).unwrap_or(bank.length).min(bank.length);
            let bytes = (end - off) & !1;
            (bytes >= 2).then_some(Sound { start: data_start + off as u64, bytes, rate, looped: lp >= 0 })
        })
        .collect()
}

pub struct SfxBank {
    pub pak: String,
    pub index: usize,
    pub sounds: Vec<Sound>,
}

/// Índice de todos los bancos con sonidos (no se cargan las muestras, solo se leen las cabeceras).
pub struct SfxIndex {
    dir: PathBuf,
    pub banks: Vec<SfxBank>,
    /// Posición (en BankLkup) del primer banco de cada archivo: los bancos "Bank_001..." de las listas de la comunidad
    /// cuentan desde ahí, dentro de su archivo.
    pak_first: std::collections::HashMap<String, usize>,
}

impl SfxIndex {
    pub fn load(sfx_dir: &Path, config_dir: &Path) -> Result<Self, String> {
        let read = |name: &str| fs::read(crate::game::find_ci(config_dir, name).ok_or(format!("falta {name}"))?).map_err(|e| format!("{name}: {e}"));
        let names = parse_pak_names(&read("PakFiles.dat")?);
        let lookup = parse_lookup(&read("BankLkup.dat")?);
        let mut files: std::collections::HashMap<u8, fs::File> = std::collections::HashMap::new();
        let mut banks = Vec::new();
        let mut pak_first = std::collections::HashMap::new();
        for (i, e) in lookup.iter().enumerate() {
            if let Some(n) = names.get(e.pak as usize) {
                pak_first.entry(n.to_ascii_uppercase()).or_insert(i);
            }
        }
        let mut header = vec![0u8; BANK_HEADER];
        for (i, e) in lookup.iter().enumerate() {
            let Some(name) = names.get(e.pak as usize) else { continue };
            if !files.contains_key(&e.pak) {
                let Some(path) = crate::game::find_ci(sfx_dir, name) else { continue };
                let Ok(f) = fs::File::open(path) else { continue };
                files.insert(e.pak, f);
            }
            let f = files.get_mut(&e.pak).unwrap();
            if f.seek(SeekFrom::Start(e.offset as u64)).is_err() || f.read_exact(&mut header).is_err() {
                continue;
            }
            let sounds = parse_bank(&header, e);
            if !sounds.is_empty() {
                banks.push(SfxBank { pak: name.clone(), index: i, sounds });
            }
        }
        if banks.is_empty() {
            return Err("ningun banco legible".into());
        }
        Ok(Self { dir: sfx_dir.to_path_buf(), banks, pak_first })
    }

    /// Sonidos `lo..=hi` (numerados desde 1, como en SAAT y las listas de la comunidad) del banco `bank` (desde 1) de un archivo,
    /// como pares (posición del banco en `banks`, índice de sonido).
    pub fn pool(&self, pak: &str, bank: usize, lo: usize, hi: usize) -> Vec<(usize, usize)> {
        let Some(first) = self.pak_first.get(&pak.to_ascii_uppercase()) else { return Vec::new() };
        let want = first + bank.saturating_sub(1);
        let Some(pos) = self.banks.iter().position(|b| b.index == want && b.pak.eq_ignore_ascii_case(pak)) else { return Vec::new() };
        let n = self.banks[pos].sounds.len();
        (lo.max(1)..=hi.min(n)).map(|k| (pos, k - 1)).collect()
    }

    /// Muestras de un sonido (PCM de 16 bits mono) y su frecuencia.
    pub fn pcm(&self, bank: usize, sound: usize) -> Option<(Vec<i16>, u32)> {
        let b = self.banks.get(bank)?;
        let s = b.sounds.get(sound)?;
        let mut f = fs::File::open(crate::game::find_ci(&self.dir, &b.pak)?).ok()?;
        f.seek(SeekFrom::Start(s.start)).ok()?;
        let mut raw = vec![0u8; s.bytes as usize];
        f.read_exact(&mut raw).ok()?;
        Some((raw.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect(), s.rate))
    }

    pub fn summary(&self) -> String {
        let mut out = format!("BANCOS DE SONIDO: {} con sonidos\n", self.banks.len());
        for (n, b) in self.banks.iter().enumerate() {
            let total: f32 = b.sounds.iter().map(|s| s.seconds()).sum();
            let (mn, mx) = b.sounds.iter().fold((f32::MAX, 0.0f32), |(a, c), s| (a.min(s.seconds()), c.max(s.seconds())));
            out.push_str(&format!("  #{n} {} banco {} sonidos {} total {:.1}s (de {:.2}s a {:.2}s)\n", b.pak, b.index, b.sounds.len(), total, mn, mx));
        }
        out
    }
}

/// Situaciones del juego a las que se asigna un sonido: (clave del archivo, nombre en pantalla).
pub const ROLES: [(&str, &str); 7] = [("caida", "CAIDA"), ("aterrizaje", "ATERRIZAJE"), ("salto", "SALTO"), ("golpe", "GOLPE"), ("pasos", "PASOS"), ("choque", "CHOQUE"), ("puerta", "PUERTA")];
pub const ROLE_FALL: usize = 0;
pub const ROLE_LAND: usize = 1;
pub const ROLE_JUMP: usize = 2;
pub const ROLE_PUNCH: usize = 3;
pub const ROLE_STEP: usize = 4;
pub const ROLE_CRASH: usize = 5;
pub const ROLE_DOOR: usize = 6;

/// Lee líneas "clave banco sonido" (las que no se entienden se ignoran).
pub fn parse_choices(text: &str) -> [Option<(usize, usize)>; ROLES.len()] {
    let mut out = [None; ROLES.len()];
    for line in text.lines() {
        let Some((key, rest)) = line.trim().split_once(char::is_whitespace) else { continue };
        if let (Some(r), Some(c)) = (ROLES.iter().position(|(k, _)| *k == key), parse_choice(rest)) {
            out[r] = Some(c);
        }
    }
    out
}

pub fn format_choices(c: &[Option<(usize, usize)>; ROLES.len()]) -> String {
    ROLES.iter().zip(c).filter_map(|((k, _), v)| v.map(|(b, n)| format!("{k} {b} {n}\n"))).collect()
}

/// Sonidos por defecto de cada situación, sacados de las listas de la comunidad (archivo, banco, primer y último sonido, desde 1):
/// gritos de caída y quejas de aterrizaje de CJ en PAIN_A, sus frases al chocar y al pelear en SPC_PA, pisadas en FEET.
pub const DEFAULT_POOLS: [(usize, &str, usize, usize, usize); 5] = [
    (ROLE_FALL, "PAIN_A", 1, 65, 79),
    (ROLE_LAND, "PAIN_A", 1, 102, 122),
    (ROLE_PUNCH, "SPC_PA", 3, 40, 52),
    (ROLE_STEP, "FEET", 1, 1, 9),
    (ROLE_CRASH, "SPC_PA", 1, 15, 30),
];

/// Elección guardada (banco, sonido) de un archivo de texto "banco sonido".
pub fn parse_choice(text: &str) -> Option<(usize, usize)> {
    let mut it = text.split_whitespace().map(|x| x.parse::<usize>().ok());
    Some((it.next()??, it.next()??))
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

    fn bank_with(sounds: &[(u32, i32, u16)], length: u32, offset: u32) -> (Vec<u8>, BankEntry) {
        let mut h = vec![0u8; BANK_HEADER];
        h[..4].copy_from_slice(&(sounds.len() as u32).to_le_bytes());
        for (i, &(o, l, r)) in sounds.iter().enumerate() {
            let p = 4 + i * BANK_ENTRY;
            h[p..p + 4].copy_from_slice(&o.to_le_bytes());
            h[p + 4..p + 8].copy_from_slice(&l.to_le_bytes());
            h[p + 8..p + 10].copy_from_slice(&r.to_le_bytes());
        }
        (h, BankEntry { pak: 0, offset, length })
    }

    #[test]
    fn real_header_bytes_from_feet_are_understood() {
        // Primeros bytes reales de FEET: 9 sonidos, el primero a 16000 Hz sin bucle, el segundo empieza en 0x41f4.
        let mut head = vec![0u8; BANK_HEADER];
        let real = [0x09u8, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0x80, 0x3e, 0x83, 0xff, 0xf4, 0x41, 0, 0, 0xff, 0xff, 0xff, 0xff, 0x68, 0x42, 0x53, 0, 0x38, 0x58, 0, 0];
        head[..real.len()].copy_from_slice(&real);
        // Los demás sonidos hasta 9, con desplazamientos crecientes.
        for i in 2..9usize {
            let p = 4 + i * BANK_ENTRY;
            if i > 2 {
                head[p..p + 4].copy_from_slice(&(0x5838u32 + i as u32 * 1000).to_le_bytes());
            }
            head[p + 4..p + 8].copy_from_slice(&(-1i32).to_le_bytes());
            head[p + 8..p + 10].copy_from_slice(&17000u16.to_le_bytes());
        }
        let s = parse_bank(&head, &BankEntry { pak: 0, offset: 0, length: 90998 });
        assert_eq!(s.len(), 9);
        assert_eq!((s[0].start, s[0].bytes, s[0].rate, s[0].looped), (BANK_HEADER as u64, 0x41f4, 16000, false));
        assert_eq!((s[1].rate, s[1].bytes), (17000, 0x5838 - 0x41f4));
    }

    #[test]
    fn sizes_come_from_the_next_offset_and_the_last_from_the_bank_length() {
        let (h, b) = bank_with(&[(0, -1, 22050), (1000, 0, 22050), (500, -1, 11025)], 4000, 100);
        let s = parse_bank(&h, &b);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].bytes, 500);
        assert_eq!(s[2].bytes, 500);
        assert_eq!(s[1].bytes, 3000);
        assert!(s[1].looped && !s[0].looped);
        assert_eq!(s[1].start, 100 + BANK_HEADER as u64 + 1000);
        assert!((s[0].seconds() - 500.0 / 2.0 / 22050.0).abs() < 1e-6);
    }

    #[test]
    fn garbage_headers_give_no_sounds() {
        let (h, b) = bank_with(&[(0, -1, 100)], 1000, 0);
        assert!(parse_bank(&h, &b).is_empty(), "frecuencia imposible");
        assert!(parse_bank(&[0u8; 10], &b).is_empty());
        let mut big = vec![0u8; BANK_HEADER];
        big[..4].copy_from_slice(&9999u32.to_le_bytes());
        assert!(parse_bank(&big, &b).is_empty());
    }

    #[test]
    fn lookup_and_pak_names_parse_real_bytes() {
        let lk = [0u8, 0xcc, 0xcc, 0xcc, 0, 0, 0, 0, 0x76, 0x63, 1, 0, 0, 0xcc, 0xcc, 0xcc, 0x3a, 0x76, 1, 0, 0x34, 0x51, 1, 0];
        let v = parse_lookup(&lk);
        assert_eq!(v[0], BankEntry { pak: 0, offset: 0, length: 0x16376 });
        assert_eq!(v[1], BankEntry { pak: 0, offset: 0x1763a, length: 0x15134 });
        assert_eq!(v[1].offset, v[0].offset + v[0].length + BANK_HEADER as u32, "los bancos van seguidos");
        let mut pk = vec![0xcdu8; 104];
        pk[..5].copy_from_slice(b"FEET\0");
        pk[52..58].copy_from_slice(b"GENRL\0");
        assert_eq!(parse_pak_names(&pk), vec!["FEET".to_string(), "GENRL".to_string()]);
    }

    #[test]
    fn index_loads_and_reads_pcm_from_synthetic_files() {
        let d = std::env::temp_dir().join(format!("gtasa_sfx_{}", std::process::id()));
        let (sfx, cfg) = (d.join("SFX"), d.join("CONFIG"));
        fs::create_dir_all(&sfx).unwrap();
        fs::create_dir_all(&cfg).unwrap();
        let (h, _) = bank_with(&[(0, -1, 16000), (8, -1, 16000)], 16, 0);
        let mut pak = h;
        for v in [1i16, -2, 3, -4, 5, -6, 7, -8] {
            pak.extend_from_slice(&v.to_le_bytes());
        }
        fs::write(sfx.join("FEET"), &pak).unwrap();
        let mut names = vec![0u8; 52];
        names[..4].copy_from_slice(b"FEET");
        fs::write(cfg.join("PakFiles.dat"), &names).unwrap();
        let lk = [0u8, 0xcc, 0xcc, 0xcc, 0, 0, 0, 0, 16, 0, 0, 0];
        fs::write(cfg.join("BankLkup.dat"), lk).unwrap();
        let idx = SfxIndex::load(&sfx, &cfg).unwrap();
        assert_eq!(idx.banks.len(), 1);
        assert_eq!(idx.pcm(0, 0).unwrap(), (vec![1, -2, 3, -4], 16000));
        assert_eq!(idx.pcm(0, 1).unwrap().0, vec![5, -6, 7, -8]);
        assert!(idx.pcm(0, 2).is_none());
        assert!(idx.summary().contains("FEET"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn saved_choice_parses() {
        assert_eq!(parse_choice("12 3\n"), Some((12, 3)));
        assert_eq!(parse_choice("x"), None);
        assert_eq!(parse_choice(""), None);
    }

    #[test]
    fn choices_roundtrip_and_ignore_junk() {
        let mut c = [None; ROLES.len()];
        c[ROLE_CRASH] = Some((12, 3));
        c[ROLE_STEP] = Some((0, 0));
        let t = format_choices(&c);
        assert_eq!(parse_choices(&t), c);
        assert_eq!(parse_choices("basura\nsalto x y\ngolpe 4 2\n")[ROLE_PUNCH], Some((4, 2)));
        assert_eq!(parse_choices("")[ROLE_FALL], None);
    }

    #[test]
    fn pools_use_one_based_bank_and_sound_numbers() {
        let d = std::env::temp_dir().join(format!("gtasa_sfx_pool_{}", std::process::id()));
        let (sfx, cfg) = (d.join("SFX"), d.join("CONFIG"));
        fs::create_dir_all(&sfx).unwrap();
        fs::create_dir_all(&cfg).unwrap();
        // Dos bancos seguidos en el archivo "PAIN_A": el segundo tiene 3 sonidos.
        let (h1, b1) = bank_with(&[(0, -1, 16000), (4, -1, 16000)], 8, 0);
        let (h2, _) = bank_with(&[(0, -1, 16000), (4, -1, 16000), (8, -1, 16000)], 12, 8 + BANK_HEADER as u32);
        let mut pak = h1;
        pak.extend_from_slice(&[0u8; 8]);
        pak.extend_from_slice(&h2);
        pak.extend_from_slice(&[0u8; 12]);
        fs::write(sfx.join("PAIN_A"), &pak).unwrap();
        let mut names = vec![0u8; 52];
        names[..6].copy_from_slice(b"PAIN_A");
        fs::write(cfg.join("PakFiles.dat"), &names).unwrap();
        let mut lk = vec![0u8, 0xcc, 0xcc, 0xcc];
        lk.extend_from_slice(&0u32.to_le_bytes());
        lk.extend_from_slice(&b1.length.to_le_bytes());
        lk.extend_from_slice(&[0u8, 0xcc, 0xcc, 0xcc]);
        lk.extend_from_slice(&(8 + BANK_HEADER as u32).to_le_bytes());
        lk.extend_from_slice(&12u32.to_le_bytes());
        fs::write(cfg.join("BankLkup.dat"), lk).unwrap();
        let idx = SfxIndex::load(&sfx, &cfg).unwrap();
        assert_eq!(idx.pool("pain_a", 2, 2, 99), vec![(1, 1), (1, 2)], "banco 2, sonidos 2 y 3 (limitado a los que hay)");
        assert_eq!(idx.pool("PAIN_A", 1, 1, 1), vec![(0, 0)]);
        assert!(idx.pool("FEET", 1, 1, 1).is_empty());
        assert!(idx.pool("PAIN_A", 9, 1, 1).is_empty());
        let _ = fs::remove_dir_all(&d);
    }
}

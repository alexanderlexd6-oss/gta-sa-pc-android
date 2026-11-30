//! Lector del directorio de archivos IMG versión 2 de GTA San Andreas (`models/gta3.img`, etc.).
//!
//! Formato (little-endian): cabecera de 8 bytes = "VER2" + u32 número de entradas; después, por entrada,
//! 32 bytes = u32 offset (en sectores de 2048 B) + u16 tamaño de streaming (sectores) + u16 tamaño en
//! archivo (sectores, 0 en SA) + 24 bytes de nombre terminado en NUL. Este módulo solo lee el directorio;
//! no carga el contenido de los recursos.

use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};

pub const SECTOR_SIZE: u64 = 2048;
pub const MAGIC: &[u8; 4] = b"VER2";
/// Límite de cordura para no reservar memoria enorme con un archivo corrupto.
pub const MAX_ENTRIES: u32 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImgEntry {
    pub name: String,
    /// Posición en bytes dentro del archivo IMG.
    pub offset: u64,
    /// Tamaño en bytes.
    pub size: u64,
}

impl ImgEntry {
    pub fn extension(&self) -> Option<String> {
        self.name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())
    }
    pub fn end(&self) -> u64 {
        self.offset + self.size
    }
}

#[derive(Debug)]
pub enum ImgError {
    Io(io::Error),
    BadMagic([u8; 4]),
    TooManyEntries(u32),
    Truncated { expected_entries: u32, read_entries: u32 },
}

impl fmt::Display for ImgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImgError::Io(e) => write!(f, "error de E/S: {e}"),
            ImgError::BadMagic(m) => write!(f, "cabecera inválida {m:?} (se esperaba VER2)"),
            ImgError::TooManyEntries(n) => write!(f, "número de entradas absurdo: {n}"),
            ImgError::Truncated { expected_entries, read_entries } => {
                write!(f, "directorio truncado: {read_entries} de {expected_entries} entradas")
            }
        }
    }
}

impl std::error::Error for ImgError {}

impl From<io::Error> for ImgError {
    fn from(e: io::Error) -> Self {
        ImgError::Io(e)
    }
}

/// Lee el directorio completo desde el inicio de `r`.
pub fn read_directory<R: Read>(r: &mut R) -> Result<Vec<ImgEntry>, ImgError> {
    let mut header = [0u8; 8];
    r.read_exact(&mut header)?;
    let magic = [header[0], header[1], header[2], header[3]];
    if &magic != MAGIC {
        return Err(ImgError::BadMagic(magic));
    }
    let count = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    if count > MAX_ENTRIES {
        return Err(ImgError::TooManyEntries(count));
    }

    let mut entries = Vec::with_capacity(count as usize);
    let mut raw = [0u8; 32];
    for i in 0..count {
        match r.read_exact(&mut raw) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(ImgError::Truncated { expected_entries: count, read_entries: i });
            }
            Err(e) => return Err(e.into()),
        }
        let offset = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as u64;
        let streaming = u16::from_le_bytes([raw[4], raw[5]]) as u64;
        let in_archive = u16::from_le_bytes([raw[6], raw[7]]) as u64;
        let sectors = if streaming != 0 { streaming } else { in_archive };
        let name_bytes = &raw[8..32];
        let len = name_bytes.iter().position(|&b| b == 0).unwrap_or(name_bytes.len());
        entries.push(ImgEntry {
            name: String::from_utf8_lossy(&name_bytes[..len]).into_owned(),
            offset: offset * SECTOR_SIZE,
            size: sectors * SECTOR_SIZE,
        });
    }
    Ok(entries)
}

/// Lee los bytes de una entrada (el tamaño del IMG está redondeado a sectores de 2048 B).
pub fn read_entry<R: Read + Seek>(r: &mut R, e: &ImgEntry) -> io::Result<Vec<u8>> {
    r.seek(SeekFrom::Start(e.offset))?;
    let mut buf = vec![0u8; e.size as usize];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

#[cfg(test)]
pub(crate) mod test_util {
    /// Construye un IMG v2 sintético (solo directorio) para pruebas. NO contiene datos del juego.
    pub fn synthetic_img(entries: &[(&str, u32, u16)]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"VER2");
        v.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for (name, offset_sectors, size_sectors) in entries {
            v.extend_from_slice(&offset_sectors.to_le_bytes());
            v.extend_from_slice(&size_sectors.to_le_bytes());
            v.extend_from_slice(&0u16.to_le_bytes());
            let mut n = [0u8; 24];
            n[..name.len()].copy_from_slice(name.as_bytes());
            v.extend_from_slice(&n);
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::synthetic_img;
    use super::*;

    #[test]
    fn parses_entries_and_converts_sectors_to_bytes() {
        let data = synthetic_img(&[("player.dff", 10, 3), ("LAhillA.TXD", 20, 5)]);
        let e = read_directory(&mut &data[..]).unwrap();
        assert_eq!(e.len(), 2);
        assert_eq!(e[0], ImgEntry { name: "player.dff".into(), offset: 10 * 2048, size: 3 * 2048 });
        assert_eq!(e[1].extension().as_deref(), Some("txd"));
        assert_eq!(e[1].end(), 20 * 2048 + 5 * 2048);
    }

    #[test]
    fn rejects_bad_magic() {
        let mut data = synthetic_img(&[]);
        data[0] = b'X';
        assert!(matches!(read_directory(&mut &data[..]), Err(ImgError::BadMagic(_))));
    }

    #[test]
    fn detects_truncated_directory() {
        let mut data = synthetic_img(&[("a.dff", 1, 1), ("b.dff", 2, 1)]);
        data.truncate(8 + 32 + 10);
        match read_directory(&mut &data[..]) {
            Err(ImgError::Truncated { expected_entries: 2, read_entries: 1 }) => {}
            other => panic!("resultado inesperado: {other:?}"),
        }
    }

    #[test]
    fn rejects_absurd_entry_count_without_allocating() {
        let mut data = b"VER2".to_vec();
        data.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(read_directory(&mut &data[..]), Err(ImgError::TooManyEntries(_))));
    }

    #[test]
    fn empty_input_is_io_error() {
        assert!(matches!(read_directory(&mut &b""[..]), Err(ImgError::Io(_))));
    }

    #[test]
    fn name_without_nul_uses_all_24_bytes() {
        let mut data = synthetic_img(&[("x", 1, 1)]);
        for b in &mut data[16..40] {
            *b = b'a';
        }
        let e = read_directory(&mut &data[..]).unwrap();
        assert_eq!(e[0].name.len(), 24);
    }
}

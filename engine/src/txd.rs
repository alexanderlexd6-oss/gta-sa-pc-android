//! Lector de información de diccionarios de texturas RenderWare (TXD) de GTA San Andreas PC.
//!
//! Solo lee metadatos (nombre, tamaño, formato, mipmaps); no decodifica píxeles todavía. Todas las lecturas
//! están acotadas: un archivo corrupto devuelve error, nunca provoca pánico.
//!
//! Estructura: chunk = 12 bytes de cabecera (tipo u32, tamaño u32, versión u32) + cuerpo.
//! TXD (0x16) { Struct(0x01): u16 nº texturas + u16 dispositivo; N x TextureNative (0x15); Extension (0x03) }.
//! TextureNative { Struct(0x01): plataforma u32, filtro u32, nombre[32], máscara[32], formato raster u32,
//! formato D3D u32 (FourCC en D3D9), ancho u16, alto u16, profundidad u8, nº mips u8, tipo u8, flags u8,
//! [paleta], por cada mip: tamaño u32 + datos; Extension }.

use std::fmt;

pub const CHUNK_STRUCT: u32 = 0x01;
pub const CHUNK_EXTENSION: u32 = 0x03;
pub const CHUNK_TEXTURE_NATIVE: u32 = 0x15;
pub const CHUNK_TEXDICT: u32 = 0x16;

pub const PLATFORM_D3D8: u32 = 8;
pub const PLATFORM_D3D9: u32 = 9;

const RASTER_PAL8: u32 = 0x2000;
const RASTER_PAL4: u32 = 0x4000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxdError {
    Truncated(&'static str),
    NotATxd(u32),
    UnexpectedChunk { expected: u32, found: u32 },
    UnsupportedPlatform(u32),
}

impl fmt::Display for TxdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TxdError::Truncated(w) => write!(f, "datos truncados ({w})"),
            TxdError::NotATxd(t) => write!(f, "no es un TXD (tipo de chunk {t:#x})"),
            TxdError::UnexpectedChunk { expected, found } => {
                write!(f, "chunk inesperado: se esperaba {expected:#x}, hay {found:#x}")
            }
            TxdError::UnsupportedPlatform(p) => write!(f, "plataforma de textura no soportada ({p})"),
        }
    }
}

impl std::error::Error for TxdError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexInfo {
    pub name: String,
    pub mask: String,
    pub platform: u32,
    pub raster_format: u32,
    /// Campo "formato D3D": FourCC en D3D9 (p. ej. "DXT1"), 0/alpha en D3D8.
    pub d3d_format: u32,
    pub width: u16,
    pub height: u16,
    pub depth: u8,
    pub mip_levels: u8,
    pub flags: u8,
    /// Suma de bytes de todos los mips que cupieron en el chunk.
    pub data_bytes: u64,
    /// Tamaño del primer mip (el de máxima resolución).
    pub first_mip_bytes: u32,
    /// false si los tamaños de mip no cuadran con el chunk (dato dudoso, no fatal).
    pub data_consistent: bool,
}

impl TexInfo {
    pub fn fourcc(&self) -> Option<String> {
        let b = self.d3d_format.to_le_bytes();
        if b.iter().all(|c| c.is_ascii_graphic()) {
            Some(String::from_utf8_lossy(&b).into_owned())
        } else {
            None
        }
    }

    /// Nombre corto del formato de píxeles: DXT1/DXT3/DXT5, PAL8, PAL4, 8888, 888, 1555, 565, 4444, 555, LUM8 o RAW(x).
    pub fn format_name(&self) -> String {
        if self.platform == PLATFORM_D3D9 {
            if let Some(cc) = self.fourcc() {
                if cc.starts_with("DXT") {
                    return cc;
                }
            }
        }
        if self.platform == PLATFORM_D3D8 {
            match self.flags {
                1 => return "DXT1".into(),
                3 => return "DXT3".into(),
                5 => return "DXT5".into(),
                _ => {}
            }
        }
        if self.raster_format & RASTER_PAL8 != 0 {
            return "PAL8".into();
        }
        if self.raster_format & RASTER_PAL4 != 0 {
            return "PAL4".into();
        }
        match self.raster_format & 0x0F00 {
            0x0100 => "1555".into(),
            0x0200 => "565".into(),
            0x0300 => "4444".into(),
            0x0400 => "LUM8".into(),
            0x0500 => "8888".into(),
            0x0600 => "888".into(),
            0x0A00 => "555".into(),
            other => format!("RAW({other:#x})"),
        }
    }

    pub fn is_compressed(&self) -> bool {
        self.format_name().starts_with("DXT")
    }
}

#[derive(Clone, Copy)]
struct Header {
    ty: u32,
    size: u32,
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], TxdError> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.data.len()).ok_or(TxdError::Truncated(what))?;
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u8(&mut self, w: &'static str) -> Result<u8, TxdError> {
        Ok(self.take(1, w)?[0])
    }
    fn u16(&mut self, w: &'static str) -> Result<u16, TxdError> {
        let b = self.take(2, w)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self, w: &'static str) -> Result<u32, TxdError> {
        let b = self.take(4, w)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn header(&mut self, w: &'static str) -> Result<Header, TxdError> {
        let ty = self.u32(w)?;
        let size = self.u32(w)?;
        let _version = self.u32(w)?;
        Ok(Header { ty, size })
    }
    fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }
}

fn cstr(bytes: &[u8]) -> String {
    let len = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..len]).into_owned()
}

/// Devuelve el cuerpo de cada chunk TextureNative de un TXD. `data` puede tener relleno al final.
fn txd_natives(data: &[u8]) -> Result<Vec<&[u8]>, TxdError> {
    let mut c = Cursor::new(data);
    let top = c.header("cabecera TXD")?;
    if top.ty != CHUNK_TEXDICT {
        return Err(TxdError::NotATxd(top.ty));
    }
    let body_len = (top.size as usize).min(c.remaining());
    let mut body = Cursor::new(c.take(body_len, "cuerpo TXD")?);

    let sh = body.header("struct del TXD")?;
    if sh.ty != CHUNK_STRUCT {
        return Err(TxdError::UnexpectedChunk { expected: CHUNK_STRUCT, found: sh.ty });
    }
    let sbody = body.take((sh.size as usize).min(body.remaining()), "struct del TXD")?;
    let mut sc = Cursor::new(sbody);
    let declared = sc.u16("nº de texturas")? as usize;

    let mut out = Vec::with_capacity(declared.min(4096));
    while body.remaining() >= 12 {
        let h = body.header("chunk hijo")?;
        let len = (h.size as usize).min(body.remaining());
        let child = body.take(len, "chunk hijo")?;
        if h.ty == CHUNK_TEXTURE_NATIVE {
            out.push(child);
        }
        if out.len() >= declared && h.ty == CHUNK_EXTENSION {
            break;
        }
    }
    Ok(out)
}

/// Lee los metadatos de todas las texturas de un TXD.
pub fn parse_txd(data: &[u8]) -> Result<Vec<TexInfo>, TxdError> {
    txd_natives(data)?.into_iter().map(|c| parse_texture_native(c).map(|n| n.0)).collect()
}

/// Textura decodificada a RGBA8 (solo el mip de máxima resolución).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedTexture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Busca la textura `name` (sin distinguir mayúsculas) en el TXD y la decodifica a RGBA8.
/// `Ok(None)` si el TXD no contiene esa textura.
pub fn decode_texture(data: &[u8], name: &str) -> Result<Option<DecodedTexture>, TxdError> {
    for child in txd_natives(data)? {
        let (info, palette, mip0) = parse_texture_native(child)?;
        if info.name.eq_ignore_ascii_case(name) {
            return decode_native(&info, palette, mip0).map(Some);
        }
    }
    Ok(None)
}

fn decode_native(info: &TexInfo, palette: &[u8], mip0: &[u8]) -> Result<DecodedTexture, TxdError> {
    let (w, h) = (info.width as usize, info.height as usize);
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return Err(TxdError::Truncated("dimensiones de textura"));
    }
    let n = w * h;
    let need = |bytes: usize| if mip0.len() >= bytes { Ok(()) } else { Err(TxdError::Truncated("datos de píxeles")) };
    let fmt = info.format_name();
    let rgba: Vec<u8> = match fmt.as_str() {
        "DXT1" | "DXT3" | "DXT5" => {
            let kind = match fmt.as_str() {
                "DXT1" => crate::pixels::Dxt::D1,
                "DXT3" => crate::pixels::Dxt::D3,
                _ => crate::pixels::Dxt::D5,
            };
            crate::pixels::decode_dxt(kind, w, h, mip0).ok_or(TxdError::Truncated("bloques DXT"))?
        }
        "8888" => {
            need(n * 4)?;
            mip0.chunks_exact(4).take(n).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
        }
        "888" => {
            // Algunos TXD guardan 888 con 4 bytes por píxel y otros con 3: se deduce del tamaño.
            if mip0.len() >= n * 4 {
                mip0.chunks_exact(4).take(n).flat_map(|p| [p[2], p[1], p[0], 255]).collect()
            } else {
                need(n * 3)?;
                mip0.chunks_exact(3).take(n).flat_map(|p| [p[2], p[1], p[0], 255]).collect()
            }
        }
        "565" | "1555" | "4444" | "555" => {
            need(n * 2)?;
            let f = fmt.as_str();
            mip0.chunks_exact(2).take(n).flat_map(|p| crate::pixels::expand16(f, u16::from_le_bytes([p[0], p[1]]))).collect()
        }
        "PAL8" => {
            need(n)?;
            if palette.len() < 1024 {
                return Err(TxdError::Truncated("paleta"));
            }
            mip0[..n].iter().flat_map(|&i| {
                let q = &palette[i as usize * 4..i as usize * 4 + 4];
                [q[0], q[1], q[2], q[3]]
            }).collect()
        }
        _ => return Err(TxdError::UnsupportedPlatform(0xF000_0000 | (info.raster_format & 0xFFFF))),
    };
    Ok(DecodedTexture { width: w as u32, height: h as u32, rgba })
}

fn parse_texture_native(body: &[u8]) -> Result<(TexInfo, &[u8], &[u8]), TxdError> {
    let mut c = Cursor::new(body);
    let sh = c.header("struct de textura")?;
    if sh.ty != CHUNK_STRUCT {
        return Err(TxdError::UnexpectedChunk { expected: CHUNK_STRUCT, found: sh.ty });
    }
    let sdata = c.take((sh.size as usize).min(c.remaining()), "struct de textura")?;
    let mut s = Cursor::new(sdata);

    let platform = s.u32("plataforma")?;
    if platform != PLATFORM_D3D8 && platform != PLATFORM_D3D9 {
        return Err(TxdError::UnsupportedPlatform(platform));
    }
    let _filter = s.u32("filtro")?;
    let name = cstr(s.take(32, "nombre")?);
    let mask = cstr(s.take(32, "máscara")?);
    let raster_format = s.u32("formato raster")?;
    let d3d_format = s.u32("formato D3D")?;
    let width = s.u16("ancho")?;
    let height = s.u16("alto")?;
    let depth = s.u8("profundidad")?;
    let mip_levels = s.u8("nº de mips")?;
    let _raster_type = s.u8("tipo raster")?;
    let flags = s.u8("flags")?;

    let palette_bytes = if raster_format & RASTER_PAL8 != 0 {
        1024
    } else if raster_format & RASTER_PAL4 != 0 {
        128
    } else {
        0
    };
    let mut palette: &[u8] = &[];
    let mut consistent = match s.take(palette_bytes, "paleta") {
        Ok(p) => {
            palette = p;
            true
        }
        Err(_) => false,
    };
    let mut mip0: &[u8] = &[];

    let mut data_bytes = 0u64;
    let mut first_mip_bytes = 0u32;
    if consistent {
        for i in 0..mip_levels {
            match s.u32("tamaño de mip") {
                Ok(size) if (size as usize) <= s.remaining() => {
                    if i == 0 {
                        first_mip_bytes = size;
                    }
                    data_bytes += size as u64;
                    if let Ok(m) = s.take(size as usize, "datos de mip") {
                        if i == 0 {
                            mip0 = m;
                        }
                    }
                }
                _ => {
                    consistent = false;
                    break;
                }
            }
        }
    }

    let info = TexInfo {
        name,
        mask,
        platform,
        raster_format,
        d3d_format,
        width,
        height,
        depth,
        mip_levels,
        flags,
        data_bytes,
        first_mip_bytes,
        data_consistent: consistent,
    };
    Ok((info, palette, mip0))
}

#[cfg(test)]
pub(crate) mod test_util {
    use super::*;

    pub fn chunk(ty: u32, body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&ty.to_le_bytes());
        v.extend_from_slice(&(body.len() as u32).to_le_bytes());
        v.extend_from_slice(&0x1803FFFFu32.to_le_bytes());
        v.extend_from_slice(body);
        v
    }

    pub struct Tex<'a> {
        pub name: &'a str,
        pub platform: u32,
        pub raster: u32,
        pub d3d: u32,
        pub w: u16,
        pub h: u16,
        pub depth: u8,
        pub mips: u8,
        pub flags: u8,
        pub palette: usize,
        pub mip_size: u32,
    }

    pub fn dxt1(name: &str, w: u16, h: u16, mips: u8) -> Tex<'_> {
        Tex { name, platform: PLATFORM_D3D9, raster: 0x0200 | 0x8000, d3d: u32::from_le_bytes(*b"DXT1"), w, h, depth: 16, mips, flags: 8, palette: 0, mip_size: (w as u32 / 4) * (h as u32 / 4) * 8 }
    }

    pub fn texture_native(t: &Tex) -> Vec<u8> {
        let mut s = Vec::new();
        s.extend_from_slice(&t.platform.to_le_bytes());
        s.extend_from_slice(&0x1106u32.to_le_bytes());
        let mut n = [0u8; 32];
        n[..t.name.len()].copy_from_slice(t.name.as_bytes());
        s.extend_from_slice(&n);
        s.extend_from_slice(&[0u8; 32]);
        s.extend_from_slice(&t.raster.to_le_bytes());
        s.extend_from_slice(&t.d3d.to_le_bytes());
        s.extend_from_slice(&t.w.to_le_bytes());
        s.extend_from_slice(&t.h.to_le_bytes());
        s.extend_from_slice(&[t.depth, t.mips, 4, t.flags]);
        s.extend(std::iter::repeat(7u8).take(t.palette));
        for _ in 0..t.mips {
            s.extend_from_slice(&t.mip_size.to_le_bytes());
            s.extend(std::iter::repeat(1u8).take(t.mip_size as usize));
        }
        let mut body = chunk(CHUNK_STRUCT, &s);
        body.extend(chunk(CHUNK_EXTENSION, &[]));
        chunk(CHUNK_TEXTURE_NATIVE, &body)
    }

    pub fn txd(textures: &[Tex]) -> Vec<u8> {
        let mut st = Vec::new();
        st.extend_from_slice(&(textures.len() as u16).to_le_bytes());
        st.extend_from_slice(&9u16.to_le_bytes());
        let mut body = chunk(CHUNK_STRUCT, &st);
        for t in textures {
            body.extend(texture_native(t));
        }
        body.extend(chunk(CHUNK_EXTENSION, &[]));
        chunk(CHUNK_TEXDICT, &body)
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::*;
    use super::*;

    #[test]
    fn parses_dxt1_texture_with_mips() {
        let data = txd(&[dxt1("grass", 64, 64, 3)]);
        let t = parse_txd(&data).unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].name, "grass");
        assert_eq!((t[0].width, t[0].height, t[0].mip_levels), (64, 64, 3));
        assert_eq!(t[0].format_name(), "DXT1");
        assert!(t[0].is_compressed());
        assert_eq!(t[0].first_mip_bytes, 16 * 16 * 8);
        assert_eq!(t[0].data_bytes, 3 * 16 * 16 * 8);
        assert!(t[0].data_consistent);
    }

    #[test]
    fn parses_several_textures_and_ignores_trailing_padding() {
        let mut data = txd(&[dxt1("a", 16, 16, 1), dxt1("b", 32, 32, 2)]);
        data.extend(std::iter::repeat(0).take(2048));
        let t = parse_txd(&data).unwrap();
        assert_eq!(t.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn palette_and_raw_formats_are_named() {
        let pal = Tex { name: "p", platform: PLATFORM_D3D8, raster: 0x0500 | 0x2000, d3d: 1, w: 8, h: 8, depth: 8, mips: 1, flags: 0, palette: 1024, mip_size: 64 };
        let raw = Tex { name: "r", platform: PLATFORM_D3D9, raster: 0x0500, d3d: 21, w: 4, h: 4, depth: 32, mips: 1, flags: 0, palette: 0, mip_size: 64 };
        let d8 = Tex { name: "d", platform: PLATFORM_D3D8, raster: 0x0200, d3d: 1, w: 8, h: 8, depth: 16, mips: 1, flags: 3, palette: 0, mip_size: 64 };
        let t = parse_txd(&txd(&[pal, raw, d8])).unwrap();
        assert_eq!(t[0].format_name(), "PAL8");
        assert!(t[0].data_consistent);
        assert_eq!(t[1].format_name(), "8888");
        assert_eq!(t[2].format_name(), "DXT3");
    }

    #[test]
    fn rejects_non_txd_and_bad_platform() {
        assert_eq!(parse_txd(&chunk(0x10, &[])).unwrap_err(), TxdError::NotATxd(0x10));
        let ps2 = Tex { name: "x", platform: 0x0032_5350, raster: 0, d3d: 0, w: 4, h: 4, depth: 8, mips: 1, flags: 0, palette: 0, mip_size: 4 };
        assert_eq!(parse_txd(&txd(&[ps2])).unwrap_err(), TxdError::UnsupportedPlatform(0x0032_5350));
    }

    #[test]
    fn inconsistent_mip_sizes_are_flagged_not_fatal() {
        let mut data = txd(&[dxt1("a", 64, 64, 2)]);
        // Corta los últimos bytes de datos: el chunk declara más de lo que hay.
        data.truncate(data.len() - 500);
        match parse_txd(&data) {
            Ok(t) => assert!(t.is_empty() || !t[0].data_consistent),
            Err(_) => {}
        }
    }

    #[test]
    fn no_prefix_of_a_valid_file_panics() {
        let data = txd(&[dxt1("a", 32, 32, 3), dxt1("b", 16, 16, 1)]);
        for n in 0..data.len() {
            let _ = parse_txd(&data[..n]);
        }
    }

    #[test]
    fn random_garbage_never_panics() {
        let mut x: u32 = 12345;
        for len in [0usize, 1, 11, 12, 13, 100, 1000] {
            let buf: Vec<u8> = (0..len).map(|_| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 24) as u8 }).collect();
            let _ = parse_txd(&buf);
            let mut with_header = chunk(CHUNK_TEXDICT, &buf);
            let _ = parse_txd(&with_header);
            with_header.truncate(with_header.len() / 2);
            let _ = parse_txd(&with_header);
        }
    }
}

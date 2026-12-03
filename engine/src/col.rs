//! Lector de colisiones de GTA San Andreas (archivos COL: COLL/COL1, COL2 y COL3 con varios modelos cada uno).
//!
//! Un archivo COL es una sucesión de entradas: magia de 4 bytes ("COLL", "COL2", "COL3"), tamaño (u32, sin
//! contar estos 8 bytes), nombre (22 bytes), id de modelo (u16) y los datos. Las colisiones de un objeto del
//! mapa se encuentran por el nombre de su modelo. Lectura acotada: un archivo dañado da error, nunca pánico.
//!
//! OJO: el diseño interno de COL2/COL3 (cabecera de 36/48 bytes, offsets relativos al byte 4 de la entrada,
//! vértices i16 / 128, sin contador de vértices) está escrito de memoria y solo está probado con datos
//! sintéticos; el informe en pantalla con archivos reales dirá si es correcto.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColError {
    Truncated(&'static str),
    BadMagic,
    Malformed(&'static str),
    TooBig(&'static str),
}

impl fmt::Display for ColError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ColError::Truncated(w) => write!(f, "datos truncados ({w})"),
            ColError::BadMagic => write!(f, "no es una entrada COL"),
            ColError::Malformed(w) => write!(f, "estructura invalida ({w})"),
            ColError::TooBig(w) => write!(f, "valor absurdo ({w})"),
        }
    }
}

impl std::error::Error for ColError {}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ColModel {
    pub name: String,
    /// 1, 2 o 3.
    pub version: u8,
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub boxes: Vec<([f32; 3], [f32; 3])>,
    pub spheres: Vec<([f32; 3], f32)>,
}

const MAX_ITEMS: usize = 200_000;
const NAME_AT: usize = 8;
const BOUNDS_AT: usize = 32;
const BODY_AT: usize = 72;

/// Radio de la esfera envolvente de una entrada COL (empieza en la magia). Los límites ocupan 40 bytes desde el byte 32
/// y su orden depende de la versión que se haya usado al exportar, así que se prueban los dos órdenes posibles
/// (radio, centro, mín, máx) y (mín, máx, centro, radio) y se elige el que cuadra con la caja.
pub fn bound_radius(entry: &[u8]) -> Option<f32> {
    let f = |at: usize| entry.get(at..at + 4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let v = |at: usize| Some([f(at)?, f(at + 4)?, f(at + 8)?]);
    let diag = |a: [f32; 3], b: [f32; 3]| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt() * 0.5;
    let ok = |r: f32| r.is_finite() && r > 0.0;
    let mismatch = |r: f32, d: f32| if ok(r) && d > 0.0 { (r - d).abs() / d.max(r) } else { f32::MAX };
    let a = f(32).map(|r| (r, mismatch(r, diag(v(48).unwrap_or([0.0; 3]), v(60).unwrap_or([0.0; 3])))));
    let b = f(68).map(|r| (r, mismatch(r, diag(v(32).unwrap_or([0.0; 3]), v(44).unwrap_or([0.0; 3])))));
    let best = match (a, b) {
        (Some(a), Some(b)) => if b.1 < a.1 { b } else { a },
        (Some(a), None) => a,
        (None, Some(b)) => b,
        _ => return None,
    };
    (ok(best.0) && best.1 < 0.9).then_some(best.0)
}

/// Ubicación de una entrada dentro de un archivo COL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColEntry {
    pub name: String,
    pub start: usize,
    pub len: usize,
}

/// Recorre las entradas de un archivo COL (solo cabeceras). Se detiene en el primer dato que no encaja.
pub fn index_col_file(data: &[u8]) -> Vec<ColEntry> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while p + 32 <= data.len() {
        if !is_magic(&data[p..p + 4]) {
            break;
        }
        let size = u32::from_le_bytes([data[p + 4], data[p + 5], data[p + 6], data[p + 7]]) as usize;
        let Some(len) = size.checked_add(8) else { break };
        if len < 32 || p + len > data.len() {
            break;
        }
        let raw = &data[p + NAME_AT..p + NAME_AT + 22];
        let end = raw.iter().position(|&b| b == 0).unwrap_or(22);
        out.push(ColEntry { name: String::from_utf8_lossy(&raw[..end]).into_owned(), start: p, len });
        p += len;
    }
    out
}

fn is_magic(b: &[u8]) -> bool {
    matches!(b, b"COLL" | b"COL2" | b"COL3" | b"COL4")
}

struct Rd<'a> {
    d: &'a [u8],
}

impl<'a> Rd<'a> {
    fn bytes(&self, at: usize, n: usize, what: &'static str) -> Result<&'a [u8], ColError> {
        let end = at.checked_add(n).ok_or(ColError::Truncated(what))?;
        self.d.get(at..end).ok_or(ColError::Truncated(what))
    }
    fn u16(&self, at: usize, w: &'static str) -> Result<u16, ColError> {
        let b = self.bytes(at, 2, w)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&self, at: usize, w: &'static str) -> Result<u32, ColError> {
        let b = self.bytes(at, 4, w)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f32(&self, at: usize, w: &'static str) -> Result<f32, ColError> {
        Ok(f32::from_bits(self.u32(at, w)?))
    }
    fn v3(&self, at: usize, w: &'static str) -> Result<[f32; 3], ColError> {
        Ok([self.f32(at, w)?, self.f32(at + 4, w)?, self.f32(at + 8, w)?])
    }
}

/// Lee una entrada COL completa. `entry` empieza en la magia y llega hasta el final de la entrada.
pub fn parse_col_entry(entry: &[u8]) -> Result<ColModel, ColError> {
    let r = Rd { d: entry };
    let magic = r.bytes(0, 4, "magia")?;
    if !is_magic(magic) {
        return Err(ColError::BadMagic);
    }
    let raw = r.bytes(NAME_AT, 22, "nombre")?;
    let end = raw.iter().position(|&b| b == 0).unwrap_or(22);
    let name = String::from_utf8_lossy(&raw[..end]).into_owned();
    let _ = r.v3(BOUNDS_AT + 4, "limites")?; // el centro de la esfera: lectura de comprobación
    match magic {
        b"COLL" => parse_col1(&r, name),
        b"COL2" | b"COL3" => parse_col23(&r, name, if magic == b"COL3" { 3 } else { 2 }),
        _ => Err(ColError::Malformed("COL4 no soportado")),
    }
}

fn parse_col1(r: &Rd, name: String) -> Result<ColModel, ColError> {
    let mut m = ColModel { name, version: 1, ..Default::default() };
    let mut p = BODY_AT;
    let n = r.u32(p, "esferas")? as usize;
    p += 4;
    if n > MAX_ITEMS {
        return Err(ColError::TooBig("esferas"));
    }
    for _ in 0..n {
        m.spheres.push((r.v3(p, "esfera")?, r.f32(p + 12, "esfera")?));
        p += 20;
    }
    let unknown = r.u32(p, "bloque desconocido")? as usize;
    p += 4;
    if unknown != 0 {
        return Err(ColError::Malformed("COL1 con bloque desconocido no vacio"));
    }
    let n = r.u32(p, "cajas")? as usize;
    p += 4;
    if n > MAX_ITEMS {
        return Err(ColError::TooBig("cajas"));
    }
    for _ in 0..n {
        m.boxes.push((r.v3(p, "caja")?, r.v3(p + 12, "caja")?));
        p += 28;
    }
    let nv = r.u32(p, "vertices")? as usize;
    p += 4;
    if nv > MAX_ITEMS {
        return Err(ColError::TooBig("vertices"));
    }
    for _ in 0..nv {
        m.vertices.push(r.v3(p, "vertice")?);
        p += 12;
    }
    let nf = r.u32(p, "caras")? as usize;
    p += 4;
    if nf > MAX_ITEMS {
        return Err(ColError::TooBig("caras"));
    }
    for _ in 0..nf {
        let t = [r.u32(p, "cara")?, r.u32(p + 4, "cara")?, r.u32(p + 8, "cara")?];
        if t.iter().any(|&i| i as usize >= nv) {
            return Err(ColError::Malformed("indice de cara fuera de rango"));
        }
        m.triangles.push(t);
        p += 16;
    }
    Ok(m)
}

fn parse_col23(r: &Rd, name: String, version: u8) -> Result<ColModel, ColError> {
    let mut m = ColModel { name, version, ..Default::default() };
    let h = BODY_AT;
    let n_spheres = r.u16(h, "cabecera")? as usize;
    let n_boxes = r.u16(h + 2, "cabecera")? as usize;
    let n_faces = r.u16(h + 4, "cabecera")? as usize;
    let off = |k: usize| -> Result<usize, ColError> { Ok(r.u32(h + 12 + 4 * k, "offsets")? as usize) };
    let (o_spheres, o_boxes, _o_lines, o_verts, o_faces) = (off(0)?, off(1)?, off(2)?, off(3)?, off(4)?);
    let header_len = if version == 3 { 48 } else { 36 };

    // Los offsets son relativos al byte 4 de la entrada; si así no cuadran, se prueba desde el byte 0.
    let fits = |origin: usize| -> bool {
        let ok = |o: usize, n: usize, sz: usize| n == 0 || (o != 0 && origin + o >= h + header_len && origin + o + n * sz <= r.d.len());
        ok(o_spheres, n_spheres, 20) && ok(o_boxes, n_boxes, 28) && ok(o_faces, n_faces, 8)
    };
    let origin = if fits(4) {
        4
    } else if fits(0) {
        0
    } else {
        return Err(ColError::Malformed("offsets fuera de la entrada"));
    };

    for k in 0..n_spheres {
        let p = origin + o_spheres + k * 20;
        m.spheres.push((r.v3(p, "esfera")?, r.f32(p + 12, "esfera")?));
    }
    for k in 0..n_boxes {
        let p = origin + o_boxes + k * 28;
        m.boxes.push((r.v3(p, "caja")?, r.v3(p + 12, "caja")?));
    }
    let mut max_index = 0usize;
    for k in 0..n_faces {
        let p = origin + o_faces + k * 8;
        let t = [r.u16(p, "cara")? as u32, r.u16(p + 2, "cara")? as u32, r.u16(p + 4, "cara")? as u32];
        max_index = max_index.max(t.iter().copied().max().unwrap_or(0) as usize);
        m.triangles.push(t);
    }
    if n_faces > 0 {
        // COL2/3 no guardan el nº de vértices: es el mayor índice usado + 1. Son i16 con escala 1/128.
        let nv = max_index + 1;
        let base = origin + o_verts;
        if o_verts == 0 || base + nv * 6 > r.d.len() {
            return Err(ColError::Malformed("vertices fuera de la entrada"));
        }
        for k in 0..nv {
            let p = base + k * 6;
            let c = |i: usize| -> Result<f32, ColError> { Ok(r.u16(p + 2 * i, "vertice")? as i16 as f32 / 128.0) };
            m.vertices.push([c(0)?, c(1)?, c(2)?]);
        }
    }
    Ok(m)
}

#[cfg(test)]
pub(crate) mod test_util {
    //! Constructores de entradas COL sintéticas (diseño supuesto, no datos del juego).

    fn header(magic: &[u8; 4], name: &str, body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(magic);
        v.extend_from_slice(&((24 + 40 + body.len()) as u32).to_le_bytes()); // 22 nombre + 2 id + 40 limites + cuerpo
        let mut n = name.as_bytes().to_vec();
        n.resize(22, 0);
        v.extend(n);
        v.extend_from_slice(&0u16.to_le_bytes());
        v.extend_from_slice(&[0u8; 40]);
        v.extend_from_slice(body);
        v
    }

    fn f(v: &mut Vec<u8>, xs: &[f32]) {
        for x in xs {
            v.extend_from_slice(&x.to_le_bytes());
        }
    }

    pub fn col1(name: &str, verts: &[[f32; 3]], faces: &[[u32; 3]], boxes: &[([f32; 3], [f32; 3])]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&0u32.to_le_bytes()); // esferas
        b.extend_from_slice(&0u32.to_le_bytes()); // desconocido
        b.extend_from_slice(&(boxes.len() as u32).to_le_bytes());
        for (lo, hi) in boxes {
            f(&mut b, lo);
            f(&mut b, hi);
            b.extend_from_slice(&[0u8; 4]);
        }
        b.extend_from_slice(&(verts.len() as u32).to_le_bytes());
        for v in verts {
            f(&mut b, v);
        }
        b.extend_from_slice(&(faces.len() as u32).to_le_bytes());
        for t in faces {
            for i in t {
                b.extend_from_slice(&i.to_le_bytes());
            }
            b.extend_from_slice(&[0u8; 4]);
        }
        header(b"COLL", name, &b)
    }

    /// COL2/COL3: cabecera de 36 / 48 bytes tras los límites; offsets relativos al byte 4 de la entrada.
    pub fn col23(version: u8, name: &str, verts: &[[f32; 3]], faces: &[[u16; 3]], boxes: &[([f32; 3], [f32; 3])]) -> Vec<u8> {
        let header_len = if version == 3 { 48 } else { 36 };
        let data_start = 72 + header_len; // posición absoluta en la entrada
        let boxes_at = data_start;
        let verts_at = boxes_at + boxes.len() * 28;
        let faces_at = verts_at + verts.len() * 6;
        let rel = |abs: usize| (abs - 4) as u32;
        let mut h = Vec::new();
        h.extend_from_slice(&0u16.to_le_bytes()); // esferas
        h.extend_from_slice(&(boxes.len() as u16).to_le_bytes());
        h.extend_from_slice(&(faces.len() as u16).to_le_bytes());
        h.extend_from_slice(&[0u8, 0u8]); // líneas, relleno
        h.extend_from_slice(&0u32.to_le_bytes()); // flags
        for off in [0, rel(boxes_at), 0, rel(verts_at), rel(faces_at), 0] {
            h.extend_from_slice(&off.to_le_bytes());
        }
        if version == 3 {
            h.extend_from_slice(&[0u8; 12]);
        }
        assert_eq!(h.len(), header_len);
        let mut b = h;
        for (lo, hi) in boxes {
            f(&mut b, lo);
            f(&mut b, hi);
            b.extend_from_slice(&[0u8; 4]);
        }
        for v in verts {
            for c in v {
                b.extend_from_slice(&((c * 128.0).round() as i16).to_le_bytes());
            }
        }
        for t in faces {
            for i in t {
                b.extend_from_slice(&i.to_le_bytes());
            }
            b.extend_from_slice(&[0u8; 2]);
        }
        header(if version == 3 { b"COL3" } else { b"COL2" }, name, &b)
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::*;
    use super::*;

    const V: [[f32; 3]; 4] = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 2.5], [0.0, 10.0, 2.5]];

    #[test]
    fn parses_col1() {
        let e = col1("road_01", &V, &[[0, 1, 2], [0, 2, 3]], &[([0.0; 3], [1.0, 2.0, 3.0])]);
        let m = parse_col_entry(&e).unwrap();
        assert_eq!((m.name.as_str(), m.version), ("road_01", 1));
        assert_eq!(m.vertices, V.to_vec());
        assert_eq!(m.triangles, vec![[0, 1, 2], [0, 2, 3]]);
        assert_eq!(m.boxes, vec![([0.0; 3], [1.0, 2.0, 3.0])]);
    }

    #[test]
    fn parses_col2_and_col3_with_compressed_vertices() {
        for version in [2u8, 3] {
            let e = col23(version, "bridge", &V, &[[0, 1, 2], [0, 2, 3]], &[([-1.0, -1.0, 0.0], [1.0, 1.0, 4.0])]);
            let m = parse_col_entry(&e).unwrap();
            assert_eq!((m.name.as_str(), m.version), ("bridge", version));
            assert_eq!(m.vertices.len(), 4, "el nº de vértices sale del mayor índice usado");
            assert!((m.vertices[2][2] - 2.5).abs() < 1e-2 && (m.vertices[1][0] - 10.0).abs() < 1e-2);
            assert_eq!(m.triangles, vec![[0, 1, 2], [0, 2, 3]]);
            assert_eq!(m.boxes.len(), 1);
        }
    }

    #[test]
    fn indexes_multi_entry_files_and_skips_garbage_tail() {
        let mut file = col1("a_model", &V, &[[0, 1, 2]], &[]);
        file.extend(col23(3, "b_model", &V, &[[0, 1, 2]], &[]));
        file.extend_from_slice(&[0u8; 5]); // relleno al final
        let idx = index_col_file(&file);
        assert_eq!(idx.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["a_model", "b_model"]);
        assert_eq!(idx[0].start, 0);
        assert_eq!(idx[1].start, idx[0].len);
        let b = parse_col_entry(&file[idx[1].start..idx[1].start + idx[1].len]).unwrap();
        assert_eq!(b.name, "b_model");
    }

    #[test]
    fn rejects_bad_input_and_never_panics_on_truncation() {
        assert_eq!(parse_col_entry(b"XXXX").unwrap_err(), ColError::BadMagic.clone());
        assert!(parse_col_entry(&[]).is_err());
        for e in [col1("t", &V, &[[0, 1, 2]], &[]), col23(2, "t", &V, &[[0, 1, 2]], &[]), col23(3, "t", &V, &[[0, 1, 2]], &[])] {
            for cut in 0..e.len() {
                let _ = parse_col_entry(&e[..cut]);
                let _ = index_col_file(&e[..cut]);
            }
        }
        // índice de cara fuera de rango en COL1
        let bad = col1("bad", &V, &[[0, 1, 9]], &[]);
        assert!(matches!(parse_col_entry(&bad), Err(ColError::Malformed(_))));
    }

    #[test]
    fn bound_radius_is_read_in_either_layout() {
        let put = |buf: &mut Vec<u8>, at: usize, vals: &[f32]| {
            for (k, v) in vals.iter().enumerate() {
                buf[at + k * 4..at + k * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        };
        // Orden radio, centro, mín, máx: caja de 20 x 20 x 20 -> radio ~17.3.
        let mut a = vec![0u8; 80];
        put(&mut a, 32, &[17.3, 0.0, 0.0, 0.0, -10.0, -10.0, -10.0, 10.0, 10.0, 10.0]);
        assert!((bound_radius(&a).unwrap() - 17.3).abs() < 1e-3);
        // Orden mín, máx, centro, radio.
        let mut b = vec![0u8; 80];
        put(&mut b, 32, &[-10.0, -10.0, -10.0, 10.0, 10.0, 10.0, 0.0, 0.0, 0.0, 17.3]);
        assert!((bound_radius(&b).unwrap() - 17.3).abs() < 1e-3);
        assert!(bound_radius(&[0u8; 10]).is_none());
    }
}

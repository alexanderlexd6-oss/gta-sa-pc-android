//! Lector de modelos RenderWare (DFF) de GTA San Andreas PC.
//!
//! Lee la geometría (posiciones, normales, UV, colores, triángulos), los materiales con el nombre de
//! su textura y la lista de átomos (qué geometría usa qué frame). Todas las lecturas están acotadas:
//! un archivo corrupto devuelve error, nunca provoca pánico ni reservas de memoria absurdas.
//!
//! Estructura: Clump(0x10) { Struct: nº átomos; FrameList(0x0E){Struct: nº frames, ...};
//! GeometryList(0x1A){Struct: nº geometrías; Geometry(0x0F)*}; Atomic(0x14)*; Extension }.
//! Geometry { Struct: flags, nº triángulos, nº vértices, nº morph targets, [3 floats si versión < 0x34000],
//! colores, UV, triángulos (v2,v1,material,v3 como u16), morph targets (esfera, vértices, normales);
//! MaterialList(0x08){Struct: n + índices; Material(0x07)*}; Extension }.

use std::fmt;

pub const CHUNK_STRUCT: u32 = 0x01;
pub const CHUNK_STRING: u32 = 0x02;
pub const CHUNK_EXTENSION: u32 = 0x03;
pub const CHUNK_TEXTURE: u32 = 0x06;
pub const CHUNK_MATERIAL: u32 = 0x07;
pub const CHUNK_MATERIAL_LIST: u32 = 0x08;
pub const CHUNK_FRAME_LIST: u32 = 0x0E;
pub const CHUNK_GEOMETRY: u32 = 0x0F;
pub const CHUNK_CLUMP: u32 = 0x10;
pub const CHUNK_ATOMIC: u32 = 0x14;
pub const CHUNK_GEOMETRY_LIST: u32 = 0x1A;
pub const CHUNK_SKIN: u32 = 0x116;
pub const CHUNK_HANIM: u32 = 0x11E;
pub const CHUNK_FRAME_NAME: u32 = 0x253F2FE;

pub const FLAG_TEXTURED: u32 = 0x04;
pub const FLAG_PRELIT: u32 = 0x08;
pub const FLAG_NORMALS: u32 = 0x10;
pub const FLAG_TEXTURED2: u32 = 0x80;
pub const FLAG_NATIVE: u32 = 0x0100_0000;

const MAX_VERTICES: u32 = 100_000;
const MAX_TRIANGLES: u32 = 200_000;
const MAX_GEOMETRIES: u32 = 512;
const MAX_MATERIALS: u32 = 4096;
const MAX_MORPH_TARGETS: u32 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DffError {
    Truncated(&'static str),
    NotADff(u32),
    TooBig(&'static str),
    Unsupported(&'static str),
    Malformed(&'static str),
}

impl fmt::Display for DffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DffError::Truncated(w) => write!(f, "datos truncados ({w})"),
            DffError::NotADff(t) => write!(f, "no es un DFF (tipo de chunk {t:#x})"),
            DffError::TooBig(w) => write!(f, "valor absurdo ({w})"),
            DffError::Unsupported(w) => write!(f, "no soportado ({w})"),
            DffError::Malformed(w) => write!(f, "estructura invalida ({w})"),
        }
    }
}

impl std::error::Error for DffError {}

#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub color: [u8; 4],
    pub texture: Option<String>,
    pub mask: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Geometry {
    pub flags: u32,
    /// Esfera envolvente del primer morph target: x, y, z, radio.
    pub bounds: [f32; 4],
    pub positions: Vec<[f32; 3]>,
    /// Posiciones de los demás morph targets (el 0 está en `positions`). CJ los usa para el cuerpo gordo/musculoso.
    pub extra_targets: Vec<Vec<[f32; 3]>>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<Vec<[f32; 2]>>,
    pub colors: Vec<[u8; 4]>,
    pub triangles: Vec<[u16; 3]>,
    pub tri_material: Vec<u16>,
    pub materials: Vec<Material>,
    /// Datos de skinning (huesos que mueven cada vértice), si el modelo es animado.
    pub skin: Option<Skin>,
}

/// Plugin Skin: por vértice 4 huesos y 4 pesos, y la matriz inversa de cada hueso (4 filas x 4 columnas, como en el archivo).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Skin {
    pub num_bones: usize,
    pub indices: Vec<[u8; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub inverse: Vec<[f32; 16]>,
}

/// Un frame (hueso o nodo) del modelo: transformación local respecto al padre.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrameNode {
    pub parent: i32,
    /// Filas "derecha, arriba, adelante" de la matriz tal como están en el archivo.
    pub rot: [f32; 9],
    pub pos: [f32; 3],
    pub name: String,
    /// Id de hueso (HAnim) de este frame, si es un hueso.
    pub bone_id: Option<i32>,
    /// Si este frame es la raíz de una jerarquía HAnim: ids de hueso en el orden que usa el skinning.
    pub hierarchy: Vec<i32>,
}

impl Geometry {
    /// Triángulos con algún índice fuera del rango de vértices.
    pub fn bad_triangles(&self) -> usize {
        let n = self.positions.len();
        self.triangles.iter().filter(|t| t.iter().any(|&i| i as usize >= n)).count()
    }

    /// Triángulos con un id de material fuera de la lista de materiales.
    pub fn bad_material_ids(&self) -> usize {
        let n = self.materials.len();
        self.tri_material.iter().filter(|&&m| m as usize >= n).count()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Atomic {
    pub frame: u32,
    pub geometry: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dff {
    /// Versión RenderWare ya decodificada (p. ej. 0x36003 en San Andreas).
    pub version: u32,
    pub frames: u32,
    pub atomics: Vec<Atomic>,
    pub geometries: Vec<Geometry>,
    pub frame_nodes: Vec<FrameNode>,
}

/// Decodifica el "library stamp" de la cabecera de chunk a una versión legible (0x3xxxx).
pub fn decode_version(raw: u32) -> u32 {
    if raw & 0xFFFF_0000 == 0 {
        raw << 8
    } else {
        (((raw >> 14) & 0x3FF00) + 0x30000) | ((raw >> 16) & 0x3F)
    }
}

struct Chunk<'a> {
    ty: u32,
    version: u32,
    body: &'a [u8],
}

struct Cur<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Cur<'a> {
    fn new(d: &'a [u8]) -> Self {
        Self { d, p: 0 }
    }
    fn left(&self) -> usize {
        self.d.len() - self.p
    }
    fn take(&mut self, n: usize, what: &'static str) -> Result<&'a [u8], DffError> {
        let end = self.p.checked_add(n).filter(|&e| e <= self.d.len()).ok_or(DffError::Truncated(what))?;
        let s = &self.d[self.p..end];
        self.p = end;
        Ok(s)
    }
    fn u32(&mut self, w: &'static str) -> Result<u32, DffError> {
        let b = self.take(4, w)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f32s<const N: usize>(&mut self, w: &'static str) -> Result<[f32; N], DffError> {
        let b = self.take(4 * N, w)?;
        Ok(f32s_from(b))
    }
    fn chunk(&mut self) -> Result<Chunk<'a>, DffError> {
        let ty = self.u32("cabecera de chunk")?;
        let size = self.u32("cabecera de chunk")? as usize;
        let ver = self.u32("cabecera de chunk")?;
        let body = self.take(size, "cuerpo de chunk")?;
        Ok(Chunk { ty, version: decode_version(ver), body })
    }
}

fn f32s_from<const N: usize>(b: &[u8]) -> [f32; N] {
    let mut out = [0f32; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = f32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
    }
    out
}

fn chunks(body: &[u8]) -> impl Iterator<Item = Result<Chunk<'_>, DffError>> {
    let mut c = Cur::new(body);
    std::iter::from_fn(move || if c.left() == 0 { None } else { Some(c.chunk()) })
}

fn read_string(body: &[u8]) -> String {
    let end = body.iter().position(|&b| b == 0).unwrap_or(body.len());
    String::from_utf8_lossy(&body[..end]).into_owned()
}

/// Lee un modelo DFF completo.
pub fn parse_dff(data: &[u8]) -> Result<Dff, DffError> {
    let mut top = Cur::new(data);
    let clump = top.chunk()?;
    if clump.ty != CHUNK_CLUMP {
        return Err(DffError::NotADff(clump.ty));
    }
    let mut dff = Dff { version: clump.version, ..Default::default() };
    for ch in chunks(clump.body) {
        let ch = ch?;
        match ch.ty {
            CHUNK_FRAME_LIST => {
                dff.frames = parse_frame_count(ch.body)?;
                dff.frame_nodes = parse_frame_nodes(ch.body).unwrap_or_default();
            }
            CHUNK_GEOMETRY_LIST => dff.geometries = parse_geometry_list(ch.body)?,
            CHUNK_ATOMIC => dff.atomics.push(parse_atomic(ch.body)?),
            _ => {}
        }
    }
    if dff.geometries.is_empty() {
        return Err(DffError::Malformed("sin geometrias"));
    }
    Ok(dff)
}

fn first_struct(body: &[u8]) -> Result<&[u8], DffError> {
    let mut c = Cur::new(body);
    let s = c.chunk()?;
    if s.ty != CHUNK_STRUCT {
        return Err(DffError::Malformed("falta el chunk Struct"));
    }
    Ok(s.body)
}

fn parse_frame_count(body: &[u8]) -> Result<u32, DffError> {
    Cur::new(first_struct(body)?).u32("numero de frames")
}

/// Lee los frames de la lista de frames: matrices locales, padres, nombres y datos HAnim. `None` si no encaja.
fn parse_frame_nodes(body: &[u8]) -> Option<Vec<FrameNode>> {
    let mut it = chunks(body);
    let head = it.next()?.ok()?;
    if head.ty != CHUNK_STRUCT {
        return None;
    }
    let n = u32::from_le_bytes(head.body.get(0..4)?.try_into().ok()?) as usize;
    if n > 1024 || head.body.len() < 4 + n * 56 {
        return None;
    }
    let mut frames = Vec::with_capacity(n);
    for i in 0..n {
        let b = &head.body[4 + i * 56..4 + (i + 1) * 56];
        let f = f32s_from::<12>(&b[..48]);
        let parent = i32::from_le_bytes(b[48..52].try_into().ok()?);
        let mut rot = [0f32; 9];
        rot.copy_from_slice(&f[..9]);
        frames.push(FrameNode { parent, rot, pos: [f[9], f[10], f[11]], ..Default::default() });
    }
    // Después del Struct viene una Extension por frame, en orden.
    for (i, ext) in it.filter_map(|x| x.ok()).filter(|x| x.ty == CHUNK_EXTENSION).enumerate() {
        let Some(fr) = frames.get_mut(i) else { break };
        for ch in chunks(ext.body).filter_map(|x| x.ok()) {
            match ch.ty {
                CHUNK_FRAME_NAME => fr.name = read_string(ch.body),
                CHUNK_HANIM => {
                    let id = ch.body.get(4..8).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                    fr.bone_id = id.filter(|v| *v >= 0);
                    let count = ch.body.get(8..12).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0) as usize;
                    // version, id, nº de nodos, [flags, tamaño de keyframe, (id, índice, flags) x nodos]
                    if count > 0 && count <= 256 {
                        for k in 0..count {
                            let at = 20 + k * 12;
                            if let Some(b) = ch.body.get(at..at + 4) {
                                fr.hierarchy.push(i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Some(frames)
}

/// Plugin Skin: nº de huesos, huesos usados, índices y pesos por vértice, matrices inversas.
fn parse_skin(b: &[u8], nverts: usize) -> Option<Skin> {
    let num_bones = *b.first()? as usize;
    let used = *b.get(1)? as usize;
    let mut p = 4 + used;
    let vi = b.get(p..p + nverts * 4)?;
    p += nverts * 4;
    let vw = b.get(p..p + nverts * 16)?;
    p += nverts * 16;
    let mb = b.get(p..p + num_bones * 64)?;
    let indices = vi.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
    let weights = vw.chunks_exact(16).map(f32s_from::<4>).collect();
    let inverse = mb.chunks_exact(64).map(f32s_from::<16>).collect();
    Some(Skin { num_bones, indices, weights, inverse })
}

fn parse_atomic(body: &[u8]) -> Result<Atomic, DffError> {
    let mut c = Cur::new(first_struct(body)?);
    let frame = c.u32("atomo")?;
    let geometry = c.u32("atomo")?;
    Ok(Atomic { frame, geometry })
}

fn parse_geometry_list(body: &[u8]) -> Result<Vec<Geometry>, DffError> {
    let mut it = chunks(body);
    let head = it.next().ok_or(DffError::Truncated("lista de geometrias"))??;
    if head.ty != CHUNK_STRUCT {
        return Err(DffError::Malformed("lista de geometrias sin Struct"));
    }
    let n = Cur::new(head.body).u32("numero de geometrias")?;
    if n > MAX_GEOMETRIES {
        return Err(DffError::TooBig("numero de geometrias"));
    }
    let mut out = Vec::with_capacity(n as usize);
    for ch in it {
        let ch = ch?;
        if ch.ty == CHUNK_GEOMETRY {
            out.push(parse_geometry(ch.body, ch.version)?);
        }
    }
    if out.len() != n as usize {
        return Err(DffError::Malformed("el numero de geometrias no cuadra"));
    }
    Ok(out)
}

fn parse_geometry(body: &[u8], version: u32) -> Result<Geometry, DffError> {
    let mut it = chunks(body);
    let head = it.next().ok_or(DffError::Truncated("geometria"))??;
    if head.ty != CHUNK_STRUCT {
        return Err(DffError::Malformed("geometria sin Struct"));
    }
    let mut g = parse_geometry_struct(head.body, version)?;
    for ch in it {
        let ch = ch?;
        if ch.ty == CHUNK_MATERIAL_LIST {
            g.materials = parse_material_list(ch.body)?;
        } else if ch.ty == CHUNK_EXTENSION {
            // Un skin ilegible no invalida la geometría: simplemente no se anima.
            g.skin = chunks(ch.body).filter_map(|x| x.ok()).find(|x| x.ty == CHUNK_SKIN).and_then(|x| parse_skin(x.body, g.positions.len()));
        }
    }
    Ok(g)
}

fn parse_geometry_struct(body: &[u8], version: u32) -> Result<Geometry, DffError> {
    let mut c = Cur::new(body);
    let flags = c.u32("flags de geometria")?;
    let num_tri = c.u32("triangulos")?;
    let num_vert = c.u32("vertices")?;
    let morphs = c.u32("morph targets")?;
    if num_vert > MAX_VERTICES {
        return Err(DffError::TooBig("vertices"));
    }
    if num_tri > MAX_TRIANGLES {
        return Err(DffError::TooBig("triangulos"));
    }
    if morphs == 0 || morphs > MAX_MORPH_TARGETS {
        return Err(DffError::TooBig("morph targets"));
    }
    if flags & FLAG_NATIVE != 0 {
        return Err(DffError::Unsupported("geometria nativa de consola"));
    }
    if version < 0x34000 {
        c.take(12, "propiedades de superficie")?;
    }
    let nv = num_vert as usize;
    let nt = num_tri as usize;

    let mut uv_sets = ((flags >> 16) & 0xFF) as usize;
    if uv_sets == 0 {
        uv_sets = if flags & FLAG_TEXTURED2 != 0 {
            2
        } else if flags & FLAG_TEXTURED != 0 {
            1
        } else {
            0
        };
    }

    let mut g = Geometry { flags, ..Default::default() };

    if flags & FLAG_PRELIT != 0 {
        let b = c.take(nv * 4, "colores de vertice")?;
        g.colors = b.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
    }
    for _ in 0..uv_sets {
        let b = c.take(nv * 8, "coordenadas UV")?;
        g.uvs.push(b.chunks_exact(8).map(|p| f32s_from::<2>(p)).collect());
    }
    let b = c.take(nt * 8, "triangulos")?;
    for p in b.chunks_exact(8) {
        let v2 = u16::from_le_bytes([p[0], p[1]]);
        let v1 = u16::from_le_bytes([p[2], p[3]]);
        let m = u16::from_le_bytes([p[4], p[5]]);
        let v3 = u16::from_le_bytes([p[6], p[7]]);
        g.triangles.push([v1, v2, v3]);
        g.tri_material.push(m);
    }
    for i in 0..morphs {
        let bounds = c.f32s::<4>("esfera envolvente")?;
        let has_vertices = c.u32("morph target")? != 0;
        let has_normals = c.u32("morph target")? != 0;
        let mut verts = Vec::new();
        let mut norms = Vec::new();
        if has_vertices {
            let b = c.take(nv * 12, "posiciones")?;
            verts = b.chunks_exact(12).map(|p| f32s_from::<3>(p)).collect();
        }
        if has_normals {
            let b = c.take(nv * 12, "normales")?;
            norms = b.chunks_exact(12).map(|p| f32s_from::<3>(p)).collect();
        }
        if i == 0 {
            g.bounds = bounds;
            g.positions = verts;
            g.normals = norms;
        } else if verts.len() == nv {
            g.extra_targets.push(verts);
        }
    }
    if g.positions.len() != nv {
        return Err(DffError::Malformed("la geometria no trae posiciones"));
    }
    Ok(g)
}

fn parse_material_list(body: &[u8]) -> Result<Vec<Material>, DffError> {
    let mut it = chunks(body);
    let head = it.next().ok_or(DffError::Truncated("lista de materiales"))??;
    if head.ty != CHUNK_STRUCT {
        return Err(DffError::Malformed("lista de materiales sin Struct"));
    }
    let mut c = Cur::new(head.body);
    let n = c.u32("numero de materiales")?;
    if n > MAX_MATERIALS {
        return Err(DffError::TooBig("materiales"));
    }
    let mut indices = Vec::with_capacity(n as usize);
    for _ in 0..n {
        indices.push(c.u32("indice de material")? as i32);
    }
    let mut parsed = Vec::new();
    for ch in it {
        let ch = ch?;
        if ch.ty == CHUNK_MATERIAL {
            parsed.push(parse_material(ch.body, ch.version)?);
        }
    }
    let mut out: Vec<Material> = Vec::with_capacity(n as usize);
    let mut next = 0usize;
    for idx in indices {
        if idx < 0 {
            let m = parsed.get(next).cloned().ok_or(DffError::Malformed("faltan materiales"))?;
            next += 1;
            out.push(m);
        } else {
            let m = out.get(idx as usize).cloned().ok_or(DffError::Malformed("material compartido invalido"))?;
            out.push(m);
        }
    }
    Ok(out)
}

fn parse_material(body: &[u8], _version: u32) -> Result<Material, DffError> {
    let mut it = chunks(body);
    let head = it.next().ok_or(DffError::Truncated("material"))??;
    if head.ty != CHUNK_STRUCT {
        return Err(DffError::Malformed("material sin Struct"));
    }
    let mut c = Cur::new(head.body);
    let _flags = c.u32("material")?;
    let col = c.take(4, "color de material")?;
    let color = [col[0], col[1], col[2], col[3]];
    let _unused = c.u32("material")?;
    let textured = c.u32("material")? != 0;
    let mut m = Material { color, texture: None, mask: None };
    for ch in it {
        let ch = ch?;
        if ch.ty == CHUNK_TEXTURE && textured {
            let mut strings = chunks(ch.body).filter_map(|x| x.ok()).filter(|x| x.ty == CHUNK_STRING);
            m.texture = strings.next().map(|s| read_string(s.body));
            m.mask = strings.next().map(|s| read_string(s.body)).filter(|s| !s.is_empty());
        }
    }
    Ok(m)
}

#[cfg(test)]
pub(crate) mod test_util {
    //! Constructores de DFF sintéticos (no son datos del juego).

    /// Library stamp de San Andreas (3.6.0.3).
    pub const SA_STAMP: u32 = 0x1803_FFFF;

    pub fn chunk(ty: u32, body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&ty.to_le_bytes());
        v.extend_from_slice(&(body.len() as u32).to_le_bytes());
        v.extend_from_slice(&SA_STAMP.to_le_bytes());
        v.extend_from_slice(body);
        v
    }

    fn string(s: &str) -> Vec<u8> {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        while b.len() % 4 != 0 {
            b.push(0);
        }
        chunk(super::CHUNK_STRING, &b)
    }

    pub fn material(texture: Option<&str>) -> Vec<u8> {
        let mut s = Vec::new();
        s.extend_from_slice(&0u32.to_le_bytes());
        s.extend_from_slice(&[255, 255, 255, 255]);
        s.extend_from_slice(&0u32.to_le_bytes());
        s.extend_from_slice(&(texture.is_some() as u32).to_le_bytes());
        for f in [1.0f32, 0.0, 1.0] {
            s.extend_from_slice(&f.to_le_bytes());
        }
        let mut body = chunk(super::CHUNK_STRUCT, &s);
        if let Some(t) = texture {
            let mut tex = chunk(super::CHUNK_STRUCT, &[0x06, 0x11, 0, 0]);
            tex.extend(string(t));
            tex.extend(string(""));
            tex.extend(chunk(super::CHUNK_EXTENSION, &[]));
            body.extend(chunk(super::CHUNK_TEXTURE, &tex));
        }
        body.extend(chunk(super::CHUNK_EXTENSION, &[]));
        chunk(super::CHUNK_MATERIAL, &body)
    }

    /// Geometría con `verts` posiciones, triángulos (a,b,c,material) y una lista de materiales.
    pub fn geometry(verts: &[[f32; 3]], tris: &[(u16, u16, u16, u16)], mats: &[Option<&str>]) -> Vec<u8> {
        let flags: u32 = 0x02 | 0x04 | 0x08 | 0x10 | 0x20 | 0x40;
        let mut s = Vec::new();
        s.extend_from_slice(&flags.to_le_bytes());
        s.extend_from_slice(&(tris.len() as u32).to_le_bytes());
        s.extend_from_slice(&(verts.len() as u32).to_le_bytes());
        s.extend_from_slice(&1u32.to_le_bytes());
        for _ in verts {
            s.extend_from_slice(&[10, 20, 30, 255]); // prelit
        }
        for i in 0..verts.len() {
            s.extend_from_slice(&(i as f32 * 0.25).to_le_bytes());
            s.extend_from_slice(&0.5f32.to_le_bytes());
        }
        for &(a, b, c, m) in tris {
            // orden en disco: v2, v1, material, v3
            for x in [b, a, m, c] {
                s.extend_from_slice(&x.to_le_bytes());
            }
        }
        for f in [0.0f32, 0.0, 0.0, 5.0] {
            s.extend_from_slice(&f.to_le_bytes());
        }
        s.extend_from_slice(&1u32.to_le_bytes());
        s.extend_from_slice(&1u32.to_le_bytes());
        for v in verts {
            for f in v {
                s.extend_from_slice(&f.to_le_bytes());
            }
        }
        for _ in verts {
            for f in [0.0f32, 0.0, 1.0] {
                s.extend_from_slice(&f.to_le_bytes());
            }
        }
        let mut ml = Vec::new();
        let mut ms = Vec::new();
        ms.extend_from_slice(&(mats.len() as u32).to_le_bytes());
        for _ in mats {
            ms.extend_from_slice(&(-1i32).to_le_bytes());
        }
        ml.extend(chunk(super::CHUNK_STRUCT, &ms));
        for m in mats {
            ml.extend(material(*m));
        }
        let mut body = chunk(super::CHUNK_STRUCT, &s);
        body.extend(chunk(super::CHUNK_MATERIAL_LIST, &ml));
        body.extend(chunk(super::CHUNK_EXTENSION, &[]));
        chunk(super::CHUNK_GEOMETRY, &body)
    }

    pub fn clump(geoms: &[Vec<u8>]) -> Vec<u8> {
        let mut body = chunk(super::CHUNK_STRUCT, &[geoms.len() as u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let mut fl = Vec::new();
        let mut fs = 1u32.to_le_bytes().to_vec();
        fs.extend_from_slice(&[0u8; 56]);
        fl.extend(chunk(super::CHUNK_STRUCT, &fs));
        body.extend(chunk(super::CHUNK_FRAME_LIST, &fl));
        let mut gl = chunk(super::CHUNK_STRUCT, &(geoms.len() as u32).to_le_bytes());
        for g in geoms {
            gl.extend_from_slice(g);
        }
        body.extend(chunk(super::CHUNK_GEOMETRY_LIST, &gl));
        for i in 0..geoms.len() {
            let mut a = Vec::new();
            for x in [0u32, i as u32, 5, 0] {
                a.extend_from_slice(&x.to_le_bytes());
            }
            body.extend(chunk(super::CHUNK_ATOMIC, &chunk(super::CHUNK_STRUCT, &a)));
        }
        body.extend(chunk(super::CHUNK_EXTENSION, &[]));
        chunk(super::CHUNK_CLUMP, &body)
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::*;
    use super::*;

    fn quad() -> Vec<u8> {
        geometry(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
            &[(0, 1, 2, 0), (0, 2, 3, 1)],
            &[Some("grass"), None],
        )
    }

    #[test]
    fn decodes_sa_version() {
        assert_eq!(decode_version(SA_STAMP), 0x36003);
    }

    #[test]
    fn parses_geometry_materials_and_atomics() {
        let d = parse_dff(&clump(&[quad()])).unwrap();
        assert_eq!(d.version, 0x36003);
        assert_eq!(d.frames, 1);
        assert_eq!(d.atomics, vec![Atomic { frame: 0, geometry: 0 }]);
        let g = &d.geometries[0];
        assert_eq!(g.positions.len(), 4);
        assert_eq!(g.positions[2], [1.0, 1.0, 0.0]);
        assert_eq!(g.normals.len(), 4);
        assert_eq!(g.colors.len(), 4);
        assert_eq!(g.uvs.len(), 1);
        assert_eq!(g.uvs[0][2], [0.5, 0.5]);
        assert_eq!(g.triangles, vec![[0, 1, 2], [0, 2, 3]]);
        assert_eq!(g.tri_material, vec![0, 1]);
        assert_eq!(g.materials.len(), 2);
        assert_eq!(g.materials[0].texture.as_deref(), Some("grass"));
        assert_eq!(g.materials[1].texture, None);
        assert_eq!(g.bounds[3], 5.0);
        assert_eq!((g.bad_triangles(), g.bad_material_ids()), (0, 0));
    }

    #[test]
    fn detects_out_of_range_indices() {
        let bad = geometry(&[[0.0; 3], [1.0; 3]], &[(0, 1, 7, 3)], &[None]);
        let d = parse_dff(&clump(&[bad])).unwrap();
        assert_eq!(d.geometries[0].bad_triangles(), 1);
        assert_eq!(d.geometries[0].bad_material_ids(), 1);
    }

    #[test]
    fn multiple_geometries() {
        let d = parse_dff(&clump(&[quad(), quad()])).unwrap();
        assert_eq!(d.geometries.len(), 2);
        assert_eq!(d.atomics.len(), 2);
        assert_eq!(d.atomics[1].geometry, 1);
    }

    #[test]
    fn rejects_non_dff_and_truncated_without_panicking() {
        assert!(matches!(parse_dff(&chunk(0x16, &[])), Err(DffError::NotADff(0x16))));
        assert!(parse_dff(&[]).is_err());
        let full = clump(&[quad()]);
        for cut in (0..full.len()).step_by(7) {
            let _ = parse_dff(&full[..cut]); // nunca debe entrar en pánico
        }
        assert!(parse_dff(&full[..full.len() - 20]).is_err());
    }

    #[test]
    fn rejects_absurd_counts() {
        let mut s = Vec::new();
        for x in [0x02u32, 1, 4_000_000_000, 1] {
            s.extend_from_slice(&x.to_le_bytes());
        }
        s.extend_from_slice(&[0u8; 12]);
        let g = chunk(CHUNK_GEOMETRY, &chunk(CHUNK_STRUCT, &s));
        assert!(matches!(parse_dff(&clump(&[g])), Err(DffError::TooBig(_))));
    }

    #[test]
    fn parses_skin_plugin_layout() {
        // 2 huesos, 1 usado, 2 vértices.
        let mut b = vec![2u8, 1, 4, 0, 1];
        b.extend([0, 1, 0, 0, 1, 0, 0, 0]); // índices de hueso
        for w in [[1.0f32, 0.0, 0.0, 0.0], [0.5, 0.5, 0.0, 0.0]] {
            b.extend(w.iter().flat_map(|f| f.to_le_bytes()));
        }
        for m in 0..2 {
            let mut mat = [0f32; 16];
            mat[0] = 1.0;
            mat[5] = 1.0;
            mat[10] = 1.0;
            mat[15] = 1.0;
            mat[12] = m as f32;
            b.extend(mat.iter().flat_map(|f| f.to_le_bytes()));
        }
        let s = parse_skin(&b, 2).unwrap();
        assert_eq!((s.num_bones, s.indices.len(), s.inverse.len()), (2, 2, 2));
        assert_eq!(s.indices[1], [1, 0, 0, 0]);
        assert_eq!(s.weights[1], [0.5, 0.5, 0.0, 0.0]);
        assert_eq!(s.inverse[1][12], 1.0);
        assert!(parse_skin(&b[..b.len() - 1], 2).is_none(), "truncado");
    }

    #[test]
    fn parses_frames_names_and_hanim_hierarchy() {
        use test_util::chunk;
        let mut st = 2u32.to_le_bytes().to_vec();
        for (pos, parent) in [([0.0f32, 0.0, 0.0], -1i32), ([1.0, 2.0, 3.0], 0)] {
            let rot = [1.0f32, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
            st.extend(rot.iter().chain(pos.iter()).flat_map(|f| f.to_le_bytes()));
            st.extend(parent.to_le_bytes());
            st.extend(0u32.to_le_bytes());
        }
        let mut body = chunk(CHUNK_STRUCT, &st);
        let mut hanim = Vec::new();
        for v in [0x100u32, 7, 2, 0, 36] {
            hanim.extend(v.to_le_bytes());
        }
        for (id, idx) in [(7u32, 0u32), (9, 1)] {
            hanim.extend(id.to_le_bytes());
            hanim.extend(idx.to_le_bytes());
            hanim.extend(0u32.to_le_bytes());
        }
        body.extend(chunk(CHUNK_EXTENSION, &chunk(CHUNK_HANIM, &hanim)));
        let mut n1 = b"Pelvis".to_vec();
        n1.push(0);
        let mut e1 = chunk(CHUNK_FRAME_NAME, &n1);
        let mut h1 = Vec::new();
        for v in [0x100u32, 9, 0] {
            h1.extend(v.to_le_bytes());
        }
        e1.extend(chunk(CHUNK_HANIM, &h1));
        body.extend(chunk(CHUNK_EXTENSION, &e1));
        let f = parse_frame_nodes(&body).unwrap();
        assert_eq!(f.len(), 2);
        assert_eq!((f[0].bone_id, f[0].hierarchy.clone()), (Some(7), vec![7, 9]));
        assert_eq!((f[1].parent, f[1].pos, f[1].name.as_str(), f[1].bone_id), (0, [1.0, 2.0, 3.0], "Pelvis", Some(9)));
    }
}

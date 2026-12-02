//! Lector de animaciones IFP versión ANP3 (`anim/ped.ifp` de San Andreas). Sin datos del juego dentro.
//!
//! Disposición (little-endian, escrita de memoria, por eso se valida contra los tamaños del propio archivo):
//! - Cabecera: "ANP3", u32 tamaño, nombre[24], u32 nº de animaciones.
//! - Animación: nombre[24], u32 nº de nodos, u32 tamaño de datos, u32 (1).
//! - Nodo: nombre[24], u32 tipo de fotograma (3 = solo rotación, 4 = rotación + traslación), u32 nº de
//!   fotogramas, u32 id de hueso (variante de 40 bytes: un u32 más antes del id).
//! - Fotograma tipo 3: 4 x i16 (cuaternión x,y,z,w / 4096), u16 tiempo (1/60 s). Tipo 4: igual + 3 x i16 (traslación / 1024).
//!
//! Si el tamaño total de los nodos no coincide con el "tamaño de datos" con ninguna variante, la animación
//! falla y el informe en pantalla dice por qué.

#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    /// Segundos desde el inicio.
    pub time: f32,
    /// Cuaternión tal como está guardado (x, y, z, w).
    pub rot: [f32; 4],
    pub pos: Option<[f32; 3]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: String,
    pub bone_id: i32,
    pub keys: Vec<Key>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Anim {
    pub name: String,
    pub nodes: Vec<Node>,
    /// Tiempo del último fotograma de cualquier nodo.
    pub duration: f32,
}

const MAX_ANIMS: usize = 2000;
const MAX_NODES: usize = 128;
const MAX_FRAMES: usize = 20_000;

struct R<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.p.checked_add(n).filter(|&e| e <= self.d.len()).ok_or_else(|| format!("archivo truncado en el byte {}", self.p))?;
        let s = &self.d[self.p..end];
        self.p = end;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn name(&mut self) -> Result<String, String> {
        let b = self.take(24)?;
        let end = b.iter().position(|&x| x == 0).unwrap_or(24);
        Ok(String::from_utf8_lossy(&b[..end]).into_owned())
    }
}

fn frame_size(ty: u32) -> Option<usize> {
    match ty {
        3 => Some(10),
        4 => Some(16),
        _ => None,
    }
}

/// Lee los nodos de una animación con una variante de cabecera de nodo (`extra` = u32 adicionales antes del id de hueso).
fn read_nodes(data: &[u8], count: usize, extra: usize) -> Result<Vec<Node>, String> {
    let mut r = R { d: data, p: 0 };
    let mut nodes = Vec::with_capacity(count);
    for _ in 0..count {
        let name = r.name()?;
        let ty = r.u32()?;
        let frames = r.u32()? as usize;
        let mut bone = 0u32;
        for _ in 0..=extra {
            bone = r.u32()?;
        }
        let size = frame_size(ty).ok_or_else(|| format!("tipo de fotograma {ty} desconocido en {name}"))?;
        if frames > MAX_FRAMES {
            return Err(format!("{frames} fotogramas en {name}"));
        }
        let body = r.take(frames * size)?;
        let mut keys = Vec::with_capacity(frames);
        for f in body.chunks_exact(size) {
            let h = |i: usize| i16::from_le_bytes([f[i], f[i + 1]]) as f32;
            let time = u16::from_le_bytes([f[8], f[9]]) as f32 / 60.0;
            let pos = (ty == 4).then(|| [h(10) / 1024.0, h(12) / 1024.0, h(14) / 1024.0]);
            keys.push(Key { time, rot: [h(0) / 4096.0, h(2) / 4096.0, h(4) / 4096.0, h(6) / 4096.0], pos });
        }
        nodes.push(Node { name, bone_id: bone as i32, keys });
    }
    if r.p != data.len() {
        return Err(format!("los nodos ocupan {} bytes y la animación declara {}", r.p, data.len()));
    }
    Ok(nodes)
}

fn printable(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| (0x20..0x7F).contains(&b))
}

/// Lee el archivo recorriendo los nodos uno tras otro, sin fiarse del "tamaño de datos" de cada animación.
/// `hdr_extra`: bytes de la cabecera de animación tras el nombre y el nº de nodos (8 o 12). Solo vale si consume el archivo entero.
fn parse_structural(d: &[u8], count: usize, start: usize, hdr_extra: usize, node_extra: usize) -> Result<Vec<Anim>, String> {
    let mut r = R { d, p: start };
    let mut anims = Vec::new();
    for _ in 0..count {
        let name = r.name()?;
        if !printable(&name) {
            return Err("nombre de animacion ilegible".into());
        }
        let nodes = r.u32()? as usize;
        if nodes > MAX_NODES {
            return Err("demasiados nodos".into());
        }
        r.take(hdr_extra - 4)?;
        let mut list = Vec::new();
        for _ in 0..nodes {
            let name = r.name()?;
            let ty = r.u32()?;
            let frames = r.u32()? as usize;
            let mut bone = 0u32;
            for _ in 0..=node_extra {
                bone = r.u32()?;
            }
            let size = frame_size(ty).ok_or("tipo de fotograma desconocido")?;
            if frames > MAX_FRAMES {
                return Err("demasiados fotogramas".into());
            }
            let body = r.take(frames * size)?;
            let mut keys = Vec::with_capacity(frames);
            for f in body.chunks_exact(size) {
                let h = |i: usize| i16::from_le_bytes([f[i], f[i + 1]]) as f32;
                let pos = (ty == 4).then(|| [h(10) / 1024.0, h(12) / 1024.0, h(14) / 1024.0]);
                keys.push(Key { time: u16::from_le_bytes([f[8], f[9]]) as f32 / 60.0, rot: [h(0) / 4096.0, h(2) / 4096.0, h(4) / 4096.0, h(6) / 4096.0], pos });
            }
            list.push(Node { name, bone_id: bone as i32, keys });
        }
        let duration = list.iter().flat_map(|n| n.keys.last()).map(|k| k.time).fold(0.0f32, f32::max);
        anims.push(Anim { name, nodes: list, duration });
    }
    if d.len().saturating_sub(r.p) > 64 || r.p > d.len() {
        return Err(format!("sobran {} bytes", d.len().saturating_sub(r.p)));
    }
    Ok(anims)
}

/// Lee todas las animaciones. Las que no se pueden leer se omiten; el segundo valor es el primer motivo de fallo.
pub fn parse_ifp(d: &[u8]) -> Result<(Vec<Anim>, Option<String>), String> {
    match parse_sized(d) {
        Ok(r) => Ok(r),
        Err(e) => {
            // Plan B: recorrer la estructura ignorando los tamaños declarados, probando las variantes de cabecera.
            let count = d.get(32..36).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).unwrap_or(0);
            for (hdr, node) in [(12, 0), (12, 1), (8, 0), (8, 1)] {
                if let Ok(a) = parse_structural(d, count, 36, hdr, node) {
                    return Ok((a, Some(format!("LEIDO POR ESTRUCTURA (CABECERA {hdr}, NODO {node}); POR TAMANOS FALLABA: {e}"))));
                }
            }
            Err(e)
        }
    }
}

fn parse_sized(d: &[u8]) -> Result<(Vec<Anim>, Option<String>), String> {
    let mut r = R { d, p: 0 };
    if r.take(4)? != b"ANP3" {
        return Err(format!("no es ANP3 (cabecera {:?})", &d[..d.len().min(4)]));
    }
    let _size = r.u32()?;
    let _name = r.name()?;
    let count = r.u32()? as usize;
    if count > MAX_ANIMS {
        return Err(format!("{count} animaciones: absurdo"));
    }
    let (mut anims, mut first_err) = (Vec::new(), None);
    for i in 0..count {
        let name = r.name().map_err(|e| format!("animacion {i}: {e}"))?;
        let nodes = r.u32()? as usize;
        let size = r.u32()? as usize;
        let _unknown = r.u32()?;
        let data = r.take(size).map_err(|e| format!("animacion {name}: {e}"))?;
        if nodes > MAX_NODES {
            first_err.get_or_insert_with(|| format!("{name}: {nodes} nodos"));
            continue;
        }
        let parsed = read_nodes(data, nodes, 0).or_else(|e0| read_nodes(data, nodes, 1).map_err(|e1| format!("{e0} / {e1}")));
        match parsed {
            Ok(nodes) => {
                let duration = nodes.iter().flat_map(|n| n.keys.last()).map(|k| k.time).fold(0.0f32, f32::max);
                anims.push(Anim { name, nodes, duration });
            }
            Err(e) => {
                first_err.get_or_insert_with(|| format!("{name}: {e}"));
            }
        }
    }
    Ok((anims, first_err))
}

#[cfg(test)]
pub mod test_util {
    /// (nombre, id de hueso, tipo, fotogramas (tiempo en 1/60 s, cuaternión en 1/4096, traslación en 1/1024)).
    pub type TestNode<'a> = (&'a str, u32, u32, Vec<(u16, [i16; 4], [i16; 3])>);

    pub fn name24(s: &str) -> Vec<u8> {
        let mut b = s.as_bytes().to_vec();
        b.resize(24, 0);
        b
    }

    pub fn anim(name: &str, nodes: &[TestNode], extra_u32: bool) -> Vec<u8> {
        let mut data = Vec::new();
        for (n, bone, ty, frames) in nodes {
            data.extend(name24(n));
            data.extend(ty.to_le_bytes());
            data.extend((frames.len() as u32).to_le_bytes());
            if extra_u32 {
                data.extend(0u32.to_le_bytes());
            }
            data.extend(bone.to_le_bytes());
            for (t, q, p) in frames {
                for v in q {
                    data.extend(v.to_le_bytes());
                }
                data.extend(t.to_le_bytes());
                if *ty == 4 {
                    for v in p {
                        data.extend(v.to_le_bytes());
                    }
                }
            }
        }
        let mut out = name24(name);
        out.extend((nodes.len() as u32).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(1u32.to_le_bytes());
        out.extend(data);
        out
    }

    pub fn file(anims: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"ANP3".to_vec();
        out.extend(0u32.to_le_bytes());
        out.extend(name24("ped"));
        out.extend((anims.len() as u32).to_le_bytes());
        for a in anims {
            out.extend(a);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::test_util::*;
    use super::*;

    #[test]
    fn reads_rotation_and_translation_keys() {
        let f = file(&[anim("walk", &[("Root", 0, 4, vec![(0, [0, 0, 0, 4096], [0, 0, 0]), (60, [0, 0, 0, 4096], [1024, 2048, -512])]), ("Spine", 3, 3, vec![(30, [4096, 0, 0, 0], [0; 3])])], false)]);
        let (a, err) = parse_ifp(&f).unwrap();
        assert!(err.is_none());
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].name, "walk");
        assert_eq!(a[0].nodes.len(), 2);
        assert_eq!(a[0].nodes[0].bone_id, 0);
        assert_eq!(a[0].nodes[0].keys[1].time, 1.0);
        assert_eq!(a[0].nodes[0].keys[1].pos, Some([1.0, 2.0, -0.5]));
        assert_eq!(a[0].nodes[1].bone_id, 3);
        assert_eq!(a[0].nodes[1].keys[0].rot, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(a[0].nodes[1].keys[0].pos, None);
        assert_eq!(a[0].duration, 1.0);
    }

    #[test]
    fn accepts_the_40_byte_node_header_variant() {
        let f = file(&[anim("run", &[("Root", 7, 3, vec![(0, [0, 0, 0, 4096], [0; 3])])], true)]);
        let (a, err) = parse_ifp(&f).unwrap();
        assert!(err.is_none(), "{err:?}");
        assert_eq!(a[0].nodes[0].bone_id, 7);
    }

    #[test]
    fn broken_animations_are_skipped_and_reported() {
        let good = anim("ok", &[("Root", 0, 3, vec![(0, [0, 0, 0, 4096], [0; 3])])], false);
        let mut bad = anim("bad", &[("Root", 0, 3, vec![(0, [0, 0, 0, 4096], [0; 3])])], false);
        bad[36 + 24] = 9; // tipo de fotograma inválido (cabecera de animación 36 + nombre del nodo 24)
        let (a, err) = parse_ifp(&file(&[good, bad])).unwrap();
        assert_eq!(a.len(), 1);
        assert!(err.unwrap().starts_with("bad:"));
    }

    #[test]
    fn falls_back_to_structure_when_declared_sizes_are_wrong() {
        let mut f = file(&[anim("a", &[("Root", 0, 4, vec![(0, [0, 0, 0, 4096], [0; 3]), (30, [0, 0, 0, 4096], [1024, 0, 0])])], false), anim("b", &[("Root", 0, 3, vec![(0, [0, 0, 0, 4096], [0; 3])])], false)]);
        // Se estropea el tamaño de datos de la primera animación (bytes 36 + 28..32).
        f[36 + 28] = 0xFF;
        let (a, note) = parse_ifp(&f).unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[1].name, "b");
        assert!(note.unwrap().contains("ESTRUCTURA"));
    }

    #[test]
    fn rejects_wrong_magic_and_truncation_without_panicking() {
        assert!(parse_ifp(b"ANPK1234").is_err());
        assert!(parse_ifp(&[]).is_err());
        let f = file(&[anim("a", &[("Root", 0, 4, vec![(0, [0, 0, 0, 4096], [0; 3]); 5])], false)]);
        for n in 0..f.len() {
            let _ = parse_ifp(&f[..n]);
        }
    }
}

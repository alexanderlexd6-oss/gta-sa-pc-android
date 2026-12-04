//! Prepara un modelo del juego para dibujarlo: geometría agrupada por material, texturas decodificadas a
//! RGBA8 y encuadre (centro y radio). Es código puro (sin GPU) para poder probarlo en cualquier máquina.
//!
//! Limitaciones conscientes de este primer paso: se dibuja UNA geometría (la de más triángulos), sin las
//! transformaciones de los frames (el modelo completo con ruedas, puertas, etc. vendrá después).

use crate::dff::{self, Dff};
use crate::game::find_ci;
use crate::img;
use crate::math;
use crate::txd;
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

const MAX_IMAGES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    pub color: [u8; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub first_index: u32,
    pub index_count: u32,
    /// Índice en `ShowModel::images`; `None` = sin textura (se dibuja con el color del material).
    pub image: Option<usize>,
    pub color: [u8; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShowModel {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub batches: Vec<Batch>,
    pub images: Vec<Image>,
    pub center: [f32; 3],
    pub radius: f32,
    /// Texturas pedidas por los materiales que no se encontraron o no se pudieron decodificar.
    pub missing: Vec<String>,
    /// Datos de diagnóstico (solo para modelos que se quieren inspeccionar; vacío si no).
    pub debug: String,
}

impl ShowModel {
    pub fn describe(&self) -> Vec<String> {
        let mut l = vec![format!(
            "MODELO {}: {} VERT, {} TRI, {} MATERIALES, {} TEXTURAS",
            self.name,
            self.vertices.len(),
            self.indices.len() / 3,
            self.batches.len(),
            self.images.len()
        )];
        if !self.missing.is_empty() {
            l.push(format!("SIN TEXTURA: {}", self.missing.join(" ")));
        }
        l
    }
}

/// Une varios modelos en uno (índices, lotes y texturas desplazados) y recalcula el encuadre.
pub fn merge_models(parts: Vec<ShowModel>) -> Option<ShowModel> {
    let mut it = parts.into_iter();
    let mut m = it.next()?;
    for p in it {
        let (vo, io, imo) = (m.vertices.len() as u32, m.indices.len() as u32, m.images.len());
        m.vertices.extend(p.vertices);
        m.indices.extend(p.indices.iter().map(|i| i + vo));
        m.batches.extend(p.batches.into_iter().map(|b| Batch { first_index: b.first_index + io, image: b.image.map(|i| i + imo), ..b }));
        m.images.extend(p.images);
        m.missing.extend(p.missing);
    }
    let (center, radius) = bounds_of(&m.vertices);
    m.center = center;
    m.radius = radius;
    Some(m)
}

fn bounds_of(vertices: &[Vertex]) -> ([f32; 3], f32) {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for v in vertices {
        for k in 0..3 {
            lo[k] = lo[k].min(v.pos[k]);
            hi[k] = hi[k].max(v.pos[k]);
        }
    }
    let center = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5];
    let radius = vertices
        .iter()
        .map(|v| {
            let d = [v.pos[0] - center[0], v.pos[1] - center[1], v.pos[2] - center[2]];
            (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
        })
        .fold(0.0f32, f32::max)
        .max(0.01);
    (center, radius)
}

/// Átomos que forman el modelo visible: se descartan las versiones dañadas (`_dam`) y de muy baja calidad (`_vlo`).
/// Devuelve (geometría, frame) sin repetir.
fn visible_atomics(d: &Dff) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for a in &d.atomics {
        let (g, f) = (a.geometry as usize, a.frame as usize);
        if g >= d.geometries.len() {
            continue;
        }
        let name = d.frame_nodes.get(f).map(|n| n.name.to_ascii_lowercase()).unwrap_or_default();
        if name.ends_with("_dam") || name.ends_with("_vlo") {
            continue;
        }
        if !out.contains(&(g, f)) {
            out.push((g, f));
        }
    }
    out
}

/// Transformación al mundo de cada frame del DFF (identidad si el archivo no trae frames).
fn frame_worlds(d: &Dff) -> Vec<math::Mat4> {
    let mut w: Vec<math::Mat4> = Vec::with_capacity(d.frame_nodes.len());
    for (i, f) in d.frame_nodes.iter().enumerate() {
        let local = crate::rig::mat_from_rows(f.rot, f.pos);
        w.push(if f.parent >= 0 && (f.parent as usize) < i { math::mul(&w[f.parent as usize], &local) } else { local });
    }
    w
}

fn is_identity(m: &math::Mat4) -> bool {
    (0..4).all(|c| (0..4).all(|r| (m[c][r] - if c == r { 1.0 } else { 0.0 }).abs() < 1e-4))
}

/// Construye el modelo a dibujar. `txds` son los diccionarios donde buscar texturas, por orden.
/// Si el DFF tiene varias partes visibles (átomos), se dibujan todas, cada una en la posición de su frame.
/// "gaz18law2_lod" -> "gaz18law2" (y lo mismo con "lod" pegado al final).
pub fn lod_free_name(name: &str) -> Option<String> {
    let low = name.to_ascii_lowercase();
    let stem = low.strip_suffix("_lod").or_else(|| low.strip_suffix("lod"))?;
    (!stem.is_empty()).then(|| stem.to_string())
}

pub fn build_model(name: &str, d: &Dff, txds: &[&[u8]]) -> Result<ShowModel, String> {
    let parts = visible_atomics(d);
    if parts.len() > 1 {
        return build_parts(name, d, &parts, txds);
    }
    // Una sola parte visible: esa geometría; si no hay ninguna, la de más triángulos entre las usadas.
    let used: Vec<usize> = d.atomics.iter().map(|a| a.geometry as usize).filter(|&g| g < d.geometries.len()).collect();
    let pool: Vec<usize> = if used.is_empty() { (0..d.geometries.len()).collect() } else { used };
    let gi = match parts.first() {
        Some(&(g, _)) => g,
        None => pool.iter().copied().max_by_key(|&i| d.geometries[i].triangles.len()).ok_or("el modelo no tiene geometrias")?,
    };
    build_single(name, d, gi, txds)
}

/// Une las partes (geometría, frame) dadas, cada una en la posición de su frame.
fn build_parts(name: &str, d: &Dff, parts: &[(usize, usize)], txds: &[&[u8]]) -> Result<ShowModel, String> {
    let worlds = frame_worlds(d);
    let mut built = Vec::new();
    for &(gi, fi) in parts {
        let tmp = Dff { atomics: vec![crate::dff::Atomic { frame: 0, geometry: 0 }], geometries: vec![d.geometries[gi].clone()], ..Default::default() };
        let Ok(mut m) = build_single(name, &tmp, 0, txds) else { continue };
        if let Some(w) = worlds.get(fi).filter(|w| !is_identity(w)) {
            for v in m.vertices.iter_mut() {
                let p = math::transform(w, [v.pos[0], v.pos[1], v.pos[2], 1.0]);
                v.pos = [p[0], p[1], p[2]];
            }
        }
        built.push(m);
    }
    merge_models(built).ok_or_else(|| "ninguna parte del modelo se pudo construir".to_string())
}

/// Un coche listo para dibujar: carrocería (sin ruedas), una rueda centrada en el origen y sus medidas.
pub struct VehicleModel {
    pub body: ShowModel,
    pub wheel: ShowModel,
    pub spec: crate::vehicle::VehicleSpec,
}

/// Colores de "pintura" que los coches traen como marcadores (el juego los sustituye por `carcols.dat`).
fn paint_color(c: [u8; 4]) -> Option<[u8; 4]> {
    match (c[0], c[1], c[2]) {
        (60, 255, 0) => Some([150, 28, 32, 255]),
        (255, 0, 175) => Some([225, 225, 225, 255]),
        (0, 255, 255) => Some([40, 40, 44, 255]),
        (255, 0, 255) => Some([200, 160, 40, 255]),
        _ => None,
    }
}

pub fn build_vehicle(name: &str, d: &Dff, txds: &[&[u8]]) -> Result<VehicleModel, String> {
    let worlds = frame_worlds(d);
    let fname = |f: usize| d.frame_nodes.get(f).map(|n| n.name.to_ascii_lowercase()).unwrap_or_default();
    let atomics = visible_atomics(d);
    let (wheel_parts, body_parts): (Vec<_>, Vec<_>) = atomics.into_iter().partition(|&(_, f)| fname(f).starts_with("wheel"));
    if body_parts.is_empty() {
        return Err("el coche no tiene carroceria".into());
    }
    let mut body = build_parts(name, d, &body_parts, txds)?;
    for b in body.batches.iter_mut() {
        if let Some(c) = paint_color(b.color) {
            b.color = c;
        } else if b.image.is_none() && b.color[0].max(b.color[1]).max(b.color[2]) <= 30 {
            // Cristales: sin mezcla de transparencia se verían negros; se dibujan azul grisáceo oscuro.
            b.color = [70, 95, 115, 255];
        }
    }
    let mut wheel = build_parts(name, d, &wheel_parts[..wheel_parts.len().min(1)], txds).map_err(|e| format!("rueda: {e}"))?;
    let (center, _) = bounds_of(&wheel.vertices);
    for v in wheel.vertices.iter_mut() {
        v.pos = [v.pos[0] - center[0], v.pos[1] - center[1], v.pos[2] - center[2]];
    }
    wheel.center = [0.0; 3];
    // Radio de la rueda: mitad de su altura.
    let (zmin, zmax) = wheel.vertices.iter().fold((f32::MAX, f32::MIN), |a, v| (a.0.min(v.pos[2]), a.1.max(v.pos[2])));
    let wheel_radius = ((zmax - zmin) * 0.5).clamp(0.2, 0.8);

    let dummy = |n: &str| -> Option<[f32; 3]> {
        let i = d.frame_nodes.iter().position(|f| f.name.eq_ignore_ascii_case(n))?;
        let m = worlds.get(i)?;
        Some([m[3][0], m[3][1], m[3][2]])
    };
    let wheels = [dummy("wheel_lf_dummy"), dummy("wheel_rf_dummy"), dummy("wheel_lb_dummy"), dummy("wheel_rb_dummy")];
    let [Some(a), Some(b), Some(c), Some(e)] = wheels else { return Err("el coche no tiene las cuatro ruedas (dummies)".into()) };

    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in &body.vertices {
        for k in 0..3 {
            lo[k] = lo[k].min(v.pos[k]);
            hi[k] = hi[k].max(v.pos[k]);
        }
    }
    let spec = crate::vehicle::VehicleSpec {
        wheels: [a, b, c, e],
        wheel_radius,
        half_len: (hi[1] - lo[1]) * 0.5,
        half_wid: (hi[0] - lo[0]) * 0.5,
        height: hi[2] - lo[2].min(0.0),
    };
    Ok(VehicleModel { body, wheel, spec })
}

fn build_single(name: &str, d: &Dff, gi: usize, txds: &[&[u8]]) -> Result<ShowModel, String> {
    let g = &d.geometries[gi];
    if g.positions.is_empty() || g.triangles.is_empty() {
        return Err("la geometria esta vacia".into());
    }

    // Algunos modelos traen el color precalculado casi negro (el juego los ilumina dinámicamente): se ignora
    // ese color para que no se vean como siluetas negras.
    let unlit_colors = !g.colors.is_empty() && g.colors.iter().all(|c| c[0].max(c[1]).max(c[2]) <= 12);

    let uv = g.uvs.first();
    let vertices: Vec<Vertex> = g
        .positions
        .iter()
        .enumerate()
        .map(|(i, &pos)| Vertex {
            pos,
            uv: uv.and_then(|u| u.get(i)).copied().unwrap_or([0.0, 0.0]),
            color: if unlit_colors { [255, 255, 255, 255] } else { g.colors.get(i).copied().map(with_ambient).unwrap_or([255, 255, 255, 255]) },
        })
        .collect();

    // Un lote por material, con sus triángulos contiguos en el búfer de índices.
    let nmat = g.materials.len().max(1);
    let mut per_mat: Vec<Vec<u32>> = vec![Vec::new(); nmat];
    for (t, &m) in g.triangles.iter().zip(&g.tri_material) {
        let m = m as usize;
        if m >= nmat || t.iter().any(|&i| i as usize >= vertices.len()) {
            continue;
        }
        per_mat[m].extend(t.iter().map(|&i| i as u32));
    }

    let mut images: Vec<Image> = Vec::new();
    let mut by_name: HashMap<String, Option<usize>> = HashMap::new();
    let mut missing: Vec<String> = Vec::new();
    let mut indices = Vec::new();
    let mut batches = Vec::new();
    for (m, tris) in per_mat.iter().enumerate() {
        if tris.is_empty() {
            continue;
        }
        let mat = g.materials.get(m);
        let color = mat.map(|x| x.color).unwrap_or([255, 255, 255, 255]);
        let image = match mat.and_then(|x| x.texture.as_ref()) {
            None => None,
            Some(tex) => {
                let key = tex.to_ascii_lowercase();
                if let Some(found) = by_name.get(&key) {
                    *found
                } else {
                    let mut got = None;
                    let mut decode_error: Option<String> = None;
                    if images.len() < MAX_IMAGES {
                        // Los modelos LOD piden a veces "nombre_lod" y la textura se llama solo "nombre".
                        let alt = lod_free_name(tex);
                        let names: Vec<&str> = std::iter::once(tex.as_str()).chain(alt.as_deref()).collect();
                        for (t, n) in txds.iter().flat_map(|t| names.iter().map(move |n| (*t, *n))) {
                            match txd::decode_texture(t, n) {
                                Ok(Some(px)) => {
                                    images.push(Image { name: tex.clone(), width: px.width, height: px.height, rgba: px.rgba });
                                    got = Some(images.len() - 1);
                                    break;
                                }
                                Ok(None) => {}
                                Err(e) => decode_error = Some(format!("{e:?}")),
                            }
                        }
                    }
                    if got.is_none() {
                        // Si el TXD la tiene pero no se pudo decodificar, se dice por qué.
                        missing.push(match decode_error {
                            Some(e) => format!("{tex}[{}]", e.chars().take(40).collect::<String>()),
                            None => tex.clone(),
                        });
                    }
                    by_name.insert(key, got);
                    got
                }
            }
        };
        batches.push(Batch { first_index: indices.len() as u32, index_count: tris.len() as u32, image, color });
        indices.extend_from_slice(tris);
    }
    if indices.is_empty() {
        return Err("ningun triangulo valido".into());
    }

    // Encuadre a partir de las posiciones (más fiable que la esfera guardada en el archivo).
    let (center, radius) = bounds_of(&vertices);

    let debug = if name.to_ascii_lowercase().contains("palm") { describe_for_debug(name, g, &batches, &images) } else { String::new() };
    Ok(ShowModel { name: name.to_string(), vertices, indices, batches, images, center, radius, missing, debug })
}

/// Luz ambiente mínima (0..255) que se suma al color precalculado de los vértices. Sin ella, las sombras
/// horneadas (y los modelos con color casi cero en muchos vértices, como las palmeras) salen negro puro.
pub const AMBIENT_FLOOR: u32 = 90;

/// Sube el color por canal a la escala [AMBIENT_FLOOR, 255]. El alfa no se toca.
pub fn with_ambient(c: [u8; 4]) -> [u8; 4] {
    let lift = |v: u8| (AMBIENT_FLOOR + v as u32 * (255 - AMBIENT_FLOOR) / 255) as u8;
    [lift(c[0]), lift(c[1]), lift(c[2]), c[3]]
}

/// Resumen corto (cabe en pantalla) de colores de vértice, de material y de textura de un modelo.
fn describe_for_debug(name: &str, g: &dff::Geometry, batches: &[Batch], images: &[Image]) -> String {
    let vc = if g.colors.is_empty() {
        "SIN".to_string()
    } else {
        let max = g.colors.iter().fold([0u8; 3], |m, c| [m[0].max(c[0]), m[1].max(c[1]), m[2].max(c[2])]);
        format!("{} {} {}", max[0], max[1], max[2])
    };
    let mut s = format!("{} VCMAX {} F {:X}", name.trim_end_matches(".dff"), vc, g.flags & 0xFF);
    for b in batches.iter().take(2) {
        let tex = match b.image.and_then(|i| images.get(i)) {
            Some(im) => {
                let (mut sum, mut n, mut opaque) = ([0u64; 3], 0u64, 0u64);
                for p in im.rgba.chunks_exact(4) {
                    n += 1;
                    if p[3] > 25 {
                        opaque += 1;
                        for k in 0..3 {
                            sum[k] += p[k] as u64;
                        }
                    }
                }
                let o = opaque.max(1);
                format!("{} AVG {} {} {} OP {}%", im.name, sum[0] / o, sum[1] / o, sum[2] / o, 100 * opaque / n.max(1))
            }
            None => "SIN TEX".to_string(),
        };
        s.push_str(&format!(" | MAT {} {} {} {}", b.color[0], b.color[1], b.color[2], tex));
    }
    s
}

fn stem(name: &str) -> String {
    name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name).to_ascii_lowercase()
}

/// Busca en gta3.img un modelo con TXD del mismo nombre (p. ej. los vehículos), con texturas que se
/// puedan decodificar, y lo prepara para dibujar. Pensado para un hilo de fondo.
pub fn load_showcase(game_dir: &Path) -> Result<ShowModel, String> {
    let img_path = find_ci(game_dir, "models/gta3.img").ok_or("no se encontro models/gta3.img")?;
    let mut r = BufReader::new(File::open(&img_path).map_err(|e| e.to_string())?);
    let entries = img::read_directory(&mut r).map_err(|e| e.to_string())?;

    let txd_by_stem: HashMap<String, &img::ImgEntry> =
        entries.iter().filter(|e| e.extension().as_deref() == Some("txd")).map(|e| (stem(&e.name), e)).collect();
    // TXD genérico de vehículos (fuera del IMG): lo usan muchos materiales ("vehiclegeneric256", etc.).
    let generic = find_ci(game_dir, "models/generic/vehicle.txd").and_then(|p| std::fs::read(p).ok());

    let mut tried = 0;
    let mut last_err = String::from("ningun modelo candidato");
    for e in entries.iter().filter(|e| e.extension().as_deref() == Some("dff") && e.size < 4 * 1024 * 1024) {
        let Some(te) = txd_by_stem.get(&stem(&e.name)) else { continue };
        if te.size > 16 * 1024 * 1024 {
            continue;
        }
        tried += 1;
        if tried > 400 {
            break;
        }
        let dff_bytes = img::read_entry(&mut r, e).map_err(|x| x.to_string())?;
        let Ok(d) = dff::parse_dff(&dff_bytes) else { continue };
        let tris = d.geometries.iter().map(|g| g.triangles.len()).max().unwrap_or(0);
        if !(300..=30_000).contains(&tris) {
            continue;
        }
        let txd_bytes = img::read_entry(&mut r, te).map_err(|x| x.to_string())?;
        let mut sources: Vec<&[u8]> = vec![&txd_bytes];
        if let Some(g) = &generic {
            sources.push(g);
        }
        match build_model(&e.name, &d, &sources) {
            Ok(m) if !m.images.is_empty() => return Ok(m),
            Ok(_) => last_err = format!("{}: ninguna textura se pudo decodificar", e.name),
            Err(x) => last_err = format!("{}: {x}", e.name),
        }
    }
    Err(format!("no se encontro un modelo con texturas ({last_err})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dff::test_util::{clump, geometry};
    use crate::txd::test_util::{dxt1, txd as make_txd};

    fn model_dff() -> Dff {
        let verts = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0], [0.0, 2.0, 4.0]];
        let g = geometry(&verts, &[(0, 1, 2, 1), (0, 2, 3, 0), (1, 2, 3, 1)], &[Some("a"), Some("b")]);
        dff::parse_dff(&clump(&[g])).unwrap()
    }

    #[test]
    fn groups_triangles_by_material_and_attaches_textures() {
        let t = make_txd(&[dxt1("A", 8, 8, 1), dxt1("b", 4, 4, 1)]);
        let m = build_model("x.dff", &model_dff(), &[&t]).unwrap();
        assert_eq!(m.vertices.len(), 4);
        assert_eq!(m.indices.len(), 9);
        assert_eq!(m.batches.len(), 2);
        assert_eq!((m.batches[0].first_index, m.batches[0].index_count), (0, 3)); // material 0: 1 triángulo
        assert_eq!((m.batches[1].first_index, m.batches[1].index_count), (3, 6)); // material 1: 2 triángulos
        assert_eq!(m.images.len(), 2);
        assert_eq!((m.images[0].width, m.images[0].height, m.images[0].rgba.len()), (8, 8, 8 * 8 * 4));
        assert!(m.missing.is_empty());
        assert!(m.batches.iter().all(|b| b.image.is_some()));
    }

    #[test]
    fn missing_texture_is_reported_and_batch_is_untextured() {
        let t = make_txd(&[dxt1("a", 8, 8, 1)]);
        let m = build_model("x.dff", &model_dff(), &[&t]).unwrap();
        assert_eq!(m.missing, vec!["b".to_string()]);
        assert!(m.batches[0].image.is_some());
        assert!(m.batches[1].image.is_none());
        assert!(m.describe().join(" ").contains("SIN TEXTURA: b"));
    }

    #[test]
    fn framing_covers_the_whole_model() {
        let m = build_model("x.dff", &model_dff(), &[]).unwrap();
        assert_eq!(m.center, [1.0, 1.0, 2.0]);
        let corner = ((1.0f32).powi(2) + (1.0f32).powi(2) + (2.0f32).powi(2)).sqrt();
        assert!((m.radius - corner).abs() < 1e-4);
    }

    #[test]
    fn invalid_triangles_are_skipped_and_empty_model_is_an_error() {
        let bad = geometry(&[[0.0; 3], [1.0; 3]], &[(0, 1, 9, 0)], &[None]);
        let d = dff::parse_dff(&clump(&[bad])).unwrap();
        assert!(build_model("bad.dff", &d, &[]).is_err());
    }

    #[test]
    fn texture_lookup_ignores_case_and_tries_each_source() {
        let first = make_txd(&[dxt1("zzz", 4, 4, 1)]);
        let second = make_txd(&[dxt1("B", 4, 4, 1), dxt1("a", 4, 4, 1)]);
        let m = build_model("x.dff", &model_dff(), &[&first, &second]).unwrap();
        assert_eq!(m.images.len(), 2);
        assert!(m.missing.is_empty());
    }

    #[test]
    fn nearly_black_prelit_colors_are_ignored() {
        // La geometría de prueba trae color (10, 20, 30): se conserva, con la luz ambiente mínima.
        let t = make_txd(&[dxt1("a", 8, 8, 1), dxt1("b", 4, 4, 1)]);
        let m = build_model("x.dff", &model_dff(), &[&t]).unwrap();
        assert_eq!(m.vertices[0].color, with_ambient([10, 20, 30, 255]));
        assert!(m.vertices[0].color[0] >= 90, "nunca negro puro");
        // Con colores casi negros se sustituyen por blanco.
        let mut d = model_dff();
        for g in d.geometries.iter_mut() {
            for c in g.colors.iter_mut() {
                *c = [0, 3, 12, 255];
            }
        }
        let m = build_model("x.dff", &d, &[&t]).unwrap();
        assert!(m.vertices.iter().all(|v| v.color == [255, 255, 255, 255]));
    }

    #[test]
    fn ambient_floor_lifts_black_and_keeps_white_and_alpha() {
        assert_eq!(with_ambient([0, 0, 0, 77]), [90, 90, 90, 77]);
        assert_eq!(with_ambient([255, 255, 255, 255]), [255, 255, 255, 255]);
        let mid = with_ambient([128, 128, 128, 255]);
        assert!(mid[0] > 90 && mid[0] < 255);
        assert!(with_ambient([40, 0, 255, 255])[0] < with_ambient([200, 0, 255, 255])[0], "conserva el orden de brillo");
    }

    fn tri_geometry(z: f32) -> dff::Geometry {
        dff::Geometry {
            positions: vec![[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z]],
            triangles: vec![[0, 1, 2]],
            tri_material: vec![0],
            materials: vec![dff::Material { color: [255; 4], texture: None, mask: None }],
            ..Default::default()
        }
    }

    fn frame(name: &str, parent: i32, pos: [f32; 3]) -> dff::FrameNode {
        dff::FrameNode { parent, rot: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], pos, name: name.into(), ..Default::default() }
    }

    #[test]
    fn multi_part_models_draw_every_visible_part_at_its_frame() {
        let d = Dff {
            geometries: vec![tri_geometry(0.0), tri_geometry(0.0), tri_geometry(0.0), tri_geometry(0.0)],
            atomics: vec![
                dff::Atomic { frame: 1, geometry: 0 },
                dff::Atomic { frame: 2, geometry: 1 },
                dff::Atomic { frame: 3, geometry: 2 },
                dff::Atomic { frame: 4, geometry: 3 },
            ],
            frame_nodes: vec![frame("root", -1, [0.0; 3]), frame("house", 0, [0.0; 3]), frame("door", 0, [10.0, 0.0, 5.0]), frame("house_dam", 0, [0.0; 3]), frame("house_vlo", 0, [0.0; 3])],
            ..Default::default()
        };
        let m = build_model("house", &d, &[]).unwrap();
        assert_eq!(m.vertices.len(), 6, "casa + puerta; sin _dam ni _vlo");
        assert_eq!(m.indices, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(m.vertices[3].pos, [10.0, 0.0, 5.0], "la puerta va en la posicion de su frame");
        assert!(m.radius > 5.0, "el encuadre cubre todas las partes");
    }

    #[test]
    fn single_visible_part_keeps_its_geometry() {
        let d = Dff {
            geometries: vec![tri_geometry(0.0), tri_geometry(3.0)],
            atomics: vec![dff::Atomic { frame: 1, geometry: 0 }, dff::Atomic { frame: 2, geometry: 1 }],
            frame_nodes: vec![frame("root", -1, [0.0; 3]), frame("a", 0, [0.0; 3]), frame("a_dam", 0, [0.0; 3])],
            ..Default::default()
        };
        let m = build_model("a", &d, &[]).unwrap();
        assert_eq!(m.vertices.len(), 3);
        assert_eq!(m.vertices[0].pos[2], 0.0);
    }

    #[test]
    fn lod_suffix_is_stripped() {
        assert_eq!(lod_free_name("GAZ18LAW2_LOD").as_deref(), Some("gaz18law2"));
        assert_eq!(lod_free_name("wall1lod").as_deref(), Some("wall1"));
        assert_eq!(lod_free_name("wall1"), None);
        assert_eq!(lod_free_name("lod"), None);
    }
}

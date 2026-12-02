//! Carga de CJ (modelo con esqueleto + animaciones) desde los archivos del juego del usuario. Sin datos dentro.
//!
//! El modelo (`player.dff` + `player.txd`) se busca en `models/player.img` y en `models/gta3.img`; las animaciones
//! están en `anim/ped.ifp`. Todo se lee en reposo una vez; cada fotograma `pose_vertices` mueve los vértices.

use crate::dff::{self, Atomic, Dff, Skin};
use crate::game::find_ci;
use crate::ifp::{self, Anim};
use crate::img::{self, ImgEntry};
use crate::math;
use crate::rig::{self, Rig};
use crate::viewer::{self, ShowModel};
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

pub struct Character {
    /// Malla en reposo (todas las geometrías con skin juntas), lista para subir a la GPU.
    pub model: ShowModel,
    rig: Rig,
    skin: Skin,
    rest: Vec<[f32; 3]>,
    pub anims: Vec<Anim>,
    /// ¿Hay que invertir los cuaterniones del IFP? Se decide comparando con la pose de reposo.
    pub flip: bool,
    /// Cuánto subir el modelo para que los pies queden en y = 0 (en reposo).
    pub ground_offset: f32,
    pub report: Vec<String>,
}

/// Une varios modelos en uno (índices y texturas desplazados).
pub fn merge_models(parts: Vec<ShowModel>) -> Option<ShowModel> {
    let mut it = parts.into_iter();
    let mut m = it.next()?;
    for p in it {
        let (vo, io, imo) = (m.vertices.len() as u32, m.indices.len() as u32, m.images.len());
        m.vertices.extend(p.vertices);
        m.indices.extend(p.indices.iter().map(|i| i + vo));
        m.batches.extend(p.batches.into_iter().map(|b| viewer::Batch { first_index: b.first_index + io, image: b.image.map(|i| i + imo), ..b }));
        m.images.extend(p.images);
        m.missing.extend(p.missing);
    }
    Some(m)
}

struct Images {
    readers: Vec<(String, BufReader<File>, HashMap<String, ImgEntry>)>,
}

impl Images {
    fn open(game_dir: &Path) -> Self {
        let mut readers = Vec::new();
        for rel in ["models/player.img", "models/gta3.img"] {
            let Some(path) = find_ci(game_dir, rel) else { continue };
            let Ok(f) = File::open(&path) else { continue };
            let mut r = BufReader::new(f);
            let Ok(entries) = img::read_directory(&mut r) else { continue };
            let map = entries.into_iter().map(|e| (e.name.to_ascii_lowercase(), e)).collect();
            readers.push((rel.rsplit('/').next().unwrap_or(rel).to_string(), r, map));
        }
        Self { readers }
    }

    /// Bytes del recurso y nombre del IMG donde estaba.
    fn read(&mut self, name: &str) -> Option<(Vec<u8>, String)> {
        let key = name.to_ascii_lowercase();
        for (img_name, r, map) in self.readers.iter_mut() {
            if let Some(e) = map.get(&key) {
                if e.size < 32 * 1024 * 1024 {
                    if let Ok(b) = img::read_entry(r, e) {
                        return Some((b, img_name.clone()));
                    }
                }
            }
        }
        None
    }
}

pub fn load_character(game_dir: &Path) -> Result<Character, String> {
    let mut imgs = Images::open(game_dir);
    let (dff_bytes, where_dff) = imgs.read("player.dff").ok_or("no se encontro player.dff en player.img ni gta3.img")?;
    let parsed = dff::parse_dff(&dff_bytes).map_err(|e| format!("player.dff: {e}"))?;
    let txd = imgs.read("player.txd").map(|t| t.0);
    let sources: Vec<&[u8]> = txd.as_deref().into_iter().collect();

    let (rig, _) = Rig::new(&parsed)?;
    let mut parts = Vec::new();
    let mut skins: Vec<&Skin> = Vec::new();
    let mut used: Vec<usize> = parsed.atomics.iter().map(|a| a.geometry as usize).collect();
    used.sort_unstable();
    used.dedup();
    if used.is_empty() {
        used = (0..parsed.geometries.len()).collect();
    }
    for gi in used {
        let Some(g) = parsed.geometries.get(gi) else { continue };
        let Some(skin) = g.skin.as_ref().filter(|s| s.indices.len() == g.positions.len()) else { continue };
        let tmp = Dff { atomics: vec![Atomic { frame: 0, geometry: 0 }], geometries: vec![g.clone()], ..Default::default() };
        if let Ok(m) = viewer::build_model("player", &tmp, &sources) {
            if m.vertices.len() == g.positions.len() {
                parts.push(m);
                skins.push(skin);
            }
        }
    }
    if parts.is_empty() {
        return Err("player.dff no tiene geometrias con skin utilizables".into());
    }
    let skin = Skin {
        num_bones: rig.bone_count(),
        indices: skins.iter().flat_map(|s| s.indices.iter().copied()).collect(),
        weights: skins.iter().flat_map(|s| s.weights.iter().copied()).collect(),
        inverse: Vec::new(),
    };
    let geoms = parts.len();
    let model = merge_models(parts).ok_or("sin partes")?;
    let rest: Vec<[f32; 3]> = model.vertices.iter().map(|v| v.pos).collect();

    let mut report = vec![format!(
        "CJ: PLAYER.DFF EN {}. {} GEOMETRIAS CON SKIN, {} VERT, {} TRI, {} HUESOS, {} TEXTURAS{}",
        where_dff.to_ascii_uppercase(),
        geoms,
        model.vertices.len(),
        model.indices.len() / 3,
        rig.bone_count(),
        model.images.len(),
        if txd.is_none() { " (SIN PLAYER.TXD)" } else { "" }
    )];
    if !model.missing.is_empty() {
        let mut m = model.missing.clone();
        m.sort();
        m.dedup();
        report.push(format!("CJ SIN TEXTURA: {}", m.into_iter().take(8).collect::<Vec<_>>().join(" ").to_ascii_uppercase()));
    }

    let (anims, flip) = match find_ci(game_dir, "anim/ped.ifp").map(std::fs::read) {
        None => {
            report.push("ANIMACIONES: NO SE ENCONTRO ANIM/PED.IFP".into());
            (Vec::new(), false)
        }
        Some(Err(e)) => {
            report.push(format!("ANIMACIONES: ERROR {e}"));
            (Vec::new(), false)
        }
        Some(Ok(bytes)) => match ifp::parse_ifp(&bytes) {
            Err(e) => {
                report.push(format!("ANIMACIONES: ERROR {e}"));
                (Vec::new(), false)
            }
            Ok((anims, err)) => {
                let (plain, flipped) = rig.convention_errors(&anims);
                let flip = flipped < plain;
                report.push(format!("ANIMACIONES: {} LEIDAS. ERROR CONTRA REPOSO: NORMAL {:.0} GRADOS, INVERTIDO {:.0} GRADOS (USO {})", anims.len(), plain, flipped, if flip { "INVERTIDO" } else { "NORMAL" }));
                if let Some(e) = err {
                    report.push(format!("ANIMACIONES CON FALLO, PRIMERA: {}", e.to_ascii_uppercase()));
                }
                (anims, flip)
            }
        },
    };

    let mut c = Character { model, rig, skin, rest, anims, flip, ground_offset: 0.0, report };
    let mut out = Vec::new();
    c.pose_vertices(None, 0.0, &mut out);
    let min_z = out.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
    c.ground_offset = if min_z.is_finite() { -min_z } else { 0.0 };
    Ok(c)
}

impl Character {
    pub fn find_anim(&self, name: &str) -> Option<usize> {
        self.anims.iter().position(|a| a.name.eq_ignore_ascii_case(name))
    }

    /// Posiciones de todos los vértices para la animación `anim` en el instante `t` (`None` = reposo).
    pub fn pose_vertices(&self, anim: Option<usize>, t: f32, out: &mut Vec<[f32; 3]>) {
        let pose = anim.and_then(|i| self.anims.get(i)).map(|a| (a, t, self.flip));
        let bones = self.rig.bone_matrices(pose);
        rig::skin_vertices(&self.rest, &self.skin, &bones, out);
    }

    pub fn anim_duration(&self, anim: usize) -> f32 {
        self.anims.get(anim).map(|a| a.duration).unwrap_or(0.0)
    }
}

/// Matriz que lleva el modelo del personaje (pies en z = 0 tras `ground_offset`) al mundo: mira hacia `yaw`
/// (el modelo mira hacia +Y en reposo).
pub fn world_matrix(pos: [f32; 3], yaw: f32, ground_offset: f32) -> math::Mat4 {
    math::mul(&math::translation(pos[0], pos[1], pos[2] + ground_offset), &math::rotation_z(yaw - std::f32::consts::FRAC_PI_2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::{Batch, Image, Vertex};

    fn part(n: u32, img: Option<usize>) -> ShowModel {
        let v = |x: f32| Vertex { pos: [x, 0.0, 0.0], uv: [0.0; 2], color: [255; 4] };
        ShowModel {
            name: "p".into(),
            vertices: (0..n).map(|i| v(i as f32)).collect(),
            indices: vec![0, 1, 2],
            batches: vec![Batch { first_index: 0, index_count: 3, image: img, color: [255; 4] }],
            images: img.map(|_| vec![Image { name: "t".into(), width: 1, height: 1, rgba: vec![0; 4] }]).unwrap_or_default(),
            center: [0.0; 3],
            radius: 1.0,
            missing: vec![],
            debug: String::new(),
        }
    }

    #[test]
    fn merging_offsets_indices_batches_and_textures() {
        let m = merge_models(vec![part(4, Some(0)), part(5, Some(0)), part(3, None)]).unwrap();
        assert_eq!(m.vertices.len(), 12);
        assert_eq!(m.indices, vec![0, 1, 2, 4, 5, 6, 9, 10, 11]);
        assert_eq!(m.images.len(), 2);
        assert_eq!(m.batches.iter().map(|b| (b.first_index, b.image)).collect::<Vec<_>>(), vec![(0, Some(0)), (3, Some(1)), (6, None)]);
        assert!(merge_models(vec![]).is_none());
    }

    #[test]
    fn missing_game_files_give_a_clear_error() {
        let e = load_character(Path::new("/no/existe")).err().unwrap();
        assert!(e.contains("player.dff"), "{e}");
    }

    #[test]
    fn world_matrix_places_and_turns_the_model() {
        // Con yaw = 0 (mira a +X) el frente del modelo (+Y) acaba en +X.
        let m = world_matrix([10.0, 20.0, 5.0], 0.0, 0.9);
        let p = math::transform(&m, [0.0, 1.0, 0.0, 1.0]);
        assert!((p[0] - 11.0).abs() < 1e-4 && (p[1] - 20.0).abs() < 1e-4 && (p[2] - 5.9).abs() < 1e-4, "{p:?}");
    }
}

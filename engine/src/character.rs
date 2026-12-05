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

/// Skinning de una pieza del cuerpo: sus vértices en la malla unida, sus huesos (ids de hueso y matrices inversas propias).
struct PartSkin {
    label: String,
    start: usize,
    skin: Skin,
    ids: Vec<i32>,
    inverse: Vec<math::Mat4>,
}

pub struct Character {
    /// Malla en reposo (todas las geometrías con skin juntas), lista para subir a la GPU.
    pub model: ShowModel,
    rig: Rig,
    parts: Vec<PartSkin>,
    rest: Vec<[f32; 3]>,
    /// Variantes de forma del cuerpo (morph targets unidos de todas las piezas) y la que está activa.
    variants: Vec<Vec<[f32; 3]>>,
    pub body: usize,
    pub anims: Vec<Anim>,
    /// ¿Hay que invertir los cuaterniones del IFP? Se decide comparando con la pose de reposo.
    pub flip: bool,
    /// Cuánto subir el modelo para que los pies queden en y = 0 (en reposo).
    pub ground_offset: f32,
    pub report: Vec<String>,
}

pub use crate::viewer::merge_models;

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

    /// Nombres (en minúsculas) de los recursos de un IMG con esa extensión.
    fn names(&self, img_name: &str, ext: &str) -> Vec<String> {
        let mut v: Vec<String> = self
            .readers
            .iter()
            .filter(|(n, _, _)| n.eq_ignore_ascii_case(img_name))
            .flat_map(|(_, _, m)| m.keys().filter(|k| k.ends_with(ext)).cloned())
            .collect();
        v.sort();
        v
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

fn c_variants_report(report: &mut Vec<String>, targets: &[(Vec<[f32; 3]>, Vec<Vec<[f32; 3]>>)], names: &[String]) {
    let per: Vec<String> = targets.iter().zip(names).map(|((_, e), n)| format!("{}:{}", n.trim_end_matches(".dff"), e.len() + 1)).collect();
    report.push(format!("CJ VARIANTES DE CUERPO POR PIEZA: {}", per.join(" ").to_ascii_uppercase()));
}

pub fn load_character(game_dir: &Path) -> Result<Character, String> {
    let mut imgs = Images::open(game_dir);
    let (dff_bytes, where_dff) = imgs.read("player.dff").ok_or("no se encontro player.dff en player.img ni gta3.img")?;
    let parsed = dff::parse_dff(&dff_bytes).map_err(|e| format!("player.dff: {e}"))?;
    let txd = imgs.read("player.txd").map(|t| t.0);
    let (rig, _) = Rig::new(&parsed)?;

    // El player.dff de gta3.img es solo el esqueleto (con una malla mínima). El cuerpo de CJ está en player.img,
    // repartido en piezas (cabeza, torso, piernas...). Se buscan por nombre.
    let player_dffs = imgs.names("player.img", ".dff");
    let mut part_names: Vec<String> = Vec::new();
    for key in ["head", "torso", "legs", "hands", "shoes", "shoe"] {
        let exact = format!("{key}.dff");
        let found = player_dffs.iter().find(|n| **n == exact).or_else(|| player_dffs.iter().find(|n| n.starts_with(key)));
        if let Some(n) = found {
            if !part_names.contains(n) {
                part_names.push(n.clone());
            }
        }
    }
    let mut dffs: Vec<(String, Dff, Option<Vec<u8>>)> = Vec::new();
    for n in &part_names {
        let Some((bytes, _)) = imgs.read(n) else { continue };
        let Ok(d) = dff::parse_dff(&bytes) else { continue };
        let stem = n.trim_end_matches(".dff");
        let txd = imgs.read(&format!("{stem}.txd")).or_else(|| imgs.read("player.txd")).map(|t| t.0);
        dffs.push((n.clone(), d, txd));
    }
    let using_parts = !dffs.is_empty();
    // Las texturas están repartidas en muchos TXD de player.img: se indexa qué textura trae cada uno.
    let mut tex_index: Vec<(String, String)> = Vec::new();
    for n in imgs.names("player.img", ".txd") {
        let Some((bytes, _)) = imgs.read(&n) else { continue };
        if let Ok(infos) = crate::txd::parse_txd(&bytes) {
            tex_index.extend(infos.into_iter().map(|i| (i.name.to_ascii_lowercase(), n.clone())));
        }
    }
    // Materiales sin textura en el archivo: el juego les pone la ropa por código. Aquí se asume una textura por pieza.
    let mut material_info = Vec::new();
    let mut guessed: Vec<String> = Vec::new();
    for (label, d, _) in dffs.iter_mut() {
        let stem = label.trim_end_matches(".dff").to_string();
        let total: usize = d.geometries.iter().map(|g| g.materials.len()).sum();
        let textured: usize = d.geometries.iter().flat_map(|g| g.materials.iter()).filter(|m| m.texture.is_some()).count();
        material_info.push(format!("{stem}:{textured}/{total}"));
        if textured == 0 && total > 0 {
            let keys: &[&str] = match stem.as_str() {
                "head" => &["player_face", "face", "head"],
                "torso" => &["player_torso", "torso"],
                "legs" => &["player_legs", "legs"],
                "hands" => &["player_hands", "hands", "hand"],
                _ => &["player_feet", "feet", "shoe", "foot"],
            };
            let mut pick = keys.iter().find_map(|k| tex_index.iter().find(|(t, _)| t == k).or_else(|| tex_index.iter().find(|(t, _)| t.contains(k))));
            if pick.is_none() && stem == "hands" {
                // Las manos llevan el mismo tono de piel que el torso.
                pick = ["player_torso", "torso"].iter().find_map(|k| tex_index.iter().find(|(t, _)| t == k).or_else(|| tex_index.iter().find(|(t, _)| t.contains(k))));
            }
            if let Some((t, _)) = pick {
                for g in d.geometries.iter_mut() {
                    for m in g.materials.iter_mut().filter(|m| m.texture.is_none()) {
                        m.texture = Some(t.clone());
                    }
                }
                guessed.push(format!("{stem}={t}"));
            }
        }
    }
    let needed: std::collections::HashSet<String> = dffs.iter().flat_map(|(_, d, _)| d.geometries.iter().flat_map(|g| g.materials.iter().filter_map(|m| m.texture.as_ref().map(|t| t.to_ascii_lowercase())))).collect();
    let mut txd_store: Vec<Vec<u8>> = Vec::new();
    let mut loaded_txds: Vec<String> = Vec::new();
    for t in &needed {
        let Some((_, file)) = tex_index.iter().find(|(n, _)| n == t) else { continue };
        if loaded_txds.contains(file) {
            continue;
        }
        if let Some((bytes, _)) = imgs.read(file) {
            txd_store.push(bytes);
            loaded_txds.push(file.clone());
        }
    }
    let key_textures: Vec<String> = tex_index.iter().map(|(t, _)| t.as_str()).filter(|t| ["torso", "legs", "face", "feet", "hand", "head"].iter().any(|k| t.contains(k))).take(14).map(|t| t.to_string()).collect();
    let mut parts = Vec::new();
    let mut part_skins: Vec<PartSkin> = Vec::new();
    let mut part_targets: Vec<(Vec<[f32; 3]>, Vec<Vec<[f32; 3]>>)> = Vec::new();
    let mut total_verts = 0usize;
    for (label, d, t) in &dffs {
        let sources: Vec<&[u8]> = txd_store.iter().map(|v| v.as_slice()).chain(t.as_deref()).collect();
        let mut used: Vec<usize> = d.atomics.iter().map(|a| a.geometry as usize).collect();
        used.sort_unstable();
        used.dedup();
        if used.is_empty() {
            used = (0..d.geometries.len()).collect();
        }
        for gi in used {
            let Some(g) = d.geometries.get(gi) else { continue };
            let Some(skin) = g.skin.as_ref().filter(|s| s.indices.len() == g.positions.len()) else { continue };
            let tmp = Dff { atomics: vec![Atomic { frame: 0, geometry: 0 }], geometries: vec![g.clone()], ..Default::default() };
            if let Ok(m) = viewer::build_model(label, &tmp, &sources) {
                if m.vertices.len() == g.positions.len() {
                    let mut ids: Vec<i32> = d.frame_nodes.iter().map(|f| &f.hierarchy).find(|h| !h.is_empty()).cloned().unwrap_or_default().into_iter().take(skin.num_bones).collect();
                    let mut inverse: Vec<math::Mat4> = skin.inverse.iter().take(ids.len()).map(rig::mat_from_16).collect();
                    if ids.len() < skin.num_bones || inverse.len() < ids.len() {
                        // La pieza no trae su propia jerarquía: se usa la del esqueleto.
                        ids = rig.bone_ids().to_vec();
                        inverse = rig.inverses().to_vec();
                    }
                    part_skins.push(PartSkin { label: label.trim_end_matches(".dff").to_string(), start: total_verts, skin: skin.clone(), ids, inverse });
                    total_verts += m.vertices.len();
                    part_targets.push((g.positions.clone(), g.extra_targets.clone()));
                    parts.push(m);
                }
            }
        }
    }
    if parts.is_empty() {
        return Err(format!("sin geometrias con skin utilizables (piezas buscadas: {})", if part_names.is_empty() { "ninguna encontrada".into() } else { part_names.join(" ") }));
    }
    let geoms = parts.len();
    let model = merge_models(parts).ok_or("sin partes")?;
    let rest: Vec<[f32; 3]> = model.vertices.iter().map(|v| v.pos).collect();
    let variant_count = 1 + part_targets.iter().map(|(_, e)| e.len()).max().unwrap_or(0);
    let variants: Vec<Vec<[f32; 3]>> = (0..variant_count).map(|k| part_targets.iter().flat_map(|(base, extra)| if k == 0 { base.clone() } else { extra.get(k - 1).cloned().unwrap_or_else(|| base.clone()) }).collect()).collect();
    // Con 3 o más variantes se supone 0 = normal, 1 = gordo, 2 = musculoso (se puede cambiar en pantalla).
    let body = if variant_count >= 3 { 2 } else { variant_count - 1 };
    let rest = variants.get(body).filter(|v| v.len() == rest.len()).cloned().unwrap_or(rest);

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
    report.push(format!("CJ MATERIALES CON TEXTURA: {}", material_info.join(" ").to_ascii_uppercase()));
    if !guessed.is_empty() {
        report.push(format!("CJ TEXTURAS ASUMIDAS: {}", guessed.join(" ").to_ascii_uppercase()));
    }
    report.push(format!("CJ TEXTURAS DE PLAYER.IMG ({} EN TOTAL): {}", tex_index.len(), key_textures.join(" ").to_ascii_uppercase()));
    report.push(if using_parts { format!("CJ PIEZAS DE PLAYER.IMG: {}", part_names.join(" ").to_ascii_uppercase()) } else { "CJ: NO SE ENCONTRARON PIEZAS EN PLAYER.IMG (SE USA PLAYER.DFF)".into() });
    report.push(format!("PLAYER.IMG DFF ({}): {}", player_dffs.len(), player_dffs.iter().take(60).map(|n| n.trim_end_matches(".dff")).collect::<Vec<_>>().join(" ").to_ascii_uppercase()));
    if !model.missing.is_empty() {
        let mut m = model.missing.clone();
        m.sort();
        m.dedup();
        report.push(format!("CJ SIN TEXTURA: {}", m.into_iter().take(8).collect::<Vec<_>>().join(" ").to_ascii_uppercase()));
    }

    let mut rig = rig;
    // Se rehace el reposo del esqueleto con las matrices de enlace de las piezas del cuerpo: así CJ no sale deformado.
    let mut binds: Vec<(i32, math::Mat4)> = Vec::new();
    for p in &part_skins {
        binds.extend(p.ids.iter().copied().zip(p.inverse.iter().copied()));
    }
    let rebound = rig.rebind(&binds);
    report.push(format!("CJ: ESQUELETO REHECHO CON LA MALLA ({rebound} HUESOS)"));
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
                report.push(format!("ANIMACIONES: ERROR {e}  ({} BYTES)", bytes.len()));
                for row in bytes.chunks(24).take(8) {
                    report.push(format!("  {}", row.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")));
                }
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

    c_variants_report(&mut report, &part_targets, &part_names);
    let mut c = Character { model, rig, parts: part_skins, rest, variants, body, anims, flip, ground_offset: 0.0, report };
    // Comprobación: en reposo cada pieza debe quedar donde está en el archivo. Si no, se prueban los huesos del esqueleto.
    let world = c.rig.world(None);
    let mut dev_text = Vec::new();
    for i in 0..c.parts.len() {
        let start = c.parts[i].start;
        let end = c.parts.get(i + 1).map_or(c.rest.len(), |n| n.start);
        let deviation = |ids: &[i32], inv: &[math::Mat4]| -> f32 {
            let bones = c.rig.bone_matrices_for(&world, ids, inv);
            let mut tmp = Vec::new();
            rig::skin_vertices(&c.rest[start..end], &c.parts[i].skin, &bones, &mut tmp);
            tmp.iter().zip(&c.rest[start..end]).map(|(a, b)| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()).fold(0.0f32, f32::max)
        };
        let own = deviation(&c.parts[i].ids, &c.parts[i].inverse);
        let alt = deviation(c.rig.bone_ids(), c.rig.inverses());
        let used = if alt + 1e-4 < own {
            c.parts[i].ids = c.rig.bone_ids().to_vec();
            c.parts[i].inverse = c.rig.inverses().to_vec();
            alt
        } else {
            own
        };
        dev_text.push(format!("{} {:.2}{}", c.parts[i].label.to_ascii_uppercase(), used, if alt + 1e-4 < own { "*" } else { "" }));
    }
    c.report.push(format!("CJ DESVIO EN REPOSO (M, * = HUESOS DEL ESQUELETO): {}", dev_text.join(" ")));
    let mut out = Vec::new();
    c.pose_vertices(None, 0.0, &mut out);
    let min_z = out.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
    c.ground_offset = if min_z.is_finite() { -min_z } else { 0.0 };
    Ok(c)
}

impl Character {
    pub fn body_count(&self) -> usize {
        self.variants.len()
    }

    /// Cambia la forma del cuerpo (0 = primera variante...). Los vértices se recalculan en el siguiente fotograma.
    pub fn set_body(&mut self, k: usize) {
        if let Some(v) = self.variants.get(k).filter(|v| v.len() == self.rest.len()) {
            self.rest = v.clone();
            self.body = k;
        }
    }

    /// Líneas cortas del informe de CJ para ver en el mapa (piezas, vértices, texturas que faltan).
    pub fn summary(&self) -> Vec<String> {
        self.report.iter().filter(|l| l.starts_with("CJ:") || l.starts_with("CJ VARIANTES") || l.starts_with("CJ DESVIO") || l.starts_with("CJ TEXTURAS ASUMIDAS") || l.starts_with("ANIMACIONES:")).cloned().collect()
    }

    pub fn find_anim(&self, name: &str) -> Option<usize> {
        self.anims.iter().position(|a| a.name.eq_ignore_ascii_case(name))
    }

    /// Posiciones de todos los vértices para la animación `anim` en el instante `t` (`None` = reposo).
    pub fn pose_vertices(&self, anim: Option<usize>, t: f32, out: &mut Vec<[f32; 3]>) {
        let pose = anim.and_then(|i| self.anims.get(i)).map(|a| (a, t, self.flip));
        let world = self.rig.world(pose);
        out.clear();
        let mut tmp = Vec::new();
        for (i, p) in self.parts.iter().enumerate() {
            let end = self.parts.get(i + 1).map_or(self.rest.len(), |n| n.start);
            let bones = self.rig.bone_matrices_for(&world, &p.ids, &p.inverse);
            rig::skin_vertices(&self.rest[p.start..end], &p.skin, &bones, &mut tmp);
            out.extend_from_slice(&tmp);
        }
    }

    /// Cuánto subir el modelo para que los pies toquen el suelo con esta animación: se toma el punto más bajo en
    /// varios instantes y se usa la mediana (así un pie levantado al caminar no cuenta).
    pub fn anim_offset(&self, anim: Option<usize>) -> f32 {
        let Some(a) = anim.and_then(|i| self.anims.get(i)) else { return self.ground_offset };
        let mut mins = Vec::new();
        let mut out = Vec::new();
        for k in 0..6 {
            self.pose_vertices(anim, a.duration * k as f32 / 6.0, &mut out);
            let m = out.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
            if m.is_finite() {
                mins.push(m);
            }
        }
        mins.sort_by(|x, y| x.total_cmp(y));
        mins.get(mins.len() / 2).map_or(self.ground_offset, |m| -m)
    }

    /// Alturas (metros sobre el suelo) de cada pieza con las posiciones dadas, para diagnóstico en pantalla.
    pub fn heights(&self, verts: &[[f32; 3]], offset: f32) -> String {
        let mut s = String::from("ALTURAS CJ:");
        for (i, p) in self.parts.iter().enumerate() {
            let end = self.parts.get(i + 1).map_or(verts.len(), |n| n.start).min(verts.len());
            let slice = verts.get(p.start..end).unwrap_or(&[]);
            let lo = slice.iter().map(|v| v[2]).fold(f32::MAX, f32::min) + offset;
            let hi = slice.iter().map(|v| v[2]).fold(f32::MIN, f32::max) + offset;
            s.push_str(&format!(" {} {:.2} A {:.2}", p.label.to_ascii_uppercase(), lo, hi));
        }
        s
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

/// Diferencia de ángulos `a - b` llevada a (-PI, PI].
pub fn angle_diff(a: f32, b: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let mut d = (a - b) % TAU;
    if d > PI {
        d -= TAU;
    } else if d <= -PI {
        d += TAU;
    }
    d
}

/// Gira `cur` hacia `target` por el camino corto, como mucho `max_step` radianes.
pub fn turn_toward(cur: f32, target: f32, max_step: f32) -> f32 {
    cur + angle_diff(target, cur).clamp(-max_step, max_step)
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

    #[test]
    fn angles_turn_the_short_way() {
        use std::f32::consts::PI;
        assert!((angle_diff(0.1, 2.0 * PI - 0.1) - 0.2).abs() < 1e-4);
        assert!((angle_diff(2.0 * PI - 0.1, 0.1) + 0.2).abs() < 1e-4);
        assert!((turn_toward(0.0, 3.0, 0.5) - 0.5).abs() < 1e-6);
        assert!((turn_toward(0.0, -3.0, 0.5) + 0.5).abs() < 1e-6);
        assert!((turn_toward(0.0, 0.2, 0.5) - 0.2).abs() < 1e-6);
        // Cruzar el salto de 2*PI no da la vuelta larga.
        assert!(turn_toward(6.2, 0.1, 0.3) > 6.2);
    }
}

//! Esqueleto de un modelo animado (CJ): jerarquía de frames del DFF, pose a partir de una animación IFP y
//! skinning por CPU. Código puro (sin GPU).
//!
//! Convenciones: las matrices del archivo (frames y matrices inversas de huesos) guardan "derecha, arriba,
//! adelante, posición" como filas; en `math::Mat4` (columnas) esas filas pasan a ser las columnas.

use crate::dff::{Dff, FrameNode, Skin};
use crate::ifp::{Anim, Key};
use crate::math::{self, Mat4};
use std::collections::HashMap;

pub struct Rig {
    frames: Vec<FrameNode>,
    /// Frame de cada hueso del skinning (en el orden de los índices de hueso de los vértices).
    bone_frames: Vec<usize>,
    inverse: Vec<Mat4>,
    frame_of_bone_id: HashMap<i32, usize>,
    ids: Vec<i32>,
}

pub fn mat_from_rows(rot: [f32; 9], pos: [f32; 3]) -> Mat4 {
    [[rot[0], rot[1], rot[2], 0.0], [rot[3], rot[4], rot[5], 0.0], [rot[6], rot[7], rot[8], 0.0], [pos[0], pos[1], pos[2], 1.0]]
}

/// Las cuartas componentes de cada fila son relleno en el archivo: se fuerzan a 0, 0, 0, 1.
pub fn mat_from_16(s: &[f32; 16]) -> Mat4 {
    [[s[0], s[1], s[2], 0.0], [s[4], s[5], s[6], 0.0], [s[8], s[9], s[10], 0.0], [s[12], s[13], s[14], 1.0]]
}

/// Cuaternión (x, y, z, w) de la parte de rotación de una matriz de columnas.
pub fn quat_from_mat(m: &Mat4) -> [f32; 4] {
    let (r00, r10, r20) = (m[0][0], m[0][1], m[0][2]);
    let (r01, r11, r21) = (m[1][0], m[1][1], m[1][2]);
    let (r02, r12, r22) = (m[2][0], m[2][1], m[2][2]);
    let tr = r00 + r11 + r22;
    let q = if tr > 0.0 {
        let s = (tr + 1.0).sqrt() * 2.0;
        [(r21 - r12) / s, (r02 - r20) / s, (r10 - r01) / s, 0.25 * s]
    } else if r00 > r11 && r00 > r22 {
        let s = (1.0 + r00 - r11 - r22).sqrt() * 2.0;
        [0.25 * s, (r01 + r10) / s, (r02 + r20) / s, (r21 - r12) / s]
    } else if r11 > r22 {
        let s = (1.0 + r11 - r00 - r22).sqrt() * 2.0;
        [(r01 + r10) / s, 0.25 * s, (r12 + r21) / s, (r02 - r20) / s]
    } else {
        let s = (1.0 + r22 - r00 - r11).sqrt() * 2.0;
        [(r02 + r20) / s, (r12 + r21) / s, 0.25 * s, (r10 - r01) / s]
    };
    normalize(q)
}

fn normalize(q: [f32; 4]) -> [f32; 4] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if n < 1e-9 {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        [q[0] / n, q[1] / n, q[2] / n, q[3] / n]
    }
}

fn conj(q: [f32; 4]) -> [f32; 4] {
    [-q[0], -q[1], -q[2], q[3]]
}

/// Ángulo (grados) entre dos rotaciones dadas como cuaterniones.
pub fn angle_between(a: [f32; 4], b: [f32; 4]) -> f32 {
    let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]).abs().min(1.0);
    2.0 * d.acos().to_degrees()
}

/// Cuaternión y traslación de una animación en el instante `t` (en bucle). Interpolación lineal normalizada.
fn sample(keys: &[Key], t: f32) -> Option<([f32; 4], Option<[f32; 3]>)> {
    let last = keys.last()?;
    if keys.len() == 1 || last.time <= 0.0 {
        return Some((normalize(keys[0].rot), keys[0].pos));
    }
    let t = t.rem_euclid(last.time);
    let i = keys.iter().rposition(|k| k.time <= t).unwrap_or(0);
    let (a, b) = (&keys[i], keys.get(i + 1).unwrap_or(&keys[i]));
    let span = b.time - a.time;
    let f = if span > 1e-6 { ((t - a.time) / span).clamp(0.0, 1.0) } else { 0.0 };
    // Camino corto: si los cuaterniones apuntan en sentidos opuestos se invierte uno.
    let dot = a.rot[0] * b.rot[0] + a.rot[1] * b.rot[1] + a.rot[2] * b.rot[2] + a.rot[3] * b.rot[3];
    let sg = if dot < 0.0 { -1.0 } else { 1.0 };
    let q = normalize([0, 1, 2, 3].map(|k| a.rot[k] * (1.0 - f) + b.rot[k] * f * sg));
    let pos = match (a.pos, b.pos) {
        (Some(p), Some(r)) => Some([0, 1, 2].map(|k| p[k] * (1.0 - f) + r[k] * f)),
        (p, r) => p.or(r),
    };
    Some((q, pos))
}

impl Rig {
    /// Construye el esqueleto con la jerarquía HAnim del DFF y el skin de su primera geometría animada.
    pub fn new(d: &Dff) -> Result<(Rig, usize), String> {
        let (gi, skin) = d.geometries.iter().enumerate().find_map(|(i, g)| g.skin.as_ref().map(|s| (i, s))).ok_or("el modelo no tiene datos de skin")?;
        let hierarchy = d.frame_nodes.iter().map(|f| &f.hierarchy).find(|h| !h.is_empty()).ok_or("el modelo no tiene jerarquia de huesos (HAnim)")?;
        let mut frame_of_bone_id = HashMap::new();
        for (i, f) in d.frame_nodes.iter().enumerate() {
            if let Some(id) = f.bone_id {
                frame_of_bone_id.entry(id).or_insert(i);
            }
        }
        if skin.num_bones > hierarchy.len() || skin.inverse.len() < skin.num_bones {
            return Err(format!("el skin usa {} huesos y la jerarquia tiene {}", skin.num_bones, hierarchy.len()));
        }
        let mut bone_frames = Vec::new();
        for id in hierarchy.iter().take(skin.num_bones) {
            bone_frames.push(*frame_of_bone_id.get(id).ok_or_else(|| format!("hueso {id} sin frame"))?);
        }
        let inverse = skin.inverse.iter().take(skin.num_bones).map(mat_from_16).collect();
        let ids = hierarchy.iter().take(skin.num_bones).copied().collect();
        Ok((Rig { frames: d.frame_nodes.clone(), bone_frames, inverse, frame_of_bone_id, ids }, gi))
    }

    /// Rehace la pose de reposo del esqueleto a partir de las matrices inversas de enlace (bind) de una malla:
    /// el mundo de cada hueso en reposo es la inversa de su matriz, y de ahí sale su matriz local respecto al padre.
    /// Así el reposo coincide exactamente con la malla; las animaciones solo sustituyen rotaciones sobre esa base.
    pub fn rebind(&mut self, binds: &[(i32, Mat4)]) -> usize {
        let mut bind_world: HashMap<i32, Mat4> = HashMap::new();
        for (id, inv) in binds {
            if let Some(w) = math::invert_affine(inv) {
                bind_world.entry(*id).or_insert(w);
            }
        }
        let mut rest_world: Vec<Mat4> = Vec::with_capacity(self.frames.len());
        let mut changed = 0;
        for i in 0..self.frames.len() {
            let parent_world = if self.frames[i].parent >= 0 && (self.frames[i].parent as usize) < i { Some(rest_world[self.frames[i].parent as usize]) } else { None };
            let target = self.frames[i].bone_id.and_then(|id| bind_world.get(&id).copied());
            let world = match target {
                Some(w) => {
                    let local = match parent_world.and_then(|p| math::invert_affine(&p)) {
                        Some(pi) => math::mul(&pi, &w),
                        None => w,
                    };
                    let f = &mut self.frames[i];
                    f.rot = [local[0][0], local[0][1], local[0][2], local[1][0], local[1][1], local[1][2], local[2][0], local[2][1], local[2][2]];
                    f.pos = [local[3][0], local[3][1], local[3][2]];
                    changed += 1;
                    w
                }
                None => {
                    let local = mat_from_rows(self.frames[i].rot, self.frames[i].pos);
                    match parent_world {
                        Some(p) => math::mul(&p, &local),
                        None => local,
                    }
                }
            };
            rest_world.push(world);
        }
        changed
    }

    pub fn bone_ids(&self) -> &[i32] {
        &self.ids
    }

    pub fn inverses(&self) -> &[Mat4] {
        &self.inverse
    }

    pub fn bone_count(&self) -> usize {
        self.bone_frames.len()
    }

    /// Matrices de los huesos (listas para multiplicar vértices en reposo). `pose`: animación, instante y si hay que
    /// invertir los cuaterniones del IFP. `None` = pose de reposo del archivo.
    pub fn bone_matrices(&self, pose: Option<(&Anim, f32, bool)>) -> Vec<Mat4> {
        let world = self.world(pose);
        self.bone_frames.iter().zip(&self.inverse).map(|(&fi, inv)| math::mul(&world[fi], inv)).collect()
    }

    /// Matrices de los huesos de OTRA malla (con su propio orden de huesos `ids` y sus matrices inversas) sobre este esqueleto.
    pub fn bone_matrices_for(&self, world: &[Mat4], ids: &[i32], inverse: &[Mat4]) -> Vec<Mat4> {
        ids.iter().zip(inverse).map(|(id, inv)| match self.frame_of_bone_id.get(id) {
            Some(&fi) => math::mul(&world[fi], inv),
            None => math::IDENTITY,
        }).collect()
    }

    /// Transformación al mundo de cada frame para la pose dada (o la de reposo).
    pub fn world(&self, pose: Option<(&Anim, f32, bool)>) -> Vec<Mat4> {
        let n = self.frames.len();
        // Rotación y traslación animadas por frame.
        let mut anim_local: Vec<Option<([f32; 4], Option<[f32; 3]>)>> = vec![None; n];
        if let Some((anim, t, flip)) = pose {
            for node in &anim.nodes {
                if let (Some(&fi), Some((q, mut p))) = (self.frame_of_bone_id.get(&node.bone_id), sample(&node.keys, t)) {
                    // Movimiento de raíz: en las animaciones de caminar/correr los primeros huesos (raíz y pelvis) avanzan
                    // con el paso. El juego se encarga de mover al personaje, así que aquí se quita ese avance horizontal
                    // (la deriva lineal a lo largo del ciclo) y se conserva el balanceo.
                    if self.ids.iter().take(2).any(|id| *id == node.bone_id) {
                        if let (Some(pp), Some(first), Some(last)) = (p.as_mut(), node.keys.first().and_then(|k| k.pos), node.keys.last().and_then(|k| k.pos)) {
                            let dur = node.keys.last().map_or(0.0, |k| k.time);
                            if dur > 1e-6 {
                                let frac = t.rem_euclid(dur) / dur;
                                pp[0] -= (last[0] - first[0]) * frac;
                                pp[1] -= (last[1] - first[1]) * frac;
                            }
                        }
                    }
                    anim_local[fi] = Some((if flip { conj(q) } else { q }, p));
                }
            }
        }
        let mut world: Vec<Mat4> = Vec::with_capacity(n);
        for (i, f) in self.frames.iter().enumerate() {
            let local = match anim_local[i] {
                Some((q, p)) => {
                    let mut m = math::from_quat(q);
                    let p = p.unwrap_or(f.pos);
                    m[3] = [p[0], p[1], p[2], 1.0];
                    m
                }
                None => mat_from_rows(f.rot, f.pos),
            };
            let w = if f.parent >= 0 && (f.parent as usize) < i { math::mul(&world[f.parent as usize], &local) } else { local };
            world.push(w);
        }
        world
    }

    /// Error medio (grados) entre el primer fotograma de las animaciones y la pose de reposo, con y sin invertir los
    /// cuaterniones: sirve para decidir qué convención usa el archivo.
    pub fn convention_errors(&self, anims: &[Anim]) -> (f32, f32) {
        let (mut plain, mut flipped, mut n) = (0.0f32, 0.0f32, 0u32);
        for a in anims.iter().take(40) {
            for node in &a.nodes {
                let (Some(&fi), Some(k)) = (self.frame_of_bone_id.get(&node.bone_id), node.keys.first()) else { continue };
                let f = &self.frames[fi];
                let rest = quat_from_mat(&mat_from_rows(f.rot, f.pos));
                let q = normalize(k.rot);
                plain += angle_between(rest, q);
                flipped += angle_between(rest, conj(q));
                n += 1;
            }
        }
        if n == 0 {
            (0.0, 0.0)
        } else {
            (plain / n as f32, flipped / n as f32)
        }
    }
}

/// Mueve los vértices de reposo con las matrices de los huesos.
pub fn skin_vertices(rest: &[[f32; 3]], skin: &Skin, bones: &[Mat4], out: &mut Vec<[f32; 3]>) {
    out.clear();
    for (i, v) in rest.iter().enumerate() {
        let (Some(idx), Some(w)) = (skin.indices.get(i), skin.weights.get(i)) else {
            out.push(*v);
            continue;
        };
        let (mut acc, mut total) = ([0.0f32; 3], 0.0f32);
        for k in 0..4 {
            if w[k] <= 0.0 {
                continue;
            }
            let Some(b) = bones.get(idx[k] as usize) else { continue };
            let p = math::transform(b, [v[0], v[1], v[2], 1.0]);
            for c in 0..3 {
                acc[c] += p[c] * w[k];
            }
            total += w[k];
        }
        out.push(if total > 1e-4 { [acc[0] / total, acc[1] / total, acc[2] / total] } else { *v });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dff::Geometry;
    use crate::ifp::Node;

    /// Raíz (id 0) en el origen, hueso 1 (id 1) a 1 m en X, hueso 2 (id 2) a 1 m más en X. Matrices inversas coherentes.
    fn arm() -> Dff {
        let id = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        let frames = vec![
            FrameNode { parent: -1, rot: id, pos: [0.0; 3], bone_id: Some(0), hierarchy: vec![0, 1, 2], ..Default::default() },
            FrameNode { parent: 0, rot: id, pos: [1.0, 0.0, 0.0], bone_id: Some(1), ..Default::default() },
            FrameNode { parent: 1, rot: id, pos: [1.0, 0.0, 0.0], bone_id: Some(2), ..Default::default() },
        ];
        let inv = |x: f32| [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -x, 0.0, 0.0, 1.0];
        let skin = Skin { num_bones: 3, indices: vec![[2, 0, 0, 0], [0, 0, 0, 0]], weights: vec![[1.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]], inverse: vec![inv(0.0), inv(1.0), inv(2.0)] };
        Dff { frame_nodes: frames, geometries: vec![Geometry { positions: vec![[2.5, 0.0, 0.0], [0.0, 0.0, 1.0]], skin: Some(skin), ..Default::default() }], ..Default::default() }
    }

    fn rot_anim(bone: i32, q: [f32; 4]) -> Anim {
        let k = |t| Key { time: t, rot: q, pos: None };
        Anim { name: "t".into(), nodes: vec![Node { name: "n".into(), bone_id: bone, keys: vec![k(0.0), k(1.0)] }], duration: 1.0 }
    }

    #[test]
    fn rest_pose_leaves_vertices_where_they_are() {
        let d = arm();
        let (rig, gi) = Rig::new(&d).unwrap();
        let bones = rig.bone_matrices(None);
        let mut out = Vec::new();
        let g = &d.geometries[gi];
        skin_vertices(&g.positions, g.skin.as_ref().unwrap(), &bones, &mut out);
        for (a, b) in out.iter().zip(&g.positions) {
            for k in 0..3 {
                assert!((a[k] - b[k]).abs() < 1e-5, "{out:?}");
            }
        }
    }

    #[test]
    fn rebind_makes_rest_pose_equal_to_the_mesh_bind_pose() {
        let d = arm();
        let (mut rig, gi) = Rig::new(&d).unwrap();
        // Se desplaza el esqueleto de reposo (como si el archivo del esqueleto no coincidiera con la malla)...
        for f in rig.frames.iter_mut() {
            f.pos[0] += 3.0;
        }
        let binds: Vec<(i32, Mat4)> = rig.ids.iter().copied().zip(d.geometries[gi].skin.as_ref().unwrap().inverse.iter().map(mat_from_16)).collect();
        assert!(rig.rebind(&binds) > 0);
        let bones = rig.bone_matrices(None);
        let g = &d.geometries[gi];
        let mut out = Vec::new();
        skin_vertices(&g.positions, g.skin.as_ref().unwrap(), &bones, &mut out);
        for (a, b) in out.iter().zip(&g.positions) {
            for k in 0..3 {
                assert!((a[k] - b[k]).abs() < 1e-4, "{out:?}");
            }
        }
    }

    #[test]
    fn rotating_a_bone_moves_what_it_carries() {
        let d = arm();
        let (rig, gi) = Rig::new(&d).unwrap();
        // Hueso 1 girado 90 grados sobre Z: el vértice 0 (pegado al hueso 2, a 1.5 m del hueso 1) gira alrededor del hueso 1.
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let a = rot_anim(1, [0.0, 0.0, s, s]);
        let bones = rig.bone_matrices(Some((&a, 0.0, false)));
        let mut out = Vec::new();
        let g = &d.geometries[gi];
        skin_vertices(&g.positions, g.skin.as_ref().unwrap(), &bones, &mut out);
        // Hueso 1 en (1,0,0). El vértice estaba a +1.5 en X del hueso 1; tras girar 90 grados queda a +1.5 en Y.
        assert!((out[0][0] - 1.0).abs() < 1e-4 && (out[0][1] - 1.5).abs() < 1e-4, "{out:?}");
        // El vértice 1 depende solo de la raíz: no se mueve.
        assert!((out[1][2] - 1.0).abs() < 1e-5 && out[1][0].abs() < 1e-5);
    }

    #[test]
    fn root_forward_motion_is_removed_but_vertical_bob_stays() {
        let d = arm();
        let (rig, gi) = Rig::new(&d).unwrap();
        // La raíz (hueso 0) avanza 4 m en X a lo largo de 2 s y sube y baja 0.2 m en Z.
        let key = |t: f32, x: f32, z: f32| Key { time: t, rot: [0.0, 0.0, 0.0, 1.0], pos: Some([x, 0.0, z]) };
        let a = Anim { name: "walk".into(), nodes: vec![Node { name: "Root".into(), bone_id: 0, keys: vec![key(0.0, 0.0, 0.0), key(1.0, 2.0, 0.2), key(2.0, 4.0, 0.0)] }], duration: 2.0 };
        let g = &d.geometries[gi];
        let at = |t: f32| {
            let bones = rig.bone_matrices(Some((&a, t, false)));
            let mut out = Vec::new();
            skin_vertices(&g.positions, g.skin.as_ref().unwrap(), &bones, &mut out);
            out[1]
        };
        let (p0, p1, p2) = (at(0.0), at(1.0), at(1.9));
        assert!((p0[0] - p1[0]).abs() < 1e-4 && (p0[0] - p2[0]).abs() < 1e-4, "no avanza: {p0:?} {p1:?} {p2:?}");
        assert!((p1[2] - p0[2] - 0.2).abs() < 1e-4, "el balanceo vertical se conserva");
    }

    #[test]
    fn convention_detection_prefers_the_matching_one() {
        let mut d = arm();
        // Reposo del hueso 1 girado 90 grados sobre Z (filas: derecha = (0,1,0), arriba = (-1,0,0)).
        d.frame_nodes[1].rot = [0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let (rig, _) = Rig::new(&d).unwrap();
        let rest = quat_from_mat(&mat_from_rows(d.frame_nodes[1].rot, [0.0; 3]));
        let direct = rot_anim(1, rest);
        let (plain, flipped) = rig.convention_errors(&[direct]);
        assert!(plain < 1.0 && flipped > 80.0, "{plain} {flipped}");
        let stored_conj = rot_anim(1, conj(rest));
        let (plain, flipped) = rig.convention_errors(&[stored_conj]);
        assert!(flipped < 1.0 && plain > 80.0, "{plain} {flipped}");
    }

    #[test]
    fn sampling_interpolates_loops_and_takes_the_short_way() {
        let keys = vec![Key { time: 0.0, rot: [0.0, 0.0, 0.0, 1.0], pos: Some([0.0; 3]) }, Key { time: 2.0, rot: [0.0, 0.0, 0.0, -1.0], pos: Some([2.0, 0.0, 0.0]) }];
        let (q, p) = sample(&keys, 1.0).unwrap();
        assert!(q[3].abs() > 0.99, "camino corto, no pasa por rotacion nula: {q:?}");
        assert!((p.unwrap()[0] - 1.0).abs() < 1e-5);
        let (_, p) = sample(&keys, 3.0).unwrap();
        assert!((p.unwrap()[0] - 1.0).abs() < 1e-5, "en bucle");
        assert!(sample(&[], 0.0).is_none());
    }

    #[test]
    fn missing_skin_or_hierarchy_is_an_error_not_a_panic() {
        assert!(Rig::new(&Dff::default()).is_err());
        let mut d = arm();
        d.frame_nodes[0].hierarchy.clear();
        assert!(Rig::new(&d).is_err());
        let mut d = arm();
        d.frame_nodes[2].bone_id = None;
        assert!(Rig::new(&d).is_err());
    }
}

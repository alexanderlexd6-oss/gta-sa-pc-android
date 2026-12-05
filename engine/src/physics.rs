//! Física mínima: altura del suelo bajo un punto (rayo vertical contra las colisiones de los objetos
//! colocados) y un jugador con gravedad que camina sobre ese suelo. Código puro (sin GPU).
//!
//! Limitaciones: colisión con caras y cajas (las esferas se ignoran); las paredes se detectan con dos rayos
//! horizontales (no es una cápsula), así que se pueden atravesar huecos muy estrechos o rampas muy empinadas.

use crate::col::ColModel;
use crate::math;
use crate::streaming::{cell_of, Cell};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CollisionMesh {
    pub name: String,
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub boxes: Vec<([f32; 3], [f32; 3])>,
    pub bound_center: [f32; 3],
    pub bound_radius: f32,
    /// Caja mínima que contiene todo (espacio local del objeto).
    pub bbox: ([f32; 3], [f32; 3]),
}

impl CollisionMesh {
    pub fn from_col(m: &ColModel) -> Self {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        let mut any = false;
        let mut grow = |p: [f32; 3]| {
            any = true;
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        };
        for v in &m.vertices {
            grow(*v);
        }
        for (a, b) in &m.boxes {
            grow(*a);
            grow(*b);
        }
        let (center, radius) = if any {
            let c = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5];
            let d = [hi[0] - c[0], hi[1] - c[1], hi[2] - c[2]];
            (c, (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
        } else {
            ([0.0; 3], 0.0)
        };
        Self { name: m.name.clone(), vertices: m.vertices.clone(), triangles: m.triangles.clone(), boxes: m.boxes.clone(), bound_center: center, bound_radius: radius, bbox: if any { (lo, hi) } else { ([0.0; 3], [0.0; 3]) } }
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty() && self.boxes.is_empty()
    }
}

/// Instancia colocada (con el cuaternión tal como viene en el IPL).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub model: i32,
    pub pos: [f32; 3],
    pub rot: [f32; 4],
}

#[derive(Debug, Default)]
pub struct CollisionWorld {
    meshes: HashMap<i32, CollisionMesh>,
    cells: HashMap<Cell, Vec<Placed>>,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// Möller–Trumbore, a dos caras. Devuelve la distancia `t` a lo largo de `dir`.
fn ray_triangle(o: [f32; 3], d: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<f32> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(o, a);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(d, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, q) * inv;
    (t >= 0.0).then_some(t)
}

/// Rayo contra caja alineada a los ejes (método de las losas). Devuelve la distancia de entrada.
fn ray_box(o: [f32; 3], d: [f32; 3], lo: [f32; 3], hi: [f32; 3]) -> Option<f32> {
    let (mut t0, mut t1) = (0.0f32, f32::MAX);
    for k in 0..3 {
        if d[k].abs() < 1e-9 {
            if o[k] < lo[k] || o[k] > hi[k] {
                return None;
            }
        } else {
            let (mut a, mut b) = ((lo[k] - o[k]) / d[k], (hi[k] - o[k]) / d[k]);
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            t0 = t0.max(a);
            t1 = t1.min(b);
            if t0 > t1 {
                return None;
            }
        }
    }
    Some(t0)
}

impl CollisionWorld {
    pub fn add_mesh(&mut self, model: i32, mesh: CollisionMesh) {
        if !mesh.is_empty() {
            self.meshes.insert(model, mesh);
        }
    }

    pub fn remove_models(&mut self, ids: &[i32]) {
        for id in ids {
            self.meshes.remove(id);
        }
    }

    pub fn add_cell(&mut self, cell: Cell, placed: Vec<Placed>) {
        self.cells.insert(cell, placed);
    }

    pub fn remove_cell(&mut self, cell: Cell) {
        self.cells.remove(&cell);
    }

    pub fn counts(&self) -> (usize, usize) {
        (self.meshes.len(), self.cells.len())
    }

    /// Altura del suelo más alto bajo (x, y) que esté a `from_z` o por debajo, hasta `max_drop` metros más abajo.
    pub fn ground_height(&self, x: f32, y: f32, from_z: f32, max_drop: f32) -> Option<f32> {
        self.raycast([x, y, from_z], [0.0, 0.0, -1.0], max_drop).map(|t| from_z - t)
    }

    /// Distancia hasta lo primero que toca el rayo (`dir` unitaria) en los `max_t` metros siguientes.
    pub fn raycast(&self, o: [f32; 3], dir: [f32; 3], max_t: f32) -> Option<f32> {
        self.raycast_named(o, dir, max_t).map(|(t, _)| t)
    }

    /// Nombre del modelo y altura del suelo que hay bajo (x, y) (para diagnóstico en pantalla).
    pub fn ground_info(&self, x: f32, y: f32, from_z: f32, max_drop: f32) -> Option<(&str, f32)> {
        self.raycast_named([x, y, from_z], [0.0, 0.0, -1.0], max_drop).map(|(t, n)| (n, from_z - t))
    }

    fn raycast_named(&self, o: [f32; 3], dir: [f32; 3], max_t: f32) -> Option<(f32, &str)> {
        let (cx, cy) = cell_of(o[0], o[1]);
        let mut best: Option<(f32, &str)> = None;
        // Un objeto grande puede estar centrado en una celda vecina: se miran 2 celdas a la redonda.
        for dx in -2..=2 {
            for dy in -2..=2 {
                let Some(list) = self.cells.get(&(cx + dx, cy + dy)) else { continue };
                for inst in list {
                    let Some(mesh) = self.meshes.get(&inst.model) else { continue };
                    let limit = best.map_or(max_t, |b| b.0);
                    if let Some(t) = hit_instance(mesh, inst, o, dir, limit) {
                        if best.map_or(true, |b| t < b.0) {
                            best = Some((t, mesh.name.as_str()));
                        }
                    }
                }
            }
        }
        best
    }
}

fn hit_instance(mesh: &CollisionMesh, inst: &Placed, o: [f32; 3], d: [f32; 3], max_t: f32) -> Option<f32> {
    // Rotación del objeto (el IPL guarda el conjugado) y su inversa para llevar el rayo al espacio local.
    let r = math::from_quat([-inst.rot[0], -inst.rot[1], -inst.rot[2], inst.rot[3]]);
    let rot = |v: [f32; 3]| [r[0][0] * v[0] + r[1][0] * v[1] + r[2][0] * v[2], r[0][1] * v[0] + r[1][1] * v[1] + r[2][1] * v[2], r[0][2] * v[0] + r[1][2] * v[1] + r[2][2] * v[2]];
    let rot_inv = |v: [f32; 3]| [dot([r[0][0], r[0][1], r[0][2]], v), dot([r[1][0], r[1][1], r[1][2]], v), dot([r[2][0], r[2][1], r[2][2]], v)];

    // Descarte rápido: distancia del centro de la esfera envolvente al segmento del rayo.
    let wc = rot(mesh.bound_center);
    let c = [inst.pos[0] + wc[0], inst.pos[1] + wc[1], inst.pos[2] + wc[2]];
    let oc = sub(c, o);
    let t = dot(oc, d).clamp(0.0, max_t);
    let p = [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
    let q = sub(p, c);
    if dot(q, q) > mesh.bound_radius * mesh.bound_radius {
        return None;
    }

    let lo = rot_inv(sub(o, inst.pos));
    let ld = rot_inv(d);
    // Si el rayo no toca ni la caja que lo contiene todo, se evita recorrer miles de triángulos.
    match ray_box(lo, ld, mesh.bbox.0, mesh.bbox.1) {
        Some(t) if t <= max_t => {}
        _ => return None,
    }
    let mut best_t: Option<f32> = None;
    let mut consider = |t: f32| {
        if t <= max_t && best_t.map_or(true, |b| t < b) {
            best_t = Some(t);
        }
    };
    for tri in &mesh.triangles {
        let (a, b, c) = (mesh.vertices.get(tri[0] as usize), mesh.vertices.get(tri[1] as usize), mesh.vertices.get(tri[2] as usize));
        if let (Some(a), Some(b), Some(c)) = (a, b, c) {
            if let Some(t) = ray_triangle(lo, ld, *a, *b, *c) {
                consider(t);
            }
        }
    }
    for (bl, bh) in &mesh.boxes {
        // Si el origen ya está dentro de la caja no cuenta (así se puede salir de ella).
        if let Some(t) = ray_box(lo, ld, *bl, *bh).filter(|t| *t > 1e-4) {
            consider(t);
        }
    }
    best_t
}

/// Jugador a pie: posición de los pies y velocidad vertical.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Player {
    pub pos: [f32; 3],
    pub vz: f32,
    pub on_ground: bool,
    /// No había colisión bajo el jugador en el último paso (aún no cargada): se queda quieto en vez de caer al vacío.
    pub no_ground: bool,
    /// Segundos seguidos sin colisión bajo el jugador.
    pub no_ground_time: f32,
    /// Trepando un muro: (punto de salida, destino, dirección horizontal, tiempo, duración).
    pub climb: Option<Climb>,
    /// Hacia dónde mira el personaje (XY unitario): sirve para trepar aunque no se empuje el stick.
    pub facing: [f32; 2],
    /// Segundos hasta poder volver a agarrarse a un borde (evita engancharse dos veces seguidas).
    pub grab_cooldown: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Climb {
    pub from: [f32; 3],
    /// Punto pegado al muro donde empieza la subida (mismo nivel que `from`).
    pub wall: [f32; 2],
    pub to: [f32; 3],
    pub dir: [f32; 2],
    pub t: f32,
    pub dur: f32,
}

/// Altura máxima de un muro que se puede trepar saltando contra él.
pub const MAX_CLIMB: f32 = 3.0;

/// Tras tanto tiempo sin colisión cargada el jugador cae hasta el nivel del mar (agua) en vez de flotar.
pub const NO_GROUND_FALLBACK_SECS: f32 = 1.5;
pub const SEA_LEVEL: f32 = 0.0;

pub const GRAVITY: f32 = 20.0;
pub const JUMP_SPEED: f32 = 7.5;
/// Altura máxima de escalón que se sube sin saltar.
pub const STEP_UP: f32 = 0.7;
/// Altura de los ojos sobre los pies.
pub const EYE_HEIGHT: f32 = 1.7;
const MAX_DROP: f32 = 400.0;
/// Radio del cuerpo: distancia a la que se frena ante una pared.
pub const RADIUS: f32 = 0.35;

fn probe_at(world: &CollisionWorld, xy: [f32; 2], base: f32) -> Option<(f32, f32, f32)> {
    world.ground_height(xy[0], xy[1], base + MAX_CLIMB + 0.3, MAX_CLIMB + 0.3).map(|z| (xy[0], xy[1], z))
}

impl Player {
    pub fn new(pos: [f32; 3]) -> Self {
        Self { pos, vz: 0.0, on_ground: false, no_ground: false, no_ground_time: 0.0, climb: None, facing: [0.0, 0.0], grab_cooldown: 0.0 }
    }

    /// ¿Hay una pared en el camino de este desplazamiento? Se lanzan rayos a dos alturas (por encima de lo que
    /// se puede subir como escalón y a la altura del pecho).
    fn blocked(&self, world: &CollisionWorld, mx: f32, my: f32) -> bool {
        let len = (mx * mx + my * my).sqrt();
        if len < 1e-6 {
            return false;
        }
        let d = [mx / len, my / len, 0.0];
        [STEP_UP + 0.2, 1.2].iter().any(|h| {
            let o = [self.pos[0], self.pos[1], self.pos[2] + h];
            world.raycast(o, d, len + RADIUS).is_some()
        })
    }

    /// ¿Hay delante un muro de verdad (ancho y continuo, no un poste ni una farola) con un borde plano arriba
    /// donde caben los pies? `in_air`: agarrarse a un borde en pleno salto (alcance de las manos). Devuelve el plan.
    fn find_climb(&self, world: &CollisionWorld, dir: [f32; 2], in_air: bool) -> Option<Climb> {
        const REACH: f32 = 1.5;
        let len = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
        if len < 0.1 {
            return None;
        }
        let d = [dir[0] / len, dir[1] / len];
        let d3 = [d[0], d[1], 0.0];
        let side = [-d[1], d[0]];
        let base = self.pos[2];
        let at = |h: f32, lat: f32| [self.pos[0] + side[0] * lat, self.pos[1] + side[1] * lat, base + h];
        // La pared tiene que estar a tres alturas y a distancias parecidas.
        let hs = if in_air { [0.6, 1.2, 1.7] } else { [0.5, 1.0, 1.5] };
        let mut wall = f32::MAX;
        let mut far = 0.0f32;
        for h in hs {
            let hit = world.raycast(at(h, 0.0), d3, REACH)?;
            wall = wall.min(hit);
            far = far.max(hit);
        }
        if far - wall > 0.5 {
            return None;
        }
        // Y tener cierto ancho: a los lados también hay pared (si no, es un poste).
        for lat in [-0.35, 0.35] {
            let hit = world.raycast(at(1.0, lat), d3, REACH)?;
            if (hit - wall).abs() > 0.6 {
                return None;
            }
        }
        // Borde: se busca la superficie justo detrás del muro, a varias profundidades.
        let probe = |off: f32, lat: f32| {
            let (tx, ty) = (self.pos[0] + d[0] * (wall + off) + side[0] * lat, self.pos[1] + d[1] * (wall + off) + side[1] * lat);
            world.ground_height(tx, ty, base + MAX_CLIMB + 0.3, MAX_CLIMB + 0.3).map(|z| (tx, ty, z))
        };
        let (tx, ty, top) = [0.3, 0.55, 0.85].iter().find_map(|&off| probe(off, 0.0))?;
        let rise = top - base;
        let (lo, hi) = if in_air { (0.7, 2.4) } else { (STEP_UP, MAX_CLIMB) };
        if rise <= lo || rise > hi {
            return None;
        }
        // El borde es plano y ancho: hay suelo parecido un poco más allá y a los lados.
        for (off, lat) in [(0.35, 0.0), (0.0, 0.3), (0.0, -0.3)] {
            let (_, _, z) = probe_at(world, [tx + d[0] * off + side[0] * lat, ty + d[1] * off + side[1] * lat], base)?;
            if (z - top).abs() > 0.4 {
                return None;
            }
        }
        // Encima tiene que haber hueco para el cuerpo.
        let head = [self.pos[0], self.pos[1], top + 1.1];
        if world.raycast(head, d3, wall + 0.5).is_some() {
            return None;
        }
        let stand = (wall - 0.32).max(0.0);
        Some(Climb {
            from: self.pos,
            wall: [self.pos[0] + d[0] * stand, self.pos[1] + d[1] * stand],
            to: [tx, ty, top],
            dir: d,
            t: 0.0,
            dur: 0.9 + 0.3 * rise,
        })
    }

    /// Avanza `dt` segundos con la velocidad horizontal deseada `wish` (m/s). `jump` solo funciona sobre el suelo.
    pub fn step(&mut self, world: &CollisionWorld, wish: [f32; 2], dt: f32, jump: bool) {
        let dt = dt.clamp(0.0, 0.1);
        self.grab_cooldown = (self.grab_cooldown - dt).max(0.0);
        if let Some(mut c) = self.climb {
            c.t += dt;
            let k = (c.t / c.dur).clamp(0.0, 1.0);
            // Primero se acerca al muro, luego sube pegado a él y al final pasa por encima del borde.
            let a = (k / 0.2).min(1.0);
            let up = ((k - 0.15) / 0.55).clamp(0.0, 1.0);
            let fwd = ((k - 0.65) / 0.35).clamp(0.0, 1.0);
            let (x1, y1) = (c.from[0] + (c.wall[0] - c.from[0]) * a, c.from[1] + (c.wall[1] - c.from[1]) * a);
            self.pos = [x1 + (c.to[0] - x1) * fwd, y1 + (c.to[1] - y1) * fwd, c.from[2] + (c.to[2] - c.from[2]) * up];
            self.vz = 0.0;
            self.on_ground = true;
            if c.t >= c.dur {
                self.climb = None;
                self.grab_cooldown = 0.4;
            } else {
                self.climb = Some(c);
            }
            return;
        }
        let wlen = (wish[0] * wish[0] + wish[1] * wish[1]).sqrt();
        let cdir = if wlen > 0.1 { wish } else { self.facing };
        if jump && self.on_ground {
            if let Some(c) = self.find_climb(world, cdir, false) {
                self.climb = Some(c);
                return;
            }
        }
        // En pleno salto (o cayendo despacio) contra un borde: se agarra.
        if !self.on_ground && !self.no_ground && self.grab_cooldown <= 0.0 && wlen > 0.1 && self.vz < 3.5 && self.vz > -6.0 {
            if let Some(c) = self.find_climb(world, wish, true) {
                self.climb = Some(c);
                return;
            }
        }
        let (mx, my) = (wish[0] * dt, wish[1] * dt);
        // Si el movimiento completo choca con una pared se prueba cada eje por separado (así se desliza).
        if !self.blocked(world, mx, my) {
            self.pos[0] += mx;
            self.pos[1] += my;
        } else {
            if !self.blocked(world, mx, 0.0) {
                self.pos[0] += mx;
            }
            if !self.blocked(world, 0.0, my) {
                self.pos[1] += my;
            }
        }
        if jump && self.on_ground {
            self.vz = JUMP_SPEED;
            self.on_ground = false;
        }
        self.vz -= GRAVITY * dt;
        let mut new_z = self.pos[2] + self.vz * dt;
        // Se busca el suelo desde un escalón por encima del punto más alto de este paso.
        let from = self.pos[2].max(new_z) + STEP_UP;
        match world.ground_height(self.pos[0], self.pos[1], from, MAX_DROP) {
            Some(g) => {
                self.no_ground = false;
                self.no_ground_time = 0.0;
                if new_z <= g + 1e-3 {
                    new_z = g;
                    self.vz = 0.0;
                    self.on_ground = true;
                } else {
                    self.on_ground = false;
                }
            }
            None => {
                self.no_ground = true;
                self.no_ground_time += dt;
                if self.no_ground_time >= NO_GROUND_FALLBACK_SECS && self.pos[2] >= SEA_LEVEL {
                    // Sin suelo de verdad: se cae hasta la superficie del agua y se camina sobre ella.
                    if new_z <= SEA_LEVEL + 1e-3 {
                        new_z = SEA_LEVEL;
                        self.vz = 0.0;
                        self.on_ground = true;
                    } else {
                        self.on_ground = false;
                    }
                } else {
                    new_z = self.pos[2];
                    self.vz = 0.0;
                    self.on_ground = false;
                }
            }
        }
        self.pos[2] = new_z;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Suelo plano de 20x20 a z = 5 (dos triángulos), centrado en el origen del objeto.
    fn floor_mesh() -> CollisionMesh {
        let m = ColModel {
            vertices: vec![[-10.0, -10.0, 5.0], [10.0, -10.0, 5.0], [10.0, 10.0, 5.0], [-10.0, 10.0, 5.0]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            ..Default::default()
        };
        CollisionMesh::from_col(&m)
    }

    fn world_with_floor_at(pos: [f32; 3], rot: [f32; 4]) -> CollisionWorld {
        let mut w = CollisionWorld::default();
        w.add_mesh(1, floor_mesh());
        w.add_cell(cell_of(pos[0], pos[1]), vec![Placed { model: 1, pos, rot }]);
        w
    }

    const ID: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

    #[test]
    fn ground_height_finds_floor_below_and_ignores_above() {
        let w = world_with_floor_at([100.0, 100.0, 0.0], ID);
        assert_eq!(w.ground_height(100.0, 100.0, 50.0, 100.0), Some(5.0));
        assert_eq!(w.ground_height(100.0, 100.0, 5.5, 100.0), Some(5.0));
        assert_eq!(w.ground_height(100.0, 100.0, 4.0, 100.0), None, "el suelo está por encima: no cuenta");
        assert_eq!(w.ground_height(100.0, 100.0, 50.0, 10.0), None, "demasiado abajo");
        assert_eq!(w.ground_height(150.0, 100.0, 50.0, 100.0), None, "fuera del suelo");
    }

    #[test]
    fn placement_translation_and_height_offset_apply() {
        let w = world_with_floor_at([100.0, 100.0, 20.0], ID);
        assert_eq!(w.ground_height(105.0, 95.0, 100.0, 200.0), Some(25.0));
    }

    #[test]
    fn rotated_objects_are_hit_correctly() {
        // Giro de 90 grados sobre Z: el suelo cuadrado sigue cubriendo el mismo sitio.
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let w = world_with_floor_at([100.0, 100.0, 0.0], [0.0, 0.0, s, s]);
        assert!((w.ground_height(109.0, 109.0, 50.0, 100.0).unwrap() - 5.0).abs() < 1e-3);
        assert!(w.ground_height(111.0, 100.0, 50.0, 100.0).is_none());
        // Un suelo de 20 x 4 giro 90 grados: pasa de largo en X a largo en Y.
        let mut w2 = CollisionWorld::default();
        let strip = ColModel { vertices: vec![[-10.0, -2.0, 0.0], [10.0, -2.0, 0.0], [10.0, 2.0, 0.0], [-10.0, 2.0, 0.0]], triangles: vec![[0, 1, 2], [0, 2, 3]], ..Default::default() };
        w2.add_mesh(2, CollisionMesh::from_col(&strip));
        w2.add_cell(cell_of(100.0, 100.0), vec![Placed { model: 2, pos: [100.0, 100.0, 0.0], rot: [0.0, 0.0, s, s] }]);
        assert!(w2.ground_height(100.0, 108.0, 10.0, 20.0).is_some(), "ahora la tira es larga en Y");
        assert!(w2.ground_height(108.0, 100.0, 10.0, 20.0).is_none());
    }

    #[test]
    fn boxes_count_as_ground_and_highest_surface_wins() {
        let mut w = CollisionWorld::default();
        let boxm = ColModel { boxes: vec![([-1.0, -1.0, 0.0], [1.0, 1.0, 3.0])], ..Default::default() };
        w.add_mesh(7, CollisionMesh::from_col(&boxm));
        w.add_mesh(1, floor_mesh());
        w.add_cell((0, 0), vec![Placed { model: 7, pos: [0.0, 0.0, 0.0], rot: ID }, Placed { model: 1, pos: [0.0, 0.0, 0.0], rot: ID }]);
        // Sobre la caja (techo en z=3) y el suelo (z=5): gana el más alto bajo el punto de partida.
        assert_eq!(w.ground_height(0.0, 0.0, 10.0, 50.0), Some(5.0));
        assert_eq!(w.ground_height(0.0, 0.0, 4.0, 50.0), Some(3.0));
    }

    #[test]
    fn removing_models_and_cells_removes_collision() {
        let mut w = world_with_floor_at([0.0, 0.0, 0.0], ID);
        assert!(w.ground_height(0.0, 0.0, 10.0, 50.0).is_some());
        w.remove_models(&[1]);
        assert!(w.ground_height(0.0, 0.0, 10.0, 50.0).is_none());
        let mut w = world_with_floor_at([0.0, 0.0, 0.0], ID);
        w.remove_cell(cell_of(0.0, 0.0));
        assert!(w.ground_height(0.0, 0.0, 10.0, 50.0).is_none());
        assert_eq!(w.counts(), (1, 0));
    }

    #[test]
    fn player_falls_lands_walks_and_jumps() {
        let w = world_with_floor_at([0.0, 0.0, 0.0], ID);
        let mut p = Player::new([0.0, 0.0, 20.0]);
        for _ in 0..400 {
            p.step(&w, [0.0, 0.0], 0.016, false);
        }
        assert!(p.on_ground && (p.pos[2] - 5.0).abs() < 1e-3, "{p:?}");
        // Camina 1 s a 5 m/s.
        for _ in 0..63 {
            p.step(&w, [5.0, 0.0], 0.016, false);
        }
        assert!((p.pos[0] - 5.0).abs() < 0.2 && (p.pos[2] - 5.0).abs() < 1e-3);
        // Salta: sube y vuelve a aterrizar.
        p.step(&w, [0.0, 0.0], 0.016, true);
        assert!(!p.on_ground && p.pos[2] > 5.0);
        let mut peak = p.pos[2];
        for _ in 0..200 {
            p.step(&w, [0.0, 0.0], 0.016, false);
            peak = peak.max(p.pos[2]);
        }
        assert!(peak > 6.0 && peak < 7.5, "peak {peak}");
        assert!(p.on_ground && (p.pos[2] - 5.0).abs() < 1e-3);
        // En el aire no se puede saltar otra vez.
        let mut q = Player::new([0.0, 0.0, 12.0]);
        q.step(&w, [0.0, 0.0], 0.016, true);
        assert!(q.vz < 0.0);
    }

    #[test]
    fn player_stays_put_when_there_is_no_ground_data() {
        let w = CollisionWorld::default();
        let mut p = Player::new([0.0, 0.0, 30.0]);
        for _ in 0..50 {
            p.step(&w, [0.0, 0.0], 0.016, false);
        }
        assert!(p.no_ground && p.pos[2] == 30.0, "no cae al vacío");
    }

    #[test]
    fn player_falls_to_sea_level_after_long_time_without_ground() {
        let w = CollisionWorld::default();
        let mut p = Player::new([0.0, 0.0, 30.0]);
        for _ in 0..400 {
            p.step(&w, [0.0, 0.0], 0.016, false);
        }
        assert!(p.pos[2].abs() < 0.01 && p.on_ground, "z={}", p.pos[2]);
    }

    #[test]
    fn player_is_stopped_by_walls_and_slides_along_them() {
        let mut w = world_with_floor_at([0.0, 0.0, 0.0], ID);
        // Pared en x = 3 (cuadrado de 20 x 20 en el plano YZ, de y -10 a 10 y z 5 a 25).
        let wall = ColModel { vertices: vec![[3.0, -10.0, 5.0], [3.0, 10.0, 5.0], [3.0, 10.0, 25.0], [3.0, -10.0, 25.0]], triangles: vec![[0, 1, 2], [0, 2, 3]], ..Default::default() };
        w.add_mesh(9, CollisionMesh::from_col(&wall));
        w.add_cell(cell_of(0.0, 0.0), vec![Placed { model: 1, pos: [0.0, 0.0, 0.0], rot: ID }, Placed { model: 9, pos: [0.0, 0.0, 0.0], rot: ID }]);
        let mut p = Player::new([0.0, 0.0, 5.0]);
        p.on_ground = true;
        for _ in 0..200 {
            p.step(&w, [5.0, 0.0], 0.016, false);
        }
        assert!(p.pos[0] < 3.0 && p.pos[0] > 2.0, "se queda delante de la pared: {p:?}");
        // En diagonal contra la pared: no avanza en x pero sí se desliza en y.
        let y0 = p.pos[1];
        for _ in 0..100 {
            p.step(&w, [3.0, 3.0], 0.016, false);
        }
        assert!(p.pos[0] < 3.0 && p.pos[1] > y0 + 2.0, "{p:?}");
    }

    #[test]
    fn raycast_horizontal_hits_boxes_and_ignores_origin_inside() {
        let mut w = CollisionWorld::default();
        let b = ColModel { boxes: vec![([5.0, -1.0, 0.0], [6.0, 1.0, 3.0])], ..Default::default() };
        w.add_mesh(1, CollisionMesh::from_col(&b));
        w.add_cell((0, 0), vec![Placed { model: 1, pos: [0.0, 0.0, 0.0], rot: ID }]);
        assert!((w.raycast([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], 10.0).unwrap() - 5.0).abs() < 1e-4);
        assert!(w.raycast([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], 4.0).is_none());
        assert!(w.raycast([5.5, 0.0, 1.0], [1.0, 0.0, 0.0], 10.0).is_none(), "dentro de la caja: se puede salir");
    }

    #[test]
    fn player_steps_up_small_ledges_but_not_big_ones() {
        let mut w = CollisionWorld::default();
        w.add_mesh(1, floor_mesh()); // z = 5
        let high = ColModel { vertices: vec![[-10.0, -10.0, 5.5], [10.0, -10.0, 5.5], [10.0, 10.0, 5.5], [-10.0, 10.0, 5.5]], triangles: vec![[0, 1, 2], [0, 2, 3]], ..Default::default() };
        w.add_mesh(2, CollisionMesh::from_col(&high));
        w.add_cell((0, 0), vec![Placed { model: 1, pos: [0.0, 0.0, 0.0], rot: ID }, Placed { model: 2, pos: [20.0, 0.0, 0.0], rot: ID }]);
        let mut p = Player::new([0.0, 0.0, 5.0]);
        p.on_ground = true;
        for _ in 0..300 {
            p.step(&w, [3.0, 0.0], 0.016, false);
        }
        assert!(p.pos[0] > 12.0 && (p.pos[2] - 5.5).abs() < 1e-3, "sube el escalón de 0.5 m: {p:?}");
    }

    #[test]
    fn player_climbs_a_wall_when_jumping_against_it() {
        // Suelo a z = 0 y un bloque (muro de 2 m) hacia +x desde x = 2.
        let mut w = CollisionWorld::default();
        w.add_mesh(1, floor_mesh());
        let slab = ColModel {
            vertices: vec![[2.0, -10.0, 2.0], [12.0, -10.0, 2.0], [12.0, 10.0, 2.0], [2.0, 10.0, 2.0], [2.0, -10.0, 0.0], [2.0, 10.0, 0.0]],
            triangles: vec![[0, 1, 2], [0, 2, 3], [4, 0, 3], [4, 3, 5]],
            ..Default::default()
        };
        w.add_mesh(7, CollisionMesh::from_col(&slab));
        w.add_cell(cell_of(0.0, 0.0), vec![Placed { model: 1, pos: [0.0, 0.0, -5.0], rot: ID }, Placed { model: 7, pos: [0.0, 0.0, 0.0], rot: ID }]);
        let mut p = Player::new([1.0, 0.0, 0.0]);
        for _ in 0..30 {
            p.step(&w, [0.0, 0.0], 0.016, false);
        }
        assert!(p.on_ground && p.pos[2].abs() < 0.05, "p={:?}", p);
        p.step(&w, [3.0, 0.0], 0.016, true);
        assert!(p.climb.is_some(), "debe empezar a trepar");
        for _ in 0..200 {
            p.step(&w, [0.0, 0.0], 0.016, false);
        }
        assert!(p.climb.is_none() && p.pos[0] > 2.0 && (p.pos[2] - 2.0).abs() < 0.1, "pos={:?}", p.pos);
    }

    fn world_with_box(min: [f32; 3], max: [f32; 3]) -> CollisionWorld {
        let mut w = CollisionWorld::default();
        w.add_mesh(1, floor_mesh());
        let b = ColModel { boxes: vec![(min, max)], ..Default::default() };
        w.add_mesh(7, CollisionMesh::from_col(&b));
        w.add_cell(cell_of(0.0, 0.0), vec![Placed { model: 1, pos: [0.0, 0.0, -5.0], rot: ID }, Placed { model: 7, pos: [0.0, 0.0, 0.0], rot: ID }]);
        w
    }

    fn settle(w: &CollisionWorld, p: &mut Player) {
        for _ in 0..40 {
            p.step(w, [0.0, 0.0], 0.016, false);
        }
    }

    #[test]
    fn climbs_a_wide_box_from_standing_still_using_facing() {
        let w = world_with_box([2.0, -5.0, 0.0], [8.0, 5.0, 2.0]);
        let mut p = Player::new([0.8, 0.0, 0.0]);
        settle(&w, &mut p);
        p.facing = [1.0, 0.0];
        p.step(&w, [0.0, 0.0], 0.016, true);
        let c = p.climb.expect("trepa aunque no empuje el stick");
        assert!(c.wall[0] > 1.0 && c.wall[0] < 2.0, "se pega al muro: {:?}", c.wall);
        for _ in 0..200 {
            p.step(&w, [0.0, 0.0], 0.016, false);
        }
        assert!(p.climb.is_none() && p.pos[0] > 2.0 && (p.pos[2] - 2.0).abs() < 0.1, "{:?}", p.pos);
    }

    #[test]
    fn does_not_climb_poles_or_walls_that_are_too_tall() {
        let pole = world_with_box([2.0, -0.1, 0.0], [2.2, 0.1, 2.0]);
        let mut p = Player::new([0.8, 0.0, 0.0]);
        settle(&pole, &mut p);
        p.step(&pole, [3.0, 0.0], 0.016, true);
        assert!(p.climb.is_none(), "un poste no se trepa");
        let tall = world_with_box([2.0, -5.0, 0.0], [8.0, 5.0, 4.5]);
        let mut q = Player::new([0.8, 0.0, 0.0]);
        settle(&tall, &mut q);
        q.step(&tall, [3.0, 0.0], 0.016, true);
        assert!(q.climb.is_none(), "4.5 m es demasiado");
    }

    #[test]
    fn does_not_climb_thin_slabs_with_no_room_on_top() {
        // Muro fino (0.1 m de ancho): no hay donde apoyar los pies.
        let w = world_with_box([2.0, -5.0, 0.0], [2.1, 5.0, 2.0]);
        let mut p = Player::new([0.8, 0.0, 0.0]);
        settle(&w, &mut p);
        p.step(&w, [3.0, 0.0], 0.016, true);
        assert!(p.climb.is_none());
    }

    #[test]
    fn grabs_a_ledge_in_mid_jump() {
        let w = world_with_box([2.0, -5.0, 0.0], [8.0, 5.0, 2.4]);
        let mut p = Player::new([0.9, 0.0, 0.0]);
        settle(&w, &mut p);
        // 2.4 m desde el suelo: el salto directo la sube (<3 m); el agarre en el aire también.
        p.step(&w, [3.0, 0.0], 0.016, true);
        let mut grabbed = p.climb.is_some();
        for _ in 0..300 {
            p.step(&w, [0.0, 0.0], 0.016, false);
            grabbed |= p.climb.is_some();
        }
        assert!(grabbed && (p.pos[2] - 2.4).abs() < 0.1, "{:?}", p.pos);
    }

    #[test]
    fn grabs_a_higher_ledge_at_the_top_of_the_jump() {
        let w = world_with_box([2.0, -5.0, 0.0], [8.0, 5.0, 3.4]);
        let mut p = Player::new([0.9, 0.0, 0.0]);
        settle(&w, &mut p);
        p.step(&w, [3.0, 0.0], 0.016, true);
        assert!(p.climb.is_none(), "desde el suelo 3.4 m no se alcanza");
        let mut grabbed = false;
        for _ in 0..120 {
            p.step(&w, [2.0, 0.0], 0.016, false);
            grabbed |= p.climb.is_some();
        }
        assert!(grabbed, "se agarra al borde en el aire: {:?}", p.pos);
    }
}

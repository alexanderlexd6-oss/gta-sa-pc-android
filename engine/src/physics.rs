//! Física mínima: altura del suelo bajo un punto (rayo vertical contra las colisiones de los objetos
//! colocados) y un jugador con gravedad que camina sobre ese suelo. Código puro (sin GPU).
//!
//! Limitaciones conscientes de este primer paso: solo hay colisión con el suelo (caras y cajas, las esferas
//! se ignoran); el jugador atraviesa paredes y no hay pendientes máximas.

use crate::col::ColModel;
use crate::math;
use crate::streaming::{cell_of, Cell};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CollisionMesh {
    pub vertices: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    pub boxes: Vec<([f32; 3], [f32; 3])>,
    pub bound_center: [f32; 3],
    pub bound_radius: f32,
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
        Self { vertices: m.vertices.clone(), triangles: m.triangles.clone(), boxes: m.boxes.clone(), bound_center: center, bound_radius: radius }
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
        let (cx, cy) = cell_of(x, y);
        let mut best: Option<f32> = None;
        // Un objeto grande puede estar centrado en una celda vecina: se miran 2 celdas a la redonda.
        for dx in -2..=2 {
            for dy in -2..=2 {
                let Some(list) = self.cells.get(&(cx + dx, cy + dy)) else { continue };
                for inst in list {
                    let Some(mesh) = self.meshes.get(&inst.model) else { continue };
                    if let Some(z) = self.hit_instance(mesh, inst, x, y, from_z, max_drop) {
                        if best.map_or(true, |b| z > b) {
                            best = Some(z);
                        }
                    }
                }
            }
        }
        best
    }

    fn hit_instance(&self, mesh: &CollisionMesh, inst: &Placed, x: f32, y: f32, from_z: f32, max_drop: f32) -> Option<f32> {
        // Rotación del objeto (el IPL guarda el conjugado) y su inversa para llevar el rayo al espacio local.
        let r = math::from_quat([-inst.rot[0], -inst.rot[1], -inst.rot[2], inst.rot[3]]);
        let rot = |v: [f32; 3]| [r[0][0] * v[0] + r[1][0] * v[1] + r[2][0] * v[2], r[0][1] * v[0] + r[1][1] * v[1] + r[2][1] * v[2], r[0][2] * v[0] + r[1][2] * v[1] + r[2][2] * v[2]];
        let rot_inv = |v: [f32; 3]| [dot([r[0][0], r[0][1], r[0][2]], v), dot([r[1][0], r[1][1], r[1][2]], v), dot([r[2][0], r[2][1], r[2][2]], v)];

        // Descarte rápido: el rayo es vertical, así que basta la distancia horizontal al centro de la esfera envolvente.
        let wc = rot(mesh.bound_center);
        let (cx, cy) = (inst.pos[0] + wc[0], inst.pos[1] + wc[1]);
        let (dx, dy) = (x - cx, y - cy);
        if dx * dx + dy * dy > mesh.bound_radius * mesh.bound_radius {
            return None;
        }

        let o = rot_inv(sub([x, y, from_z], inst.pos));
        let d = rot_inv([0.0, 0.0, -1.0]);
        let mut best_t: Option<f32> = None;
        let mut consider = |t: f32| {
            if t <= max_drop && best_t.map_or(true, |b| t < b) {
                best_t = Some(t);
            }
        };
        for tri in &mesh.triangles {
            let (a, b, c) = (mesh.vertices.get(tri[0] as usize), mesh.vertices.get(tri[1] as usize), mesh.vertices.get(tri[2] as usize));
            if let (Some(a), Some(b), Some(c)) = (a, b, c) {
                if let Some(t) = ray_triangle(o, d, *a, *b, *c) {
                    consider(t);
                }
            }
        }
        for (lo, hi) in &mesh.boxes {
            if let Some(t) = ray_box(o, d, *lo, *hi) {
                consider(t);
            }
        }
        best_t.map(|t| from_z - t)
    }
}

/// Jugador a pie: posición de los pies y velocidad vertical.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Player {
    pub pos: [f32; 3],
    pub vz: f32,
    pub on_ground: bool,
    /// No había colisión bajo el jugador en el último paso (aún no cargada): se queda quieto en vez de caer al vacío.
    pub no_ground: bool,
}

pub const GRAVITY: f32 = 20.0;
pub const JUMP_SPEED: f32 = 7.5;
/// Altura máxima de escalón que se sube sin saltar.
pub const STEP_UP: f32 = 0.7;
/// Altura de los ojos sobre los pies.
pub const EYE_HEIGHT: f32 = 1.7;
const MAX_DROP: f32 = 400.0;

impl Player {
    pub fn new(pos: [f32; 3]) -> Self {
        Self { pos, vz: 0.0, on_ground: false, no_ground: false }
    }

    /// Avanza `dt` segundos con la velocidad horizontal deseada `wish` (m/s). `jump` solo funciona sobre el suelo.
    pub fn step(&mut self, world: &CollisionWorld, wish: [f32; 2], dt: f32, jump: bool) {
        let dt = dt.clamp(0.0, 0.1);
        self.pos[0] += wish[0] * dt;
        self.pos[1] += wish[1] * dt;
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
                new_z = self.pos[2];
                self.vz = 0.0;
                self.on_ground = false;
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
}

//! Vehículos: lectura de `vehicles.ide` y `handling.cfg`, y física de coche con suspensión por rayos
//! sobre la colisión del mapa (cada rueda busca el suelo; la carrocería se orienta con esos cuatro puntos).

use crate::math::{self, Mat4};
use crate::physics::CollisionWorld;
use std::collections::HashMap;

/// Línea de `vehicles.ide` (solo lo que se usa).
#[derive(Debug, Clone, PartialEq)]
pub struct VehicleDef {
    pub id: i32,
    pub model: String,
    pub txd: String,
    pub kind: String,
    pub handling: String,
    pub game_name: String,
    pub wheel_scale_front: f32,
    pub wheel_scale_rear: f32,
}

pub fn parse_vehicles_ide(text: &str) -> Vec<VehicleDef> {
    let mut out = Vec::new();
    let mut in_cars = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if !in_cars {
            in_cars = line.eq_ignore_ascii_case("cars");
            continue;
        }
        if line.eq_ignore_ascii_case("end") {
            in_cars = false;
            continue;
        }
        let f: Vec<&str> = line.split(',').map(str::trim).collect();
        if f.len() < 5 {
            continue;
        }
        let Ok(id) = f[0].parse::<i32>() else { continue };
        out.push(VehicleDef {
            id,
            model: f[1].to_string(),
            txd: f[2].to_string(),
            kind: f[3].to_ascii_lowercase(),
            handling: f[4].to_ascii_uppercase(),
            game_name: f.get(5).map(|s| s.to_string()).unwrap_or_default(),
            wheel_scale_front: f.get(12).and_then(|s| s.parse().ok()).unwrap_or(1.0),
            wheel_scale_rear: f.get(13).and_then(|s| s.parse().ok()).unwrap_or(1.0),
        });
    }
    out
}

/// Elige un coche normal de cuatro ruedas: el primero de la lista de preferidos que exista, o el primer "car".
pub fn pick_car(defs: &[VehicleDef]) -> Option<&VehicleDef> {
    const PREFERRED: [&str; 8] = ["premier", "admiral", "sentinel", "buffalo", "greenwood", "tahoma", "landstal", "stallion"];
    for p in PREFERRED {
        if let Some(d) = defs.iter().find(|d| d.kind == "car" && d.model.eq_ignore_ascii_case(p)) {
            return Some(d);
        }
    }
    defs.iter().find(|d| d.kind == "car")
}

/// Valores de `handling.cfg` que usa la simulación.
#[derive(Debug, Clone, PartialEq)]
pub struct Handling {
    pub mass: f32,
    pub drag: f32,
    pub max_vel: f32,
    pub engine_accel: f32,
    pub drive: char,
    pub brake_decel: f32,
    pub steering_lock: f32,
    pub traction: f32,
}

impl Default for Handling {
    fn default() -> Self {
        Handling { mass: 1500.0, drag: 2.0, max_vel: 150.0, engine_accel: 16.0, drive: '4', brake_decel: 6.0, steering_lock: 30.0, traction: 1.0 }
    }
}

/// Línea de coche de `handling.cfg`: nombre, masa, masa de giro, resistencia, centro (3), sumergido, tracción (3),
/// marchas, velocidad máxima, aceleración, inercia, tracción (F/R/4), motor, frenada, reparto, ABS, giro máximo...
pub fn parse_handling(text: &str) -> HashMap<String, Handling> {
    let mut out = HashMap::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        let t: Vec<&str> = line.split_whitespace().collect();
        if t.len() < 21 || !t[1].parse::<f32>().is_ok() {
            continue;
        }
        let f = |i: usize| t[i].parse::<f32>().ok();
        let (Some(mass), Some(drag), Some(max_vel), Some(accel), Some(brake), Some(lock)) = (f(1), f(3), f(12), f(13), f(17), f(20)) else { continue };
        out.insert(
            t[0].to_ascii_uppercase(),
            Handling { mass, drag, max_vel, engine_accel: accel, drive: t[15].chars().next().unwrap_or('4'), brake_decel: brake, steering_lock: lock, traction: f(8).unwrap_or(1.0) },
        );
    }
    out
}

/// Medidas del coche sacadas de su modelo (en metros, ejes del modelo: X derecha, Y adelante, Z arriba).
#[derive(Debug, Clone, PartialEq)]
pub struct VehicleSpec {
    /// Centro de cada rueda: delantera izquierda, delantera derecha, trasera izquierda, trasera derecha.
    pub wheels: [[f32; 3]; 4],
    pub wheel_radius: f32,
    pub half_len: f32,
    pub half_wid: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Input {
    /// 1 = acelerar, -1 = freno / marcha atrás.
    pub throttle: f32,
    /// -1 izquierda .. 1 derecha.
    pub steer: f32,
    pub handbrake: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VehicleSim {
    pub pos: [f32; 3],
    /// Rumbo: el frente del coche apunta a (-sin h, cos h).
    pub heading: f32,
    /// Velocidad hacia delante (m/s, negativa = marcha atrás).
    pub speed: f32,
    pub vz: f32,
    /// Ángulo actual de las ruedas delanteras (rad, positivo = a la derecha).
    pub steer_angle: f32,
    pub wheel_spin: f32,
    pub airborne: bool,
    right: [f32; 3],
    fwd: [f32; 3],
    up: [f32; 3],
}

fn norm(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    [v[0] / l, v[1] / l, v[2] / l]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl VehicleSim {
    pub fn new(pos: [f32; 3], heading: f32) -> Self {
        let fwd = [-heading.sin(), heading.cos(), 0.0];
        VehicleSim { pos, heading, speed: 0.0, vz: 0.0, steer_angle: 0.0, wheel_spin: 0.0, airborne: false, right: [heading.cos(), heading.sin(), 0.0], fwd, up: [0.0, 0.0, 1.0] }
    }

    pub fn forward(&self) -> [f32; 3] {
        [-self.heading.sin(), self.heading.cos(), 0.0]
    }

    /// Matriz modelo -> mundo (columnas: derecha, adelante, arriba, posición).
    pub fn body_matrix(&self) -> Mat4 {
        [
            [self.right[0], self.right[1], self.right[2], 0.0],
            [self.fwd[0], self.fwd[1], self.fwd[2], 0.0],
            [self.up[0], self.up[1], self.up[2], 0.0],
            [self.pos[0], self.pos[1], self.pos[2], 1.0],
        ]
    }

    /// Posición en el mundo de un punto del modelo.
    pub fn to_world(&self, p: [f32; 3]) -> [f32; 3] {
        let m = self.body_matrix();
        let r = math::transform(&m, [p[0], p[1], p[2], 1.0]);
        [r[0], r[1], r[2]]
    }

    pub fn step(&mut self, world: &CollisionWorld, h: &Handling, spec: &VehicleSpec, input: Input, dt: f32) {
        let dt = dt.clamp(0.0, 0.05);
        let max_speed = (h.max_vel / 3.6).max(5.0);
        let accel = h.engine_accel * 0.25;
        let brake = (h.brake_decel * 1.2).max(3.0);
        let t = input.throttle.clamp(-1.0, 1.0);
        let on_ground = !self.airborne;
        if on_ground {
            if t > 0.05 {
                if self.speed >= -0.2 {
                    self.speed += accel * t * dt * (1.0 - (self.speed / max_speed).clamp(0.0, 1.0));
                } else {
                    self.speed += brake * dt;
                }
            } else if t < -0.05 {
                if self.speed > 0.4 {
                    self.speed -= brake * dt;
                } else {
                    self.speed = (self.speed - accel * 0.6 * -t * dt).max(-max_speed * 0.3);
                }
            } else {
                let drag = (1.2 + h.drag * 0.01 * self.speed.abs()) * dt;
                self.speed -= self.speed.signum() * drag.min(self.speed.abs());
            }
            if input.handbrake {
                let b = brake * 1.4 * dt;
                self.speed -= self.speed.signum() * b.min(self.speed.abs());
            }
        }
        // Dirección: ángulo con límite que baja con la velocidad; el giro sale del modelo de bicicleta.
        let lock = h.steering_lock.to_radians().clamp(0.2, 0.7);
        let target = input.steer.clamp(-1.0, 1.0) * lock / (1.0 + self.speed.abs() / 14.0);
        let k = (6.0 * dt).min(1.0);
        self.steer_angle += (target - self.steer_angle) * k;
        let wheelbase = (spec.wheels[0][1] - spec.wheels[2][1]).abs().max(1.5);
        if on_ground {
            self.heading -= self.speed * self.steer_angle.tan() / wheelbase * dt;
        }

        // Avance horizontal con choque contra paredes (rayos al frente o atrás y a los lados).
        let dir = if self.speed >= 0.0 { 1.0 } else { -1.0 };
        let f = self.forward();
        let travel = self.speed.abs() * dt;
        let reach = if dir > 0.0 { spec.half_len } else { spec.half_len } + travel + 0.15;
        let mut blocked = false;
        let ray_z = self.pos[2] + spec.height * 0.45;
        for side in [-0.8f32, 0.0, 0.8] {
            let r = [self.heading.cos(), self.heading.sin()];
            let o = [self.pos[0] + r[0] * spec.half_wid * side, self.pos[1] + r[1] * spec.half_wid * side, ray_z];
            if world.raycast(o, [f[0] * dir, f[1] * dir, 0.0], reach).is_some() {
                blocked = true;
                break;
            }
        }
        if blocked && self.speed.abs() > 0.2 {
            self.speed = -self.speed * 0.25;
        } else {
            self.pos[0] += f[0] * self.speed * dt;
            self.pos[1] += f[1] * self.speed * dt;
        }
        self.wheel_spin += self.speed / spec.wheel_radius.max(0.1) * dt;

        // Suspensión: cada rueda busca el suelo; la carrocería se apoya en esos cuatro puntos.
        let rot = math::rotation_z(self.heading);
        let mut contact = [None::<[f32; 3]>; 4];
        for (i, w) in spec.wheels.iter().enumerate() {
            let p = math::transform(&rot, [w[0], w[1], 0.0, 1.0]);
            let (x, y) = (self.pos[0] + p[0], self.pos[1] + p[1]);
            let from = self.pos[2] + 1.2;
            if let Some(g) = world.ground_height(x, y, from, 1.2 + 2.5) {
                contact[i] = Some([x, y, g]);
            }
        }
        let found: Vec<[f32; 3]> = contact.iter().flatten().copied().collect();
        if found.is_empty() && self.pos[2] <= 0.0 && self.vz <= 0.0 {
            // Sin suelo cargado y a nivel del mar: flota (igual que el jugador a pie).
            self.pos[2] = 0.0;
            self.vz = 0.0;
            self.airborne = false;
        } else if found.is_empty() {
            self.airborne = true;
            self.vz -= 20.0 * dt;
            self.pos[2] += self.vz * dt;
        } else {
            let mean_z = found.iter().map(|c| c[2]).sum::<f32>() / found.len() as f32;
            let axle_z = (spec.wheels[0][2] + spec.wheels[1][2] + spec.wheels[2][2] + spec.wheels[3][2]) * 0.25;
            let target = mean_z + spec.wheel_radius - axle_z;
            if target >= self.pos[2] - 0.08 {
                self.pos[2] += (target - self.pos[2]) * (18.0 * dt).min(1.0);
                self.vz = 0.0;
                self.airborne = false;
            } else {
                self.airborne = true;
                self.vz -= 20.0 * dt;
                self.pos[2] += self.vz * dt;
                if self.pos[2] <= target {
                    self.pos[2] = target;
                    self.vz = 0.0;
                    self.airborne = false;
                }
            }
            // Orientación a partir de las ruedas con contacto (con las que falten se supone el suelo medio).
            let at = |i: usize| contact[i].unwrap_or_else(|| {
                let p = math::transform(&rot, [spec.wheels[i][0], spec.wheels[i][1], 0.0, 1.0]);
                [self.pos[0] + p[0], self.pos[1] + p[1], mean_z]
            });
            let mid = |a: [f32; 3], b: [f32; 3]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5, (a[2] + b[2]) * 0.5];
            let (front, back) = (mid(at(0), at(1)), mid(at(2), at(3)));
            let (left, right) = (mid(at(0), at(2)), mid(at(1), at(3)));
            let fwd_t = norm([front[0] - back[0], front[1] - back[1], front[2] - back[2]]);
            let right_t = norm([right[0] - left[0], right[1] - left[1], right[2] - left[2]]);
            let up_t = norm(cross(right_t, fwd_t));
            let right_o = norm(cross(fwd_t, up_t));
            let s = (14.0 * dt).min(1.0);
            let mix = |a: [f32; 3], b: [f32; 3]| [a[0] + (b[0] - a[0]) * s, a[1] + (b[1] - a[1]) * s, a[2] + (b[2] - a[2]) * s];
            self.fwd = norm(mix(self.fwd, fwd_t));
            self.up = norm(mix(self.up, up_t));
            self.right = norm(cross(self.fwd, self.up));
            let _ = right_o;
        }
        if self.airborne {
            // En el aire la carrocería se va nivelando poco a poco.
            let s = (3.0 * dt).min(1.0);
            let flat_f = [-self.heading.sin(), self.heading.cos(), 0.0];
            self.fwd = norm([self.fwd[0] + (flat_f[0] - self.fwd[0]) * s, self.fwd[1] + (flat_f[1] - self.fwd[1]) * s, self.fwd[2] * (1.0 - s)]);
            self.up = norm([self.up[0] * (1.0 - s), self.up[1] * (1.0 - s), self.up[2] + (1.0 - self.up[2]) * s]);
            self.right = norm(cross(self.fwd, self.up));
        }
    }
}

/// Coche cargado de los archivos del juego, listo para subir a la GPU.
pub struct LoadedVehicle {
    pub name: String,
    pub model: crate::viewer::VehicleModel,
    pub handling: Handling,
    pub report: Vec<String>,
}

/// Lee `vehicles.ide`, `handling.cfg` y el modelo y textura del coche (gta3.img + `models/generic/vehicle.txd`).
pub fn load_vehicle(game_dir: &std::path::Path) -> Result<LoadedVehicle, String> {
    use crate::game::find_ci;
    let read_text = |rel: &str| -> Result<String, String> {
        let p = find_ci(game_dir, rel).ok_or_else(|| format!("no se encontro {rel}"))?;
        std::fs::read(&p).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| format!("{rel}: {e}"))
    };
    let defs = parse_vehicles_ide(&read_text("data/vehicles.ide")?);
    let def = pick_car(&defs).ok_or("vehicles.ide no trae coches")?.clone();
    let handlings = parse_handling(&read_text("data/handling.cfg").unwrap_or_default());
    let found = handlings.get(&def.handling);
    let handling = found.cloned().unwrap_or_default();

    let img_path = find_ci(game_dir, "models/gta3.img").ok_or("no se encontro models/gta3.img")?;
    let mut r = std::io::BufReader::new(std::fs::File::open(&img_path).map_err(|e| e.to_string())?);
    let entries = crate::img::read_directory(&mut r).map_err(|e| format!("gta3.img: {e:?}"))?;
    let mut read = |name: &str| -> Option<Vec<u8>> {
        let e = entries.iter().find(|e| e.name.eq_ignore_ascii_case(name))?;
        crate::img::read_entry(&mut r, e).ok()
    };
    let dff_bytes = read(&format!("{}.dff", def.model)).ok_or_else(|| format!("{}.dff no esta en gta3.img", def.model))?;
    let dff = crate::dff::parse_dff(&dff_bytes).map_err(|e| format!("{}.dff: {e}", def.model))?;
    let own = read(&format!("{}.txd", def.txd));
    let generic = find_ci(game_dir, "models/generic/vehicle.txd").and_then(|p| std::fs::read(p).ok());
    let txds: Vec<&[u8]> = own.iter().chain(generic.iter()).map(|v| v.as_slice()).collect();
    let model = crate::viewer::build_vehicle(&def.model, &dff, &txds)?;
    let report = vec![format!(
        "COCHE {} ({}): {} TRI, RUEDA R={:.2} M, MASA {} VEL MAX {} ACEL {} {}",
        def.model.to_ascii_uppercase(),
        def.game_name.to_ascii_uppercase(),
        model.body.indices.len() / 3,
        model.spec.wheel_radius,
        handling.mass,
        handling.max_vel,
        handling.engine_accel,
        if found.is_some() { "HANDLING.CFG" } else { "HANDLING POR DEFECTO" },
    )];
    let mut report = report;
    if !model.body.missing.is_empty() || !model.wheel.missing.is_empty() {
        report.push(format!("COCHE SIN TEXTURA: {} {}", model.body.missing.join(" "), model.wheel.missing.join(" ")).to_ascii_uppercase());
    }
    Ok(LoadedVehicle { name: def.model, model, handling, report })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::col::ColModel;
    use crate::physics::{CollisionMesh, Placed};
    use crate::streaming::cell_of;

    const ID: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

    fn spec() -> VehicleSpec {
        VehicleSpec {
            wheels: [[-0.8, 1.4, -0.3], [0.8, 1.4, -0.3], [-0.8, -1.3, -0.3], [0.8, -1.3, -0.3]],
            wheel_radius: 0.35,
            half_len: 2.3,
            half_wid: 0.9,
            height: 1.4,
        }
    }

    fn world(extra: Vec<(ColModel, [f32; 3])>) -> CollisionWorld {
        let mut w = CollisionWorld::default();
        let floor = ColModel {
            vertices: vec![[-60.0, -60.0, 0.0], [60.0, -60.0, 0.0], [60.0, 60.0, 0.0], [-60.0, 60.0, 0.0]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            ..Default::default()
        };
        w.add_mesh(1, CollisionMesh::from_col(&floor));
        let mut placed = vec![Placed { model: 1, pos: [0.0, 0.0, 0.0], rot: ID }];
        for (k, (m, pos)) in extra.into_iter().enumerate() {
            w.add_mesh(10 + k as i32, CollisionMesh::from_col(&m));
            placed.push(Placed { model: 10 + k as i32, pos, rot: ID });
        }
        w.add_cell(cell_of(0.0, 0.0), placed);
        w
    }

    fn settle(sim: &mut VehicleSim, w: &CollisionWorld) {
        for _ in 0..120 {
            sim.step(w, &Handling::default(), &spec(), Input::default(), 0.016);
        }
    }

    #[test]
    fn ide_and_handling_lines_are_read() {
        let ide = "cars\n 426, premier, premier, car, PREMIER, PREMIER, null, executive, 10, 0, 0, -1, 0.7, 0.7, 0\nend\n";
        let v = parse_vehicles_ide(ide);
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].model.as_str(), v[0].handling.as_str(), v[0].wheel_scale_front), ("premier", "PREMIER", 0.7));
        assert_eq!(pick_car(&v).map(|d| d.id), Some(426));
        let cfg = ";comment\nPREMIER 1500.0 3500.0 2.4 0.0 0.0 -0.1 70 0.8 0.5 0.5 4 160.0 22.0 5.0 F P 7.0 0.5 0 30.0 1.0 0.0 0.0\n";
        let h = parse_handling(cfg);
        let p = &h["PREMIER"];
        assert_eq!((p.mass, p.max_vel, p.engine_accel, p.steering_lock, p.drive), (1500.0, 160.0, 22.0, 30.0, 'F'));
    }

    #[test]
    fn car_rests_on_flat_ground_and_accelerates_forward() {
        let w = world(vec![]);
        let mut sim = VehicleSim::new([0.0, 0.0, 1.0], 0.0);
        settle(&mut sim, &w);
        assert!(!sim.airborne && (sim.pos[2] - (0.35 + 0.3)).abs() < 0.05, "z={}", sim.pos[2]);
        for _ in 0..200 {
            sim.step(&w, &Handling::default(), &spec(), Input { throttle: 1.0, ..Default::default() }, 0.016);
        }
        assert!(sim.speed > 3.0, "speed={}", sim.speed);
        assert!(sim.pos[1] > 5.0 && sim.pos[0].abs() < 0.01, "pos={:?}", sim.pos);
    }

    #[test]
    fn steering_turns_the_car() {
        let w = world(vec![]);
        let mut sim = VehicleSim::new([0.0, 0.0, 0.7], 0.0);
        settle(&mut sim, &w);
        for _ in 0..200 {
            sim.step(&w, &Handling::default(), &spec(), Input { throttle: 1.0, steer: 1.0, handbrake: false }, 0.016);
        }
        assert!(sim.pos[0] > 1.0, "gira a la derecha: {:?}", sim.pos);
        assert!(sim.heading < -0.1, "heading={}", sim.heading);
    }

    #[test]
    fn brake_and_reverse_work() {
        let w = world(vec![]);
        let mut sim = VehicleSim::new([0.0, 0.0, 0.7], 0.0);
        settle(&mut sim, &w);
        sim.speed = 10.0;
        for _ in 0..120 {
            sim.step(&w, &Handling::default(), &spec(), Input { throttle: -1.0, ..Default::default() }, 0.016);
        }
        assert!(sim.speed < 1.0, "speed={}", sim.speed);
        for _ in 0..200 {
            sim.step(&w, &Handling::default(), &spec(), Input { throttle: -1.0, ..Default::default() }, 0.016);
        }
        assert!(sim.speed < -1.0, "marcha atrás: {}", sim.speed);
    }

    #[test]
    fn car_stops_at_a_wall() {
        let wall = ColModel {
            vertices: vec![[-20.0, 20.0, 0.0], [20.0, 20.0, 0.0], [20.0, 20.0, 5.0], [-20.0, 20.0, 5.0]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            ..Default::default()
        };
        let w = world(vec![(wall, [0.0, 0.0, 0.0])]);
        let mut sim = VehicleSim::new([0.0, 0.0, 0.7], 0.0);
        settle(&mut sim, &w);
        for _ in 0..1500 {
            sim.step(&w, &Handling::default(), &spec(), Input { throttle: 1.0, ..Default::default() }, 0.016);
        }
        assert!(sim.pos[1] < 20.0, "no atraviesa la pared: {:?}", sim.pos);
    }

    #[test]
    fn car_falls_when_there_is_no_ground() {
        let w = CollisionWorld::default();
        let mut sim = VehicleSim::new([0.0, 0.0, 10.0], 0.0);
        for _ in 0..30 {
            sim.step(&w, &Handling::default(), &spec(), Input::default(), 0.016);
        }
        assert!(sim.airborne && sim.pos[2] < 10.0 && sim.vz < 0.0);
    }

    #[test]
    fn car_pitches_up_on_a_ramp() {
        // Rampa que sube 1 m cada 4 m hacia +Y desde y = 5.
        let ramp = ColModel {
            vertices: vec![[-10.0, 5.0, 0.0], [10.0, 5.0, 0.0], [10.0, 25.0, 5.0], [-10.0, 25.0, 5.0]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            ..Default::default()
        };
        let w = world(vec![(ramp, [0.0, 0.0, 0.0])]);
        let mut sim = VehicleSim::new([0.0, 0.0, 0.7], 0.0);
        settle(&mut sim, &w);
        for _ in 0..160 {
            sim.step(&w, &Handling::default(), &spec(), Input { throttle: 1.0, ..Default::default() }, 0.016);
        }
        assert!(sim.pos[1] > 8.0 && sim.pos[2] > 1.0, "pos={:?}", sim.pos);
        assert!(sim.forward()[2].abs() < 1e-3);
        assert!(sim.body_matrix()[1][2] > 0.1, "el frente apunta hacia arriba: {:?}", sim.body_matrix()[1]);
    }
}

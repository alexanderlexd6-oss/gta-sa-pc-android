//! Punto de entrada Android (NativeActivity). Esqueleto de diagnóstico: abre ventana, inicializa la GPU,
//! localiza y analiza la carpeta del juego y MUESTRA EL ESTADO EN PANTALLA como texto. NO renderiza el juego.
//!
//! Carpeta del juego, por orden: la que pasa el launcher -> la última que se leyó bien -> búsqueda en
//! el almacenamiento (hasta 2 niveles). Si falta el permiso de archivos, abre Ajustes para concederlo.

mod gpu;
mod handoff;
mod logfile;
mod sound;

use crate::streaming::{self, StreamMsg};
use crate::character::{self, Character};
use crate::physics::{CollisionWorld, Placed, Player};
use crate::{assets, game, viewer};
use crate::screen::{self, ScreenInput};
use crate::touchui::{self, Button, CarUi, UiMode, UiState};
use crate::vehicle::{self, LoadedVehicle, VehicleSim};
use gpu::{Gpu, ViewMode};
use std::collections::HashMap;
use std::time::Instant;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use winit::application::ApplicationHandler;
use winit::event::{TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::android::activity::AndroidApp;
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::window::{Window, WindowId};

struct App {
    android: AndroidApp,
    opened_settings: bool,
    /// Pantalla base (sin el informe de texturas) y canal por el que llega el informe de texturas.
    base: Option<(Vec<String>, [u8; 3])>,
    textures_rx: Option<mpsc::Receiver<Vec<String>>>,
    /// Modelo de muestra preparado en segundo plano, y las líneas extra (informe, aviso del modelo) que se ven bajo la pantalla base.
    model_rx: Option<mpsc::Receiver<Result<viewer::ShowModel, String>>>,
    extra: Vec<String>,
    /// Mensajes del hilo que carga el mapa por zonas, su señal de parada y la posición de la cámara que sigue.
    stream_rx: Option<mpsc::Receiver<StreamMsg>>,
    stream_stop: Option<Arc<AtomicBool>>,
    cam_shared: Arc<Mutex<[f32; 2]>>,
    /// ¿Ya se avisó en el informe de que el mapa por zonas está funcionando?
    stream_announced: bool,
    /// Dedos apoyados en la pantalla (modo mapa): izquierda = mover, derecha = mirar.
    touches: HashMap<u64, TouchState>,
    /// Botones táctiles mantenidos (saltar, correr, animación...) por id de dedo, y el aviso temporal en pantalla.
    held: HashMap<u64, Button>,
    toast: Option<(String, Instant)>,
    /// Colisiones de lo que hay cargado, jugador a pie (solo en modo caminar) y salto pedido.
    physics: CollisionWorld,
    player: Option<Player>,
    jump_pending: bool,
    /// Estado de las animaciones de caída, aterrizaje y golpe de CJ.
    punch_pending: bool,
    punch_timer: f32,
    punch_count: u32,
    punch_anim: Option<usize>,
    land_timer: f32,
    land_hard: bool,
    was_air: bool,
    fall_speed_max: f32,
    fall_air_time: f32,
    /// Velocidad horizontal suavizada del personaje (aceleración y frenado como en el juego).
    move_vel: [f32; 2],
    /// Sonidos: reproductor, índice de bancos (se carga en segundo plano), explorador y sonido de caída elegido.
    sound: Option<sound::SoundPlayer>,
    sfx_rx: Option<mpsc::Receiver<Result<crate::audio::SfxIndex, String>>>,
    sfx: Option<crate::audio::SfxIndex>,
    snd_open: bool,
    snd_bank: usize,
    snd_idx: usize,
    /// Sonido elegido para cada situación (ver `audio::ROLES`) y la que se está asignando en el explorador.
    choices: [Option<(usize, usize)>; crate::audio::ROLES.len()],
    snd_role: usize,
    /// Sonidos por defecto de cada situación (se elige uno al azar) y semilla del azar.
    pools: [Vec<(usize, usize)>; crate::audio::ROLES.len()],
    rng: u32,
    sfx_requests: Vec<(usize, f32)>,
    step_dist: f32,
    crash_cooldown: f32,
    prev_car_speed: f32,
    fall_sound_played: bool,
    /// Último resumen de modelos que no se pudieron cargar.
    load_stats: String,
    /// CJ cargado en segundo plano, su canal, y el estado de su animación.
    char_rx: Option<mpsc::Receiver<Result<Character, String>>>,
    cj: Option<Character>,
    cj_verts: Vec<[f32; 3]>,
    cj_anim: Option<usize>,
    cj_time: f32,
    cj_yaw: f32,
    cj_offset: f32,
    /// Coche cargado de los archivos del juego, su simulación y si el jugador lo conduce.
    veh_rx: Option<mpsc::Receiver<Result<LoadedVehicle, String>>>,
    veh: Option<LoadedVehicle>,
    veh_sim: Option<VehicleSim>,
    driving: bool,
    enter_pending: bool,
    /// Animación elegida a mano para probarla (`None` = automática según lo que hace el personaje).
    test_anim: Option<usize>,
    /// Milisegundos medios (suavizados) que cuestan la física y el personaje por fotograma.
    ms_physics: f32,
    ms_char: f32,
    last_frame: Instant,
    fps_since: Instant,
    fps_frames: u32,
    // El orden importa: la GPU (superficie) debe soltarse antes que la ventana.
    gpu: Option<Gpu>,
    window: Option<Arc<Window>>,
}

struct TouchState {
    start: (f32, f32),
    last: (f32, f32),
    left: bool,
    /// Dedo sobre el stick dibujado (centro fijo) en vez de un arrastre libre.
    fixed_stick: bool,
}

/// Punto del mapa que se carga: Grove Street, Los Santos.
const MAP_CENTER: [f32; 2] = [2495.0, -1665.0];
/// Velocidad de vuelo con el stick al máximo (metros por segundo).
const FLY_SPEED: f32 = 40.0;
/// Velocidad caminando (stick poco inclinado).
const WALK_SLOW: f32 = 1.9;
/// Trote (stick a medias) y carrera a fondo (stick al máximo o botón CORRER).
const JOG_SPEED: f32 = 4.4;
const SPRINT_SPEED: f32 = 6.8;
const SOUND_LOG_DIR: &str = "/storage/emulated/0/GTASA-engine-logs";
/// Altura de los ojos en primera persona (sin CJ).
const EYE_HEIGHT: f32 = crate::physics::EYE_HEIGHT;
/// Lado de las esquinas táctiles que cambian de vista, de modo y saltan.
/// Distancia de la cámara al personaje (tercera persona) y altura a la que mira (metros).
const CAM_DIST: f32 = 3.4;
const CAM_TARGET_H: f32 = 1.3;

impl App {
    /// Recalcula qué mostrar. Se llama en cada `resumed`, así al volver de Ajustes se actualiza solo.
    fn refresh_screen(&mut self) {
        let access = handoff::has_all_files_access(&self.android);
        if access == Some(false) && !self.opened_settings {
            self.opened_settings = true;
            logfile::line("Sin acceso a todos los archivos: abriendo Ajustes para concederlo");
            if !handoff::open_all_files_settings(&self.android) {
                logfile::line("No se pudo abrir la pantalla de Ajustes");
            }
        }

        if let Some(cfg) = handoff::config_json(&self.android) {
            logfile::line(&format!("Configuracion recibida del launcher: {cfg}"));
        }

        let (dir, source): (Option<PathBuf>, &str) = if let Some(d) = handoff::game_dir(&self.android) {
            (Some(d), "launcher")
        } else if let Some(d) = logfile::remembered_dir() {
            (Some(d), "recordada")
        } else if let Some(d) = game::find_game_dir(Path::new("/storage/emulated/0"), 2, 300) {
            (Some(d), "busqueda")
        } else {
            (None, "ninguna")
        };

        let report = dir.as_deref().map(game::analyze);
        if let Some(r) = &report {
            logfile::line(&r.describe());
            if r.status == game::Status::DataReadable {
                logfile::remember_dir(&r.dir);
            }
        } else {
            logfile::line("No se encontro ninguna carpeta de GTA San Andreas");
        }

        let gpu_line = self
            .gpu
            .as_ref()
            .map(|g| format!("{} - {} (DXT EN GPU: {})", g.backend, g.adapter_desc, if g.bc_supported { "SI" } else { "NO" }));
        let (lines, bg) = screen::build(&ScreenInput {
            source,
            report: report.as_ref(),
            all_files_access: access,
            gpu: gpu_line.as_deref(),
        });

        // Informe de texturas en segundo plano (puede tardar varios segundos en leer cientos de TXD).
        self.textures_rx = None;
        self.model_rx = None;
        if let Some(stop) = self.stream_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.stream_rx = None;
        self.stream_announced = false;
        self.physics = CollisionWorld::default();
        self.player = None;
        self.jump_pending = false;
        self.load_stats.clear();
        self.char_rx = None;
        self.veh_rx = None;
        self.veh = None;
        self.veh_sim = None;
        self.driving = false;
        self.cj = None;
        self.cj_anim = None;
        self.test_anim = None;
        if let Some(g) = self.gpu.as_mut() {
            g.update_character(&[], None);
            g.update_vehicle(None);
        }
        self.extra.clear();
        let mut shown = lines.clone();
        if let Some(r) = report.as_ref().filter(|r| r.status == game::Status::DataReadable) {
            shown.push(String::new());
            shown.push("ANALIZANDO TEXTURAS Y MODELOS...".into());
            let (tx, rx) = mpsc::channel();
            let (mtx, mrx) = mpsc::channel();
            let (ptx, prx) = mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_thread = stop.clone();
            let cam = self.cam_shared.clone();
            if let Ok(mut c) = cam.lock() {
                *c = MAP_CENTER;
            }
            if let Some(g) = self.gpu.as_mut() {
                g.camera = crate::camera::Camera::new([MAP_CENTER[0] - 30.0, MAP_CENTER[1], 60.0], 0.0, -0.2);
            }
            // Sonda de audio: archivos de `audio/` (para aprender el formato de los bancos de sonido de CJ).
            for (rel, label) in [("audio/SFX", "SFX"), ("audio/CONFIG", "CONFIG")] {
                if let Some(p) = crate::game::find_ci(&r.dir, rel) {
                    let txt = crate::audio::probe_dir(&p, label);
                    let _ = std::fs::write(format!("/storage/emulated/0/GTASA-engine-logs/audio_{}.txt", label.to_ascii_lowercase()), &txt);
                } else {
                    logfile::line(&format!("AUDIO: no se encontro {rel}"));
                }
            }
            // Bancos de sonido del juego: se leen las cabeceras en segundo plano.
            if let (Some(sfx_dir), Some(cfg_dir)) = (crate::game::find_ci(&r.dir, "audio/SFX"), crate::game::find_ci(&r.dir, "audio/CONFIG")) {
                let (tx, rx) = mpsc::channel();
                self.sfx_rx = Some(rx);
                std::thread::spawn(move || {
                    let res = crate::audio::SfxIndex::load(&sfx_dir, &cfg_dir);
                    if let Ok(i) = &res {
                        let _ = std::fs::write(format!("{SOUND_LOG_DIR}/audio_bancos.txt"), i.summary());
                    }
                    let _ = tx.send(res);
                });
            }
            // Agua real del juego (`data/water.dat`): ríos, estanques y mar a su altura.
            if let Some(g) = self.gpu.as_mut() {
                match crate::game::find_ci(&r.dir, "data/water.dat").and_then(|p| std::fs::read(p).ok()) {
                    Some(b) => {
                        let zones = crate::water::parse_water_dat(&String::from_utf8_lossy(&b));
                        let tris = crate::water::triangles(&zones);
                        logfile::line(&format!("WATER.DAT: {} ZONAS ({} VISIBLES)", zones.len(), zones.iter().filter(|z| z.visible()).count()));
                        g.set_water_zones(&tris);
                    }
                    None => logfile::line("WATER.DAT: no se encontro data/water.dat"),
                }
            }
            let (ctx, crx) = mpsc::channel();
            let cdir = r.dir.clone();
            std::thread::spawn(move || {
                let res = character::load_character(&cdir);
                match &res {
                    Ok(c) => logfile::line(&c.report.join(" | ")),
                    Err(e) => logfile::line(&format!("CJ: {e}")),
                }
                let _ = ctx.send(res);
            });
            self.char_rx = Some(crx);
            let (vtx, vrx) = mpsc::channel();
            let vdir = r.dir.clone();
            std::thread::spawn(move || {
                let res = vehicle::load_vehicle(&vdir);
                match &res {
                    Ok(v) => logfile::line(&v.report.join(" | ")),
                    Err(e) => logfile::line(&format!("COCHE: {e}")),
                }
                let _ = vtx.send(res);
            });
            self.veh_rx = Some(vrx);
            let dir = r.dir.clone();
            std::thread::spawn(move || {
                let lines = assets::full_report(&dir, 300);
                logfile::line(&lines.join("\n"));
                let _ = tx.send(lines);
                let t0 = std::time::Instant::now();
                let model = viewer::load_showcase(&dir);
                match &model {
                    Ok(m) => logfile::line(&format!("{} ({:.1} s)", m.describe().join(" | "), t0.elapsed().as_secs_f32())),
                    Err(e) => logfile::line(&format!("Modelo de muestra: {e}")),
                }
                let _ = mtx.send(model);
                // El hilo se queda cargando y descargando zonas según donde esté la cámara.
                streaming::run(&dir, cam, ptx, stop_thread);
            });
            self.textures_rx = Some(rx);
            self.model_rx = Some(mrx);
            self.stream_rx = Some(prx);
            self.stream_stop = Some(stop);
        }
        self.base = Some((lines, bg));

        if let Some(g) = self.gpu.as_mut() {
            g.set_screen_text(shown, bg);
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}

impl App {
    /// Redibuja la pantalla de informe: base + líneas extra.
    fn show_extra(&mut self) {
        if let (Some((base, bg)), Some(g)) = (&self.base, self.gpu.as_mut()) {
            let mut all = base.clone();
            all.push(String::new());
            all.extend(self.extra.iter().cloned());
            g.set_screen_text(all, *bg);
        }
    }

    /// Aplica los mensajes del hilo de streaming (unos pocos por fotograma para no provocar tirones).
    fn poll_map(&mut self) {
        for _ in 0..4 {
            let Some(rx) = &self.stream_rx else { return };
            let Ok(msg) = rx.try_recv() else { return };
            if let StreamMsg::Failed(e) = &msg {
                logfile::line(&format!("Mapa por zonas: {e}"));
                self.extra.push(format!("MAPA 3D: NO SE PUDO PREPARAR ({e})"));
                self.stream_rx = None;
                self.show_extra();
                return;
            }
            if let StreamMsg::Stats(s) = &msg {
                self.load_stats = s.clone();
                continue;
            }
            if let StreamMsg::Debug(d) = &msg {
                logfile::line(&format!("Diagnostico: {d}"));
                self.extra.push(format!("DIAGNOSTICO {d}"));
                self.show_extra();
                continue;
            }
            // La física guarda su propia copia de lo cargado: colisiones de modelos y dónde está cada objeto.
            if matches!(msg, StreamMsg::AddCollision(_)) {
                if let StreamMsg::AddCollision(list) = msg {
                    for (id, mesh) in list {
                        self.physics.add_mesh(id, mesh);
                    }
                }
                continue;
            }
            match &msg {
                StreamMsg::AddCell { cell, instances } if !streaming::is_lod_key(*cell) => {
                    let placed = instances.iter().map(|i| Placed { model: i.model, pos: i.pos, rot: i.rot }).collect();
                    self.physics.add_cell(*cell, placed);
                }
                StreamMsg::RemoveCell(c) => self.physics.remove_cell(*c),
                StreamMsg::RemoveModels(ids) => self.physics.remove_models(ids),
                _ => {}
            }
            let is_cell = matches!(msg, StreamMsg::AddCell { .. });
            if let Some(g) = self.gpu.as_mut() {
                g.apply_stream(msg);
                if let Some(e) = &g.mesh_error {
                    logfile::line(&format!("Visor 3D no disponible: {e}"));
                    self.extra.push(format!("VISOR 3D NO DISPONIBLE: {e}"));
                    self.stream_rx = None;
                    if let Some(stop) = &self.stream_stop {
                        stop.store(true, Ordering::Relaxed);
                    }
                    self.show_extra();
                    return;
                }
            }
            if is_cell && !self.stream_announced && self.gpu.as_ref().map_or(false, |g| g.has_map()) {
                self.stream_announced = true;
                self.extra.push("MAPA 3D POR ZONAS LISTO. EN EL MAPA: IZQUIERDA = MOVER, DERECHA = MIRAR, ESQUINA SUPERIOR IZQUIERDA = CAMBIAR VISTA".into());
                self.show_extra();
            }
        }
    }

    /// Mueve la cámara con los dedos y actualiza los FPS. Se llama en cada fotograma.
    fn update_frame(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.fps_frames += 1;
        self.spawn_car_if_needed();
        let car_ui = self.car_ui();
        let mut char_update: Option<(f32, Option<f32>)> = None;
        let anim_caption = self.anim_caption();
        let body_caption = self.body_caption();
        let snd_caption = self.snd_open.then(|| format!("EXPLORADOR DE SONIDOS (BCO = BANCO, SON = SONIDO, ROL = CAMBIAR PARA QUE SITUACION, USAR = ASIGNAR): {}", self.sound_label()));
        let (sw, sh) = self.window.as_ref().map(|w| (w.inner_size().width as f32, w.inner_size().height as f32)).unwrap_or((1.0, 1.0));
        let mut stick_knob: Option<(i8, i8)> = None;
        let vehicle_mats = self.vehicle_matrices();
        let Some(g) = self.gpu.as_mut() else { return };
        if g.mode == ViewMode::Map {
            let (mut fwd, mut side) = (0.0f32, 0.0f32);
            let mut knob = None;
            for t in self.touches.values().filter(|t| t.left) {
                if t.fixed_stick {
                    let v = touchui::stick_vector(sw, sh, t.last.0, t.last.1);
                    fwd = -v[1];
                    side = v[0];
                    knob = Some(touchui::quantize_knob(v));
                } else {
                    fwd = (-(t.last.1 - t.start.1) / 120.0).clamp(-1.0, 1.0);
                    side = ((t.last.0 - t.start.0) / 120.0).clamp(-1.0, 1.0);
                }
            }
            stick_knob = knob;
            let run_held = self.held.values().any(|b| *b == Button::Run);
            let looking = self.touches.values().any(|t| !t.left);
            let accel_held = self.held.values().any(|b| *b == Button::Accel);
            let brake_held = self.held.values().any(|b| *b == Button::Brake);
            // Entrar o salir del coche.
            if std::mem::take(&mut self.enter_pending) {
                match (self.driving, self.veh_sim.as_ref(), self.player.as_mut()) {
                    (true, Some(sim), Some(p)) => {
                        let right = sim.to_world([2.4, 0.0, 0.0]);
                        p.pos = [right[0], right[1], sim.pos[2] + 0.6];
                        p.vz = 0.0;
                        self.driving = false;
                        self.sfx_requests.push((crate::audio::ROLE_DOOR, 0.8));
                    }
                    (false, Some(_), Some(_)) if car_ui == CarUi::Near => {
                        self.driving = true;
                        self.sfx_requests.push((crate::audio::ROLE_DOOR, 0.8));
                    }
                    _ => {}
                }
            }
            // El coche se simula siempre que exista (aunque nadie lo conduzca: frena solo y se queda quieto).
            if let (Some(sim), Some(v)) = (self.veh_sim.as_mut(), self.veh.as_ref()) {
                let input = if self.driving {
                    let throttle = if accel_held { 1.0 } else if brake_held { -1.0 } else if fwd.abs() > 0.15 { fwd } else { 0.0 };
                    vehicle::Input { throttle, steer: side, handbrake: false }
                } else {
                    vehicle::Input { throttle: 0.0, steer: 0.0, handbrake: true }
                };
                sim.step(&self.physics, &v.handling, &v.model.spec, input, dt);
                // Choque: el coche pierde de golpe mucha velocidad.
                let sp = sim.speed.abs();
                let lost = self.prev_car_speed - sp;
                self.prev_car_speed = sp;
                if self.driving && lost > 3.5 && self.crash_cooldown <= 0.0 {
                    self.crash_cooldown = 0.5;
                    self.sfx_requests.push((crate::audio::ROLE_CRASH, (lost / 12.0).clamp(0.35, 1.0)));
                }
                if sim.pos[2] < -3.0 {
                    // Se cayó fuera del mapa: vuelve a aparecer en el aire sobre su sitio.
                    sim.pos[2] = 30.0;
                    sim.vz = 0.0;
                    sim.speed = 0.0;
                }
            }
            if self.driving {
                if let (Some(sim), Some(p)) = (self.veh_sim.as_ref(), self.player.as_mut()) {
                    p.pos = sim.pos;
                    p.vz = 0.0;
                    // Cámara de persecución: detrás del coche, girando suavemente con él.
                    let f = sim.forward();
                    let want = f[1].atan2(f[0]);
                    let mut d = want - g.camera.yaw;
                    while d > std::f32::consts::PI { d -= 2.0 * std::f32::consts::PI; }
                    while d < -std::f32::consts::PI { d += 2.0 * std::f32::consts::PI; }
                    g.camera.yaw += d * (3.0 * dt).min(1.0);
                    let (sy, cy) = g.camera.yaw.sin_cos();
                    let (sp, cp) = g.camera.pitch.sin_cos();
                    let target = [sim.pos[0], sim.pos[1], sim.pos[2] + 1.4];
                    g.camera.pos = [target[0] - cp * cy * 7.5, target[1] - cp * sy * 7.5, target[2] - sp * 7.5];
                    g.update_character(&[], None);
                }
            } else if let Some(p) = self.player.as_mut() {
                let (sy, cy) = g.camera.yaw.sin_cos();
                let mag = (fwd * fwd + side * side).sqrt().min(1.0);
                // Poco stick = caminar, a medias = trotar, a fondo (o botón CORRER) = esprintar.
                let want_speed = if mag < 0.05 { 0.0 } else if run_held || mag >= 0.85 { SPRINT_SPEED } else if mag >= 0.4 { JOG_SPEED } else { WALK_SLOW };
                let dir = [cy * fwd + sy * side, sy * fwd - cy * side];
                let dl = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt().max(1e-6);
                // La velocidad no salta de golpe: acelera y frena con suavidad, como el personaje del juego.
                let cur = self.move_vel[0].hypot(self.move_vel[1]);
                let rate = if want_speed > cur { 9.0 } else { 14.0 };
                let k = 1.0 - (-rate * dt).exp();
                self.move_vel[0] += (dir[0] / dl * want_speed - self.move_vel[0]) * k;
                self.move_vel[1] += (dir[1] / dl * want_speed - self.move_vel[1]) * k;
                if want_speed == 0.0 && self.move_vel[0].hypot(self.move_vel[1]) < 0.15 {
                    self.move_vel = [0.0, 0.0];
                }
                let wish = self.move_vel;
                let speed = wish[0].hypot(wish[1]);
                p.facing = [self.cj_yaw.cos(), self.cj_yaw.sin()];
                let t0 = Instant::now();
                p.step(&self.physics, wish, dt, std::mem::take(&mut self.jump_pending));
                self.ms_physics += (t0.elapsed().as_secs_f32() * 1000.0 - self.ms_physics) * 0.05;
                if self.cj.is_some() {
                    // Tercera persona: la cámara orbita detrás del personaje.
                    let (sp, cp) = g.camera.pitch.sin_cos();
                    let fwd3 = [cp * cy, cp * sy, sp];
                    let target = [p.pos[0], p.pos[1], p.pos[2] + CAM_TARGET_H];
                    g.camera.pos = [target[0] - fwd3[0] * CAM_DIST, target[1] - fwd3[1] * CAM_DIST, target[2] - fwd3[2] * CAM_DIST];
                    // La cámara se va colocando detrás del personaje cuando corre hacia un lado (si no se está moviendo a mano).
                    if !looking && want_speed > 0.0 && fwd > 0.3 && speed > 1.0 {
                        let want = dir[1].atan2(dir[0]);
                        let d = character::angle_diff(want, g.camera.yaw);
                        g.camera.look(d * (1.8 * fwd * dt).min(1.0), 0.0);
                    }
                    char_update = Some((speed, (speed > 0.5).then(|| wish[1].atan2(wish[0]))));
                } else {
                    g.camera.pos = [p.pos[0], p.pos[1], p.pos[2] + EYE_HEIGHT];
                }
            } else if fwd != 0.0 || side != 0.0 {
                g.camera.advance(fwd, side, FLY_SPEED * dt);
            }
            // El hilo de carga sigue a la cámara.
            if let Ok(mut c) = self.cam_shared.lock() {
                *c = [g.camera.pos[0], g.camera.pos[1]];
            }
        }
        let secs = now.duration_since(self.fps_since).as_secs_f32();
        if secs >= 1.0 {
            let fps = self.fps_frames as f32 / secs;
            self.fps_frames = 0;
            self.fps_since = now;
            if g.mode == ViewMode::Map {
                let p = g.camera.pos;
                let (shown, total) = g.map_stats;
                let (cells, models, images, tex_mb) = g.world_stats();
                let (col_models, col_cells) = self.physics.counts();
                let under = match &self.player {
                    Some(pl) => match self.physics.ground_info(pl.pos[0], pl.pos[1], pl.pos[2] + 1.0, 60.0) {
                        Some((name, z)) => format!("BAJO LOS PIES: {} (SUELO A Z {:.1})", name.to_ascii_uppercase(), z),
                        None => "BAJO LOS PIES: NADA (SIN COLISION DE SUELO)".to_string(),
                    },
                    None => String::new(),
                };
                let mode = match &self.player {
                    None => "VOLANDO".to_string(),
                    Some(pl) if pl.no_ground => "A PIE (SIN SUELO CARGADO AUN)".to_string(),
                    Some(pl) => format!("A PIE {}", if pl.on_ground { "EN EL SUELO" } else { "EN EL AIRE" }),
                };
                let caption = vec![
                    format!("MAPA {:.0} FPS  POS {:.0} {:.0} {:.0}  DIBUJA {}/{}", fps, p[0], p[1], p[2], shown, total),
                    format!("ZONAS {}  MODELOS {}  TEXTURAS {} ({:.0} MB)", cells, models, images, tex_mb),
                    format!("{mode}  COLISION {col_models} MODELOS EN {col_cells} ZONAS"),
                    "STICK = MOVER  ARRASTRAR A LA DERECHA = MIRAR  BOTONES A LA DERECHA".to_string(),
                ];
                let mut caption = caption;
                if let Some(sim) = &self.veh_sim {
                    caption.push(format!("COCHE {} {:.0} KM/H", if self.driving { "CONDUCIENDO" } else { "APARCADO" }, sim.speed.abs() * 3.6));
                }
                if !under.is_empty() {
                    caption.push(under);
                }
                if let Some(a) = anim_caption {
                    caption.push(a);
                    if let Some(b) = body_caption {
                        caption.push(b);
                    }
                    caption.push(format!("FISICA {:.2} MS  PERSONAJE {:.2} MS", self.ms_physics, self.ms_char));
                    if let Some(c) = &self.cj {
                        caption.push(c.heights(&self.cj_verts, self.cj_offset));
                        caption.extend(c.summary());
                    }
                }
                if let Some(c) = snd_caption {
                    caption.push(c);
                }
                if !self.load_stats.is_empty() {
                    caption.push(self.load_stats.clone());
                }
                g.set_map_caption(caption);
            }
        }
        // Controles táctiles dibujados y aviso de captura.
        if let Some(note) = g.take_capture_note() {
            logfile::line(&note);
            self.toast = Some((note, now));
        }
        if self.toast.as_ref().is_some_and(|(_, at)| now.duration_since(*at).as_secs_f32() > 4.0) {
            self.toast = None;
        }
        let ui_mode = match g.mode {
            ViewMode::Report => UiMode::Report,
            ViewMode::Model => UiMode::Model,
            ViewMode::Map => UiMode::Map { walking: self.player.is_some(), has_cj: self.cj.is_some(), car: car_ui, snd: self.snd_open },
        };
        let mut pressed: Vec<Button> = self.held.values().copied().collect();
        pressed.sort_by_key(|b| *b as u8);
        pressed.dedup();
        if stick_knob.is_some() {
            pressed.push(Button::Stick);
        }
        let mats = if g.mode == ViewMode::Map { vehicle_mats } else { None };
        g.update_vehicle(mats);
        g.set_ui(UiState { mode: ui_mode, pressed, knob: stick_knob, toast: self.toast.as_ref().map(|(t, _)| t.clone()) });
        let t1 = Instant::now();
        match char_update {
            Some((speed, heading)) => {
                self.update_character(dt, speed, heading);
                self.ms_char += (t1.elapsed().as_secs_f32() * 1000.0 - self.ms_char) * 0.05;
            }
            // Fuera del modo a pie el personaje se esconde.
            None if self.player.is_none() => self.update_character(dt, 0.0, None),
            None => {}
        }
        self.crash_cooldown = (self.crash_cooldown - dt).max(0.0);
        for (role, vol) in std::mem::take(&mut self.sfx_requests) {
            self.play_role(role, vol);
        }
    }

    /// Recoge lo que han terminado los hilos de fondo (informe de recursos y modelo de muestra).
    fn poll_background(&mut self) {
        if let Some(rx) = &self.sfx_rx {
            if let Ok(res) = rx.try_recv() {
                self.sfx_rx = None;
                match res {
                    Ok(i) => {
                        logfile::line(&format!("SONIDOS: {} BANCOS LEIDOS", i.banks.len()));
                        let saved = std::fs::read_to_string(format!("{SOUND_LOG_DIR}/sonidos.txt")).unwrap_or_default();
                        self.choices = crate::audio::parse_choices(&saved);
                        // Archivo antiguo con solo el sonido de caída.
                        if self.choices[0].is_none() {
                            self.choices[0] = std::fs::read_to_string(format!("{SOUND_LOG_DIR}/sonido_caida.txt")).ok().and_then(|t| crate::audio::parse_choice(&t));
                        }
                        for c in self.choices.iter_mut() {
                            if c.is_some_and(|(b, n)| !i.banks.get(b).is_some_and(|k| n < k.sounds.len())) {
                                *c = None;
                            }
                        }
                        // Sonidos por defecto de las listas de la comunidad.
                        for (role, pak, bank, lo, hi) in crate::audio::DEFAULT_POOLS {
                            self.pools[role] = i.pool(pak, bank, lo, hi);
                        }
                        logfile::line(&format!("SONIDOS POR DEFECTO: {:?}", self.pools.iter().map(|p| p.len()).collect::<Vec<_>>()));
                        if self.sound.is_none() {
                            self.sound = sound::SoundPlayer::new(&self.android);
                        }
                        self.sfx = Some(i);
                    }
                    Err(e) => logfile::line(&format!("SONIDOS: NO SE PUDIERON LEER ({e})")),
                }
            }
        }
        if let Some(rx) = &self.textures_rx {
            if let Ok(lines) = rx.try_recv() {
                self.extra.extend(lines);
                self.textures_rx = None;
                self.show_extra();
            }
        }
        // El modelo se recoge después del informe para que las líneas salgan en orden.
        if self.textures_rx.is_none() {
            let got = self.model_rx.as_ref().and_then(|rx| rx.try_recv().ok());
            if let Some(res) = got {
                self.model_rx = None;
                self.extra.push(String::new());
                match res {
                    Ok(m) => {
                        let mut caption = m.describe();
                        caption.push("TOCA PARA CAMBIAR DE VISTA".into());
                        self.extra.extend(m.describe());
                        self.extra.push("TOCA LA PANTALLA PARA CAMBIAR DE VISTA (INFORME, MODELO, MAPA)".into());
                        if let Some(g) = self.gpu.as_mut() {
                            g.set_model(&m, caption);
                            if let Some(e) = &g.mesh_error {
                                logfile::line(&format!("Visor 3D no disponible: {e}"));
                                self.extra.pop();
                                self.extra.push(format!("VISOR 3D NO DISPONIBLE: {e}"));
                            }
                        }
                    }
                    Err(e) => self.extra.push(format!("MODELO 3D: NO SE PUDO PREPARAR ({e})")),
                }
                self.show_extra();
            }
        }
        self.poll_character();
        self.poll_vehicle();
        self.poll_map();
    }

    /// Relación del jugador con el coche para elegir los botones.
    fn car_ui(&self) -> CarUi {
        let (Some(sim), Some(p)) = (self.veh_sim.as_ref(), self.player.as_ref()) else { return CarUi::None };
        if self.driving {
            CarUi::Driving
        } else if (sim.pos[0] - p.pos[0]).hypot(sim.pos[1] - p.pos[1]) < 4.5 {
            CarUi::Near
        } else {
            CarUi::None
        }
    }

    /// Cuando hay coche cargado y jugador a pie, el coche aparece unos pasos por delante del jugador.
    fn spawn_car_if_needed(&mut self) {
        if self.veh.is_none() || self.veh_sim.is_some() {
            return;
        }
        let (Some(p), Some(g)) = (self.player.as_ref(), self.gpu.as_ref()) else { return };
        let yaw = g.camera.yaw;
        let pos = [p.pos[0] + yaw.cos() * 6.0, p.pos[1] + yaw.sin() * 6.0, p.pos[2] + 1.5];
        self.veh_sim = Some(VehicleSim::new(pos, yaw - std::f32::consts::FRAC_PI_2));
        logfile::line(&format!("Coche colocado en {:.0} {:.0} {:.0}", pos[0], pos[1], pos[2]));
    }

    /// Recoge el coche cuando el hilo de carga termina y lo sube a la GPU.
    fn poll_vehicle(&mut self) {
        let Some(rx) = &self.veh_rx else { return };
        let Ok(res) = rx.try_recv() else { return };
        self.veh_rx = None;
        self.extra.push(String::new());
        match res {
            Ok(v) => {
                self.extra.extend(v.report.iter().cloned());
                let up = self.gpu.as_mut().map(|g| g.set_vehicle(&v.model.body, &v.model.wheel));
                match up {
                    Some(Ok(())) => {
                        self.extra.push("COCHE LISTO: EN EL MAPA PASA A PIE (CAMINAR), ACERCATE Y PULSA ENTRAR".into());
                        self.veh = Some(v);
                    }
                    Some(Err(e)) => self.extra.push(format!("COCHE NO SE PUDO SUBIR A LA GPU: {e}")),
                    None => {}
                }
            }
            Err(e) => self.extra.push(format!("COCHE: NO SE PUDO CARGAR ({e})")),
        }
        self.show_extra();
    }

    /// Matrices del coche y las cuatro ruedas para dibujarlas este fotograma.
    fn vehicle_matrices(&self) -> Option<[crate::math::Mat4; 5]> {
        use crate::math;
        let (sim, v) = (self.veh_sim.as_ref()?, self.veh.as_ref()?);
        let body = sim.body_matrix();
        let mut out = [body; 5];
        for i in 0..4 {
            let w = v.model.spec.wheels[i];
            let left = i % 2 == 0;
            let mut local = math::translation(w[0], w[1], w[2]);
            if i < 2 {
                local = math::mul(&local, &math::rotation_z(-sim.steer_angle));
            }
            if left {
                local = math::mul(&local, &math::rotation_z(std::f32::consts::PI));
            }
            let roll = if left { sim.wheel_spin } else { -sim.wheel_spin };
            local = math::mul(&local, &math::rotation_x(roll));
            out[i + 1] = math::mul(&body, &local);
        }
        Some(out)
    }

    /// Recoge a CJ cuando el hilo de carga termina y lo sube a la GPU.
    fn poll_character(&mut self) {
        let Some(rx) = &self.char_rx else { return };
        let Ok(res) = rx.try_recv() else { return };
        self.char_rx = None;
        self.extra.push(String::new());
        match res {
            Ok(c) => {
                self.extra.extend(c.report.iter().cloned());
                let up = self.gpu.as_mut().map(|g| g.set_character(&c.model));
                match up {
                    Some(Ok(())) => self.cj = Some(c),
                    Some(Err(e)) => self.extra.push(format!("CJ NO SE PUDO SUBIR A LA GPU: {e}")),
                    None => {}
                }
            }
            Err(e) => self.extra.push(format!("CJ: NO SE PUDO CARGAR ({e})")),
        }
        self.show_extra();
    }

    /// Elige la animación de CJ según lo que hace (o la que se está probando), la avanza y mueve sus vértices.
    fn update_character(&mut self, dt: f32, speed: f32, heading: Option<f32>) {
        let (Some(c), Some(g)) = (self.cj.as_ref(), self.gpu.as_mut()) else { return };
        let Some(p) = self.player.as_ref() else {
            g.update_character(&[], None);
            return;
        };
        if let Some(h) = heading {
            // Gira con suavidad hacia donde camina (como máximo ~11 rad/s) en vez de cambiar de golpe.
            self.cj_yaw = character::turn_toward(self.cj_yaw, h, 11.0 * dt);
        }
        if let Some(cl) = p.climb {
            self.cj_yaw = cl.dir[1].atan2(cl.dir[0]);
        }
        let p = *p;
        // Caída y aterrizaje: se mide la velocidad máxima de bajada en el aire y al tocar suelo se elige la animación.
        let airborne = !p.on_ground && !p.no_ground && p.climb.is_none();
        if airborne {
            if !self.was_air && p.vz > 3.0 {
                self.sfx_requests.push((crate::audio::ROLE_JUMP, 0.8));
            }
            self.was_air = true;
            self.fall_speed_max = self.fall_speed_max.max(-p.vz);
            self.fall_air_time += dt;
        } else {
            if self.was_air && p.on_ground {
                if self.fall_speed_max > 13.0 && self.fall_air_time > 0.55 {
                    self.land_timer = 1.4;
                    self.land_hard = true;
                    self.sfx_requests.push((crate::audio::ROLE_LAND, 1.0));
                } else if self.fall_speed_max > 7.5 {
                    self.land_timer = 0.55;
                    self.land_hard = false;
                    self.sfx_requests.push((crate::audio::ROLE_LAND, 0.6));
                }
            }
            self.was_air = false;
            self.fall_speed_max = 0.0;
            self.fall_air_time = 0.0;
        }
        self.land_timer = (self.land_timer - dt).max(0.0);
        self.punch_timer = (self.punch_timer - dt).max(0.0);
        if std::mem::take(&mut self.punch_pending) && self.punch_timer <= 0.0 && p.on_ground && p.climb.is_none() {
            let names = [["FIGHTA_1", "FIGHTA_M"], ["FIGHTA_2", "FIGHTA_M"], ["FIGHTA_3", "FIGHTA_M"]];
            let set = names[(self.punch_count % 3) as usize];
            self.punch_count += 1;
            self.punch_anim = set.iter().find_map(|n| c.find_anim(n));
            if let Some(i) = self.punch_anim {
                self.sfx_requests.push((crate::audio::ROLE_PUNCH, 0.9));
                self.punch_timer = c.anim_duration(i).clamp(0.2, 1.5);
                self.cj_time = 0.0;
                self.cj_anim = None;
            }
        }
        let (punching, landing, land_hard, falling) = (self.punch_timer > 0.0 && self.punch_anim.is_some(), self.land_timer > 0.0, self.land_hard, airborne && self.fall_air_time > 0.45 && p.vz < -6.0);
        if falling && !self.fall_sound_played {
            self.fall_sound_played = true;
            self.sfx_requests.push((crate::audio::ROLE_FALL, 1.0));
        }
        if p.on_ground {
            self.fall_sound_played = false;
        }
        let punch_anim = self.punch_anim;
        let auto = || -> Option<usize> {
            let pick = |names: &[&str]| names.iter().find_map(|n| c.find_anim(n));
            if let Some(cl) = p.climb {
                // Trepar: salto contra el muro, agarre y tirón para subir, y por último se pone de pie.
                let k = cl.t / cl.dur.max(0.01);
                return if k < 0.3 { pick(&["CLIMB_jump", "CLIMB_idle", "JUMP_launch"]) } else if k < 0.7 { pick(&["CLIMB_pull", "CLIMB_idle", "JUMP_glide"]) } else { pick(&["CLIMB_stand", "CLIMB_pull", "JUMP_glide"]) };
            }
            if punching {
                return punch_anim;
            }
            if landing && p.on_ground {
                return if land_hard { pick(&["FALL_collapse", "FALL_front", "FALL_land"]) } else { pick(&["FALL_land", "FALL_collapse"]) };
            }
            if falling {
                return pick(&["FALL_fall", "FALL_skydive", "JUMP_glide"]);
            }
            if !p.on_ground && !p.no_ground {
                if p.vz > 0.0 { pick(&["JUMP_launch", "JUMP_glide"]) } else { pick(&["JUMP_glide", "JUMP_launch"]) }
            } else if speed > 5.4 {
                pick(&["sprint_civi", "run_player", "WALK_player"])
            } else if speed > 2.9 {
                pick(&["run_player", "sprint_civi", "WALK_player"])
            } else if speed > 0.3 {
                pick(&["WALK_player", "run_player"])
            } else {
                pick(&["IDLE_stance", "Idle_stance", "idle_tired"])
            }
        };
        let chosen = self.test_anim.or_else(auto);
        if chosen != self.cj_anim {
            self.cj_anim = chosen;
            self.cj_time = 0.0;
            self.cj_offset = c.anim_offset(chosen);
        }
        // Los pasos siguen a la velocidad real (así los pies no patinan al acelerar o frenar).
        let loco = self.test_anim.is_none() && p.on_ground && p.climb.is_none() && !punching && !landing && speed > 0.3;
        let ref_speed = if speed > 5.4 { SPRINT_SPEED } else if speed > 2.9 { JOG_SPEED } else { WALK_SLOW };
        let rate = if loco { (speed / ref_speed).clamp(0.7, 1.35) } else { 1.0 };
        self.cj_time += dt * rate;
        // Pisadas: una por zancada.
        if loco {
            self.step_dist += speed * dt;
            let stride = if speed > 5.4 { 2.6 } else if speed > 2.9 { 2.0 } else { 1.1 };
            if self.step_dist >= stride {
                self.step_dist -= stride;
                self.sfx_requests.push((crate::audio::ROLE_STEP, 0.5));
            }
        } else {
            self.step_dist = 0.0;
        }
        // En el aire las animaciones de salto se reproducen una sola vez (no en bucle: parecería un segundo salto) y
        // los pies se quedan a la altura que dicta la física (si no, la propia animación sumaría otra subida).
        let air = ((!p.on_ground && !p.no_ground) || p.climb.is_some()) && self.test_anim.is_none();
        let dur = chosen.map_or(0.0, |i| c.anim_duration(i));
        let one_shot = (air || punching || landing || falling) && self.test_anim.is_none();
        let t = if one_shot && dur > 0.02 && !falling { self.cj_time.min(dur - 0.01) } else if falling && dur > 0.02 { self.cj_time % dur } else { self.cj_time };
        c.pose_vertices(chosen, t, &mut self.cj_verts);
        if air {
            let min_z = self.cj_verts.iter().map(|v| v[2]).fold(f32::MAX, f32::min);
            if min_z.is_finite() {
                self.cj_offset = -min_z;
            }
        }
        let m = character::world_matrix(p.pos, self.cj_yaw, self.cj_offset);
        g.update_character(&self.cj_verts, Some(m));
    }

    /// Reproduce el sonido (banco, sonido) del índice de audio del juego.
    fn play_sfx(&mut self, bank: usize, idx: usize, volume: f32) -> bool {
        let Some(sfx) = self.sfx.as_ref() else { return false };
        let Some((pcm, rate)) = sfx.pcm(bank, idx) else { return false };
        if self.sound.is_none() {
            self.sound = sound::SoundPlayer::new(&self.android);
        }
        match self.sound.as_mut().map(|s| s.play(&pcm, rate, volume)) {
            Some(Ok(())) => true,
            Some(Err(e)) => {
                logfile::line(&format!("SONIDO: no se pudo reproducir ({e})"));
                false
            }
            None => false,
        }
    }

    /// Reproduce el sonido de una situación: el que eligió el jugador o, si no, uno al azar de los de por defecto.
    fn play_role(&mut self, role: usize, volume: f32) {
        self.rng = self.rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let r = (self.rng >> 8) as usize;
        let pick = |pool: &Vec<(usize, usize)>| (!pool.is_empty()).then(|| pool[r % pool.len()]);
        let choice = self.choices[role].or_else(|| pick(&self.pools[role]));
        if let Some((b, i)) = choice {
            self.play_sfx(b, i, volume);
        }
    }

    /// Texto del sonido seleccionado en el explorador.
    fn sound_label(&self) -> String {
        let Some(sfx) = self.sfx.as_ref() else { return "SONIDOS: AUN CARGANDO O NO DISPONIBLES".into() };
        let Some(b) = sfx.banks.get(self.snd_bank) else { return "SONIDOS: SIN BANCO".into() };
        let secs = b.sounds.get(self.snd_idx).map_or(0.0, |s| s.seconds());
        format!("PARA {}: {} BCO {}/{} SON {}/{} {:.1} S", crate::audio::ROLES[self.snd_role].1, b.pak, self.snd_bank + 1, sfx.banks.len(), self.snd_idx + 1, b.sounds.len(), secs)
    }

    fn sound_button(&mut self, b: Button) {
        let now = Instant::now();
        if b == Button::Sounds {
            self.snd_open = !self.snd_open;
            if self.snd_open {
                let msg = if self.sfx.is_some() { format!("EXPLORADOR DE SONIDOS: {}", self.sound_label()) } else { self.sound_label() };
                self.toast = Some((msg, now));
            } else if let Some(s) = self.sound.as_mut() {
                s.stop_all();
            }
            return;
        }
        let Some(sfx) = self.sfx.as_ref() else {
            self.toast = Some((self.sound_label(), now));
            return;
        };
        let nb = sfx.banks.len();
        match b {
            Button::BankPrev => {
                self.snd_bank = (self.snd_bank + nb - 1) % nb;
                self.snd_idx = 0;
            }
            Button::BankNext => {
                self.snd_bank = (self.snd_bank + 1) % nb;
                self.snd_idx = 0;
            }
            Button::SndPrev | Button::SndNext => {
                let n = sfx.banks[self.snd_bank].sounds.len().max(1);
                self.snd_idx = if b == Button::SndNext { (self.snd_idx + 1) % n } else { (self.snd_idx + n - 1) % n };
            }
            Button::SndHear => {
                self.snd_role = (self.snd_role + 1) % crate::audio::ROLES.len();
                let cur = self.choices[self.snd_role].map_or("SIN ELEGIR".to_string(), |(b, i)| format!("BCO {} SON {}", b + 1, i + 1));
                self.toast = Some((format!("AHORA ASIGNAS: {} (ACTUAL: {})", crate::audio::ROLES[self.snd_role].1, cur), now));
                return;
            }
            Button::SndUse => {
                self.choices[self.snd_role] = Some((self.snd_bank, self.snd_idx));
                let ok = std::fs::write(format!("{SOUND_LOG_DIR}/sonidos.txt"), crate::audio::format_choices(&self.choices)).is_ok();
                self.toast = Some((format!("ASIGNADO {}{}", self.sound_label(), if ok { " (GUARDADO)" } else { "" }), now));
                return;
            }
            _ => {}
        }
        if let Some(s) = self.sound.as_mut() {
            s.stop_all();
        }
        let (bank, idx) = (self.snd_bank, self.snd_idx);
        let played = self.play_sfx(bank, idx, 1.0);
        self.toast = Some((format!("{}{}", self.sound_label(), if played { "" } else { " (NO SE PUDO REPRODUCIR)" }), now));
    }

    /// Texto de la forma del cuerpo para la pantalla (solo si CJ tiene variantes).
    fn body_caption(&self) -> Option<String> {
        let c = self.cj.as_ref()?;
        self.player.as_ref()?;
        (c.body_count() > 1).then(|| format!("CUERPO {}/{}  (ARRIBA CENTRO = CAMBIAR)", c.body + 1, c.body_count()))
    }

    fn cycle_body(&mut self) {
        if let Some(c) = self.cj.as_mut() {
            let n = c.body_count();
            if n > 1 {
                let next = (c.body + 1) % n;
                c.set_body(next);
            }
        }
    }

    /// Texto de la animación en uso para la pantalla.
    fn anim_caption(&self) -> Option<String> {
        let c = self.cj.as_ref()?;
        self.player.as_ref()?;
        let name = self.cj_anim.and_then(|i| c.anims.get(i)).map(|a| a.name.to_ascii_uppercase()).unwrap_or_else(|| "POSE DE REPOSO DEL ARCHIVO".into());
        Some(match self.test_anim {
            Some(i) if i >= c.anims.len() => "PRUEBA: POSE DE REPOSO SIN ANIMACION  (BOTONES ANIM)".to_string(),
            Some(i) => format!("PRUEBA DE ANIMACION {}/{}: {}  (BOTONES ANIM)", i + 1, c.anims.len(), name),
            None => format!("ANIMACION AUTOMATICA: {}  (BOTONES ANIM = PROBAR UNA POR UNA)", name),
        })
    }

    /// Cambia la animación de prueba: `forward` avanza, si no retrocede; después de la última vuelve a automática.
    fn step_test_anim(&mut self, forward: bool) {
        let Some(c) = self.cj.as_ref() else { return };
        let n = c.anims.len();
        if n == 0 {
            return;
        }
        // Orden: automática -> pose de reposo del archivo (índice n) -> animaciones 0..n-1 -> automática.
        self.test_anim = match (self.test_anim, forward) {
            (None, true) => Some(n),
            (None, false) => Some(n - 1),
            (Some(i), true) if i == n => Some(0),
            (Some(i), true) if i + 1 < n => Some(i + 1),
            (Some(_), true) => None,
            (Some(0), false) => Some(n),
            (Some(i), false) if i == n => None,
            (Some(i), false) => Some(i - 1),
        };
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let window = match event_loop.create_window(Window::default_attributes().with_title("GTA SA Engine")) {
                Ok(w) => Arc::new(w),
                Err(e) => {
                    logfile::line(&format!("No se pudo crear la ventana: {e}"));
                    event_loop.exit();
                    return;
                }
            };
            match Gpu::new(window.clone()) {
                Ok(g) => {
                    logfile::line(&format!("GPU lista: backend={} adaptador={}", g.backend, g.adapter_desc));
                    self.gpu = Some(g);
                }
                Err(e) => logfile::line(&format!("ERROR de GPU: {e}")),
            }
            self.window = Some(window);
        }
        self.refresh_screen();
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        // Android destruye la superficie al pasar a segundo plano.
        self.gpu = None;
        self.window = None;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Touch(t) => {
                let (w, h) = self.window.as_ref().map(|w| (w.inner_size().width as f32, w.inner_size().height as f32)).unwrap_or((1.0, 1.0));
                let (x, y) = (t.location.x as f32, t.location.y as f32);
                let car_ui_now = self.car_ui();
                let mut forward_anim: Option<bool> = None;
                let mut cycle_body = false;
                let mut snd_button: Option<Button> = None;
                match t.phase {
                    TouchPhase::Started => {
                        if let Some(g) = self.gpu.as_mut() {
                            let ui_mode = match g.mode {
                                ViewMode::Report => UiMode::Report,
                                ViewMode::Model => UiMode::Model,
                                ViewMode::Map => UiMode::Map { walking: self.player.is_some(), has_cj: self.cj.is_some(), car: car_ui_now, snd: self.snd_open },
                            };
                            match touchui::hit(w, h, ui_mode, x, y) {
                                Some(Button::Stick) => {
                                    self.touches.insert(t.id, TouchState { start: (x, y), last: (x, y), left: true, fixed_stick: true });
                                }
                                Some(Button::Jump) => {
                                    self.jump_pending = true;
                                    self.held.insert(t.id, Button::Jump);
                                }
                                Some(Button::Run) => {
                                    self.held.insert(t.id, Button::Run);
                                }
                                Some(Button::Punch) => {
                                    self.punch_pending = true;
                                    self.held.insert(t.id, Button::Punch);
                                }
                                Some(Button::Accel) => {
                                    self.held.insert(t.id, Button::Accel);
                                }
                                Some(Button::Brake) => {
                                    self.held.insert(t.id, Button::Brake);
                                }
                                Some(Button::Enter) => {
                                    self.enter_pending = true;
                                    self.held.insert(t.id, Button::Enter);
                                }
                                Some(Button::AnimPrev) => {
                                    forward_anim = Some(false);
                                    self.held.insert(t.id, Button::AnimPrev);
                                }
                                Some(Button::AnimNext) => {
                                    forward_anim = Some(true);
                                    self.held.insert(t.id, Button::AnimNext);
                                }
                                Some(b @ (Button::Sounds | Button::BankPrev | Button::BankNext | Button::SndPrev | Button::SndNext | Button::SndHear | Button::SndUse)) => {
                                    snd_button = Some(b);
                                    self.held.insert(t.id, b);
                                }
                                Some(Button::Body) => {
                                    cycle_body = true;
                                    self.held.insert(t.id, Button::Body);
                                }
                                Some(Button::Capture) => {
                                    g.request_capture();
                                    crate::streaming::DIAG_REQUEST.store(true, std::sync::atomic::Ordering::Relaxed);
                                    self.held.insert(t.id, Button::Capture);
                                }
                                Some(Button::Gameplay) => {
                                    if !g.show_map() {
                                        self.toast = Some(("EL MAPA AUN NO ESTA LISTO".to_string(), Instant::now()));
                                    }
                                    self.touches.clear();
                                }
                                Some(Button::Mode) => {
                                    self.driving = false;
                                    if self.player.take().is_none() {
                                        self.player = Some(Player::new([g.camera.pos[0], g.camera.pos[1], g.camera.pos[2] - EYE_HEIGHT]));
                                    }
                                    logfile::line(&format!("Modo: {}", if self.player.is_some() { "a pie" } else { "volando" }));
                                    self.touches.clear();
                                    self.held.clear();
                                }
                                Some(Button::View) => {
                                    let m = g.cycle_mode();
                                    logfile::line(&format!("Vista: {m:?}"));
                                    self.touches.clear();
                                    self.held.clear();
                                }
                                // Informe: arrastrar con el dedo lo desplaza.
                                None if g.mode == ViewMode::Report => {
                                    self.touches.insert(t.id, TouchState { start: (x, y), last: (x, y), left: false, fixed_stick: false });
                                }
                                None if g.mode != ViewMode::Map => {
                                    // Fuera del mapa, tocar en cualquier otro sitio cambia de vista como antes.
                                    let m = g.cycle_mode();
                                    logfile::line(&format!("Vista: {m:?}"));
                                    self.touches.clear();
                                }
                                None => {
                                    self.touches.insert(t.id, TouchState { start: (x, y), last: (x, y), left: x < w / 2.0, fixed_stick: false });
                                }
                            }
                        }
                    }
                    TouchPhase::Moved => {
                        if let (Some(ts), Some(g)) = (self.touches.get_mut(&t.id), self.gpu.as_mut()) {
                            if g.mode == ViewMode::Report {
                                let lines = ((ts.last.1 - y) / 36.0) as i32;
                                if lines != 0 {
                                    g.scroll_report(lines);
                                    ts.last = (x, y);
                                }
                            } else {
                                if !ts.left {
                                    g.camera.look(-(x - ts.last.0) * 0.005, -(y - ts.last.1) * 0.005);
                                }
                                ts.last = (x, y);
                            }
                        }
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        self.touches.remove(&t.id);
                        self.held.remove(&t.id);
                    }
                }
                if let Some(f) = forward_anim {
                    self.step_test_anim(f);
                }
                if cycle_body {
                    self.cycle_body();
                }
                if let Some(b) = snd_button {
                    self.sound_button(b);
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(g) = self.gpu.as_mut() {
                    g.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                self.poll_background();
                self.update_frame();
                if let Some(g) = self.gpu.as_mut() {
                    if let Err(e) = g.render() {
                        logfile::line(&format!("Error al dibujar: {e}"));
                    }
                }
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            _ => {}
        }
    }
}

#[no_mangle]
fn android_main(app: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("gtasa-engine"));
    std::panic::set_hook(Box::new(|info| logfile::line(&format!("PANIC: {info}"))));
    logfile::line("=== GTA SA Engine (esqueleto) iniciado ===");

    let event_loop = match EventLoop::builder().with_android_app(app.clone()).build() {
        Ok(el) => el,
        Err(e) => {
            logfile::line(&format!("No se pudo crear el bucle de eventos: {e}"));
            return;
        }
    };
    let mut handler = App { android: app, opened_settings: false, base: None, textures_rx: None, model_rx: None, extra: Vec::new(), stream_rx: None, stream_stop: None, cam_shared: Arc::new(Mutex::new(MAP_CENTER)), stream_announced: false, touches: HashMap::new(), held: HashMap::new(), toast: None, physics: CollisionWorld::default(), player: None, jump_pending: false, punch_pending: false, punch_timer: 0.0, punch_count: 0, punch_anim: None, land_timer: 0.0, land_hard: false, was_air: false, fall_speed_max: 0.0, fall_air_time: 0.0, move_vel: [0.0, 0.0], sound: None, sfx_rx: None, sfx: None, snd_open: false, snd_bank: 0, snd_idx: 0, choices: [None; crate::audio::ROLES.len()], snd_role: 0, pools: Default::default(), rng: 12345, sfx_requests: Vec::new(), step_dist: 0.0, crash_cooldown: 0.0, prev_car_speed: 0.0, fall_sound_played: false, load_stats: String::new(), char_rx: None, veh_rx: None, veh: None, veh_sim: None, driving: false, enter_pending: false, cj: None, cj_verts: Vec::new(), cj_anim: None, cj_time: 0.0, cj_yaw: 0.0, cj_offset: 0.0, test_anim: None, ms_physics: 0.0, ms_char: 0.0, last_frame: Instant::now(), fps_since: Instant::now(), fps_frames: 0, gpu: None, window: None };
    if let Err(e) = event_loop.run_app(&mut handler) {
        logfile::line(&format!("El bucle de eventos termino con error: {e}"));
    }
}

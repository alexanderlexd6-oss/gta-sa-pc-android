//! Punto de entrada Android (NativeActivity). Esqueleto de diagnóstico: abre ventana, inicializa la GPU,
//! localiza y analiza la carpeta del juego y MUESTRA EL ESTADO EN PANTALLA como texto. NO renderiza el juego.
//!
//! Carpeta del juego, por orden: la que pasa el launcher -> la última que se leyó bien -> búsqueda en
//! el almacenamiento (hasta 2 niveles). Si falta el permiso de archivos, abre Ajustes para concederlo.

mod gpu;
mod handoff;
mod logfile;

use crate::streaming::{self, StreamMsg};
use crate::physics::{CollisionWorld, Placed, Player, EYE_HEIGHT};
use crate::{assets, game, viewer};
use crate::screen::{self, ScreenInput};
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
    /// Colisiones de lo que hay cargado, jugador a pie (solo en modo caminar) y salto pedido.
    physics: CollisionWorld,
    player: Option<Player>,
    jump_pending: bool,
    /// Último resumen de modelos que no se pudieron cargar.
    load_stats: String,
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
}

/// Punto del mapa que se carga: Grove Street, Los Santos.
const MAP_CENTER: [f32; 2] = [2495.0, -1665.0];
/// Velocidad de vuelo con el stick al máximo (metros por segundo).
const FLY_SPEED: f32 = 40.0;
/// Velocidad a pie con el stick al máximo (corriendo).
const WALK_SPEED: f32 = 6.0;
/// Lado de las esquinas táctiles que cambian de vista, de modo y saltan.
const CORNER: f32 = 240.0;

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
        let Some(g) = self.gpu.as_mut() else { return };
        if g.mode == ViewMode::Map {
            let (mut fwd, mut side) = (0.0f32, 0.0f32);
            for t in self.touches.values().filter(|t| t.left) {
                fwd = (-(t.last.1 - t.start.1) / 120.0).clamp(-1.0, 1.0);
                side = ((t.last.0 - t.start.0) / 120.0).clamp(-1.0, 1.0);
            }
            if let Some(p) = self.player.as_mut() {
                let (sy, cy) = g.camera.yaw.sin_cos();
                let wish = [(cy * fwd + sy * side) * WALK_SPEED, (sy * fwd - cy * side) * WALK_SPEED];
                p.step(&self.physics, wish, dt, std::mem::take(&mut self.jump_pending));
                g.camera.pos = [p.pos[0], p.pos[1], p.pos[2] + EYE_HEIGHT];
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
                let mode = match &self.player {
                    None => "VOLANDO".to_string(),
                    Some(pl) if pl.no_ground => "A PIE (SIN SUELO CARGADO AUN)".to_string(),
                    Some(pl) => format!("A PIE {}", if pl.on_ground { "EN EL SUELO" } else { "EN EL AIRE" }),
                };
                let caption = vec![
                    format!("MAPA {:.0} FPS  POS {:.0} {:.0} {:.0}  DIBUJA {}/{}", fps, p[0], p[1], p[2], shown, total),
                    format!("ZONAS {}  MODELOS {}  TEXTURAS {} ({:.0} MB)", cells, models, images, tex_mb),
                    format!("{mode}  COLISION {col_models} MODELOS EN {col_cells} ZONAS"),
                    "ARRIBA IZQ = VISTA  ARRIBA DER = CAMINAR/VOLAR  ABAJO DER = SALTAR".to_string(),
                ];
                let mut caption = caption;
                if !self.load_stats.is_empty() {
                    caption.push(self.load_stats.clone());
                }
                g.set_map_caption(caption);
            }
        }
    }

    /// Recoge lo que han terminado los hilos de fondo (informe de recursos y modelo de muestra).
    fn poll_background(&mut self) {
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
        self.poll_map();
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
                match t.phase {
                    TouchPhase::Started => {
                        if let Some(g) = self.gpu.as_mut() {
                            let in_corner = x < CORNER && y < CORNER;
                            if g.mode == ViewMode::Map && x > w - CORNER && y < CORNER {
                                if self.player.take().is_none() {
                                    self.player = Some(Player::new([g.camera.pos[0], g.camera.pos[1], g.camera.pos[2] - EYE_HEIGHT]));
                                }
                                logfile::line(&format!("Modo: {}", if self.player.is_some() { "a pie" } else { "volando" }));
                                self.touches.clear();
                            } else if g.mode == ViewMode::Map && self.player.is_some() && x > w - CORNER && y > h - CORNER {
                                self.jump_pending = true;
                            } else if g.mode != ViewMode::Map || in_corner {
                                let m = g.cycle_mode();
                                logfile::line(&format!("Vista: {m:?}"));
                                self.touches.clear();
                            } else {
                                self.touches.insert(t.id, TouchState { start: (x, y), last: (x, y), left: x < w / 2.0 });
                            }
                        }
                    }
                    TouchPhase::Moved => {
                        if let (Some(ts), Some(g)) = (self.touches.get_mut(&t.id), self.gpu.as_mut()) {
                            if !ts.left {
                                g.camera.look(-(x - ts.last.0) * 0.005, -(y - ts.last.1) * 0.005);
                            }
                            ts.last = (x, y);
                        }
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        self.touches.remove(&t.id);
                    }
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
    let mut handler = App { android: app, opened_settings: false, base: None, textures_rx: None, model_rx: None, extra: Vec::new(), stream_rx: None, stream_stop: None, cam_shared: Arc::new(Mutex::new(MAP_CENTER)), stream_announced: false, touches: HashMap::new(), physics: CollisionWorld::default(), player: None, jump_pending: false, load_stats: String::new(), last_frame: Instant::now(), fps_since: Instant::now(), fps_frames: 0, gpu: None, window: None };
    if let Err(e) = event_loop.run_app(&mut handler) {
        logfile::line(&format!("El bucle de eventos termino con error: {e}"));
    }
}

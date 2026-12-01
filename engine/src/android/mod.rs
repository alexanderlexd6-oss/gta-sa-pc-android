//! Punto de entrada Android (NativeActivity). Esqueleto de diagnóstico: abre ventana, inicializa la GPU,
//! localiza y analiza la carpeta del juego y MUESTRA EL ESTADO EN PANTALLA como texto. NO renderiza el juego.
//!
//! Carpeta del juego, por orden: la que pasa el launcher -> la última que se leyó bien -> búsqueda en
//! el almacenamiento (hasta 2 niveles). Si falta el permiso de archivos, abre Ajustes para concederlo.

mod gpu;
mod handoff;
mod logfile;

use crate::{assets, game, viewer};
use crate::screen::{self, ScreenInput};
use gpu::Gpu;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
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
    // El orden importa: la GPU (superficie) debe soltarse antes que la ventana.
    gpu: Option<Gpu>,
    window: Option<Arc<Window>>,
}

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
        self.extra.clear();
        let mut shown = lines.clone();
        if let Some(r) = report.as_ref().filter(|r| r.status == game::Status::DataReadable) {
            shown.push(String::new());
            shown.push("ANALIZANDO TEXTURAS Y MODELOS...".into());
            let (tx, rx) = mpsc::channel();
            let (mtx, mrx) = mpsc::channel();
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
            });
            self.textures_rx = Some(rx);
            self.model_rx = Some(mrx);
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
                        caption.push("TOCA LA PANTALLA PARA VOLVER AL INFORME".into());
                        self.extra.extend(m.describe());
                        self.extra.push("TOCA LA PANTALLA PARA VER EL MODELO EN 3D".into());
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
            WindowEvent::Touch(t) if t.phase == TouchPhase::Started => {
                if let Some(g) = self.gpu.as_mut() {
                    let now_model = g.toggle_model();
                    logfile::line(if now_model { "Vista: modelo 3D" } else { "Vista: informe" });
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(g) = self.gpu.as_mut() {
                    g.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                self.poll_background();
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
    let mut handler = App { android: app, opened_settings: false, base: None, textures_rx: None, model_rx: None, extra: Vec::new(), gpu: None, window: None };
    if let Err(e) = event_loop.run_app(&mut handler) {
        logfile::line(&format!("El bucle de eventos termino con error: {e}"));
    }
}

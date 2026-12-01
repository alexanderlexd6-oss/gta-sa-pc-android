//! Punto de entrada Android (NativeActivity). Esqueleto de diagnóstico: abre ventana, inicializa la GPU,
//! localiza y analiza la carpeta del juego y MUESTRA EL ESTADO EN PANTALLA como texto. NO renderiza el juego.
//!
//! Carpeta del juego, por orden: la que pasa el launcher -> la última que se leyó bien -> búsqueda en
//! el almacenamiento (hasta 2 niveles). Si falta el permiso de archivos, abre Ajustes para concederlo.

mod gpu;
mod handoff;
mod logfile;

use crate::{assets, game};
use crate::screen::{self, ScreenInput};
use gpu::Gpu;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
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

        let gpu_line = self.gpu.as_ref().map(|g| format!("{} - {}", g.backend, g.adapter_desc));
        let (lines, bg) = screen::build(&ScreenInput {
            source,
            report: report.as_ref(),
            all_files_access: access,
            gpu: gpu_line.as_deref(),
        });

        // Informe de texturas en segundo plano (puede tardar varios segundos en leer cientos de TXD).
        self.textures_rx = None;
        let mut shown = lines.clone();
        if let Some(r) = report.as_ref().filter(|r| r.status == game::Status::DataReadable) {
            shown.push(String::new());
            shown.push("ANALIZANDO TEXTURAS Y MODELOS...".into());
            let (tx, rx) = mpsc::channel();
            let dir = r.dir.clone();
            std::thread::spawn(move || {
                let lines = assets::full_report(&dir, 300);
                logfile::line(&lines.join("\n"));
                let _ = tx.send(lines);
            });
            self.textures_rx = Some(rx);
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
            WindowEvent::Resized(size) => {
                if let Some(g) = self.gpu.as_mut() {
                    g.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                if let (Some(rx), Some((base, bg))) = (&self.textures_rx, &self.base) {
                    if let Ok(extra) = rx.try_recv() {
                        let mut all = base.clone();
                        all.push(String::new());
                        all.extend(extra);
                        if let Some(g) = self.gpu.as_mut() {
                            g.set_screen_text(all, *bg);
                        }
                        self.textures_rx = None;
                    }
                }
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
    let mut handler = App { android: app, opened_settings: false, base: None, textures_rx: None, gpu: None, window: None };
    if let Err(e) = event_loop.run_app(&mut handler) {
        logfile::line(&format!("El bucle de eventos termino con error: {e}"));
    }
}

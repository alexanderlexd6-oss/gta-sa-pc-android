//! Punto de entrada Android (NativeActivity). Esqueleto de diagnóstico: abre ventana, inicializa la GPU,
//! analiza la carpeta del juego y pinta un color de estado. NO renderiza el juego.
//!
//! Color de pantalla:  gris = sin ruta del launcher · amarillo = sin permiso de archivos ·
//!                     rojo = faltan archivos o están dañados · verde = datos base legibles.

mod gpu;
mod handoff;
mod logfile;

use crate::game::{self, GameReport, Status};
use gpu::Gpu;
use std::path::PathBuf;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::platform::android::activity::AndroidApp;
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::window::{Window, WindowId};

const GRAY: wgpu::Color = wgpu::Color { r: 0.15, g: 0.15, b: 0.15, a: 1.0 };
const YELLOW: wgpu::Color = wgpu::Color { r: 0.75, g: 0.6, b: 0.0, a: 1.0 };
const RED: wgpu::Color = wgpu::Color { r: 0.6, g: 0.08, b: 0.08, a: 1.0 };
const GREEN: wgpu::Color = wgpu::Color { r: 0.03, g: 0.3, b: 0.12, a: 1.0 };

struct App {
    color: wgpu::Color,
    // El orden importa: la GPU (superficie) debe soltarse antes que la ventana.
    gpu: Option<Gpu>,
    window: Option<Arc<Window>>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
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
        window.request_redraw();
        self.window = Some(window);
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
                if let Some(g) = self.gpu.as_mut() {
                    if let Err(e) = g.render_clear(self.color) {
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

fn color_for(status: Status) -> wgpu::Color {
    match status {
        Status::PermissionDenied => YELLOW,
        Status::Incomplete => RED,
        Status::DataReadable => GREEN,
    }
}

fn startup(app: &AndroidApp) -> wgpu::Color {
    if let Some(cfg) = handoff::config_json(app) {
        logfile::line(&format!("Configuración recibida del launcher: {cfg}"));
    }
    // Carpeta que entrega el launcher; se recuerda para poder abrir el motor luego desde su propio icono.
    let remembered = app.internal_data_path().map(|p| p.join("last_game_dir.txt"));
    let from_launcher = handoff::game_dir(app);
    if let (Some(dir), Some(file)) = (&from_launcher, &remembered) {
        let _ = std::fs::write(file, dir.to_string_lossy().as_bytes());
    }
    let dir = from_launcher.or_else(|| {
        let saved = std::fs::read_to_string(remembered.as_ref()?).ok()?;
        let saved = saved.trim();
        if saved.is_empty() {
            return None;
        }
        logfile::line("Sin datos del launcher: se usa la última carpeta recordada.");
        Some(PathBuf::from(saved))
    });
    match dir {
        None => {
            logfile::line("No hay carpeta del juego: abre el motor una vez desde el launcher (Iniciar).");
            GRAY
        }
        Some(dir) => {
            logfile::line(&format!("Carpeta del juego: {}", dir.display()));
            let report: GameReport = game::analyze(&dir);
            logfile::line(&report.describe());
            color_for(report.status)
        }
    }
}

#[no_mangle]
fn android_main(app: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("gtasa-engine"));
    std::panic::set_hook(Box::new(|info| logfile::line(&format!("PANIC: {info}"))));
    logfile::line("=== GTA SA Engine (esqueleto) iniciado ===");

    let color = startup(&app);

    let event_loop = match EventLoop::builder().with_android_app(app).build() {
        Ok(el) => el,
        Err(e) => {
            logfile::line(&format!("No se pudo crear el bucle de eventos: {e}"));
            return;
        }
    };
    let mut handler = App { color, gpu: None, window: None };
    if let Err(e) = event_loop.run_app(&mut handler) {
        logfile::line(&format!("El bucle de eventos terminó con error: {e}"));
    }
}

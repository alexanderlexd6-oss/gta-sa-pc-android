//! Motor nativo de GTA San Andreas (PC) para Android — esqueleto.
//!
//! Estado actual: ventana Android + wgpu (Vulkan con respaldo OpenGL ES), lectura de la carpeta del juego
//! y análisis de los .img. NO renderiza el juego todavía.

pub mod assets;
pub mod audio;
pub mod camera;
pub mod character;
pub mod col;
pub mod dff;
pub mod frustum;
pub mod game;
pub mod ifp;
pub mod img;
pub mod mapscene;
pub mod math;
pub mod paths;
pub mod physics;
pub mod pixels;
pub mod png;
pub mod rig;
pub mod screen;
pub mod streaming;
pub mod text;
pub mod touchui;
pub mod vehicle;
pub mod water;
pub mod txd;
pub mod viewer;
pub mod world;

#[cfg(target_os = "android")]
mod android;

//! Contenido de la pantalla de estado del motor (texto ASCII en mayúsculas, sin acentos) y color de fondo.

use crate::game::{GameReport, Status};

pub const GRAY_BG: [u8; 3] = [45, 45, 45];
pub const YELLOW_BG: [u8; 3] = [120, 95, 0];
pub const RED_BG: [u8; 3] = [110, 20, 20];
pub const GREEN_BG: [u8; 3] = [10, 70, 30];
pub const TEXT_FG: [u8; 3] = [245, 245, 245];

pub struct ScreenInput<'a> {
    /// "launcher", "recordada", "busqueda" o "ninguna".
    pub source: &'a str,
    pub report: Option<&'a GameReport>,
    pub all_files_access: Option<bool>,
    pub gpu: Option<&'a str>,
}

pub fn build(i: &ScreenInput) -> (Vec<String>, [u8; 3]) {
    let mut l = vec!["GTA SA ENGINE - ESQUELETO (AUN NO DIBUJA EL JUEGO)".to_string(), String::new()];
    l.push(format!("GPU: {}", i.gpu.unwrap_or("NO INICIADA")));
    l.push(format!(
        "ACCESO A TODOS LOS ARCHIVOS: {}",
        match i.all_files_access {
            Some(true) => "SI",
            Some(false) => "NO",
            None => "?",
        }
    ));

    let bg = match i.report {
        None => {
            l.push("CARPETA DEL JUEGO: NO ENCONTRADA".into());
            if i.all_files_access == Some(false) {
                l.push("ACTIVA 'PERMITIR ACCESO PARA GESTIONAR TODOS LOS ARCHIVOS' EN AJUSTES Y VUELVE".into());
                YELLOW_BG
            } else {
                l.push("ABRE EL MOTOR DESDE EL LAUNCHER O COLOCA EL JUEGO EN /SDCARD/DOWNLOAD".into());
                GRAY_BG
            }
        }
        Some(r) => {
            l.push(format!("CARPETA: {} (ORIGEN: {})", r.dir.display(), i.source));
            l.push(match r.exe_size {
                Some(n) => format!("GTA_SA.EXE: {n} BYTES"),
                None => "GTA_SA.EXE: NO ENCONTRADO".to_string(),
            });
            for img in &r.images {
                let name = img.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut kinds: Vec<(&String, &usize)> = img.by_extension.iter().collect();
                kinds.sort_by(|a, b| b.1.cmp(a.1));
                let top: Vec<String> = kinds.iter().take(4).map(|(k, v)| format!("{k} {v}")).collect();
                l.push(format!("{name}: {} ENTRADAS ({})", img.entries, top.join(", ")));
            }
            for p in &r.problems {
                l.push(format!("PROBLEMA: {p}"));
            }
            match r.status {
                Status::DataReadable => {
                    l.push("ESTADO: DATOS BASE LEIDOS CORRECTAMENTE".into());
                    GREEN_BG
                }
                Status::PermissionDenied => {
                    l.push("ESTADO: SIN PERMISO PARA LEER LA CARPETA".into());
                    YELLOW_BG
                }
                Status::Incomplete => {
                    l.push("ESTADO: FALTAN ARCHIVOS O ESTAN DANADOS".into());
                    RED_BG
                }
            }
        }
    };
    (l, bg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn report(status: Status, problems: Vec<String>) -> GameReport {
        let mut by_extension = BTreeMap::new();
        by_extension.insert("dff".to_string(), 10);
        by_extension.insert("txd".to_string(), 20);
        GameReport {
            dir: PathBuf::from("/storage/emulated/0/GTASA"),
            status,
            exe_size: Some(14383616),
            images: vec![crate::game::ImgSummary {
                path: PathBuf::from("/x/models/gta3.img"),
                file_len: 1,
                entries: 30,
                by_extension,
                out_of_range: 0,
            }],
            problems,
        }
    }

    fn text(l: &[String]) -> String {
        l.join("\n")
    }

    #[test]
    fn no_folder_without_permission_is_yellow_and_explains() {
        let (l, bg) = build(&ScreenInput { source: "ninguna", report: None, all_files_access: Some(false), gpu: None });
        assert_eq!(bg, YELLOW_BG);
        assert!(text(&l).contains("NO ENCONTRADA"));
        assert!(text(&l).contains("GESTIONAR TODOS LOS ARCHIVOS"));
    }

    #[test]
    fn no_folder_with_permission_is_gray() {
        let (l, bg) = build(&ScreenInput { source: "ninguna", report: None, all_files_access: Some(true), gpu: Some("VULKAN") });
        assert_eq!(bg, GRAY_BG);
        assert!(text(&l).contains("GPU: VULKAN"));
    }

    #[test]
    fn readable_data_is_green_with_counts() {
        let r = report(Status::DataReadable, vec![]);
        let (l, bg) = build(&ScreenInput { source: "launcher", report: Some(&r), all_files_access: Some(true), gpu: None });
        assert_eq!(bg, GREEN_BG);
        let t = text(&l);
        assert!(t.contains("gta3.img: 30 ENTRADAS (txd 20, dff 10)"), "{t}");
        assert!(t.contains("14383616"));
        assert!(t.contains("ORIGEN: launcher"));
    }

    #[test]
    fn incomplete_is_red_and_lists_problems() {
        let r = report(Status::Incomplete, vec!["Falta models/gta3.img".into()]);
        let (l, bg) = build(&ScreenInput { source: "busqueda", report: Some(&r), all_files_access: Some(true), gpu: None });
        assert_eq!(bg, RED_BG);
        assert!(text(&l).contains("PROBLEMA: Falta models/gta3.img"));
    }
}

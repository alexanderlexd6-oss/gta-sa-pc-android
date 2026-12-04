//! Carga del mapa por zonas (streaming). Un hilo de fondo mira dónde está la cámara, carga las celdas
//! cercanas (modelos, texturas e instancias) y descarta las lejanas, para que el mapa completo quepa en
//! memoria. Aquí no hay GPU: el hilo manda mensajes y el hilo principal los sube a la GPU.
//!
//! Los modelos se identifican por el id del IDE y las texturas por un id propio (`u32`) compartido entre
//! modelos. Cada modelo y cada textura llevan cuenta de uso (ver `Residency`) y se liberan al llegar a cero.

use crate::col;
use crate::dff;
use crate::game::find_ci;
use crate::img::{self, ImgEntry};
use crate::mapscene::{downscale, DEFAULT_DRAW_DIST, MAX_TEXTURE_DIM};
use crate::physics::CollisionMesh;
use crate::viewer::{self, Batch, Image, Vertex};
use crate::world::{self, ObjDef};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

pub type Cell = (i32, i32);

/// La pone el botón CAPTURA: el hilo de carga escribe entonces `diag_mapa.txt` con lo que hay alrededor de la cámara.
pub static DIAG_REQUEST: AtomicBool = AtomicBool::new(false);

/// Lado de cada celda del mapa (metros).
pub const CELL_SIZE: f32 = 100.0;
/// Se cargan las celdas a menos de esta distancia de la cámara...
pub const LOAD_RADIUS: f32 = 450.0;
/// ...y se descartan las que quedan más lejos que esta (mayor, para que no entren y salgan sin parar).
pub const UNLOAD_RADIUS: f32 = 600.0;
/// Hora del juego (fija por ahora: mediodía) con la que se eligen los objetos con horario.
pub const GAME_HOUR: u8 = 12;
/// Alcance máximo que se le reconoce a una celda por tener objetos grandes (metros).
pub const MAX_REACH: f32 = 400.0;
/// Los modelos de baja calidad (LOD) se cargan mucho más lejos, para ver la ciudad a lo lejos.
pub const LOD_LOAD_RADIUS: f32 = 1800.0;
pub const LOD_UNLOAD_RADIUS: f32 = 2200.0;
/// Un LOD no se dibuja si queda entero más cerca que esto (ahí ya están los modelos detallados).
pub const LOD_MIN_DIST: f32 = 280.0;

/// Las celdas de LOD comparten el tipo `Cell` con las detalladas; para no confundirlas llevan el eje X
/// desplazado (las coordenadas reales de celda van de -30 a 30).
const LOD_KEY_OFFSET: i32 = 1_000_000;

pub fn lod_key(c: Cell) -> Cell {
    (c.0 + LOD_KEY_OFFSET, c.1)
}

pub fn is_lod_key(c: Cell) -> bool {
    c.0 >= LOD_KEY_OFFSET / 2
}

/// Celda real (sin desplazamiento) de una clave de celda.
pub fn base_cell(c: Cell) -> Cell {
    if is_lod_key(c) {
        (c.0 - LOD_KEY_OFFSET, c.1)
    } else {
        c
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreamModel {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// `image` es un id global de textura (ver `StreamMsg::AddImages`).
    pub batches: Vec<Batch>,
    pub bound_center: [f32; 3],
    pub bound_radius: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreamInstance {
    /// Id del objeto en el IDE.
    pub model: i32,
    pub pos: [f32; 3],
    /// Cuaternión tal como viene en el IPL.
    pub rot: [f32; 4],
    pub draw_dist: f32,
    /// Distancia mínima de dibujo (0 para modelos detallados, `LOD_MIN_DIST` para los LOD).
    pub min_dist: f32,
}

#[derive(Debug)]
pub enum StreamMsg {
    /// Siempre llega antes de los modelos que las usan.
    AddImages(Vec<(u32, Image)>),
    AddModels(Vec<(i32, StreamModel)>),
    /// Colisión de modelos recién cargados (se libera con `RemoveModels`).
    AddCollision(Vec<(i32, CollisionMesh)>),
    AddCell { cell: Cell, instances: Vec<StreamInstance> },
    RemoveCell(Cell),
    RemoveModels(Vec<i32>),
    RemoveImages(Vec<u32>),
    /// El hilo no pudo arrancar o terminó con error.
    Failed(String),
    /// Texto de diagnóstico para mostrar en pantalla.
    Debug(String),
    /// Resumen de los modelos que no se pudieron cargar (para la línea de estado del mapa).
    Stats(String),
}

pub fn cell_of(x: f32, y: f32) -> Cell {
    ((x / CELL_SIZE).floor() as i32, (y / CELL_SIZE).floor() as i32)
}

/// Distancia (en el plano) de un punto al rectángulo de una celda; 0 si está dentro.
pub fn cell_distance(c: Cell, x: f32, y: f32) -> f32 {
    let c = base_cell(c);
    let (x0, y0) = (c.0 as f32 * CELL_SIZE, c.1 as f32 * CELL_SIZE);
    let dx = (x0 - x).max(0.0).max(x - (x0 + CELL_SIZE));
    let dy = (y0 - y).max(0.0).max(y - (y0 + CELL_SIZE));
    (dx * dx + dy * dy).sqrt()
}

/// Decide qué hacer: celdas cargadas que ya sobran y, como mucho, la celda más cercana pendiente de cargar.
pub fn plan(loaded: &HashSet<Cell>, has_content: &dyn Fn(Cell) -> bool, cam: [f32; 2], load_r: f32, unload_r: f32) -> (Vec<Cell>, Option<Cell>) {
    plan_reach(loaded, has_content, &|_| 0.0, cam, load_r, unload_r)
}

/// Como `plan`, pero cada celda tiene un "alcance": lo que sobresale de ella su objeto más grande (un trozo de
/// terreno de 300 m con el centro en una celda lejana sigue estando cerca de la cámara). La distancia se reduce en ese alcance.
pub fn plan_reach(loaded: &HashSet<Cell>, has_content: &dyn Fn(Cell) -> bool, reach: &dyn Fn(Cell) -> f32, cam: [f32; 2], load_r: f32, unload_r: f32) -> (Vec<Cell>, Option<Cell>) {
    let dist = |c: Cell| (cell_distance(c, cam[0], cam[1]) - reach(c)).max(0.0);
    let unload: Vec<Cell> = loaded.iter().copied().filter(|&c| dist(c) > unload_r).collect();
    let (cx, cy) = cell_of(cam[0], cam[1]);
    let span = ((load_r + MAX_REACH) / CELL_SIZE).ceil() as i32 + 1;
    let mut best: Option<(f32, Cell)> = None;
    for dx in -span..=span {
        for dy in -span..=span {
            let c = (cx + dx, cy + dy);
            if loaded.contains(&c) || !has_content(c) {
                continue;
            }
            let d = dist(c);
            if d <= load_r && best.map_or(true, |(bd, _)| d < bd) {
                best = Some((d, c));
            }
        }
    }
    (unload, best.map(|(_, c)| c))
}

/// Cuentas de uso: qué celdas usan qué modelos y qué modelos usan qué texturas.
#[derive(Debug, Default)]
pub struct Residency {
    cells: HashMap<Cell, Vec<i32>>,
    model_refs: HashMap<i32, usize>,
    model_images: HashMap<i32, Vec<u32>>,
    image_refs: HashMap<u32, usize>,
}

impl Residency {
    pub fn has_model(&self, id: i32) -> bool {
        self.model_images.contains_key(&id)
    }
    pub fn has_cell(&self, c: Cell) -> bool {
        self.cells.contains_key(&c)
    }
    pub fn loaded_cells(&self) -> HashSet<Cell> {
        self.cells.keys().copied().collect()
    }
    pub fn counts(&self) -> (usize, usize, usize) {
        (self.cells.len(), self.model_images.len(), self.image_refs.len())
    }

    /// Registra un modelo recién cargado y las texturas que usa (todas, también las que ya existían).
    pub fn add_model(&mut self, id: i32, images: Vec<u32>) {
        let mut uniq = images;
        uniq.sort_unstable();
        uniq.dedup();
        for &i in &uniq {
            *self.image_refs.entry(i).or_insert(0) += 1;
        }
        self.model_images.insert(id, uniq);
        self.model_refs.entry(id).or_insert(0);
    }

    /// Registra una celda cargada con los modelos (sin repetir) que usa.
    pub fn add_cell(&mut self, cell: Cell, models: Vec<i32>) {
        let mut uniq = models;
        uniq.sort_unstable();
        uniq.dedup();
        for &m in &uniq {
            *self.model_refs.entry(m).or_insert(0) += 1;
        }
        self.cells.insert(cell, uniq);
    }

    /// Quita una celda. Devuelve los modelos y las texturas que se quedan sin uso y deben liberarse.
    pub fn remove_cell(&mut self, cell: Cell) -> (Vec<i32>, Vec<u32>) {
        let (mut models, mut images) = (Vec::new(), Vec::new());
        let Some(used) = self.cells.remove(&cell) else { return (models, images) };
        for m in used {
            let Some(r) = self.model_refs.get_mut(&m) else { continue };
            *r = r.saturating_sub(1);
            if *r == 0 {
                self.model_refs.remove(&m);
                models.push(m);
                for i in self.model_images.remove(&m).unwrap_or_default() {
                    if let Some(c) = self.image_refs.get_mut(&i) {
                        *c = c.saturating_sub(1);
                        if *c == 0 {
                            self.image_refs.remove(&i);
                            images.push(i);
                        }
                    }
                }
            }
        }
        (models, images)
    }
}

struct CellInst {
    id: i32,
    pos: [f32; 3],
    rot: [f32; 4],
    /// Solo LOD: distancia desde la que se dibuja (la distancia de dibujo de su modelo detallado), para que no quede un hueco.
    min_dist: f32,
}

/// Distancia mínima de un LOD: el modelo detallado que reemplaza (misma posición, o el mismo nombre sin "LOD" muy cerca)
/// se deja de dibujar a su distancia de dibujo, y justo ahí debe empezar el LOD. `detail` = (posición, distancia de dibujo, nombre en minúsculas).
pub fn lod_min_dist(lod_pos: [f32; 3], lod_model: &str, detail: &[([f32; 3], f32, String)]) -> f32 {
    const FALLBACK: f32 = 0.0;
    let d2 = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
    let mut best: Option<f32> = None;
    for (p, dist, _) in detail {
        if d2(*p, lod_pos) < 2.5 * 2.5 {
            best = Some(best.map_or(*dist, |b: f32| b.min(*dist)));
        }
    }
    if best.is_none() {
        let base = lod_model.to_ascii_lowercase();
        let base = base.strip_prefix("lod").unwrap_or(&base).to_string();
        for (p, dist, name) in detail {
            if *name == base && d2(*p, lod_pos) < 60.0 * 60.0 {
                best = Some(best.map_or(*dist, |b: f32| b.min(*dist)));
            }
        }
    }
    if best.is_none() {
        // Sin pareja segura: cualquier detallado a menos de 15 m (el origen del LOD puede no coincidir).
        for (p, dist, _) in detail {
            if d2(*p, lod_pos) < 15.0 * 15.0 {
                best = Some(best.map_or(*dist, |b: f32| b.min(*dist)));
            }
        }
    }
    best.unwrap_or(FALLBACK)
}

pub struct Streamer {
    defs: HashMap<i32, ObjDef>,
    cells: HashMap<Cell, Vec<CellInst>>,
    /// Instancias de modelos LOD, por celda real.
    lod_cells: HashMap<Cell, Vec<CellInst>>,
    reader: BufReader<File>,
    dffs: HashMap<String, ImgEntry>,
    txds: HashMap<String, ImgEntry>,
    /// Modelos de colisión de todos los .col de gta3.img: nombre del modelo -> (archivo, posición dentro).
    cols: HashMap<String, (ImgEntry, col::ColEntry)>,
    /// Alcance de cada celda detallada (radio del objeto más grande que tiene, según su colisión).
    reach: HashMap<Cell, f32>,
    col_cache: HashMap<String, Vec<u8>>,
    res: Residency,
    failed: HashSet<i32>,
    image_ids: HashMap<String, u32>,
    image_keys: HashMap<u32, String>,
    next_image: u32,
    txd_cache: HashMap<String, Option<Vec<u8>>>,
    txd_parents: HashMap<String, String>,
    /// Textura (minúsculas) -> TXD que la contiene, de todos los TXD de gta3.img (para las que no están en el propio ni en sus padres).
    tex_index: HashMap<String, String>,
    /// Resumen de lo leído del mapa (IPL que fallaron, instancias sin definición).
    world_summary: String,
    /// Instancias descartadas por tener interior != 0: (modelo, id, interior, posicion), para el diagnostico.
    dropped: Vec<(String, i32, i32, [f32; 3])>,
    /// Detalle de lotes/texturas del ultimo modelo cargado (solo para el diagnostico).
    last_info: String,
    /// Colisiones que no se pudieron leer (modelo, error) para el diagnostico.
    col_errors: Vec<String>,
    col_error_count: usize,
    /// Diagnóstico de la primera palmera cargada, pendiente de enviar.
    pending_debug: Option<String>,
    debug_sent: bool,
    /// Modelos no cargados por motivo: sin DFF, demasiado grande, no se pudo leer, formato no soportado, sin geometría útil.
    fail_counts: [usize; 5],
    /// Texturas que un modelo pide y no se encontraron (o no se pudieron leer), sin repetir.
    missing_tex: std::collections::BTreeSet<String>,
    fail_examples: Vec<String>,
    fail_dirty: bool,
}

fn stem(name: &str) -> String {
    name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name).to_ascii_lowercase()
}

impl Streamer {
    pub fn new(game_dir: &Path) -> Result<Self, String> {
        let w = world::load_world(game_dir)?;
        let mut cells: HashMap<Cell, Vec<CellInst>> = HashMap::new();
        let mut lod_cells: HashMap<Cell, Vec<CellInst>> = HashMap::new();
        let mut dropped: Vec<(String, i32, i32, [f32; 3])> = Vec::new();
        for i in w.text_instances.iter().chain(w.binary_instances.iter()) {
            let Some(d) = w.defs.get(&i.id) else { continue };
            if !world::is_exterior(i) {
                dropped.push((d.model.clone(), i.id, i.interior, i.pos));
                continue;
            }
            let target = if d.model.to_ascii_lowercase().starts_with("lod") { &mut lod_cells } else { &mut cells };
            target.entry(cell_of(i.pos[0], i.pos[1])).or_default().push(CellInst { id: i.id, pos: i.pos, rot: i.rot, min_dist: 0.0 });
        }
        // Cada LOD empieza a dibujarse donde termina su modelo detallado.
        let mut detail_by_cell: HashMap<Cell, Vec<([f32; 3], f32, String)>> = HashMap::new();
        for (cell, list) in &cells {
            let v: Vec<_> = list
                .iter()
                .filter_map(|i| w.defs.get(&i.id).map(|d| (i.pos, if d.draw_dist > 0.0 { d.draw_dist } else { DEFAULT_DRAW_DIST }, d.model.to_ascii_lowercase())))
                .collect();
            detail_by_cell.insert(*cell, v);
        }
        for (cell, list) in lod_cells.iter_mut() {
            let mut near: Vec<([f32; 3], f32, String)> = Vec::new();
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(v) = detail_by_cell.get(&(cell.0 + dx, cell.1 + dy)) {
                        near.extend(v.iter().cloned());
                    }
                }
            }
            for i in list.iter_mut() {
                let name = w.defs.get(&i.id).map(|d| d.model.as_str()).unwrap_or("");
                i.min_dist = lod_min_dist(i.pos, name, &near);
            }
        }
        let img_path = find_ci(game_dir, "models/gta3.img").ok_or("no se encontro models/gta3.img")?;
        let mut reader = BufReader::new(File::open(&img_path).map_err(|e| e.to_string())?);
        let entries = img::read_directory(&mut reader).map_err(|e| e.to_string())?;
        let (mut dffs, mut txds) = (HashMap::new(), HashMap::new());
        let mut cols = HashMap::new();
        let mut radius: HashMap<String, f32> = HashMap::new();
        for e in entries {
            match e.extension().as_deref() {
                Some("dff") => {
                    dffs.insert(stem(&e.name), e);
                }
                Some("txd") => {
                    txds.insert(stem(&e.name), e);
                }
                Some("col") if e.size < 8 * 1024 * 1024 => {
                    if let Ok(bytes) = img::read_entry(&mut reader, &e) {
                        for ce in col::index_col_file(&bytes) {
                            let r = bytes.get(ce.start..ce.start.saturating_add(ce.len)).and_then(col::bound_radius);
                            radius.insert(ce.name.to_ascii_lowercase(), r.unwrap_or(0.0).min(MAX_REACH));
                            cols.insert(ce.name.to_ascii_lowercase(), (e.clone(), ce));
                        }
                    }
                }
                _ => {}
            }
        }
        let mut reach: HashMap<Cell, f32> = HashMap::new();
        for (cell, list) in &cells {
            let r = list.iter().filter_map(|i| w.defs.get(&i.id)).filter_map(|d| radius.get(&d.model.to_ascii_lowercase())).fold(0.0f32, |a, b| a.max(*b));
            if r > CELL_SIZE {
                reach.insert(*cell, r - CELL_SIZE * 0.5);
            }
        }
        let total_inst = w.text_instances.len() + w.binary_instances.len();
        let unresolved = w.text_instances.iter().chain(w.binary_instances.iter()).filter(|i| !w.defs.contains_key(&i.id)).count();
        let world_summary = format!(
            "IPL BINARIOS {} FALLOS {} SIN DEFINICION {}/{} (BIN CON INTERIOR!=0: {}) {}",
            w.binary_files,
            w.binary_failed,
            unresolved,
            total_inst,
            w.binary_instances.iter().filter(|i| i.interior != 0).count(),
            w.binary_first_error.clone().unwrap_or_default().to_ascii_uppercase()
        );
        let mut s = Self {
            world_summary,
            dropped,
            last_info: String::new(),
            col_errors: Vec::new(),
            col_error_count: 0,
            defs: w.defs,
            cells,
            lod_cells,
            reader,
            dffs,
            txds,
            cols,
            reach,
            col_cache: HashMap::new(),
            res: Residency::default(),
            failed: HashSet::new(),
            image_ids: HashMap::new(),
            image_keys: HashMap::new(),
            next_image: 0,
            txd_cache: HashMap::new(),
            txd_parents: w.txd_parents,
            pending_debug: None,
            debug_sent: false,
            fail_counts: [0; 5],
            missing_tex: Default::default(),
            fail_examples: Vec::new(),
            fail_dirty: false,
            tex_index: HashMap::new(),
        };
        s.build_tex_index();
        Ok(s)
    }

    /// Índice textura -> TXD. La primera vez recorre todos los TXD (tarda) y lo guarda en un archivo; después lo lee de ahí.
    fn build_tex_index(&mut self) {
        const CACHE: &str = "/storage/emulated/0/GTASA-engine-logs/texindex.txt";
        let expected = self.txds.len();
        if let Ok(text) = std::fs::read_to_string(CACHE) {
            let mut lines = text.lines();
            if lines.next() == Some(&format!("txds {expected}")) {
                for l in lines {
                    if let Some((t, x)) = l.split_once('\t') {
                        self.tex_index.insert(t.to_string(), x.to_string());
                    }
                }
                if !self.tex_index.is_empty() {
                    return;
                }
            }
        }
        let mut keys: Vec<String> = self.txds.keys().cloned().collect();
        keys.sort();
        for k in keys {
            let Some(bytes) = self.txd_bytes(&k) else { continue };
            if let Ok(list) = crate::txd::parse_txd(&bytes) {
                for t in list {
                    self.tex_index.entry(t.name.to_ascii_lowercase()).or_insert_with(|| k.clone());
                }
            }
        }
        self.txd_cache.clear();
        let mut out = format!("txds {expected}\n");
        let mut rows: Vec<(&String, &String)> = self.tex_index.iter().collect();
        rows.sort();
        for (t, x) in rows {
            out.push_str(&format!("{t}\t{x}\n"));
        }
        let _ = std::fs::create_dir_all("/storage/emulated/0/GTASA-engine-logs");
        let _ = std::fs::write(CACHE, out);
    }

    pub fn counts(&self) -> (usize, usize, usize) {
        self.res.counts()
    }

    /// Un paso: descarta las celdas que sobran y carga, como mucho, una celda nueva. `false` si no había nada que hacer.
    pub fn step(&mut self, cam: [f32; 2], out: &mut Vec<StreamMsg>) -> bool {
        let loaded = self.res.loaded_cells();
        let detail_loaded: HashSet<Cell> = loaded.iter().copied().filter(|c| !is_lod_key(*c)).collect();
        let lod_loaded: HashSet<Cell> = loaded.iter().copied().filter(|c| is_lod_key(*c)).map(base_cell).collect();
        let (cells, lod_cells, reach) = (&self.cells, &self.lod_cells, &self.reach);
        let (unload_d, load_d) = plan_reach(&detail_loaded, &|c| cells.contains_key(&c), &|c| reach.get(&c).copied().unwrap_or(0.0), cam, LOAD_RADIUS, UNLOAD_RADIUS);
        let (unload_l, load_l) = plan(&lod_loaded, &|c| lod_cells.contains_key(&c), cam, LOD_LOAD_RADIUS, LOD_UNLOAD_RADIUS);
        let unload: Vec<Cell> = unload_d.into_iter().chain(unload_l.into_iter().map(lod_key)).collect();
        let mut worked = false;
        for c in unload {
            let (models, images) = self.res.remove_cell(c);
            for i in &images {
                if let Some(k) = self.image_keys.remove(i) {
                    self.image_ids.remove(&k);
                }
            }
            out.push(StreamMsg::RemoveCell(c));
            if !models.is_empty() {
                out.push(StreamMsg::RemoveModels(models));
            }
            if !images.is_empty() {
                out.push(StreamMsg::RemoveImages(images));
            }
            worked = true;
        }
        // Primero lo detallado y cercano; los LOD lejanos cuando no queda nada más por cargar.
        if let Some(c) = load_d {
            self.load_cell(c, out);
            worked = true;
        } else if let Some(c) = load_l {
            self.load_cell(lod_key(c), out);
            worked = true;
        }
        worked
    }

    /// Texto de diagnóstico: todas las instancias del IPL a menos de 400 m de la cámara y qué pasa con cada una.
    pub fn diag(&mut self, cam: [f32; 2]) -> String {
        let mut road_defs: Vec<(f32, ObjDef, [f32; 3])> = Vec::new();
        let loaded = self.res.loaded_cells();
        let mut rows: Vec<(f32, String)> = Vec::new();
        let (mut n_missing_cell, mut n_failed, mut n_nomodel, mut n_hour) = (0, 0, 0, 0);
        for (lod, source) in [(false, &self.cells), (true, &self.lod_cells)] {
            for (cell, list) in source {
                let key = if lod { lod_key(*cell) } else { *cell };
                let cell_loaded = loaded.contains(&key);
                for i in list {
                    let dist = ((i.pos[0] - cam[0]).powi(2) + (i.pos[1] - cam[1]).powi(2)).sqrt();
                    if dist > 400.0 {
                        continue;
                    }
                    let def = self.defs.get(&i.id);
                    let name = def.map(|d| d.model.as_str()).unwrap_or("?");
                    let draw = def.map(|d| d.draw_dist).unwrap_or(0.0);
                    let hour_hidden = def.and_then(|d| d.hours).is_some_and(|h| !world::hour_visible(h, GAME_HOUR));
                    let failed = self.failed.contains(&i.id);
                    let has_dff = self.dffs.contains_key(&name.to_ascii_lowercase());
                    let state = if failed {
                        n_failed += 1;
                        "FALLO"
                    } else if hour_hidden {
                        n_hour += 1;
                        "HORARIO"
                    } else if !cell_loaded {
                        n_missing_cell += 1;
                        "CELDA-SIN-CARGAR"
                    } else if !has_dff {
                        n_nomodel += 1;
                        "SIN-DFF"
                    } else {
                        "ok"
                    };
                    if !lod && dist <= 220.0 && { let l = name.to_ascii_lowercase(); l.contains("road") || l.contains("skate") || l.contains("alpha") || l.contains("trans") || l.contains("fence") || l.contains("bill") || l.contains("board") || l.contains("bd") } {
                        if let Some(d) = def {
                            road_defs.push((dist, d.clone(), i.pos));
                        }
                    }
                    rows.push((dist, format!("{} {} id={} dist={:.0} dibujo={:.0} z={:.1} {} xy={:.0},{:.0}", if lod { "LOD" } else { "DET" }, name, i.id, dist, draw, i.pos[2], state, i.pos[0], i.pos[1])));
                }
            }
        }
        rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut out = format!(
            "DIAGNOSTICO DEL MAPA: camara {:.0} {:.0}; instancias a menos de 400 m: {}; fallo {} horario {} celda sin cargar {} sin dff {}\nceldas cargadas: {}\n",
            cam[0], cam[1], rows.len(), n_failed, n_hour, n_missing_cell, n_nomodel, loaded.len()
        );
        for (_, l) in rows.iter().take(3000) {
            out.push_str(l);
            out.push('\n');
        }
        out.push_str("\nDESCARTADAS POR INTERIOR != 0 a menos de 300 m (modelo id interior xy z):\n");
        let mut near: Vec<(f32, String)> = self
            .dropped
            .iter()
            .map(|(n, id, int, p)| (((p[0] - cam[0]).powi(2) + (p[1] - cam[1]).powi(2)).sqrt(), format!("{} id={} interior={} xy={:.0},{:.0} z={:.1}", n, id, int, p[0], p[1], p[2])))
            .filter(|(d, _)| *d <= 300.0)
            .collect();
        near.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for (d, l) in near.iter().take(300) {
            out.push_str(&format!("dist={:.0} {}\n", d, l));
        }
        out.push_str(&format!("\nCOLISIONES ILEGIBLES: {} (primeras: {})\n", self.col_error_count, self.col_errors.join(" | ")));
        // Calles cercanas: tamaño real de su malla (para ver si falta geometria o esta mal medida).
        road_defs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        out.push_str("\nMALLAS DE CALLES CERCANAS (centro local, radio, caja local, triangulos, materiales con textura/sin ella):\n");
        for (dist, def, pos) in road_defs.into_iter().take(60) {
            match self.load_model_inner(&def) {
                Some((m, _, _)) => {
                    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
                    for v in &m.vertices {
                        for k in 0..3 {
                            lo[k] = lo[k].min(v.pos[k]);
                            hi[k] = hi[k].max(v.pos[k]);
                        }
                    }
                    let tex = m.batches.iter().filter(|b| b.image.is_some()).count();
                    out.push_str(&format!(
                        "{} dist={:.0} en {:.0},{:.0} verts={} tris={} radio={:.0} centro=({:.0},{:.0},{:.0}) caja x {:.0}..{:.0} y {:.0}..{:.0} z {:.0}..{:.0} lotes={} con textura={}\n",
                        def.model, dist, pos[0], pos[1], m.vertices.len(), m.indices.len() / 3, m.bound_radius, m.bound_center[0], m.bound_center[1], m.bound_center[2], lo[0], hi[0], lo[1], hi[1], lo[2], hi[2], m.batches.len(), tex
                    ));
                    out.push_str(&format!("    {}\n", self.last_info));
                    match self.load_collision(&def.model) {
                        Some(c) => out.push_str(&format!(
                            "    COLISION: tris={} cajas={} caja x {:.0}..{:.0} y {:.0}..{:.0} z {:.1}..{:.1} (visual z {:.1}..{:.1})\n",
                            c.triangles.len(), c.boxes.len(), c.bbox.0[0], c.bbox.1[0], c.bbox.0[1], c.bbox.1[1], c.bbox.0[2], c.bbox.1[2], lo[2], hi[2]
                        )),
                        None => out.push_str("    COLISION: NINGUNA\n"),
                    }
                }
                None => out.push_str(&format!("{} dist={:.0}: NO SE PUDO CARGAR\n", def.model, dist)),
            }
        }
        out
    }

    fn txd_bytes(&mut self, key: &str) -> Option<Vec<u8>> {
        if self.txd_cache.len() > 24 {
            self.txd_cache.clear();
        }
        if let Some(v) = self.txd_cache.get(key) {
            return v.clone();
        }
        let v = self
            .txds
            .get(key)
            .filter(|t| t.size < 16 * 1024 * 1024)
            .cloned()
            .and_then(|t| img::read_entry(&mut self.reader, &t).ok());
        self.txd_cache.insert(key.to_string(), v.clone());
        v
    }

    /// Colisión de un modelo, si existe y se puede leer.
    fn load_collision(&mut self, model_name: &str) -> Option<CollisionMesh> {
        let (file, ce) = self.cols.get(&model_name.to_ascii_lowercase())?.clone();
        if self.col_cache.len() > 6 {
            self.col_cache.clear();
        }
        if !self.col_cache.contains_key(&file.name) {
            let bytes = img::read_entry(&mut self.reader, &file).ok()?;
            self.col_cache.insert(file.name.clone(), bytes);
        }
        let bytes = self.col_cache.get(&file.name)?;
        let m = match col::parse_col_entry(bytes.get(ce.start..ce.start.checked_add(ce.len)?)?) {
            Ok(m) => m,
            Err(e) => {
                self.col_error_count += 1;
                if self.col_errors.len() < 30 {
                    self.col_errors.push(format!("{model_name}: {e}"));
                }
                return None;
            }
        };
        let mesh = CollisionMesh::from_col(&m);
        (!mesh.is_empty()).then_some(mesh)
    }

    /// Lee y prepara un modelo. Devuelve el modelo, las texturas nuevas y todos los ids de textura que usa.
    fn load_model(&mut self, def: &ObjDef) -> Option<(StreamModel, Vec<(u32, Image)>, Vec<u32>)> {
        let r = self.load_model_inner(def);
        if r.is_none() {
            self.fail_dirty = true;
        }
        r
    }

    fn note_failure(&mut self, kind: usize, name: &str) {
        self.fail_counts[kind] += 1;
        if self.fail_examples.len() < 4 {
            self.fail_examples.push(name.to_ascii_uppercase());
        }
    }

    /// Resumen corto de los fallos de carga, p. ej. "FALLOS 12 (SIN DFF 3, FORMATO 9) EJ LAWN01 ...".
    pub fn failure_summary(&self) -> String {
        const NAMES: [&str; 5] = ["SIN DFF", "GRANDE", "LECTURA", "FORMATO", "VACIO"];
        let total: usize = self.fail_counts.iter().sum();
        let parts: Vec<String> = NAMES.iter().zip(self.fail_counts).filter(|(_, n)| *n > 0).map(|(k, n)| format!("{k} {n}")).collect();
        let mut s = format!("{}  MODELOS FALLIDOS {total} ({}) {}", self.world_summary, parts.join(", "), self.fail_examples.join(" "));
        if !self.missing_tex.is_empty() {
            let ex: Vec<&str> = self.missing_tex.iter().take(5).map(|s| s.as_str()).collect();
            s.push_str(&format!("  TEXTURAS SIN ENCONTRAR {}: {}", self.missing_tex.len(), ex.join(" ").to_ascii_uppercase()));
        }
        s
    }

    fn load_model_inner(&mut self, def: &ObjDef) -> Option<(StreamModel, Vec<(u32, Image)>, Vec<u32>)> {
        let Some(e) = self.dffs.get(&def.model.to_ascii_lowercase()).cloned() else {
            self.note_failure(0, &def.model);
            return None;
        };
        if e.size > 4 * 1024 * 1024 {
            self.note_failure(1, &def.model);
            return None;
        }
        let Ok(bytes) = img::read_entry(&mut self.reader, &e) else {
            self.note_failure(2, &def.model);
            return None;
        };
        let Ok(parsed) = dff::parse_dff(&bytes) else {
            self.note_failure(3, &def.model);
            return None;
        };
        let txd_key = def.txd.to_ascii_lowercase();
        // El TXD propio y, detrás, sus padres (las texturas que no están en el propio se buscan en ellos).
        let mut chain: Vec<Vec<u8>> = Vec::new();
        let mut key = txd_key.clone();
        for _ in 0..5 {
            if let Some(b) = self.txd_bytes(&key) {
                chain.push(b);
            }
            match self.txd_parents.get(&key) {
                Some(p) if *p != key => key = p.clone(),
                _ => break,
            }
        }
        let sources: Vec<&[u8]> = chain.iter().map(|v| v.as_slice()).collect();
        let Ok(mut sm) = viewer::build_model(&def.model, &parsed, &sources) else {
            self.note_failure(4, &def.model);
            return None;
        };
        // Texturas que no estaban en el TXD propio ni en sus padres: se buscan en cualquier otro TXD.
        if !sm.missing.is_empty() && !self.tex_index.is_empty() {
            let mut extra: Vec<String> = Vec::new();
            for m in &sm.missing {
                let name = m.split('[').next().unwrap_or(m).to_ascii_lowercase();
                let found = self.tex_index.get(&name).or_else(|| viewer::lod_free_name(&name).and_then(|n| self.tex_index.get(&n)));
                if let Some(x) = found {
                    if !extra.contains(x) && *x != txd_key {
                        extra.push(x.clone());
                    }
                }
            }
            if !extra.is_empty() {
                for x in &extra {
                    if let Some(b) = self.txd_bytes(x) {
                        chain.push(b);
                    }
                }
                let sources: Vec<&[u8]> = chain.iter().map(|v| v.as_slice()).collect();
                if let Ok(better) = viewer::build_model(&def.model, &parsed, &sources) {
                    sm = better;
                }
            }
        }
        for m in &sm.missing {
            let entry = format!("{txd_key}/{m}");
            if self.missing_tex.insert(entry.clone()) {
                self.fail_dirty = true;
                // Lista completa en un archivo que se puede abrir desde el gestor de archivos.
                use std::io::Write;
                let dir = "/storage/emulated/0/GTASA-engine-logs";
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(format!("{dir}/texturas_faltan.txt")) {
                    let _ = writeln!(f, "{} (modelo {})", entry, def.model);
                }
            }
        }
        if !self.debug_sent && !sm.debug.is_empty() {
            self.debug_sent = true;
            self.pending_debug = Some(sm.debug.clone());
        }

        self.last_info = sm
            .batches
            .iter()
            .map(|b| match b.image.and_then(|i| sm.images.get(i)) {
                Some(im) => {
                    let (mut clear, mut sum, mut n) = (0usize, 0u64, 0u64);
                    for p in im.rgba.chunks_exact(4) {
                        if p[3] < 230 {
                            clear += 1;
                        }
                        if p[3] > 25 {
                            sum += (p[0] as u64 + p[1] as u64 + p[2] as u64) / 3;
                            n += 1;
                        }
                    }
                    let total = (im.rgba.len() / 4).max(1);
                    let (mut zlo, mut zhi) = (f32::MAX, f32::MIN);
                    for k in b.first_index as usize..(b.first_index + b.index_count) as usize {
                        if let Some(v) = sm.indices.get(k).and_then(|&i| sm.vertices.get(i as usize)) {
                            zlo = zlo.min(v.pos[2]);
                            zhi = zhi.max(v.pos[2]);
                        }
                    }
                    let half = |top: bool| -> (u64, u64) {
                        let row = im.width as usize * 4;
                        let h = im.height as usize;
                        let (a, z) = if top { (0, h / 2) } else { (h / 2, h) };
                        let (mut l, mut al, mut c) = (0u64, 0u64, 0u64);
                        for p in im.rgba.get(a * row..z * row).unwrap_or(&[]).chunks_exact(4) {
                            l += (p[0] as u64 + p[1] as u64 + p[2] as u64) / 3;
                            al += p[3] as u64;
                            c += 1;
                        }
                        if c == 0 { (0, 0) } else { (l / c, al / c) }
                    };
                    let (tl, ta) = half(true);
                    let (bl, ba) = half(false);
                    format!(
                        "[{} {}x{} tri={} z {:.1}..{:.1} transp={}% medio={} arriba(luz {} alfa {}) abajo(luz {} alfa {}) color={:?} decal={}]",
                        im.name, im.width, im.height, b.index_count / 3, zlo, zhi, clear * 100 / total, if n > 0 { sum / n } else { 0 }, tl, ta, bl, ba, b.color, crate::pixels::is_dark_decal(&im.rgba)
                    )
                }
                None => format!("[sin textura tri={} color={:?}]", b.index_count / 3, b.color),
            })
            .collect::<Vec<_>>()
            .join(" ");
        let (mut new_images, mut all_ids, mut local_to_global) = (Vec::new(), Vec::new(), Vec::new());
        for im in sm.images {
            let key = format!("{}/{}", txd_key, im.name).to_ascii_lowercase();
            let id = match self.image_ids.get(&key) {
                Some(&id) => id,
                None => {
                    let id = self.next_image;
                    self.next_image += 1;
                    let mut im = im;
                    downscale(&mut im, MAX_TEXTURE_DIM);
                    new_images.push((id, im));
                    self.image_ids.insert(key.clone(), id);
                    self.image_keys.insert(id, key);
                    id
                }
            };
            all_ids.push(id);
            local_to_global.push(id as usize);
        }
        let batches = sm.batches.into_iter().map(|b| Batch { image: b.image.and_then(|i| local_to_global.get(i).copied()), ..b }).collect();
        let model = StreamModel { vertices: sm.vertices, indices: sm.indices, batches, bound_center: sm.center, bound_radius: sm.radius };
        Some((model, new_images, all_ids))
    }

    fn load_cell(&mut self, cell: Cell, out: &mut Vec<StreamMsg>) {
        let lod = is_lod_key(cell);
        let source = if lod { &self.lod_cells } else { &self.cells };
        let insts: Vec<(i32, [f32; 3], [f32; 4], f32)> = source.get(&base_cell(cell)).map(|v| v.iter().map(|i| (i.id, i.pos, i.rot, i.min_dist)).collect()).unwrap_or_default();
        let (mut new_models, mut new_images, mut instances, mut used) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut new_cols = Vec::new();
        for (id, pos, rot, min_dist) in insts {
            if self.failed.contains(&id) {
                continue;
            }
            // Objetos con horario (p. ej. ventanas encendidas de noche): solo los de la hora del juego.
            if self.defs.get(&id).and_then(|d| d.hours).is_some_and(|h| !world::hour_visible(h, GAME_HOUR)) {
                continue;
            }
            if !self.res.has_model(id) {
                let Some(def) = self.defs.get(&id).cloned() else { continue };
                match self.load_model(&def) {
                    Some((model, imgs, ids)) => {
                        self.res.add_model(id, ids);
                        if !lod {
                            if let Some(mesh) = self.load_collision(&def.model) {
                                new_cols.push((id, mesh));
                            }
                        }
                        new_models.push((id, model));
                        new_images.extend(imgs);
                    }
                    None => {
                        self.failed.insert(id);
                        continue;
                    }
                }
            }
            let draw_dist = self.defs.get(&id).map(|d| d.draw_dist).filter(|d| *d > 0.0).unwrap_or(DEFAULT_DRAW_DIST);
            used.push(id);
            instances.push(StreamInstance { model: id, pos, rot, draw_dist, min_dist: if lod { min_dist } else { 0.0 } });
        }
        self.res.add_cell(cell, used);
        if !new_images.is_empty() {
            out.push(StreamMsg::AddImages(new_images));
        }
        if !new_models.is_empty() {
            out.push(StreamMsg::AddModels(new_models));
        }
        if !new_cols.is_empty() {
            out.push(StreamMsg::AddCollision(new_cols));
        }
        out.push(StreamMsg::AddCell { cell, instances });
        if let Some(d) = self.pending_debug.take() {
            out.push(StreamMsg::Debug(d));
        }
        if std::mem::take(&mut self.fail_dirty) {
            out.push(StreamMsg::Stats(self.failure_summary()));
        }
    }
}

/// Bucle del hilo de streaming: sigue a la cámara hasta que `stop` se active o se cierre el receptor.
pub fn run(game_dir: &Path, cam: Arc<Mutex<[f32; 2]>>, tx: mpsc::Sender<StreamMsg>, stop: Arc<AtomicBool>) {
    let mut s = match Streamer::new(game_dir) {
        Ok(s) => s,
        Err(e) => {
            let _ = tx.send(StreamMsg::Failed(e));
            return;
        }
    };
    let mut out = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        let pos = cam.lock().map(|g| *g).unwrap_or([0.0, 0.0]);
        out.clear();
        if DIAG_REQUEST.swap(false, Ordering::Relaxed) {
            let _ = std::fs::create_dir_all("/storage/emulated/0/GTASA-engine-logs");
            {
                let txt = s.diag(pos);
                let _ = std::fs::write("/storage/emulated/0/GTASA-engine-logs/diag_mapa.txt", &txt);
                let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                let _ = std::fs::write(format!("/storage/emulated/0/GTASA-engine-logs/diag_mapa_{}.txt", t), &txt);
            }
        }
        let worked = s.step(pos, &mut out);
        for m in out.drain(..) {
            if tx.send(m).is_err() {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(if worked { 5 } else { 60 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lod_starts_where_its_detail_model_stops() {
        let detail = vec![
            ([100.0, 100.0, 5.0], 130.0, "fighotblok3_lan".to_string()),
            ([100.0, 100.0, 5.0], 90.0, "otro".to_string()),
            ([500.0, 0.0, 0.0], 200.0, "bbd3".to_string()),
        ];
        assert_eq!(lod_min_dist([100.0, 101.0, 5.0], "LODfighotblok3_LAn", &detail), 90.0, "misma posición: el menor");
        assert_eq!(lod_min_dist([520.0, 0.0, 0.0], "LODbbd3", &detail), 200.0, "mismo nombre cerca");
        assert_eq!(lod_min_dist([900.0, 900.0, 0.0], "LODsolo", &detail), 0.0, "sin detallado: siempre visible (no desaparece al acercarse)");
    }

    #[test]
    fn cells_and_distances() {
        assert_eq!(cell_of(0.0, 0.0), (0, 0));
        assert_eq!(cell_of(-0.1, 99.9), (-1, 0));
        assert_eq!(cell_of(250.0, -250.0), (2, -3));
        assert_eq!(cell_distance((0, 0), 50.0, 50.0), 0.0);
        assert_eq!(cell_distance((1, 0), 50.0, 50.0), 50.0);
        assert!((cell_distance((1, 1), 50.0, 50.0) - 50.0 * 2f32.sqrt()).abs() < 1e-3);
        assert_eq!(cell_distance((-1, 0), 10.0, 50.0), 10.0);
    }

    #[test]
    fn plan_loads_nearest_first_and_unloads_far_cells() {
        let everything = |_c: Cell| true;
        let (unload, load) = plan(&HashSet::new(), &everything, [50.0, 50.0], 450.0, 600.0);
        assert!(unload.is_empty());
        assert_eq!(load, Some((0, 0)), "la celda que contiene la camara primero");

        let mut loaded: HashSet<Cell> = HashSet::new();
        loaded.insert((0, 0));
        loaded.insert((20, 20));
        let (unload, load) = plan(&loaded, &everything, [50.0, 50.0], 450.0, 600.0);
        assert_eq!(unload, vec![(20, 20)]);
        let c = load.unwrap();
        assert_ne!(c, (0, 0));
        assert!(cell_distance(c, 50.0, 50.0) <= 100.0, "{c:?}");
    }

    #[test]
    fn plan_skips_empty_cells_and_stops_when_everything_in_range_is_loaded() {
        let only_origin = |c: Cell| c == (0, 0);
        let (_, load) = plan(&HashSet::new(), &only_origin, [10.0, 10.0], 450.0, 600.0);
        assert_eq!(load, Some((0, 0)));
        let mut loaded = HashSet::new();
        loaded.insert((0, 0));
        let (unload, load) = plan(&loaded, &only_origin, [10.0, 10.0], 450.0, 600.0);
        assert!(unload.is_empty() && load.is_none());
        // Fuera del radio de carga no se pide nada.
        let (_, load) = plan(&HashSet::new(), &only_origin, [5000.0, 5000.0], 450.0, 600.0);
        assert!(load.is_none());
    }

    #[test]
    fn hysteresis_keeps_cells_between_load_and_unload_radius() {
        let everything = |_c: Cell| true;
        let mut loaded = HashSet::new();
        loaded.insert((5, 0)); // a ~450 m: dentro del radio de descarga
        let (unload, _) = plan(&loaded, &everything, [50.0, 50.0], 450.0, 600.0);
        assert!(unload.is_empty());
        loaded.insert((8, 0)); // a ~750 m
        let (unload, _) = plan(&loaded, &everything, [50.0, 50.0], 450.0, 600.0);
        assert_eq!(unload, vec![(8, 0)]);
    }

    #[test]
    fn residency_releases_only_what_nobody_uses() {
        let mut r = Residency::default();
        // Modelos 1 y 2 comparten la textura 10; el modelo 2 tiene además la 11.
        r.add_model(1, vec![10]);
        r.add_model(2, vec![10, 11, 11]);
        r.add_cell((0, 0), vec![1, 2, 2]);
        r.add_model(3, vec![12]);
        r.add_cell((1, 0), vec![2, 3]);
        assert_eq!(r.counts(), (2, 3, 3));
        assert!(r.has_model(2) && r.has_cell((1, 0)));

        // Al quitar (0,0): el modelo 1 queda libre (nadie más lo usa); el 2 sigue en (1,0).
        let (models, images) = r.remove_cell((0, 0));
        assert_eq!(models, vec![1]);
        assert!(images.is_empty(), "la textura 10 aún la usa el modelo 2");
        assert!(!r.has_model(1) && r.has_model(2));

        // Al quitar (1,0): todo queda libre.
        let (mut models, mut images) = r.remove_cell((1, 0));
        models.sort();
        images.sort();
        assert_eq!(models, vec![2, 3]);
        assert_eq!(images, vec![10, 11, 12]);
        assert_eq!(r.counts(), (0, 0, 0));
        // Quitar una celda que no existe no hace nada.
        assert_eq!(r.remove_cell((9, 9)), (vec![], vec![]));
    }

    #[test]
    fn residency_counts_each_model_once_per_cell() {
        let mut r = Residency::default();
        r.add_model(7, vec![1]);
        r.add_cell((0, 0), vec![7, 7, 7]); // tres instancias del mismo modelo
        r.add_cell((0, 1), vec![7]);
        let (m, _) = r.remove_cell((0, 0));
        assert!(m.is_empty(), "sigue en la otra celda");
        let (m, i) = r.remove_cell((0, 1));
        assert_eq!((m, i), (vec![7], vec![1]));
    }

    #[test]
    fn big_objects_make_their_cell_load_from_farther_away() {
        let cam = [0.0, 0.0];
        let has = |c: Cell| c == (10, 0);
        let none = HashSet::new();
        assert_eq!(plan_reach(&none, &has, &|_| 0.0, cam, 450.0, 600.0).1, None, "a 1000 m no se carga");
        assert_eq!(plan_reach(&none, &has, &|_| 600.0, cam, 450.0, 600.0).1, Some((10, 0)), "con un objeto grande de alcance si");
        let mut loaded = HashSet::new();
        loaded.insert((10, 0));
        assert!(plan_reach(&loaded, &has, &|_| 450.0, cam, 450.0, 600.0).0.is_empty());
        assert_eq!(plan_reach(&loaded, &has, &|_| 0.0, cam, 450.0, 600.0).0, vec![(10, 0)]);
    }

    #[test]
    fn lod_keys_do_not_collide_with_detail_cells() {
        assert_ne!(lod_key((3, -4)), (3, -4));
        assert!(is_lod_key(lod_key((-30, 30))) && !is_lod_key((-30, 30)) && !is_lod_key((30, 30)));
        assert_eq!(base_cell(lod_key((-7, 12))), (-7, 12));
        assert_eq!(base_cell((5, 5)), (5, 5));
        assert_eq!(cell_distance(lod_key((1, 0)), 50.0, 50.0), 50.0, "la distancia usa la celda real");
    }

    #[test]
    fn lod_cells_are_loaded_much_farther_than_detail_cells() {
        let everything = |_c: Cell| true;
        let cam = [50.0, 50.0];
        let far = (12, 0); // a ~1150 m
        let (_, detail) = plan(&[far].into_iter().collect(), &|c| c == (13, 0), cam, LOAD_RADIUS, UNLOAD_RADIUS);
        assert!(detail.is_none(), "una celda detallada a 1200 m no se carga");
        let (_, lod) = plan(&HashSet::new(), &|c| c == (13, 0), cam, LOD_LOAD_RADIUS, LOD_UNLOAD_RADIUS);
        assert_eq!(lod, Some((13, 0)), "pero un LOD a 1200 m si");
        let (unload, _) = plan(&[(30, 0)].into_iter().collect(), &everything, cam, LOD_LOAD_RADIUS, LOD_UNLOAD_RADIUS);
        assert_eq!(unload, vec![(30, 0)]);
    }
}

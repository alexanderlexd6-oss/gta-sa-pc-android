//! Carga del mapa por zonas (streaming). Un hilo de fondo mira dónde está la cámara, carga las celdas
//! cercanas (modelos, texturas e instancias) y descarta las lejanas, para que el mapa completo quepa en
//! memoria. Aquí no hay GPU: el hilo manda mensajes y el hilo principal los sube a la GPU.
//!
//! Los modelos se identifican por el id del IDE y las texturas por un id propio (`u32`) compartido entre
//! modelos. Cada modelo y cada textura llevan cuenta de uso (ver `Residency`) y se liberan al llegar a cero.

use crate::dff;
use crate::game::find_ci;
use crate::img::{self, ImgEntry};
use crate::mapscene::{downscale, DEFAULT_DRAW_DIST, MAX_TEXTURE_DIM};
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

/// Lado de cada celda del mapa (metros).
pub const CELL_SIZE: f32 = 100.0;
/// Se cargan las celdas a menos de esta distancia de la cámara...
pub const LOAD_RADIUS: f32 = 450.0;
/// ...y se descartan las que quedan más lejos que esta (mayor, para que no entren y salgan sin parar).
pub const UNLOAD_RADIUS: f32 = 600.0;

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
}

#[derive(Debug)]
pub enum StreamMsg {
    /// Siempre llega antes de los modelos que las usan.
    AddImages(Vec<(u32, Image)>),
    AddModels(Vec<(i32, StreamModel)>),
    AddCell { cell: Cell, instances: Vec<StreamInstance> },
    RemoveCell(Cell),
    RemoveModels(Vec<i32>),
    RemoveImages(Vec<u32>),
    /// El hilo no pudo arrancar o terminó con error.
    Failed(String),
    /// Texto de diagnóstico para mostrar en pantalla.
    Debug(String),
}

pub fn cell_of(x: f32, y: f32) -> Cell {
    ((x / CELL_SIZE).floor() as i32, (y / CELL_SIZE).floor() as i32)
}

/// Distancia (en el plano) de un punto al rectángulo de una celda; 0 si está dentro.
pub fn cell_distance(c: Cell, x: f32, y: f32) -> f32 {
    let (x0, y0) = (c.0 as f32 * CELL_SIZE, c.1 as f32 * CELL_SIZE);
    let dx = (x0 - x).max(0.0).max(x - (x0 + CELL_SIZE));
    let dy = (y0 - y).max(0.0).max(y - (y0 + CELL_SIZE));
    (dx * dx + dy * dy).sqrt()
}

/// Decide qué hacer: celdas cargadas que ya sobran y, como mucho, la celda más cercana pendiente de cargar.
pub fn plan(loaded: &HashSet<Cell>, has_content: &dyn Fn(Cell) -> bool, cam: [f32; 2], load_r: f32, unload_r: f32) -> (Vec<Cell>, Option<Cell>) {
    let unload: Vec<Cell> = loaded.iter().copied().filter(|&c| cell_distance(c, cam[0], cam[1]) > unload_r).collect();
    let (cx, cy) = cell_of(cam[0], cam[1]);
    let span = (load_r / CELL_SIZE).ceil() as i32 + 1;
    let mut best: Option<(f32, Cell)> = None;
    for dx in -span..=span {
        for dy in -span..=span {
            let c = (cx + dx, cy + dy);
            if loaded.contains(&c) || !has_content(c) {
                continue;
            }
            let d = cell_distance(c, cam[0], cam[1]);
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
}

pub struct Streamer {
    defs: HashMap<i32, ObjDef>,
    cells: HashMap<Cell, Vec<CellInst>>,
    reader: BufReader<File>,
    dffs: HashMap<String, ImgEntry>,
    txds: HashMap<String, ImgEntry>,
    res: Residency,
    failed: HashSet<i32>,
    image_ids: HashMap<String, u32>,
    image_keys: HashMap<u32, String>,
    next_image: u32,
    txd_cache: HashMap<String, Option<Vec<u8>>>,
    /// Diagnóstico de la primera palmera cargada, pendiente de enviar.
    pending_debug: Option<String>,
    debug_sent: bool,
}

fn stem(name: &str) -> String {
    name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name).to_ascii_lowercase()
}

impl Streamer {
    pub fn new(game_dir: &Path) -> Result<Self, String> {
        let w = world::load_world(game_dir)?;
        let mut cells: HashMap<Cell, Vec<CellInst>> = HashMap::new();
        for i in w.text_instances.iter().chain(w.binary_instances.iter()).filter(|i| i.interior == 0) {
            let Some(d) = w.defs.get(&i.id) else { continue };
            if d.model.to_ascii_lowercase().starts_with("lod") {
                continue;
            }
            cells.entry(cell_of(i.pos[0], i.pos[1])).or_default().push(CellInst { id: i.id, pos: i.pos, rot: i.rot });
        }
        let img_path = find_ci(game_dir, "models/gta3.img").ok_or("no se encontro models/gta3.img")?;
        let mut reader = BufReader::new(File::open(&img_path).map_err(|e| e.to_string())?);
        let entries = img::read_directory(&mut reader).map_err(|e| e.to_string())?;
        let (mut dffs, mut txds) = (HashMap::new(), HashMap::new());
        for e in entries {
            match e.extension().as_deref() {
                Some("dff") => {
                    dffs.insert(stem(&e.name), e);
                }
                Some("txd") => {
                    txds.insert(stem(&e.name), e);
                }
                _ => {}
            }
        }
        Ok(Self {
            defs: w.defs,
            cells,
            reader,
            dffs,
            txds,
            res: Residency::default(),
            failed: HashSet::new(),
            image_ids: HashMap::new(),
            image_keys: HashMap::new(),
            next_image: 0,
            txd_cache: HashMap::new(),
            pending_debug: None,
            debug_sent: false,
        })
    }

    pub fn counts(&self) -> (usize, usize, usize) {
        self.res.counts()
    }

    /// Un paso: descarta las celdas que sobran y carga, como mucho, una celda nueva. `false` si no había nada que hacer.
    pub fn step(&mut self, cam: [f32; 2], out: &mut Vec<StreamMsg>) -> bool {
        let loaded = self.res.loaded_cells();
        let cells = &self.cells;
        let (unload, load) = plan(&loaded, &|c| cells.contains_key(&c), cam, LOAD_RADIUS, UNLOAD_RADIUS);
        let mut worked = false;
        for c in unload {
            let (models, images) = self.res.remove_cell(c);
            for m in &models {
                self.failed.remove(m); // por si fallaba por falta de memoria o lectura: se reintenta si vuelve
            }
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
        if let Some(c) = load {
            self.load_cell(c, out);
            worked = true;
        }
        worked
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

    /// Lee y prepara un modelo. Devuelve el modelo, las texturas nuevas y todos los ids de textura que usa.
    fn load_model(&mut self, def: &ObjDef) -> Option<(StreamModel, Vec<(u32, Image)>, Vec<u32>)> {
        let e = self.dffs.get(&def.model.to_ascii_lowercase())?.clone();
        if e.size > 4 * 1024 * 1024 {
            return None;
        }
        let bytes = img::read_entry(&mut self.reader, &e).ok()?;
        let parsed = dff::parse_dff(&bytes).ok()?;
        let txd_key = def.txd.to_ascii_lowercase();
        let txd = self.txd_bytes(&txd_key);
        let sources: Vec<&[u8]> = txd.as_deref().into_iter().collect();
        let sm = viewer::build_model(&def.model, &parsed, &sources).ok()?;
        if !self.debug_sent && !sm.debug.is_empty() {
            self.debug_sent = true;
            self.pending_debug = Some(sm.debug.clone());
        }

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
        let insts: Vec<(i32, [f32; 3], [f32; 4])> = self.cells.get(&cell).map(|v| v.iter().map(|i| (i.id, i.pos, i.rot)).collect()).unwrap_or_default();
        let (mut new_models, mut new_images, mut instances, mut used) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (id, pos, rot) in insts {
            if self.failed.contains(&id) {
                continue;
            }
            if !self.res.has_model(id) {
                let Some(def) = self.defs.get(&id).cloned() else { continue };
                match self.load_model(&def) {
                    Some((model, imgs, ids)) => {
                        self.res.add_model(id, ids);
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
            instances.push(StreamInstance { model: id, pos, rot, draw_dist });
        }
        self.res.add_cell(cell, used);
        if !new_images.is_empty() {
            out.push(StreamMsg::AddImages(new_images));
        }
        if !new_models.is_empty() {
            out.push(StreamMsg::AddModels(new_models));
        }
        out.push(StreamMsg::AddCell { cell, instances });
        if let Some(d) = self.pending_debug.take() {
            out.push(StreamMsg::Debug(d));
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
}

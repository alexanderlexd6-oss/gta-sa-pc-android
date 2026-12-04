//! Prepara un trozo del mapa para dibujarlo: elige las instancias cercanas a un punto, carga cada modelo
//! una sola vez y comparte las texturas entre modelos (reducidas, para gamas bajas). Código puro, sin GPU.

use crate::dff;
use crate::game::find_ci;
use crate::img;
use crate::viewer::{self, Batch, Image, ShowModel, Vertex};
use crate::world;
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

/// Lado máximo de las texturas del mapa. Reducir de 512 a 128 ahorra 16 veces la memoria de esa textura.
pub const MAX_TEXTURE_DIM: u32 = 128;
/// Distancia de dibujo cuando el IDE no trae una válida.
pub const DEFAULT_DRAW_DIST: f32 = 300.0;

#[derive(Debug, Clone, PartialEq)]
pub struct MapModel {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// `image` apunta a `MapScene::images` (tabla compartida).
    pub batches: Vec<Batch>,
    /// Esfera envolvente local del modelo (centro y radio), para descartar lo que no se ve.
    pub bound_center: [f32; 3],
    pub bound_radius: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapInstance {
    pub model: usize,
    pub pos: [f32; 3],
    /// Cuaternión tal como viene en el IPL (x, y, z, w).
    pub rot: [f32; 4],
    /// Distancia máxima de dibujo (la del IDE).
    pub draw_dist: f32,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct MapScene {
    pub models: Vec<MapModel>,
    pub images: Vec<Image>,
    pub instances: Vec<MapInstance>,
    /// Centro pedido (x, y) y altura media de las instancias más cercanas.
    pub center: [f32; 3],
    pub radius: f32,
    pub failed_models: usize,
    pub skipped_instances: usize,
}

impl MapScene {
    pub fn describe(&self) -> String {
        let tex_bytes: usize = self.images.iter().map(|i| i.rgba.len()).sum();
        let tris: usize = self.instances.iter().map(|i| self.models[i.model].indices.len() / 3).sum();
        format!(
            "{} INSTANCIAS, {} MODELOS ({} FALLAN), {} TEXTURAS ({:.0} MB), {} TRI",
            self.instances.len(),
            self.models.len(),
            self.failed_models,
            self.images.len(),
            tex_bytes as f32 / 1_048_576.0,
            tris
        )
    }
}

/// Reduce a la mitad (promedio 2x2) hasta que ningún lado supere `max_dim`.
pub fn downscale(img: &mut Image, max_dim: u32) {
    while (img.width > max_dim || img.height > max_dim) && img.width % 2 == 0 && img.height % 2 == 0 && img.width >= 2 && img.height >= 2 {
        let (w, h) = (img.width as usize, img.height as usize);
        let (nw, nh) = (w / 2, h / 2);
        let mut out = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                let px = |xx: usize, yy: usize| {
                    let i = (yy * w + xx) * 4;
                    [img.rgba[i] as u32, img.rgba[i + 1] as u32, img.rgba[i + 2] as u32, img.rgba[i + 3] as u32]
                };
                let p = [px(2 * x, 2 * y), px(2 * x + 1, 2 * y), px(2 * x, 2 * y + 1), px(2 * x + 1, 2 * y + 1)];
                let alpha_sum: u32 = p.iter().map(|q| q[3]).sum();
                let o = (y * nw + x) * 4;
                for c in 0..3 {
                    // El color se pondera por la opacidad: los píxeles transparentes (negros) no ensucian a los visibles.
                    out[o + c] = if alpha_sum > 0 {
                        (p.iter().map(|q| q[c] * q[3]).sum::<u32>() / alpha_sum) as u8
                    } else {
                        (p.iter().map(|q| q[c]).sum::<u32>() / 4) as u8
                    };
                }
                out[o + 3] = (alpha_sum / 4) as u8;
            }
        }
        img.rgba = out;
        img.width = nw as u32;
        img.height = nh as u32;
    }
}

#[derive(Default)]
struct Builder {
    scene: MapScene,
    image_index: HashMap<String, usize>,
}

impl Builder {
    /// Añade un modelo; sus imágenes pasan a la tabla compartida (sin duplicar las del mismo TXD).
    fn add_model(&mut self, txd_key: &str, sm: ShowModel) -> usize {
        let mut local_to_global = Vec::with_capacity(sm.images.len());
        for im in sm.images {
            let key = format!("{}/{}", txd_key, im.name).to_ascii_lowercase();
            let global = match self.image_index.get(&key) {
                Some(&g) => g,
                None => {
                    let mut im = im;
                    downscale(&mut im, MAX_TEXTURE_DIM);
                    self.scene.images.push(im);
                    self.image_index.insert(key, self.scene.images.len() - 1);
                    self.scene.images.len() - 1
                }
            };
            local_to_global.push(global);
        }
        let batches = sm
            .batches
            .into_iter()
            .map(|b| Batch { image: b.image.and_then(|i| local_to_global.get(i).copied()), ..b })
            .collect();
        self.scene.models.push(MapModel { vertices: sm.vertices, indices: sm.indices, batches, bound_center: sm.center, bound_radius: sm.radius });
        self.scene.models.len() - 1
    }
}

fn stem(name: &str) -> String {
    name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name).to_ascii_lowercase()
}

/// Carga las instancias exteriores a menos de `radius` metros de `center` (x, y), hasta `max_instances`
/// (las más cercanas primero), saltando los modelos LOD (de baja calidad, que se usan de lejos).
pub fn load_map_scene(game_dir: &Path, center: [f32; 2], radius: f32, max_instances: usize) -> Result<MapScene, String> {
    let world = world::load_world(game_dir)?;
    let mut cands: Vec<(f32, &world::Inst, &world::ObjDef)> = world
        .text_instances
        .iter()
        .chain(world.binary_instances.iter())
        .filter(|i| crate::world::is_exterior(i))
        .filter_map(|i| {
            let d = world.defs.get(&i.id)?;
            if d.model.to_ascii_lowercase().starts_with("lod") {
                return None;
            }
            let (dx, dy) = (i.pos[0] - center[0], i.pos[1] - center[1]);
            let dist = (dx * dx + dy * dy).sqrt();
            (dist <= radius).then_some((dist, i, d))
        })
        .collect();
    cands.sort_by(|a, b| a.0.total_cmp(&b.0));
    cands.truncate(max_instances);
    if cands.is_empty() {
        return Err("no hay objetos cerca del punto pedido".into());
    }

    let img_path = find_ci(game_dir, "models/gta3.img").ok_or("no se encontro models/gta3.img")?;
    let mut r = BufReader::new(File::open(&img_path).map_err(|e| e.to_string())?);
    let entries = img::read_directory(&mut r).map_err(|e| e.to_string())?;
    let mut dffs: HashMap<String, &img::ImgEntry> = HashMap::new();
    let mut txds: HashMap<String, &img::ImgEntry> = HashMap::new();
    for e in &entries {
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

    let mut b = Builder::default();
    b.scene.radius = radius;
    let mut model_of: HashMap<i32, Option<usize>> = HashMap::new();
    let mut txd_cache: HashMap<String, Option<Vec<u8>>> = HashMap::new();
    let mut z_sum = 0.0f32;
    let mut z_n = 0.0f32;
    for (k, (_, inst, def)) in cands.iter().enumerate() {
        let idx = match model_of.get(&def.id) {
            Some(v) => *v,
            None => {
                let v = (|| {
                    let e = dffs.get(&def.model.to_ascii_lowercase())?;
                    if e.size > 4 * 1024 * 1024 {
                        return None;
                    }
                    let bytes = img::read_entry(&mut r, e).ok()?;
                    let parsed = dff::parse_dff(&bytes).ok()?;
                    let txd_key = def.txd.to_ascii_lowercase();
                    let txd_bytes = txd_cache
                        .entry(txd_key.clone())
                        .or_insert_with(|| txds.get(&txd_key).filter(|t| t.size < 16 * 1024 * 1024).and_then(|t| img::read_entry(&mut r, t).ok()))
                        .as_deref();
                    let sources: Vec<&[u8]> = txd_bytes.into_iter().collect();
                    let sm = viewer::build_model(&def.model, &parsed, &sources).ok()?;
                    Some(b.add_model(&txd_key, sm))
                })();
                if v.is_none() {
                    b.scene.failed_models += 1;
                }
                model_of.insert(def.id, v);
                v
            }
        };
        match idx {
            Some(model) => b.scene.instances.push(MapInstance { model, pos: inst.pos, rot: inst.rot, draw_dist: if def.draw_dist > 0.0 { def.draw_dist } else { DEFAULT_DRAW_DIST } }),
            None => b.scene.skipped_instances += 1,
        }
        if k < 100 {
            z_sum += inst.pos[2];
            z_n += 1.0;
        }
    }
    if b.scene.instances.is_empty() {
        return Err("ningun objeto cercano se pudo cargar".into());
    }
    b.scene.center = [center[0], center[1], z_sum / z_n.max(1.0)];
    // Agrupa por modelo para cambiar de búferes lo menos posible al dibujar.
    b.scene.instances.sort_by_key(|i| i.model);
    Ok(b.scene)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(name: &str, w: u32, h: u32, v: u8) -> Image {
        Image { name: name.into(), width: w, height: h, rgba: vec![v; (w * h * 4) as usize] }
    }

    fn model(images: Vec<Image>, batch_images: &[Option<usize>]) -> ShowModel {
        ShowModel {
            name: "m.dff".into(),
            vertices: vec![Vertex { pos: [0.0; 3], uv: [0.0; 2], color: [255; 4] }; 3],
            indices: vec![0, 1, 2],
            batches: batch_images.iter().map(|&image| Batch { first_index: 0, index_count: 3, image, color: [255; 4] }).collect(),
            images,
            center: [0.0; 3],
            radius: 1.0,
            missing: vec![],
            debug: String::new(),
        }
    }

    #[test]
    fn downscale_halves_until_it_fits_and_averages() {
        let mut im = img("a", 512, 256, 100);
        downscale(&mut im, 128);
        assert_eq!((im.width, im.height), (128, 64));
        assert_eq!(im.rgba.len(), 128 * 64 * 4);
        assert!(im.rgba.iter().all(|&b| b == 100));
        let mut small = img("b", 64, 64, 1);
        downscale(&mut small, 128);
        assert_eq!((small.width, small.height), (64, 64));
        let mut odd = img("c", 300, 300, 1); // 300 -> 150 -> 75 (impar: se detiene)
        downscale(&mut odd, 32);
        assert_eq!((odd.width, odd.height), (75, 75));
        let mut avg = img("d", 2, 2, 0);
        avg.rgba[0] = 200;
        downscale(&mut avg, 1);
        assert_eq!((avg.width, avg.height), (1, 1));
        assert_eq!(avg.rgba[0], 50);
    }

    #[test]
    fn shared_textures_are_deduplicated_across_models_of_the_same_txd() {
        let mut b = Builder::default();
        let m1 = b.add_model("Txd1", model(vec![img("Wall", 256, 256, 9), img("roof", 64, 64, 3)], &[Some(0), Some(1)]));
        let m2 = b.add_model("txd1", model(vec![img("wall", 256, 256, 9)], &[Some(0), None]));
        let m3 = b.add_model("txd2", model(vec![img("wall", 256, 256, 9)], &[Some(0)]));
        assert_eq!((m1, m2, m3), (0, 1, 2));
        assert_eq!(b.scene.images.len(), 3, "txd1/wall se comparte; txd2/wall es otra");
        assert_eq!(b.scene.images[0].width, 128, "las texturas grandes se reducen");
        assert_eq!(b.scene.models[1].batches[0].image, Some(0));
        assert_eq!(b.scene.models[1].batches[1].image, None);
        assert_eq!(b.scene.models[2].batches[0].image, Some(2));
        assert_eq!(b.scene.models[0].batches[1].image, Some(1));
    }

    #[test]
    fn describe_summarizes_scene() {
        let mut b = Builder::default();
        let m = b.add_model("t", model(vec![img("x", 128, 128, 1)], &[Some(0)]));
        b.scene.instances.push(MapInstance { model: m, pos: [0.0; 3], rot: [0.0, 0.0, 0.0, 1.0], draw_dist: 100.0 });
        let d = b.scene.describe();
        assert!(d.contains("1 INSTANCIAS, 1 MODELOS (0 FALLAN), 1 TEXTURAS (0 MB), 1 TRI"), "{d}");
    }

    #[test]
    fn downscale_does_not_darken_opaque_pixels_with_transparent_black_neighbours() {
        let mut im = img("leaf", 2, 2, 0);
        // Un píxel verde opaco y tres transparentes negros.
        im.rgba[0..4].copy_from_slice(&[0, 200, 0, 255]);
        downscale(&mut im, 1);
        assert_eq!(&im.rgba[0..3], &[0, 200, 0]);
        assert_eq!(im.rgba[3], 63);
    }
}

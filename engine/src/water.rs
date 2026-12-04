//! `data/water.dat`: zonas de agua del juego (mar, ríos, estanques) con su altura real.
//! Cada línea tiene 3 o 4 puntos de 7 números (x y z, corriente x, corriente y, ?, altura de olas) y un tipo final:
//! 0 invisible/profunda, 1 visible/profunda, 2 invisible/somera, 3 visible/somera.

#[derive(Debug, Clone, PartialEq)]
pub struct WaterZone {
    /// 3 o 4 esquinas en orden zigzag (NE, NW, SE, SW).
    pub points: Vec<[f32; 3]>,
    pub kind: u8,
}

impl WaterZone {
    pub fn visible(&self) -> bool {
        self.kind == 1 || self.kind == 3
    }
}

pub fn parse_water_dat(text: &str) -> Vec<WaterZone> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('*') || line.eq_ignore_ascii_case("processed") {
            continue;
        }
        let nums: Vec<f32> = line.split_whitespace().map_while(|t| t.parse::<f32>().ok()).collect();
        let n = nums.len();
        let count = if n == 22 || n == 29 { (n - 1) / 7 } else { continue };
        let points = (0..count).map(|i| [nums[i * 7], nums[i * 7 + 1], nums[i * 7 + 2]]).collect();
        out.push(WaterZone { points, kind: nums[n - 1] as u8 });
    }
    out
}

/// Triángulos (listas de 3 vértices en el mundo) de las zonas visibles, con ambos sentidos para verse desde arriba y desde abajo.
pub fn triangles(zones: &[WaterZone]) -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for z in zones.iter().filter(|z| z.visible()) {
        let p = &z.points;
        let mut tris: Vec<[usize; 3]> = vec![[0, 1, 2]];
        if p.len() == 4 {
            tris.push([1, 3, 2]);
        }
        for t in tris {
            for k in [0, 1, 2] {
                out.push(p[t[k]]);
            }
            for k in [0, 2, 1] {
                out.push(p[t[k]]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f32, y: f32, z: f32) -> String {
        format!("{x} {y} {z} 0.0 0.0 1.0 0.5 ")
    }

    #[test]
    fn reads_quads_triangles_and_skips_comments() {
        let quad = format!("{}{}{}{}1", pt(10.0, 10.0, 4.0), pt(0.0, 10.0, 4.0), pt(10.0, 0.0, 4.0), pt(0.0, 0.0, 4.0));
        let tri = format!("{}{}{}3", pt(0.0, 0.0, 1.0), pt(2.0, 0.0, 1.0), pt(0.0, 2.0, 1.0));
        let text = format!("processed\n{quad}\n# {quad}\n{tri}\nbasura 1 2\n{}\n", quad.replace("1", "2"));
        let z = parse_water_dat(&text);
        assert_eq!(z.len(), 3, "{z:?}");
        assert_eq!(z[0].points.len(), 4);
        assert_eq!(z[0].points[0], [10.0, 10.0, 4.0]);
        assert!(z[0].visible() && z[1].visible() && !z[2].visible());
        assert_eq!(z[1].points.len(), 3);
        assert_eq!(z[1].kind, 3);
    }

    #[test]
    fn triangulation_covers_a_quad_with_both_windings() {
        let z = WaterZone { points: vec![[10.0, 10.0, 4.0], [0.0, 10.0, 4.0], [10.0, 0.0, 4.0], [0.0, 0.0, 4.0]], kind: 1 };
        let t = triangles(&[z, WaterZone { points: vec![[0.0; 3]; 3], kind: 0 }]);
        assert_eq!(t.len(), 12, "2 triángulos x 2 sentidos x 3 vértices; la invisible no cuenta");
        assert!(t.iter().all(|p| p[2] == 4.0));
    }
}

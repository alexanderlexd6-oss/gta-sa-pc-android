//! Decodificación de píxeles a RGBA8 por CPU: bloques DXT1/3/5 y formatos de 16 bits.
//! Es la vía universal (funciona en cualquier GPU). Subir DXT directamente a la GPU será una optimización posterior.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dxt {
    D1,
    D3,
    D5,
}

fn rgb565(c: u16) -> [u8; 3] {
    let r = ((c >> 11) & 0x1F) as u32;
    let g = ((c >> 5) & 0x3F) as u32;
    let b = (c & 0x1F) as u32;
    [((r * 255 + 15) / 31) as u8, ((g * 255 + 31) / 63) as u8, ((b * 255 + 15) / 31) as u8]
}

/// Decodifica una imagen DXT de `w`x`h` píxeles. `None` si `data` no tiene todos los bloques.
pub fn decode_dxt(kind: Dxt, w: usize, h: usize, data: &[u8]) -> Option<Vec<u8>> {
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    let block = if kind == Dxt::D1 { 8 } else { 16 };
    if data.len() < bw * bh * block {
        return None;
    }
    let mut out = vec![0u8; w * h * 4];
    for by in 0..bh {
        for bx in 0..bw {
            let b = &data[(by * bw + bx) * block..(by * bw + bx) * block + block];
            let cb = if kind == Dxt::D1 { &b[0..8] } else { &b[8..16] };
            let c0 = u16::from_le_bytes([cb[0], cb[1]]);
            let c1 = u16::from_le_bytes([cb[2], cb[3]]);
            let bits = u32::from_le_bytes([cb[4], cb[5], cb[6], cb[7]]);
            let (p0, p1) = (rgb565(c0), rgb565(c1));
            let mix = |a: u8, b: u8, wa: u32, wb: u32, d: u32| ((a as u32 * wa + b as u32 * wb) / d) as u8;
            let mut pal = [[0u8; 4]; 4];
            pal[0] = [p0[0], p0[1], p0[2], 255];
            pal[1] = [p1[0], p1[1], p1[2], 255];
            if kind == Dxt::D1 && c0 <= c1 {
                pal[2] = [mix(p0[0], p1[0], 1, 1, 2), mix(p0[1], p1[1], 1, 1, 2), mix(p0[2], p1[2], 1, 1, 2), 255];
                pal[3] = [0, 0, 0, 0];
            } else {
                pal[2] = [mix(p0[0], p1[0], 2, 1, 3), mix(p0[1], p1[1], 2, 1, 3), mix(p0[2], p1[2], 2, 1, 3), 255];
                pal[3] = [mix(p0[0], p1[0], 1, 2, 3), mix(p0[1], p1[1], 1, 2, 3), mix(p0[2], p1[2], 1, 2, 3), 255];
            }
            // Tabla de alfas para DXT5.
            let mut a5 = [0u8; 8];
            if kind == Dxt::D5 {
                let (a0, a1) = (b[0] as u32, b[1] as u32);
                a5[0] = a0 as u8;
                a5[1] = a1 as u8;
                if a0 > a1 {
                    for i in 1..7u32 {
                        a5[1 + i as usize] = (((7 - i) * a0 + i * a1) / 7) as u8;
                    }
                } else {
                    for i in 1..5u32 {
                        a5[1 + i as usize] = (((5 - i) * a0 + i * a1) / 5) as u8;
                    }
                    a5[6] = 0;
                    a5[7] = 255;
                }
            }
            let abits = if kind == Dxt::D5 {
                u64::from_le_bytes([b[2], b[3], b[4], b[5], b[6], b[7], 0, 0])
            } else {
                0
            };
            for py in 0..4 {
                for px in 0..4 {
                    let (x, y) = (bx * 4 + px, by * 4 + py);
                    if x >= w || y >= h {
                        continue;
                    }
                    let i = py * 4 + px;
                    let mut c = pal[((bits >> (2 * i)) & 3) as usize];
                    match kind {
                        Dxt::D1 => {}
                        Dxt::D3 => {
                            let byte = b[i / 2];
                            let nib = if i % 2 == 0 { byte & 0x0F } else { byte >> 4 };
                            c[3] = nib * 17;
                        }
                        Dxt::D5 => c[3] = a5[((abits >> (3 * i)) & 7) as usize],
                    }
                    out[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&c);
                }
            }
        }
    }
    Some(out)
}

/// Expande un píxel de 16 bits ("565", "1555", "4444" o "555") a RGBA8.
pub fn expand16(fmt: &str, v: u16) -> [u8; 4] {
    let e5 = |x: u16| ((x as u32 * 255 + 15) / 31) as u8;
    let e4 = |x: u16| (x * 17) as u8;
    match fmt {
        "565" => {
            let c = rgb565(v);
            [c[0], c[1], c[2], 255]
        }
        "1555" => [e5((v >> 10) & 0x1F), e5((v >> 5) & 0x1F), e5(v & 0x1F), if v & 0x8000 != 0 { 255 } else { 0 }],
        "4444" => [e4((v >> 8) & 0xF), e4((v >> 4) & 0xF), e4(v & 0xF), e4((v >> 12) & 0xF)],
        _ => [e5((v >> 10) & 0x1F), e5((v >> 5) & 0x1F), e5(v & 0x1F), 255], // "555"
    }
}

/// ¿La textura tiene transparencia "suave" (degradados, como calcomanías de suelo, manchas o marcas de ruedas)?
/// Las hojas y rejas son de todo o nada y se dibujan recortadas; las suaves se mezclan con el fondo.
pub fn has_soft_alpha(rgba: &[u8]) -> bool {
    let (mut non_opaque, mut soft, mut total) = (0usize, 0usize, 0usize);
    for p in rgba.chunks_exact(4) {
        total += 1;
        if p[3] < 230 {
            non_opaque += 1;
            if p[3] > 20 {
                soft += 1;
            }
        }
    }
    total > 0 && non_opaque * 20 >= total && soft * 100 > non_opaque * 85
}

/// Calcomanía oscura de suelo (manchas, aceite, marcas de ruedas): parte transparente (suave o de 1 bit) y color casi negro.
/// Se dibuja mezclada con el suelo; recortada se vería como manchas negras opacas.
pub fn is_dark_decal(rgba: &[u8]) -> bool {
    let (mut sum, mut n, mut total, mut clear) = (0u64, 0u64, 0u64, 0u64);
    for p in rgba.chunks_exact(4) {
        total += 1;
        if p[3] < 230 {
            clear += 1;
        }
        if p[3] > 25 {
            sum += (p[0] as u64 + p[1] as u64 + p[2] as u64) / 3;
            n += 1;
        }
    }
    total > 0 && clear * 33 >= total && n > 0 && sum / n < 45
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_soft_textures_are_decals_and_bright_or_opaque_ones_are_not() {
        let dark_soft: Vec<u8> = (0..100).flat_map(|_| [10u8, 10, 10, 120]).collect();
        let bright_soft: Vec<u8> = (0..100).flat_map(|_| [220u8, 220, 220, 120]).collect();
        let opaque: Vec<u8> = (0..100).flat_map(|_| [10u8, 10, 10, 255]).collect();
        assert!(is_dark_decal(&dark_soft));
        assert!(!is_dark_decal(&bright_soft));
        assert!(!is_dark_decal(&opaque));
        let dark_binary: Vec<u8> = (0..100).flat_map(|i| [5u8, 5, 5, if i % 2 == 0 { 0 } else { 255 }]).collect();
        assert!(is_dark_decal(&dark_binary), "negro con alfa de 1 bit tambien es calcomania");
    }

    #[test]
    fn rgb565_extremes() {
        assert_eq!(rgb565(0xFFFF), [255, 255, 255]);
        assert_eq!(rgb565(0x0000), [0, 0, 0]);
        assert_eq!(rgb565(0xF800), [255, 0, 0]);
        assert_eq!(rgb565(0x001F), [0, 0, 255]);
    }

    #[test]
    fn dxt1_solid_and_interpolated_blocks() {
        // c0 = rojo, c1 = azul, c0 > c1: índices 0,1,2,3 en la primera fila.
        let block = [0x00, 0xF8, 0x1F, 0x00, 0b11_10_01_00, 0, 0, 0];
        let px = decode_dxt(Dxt::D1, 4, 4, &block).unwrap();
        assert_eq!(&px[0..4], &[255, 0, 0, 255]);
        assert_eq!(&px[4..8], &[0, 0, 255, 255]);
        assert_eq!(&px[8..12], &[170, 0, 85, 255]); // 2/3 rojo + 1/3 azul
        assert_eq!(&px[12..16], &[85, 0, 170, 255]);
    }

    #[test]
    fn dxt1_punch_through_alpha() {
        // c0 <= c1: el índice 3 es transparente.
        let block = [0x00, 0x00, 0xFF, 0xFF, 0b11, 0, 0, 0];
        let px = decode_dxt(Dxt::D1, 4, 4, &block).unwrap();
        assert_eq!(px[3], 0);
        assert_eq!(px[7], 255);
    }

    #[test]
    fn dxt3_explicit_alpha_and_dxt5_interpolated_alpha() {
        let mut b3 = [0u8; 16];
        b3[0] = 0xF0; // píxel 0 alfa 0, píxel 1 alfa 15
        b3[8..10].copy_from_slice(&0xFFFFu16.to_le_bytes());
        b3[10..12].copy_from_slice(&0xFFFFu16.to_le_bytes());
        let px = decode_dxt(Dxt::D3, 4, 4, &b3).unwrap();
        assert_eq!((px[3], px[7]), (0, 255));

        let mut b5 = [0u8; 16];
        b5[0] = 255;
        b5[1] = 0;
        b5[2] = 0b0000_1000; // píxel 0 índice 0 (a0=255), píxel 1 índice 1 (a1=0)
        b5[8..10].copy_from_slice(&0xFFFFu16.to_le_bytes());
        let px = decode_dxt(Dxt::D5, 4, 4, &b5).unwrap();
        assert_eq!((px[3], px[7]), (255, 0));
    }

    #[test]
    fn non_multiple_of_four_and_short_data() {
        let block = [0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0];
        let px = decode_dxt(Dxt::D1, 2, 2, &block).unwrap();
        assert_eq!(px.len(), 2 * 2 * 4);
        assert!(decode_dxt(Dxt::D1, 8, 8, &block).is_none());
    }

    #[test]
    fn sixteen_bit_formats() {
        assert_eq!(expand16("565", 0xFFFF), [255, 255, 255, 255]);
        assert_eq!(expand16("1555", 0x8000), [0, 0, 0, 255]);
        assert_eq!(expand16("1555", 0x0000)[3], 0);
        assert_eq!(expand16("4444", 0xF00F), [0, 0, 255, 255]);
        assert_eq!(expand16("555", 0x7C00), [255, 0, 0, 255]);
    }

    #[test]
    fn soft_alpha_is_told_apart_from_cutouts() {
        let cutout: Vec<u8> = (0..400).flat_map(|i| if i % 2 == 0 { [10, 90, 10, 255] } else { [0, 0, 0, 0] }).collect();
        assert!(!has_soft_alpha(&cutout));
        let decal: Vec<u8> = (0..400).flat_map(|i| [0, 0, 0, (i % 200) as u8 + 20]).collect();
        assert!(has_soft_alpha(&decal));
        let opaque = vec![255u8; 400];
        assert!(!has_soft_alpha(&opaque));
    }
}

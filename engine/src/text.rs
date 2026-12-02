//! Texto en pantalla sin dependencias: fuente de mapa de bits 5x7 (solo ASCII, mayúsculas) dibujada por CPU.
//! El resultado es un búfer RGBA8 que la GPU muestra como textura.

const GLYPHS: &[(char, [&str; 7])] = &[
    ('A', ["01110", "10001", "10001", "11111", "10001", "10001", "10001"]),
    ('B', ["11110", "10001", "10001", "11110", "10001", "10001", "11110"]),
    ('C', ["01110", "10001", "10000", "10000", "10000", "10001", "01110"]),
    ('D', ["11110", "10001", "10001", "10001", "10001", "10001", "11110"]),
    ('E', ["11111", "10000", "10000", "11110", "10000", "10000", "11111"]),
    ('F', ["11111", "10000", "10000", "11110", "10000", "10000", "10000"]),
    ('G', ["01110", "10001", "10000", "10111", "10001", "10001", "01111"]),
    ('H', ["10001", "10001", "10001", "11111", "10001", "10001", "10001"]),
    ('I', ["01110", "00100", "00100", "00100", "00100", "00100", "01110"]),
    ('J', ["00111", "00010", "00010", "00010", "00010", "10010", "01100"]),
    ('K', ["10001", "10010", "10100", "11000", "10100", "10010", "10001"]),
    ('L', ["10000", "10000", "10000", "10000", "10000", "10000", "11111"]),
    ('M', ["10001", "11011", "10101", "10101", "10001", "10001", "10001"]),
    ('N', ["10001", "11001", "10101", "10011", "10001", "10001", "10001"]),
    ('O', ["01110", "10001", "10001", "10001", "10001", "10001", "01110"]),
    ('P', ["11110", "10001", "10001", "11110", "10000", "10000", "10000"]),
    ('Q', ["01110", "10001", "10001", "10001", "10101", "10010", "01101"]),
    ('R', ["11110", "10001", "10001", "11110", "10100", "10010", "10001"]),
    ('S', ["01111", "10000", "10000", "01110", "00001", "00001", "11110"]),
    ('T', ["11111", "00100", "00100", "00100", "00100", "00100", "00100"]),
    ('U', ["10001", "10001", "10001", "10001", "10001", "10001", "01110"]),
    ('V', ["10001", "10001", "10001", "10001", "10001", "01010", "00100"]),
    ('W', ["10001", "10001", "10001", "10101", "10101", "10101", "01010"]),
    ('X', ["10001", "10001", "01010", "00100", "01010", "10001", "10001"]),
    ('Y', ["10001", "10001", "01010", "00100", "00100", "00100", "00100"]),
    ('Z', ["11111", "00001", "00010", "00100", "01000", "10000", "11111"]),
    ('0', ["01110", "10001", "10011", "10101", "11001", "10001", "01110"]),
    ('1', ["00100", "01100", "00100", "00100", "00100", "00100", "01110"]),
    ('2', ["01110", "10001", "00001", "00010", "00100", "01000", "11111"]),
    ('3', ["11110", "00001", "00001", "01110", "00001", "00001", "11110"]),
    ('4', ["00010", "00110", "01010", "10010", "11111", "00010", "00010"]),
    ('5', ["11111", "10000", "11110", "00001", "00001", "10001", "01110"]),
    ('6', ["00110", "01000", "10000", "11110", "10001", "10001", "01110"]),
    ('7', ["11111", "00001", "00010", "00100", "01000", "01000", "01000"]),
    ('8', ["01110", "10001", "10001", "01110", "10001", "10001", "01110"]),
    ('9', ["01110", "10001", "10001", "01111", "00001", "00010", "01100"]),
    ('.', ["00000", "00000", "00000", "00000", "00000", "01100", "01100"]),
    (',', ["00000", "00000", "00000", "00000", "01100", "00100", "01000"]),
    (':', ["00000", "01100", "01100", "00000", "01100", "01100", "00000"]),
    ('/', ["00001", "00010", "00010", "00100", "01000", "01000", "10000"]),
    ('-', ["00000", "00000", "00000", "11111", "00000", "00000", "00000"]),
    ('_', ["00000", "00000", "00000", "00000", "00000", "00000", "11111"]),
    ('(', ["00010", "00100", "01000", "01000", "01000", "00100", "00010"]),
    (')', ["01000", "00100", "00010", "00010", "00010", "00100", "01000"]),
    ('=', ["00000", "00000", "11111", "00000", "11111", "00000", "00000"]),
    ('%', ["11001", "11010", "00010", "00100", "01000", "01011", "10011"]),
    ('?', ["01110", "10001", "00001", "00010", "00100", "00000", "00100"]),
    ('!', ["00100", "00100", "00100", "00100", "00100", "00000", "00100"]),
    ('[', ["01110", "01000", "01000", "01000", "01000", "01000", "01110"]),
    (']', ["01110", "00010", "00010", "00010", "00010", "00010", "01110"]),
    ('>', ["10000", "01000", "00100", "00010", "00100", "01000", "10000"]),
    ('<', ["00001", "00010", "00100", "01000", "00100", "00010", "00001"]),
    ('+', ["00000", "00100", "00100", "11111", "00100", "00100", "00000"]),
    ('\'', ["00100", "00100", "01000", "00000", "00000", "00000", "00000"]),
    (' ', ["00000", "00000", "00000", "00000", "00000", "00000", "00000"]),
];

fn glyph(c: char) -> [u8; 7] {
    let c = c.to_ascii_uppercase();
    let rows = GLYPHS
        .iter()
        .find(|(g, _)| *g == c)
        .or_else(|| GLYPHS.iter().find(|(g, _)| *g == '?'))
        .map(|(_, r)| r)
        .expect("el glifo '?' siempre existe");
    let mut out = [0u8; 7];
    for (i, row) in rows.iter().enumerate() {
        out[i] = row.bytes().fold(0u8, |acc, b| (acc << 1) | (b == b'1') as u8);
    }
    out
}

fn wrap(line: &str, cols: usize) -> Vec<String> {
    let cols = cols.max(1);
    let mut chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    while chars.len() > cols {
        // Parte en el último espacio dentro del ancho; si no hay, corta duro.
        let cut = chars[..=cols].iter().rposition(|c| *c == ' ').filter(|&i| i > 0).unwrap_or(cols);
        out.push(chars[..cut].iter().collect::<String>().trim_end().to_string());
        let rest = chars.split_off(cut);
        chars = rest.into_iter().skip_while(|c| *c == ' ').collect();
    }
    out.push(chars.iter().collect());
    out
}

/// Escala de píxeles usada para una altura de pantalla dada.
pub fn scale_for(height: usize) -> usize {
    (height / 130).max(2)
}

/// Dibuja `lines` (ajustando líneas largas) sobre un fondo liso. Devuelve RGBA8 de `width*height*4` bytes.
pub fn render(lines: &[String], width: u32, height: u32, bg: [u8; 3], fg: [u8; 3]) -> Vec<u8> {
    render_with_max_scale(lines, width, height, bg, fg, usize::MAX)
}

/// Texto sobre fondo transparente (alfa 0 donde no hay letras), con letra pequeña, para superponer a la escena 3D.
pub fn render_overlay(lines: &[String], width: u32, height: u32, fg: [u8; 3], max_scale: usize) -> Vec<u8> {
    let mut px = render_with_max_scale(lines, width, height, [0, 0, 0], fg, max_scale);
    for p in px.chunks_exact_mut(4) {
        p[3] = if p[0] == 0 && p[1] == 0 && p[2] == 0 { 0 } else { 255 };
    }
    px
}

pub fn render_with_max_scale(lines: &[String], width: u32, height: u32, bg: [u8; 3], fg: [u8; 3], max_scale: usize) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut px = vec![0u8; w * h * 4];
    for p in px.chunks_exact_mut(4) {
        p[..3].copy_from_slice(&bg);
        p[3] = 255;
    }
    if w == 0 || h == 0 {
        return px;
    }
    // Elige la escala más grande con la que todo el texto cabe (mínimo 2 para que siga legible).
    let mut scale = scale_for(h).min(max_scale).max(1);
    loop {
        let margin = scale * 4;
        let cols = w.saturating_sub(2 * margin) / (6 * scale);
        let total: usize = if cols == 0 { 0 } else { lines.iter().map(|l| wrap(l, cols).len()).sum() };
        if scale <= 2 || (cols > 0 && total * 9 * scale + 2 * margin <= h) {
            break;
        }
        scale -= 1;
    }
    let margin = scale * 4;
    let cell_w = 6 * scale;
    let line_h = 9 * scale;
    let cols = w.saturating_sub(2 * margin) / cell_w;
    if cols == 0 {
        return px;
    }
    let mut y = margin;
    'outer: for line in lines {
        for chunk in wrap(line, cols) {
            if y + 7 * scale > h {
                break 'outer;
            }
            let mut x = margin;
            for ch in chunk.chars() {
                draw_glyph(&mut px, w, h, x, y, scale, glyph(ch), fg);
                x += cell_w;
            }
            y += line_h;
        }
    }
    px
}

/// Ancho en píxeles de `s` dibujado con `scale`.
pub fn text_width(s: &str, scale: usize) -> usize {
    (s.chars().count() * 6).saturating_sub(1) * scale
}

/// Dibuja `s` con su esquina superior izquierda en (x, y) sobre un búfer RGBA8 de `w` x `h`.
#[allow(clippy::too_many_arguments)]
pub fn draw_text(px: &mut [u8], w: usize, h: usize, x: usize, y: usize, scale: usize, s: &str, fg: [u8; 3]) {
    let mut cx = x;
    for ch in s.chars() {
        draw_glyph(px, w, h, cx, y, scale, glyph(ch), fg);
        cx += 6 * scale;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_glyph(px: &mut [u8], w: usize, h: usize, x: usize, y: usize, scale: usize, rows: [u8; 7], fg: [u8; 3]) {
    for (r, bits) in rows.iter().enumerate() {
        for c in 0..5 {
            if bits & (1 << (4 - c)) == 0 {
                continue;
            }
            for dy in 0..scale {
                for dx in 0..scale {
                    let (xx, yy) = (x + c * scale + dx, y + r * scale + dy);
                    if xx < w && yy < h {
                        let i = (yy * w + xx) * 4;
                        px[i..i + 3].copy_from_slice(&fg);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: [u8; 3] = [10, 20, 30];
    const FG: [u8; 3] = [250, 250, 250];

    fn count_fg(px: &[u8]) -> usize {
        px.chunks_exact(4).filter(|p| p[..3] == FG).count()
    }

    #[test]
    fn buffer_has_expected_size_and_background() {
        let px = render(&[], 64, 32, BG, FG);
        assert_eq!(px.len(), 64 * 32 * 4);
        assert_eq!(&px[..4], &[10, 20, 30, 255]);
        assert_eq!(count_fg(&px), 0);
    }

    #[test]
    fn text_draws_foreground_pixels() {
        let px = render(&["GTA".to_string()], 400, 260, BG, FG);
        assert!(count_fg(&px) > 50);
    }

    #[test]
    fn lowercase_equals_uppercase_and_unknown_is_question_mark() {
        assert_eq!(glyph('a'), glyph('A'));
        assert_eq!(glyph('é'), glyph('?'));
        assert_eq!(glyph('A')[0], 0b01110);
        assert_eq!(glyph('A')[3], 0b11111);
    }

    #[test]
    fn long_lines_wrap_and_overflow_is_cut_without_panicking() {
        let long = "X".repeat(5000);
        let lines: Vec<String> = (0..200).map(|_| long.clone()).collect();
        let px = render(&lines, 640, 360, BG, FG);
        assert_eq!(px.len(), 640 * 360 * 4);
        assert!(count_fg(&px) > 0);
    }

    #[test]
    fn wrap_prefers_spaces_and_keeps_all_text() {
        assert_eq!(wrap("AAA BBB CCC", 7), vec!["AAA BBB", "CCC"]);
        assert_eq!(wrap("ABCDEFGHIJ", 4), vec!["ABCD", "EFGH", "IJ"]);
        assert_eq!(wrap("", 5), vec![""]);
        assert_eq!(wrap("AB", 5), vec!["AB"]);
        assert_eq!(wrap("A      B", 3), vec!["A", "B"]);
    }

    #[test]
    fn many_lines_shrink_the_text_until_everything_fits() {
        let lines: Vec<String> = (0..30).map(|i| format!("LINEA {i} XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX")).collect();
        // Con la escala por defecto (5 en 720 px) solo caben ~15 líneas; encogiendo caben las 30.
        let px = render(&lines, 1600, 720, BG, FG);
        let last_row_with_fg = px
            .chunks_exact(4)
            .enumerate()
            .filter(|(_, p)| p[..3] == FG)
            .map(|(i, _)| i / 1600)
            .max()
            .unwrap();
        assert!(last_row_with_fg > 500, "la última línea debe verse, fila {last_row_with_fg}");
        assert!(last_row_with_fg < 720);
    }

    #[test]
    fn degenerate_sizes_do_not_panic() {
        assert!(render(&["A".into()], 0, 0, BG, FG).is_empty());
        assert_eq!(render(&["A".into()], 5, 5, BG, FG).len(), 100);
        assert_eq!(render(&["A".into()], 1, 1000, BG, FG).len(), 4000);
    }

    #[test]
    fn every_glyph_has_five_columns_of_bits_only() {
        for (c, rows) in GLYPHS {
            for r in rows {
                assert_eq!(r.len(), 5, "glifo {c}");
                assert!(r.bytes().all(|b| b == b'0' || b == b'1'), "glifo {c}");
            }
        }
    }

    #[test]
    fn overlay_is_transparent_except_for_letters_and_respects_max_scale() {
        let lines = vec!["HOLA".to_string()];
        let px = render_overlay(&lines, 200, 100, [255, 255, 255], 2);
        let opaque = px.chunks_exact(4).filter(|p| p[3] == 255).count();
        let clear = px.chunks_exact(4).filter(|p| p[3] == 0).count();
        assert!(opaque > 0 && clear > 0 && opaque + clear == 200 * 100);
        // Con escala máxima 2 las letras no pueden pasar de 4 caracteres * 6 * 2 de ancho.
        let max_x = px.chunks_exact(4).enumerate().filter(|(_, p)| p[3] == 255).map(|(i, _)| i % 200).max().unwrap();
        assert!(max_x < 8 + 4 * 12 + 2, "max_x={max_x}");
    }
}

//! Controles táctiles dibujados en pantalla: botones, stick fijo y su dibujo (RGBA con transparencia).
//! Lógica pura (sin GPU) para poder probarla: distribución, qué botón toca cada dedo y el dibujo.

use crate::text;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    Stick,
    Jump,
    Run,
    Punch,
    AnimPrev,
    AnimNext,
    Body,
    View,
    Mode,
    Capture,
    Gameplay,
    Enter,
    Accel,
    Brake,
    Sounds,
    BankPrev,
    BankNext,
    SndPrev,
    SndNext,
    SndHear,
    SndUse,
}

/// Qué pantalla se está viendo y qué controles tiene sentido mostrar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiMode {
    Report,
    Model,
    Map { walking: bool, has_cj: bool, car: CarUi, snd: bool },
}

/// Relación del jugador con el coche: lejos, a menos de unos pasos (se puede entrar) o conduciéndolo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarUi {
    None,
    Near,
    Driving,
}

#[derive(Debug, Clone, Copy)]
pub enum Shape {
    Rect { x: f32, y: f32, w: f32, h: f32 },
    Circle { cx: f32, cy: f32, r: f32 },
}

impl Shape {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        match *self {
            Shape::Rect { x, y, w, h } => px >= x && px <= x + w && py >= y && py <= y + h,
            Shape::Circle { cx, cy, r } => (px - cx).powi(2) + (py - cy).powi(2) <= r * r,
        }
    }
}

pub struct Item {
    pub button: Button,
    pub shape: Shape,
    pub label: String,
}

/// Unidad de diseño: una décima parte del alto de la pantalla.
fn unit(w: f32, h: f32) -> f32 {
    h.min(w * 0.5) / 10.0
}

/// Centro y radio del stick fijo (en píxeles de pantalla).
pub fn stick_geometry(w: f32, h: f32) -> ([f32; 2], f32) {
    let u = unit(w, h);
    ([2.4 * u, h - 2.4 * u], 1.6 * u)
}

pub fn layout(w: f32, h: f32, mode: UiMode) -> Vec<Item> {
    let u = unit(w, h);
    let rect = |x: f32, y: f32, ww: f32, hh: f32| Shape::Rect { x, y, w: ww, h: hh };
    let it = |button, shape, label: &str| Item { button, shape, label: label.to_string() };
    let col_x = w - 3.7 * u;
    let mut v = Vec::new();
    match mode {
        UiMode::Report => {
            v.push(it(Button::Gameplay, rect(0.5 * u, h - 1.8 * u, 5.4 * u, 1.3 * u), "VER GAMEPLAY"));
            v.push(it(Button::Capture, rect(w - 4.7 * u, h - 1.8 * u, 4.2 * u, 1.3 * u), "CAPTURA"));
            v.push(it(Button::View, rect(col_x, 0.3 * u, 3.4 * u, 1.0 * u), "VISTA"));
        }
        UiMode::Model => {
            v.push(it(Button::View, rect(col_x, 0.3 * u, 3.4 * u, 1.0 * u), "VISTA"));
            v.push(it(Button::Capture, rect(col_x, 1.5 * u, 3.4 * u, 1.0 * u), "CAPTURA"));
        }
        UiMode::Map { walking, has_cj, car, snd } => {
            v.push(it(Button::View, rect(col_x, 0.3 * u, 3.4 * u, 1.0 * u), "VISTA"));
            v.push(it(Button::Capture, rect(col_x, 1.5 * u, 3.4 * u, 1.0 * u), "CAPTURA"));
            v.push(it(Button::Mode, rect(col_x, 2.7 * u, 3.4 * u, 1.0 * u), if walking { "VOLAR" } else { "CAMINAR" }));
            let ([sx, sy], sr) = stick_geometry(w, h);
            v.push(it(Button::Stick, Shape::Circle { cx: sx, cy: sy, r: sr }, ""));
            if walking && car == CarUi::Driving {
                v.push(it(Button::Accel, Shape::Circle { cx: w - 2.0 * u, cy: h - 2.0 * u, r: 1.3 * u }, "ACELERAR"));
                v.push(it(Button::Brake, Shape::Circle { cx: w - 5.0 * u, cy: h - 1.5 * u, r: 1.0 * u }, "FRENO"));
                v.push(it(Button::Enter, rect(col_x, 3.9 * u, 3.4 * u, 1.0 * u), "SALIR"));
            } else if walking {
                if car == CarUi::Near {
                    v.push(it(Button::Enter, rect(col_x, 3.9 * u, 3.4 * u, 1.0 * u), "ENTRAR"));
                }
                v.push(it(Button::Jump, Shape::Circle { cx: w - 2.0 * u, cy: h - 2.0 * u, r: 1.3 * u }, "SALTAR"));
                v.push(it(Button::Run, Shape::Circle { cx: w - 5.0 * u, cy: h - 1.5 * u, r: 1.0 * u }, "CORRER"));
                if has_cj {
                    v.push(it(Button::Punch, Shape::Circle { cx: w - 5.0 * u, cy: h - 3.9 * u, r: 0.9 * u }, "GOLPE"));
                    v.push(it(Button::Body, rect(w * 0.5 - 1.5 * u, 0.3 * u, 3.0 * u, 0.9 * u), "CUERPO"));
                    v.push(it(Button::Sounds, rect(w * 0.5 + 1.7 * u, 0.3 * u, 3.3 * u, 0.9 * u), if snd { "CERRAR" } else { "SONIDOS" }));
                    if snd {
                        // Explorador de sonidos: fila de botones sobre los de animación.
                        let (bw, gap, y0) = (1.75 * u, 0.1 * u, h - 2.9 * u);
                        let labels = [(Button::BankPrev, "BCO-"), (Button::BankNext, "BCO+"), (Button::SndPrev, "SON-"), (Button::SndNext, "SON+"), (Button::SndHear, "OIR"), (Button::SndUse, "USAR")];
                        for (i, (b, l)) in labels.iter().enumerate() {
                            v.push(it(*b, rect(4.15 * u + i as f32 * (bw + gap), y0, bw, 1.1 * u), l));
                        }
                    }
                    v.push(it(Button::AnimPrev, rect(w * 0.5 - 3.3 * u, h - 1.5 * u, 3.0 * u, 1.1 * u), "< ANIM"));
                    v.push(it(Button::AnimNext, rect(w * 0.5 + 0.3 * u, h - 1.5 * u, 3.0 * u, 1.1 * u), "ANIM >"));
                }
            }
        }
    }
    v
}

/// Botón bajo el dedo en (x, y). El stick acepta un área algo mayor que su dibujo.
pub fn hit(w: f32, h: f32, mode: UiMode, x: f32, y: f32) -> Option<Button> {
    let items = layout(w, h, mode);
    for i in items.iter().filter(|i| i.button != Button::Stick) {
        if i.shape.contains(x, y) {
            return Some(i.button);
        }
    }
    if items.iter().any(|i| i.button == Button::Stick) {
        let ([sx, sy], sr) = stick_geometry(w, h);
        if (x - sx).powi(2) + (y - sy).powi(2) <= (sr * 1.35).powi(2) {
            return Some(Button::Stick);
        }
    }
    None
}

/// Vector del stick (x a la derecha, y hacia abajo en pantalla) con longitud máxima 1, para un dedo en (x, y).
pub fn stick_vector(w: f32, h: f32, x: f32, y: f32) -> [f32; 2] {
    let ([sx, sy], sr) = stick_geometry(w, h);
    let (dx, dy) = ((x - sx) / sr, (y - sy) / sr);
    let len = (dx * dx + dy * dy).sqrt();
    if len > 1.0 {
        [dx / len, dy / len]
    } else {
        [dx, dy]
    }
}

/// Lo que cambia el dibujo; si es igual al anterior no hace falta volver a dibujar.
#[derive(Debug, Clone, PartialEq)]
pub struct UiState {
    pub mode: UiMode,
    pub pressed: Vec<Button>,
    /// Posición de la bola del stick en 1/8 de radio (None = sin tocar).
    pub knob: Option<(i8, i8)>,
    pub toast: Option<String>,
}

pub fn quantize_knob(v: [f32; 2]) -> (i8, i8) {
    ((v[0] * 8.0).round() as i8, (v[1] * 8.0).round() as i8)
}

fn blend(px: &mut [u8], w: usize, i: usize, rgb: [u8; 3], a: u8) {
    let o = i * 4;
    let (da, sa) = (px[o + 3] as u32, a as u32);
    let out_a = sa + da * (255 - sa) / 255;
    if out_a == 0 {
        return;
    }
    for k in 0..3 {
        px[o + k] = ((rgb[k] as u32 * sa + px[o + k] as u32 * da * (255 - sa) / 255) / out_a) as u8;
    }
    px[o + 3] = out_a as u8;
    let _ = w;
}

fn fill_circle(px: &mut [u8], w: usize, h: usize, cx: f32, cy: f32, r: f32, rgb: [u8; 3], a: u8) {
    let (x0, x1) = ((cx - r).floor().max(0.0) as usize, ((cx + r).ceil() as usize).min(w.saturating_sub(1)));
    let (y0, y1) = ((cy - r).floor().max(0.0) as usize, ((cy + r).ceil() as usize).min(h.saturating_sub(1)));
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            if d <= r {
                blend(px, w, y * w + x, rgb, a);
            }
        }
    }
}

fn ring(px: &mut [u8], w: usize, h: usize, cx: f32, cy: f32, r: f32, thick: f32, rgb: [u8; 3], a: u8) {
    let (x0, x1) = ((cx - r).floor().max(0.0) as usize, ((cx + r).ceil() as usize).min(w.saturating_sub(1)));
    let (y0, y1) = ((cy - r).floor().max(0.0) as usize, ((cy + r).ceil() as usize).min(h.saturating_sub(1)));
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            if d <= r && d >= r - thick {
                blend(px, w, y * w + x, rgb, a);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_rect(px: &mut [u8], w: usize, h: usize, x: f32, y: f32, rw: f32, rh: f32, rgb: [u8; 3], a: u8) {
    let (x0, x1) = (x.max(0.0) as usize, ((x + rw) as usize).min(w));
    let (y0, y1) = (y.max(0.0) as usize, ((y + rh) as usize).min(h));
    for yy in y0..y1 {
        for xx in x0..x1 {
            blend(px, w, yy * w + xx, rgb, a);
        }
    }
}

fn centered_text(px: &mut [u8], w: usize, h: usize, cx: f32, cy: f32, label: &str, scale: usize, rgb: [u8; 3]) {
    if label.is_empty() {
        return;
    }
    let tw = text::text_width(label, scale) as f32;
    let th = (7 * scale) as f32;
    text::draw_text(px, w, h, (cx - tw / 2.0).max(0.0) as usize, (cy - th / 2.0).max(0.0) as usize, scale, label, rgb);
}

/// Dibuja los controles en un búfer RGBA8 de `out_w` x `out_h` que representa una pantalla de `w` x `h` píxeles
/// (se suele dibujar a la mitad de resolución). Fuera de los botones el alfa es 0.
pub fn render(w: f32, h: f32, out_w: usize, out_h: usize, state: &UiState) -> Vec<u8> {
    let mut px = vec![0u8; out_w * out_h * 4];
    let (kx, ky) = (out_w as f32 / w, out_h as f32 / h);
    let k = kx.min(ky);
    // Escala de letra en el búfer reducido: letra legible (mín. 2 píxeles por punto de la fuente).
    let tscale = ((unit(w, h) * k * 0.30 / 7.0).round() as usize).max(2);
    let white = [255, 255, 255];
    for item in layout(w, h, state.mode) {
        let down = state.pressed.contains(&item.button);
        let (fill, border) = match item.button {
            Button::Gameplay => ([30, 140, 60], [190, 255, 200]),
            Button::Capture => ([40, 90, 170], [190, 215, 255]),
            Button::Jump | Button::Accel => ([200, 120, 30], [255, 225, 180]),
            Button::Enter | Button::SndUse => ([30, 140, 60], [190, 255, 200]),
            Button::Run | Button::Brake | Button::Punch => ([170, 60, 60], [255, 200, 200]),
            _ => ([40, 40, 48], [220, 220, 230]),
        };
        let a = if down { 230 } else { 120 };
        match item.shape {
            Shape::Circle { cx, cy, r } => {
                let (cx, cy, r) = (cx * kx, cy * ky, r * k);
                fill_circle(&mut px, out_w, out_h, cx, cy, r, fill, a);
                ring(&mut px, out_w, out_h, cx, cy, r, (2.0 * k).max(1.0), border, 220);
                if item.button == Button::Stick {
                    let (kxp, kyp) = state.knob.map(|(a, b)| (a as f32 / 8.0, b as f32 / 8.0)).unwrap_or((0.0, 0.0));
                    let kr = r * 0.42;
                    let (bx, by) = (cx + kxp * (r - kr), cy + kyp * (r - kr));
                    fill_circle(&mut px, out_w, out_h, bx, by, kr, [235, 235, 245], if state.knob.is_some() { 230 } else { 140 });
                } else {
                    centered_text(&mut px, out_w, out_h, cx, cy, &item.label, tscale, white);
                }
            }
            Shape::Rect { x, y, w: rw, h: rh } => {
                let (x, y, rw, rh) = (x * kx, y * ky, rw * kx, rh * ky);
                fill_rect(&mut px, out_w, out_h, x, y, rw, rh, border, 220);
                let t = (2.0 * k).max(1.0);
                fill_rect(&mut px, out_w, out_h, x + t, y + t, rw - 2.0 * t, rh - 2.0 * t, fill, if down { 240 } else { 190 });
                centered_text(&mut px, out_w, out_h, x + rw / 2.0, y + rh / 2.0, &item.label, tscale, white);
            }
        }
    }
    if let Some(t) = &state.toast {
        let tw = text::text_width(t, tscale) as f32;
        let (cx, cy) = (out_w as f32 / 2.0, out_h as f32 * 0.5);
        fill_rect(&mut px, out_w, out_h, cx - tw / 2.0 - 8.0, cy - 14.0, tw + 16.0, 28.0 + 7.0 * tscale as f32 - 14.0, [0, 0, 0], 200);
        centered_text(&mut px, out_w, out_h, cx, cy + (7 * tscale) as f32 / 2.0 - 7.0, t, tscale, [120, 255, 140]);
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 2300.0;
    const H: f32 = 1080.0;
    const WALK: UiMode = UiMode::Map { walking: true, has_cj: true, car: CarUi::None, snd: false };
    const DRIVE: UiMode = UiMode::Map { walking: true, has_cj: true, car: CarUi::Driving, snd: false };
    const NEAR: UiMode = UiMode::Map { walking: true, has_cj: true, car: CarUi::Near, snd: false };
    const SND: UiMode = UiMode::Map { walking: true, has_cj: true, car: CarUi::None, snd: true };

    #[test]
    fn jump_and_run_buttons_are_hit_at_bottom_right() {
        let u = unit(W, H);
        assert_eq!(hit(W, H, WALK, W - 2.0 * u, H - 2.0 * u), Some(Button::Jump));
        assert_eq!(hit(W, H, WALK, W - 5.0 * u, H - 1.5 * u), Some(Button::Run));
    }

    #[test]
    fn stick_area_is_larger_than_drawn_and_everything_else_is_free() {
        let ([sx, sy], sr) = stick_geometry(W, H);
        assert_eq!(hit(W, H, WALK, sx, sy), Some(Button::Stick));
        assert_eq!(hit(W, H, WALK, sx + sr * 1.2, sy), Some(Button::Stick));
        assert_eq!(hit(W, H, WALK, W * 0.5, H * 0.4), None, "el centro de la pantalla se usa para mirar");
    }

    #[test]
    fn walking_only_buttons_hidden_when_flying() {
        let fly = UiMode::Map { walking: false, has_cj: true, car: CarUi::None, snd: false };
        let u = unit(W, H);
        assert_eq!(hit(W, H, fly, W - 2.0 * u, H - 2.0 * u), None);
        assert!(layout(W, H, fly).iter().all(|i| i.button != Button::Jump && i.button != Button::AnimNext));
    }

    #[test]
    fn driving_and_enter_buttons_appear_in_their_modes() {
        let u = unit(W, H);
        assert_eq!(hit(W, H, DRIVE, W - 2.0 * u, H - 2.0 * u), Some(Button::Accel));
        assert_eq!(hit(W, H, DRIVE, W - 5.0 * u, H - 1.5 * u), Some(Button::Brake));
        assert!(layout(W, H, DRIVE).iter().any(|i| i.button == Button::Enter && i.label == "SALIR"));
        assert!(layout(W, H, NEAR).iter().any(|i| i.button == Button::Enter && i.label == "ENTRAR"));
        assert!(layout(W, H, WALK).iter().all(|i| i.button != Button::Enter));
    }

    #[test]
    fn report_has_gameplay_and_capture_buttons() {
        let items = layout(W, H, UiMode::Report);
        assert!(items.iter().any(|i| i.button == Button::Gameplay));
        assert!(items.iter().any(|i| i.button == Button::Capture));
        for i in &items {
            let (cx, cy) = match i.shape {
                Shape::Rect { x, y, w, h } => (x + w / 2.0, y + h / 2.0),
                Shape::Circle { cx, cy, .. } => (cx, cy),
            };
            assert_eq!(hit(W, H, UiMode::Report, cx, cy), Some(i.button));
        }
    }

    #[test]
    fn all_buttons_fit_inside_the_screen_and_do_not_overlap() {
        for mode in [UiMode::Report, UiMode::Model, WALK, DRIVE, NEAR, SND] {
            let items = layout(W, H, mode);
            let boxes: Vec<(f32, f32, f32, f32)> = items
                .iter()
                .map(|i| match i.shape {
                    Shape::Rect { x, y, w, h } => (x, y, x + w, y + h),
                    Shape::Circle { cx, cy, r } => (cx - r, cy - r, cx + r, cy + r),
                })
                .collect();
            for (n, b) in boxes.iter().enumerate() {
                assert!(b.0 >= 0.0 && b.1 >= 0.0 && b.2 <= W && b.3 <= H, "{:?} fuera de pantalla", items[n].button);
                for (m, c) in boxes.iter().enumerate().skip(n + 1) {
                    let overlap = b.0 < c.2 && c.0 < b.2 && b.1 < c.3 && c.1 < b.3;
                    assert!(!overlap, "{:?} y {:?} se pisan", items[n].button, items[m].button);
                }
            }
        }
    }

    #[test]
    fn sound_explorer_buttons_appear_only_when_open() {
        assert!(layout(W, H, WALK).iter().all(|i| i.button != Button::SndNext));
        assert!(layout(W, H, WALK).iter().any(|i| i.button == Button::Sounds && i.label == "SONIDOS"));
        let items = layout(W, H, SND);
        for b in [Button::BankPrev, Button::BankNext, Button::SndPrev, Button::SndNext, Button::SndHear, Button::SndUse] {
            assert!(items.iter().any(|i| i.button == b), "{b:?}");
        }
        assert!(items.iter().any(|i| i.button == Button::Sounds && i.label == "CERRAR"));
    }

    #[test]
    fn layout_fits_a_portrait_phone_too() {
        // En vertical (1080x2300) los botones de las esquinas deben seguir dentro de la pantalla.
        for i in layout(1080.0, 2300.0, WALK) {
            let (r, b) = match i.shape {
                Shape::Rect { x, y, w, h } => (x + w, y + h),
                Shape::Circle { cx, cy, r } => (cx + r, cy + r),
            };
            assert!(r <= 1080.0 && b <= 2300.0, "{:?}", i.button);
        }
    }

    #[test]
    fn stick_vector_is_clamped_and_signed() {
        let ([sx, sy], sr) = stick_geometry(W, H);
        assert_eq!(stick_vector(W, H, sx, sy), [0.0, 0.0]);
        let v = stick_vector(W, H, sx + sr * 5.0, sy);
        assert!((v[0] - 1.0).abs() < 1e-5 && v[1].abs() < 1e-5);
        let v = stick_vector(W, H, sx, sy - sr * 0.5);
        assert!(v[1] < 0.0, "arriba en pantalla = y negativa");
    }

    #[test]
    fn render_draws_buttons_and_leaves_the_rest_transparent() {
        let st = UiState { mode: WALK, pressed: vec![], knob: None, toast: None };
        let (ow, oh) = (1150usize, 540usize);
        let px = render(W, H, ow, oh, &st);
        assert_eq!(px.len(), ow * oh * 4);
        let opaque = px.chunks_exact(4).filter(|p| p[3] > 0).count();
        assert!(opaque > 5000 && opaque < ow * oh / 2, "opaque={opaque}");
        assert_eq!(px[((oh / 3) * ow + ow / 2) * 4 + 3], 0, "centro libre");
    }

    #[test]
    fn pressed_button_and_knob_change_the_drawing() {
        let a = UiState { mode: WALK, pressed: vec![], knob: None, toast: None };
        let b = UiState { pressed: vec![Button::Jump], knob: Some(quantize_knob([0.5, -0.5])), ..a.clone() };
        assert_ne!(a, b);
        assert_ne!(render(W, H, 575, 270, &a), render(W, H, 575, 270, &b));
    }
}

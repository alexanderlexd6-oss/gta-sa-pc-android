//! Matemática 3D mínima. Las matrices son 4x4 en orden de columnas: `m[columna][fila]`,
//! tal como las espera WGSL. Sistema de mano derecha, profundidad de clip 0..1 (wgpu).

pub type Mat4 = [[f32; 4]; 4];

pub const IDENTITY: Mat4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut r = [[0.0f32; 4]; 4];
    for (c, col) in r.iter_mut().enumerate() {
        for (row, v) in col.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[k][row] * b[c][k]).sum();
        }
    }
    r
}

/// Inversa de una matriz afín (parte 3x3 cualquiera invertible + traslación). `None` si no es invertible.
pub fn invert_affine(m: &Mat4) -> Option<Mat4> {
    // Columnas a, b, c de la parte 3x3 (m[col][fila]).
    let (a, b, c) = (m[0], m[1], m[2]);
    let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - b[0] * (a[1] * c[2] - a[2] * c[1]) + c[0] * (a[1] * b[2] - a[2] * b[1]);
    if det.abs() < 1e-12 {
        return None;
    }
    let id = 1.0 / det;
    // Inversa de la 3x3 (fila r, columna k) -> se guarda como columna k, fila r.
    let r = [
        [(b[1] * c[2] - b[2] * c[1]) * id, (c[0] * b[2] - b[0] * c[2]) * id, (b[0] * c[1] - c[0] * b[1]) * id],
        [(c[1] * a[2] - a[1] * c[2]) * id, (a[0] * c[2] - c[0] * a[2]) * id, (c[0] * a[1] - a[0] * c[1]) * id],
        [(a[1] * b[2] - b[1] * a[2]) * id, (b[0] * a[2] - a[0] * b[2]) * id, (a[0] * b[1] - b[0] * a[1]) * id],
    ];
    let t = m[3];
    let mut out = IDENTITY;
    for row in 0..3 {
        for col in 0..3 {
            out[col][row] = r[row][col];
        }
    }
    for row in 0..3 {
        out[3][row] = -(r[row][0] * t[0] + r[row][1] * t[1] + r[row][2] * t[2]);
    }
    Some(out)
}

pub fn transform(m: &Mat4, v: [f32; 4]) -> [f32; 4] {
    let mut r = [0.0f32; 4];
    for (row, o) in r.iter_mut().enumerate() {
        *o = (0..4).map(|k| m[k][row] * v[k]).sum();
    }
    r
}

pub fn translation(x: f32, y: f32, z: f32) -> Mat4 {
    let mut m = IDENTITY;
    m[3] = [x, y, z, 1.0];
    m
}

/// Giro de `angle` radianes alrededor del eje Z (en GTA, Z es "arriba").
pub fn rotation_z(angle: f32) -> Mat4 {
    let (s, c) = angle.sin_cos();
    let mut m = IDENTITY;
    m[0] = [c, s, 0.0, 0.0];
    m[1] = [-s, c, 0.0, 0.0];
    m
}

/// Giro de `angle` radianes alrededor del eje X (eje de las ruedas de un coche).
pub fn rotation_x(angle: f32) -> Mat4 {
    let (s, c) = angle.sin_cos();
    let mut m = IDENTITY;
    m[1] = [0.0, c, s, 0.0];
    m[2] = [0.0, -s, c, 0.0];
    m
}

/// Matriz de rotación de un cuaternión (x, y, z, w) ya normalizado.
pub fn from_quat(q: [f32; 4]) -> Mat4 {
    let [x, y, z, w] = q;
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w), 0.0],
        [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w), 0.0],
        [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y), 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// Matriz de colocación de un objeto del mapa: traslación x rotación. En los IPL de San Andreas el
/// cuaternión viene invertido (conjugado), por eso se niegan x, y, z.
pub fn placement(pos: [f32; 3], ipl_quat: [f32; 4]) -> Mat4 {
    let r = from_quat([-ipl_quat[0], -ipl_quat[1], -ipl_quat[2], ipl_quat[3]]);
    mul(&translation(pos[0], pos[1], pos[2]), &r)
}

pub fn perspective(fovy: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fovy * 0.5).tan();
    let mut m = [[0.0f32; 4]; 4];
    m[0][0] = f / aspect;
    m[1][1] = f;
    m[2][2] = far / (near - far);
    m[2][3] = -1.0;
    m[3][2] = near * far / (near - far);
    m
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}

pub fn look_at(eye: [f32; 3], center: [f32; 3], up: [f32; 3]) -> Mat4 {
    let f = normalize(sub(center, eye));
    let s = normalize(cross(f, up));
    let u = cross(s, f);
    [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-dot(s, eye), -dot(u, eye), dot(f, eye), 1.0],
    ]
}

/// Aplana la matriz a 16 floats en orden de columnas (lista para copiar a un búfer uniforme).
pub fn to_array(m: &Mat4) -> [f32; 16] {
    let mut a = [0.0f32; 16];
    for (c, col) in m.iter().enumerate() {
        a[c * 4..c * 4 + 4].copy_from_slice(col);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn identity_and_translation() {
        assert!(close(transform(&IDENTITY, [1.0, 2.0, 3.0, 1.0]), [1.0, 2.0, 3.0, 1.0]));
        let t = translation(1.0, 2.0, 3.0);
        assert!(close(transform(&t, [1.0, 1.0, 1.0, 1.0]), [2.0, 3.0, 4.0, 1.0]));
        assert!(close(transform(&mul(&t, &IDENTITY), [0.0, 0.0, 0.0, 1.0]), [1.0, 2.0, 3.0, 1.0]));
    }

    #[test]
    fn rotation_z_turns_x_into_y() {
        let r = rotation_z(std::f32::consts::FRAC_PI_2);
        assert!(close(transform(&r, [1.0, 0.0, 0.0, 1.0]), [0.0, 1.0, 0.0, 1.0]));
    }

    #[test]
    fn camera_projects_origin_to_screen_center_with_depth_in_range() {
        let view = look_at([0.0, -10.0, 4.0], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let proj = perspective(1.0, 16.0 / 9.0, 0.5, 100.0);
        let p = transform(&mul(&proj, &view), [0.0, 0.0, 0.0, 1.0]);
        assert!(p[0].abs() < 1e-4 && p[1].abs() < 1e-4);
        let z = p[2] / p[3];
        assert!(z > 0.0 && z < 1.0, "z={z}");
    }

    #[test]
    fn up_in_world_is_up_on_screen_and_near_is_smaller_depth() {
        let view = look_at([0.0, -10.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        let proj = perspective(1.0, 1.0, 0.5, 100.0);
        let vp = mul(&proj, &view);
        let top = transform(&vp, [0.0, 0.0, 1.0, 1.0]);
        assert!(top[1] / top[3] > 0.0);
        let near = transform(&vp, [0.0, -5.0, 0.0, 1.0]);
        let far = transform(&vp, [0.0, 5.0, 0.0, 1.0]);
        assert!(near[2] / near[3] < far[2] / far[3]);
        let right = transform(&vp, [1.0, 0.0, 0.0, 1.0]);
        assert!(right[0] / right[3] > 0.0);
    }

    #[test]
    fn quaternion_rotation_and_ipl_placement() {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let r = from_quat([0.0, 0.0, s, s]); // 90 grados sobre Z
        assert!(close(transform(&r, [1.0, 0.0, 0.0, 1.0]), [0.0, 1.0, 0.0, 1.0]));
        assert!(close(transform(&from_quat([0.0, 0.0, 0.0, 1.0]), [1.0, 2.0, 3.0, 1.0]), [1.0, 2.0, 3.0, 1.0]));
        // El IPL guarda el conjugado: el mismo cuaternión da el giro contrario.
        let p = placement([10.0, 20.0, 30.0], [0.0, 0.0, s, s]);
        assert!(close(transform(&p, [1.0, 0.0, 0.0, 1.0]), [10.0, 19.0, 30.0, 1.0]));
    }

    #[test]
    fn invert_affine_undoes_rotation_and_translation() {
        let mut m = IDENTITY;
        m[0] = [0.0, 1.0, 0.0, 0.0];
        m[1] = [-2.0, 0.0, 0.0, 0.0];
        m[2] = [0.0, 0.0, 3.0, 0.0];
        m[3] = [5.0, -6.0, 7.0, 1.0];
        let inv = invert_affine(&m).unwrap();
        let p = mul(&m, &inv);
        for c in 0..4 {
            for r in 0..4 {
                assert!((p[c][r] - IDENTITY[c][r]).abs() < 1e-5, "{p:?}");
            }
        }
        assert!(invert_affine(&[[0.0; 4]; 4]).is_none());
    }
}

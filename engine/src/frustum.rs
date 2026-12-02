//! Visibilidad: pirámide de visión (frustum) y distancia de dibujo. Código puro para poder probarlo sin GPU.

use crate::math::Mat4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frustum {
    /// Planos (a, b, c, d) normalizados, con la normal apuntando hacia dentro.
    planes: [[f32; 4]; 6],
}

impl Frustum {
    /// Extrae los 6 planos de una matriz proyección x vista (profundidad de clip 0..1, como wgpu).
    pub fn from_view_proj(m: &Mat4) -> Self {
        let row = |i: usize| [m[0][i], m[1][i], m[2][i], m[3][i]];
        let (r0, r1, r2, r3) = (row(0), row(1), row(2), row(3));
        let add = |a: [f32; 4], b: [f32; 4]| [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]];
        let sub = |a: [f32; 4], b: [f32; 4]| [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]];
        let mut planes = [add(r3, r0), sub(r3, r0), add(r3, r1), sub(r3, r1), r2, sub(r3, r2)];
        for p in planes.iter_mut() {
            let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt().max(1e-12);
            for v in p.iter_mut() {
                *v /= len;
            }
        }
        Self { planes }
    }

    /// true si la esfera toca (aunque sea parcialmente) la pirámide de visión.
    pub fn sphere_visible(&self, c: [f32; 3], r: f32) -> bool {
        self.planes.iter().all(|p| p[0] * c[0] + p[1] * c[1] + p[2] * c[2] + p[3] >= -r)
    }
}

/// Esfera envolvente de un objeto colocado en el mundo, con su distancia máxima de dibujo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cullable {
    pub center: [f32; 3],
    pub radius: f32,
    pub max_dist: f32,
    /// Distancia mínima: el objeto no se dibuja si queda entero más cerca que esto (lo usan los modelos de
    /// baja calidad para no solaparse con los detallados). 0 = sin límite.
    pub min_dist: f32,
}

/// Rellena `out` con los índices de los objetos visibles (en el mismo orden que `items`).
pub fn cull(items: &[Cullable], eye: [f32; 3], frustum: &Frustum, out: &mut Vec<usize>) {
    out.clear();
    for (i, it) in items.iter().enumerate() {
        let d = [it.center[0] - eye[0], it.center[1] - eye[1], it.center[2] - eye[2]];
        let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if dist - it.radius <= it.max_dist && dist + it.radius >= it.min_dist && frustum.sphere_visible(it.center, it.radius) {
            out.push(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera;
    use crate::math;

    fn frustum_looking_x() -> Frustum {
        let cam = Camera::new([0.0, 0.0, 0.0], 0.0, 0.0);
        let vp = math::mul(&math::perspective(1.0, 16.0 / 9.0, 0.5, 500.0), &cam.view());
        Frustum::from_view_proj(&vp)
    }

    #[test]
    fn points_ahead_are_visible_and_others_are_not() {
        let f = frustum_looking_x();
        assert!(f.sphere_visible([50.0, 0.0, 0.0], 1.0), "delante");
        assert!(!f.sphere_visible([-50.0, 0.0, 0.0], 1.0), "detras");
        assert!(!f.sphere_visible([50.0, 500.0, 0.0], 1.0), "muy a la izquierda");
        assert!(!f.sphere_visible([50.0, -500.0, 0.0], 1.0), "muy a la derecha");
        assert!(!f.sphere_visible([50.0, 0.0, 500.0], 1.0), "muy arriba");
        assert!(!f.sphere_visible([50.0, 0.0, -500.0], 1.0), "muy abajo");
        assert!(!f.sphere_visible([900.0, 0.0, 0.0], 1.0), "mas alla del plano lejano");
    }

    #[test]
    fn big_spheres_that_overlap_the_edge_are_kept() {
        let f = frustum_looking_x();
        assert!(f.sphere_visible([50.0, 120.0, 0.0], 100.0));
        assert!(f.sphere_visible([-3.0, 0.0, 0.0], 10.0), "esfera que rodea la camara");
    }

    #[test]
    fn cull_applies_frustum_and_draw_distance() {
        let f = frustum_looking_x();
        let items = [
            Cullable { center: [50.0, 0.0, 0.0], radius: 1.0, max_dist: 100.0, min_dist: 0.0 },  // visible
            Cullable { center: [-50.0, 0.0, 0.0], radius: 1.0, max_dist: 100.0, min_dist: 0.0 }, // detras
            Cullable { center: [200.0, 0.0, 0.0], radius: 1.0, max_dist: 100.0, min_dist: 0.0 }, // demasiado lejos
            Cullable { center: [200.0, 0.0, 0.0], radius: 150.0, max_dist: 100.0, min_dist: 0.0 }, // grande: su borde esta a 50
            Cullable { center: [60.0, 5.0, 2.0], radius: 3.0, max_dist: 300.0, min_dist: 0.0 },  // visible
            Cullable { center: [60.0, 0.0, 0.0], radius: 3.0, max_dist: 300.0, min_dist: 100.0 }, // lejano (LOD): demasiado cerca
            Cullable { center: [150.0, 0.0, 0.0], radius: 3.0, max_dist: 300.0, min_dist: 100.0 }, // lejano (LOD): a buena distancia
        ];
        let mut out = vec![99];
        cull(&items, [0.0; 3], &f, &mut out);
        assert_eq!(out, vec![0, 3, 4, 6]);
    }
}

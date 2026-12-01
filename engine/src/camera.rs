//! Cámara libre (vuelo). Sistema de GTA: Z es "arriba"; con yaw 0 la cámara mira hacia +X.

use crate::math::{self, Mat4};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub pos: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

const MAX_PITCH: f32 = 1.5;

impl Camera {
    pub fn new(pos: [f32; 3], yaw: f32, pitch: f32) -> Self {
        Self { pos, yaw, pitch: pitch.clamp(-MAX_PITCH, MAX_PITCH) }
    }

    pub fn forward(&self) -> [f32; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        [cp * cy, cp * sy, sp]
    }

    pub fn right(&self) -> [f32; 3] {
        let (sy, cy) = self.yaw.sin_cos();
        [sy, -cy, 0.0]
    }

    pub fn view(&self) -> Mat4 {
        let f = self.forward();
        math::look_at(self.pos, [self.pos[0] + f[0], self.pos[1] + f[1], self.pos[2] + f[2]], [0.0, 0.0, 1.0])
    }

    pub fn look(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw = (self.yaw + dyaw).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + dpitch).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Avanza `forward` y `strafe` (-1..1) por `dist` metros en la dirección en que mira.
    pub fn advance(&mut self, forward: f32, strafe: f32, dist: f32) {
        let (f, r) = (self.forward(), self.right());
        for k in 0..3 {
            self.pos[k] += (f[k] * forward + r[k] * strafe) * dist;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_right_and_movement() {
        let mut c = Camera::new([0.0, 0.0, 0.0], 0.0, 0.0);
        assert_eq!(c.forward(), [1.0, 0.0, 0.0]);
        assert_eq!(c.right(), [0.0, -1.0, 0.0]);
        c.advance(1.0, 0.0, 10.0);
        assert_eq!(c.pos, [10.0, 0.0, 0.0]);
        c.advance(0.0, 1.0, 5.0);
        assert_eq!(c.pos, [10.0, -5.0, 0.0]);
    }

    #[test]
    fn pitch_is_clamped_and_yaw_wraps() {
        let mut c = Camera::new([0.0; 3], 0.0, 0.0);
        c.look(0.0, 10.0);
        assert!(c.pitch <= 1.5);
        c.look(-0.1, -20.0);
        assert!(c.pitch >= -1.5);
        assert!(c.yaw >= 0.0 && c.yaw < std::f32::consts::TAU);
    }

    #[test]
    fn looking_up_raises_the_forward_vector() {
        let c = Camera::new([0.0; 3], 0.0, 0.5);
        assert!(c.forward()[2] > 0.4);
    }

    #[test]
    fn view_matrix_puts_the_point_ahead_in_front_of_the_camera() {
        let c = Camera::new([0.0, 0.0, 0.0], 0.0, 0.0);
        let p = math::transform(&c.view(), [10.0, 0.0, 0.0, 1.0]);
        assert!(p[2] < 0.0, "delante de la camara es -Z en el espacio de vista: {p:?}");
        assert!(p[0].abs() < 1e-4);
    }
}

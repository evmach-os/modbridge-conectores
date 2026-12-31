//! Eixos e ângulos. O motor usa metros, Z para cima, +Y para a frente e +X para a direita (conferido nas funções
//! `GetWorldForward`/`GetActiveCameraRight` do executável). O contrato leva a posição do jogo como está
//! (`up_axis = "z"`), então só a orientação precisa de conta.

use crate::memory::{f32_at, i32_at};

/// Coordenadas do mundo são inteiras, em 1/131072 de metro.
const FIXED: f64 = 1.0 / 131_072.0;
/// Fora disto não é lugar do mapa.
const MAX_COORD: f64 = 16_000.0;

pub type Vec3 = [f64; 3];

/// Quaternion na ordem do motor: i, j, k, r.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quat(pub [f32; 4]);

/// Graus. `yaw` 0 = norte (+Y), 90 = leste (+X), horário visto de cima; `pitch` negativo = para cima. É a mesma
/// convenção do Skyrim.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Angles {
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
}

/// Posição em ponto fixo.
pub fn position(block: &[u8], off: usize) -> Option<Vec3> {
    let mut out = [0.0; 3];
    for (i, v) in out.iter_mut().enumerate() {
        *v = f64::from(i32_at(block, off + i * 4)?) * FIXED;
    }
    out.iter().all(|v| v.abs() < MAX_COORD).then_some(out)
}

/// Quaternion, só se for unitário.
pub fn quaternion(block: &[u8], off: usize) -> Option<Quat> {
    let mut q = [0f32; 4];
    for (i, v) in q.iter_mut().enumerate() {
        *v = f32_at(block, off + i * 4)?;
    }
    let len: f32 = q.iter().map(|v| v * v).sum();
    ((len - 1.0).abs() < 0.02).then_some(Quat(q))
}

impl Quat {
    pub fn forward(self) -> Vec3 {
        let [i, j, k, r] = self.0.map(f64::from);
        [
            2.0 * (i * j - r * k),
            1.0 - 2.0 * (i * i + k * k),
            2.0 * (j * k + r * i),
        ]
    }

    pub fn angles(self) -> Angles {
        let [i, j, k, r] = self.0.map(f64::from);
        let f = self.forward();
        let right_z = 2.0 * (i * k - r * j);
        let up_z = 1.0 - 2.0 * (i * i + j * j);
        Angles {
            yaw: f[0].atan2(f[1]).to_degrees().rem_euclid(360.0),
            pitch: -f[2].clamp(-1.0, 1.0).asin().to_degrees(),
            roll: (-right_z).atan2(up_z).to_degrees(),
        }
    }
}

pub fn distance(a: Vec3, b: Vec3) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f64>()
        .sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(axis: usize, degrees: f32) -> Quat {
        let half = degrees.to_radians() / 2.0;
        let mut q = [0.0, 0.0, 0.0, half.cos()];
        q[axis] = half.sin();
        Quat(q)
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn yaw_grows_clockwise_from_north() {
        assert!(near(turn(2, 0.0).angles().yaw, 0.0));
        // Girar -90 em torno de +Z (mão direita) leva a frente de +Y para +X: leste.
        assert!(near(turn(2, -90.0).angles().yaw, 90.0));
        assert!(near(turn(2, 90.0).angles().yaw, 270.0));
    }

    #[test]
    fn looking_up_is_negative_pitch() {
        let up = turn(0, 30.0);
        assert!(up.forward()[2] > 0.0);
        assert!(near(up.angles().pitch, -30.0));
        assert!(near(turn(1, 20.0).angles().roll, 20.0));
    }

    #[test]
    fn fixed_point_position_and_limits() {
        let mut b = Vec::new();
        for v in [131_072i32, -65_536, 0] {
            b.extend(v.to_le_bytes());
        }
        assert_eq!(position(&b, 0), Some([1.0, -0.5, 0.0]));
        assert_eq!(position(&b, 4), None); // bloco curto
        b[..4].copy_from_slice(&i32::MAX.to_le_bytes());
        assert_eq!(position(&b, 0), None);
        assert_eq!(quaternion(&[0u8; 16], 0), None);
    }
}

//! A câmera de cada imagem, como o motor a entrega aos programas da placa (`SceneInfo`).

use mb_fsr2::between::{Cameras, Matrix};
use mb_fsr2::{Constants, Scene};
use mb_vr::lens::{fov_of, planes};
use mb_vr::math::{Fov, Pose, Vec3};
use mb_vr::{Eye, View};

use crate::camera::AXES;

/// Um campo que só estas constantes têm.
pub const NAME: &str = "prevViewProjMat";

/// Onde cada parte começa, em palavras.
const VIEW_PROJECTION: usize = 0;
/// Três linhas de quatro: direita, cima, trás e lugar, em pé.
const VIEW_INVERSE: usize = 28;
const BEFORE: usize = 72;
/// Em radianos: menos que um décimo de ponto.
const SAME: f32 = 0.000_02;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub view: View,
    pub near: f32,
    pub far: Option<f32>,
    pub cameras: Cameras,
}

impl Camera {
    /// `constants`: as do FSR 2 da mesma imagem, com o tremor que o motor pôs na câmera.
    pub fn read(words: &Scene, constants: &Constants) -> Option<Self> {
        let at = |i: usize| f32::from_bits(words[i]);
        let matrix = |from: usize| -> Matrix {
            std::array::from_fn(|i| std::array::from_fn(|j| at(from + i * 4 + j)))
        };
        // A imagem de cada quadro sai deslocada numa fração de ponto. A câmera de antes já vem sem isso, e a lente não muda.
        let mut now = matrix(VIEW_PROJECTION);
        for (i, up) in [(0, -1.0), (1, 1.0)] {
            let shift = up * 2.0 * constants.jitter[i] / constants.render[i] as f32;
            now.iter_mut().for_each(|row| row[i] += shift * row[3]);
        }
        let column = |k: usize| [0, 1, 2].map(|i| at(VIEW_INVERSE + i * 4 + k));
        let rows = [column(0), column(1), column(2), column(3)];
        // Da câmera para a imagem: da câmera para o mundo, e dele para a imagem.
        let lens: Matrix = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                let last = if i == 3 { f64::from(now[3][j]) } else { 0.0 };
                let sum: f64 = (0..3)
                    .map(|k| f64::from(rows[i][k]) * f64::from(now[k][j]))
                    .sum();
                (sum + last) as f32
            })
        });
        let [_, up, back, place] = rows.map(|[x, y, z]| Vec3::new(x, y, z));
        let pose = AXES.pose_looking(place, back * -1.0, up)?;
        // A conta dos planos é para uma câmera que olha para +Z.
        let mut ahead = lens;
        ahead[2][2] *= lens[2][3].signum();
        let (near, far) = planes(&ahead)?;
        Some(Self {
            view: View {
                pose,
                fov: fov_of(&lens)?,
            },
            near,
            far,
            cameras: Cameras {
                now,
                engine_before: matrix(BEFORE),
            },
        })
    }

    /// A lente sai de uma conta que muda nas últimas casas a cada quadro. A mesma de `before` fica igual a ela.
    pub fn steady(mut self, before: Option<&Self>) -> Self {
        let sides = |f: Fov| [f.left, f.right, f.up, f.down];
        if let Some(old) = before.map(|b| b.view.fov) {
            let new = sides(self.view.fov);
            if sides(old)
                .iter()
                .zip(new)
                .all(|(a, b)| (a - b).abs() < SAME)
            {
                self.view.fov = old;
            }
        }
        self
    }

    /// De que olho é a imagem, se a de antes foi `before`: o direito vem logo depois do esquerdo, sem virar, e ao lado dele.
    pub fn eye(&self, before: Option<&Self>) -> Eye {
        let aside = before.map(|b| b.view.pose.inverse() * self.view.pose);
        let right = aside.is_some_and(|a| is_right(&a));
        if right { Eye::Right } else { Eye::Left }
    }
}

fn is_right(aside: &Pose) -> bool {
    let (p, r) = (aside.position, aside.rotation);
    let still = r.w.abs() > 0.999_999;
    still && (0.04..0.09).contains(&p.x) && p.y.abs() < 0.01 && p.z.abs() < 0.01
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Em (`x`, 2, 3), olhando para -Z, com 90 graus para cada lado, de 0,1 a 100 m.
    fn scene(x: f32) -> Scene {
        shaken(x, [0.0; 2])
    }

    fn constants(jitter: [f32; 2]) -> Constants {
        Constants {
            render: [1000, 500],
            display: [2000, 1000],
            frame: 1,
            jitter,
        }
    }

    fn shaken(x: f32, jitter: [f32; 2]) -> Scene {
        let mut words = [0f32; 132];
        let (near, far) = (0.1, 100.0);
        // p = a + b / z, com o perto em 1 e o longe em 0.
        let a = -near / (far - near);
        let b = near * far / (far - near);
        let (dx, dy) = (jitter[0] / 500.0, -jitter[1] / 250.0);
        let mut now = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, -a, -1.0],
            [-x, -2.0, 3.0 * a + b, 3.0],
        ];
        for (i, row) in now.iter_mut().enumerate() {
            words[72 + i * 4..76 + i * 4].copy_from_slice(row);
            row[0] += dx * row[3];
            row[1] += dy * row[3];
            words[i * 4..i * 4 + 4].copy_from_slice(row);
        }
        let inverse = [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 2.0],
            [0.0, 0.0, 1.0, 3.0],
        ];
        for (i, row) in inverse.iter().enumerate() {
            words[28 + i * 4..32 + i * 4].copy_from_slice(row);
        }
        words.map(f32::to_bits)
    }

    #[test]
    fn the_camera_is_found_in_the_constants() {
        let c = Camera::read(&scene(1.0), &constants([0.0; 2])).unwrap();
        assert!(c.view.pose.position.distance(Vec3::new(1.0, 2.0, 3.0)) < 1e-5);
        assert!(c.view.pose.rotation.w.abs() > 0.99999);
        let quarter = std::f32::consts::FRAC_PI_4;
        assert!((c.view.fov.right - quarter).abs() < 1e-5);
        assert!((c.view.fov.down + quarter).abs() < 1e-5);
        assert!((c.near - 0.1).abs() < 1e-4, "{}", c.near);
        assert!((c.far.unwrap() - 100.0).abs() < 1.0, "{:?}", c.far);
        assert!(Camera::read(&[0; 132], &constants([0.0; 2])).is_none());
    }

    #[test]
    fn the_shake_of_each_image_is_taken_out() {
        let still = Camera::read(&scene(1.0), &constants([0.0; 2])).unwrap();
        let jitter = [0.4, -0.3];
        let shaken = Camera::read(&shaken(1.0, jitter), &constants(jitter)).unwrap();
        assert_eq!(shaken.steady(Some(&still)).view.fov, still.view.fov);
        let pairs = (shaken.cameras.now.iter().flatten()).zip(still.cameras.now.iter().flatten());
        assert!(pairs.into_iter().all(|(a, b)| (a - b).abs() < 1e-6));
        // Outra lente continua outra.
        let mut other = still;
        other.view.fov.up += 0.01;
        assert_ne!(other.steady(Some(&still)).view.fov, still.view.fov);
    }

    #[test]
    fn the_right_eye_comes_after_the_left() {
        let at = |x| Camera::read(&scene(x), &constants([0.0; 2])).unwrap();
        let (left, right) = (at(1.0), at(1.064));
        assert_eq!(left.eye(None), Eye::Left);
        assert_eq!(right.eye(Some(&left)), Eye::Right);
        assert_eq!(left.eye(Some(&right)), Eye::Left);
        // Uma imagem só, andando.
        assert_eq!(at(1.02).eye(Some(&left)), Eye::Left);
    }
}

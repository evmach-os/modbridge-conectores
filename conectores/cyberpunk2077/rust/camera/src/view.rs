//! A câmera do jogo em bytes. As contas de cada quadro são do [`mb_vr::camera`]. Nada aqui aloca nem espera.

use mb_vr::camera::{self, Source, Steady};
use mb_vr::coords::EngineAxes;
use mb_vr::hands::WorldView;
use mb_vr::math::{Pose, Quat, Vec3};

/// Unidades da posição do jogo por metro.
const FIXED: f32 = 131_072.0;

/// Eixos do jogo: +X direita, +Z cima, +Y frente, em metros.
pub const fn axes() -> EngineAxes {
    EngineAxes::Z_UP
}

/// Os dados que o jogo passa para montar a câmera: posição (3 inteiros), rotação em +0x10, campo de visão em +0x20
/// e lentes. Só a posição e a rotação mudam.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C, align(16))]
pub struct CameraData {
    pub position: [i32; 3],
    _pad: u32,
    pub rotation: [f32; 4],
    /// Em graus, na vertical.
    pub fov: f32,
    rest: [u8; 0x6C],
}

const _: () = assert!(size_of::<CameraData>() == 0x90);

impl CameraData {
    pub fn from_bytes(b: &[u8; 0x90]) -> Self {
        let word = |at: usize| [b[at], b[at + 1], b[at + 2], b[at + 3]];
        let mut rest = [0; 0x6C];
        rest.copy_from_slice(&b[0x24..]);
        Self {
            position: [0, 4, 8].map(|at| i32::from_le_bytes(word(at))),
            _pad: u32::from_le_bytes(word(12)),
            rotation: [16, 20, 24, 28].map(|at| f32::from_le_bytes(word(at))),
            fov: f32::from_le_bytes(word(32)),
            rest,
        }
    }

    /// A mesma câmera com a cabeça somada. `None` se a rotação do jogo não fizer sentido.
    pub fn with_head(mut self, head: Pose) -> Option<Self> {
        let out = camera::with_head(quat(self.rotation), head, &axes())?;
        let offset = out.offset;
        for (p, d) in self.position.iter_mut().zip([offset.x, offset.y, offset.z]) {
            *p = p.wrapping_add((d * FIXED).round() as i32);
        }
        let q = out.rotation;
        self.rotation = [q.x, q.y, q.z, q.w];
        Some(self)
    }

    /// Tira o balanço da respiração, num quadro novo.
    pub fn steady(&mut self, steady: &mut Steady, source: Source) {
        let height = f64::from(self.position[2]) / f64::from(FIXED);
        let (rotation, height) = steady.step(quat(self.rotation), height, source, &axes());
        self.tilted(rotation, height);
    }

    /// Idem, noutra leitura do mesmo quadro.
    pub fn steady_again(&mut self, steady: &Steady) {
        let height = f64::from(self.position[2]) / f64::from(FIXED);
        let (rotation, height) = steady.again(quat(self.rotation), height, &axes());
        self.tilted(rotation, height);
    }

    fn tilted(&mut self, q: Quat, height: f64) {
        self.rotation = [q.x, q.y, q.z, q.w];
        self.position[2] = (height * f64::from(FIXED)).round() as i32;
    }

    /// Esta câmera, já com `head`, para pôr as mãos no mundo. `aim` é a rotação que ela tinha sem a cabeça.
    pub fn world(&self, aim: [f32; 4], head: Pose) -> WorldView {
        let [x, y, z] = self
            .position
            .map(|v| (f64::from(v) / f64::from(FIXED)) as f32);
        WorldView {
            camera: Pose::new(Vec3::new(x, y, z), quat(self.rotation)),
            aim: quat(aim),
            head,
        }
    }
}

fn quat([x, y, z, w]: [f32; 4]) -> Quat {
    Quat::new(x, y, z, w)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A câmera do jogo virada `yaw` e inclinada `pitch`, em graus.
    fn aimed(yaw: f32, pitch: f32) -> CameraData {
        let right = Vec3::new(1.0, 0.0, 0.0);
        let q = Quat::from_yaw(yaw.to_radians()) * Quat::from_axis_angle(right, pitch.to_radians());
        let q = axes().rotation_to_engine(q);
        let mut d = data();
        d.rotation = [q.x, q.y, q.z, q.w];
        d
    }

    #[test]
    fn the_steady_camera_is_the_same_in_both_readings_and_scenes_are_untouched() {
        let mut steady = Steady::new();
        aimed(0.0, 5.0).steady(&mut steady, Source::Player);
        let (mut a, mut b) = (aimed(0.0, 5.7), aimed(0.0, 5.7));
        a.steady(&mut steady, Source::Player);
        b.steady_again(&steady);
        assert_eq!(a, b);
        let scene = aimed(0.0, 5.3);
        let mut d = scene;
        d.steady(&mut steady, Source::Game);
        assert_eq!((d, steady), (scene, Steady::new()));
    }

    fn data() -> CameraData {
        let mut b = [7u8; 0x90];
        for (i, v) in [-1000 * 131_072, 2000 * 131_072, 30 * 131_072i32]
            .iter()
            .enumerate()
        {
            b[i * 4..][..4].copy_from_slice(&v.to_le_bytes());
        }
        for (i, v) in [0.0, 0.0, 0.0, 1.0, 59.2f32].iter().enumerate() {
            b[16 + i * 4..][..4].copy_from_slice(&v.to_le_bytes());
        }
        CameraData::from_bytes(&b)
    }

    fn meters(d: &CameraData) -> [f64; 3] {
        d.position.map(|p| f64::from(p) / 131_072.0)
    }

    #[test]
    fn so_posicao_e_rotacao_mudam() {
        let head = Pose::new(Vec3::new(0.1, 0.2, -0.3), Quat::from_yaw(0.5));
        let d = data().with_head(head).unwrap();
        for (a, b) in meters(&d).iter().zip([-999.9, 2000.3, 30.2]) {
            assert!((a - b).abs() < 1e-5, "{a} {b}");
        }
        // Virar para a esquerda é girar para +Z, de +Y para -X.
        assert!((d.rotation[2] - 0.25f32.sin()).abs() < 1e-5);
        assert_eq!((d.fov, d.rest), (59.2, data().rest));
        assert_eq!(data().with_head(Pose::IDENTITY).unwrap(), data());
    }

    #[test]
    fn longe_demais_para_no_limite_e_lixo_e_recusado() {
        let head = |x| Pose::new(Vec3::new(x, 0.0, 0.0), Quat::IDENTITY);
        let d = data().with_head(head(9.0)).unwrap();
        assert!((meters(&d)[0] + 998.5).abs() < 1e-4);
        assert_eq!(data().with_head(head(f32::NAN)), None);
        let mut bad = data();
        bad.rotation = [0.0; 4];
        assert_eq!(bad.with_head(head(0.1)), None);
        bad.rotation[0] = f32::NAN;
        assert_eq!(bad.with_head(head(0.1)), None);
    }
}

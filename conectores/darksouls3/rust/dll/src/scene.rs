//! A câmera e quem está perto dela, para os quadros gerados. Lido na thread do jogo, uma vez por quadro.

use mb_d3d11::feed::{Body, Scene};
use mb_loader::memory::{Memory, ProcessMemory, f32_at};
use mb_vr::math::{Fov, Pose, Quat, Vec3};

use crate::{objects, world};

/// Direita, cima, frente e lugar, de 16 em 16 bytes; depois as lentes.
pub const CAMERA_AXES: usize = 0x10;
pub const CAMERA_LENS: usize = 0x50;
pub const CAMERA_SIZE: usize = 0x60;
/// Quem está mais longe que isto ocupa poucos pontos na tela.
const NEAR_M: f32 = 30.0;
/// O tamanho de uma pessoa, com a arma.
const MIDDLE_M: f32 = 1.0;
const RADIUS_M: f32 = 2.0;
/// Do meio até logo acima da cabeça.
pub const HEAD_M: f32 = 0.85;

/// Do jogo (a frente é +Z) para os nossos eixos (a frente é -Z).
pub fn flipped([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(x, y, -z)
}

pub fn camera(block: &[u8]) -> Option<Scene> {
    let row = |i: usize| -> Option<[f32; 3]> {
        let at = |k: usize| f32_at(block, CAMERA_AXES + i * 16 + k * 4);
        Some([at(0)?, at(1)?, at(2)?])
    };
    let lens = |i: usize| f32_at(block, CAMERA_LENS + i * 4);
    let (right, up, ahead, at) = (row(0)?, row(1)?, row(2)?, row(3)?);
    let (tall, aspect, near, far) = (lens(0)?, lens(1)?, lens(2)?, lens(3)?);
    let sane = (0.05..3.0).contains(&tall) && (0.2..10.0).contains(&aspect) && near > 0.0;
    if !sane || far <= near || !flipped(at).is_finite() {
        return None;
    }
    let up_to = tall / 2.0;
    let side = (up_to.tan() * aspect).atan();
    Some(Scene {
        camera: Pose::new(
            flipped(at),
            Quat::from_axes(flipped(right), flipped(up), flipped(ahead) * -1.0),
        ),
        fov: Fov {
            left: -side,
            right: side,
            up: up_to,
            down: -up_to,
        },
        near,
        far: Some(far),
        reversed: false,
        bodies: Vec::new(),
        shot: None,
    })
}

/// `None` = no menu ou carregando.
pub fn look() -> Option<Scene> {
    let m = &ProcessMemory;
    let field = objects::get(objects::FIELD)?;
    let world = objects::get(objects::WORLD)?;
    let block = m.block(crate::fallen::camera(m, field)?, CAMERA_SIZE)?;
    let mut scene = camera(&block)?;
    scene.shot = crate::vr::shot(&block, scene.fov);
    let beings = world::read(m, world);
    // Sem ninguém, a partida ainda não começou.
    beings.first()?;
    scene.bodies = beings
        .iter()
        .map(|b| {
            let at = flipped(b.position);
            Body {
                id: b.handle.into(),
                pose: Pose::new(at, Quat::from_yaw(-b.yaw)),
                middle: at + Vec3::UP * MIDDLE_M,
                radius: RADIUS_M,
            }
        })
        // Os amigos ficam, de longe também: a vida deles pode ir em cima da cabeça.
        .filter(|b| {
            let near = b.middle.distance(scene.camera.position) < NEAR_M;
            near || world::is_made(b.id as u32)
        })
        .collect();
    Some(scene)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_looks_where_the_game_says() {
        let mut block = vec![0; CAMERA_SIZE];
        let rows = [
            // Virada para +X do jogo: a direita é -Z.
            [0.0, 0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [10.0, 2.0, 5.0, 1.0],
            [0.75, 1.778, 0.08, 10_000.0],
        ];
        for (i, v) in rows.as_flattened().iter().enumerate() {
            block[CAMERA_AXES + i * 4..][..4].copy_from_slice(&f32::to_le_bytes(*v));
        }
        let s = camera(&block).unwrap();
        assert_eq!(s.camera.position, Vec3::new(10.0, 2.0, -5.0));
        assert!(
            s.camera
                .rotation
                .rotate(Vec3::FORWARD)
                .distance(Vec3::RIGHT)
                < 1e-5
        );
        let right = s.camera.rotation.rotate(Vec3::RIGHT);
        assert!(right.distance(Vec3::new(0.0, 0.0, 1.0)) < 1e-5, "{right:?}");
        assert!((s.fov.up - 0.375).abs() < 1e-6 && s.fov.right > s.fov.up);
        assert!(camera(&[0; CAMERA_SIZE]).is_none());
    }
}

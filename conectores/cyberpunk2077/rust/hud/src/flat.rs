//! O bloco de constantes com que o jogo desenha o HUD. Onde o painel fica para cada olho é conta do [`mb_vr::hud`].

pub use mb_vr::hud::*;

/// O bloco de constantes que a câmera plana do jogo manda para a placa, em números de 4 bytes.
pub type Block = [f32; BLOCK_BYTES / 4];
pub const BLOCK_BYTES: usize = 0x360;
/// O olho, inteiro, dentro do bloco.
const EYE: usize = 0x354 / 4;

/// Monta o bloco como `0x3487940` faz para uma tela de `width` x `height` pontos, com `map` depois da matriz.
/// O ponto (0, 0) é o canto de cima. `eye`: 1 = esquerdo, 2 = direito.
pub fn block(width: u32, height: u32, eye: u8, map: &Map) -> Block {
    let (w, h) = (width as f32, height as f32);
    let ([sx, sy], [ox, oy]) = (map.scale, map.offset);
    #[rustfmt::skip]
    let canvas = [
        2.0 / w * sx, 0.0, 0.0, ox - sx,
        0.0, -2.0 / h * sy, 0.0, oy + sy,
        0.0, 0.0, 1.0, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ];
    const X: [f32; 4] = [1.0, 0.0, 0.0, 0.0];
    const Y: [f32; 4] = [0.0, 1.0, 0.0, 0.0];
    const Z: [f32; 4] = [0.0, 0.0, 1.0, 0.0];
    const W: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    let mut out = [0.0; BLOCK_BYTES / 4];
    for at in [0x00, 0x80, 0xC0, 0x100, 0x1C0] {
        out[at / 4..at / 4 + 16].copy_from_slice(&canvas);
    }
    for (at, row) in [
        (0x40, X),
        (0x50, Y),
        (0x60, Z),
        (0x70, W),
        (0x140, X),
        (0x150, Y),
        (0x160, Z),
        (0x170, W),
        (0x180, X),
        (0x190, Y),
        (0x1A0, Z),
        (0x1B0, W),
        (0x200, X),
        (0x210, Y),
        (0x220, Z),
        (0x230, W),
        (0x240, W),
        (0x270, W),
        (0x280, X),
        (0x290, Z),
        (0x2A0, Y),
        (0x2B0, W),
        (0x2F0, [w, h, 0.0, 1.0]),
        (0x300, X),
        (0x320, W),
    ] {
        out[at / 4..at / 4 + 4].copy_from_slice(&row);
    }
    out[EYE] = f32::from_bits(u32::from(eye));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_vr::lens::Eyes;
    use mb_vr::math::{Fov, Pose, Quat, Vec3};

    fn quest() -> Eyes {
        let eye = |x: f32, left: f32, right: f32| {
            let fov = Fov {
                left: left.to_radians(),
                right: right.to_radians(),
                up: 44f32.to_radians(),
                down: -55f32.to_radians(),
            };
            (Pose::new(Vec3::new(x, 0.0, 0.0), Quat::from_yaw(0.0)), fov)
        };
        Eyes::new([eye(-0.032, -54.0, 40.0), eye(0.032, -40.0, 54.0)]).unwrap()
    }

    /// Tangentes com que um olho vê um ponto da tela, pela matriz que vai no bloco.
    fn seen(eyes: &Eyes, eye: usize, b: &Block, x: f32, y: f32) -> [f32; 2] {
        let clip = [0, 4].map(|r| x * b[r] + y * b[r + 1] + b[r + 3]);
        let f = eyes.rendered()[eye];
        let at = |v: f32, a: f32, b: f32| a.tan() + (v + 1.0) / 2.0 * (b.tan() - a.tan());
        [at(clip[0], f.left, f.right), at(clip[1], f.down, f.up)]
    }

    const SAME: Map = Map {
        scale: [1.0; 2],
        offset: [0.0; 2],
    };

    #[test]
    fn os_dois_olhos_apontam_para_o_mesmo_lugar_a_dois_metros() {
        let eyes = quest();
        let panel = Panel::new(16.0 / 9.0);
        let maps = maps(&eyes, &panel);
        for (px, py) in [
            (0.0, 0.0),
            (1280.0, 720.0),
            (2560.0, 1440.0),
            (400.0, 1200.0),
        ] {
            // Onde o ponto está de verdade, no painel.
            let x = (px / 2560.0 - 0.5) * panel.width;
            let y = -(py / 1440.0 - 0.5) * panel.width / panel.aspect;
            for (i, side) in [-0.032, 0.032].into_iter().enumerate() {
                let t = seen(&eyes, i, &block(2560, 1440, 1, &maps[i]), px, py);
                assert!((t[0] - (x - side) / panel.distance).abs() < 1e-4, "{t:?}");
                assert!((t[1] - y / panel.distance).abs() < 1e-4, "{t:?}");
            }
        }
        // Sem o mapa, o mesmo ponto diverge uns 14°.
        let [a, b] = [0, 1].map(|i| {
            seen(&eyes, i, &block(2560, 1440, 1, &SAME), 1280.0, 720.0)[0]
                .atan()
                .to_degrees()
        });
        assert!((b - a).abs() > 12.0, "{a} {b}");
    }

    #[test]
    fn marcador_fica_na_direcao_do_ponto_do_mundo() {
        let eyes = quest();
        let panel = Panel::new(16.0 / 9.0);
        let world = world_map(&eyes, &panel);
        let maps = maps(&eyes, &panel);
        let c = eyes.centre;
        let y = (c.fov.to_radians() / 2.0).tan();
        for t in [[0.0f32, 0.0], [0.3, -0.2], [-0.5, 0.35]] {
            // O que o jogo calcula para um ponto nesta direção.
            let game = [t[0] / (y * c.aspect) + c.shift_x, t[1] / y + c.shift_y];
            let at = world.apply(game);
            let back = world.undo(at);
            assert!((back[0] - game[0]).abs() < 1e-5 && (back[1] - game[1]).abs() < 1e-5);
            let (px, py) = ((at[0] + 1.0) * 1280.0, (1.0 - at[1]) * 720.0);
            let [a, b] = [0, 1].map(|i| seen(&eyes, i, &block(2560, 1440, 1, &maps[i]), px, py));
            // O meio dos dois olhos aponta para o ponto; cada um erra só o que falta para a distância do painel.
            assert!(((a[0] + b[0]) / 2.0 - t[0]).abs() < 1e-4, "{a:?} {b:?}");
            assert!((a[1] - t[1]).abs() < 1e-4);
            assert!((a[0] - b[0] - eyes.separation / panel.distance).abs() < 1e-4);
        }
    }

    #[test]
    fn marcador_fica_na_distancia_do_ponto() {
        let eyes = quest();
        let panel = Panel::new(16.0 / 9.0);
        let depth = Depth::of(&eyes, &panel);
        let lens = |w: &mb_vr::lens::Window, t: f32| {
            t / ((w.fov.to_radians() / 2.0).tan() * w.aspect) + w.shift_x
        };
        for (t, metres) in [(0.0f32, 2.0f32), (0.2, 10.0), (-0.3, 500.0), (0.1, 0.8)] {
            for (i, side) in [0.032f32, -0.032].into_iter().enumerate() {
                let got =
                    depth[i].shift(lens(&eyes.centre, t), lens(&eyes.eye[i], t + side / metres));
                let f = eyes.rendered()[i];
                let expected = side * (1.0 / metres - 1.0 / panel.distance) * 2.0
                    / (f.right.tan() - f.left.tan());
                assert!((got - expected).abs() < 1e-4, "{got} {expected}");
            }
        }
        // Um ponto atrás da câmera sai na borda, com qualquer número: o marcador não foge.
        assert!(depth[0].shift(1.0, -1.0).abs() < 0.1);
        assert!(depth[0].shift(-1.0, 1.0).abs() < 0.1);
    }

    #[test]
    fn sem_mapa_o_bloco_e_o_do_jogo() {
        let b = block(2560, 1440, 2, &SAME);
        assert_eq!(b[..4], [2.0 / 2560.0, 0.0, 0.0, -1.0]);
        assert_eq!(b[4..8], [0.0, -2.0 / 1440.0, 0.0, 1.0]);
        assert_eq!(b[EYE].to_bits(), 2);
        assert_eq!(b[0x2F0 / 4..0x300 / 4], [2560.0, 1440.0, 0.0, 1.0]);
    }
}

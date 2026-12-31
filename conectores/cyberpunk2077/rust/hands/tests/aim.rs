//! O raio do disparo de um "jogo" de mentira, com a troca de verdade na tabela dele.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::sync::Mutex;

use mb_cyberpunk_hands::aim::name;
use mb_cyberpunk_hands::aim_hook::{install, summary, turn_off, turn_on};
use mb_cyberpunk_hands::layout::{LAYOUTS, Layout, SHOOT_SLOT};
use mb_vr::InputState;
use mb_vr::hands::{HANDS, WORLD, WorldView};
use mb_vr::math::{Pose, Quat, Vec3};

/// O que a função do raio leu.
static SEEN: Mutex<[[f32; 4]; 2]> = Mutex::new([[0.0; 4]; 2]);

struct Effect {
    words: [u64; 10],
}

extern "system-unwind" fn real_shoot(_: *mut u8, effect: *mut u8, _: *mut u8) -> u8 {
    // SAFETY: o efeito do teste, com os vetores que `Game::shoot` guardou no começo dele.
    let vectors = unsafe { effect.cast::<[*const [f32; 4]; 2]>().read() };
    // SAFETY: idem.
    *SEEN.lock().unwrap() = vectors.map(|v| unsafe { *v });
    2
}

struct Game {
    table: Vec<u64>,
}

impl Game {
    fn new() -> Self {
        let mut table = vec![0; SHOOT_SLOT / 8 + 1];
        table[SHOOT_SLOT / 8] = real_shoot as *const () as u64;
        Self { table }
    }

    /// Um tiro do meio da tela, duas vezes pelo mesmo quadro de dados.
    fn shoot(&self, mine: bool, twice: bool) -> [[f32; 4]; 2] {
        let mut position = [10.0f32, 20.0, 3.0, 1.0];
        let mut forward = [0.0f32, 1.0, 0.0, 0.0];
        let names = [
            "playerOwnedWeapon",
            "weaponItemRecord",
            "position",
            "forward",
        ]
        .map(name);
        let (p, f) = (&raw mut position, &raw mut forward);
        let values: [[u64; 3]; 4] = [
            [0x101, mine.into(), 0],
            [0x201, 1, 0],
            [0x300, p.expose_provenance() as u64, 0],
            [0x300, f.expose_provenance() as u64, 0],
        ];
        let mut board = [0u64; 12];
        board[9] = names.as_ptr().expose_provenance() as u64;
        board[10] = 4 << 32;
        board[11] = values.as_ptr().expose_provenance() as u64;
        let mut effect = Effect { words: [0; 10] };
        effect.words[0] = p.expose_provenance() as u64;
        effect.words[1] = f.expose_provenance() as u64;
        effect.words[9] = board.as_ptr().expose_provenance() as u64;
        // SAFETY: a posição tem `real_shoot` ou a troca, com a mesma assinatura.
        let run: extern "system-unwind" fn(*mut u8, *mut u8, *mut u8) -> u8 =
            unsafe { std::mem::transmute(std::ptr::read_volatile(&self.table[SHOOT_SLOT / 8])) };
        for _ in 0..1 + usize::from(twice) {
            assert_eq!(
                run(
                    std::ptr::null_mut(),
                    (&raw mut effect).cast(),
                    std::ptr::null_mut()
                ),
                2
            );
        }
        *SEEN.lock().unwrap()
    }
}

#[test]
fn the_shot_leaves_the_right_hand() {
    assert!(turn_on().unwrap_err().contains("versão desconhecida"));
    let game = Game::new();
    let base = game.table.as_ptr().expose_provenance() as u64;
    let layout: &'static Layout = Box::leak(Box::new(Layout {
        vt_ray: 0,
        ..LAYOUTS[0].clone()
    }));
    let raw = [[10.0, 20.0, 3.0, 1.0], [0.0, 1.0, 0.0, 0.0]];
    // SAFETY: a tabela do teste vive até o fim dele, e `turn_off` a devolve antes.
    unsafe { install(base, layout) }.unwrap();
    assert_eq!(game.shoot(true, false), raw, "sem headset");

    // A cabeça olha para cima; a mão, 90° para a esquerda.
    let publish = || {
        let head = Pose::new(Vec3::ZERO, Quat::from_axis_angle(Vec3::RIGHT, 0.5));
        WORLD.publish(Some(WorldView {
            camera: Pose::new(
                Vec3::new(10.0, 20.0, 3.0),
                Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), 0.5),
            ),
            aim: Quat::IDENTITY,
            head,
        }));
        let mut input = InputState::default();
        input.hands[1].aim = Some(Pose::new(
            Vec3::new(0.2, -0.3, -0.4),
            Quat::from_yaw(std::f32::consts::FRAC_PI_2),
        ));
        HANDS.publish(Some(input));
    };
    publish();
    assert_eq!(game.shoot(false, false), raw, "tiro de outra pessoa");
    for twice in [false, true] {
        publish();
        let [position, forward] = game.shoot(true, twice);
        let close = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
        assert!(close(position, [10.2, 20.4, 2.7, 1.0]), "{position:?}");
        assert!(close(forward, [-1.0, 0.0, 0.0, 0.0]), "{forward:?}");
    }
    assert!(
        summary().contains("3 tiros do jogador, 2 pela mão (o último virou 90.0°)"),
        "{}",
        summary()
    );
    turn_off().unwrap();
    publish();
    assert_eq!(game.shoot(true, false), raw);
}

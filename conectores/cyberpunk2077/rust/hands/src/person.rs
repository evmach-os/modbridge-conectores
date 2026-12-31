//! O corpo de V: os nomes que só este jogo usa e as medidas dele.

use mb_vr_hands::skeleton::{Own, name};
use mb_vr_hands::torso::Room;

pub const OWN: Own = Own {
    camera: name("Torso_fppCamera_Aim_JNT"),
    held: [name("WeaponLeft"), name("WeaponRight")],
};

/// Medido no jogo, dos olhos à base do pescoço: 19 cm para trás em pé, 7 num carro, 8 com alguém no ombro e 5 ao pegar a pessoa.
/// Com 19, do meio dos olhos ao decote são 22 cm; com 26, uns 26, como num corpo de verdade.
pub const ROOM: Room = Room {
    behind: 0.26,
    below: 0.11,
    slack: 0.05,
};

/// Num banco o encosto está logo atrás: com 26 cm ele corta o peito, e com 19 o buraco do pescoço já não se via em pé.
pub const SEATED: Room = Room {
    behind: 0.20,
    slack: f32::INFINITY,
    ..ROOM
};

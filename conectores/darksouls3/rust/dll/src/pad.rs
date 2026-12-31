//! O controle do jogo: o de verdade, com o que um script pediu por cima. É assim que ele anda, rola e ataca sem teclado nem mouse.

use std::time::{Duration, Instant};

use mb_loader::pad::{Game, Gamepad, Presses, hook, stick};

use crate::camera;

pub const JUMP: u16 = 0x2000; // B: rola ou recua; correndo, pula
pub const RUN: u16 = 0x2000;
pub const ATTACK: u16 = 0x0200; // RB
pub const BLOCK: u16 = 0x0100; // LB
pub const USE: u16 = 0x4000; // X
/// Troca a arma da mão esquerda e a da direita.
pub const NEXT: [u16; 2] = [0x0004, 0x0008];

/// O jogo lê a cada quadro: um toque dura alguns.
pub const TAP: Duration = Duration::from_millis(100);

static PRESSES: Presses = Presses::new();

/// Aperta por `time`. Andar de novo troca o movimento anterior.
pub fn press(buttons: u16, sticks: Option<[f32; 4]>, time: Duration) {
    PRESSES.press(Instant::now(), buttons, sticks, time);
}

pub fn release() {
    PRESSES.release();
    camera::stop();
}

struct Controller;

impl Game for Controller {
    fn pad(&self, real: Option<Gamepad>) -> Option<Gamepad> {
        let mut pad = real.unwrap_or_default();
        crate::fallen::pad(pad.buttons, pad.right);
        let pressed = PRESSES.over(Instant::now(), &mut pad);
        if cfg!(debug_assertions) {
            triggers(&mut pad);
        }
        let look = camera::stick();
        if let Some(look) = look {
            pad.right = stick(look);
        }
        (pressed || look.is_some() || cfg!(debug_assertions)).then_some(pad)
    }
}

/// Nos testes, dois botões que o controle não tem valem os gatilhos.
fn triggers(pad: &mut Gamepad) {
    if pad.buttons & 0x0400 != 0 {
        pad.left_trigger = u8::MAX;
    }
    if pad.buttons & 0x0800 != 0 {
        pad.right_trigger = u8::MAX;
    }
    pad.buttons &= !0x0C00;
}

pub fn start() -> Result<(), String> {
    hook::read("XINPUT1_3.dll", hook::GET_STATE, &Controller)
}

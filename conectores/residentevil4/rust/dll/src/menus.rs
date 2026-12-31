//! A maleta e o mercador pelo mouse. O jogo já navega pelo WASD e pelas setas e confirma com o botão esquerdo; nas listas (opções) ele
//! tem até ponteiro. Na maleta, não: aqui o movimento do mouse anda de item em item, e o botão direito volta.

use std::sync::{Mutex, PoisonError};

use mb_loader::memory::{Memory, ProcessMemory, module_base};
use mb_third_person::menu::Steps;

use crate::places::{self, menu};

/// Um quadro do jogo.
const DT: f32 = 1.0 / 60.0;
/// Em [`places::SCREEN`]: o mapa, que se arrasta com o direcional e não anda de item em item.
const MAP: u32 = 2;

struct Mouse {
    /// O botão direito no quadro anterior; quem abriu a maleta mirando não a fecha antes de soltar.
    right: Option<bool>,
    steps: Steps,
}

static MOUSE: Mutex<Mouse> = Mutex::new(Mouse {
    right: None,
    steps: Steps::new(),
});

/// As teclas de menu que o mouse aperta neste quadro.
fn pressed(mouse: &mut Mouse, right: bool, moved: [i32; 2], speed: f32) -> u64 {
    let back = mouse.right.replace(right) == Some(false) && right;
    let [x, y] = mouse.steps.take(moved, speed, DT);
    [
        (back, menu::BACK),
        (x < 0, menu::LEFT),
        (x > 0, menu::RIGHT),
        (y < 0, menu::UP),
        (y > 0, menu::DOWN),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .fold(0, |all, (_, key)| all | key)
}

/// Depois de o jogo juntar as ações, fora da partida: o que o mouse andou e a velocidade escolhida pela pessoa.
pub fn keys(moved: [i32; 2], speed: f32) {
    let mut mouse = MOUSE.lock().unwrap_or_else(PoisonError::into_inner);
    let screen = ProcessMemory
        .u32(module_base() + places::SCREEN)
        .unwrap_or_default();
    if screen == 0 {
        mouse.right = None;
        mouse.steps = Steps::new();
        return;
    }
    let moved = if screen & MAP != 0 { [0; 2] } else { moved };
    let bits = pressed(&mut mouse, mb_dinput::right(), moved, speed);
    if bits == 0 {
        return;
    }
    for place in [
        places::HELD,
        places::PRESSED,
        places::REPEATED,
        places::TAPPED,
    ] {
        let at = module_base() + place;
        for (at, part) in [(at, bits as u32), (at + 4, (bits >> 32) as u32)] {
            if part != 0
                && let Some(now) = ProcessMemory.u32(at)
            {
                ProcessMemory.write(at, &(now | part).to_ne_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_right_button_goes_back_once_and_only_after_being_released() {
        let mut mouse = Mouse {
            right: None,
            steps: Steps::new(),
        };
        let mut press = |right| pressed(&mut mouse, right, [0; 2], 1.0);
        assert_eq!([press(true), press(true)], [0, 0]);
        assert_eq!([press(false), press(true), press(true)], [0, menu::BACK, 0]);
    }

    #[test]
    fn moving_the_mouse_walks_through_the_items() {
        let mut mouse = Mouse {
            right: None,
            steps: Steps::new(),
        };
        let all: Vec<_> = (0..10)
            .map(|_| pressed(&mut mouse, false, [0, 12], 1.0))
            .filter(|k| *k != 0)
            .collect();
        assert_eq!(all, [menu::DOWN]);
    }
}

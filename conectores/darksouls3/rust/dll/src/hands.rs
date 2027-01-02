//! Os controles do headset no lugar do controle do jogo. Os dedos que mais trabalham fazem o que mais se usa na luta: o gatilho direito
//! golpeia e o esquerdo defende; os laterais são o golpe forte e a habilidade (ou aparar). Em VR, andar para a frente é andar para onde a
//! pessoa olha, também com um controle comum.

use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use mb_loader::pad::{Gamepad, button, merge};
use mb_vr::coords::EngineAxes;
use mb_vr::hands::{HANDS, RUMBLE};
use mb_vr::head::SLOT;
use mb_vr::math::{Pose, Quat};
use mb_vr::runtime::InputState;
use mb_vr_hands::pad::{Keys, Mapper, Requests};
use mb_vr_hands::walk::Walk;

use crate::{carry, screen, swings, vr};

const KEYS: Keys = Keys {
    both_sticks: 0,
    menu_and_stick: 0,
    uses: [0; 2],
    stick_picks: 0,
};
/// O analógico direito para cima ou para baixo, e de volta perto do meio.
const PICKS: u16 = 23_000;
const RESTS: u16 = 12_000;

static REQUESTS: Requests = Requests::new();
static MINE: Mutex<Mine> = Mutex::new(Mine::new());

struct Mine {
    mapper: Mapper,
    walk: Walk,
    /// O lado do direcional que cada analógico aperta agora; 0 = nenhum.
    picked: [u16; 2],
}

impl Mine {
    const fn new() -> Self {
        Self {
            mapper: Mapper::new(KEYS),
            walk: Walk::new(),
            picked: [0; 2],
        }
    }

    /// Os controles do headset como um controle comum. `menu` = há um aberto: neste jogo só o direcional anda nele.
    fn buttons(
        &mut self,
        now: Instant,
        head: Option<Pose>,
        mut input: InputState,
        menu: bool,
    ) -> Gamepad {
        for hand in &mut input.hands {
            std::mem::swap(&mut hand.trigger, &mut hand.squeeze);
        }
        let mut pad = self.mapper.step(now, head, &input, &REQUESTS);
        // Quem olha para cima e para baixo é a cabeça: para o analógico sobra trocar o feitiço e o item.
        let up = std::mem::take(&mut pad.right[1]);
        self.picked[1] = side(self.picked[1], [0, up]);
        let walks = if menu {
            std::mem::take(&mut pad.left)
        } else {
            [0; 2]
        };
        self.picked[0] = side(self.picked[0], walks);
        pad.buttons |= self.picked[0] | self.picked[1];
        pad
    }

    /// O analógico de andar, a partir de para onde a cabeça aponta. A vista da cabeça já conta do rumo da câmera do jogo.
    fn walked(&mut self, head: Quat, stick: [i16; 2]) -> [i16; 2] {
        (self.walk).step(&EngineAxes::OPENXR, Quat::IDENTITY, head, stick)
    }
}

/// O lado do direcional para onde o analógico aponta. `last` = o de agora, que vale até ele voltar para perto do meio.
fn side(last: u16, [x, y]: [i16; 2]) -> u16 {
    let far = x.unsigned_abs().max(y.unsigned_abs());
    if far < RESTS {
        return 0;
    }
    if far < PICKS {
        return last;
    }
    match (x.unsigned_abs() > y.unsigned_abs(), x > 0, y > 0) {
        (true, true, _) => button::RIGHT,
        (true, false, _) => button::LEFT,
        (false, _, true) => button::UP,
        (false, _, false) => button::DOWN,
    }
}

/// O headset está na cabeça, com os controles?
pub fn present() -> bool {
    HANDS.read().is_some()
}

/// O controle de verdade junto com o do headset. `None` = vale só o de verdade, sem mudança.
pub fn joined(real: Option<Gamepad>) -> Option<Gamepad> {
    let input = HANDS.read();
    let walks = vr::in_the_eyes();
    if input.is_none() && !walks {
        return None;
    }
    let mut mine = MINE.lock().unwrap_or_else(PoisonError::into_inner);
    let head = SLOT.read();
    let mut pad = real.unwrap_or_default();
    if let Some(input) = input {
        let now = Instant::now();
        let input = carry::quieted(input);
        let mut ours = mine.buttons(now, head, input, screen::has_menu());
        swings::add(now, head, &input, &mut ours);
        pad = merge(pad, ours);
    } else {
        mine.mapper = Mapper::new(KEYS);
        mine.picked = [0; 2];
    }
    if let Some(head) = head.filter(|_| walks) {
        pad.left = mine.walked(head.rotation, pad.left);
    }
    Some(pad)
}

/// A vibração do jogo: o motor grave é o tranco, nas duas mãos; o agudo, na da arma.
pub fn shake([low, high]: [f32; 2]) {
    RUMBLE.set([low, low.max(high)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_fingers_strike_and_guard() {
        let (mut mine, now) = (Mine::new(), Instant::now());
        let mut input = InputState::default();
        input.hands[0].trigger = 1.0;
        input.hands[1].trigger = 1.0;
        let pad = mine.buttons(now, None, input, false);
        assert_eq!(pad.buttons, button::LB | button::RB);
        assert_eq!((pad.left_trigger, pad.right_trigger), (0, 0));
        input.hands[0].trigger = 0.0;
        input.hands[1].trigger = 0.0;
        input.hands[1].squeeze = 1.0;
        let pad = mine.buttons(now, None, input, false);
        assert_eq!((pad.buttons, pad.right_trigger), (0, 255));
    }

    #[test]
    fn the_right_stick_up_and_down_picks_and_never_tilts() {
        let (mut mine, now) = (Mine::new(), Instant::now());
        let mut at = |y| {
            let mut input = InputState::default();
            input.hands[1].stick = [0.0, y];
            let pad = mine.buttons(now, None, input, false);
            assert_eq!(pad.right, [0, 0]);
            pad.buttons
        };
        assert_eq!(at(0.5), 0);
        assert_eq!(at(0.9), button::UP);
        assert_eq!(at(0.5), button::UP, "ainda segurado");
        assert_eq!(at(0.1), 0);
        assert_eq!(at(-0.9), button::DOWN);
    }

    #[test]
    fn in_a_menu_the_left_stick_is_the_directional() {
        let (mut mine, now) = (Mine::new(), Instant::now());
        let mut at = |stick, menu| {
            let mut input = InputState::default();
            input.hands[0].stick = stick;
            let pad = mine.buttons(now, None, input, menu);
            (pad.buttons, pad.left != [0, 0])
        };
        assert_eq!(at([0.9, 0.3], false), (0, true), "no mundo, anda");
        assert_eq!(at([0.9, 0.3], true), (button::RIGHT, false));
        assert_eq!(at([0.5, 0.0], true), (button::RIGHT, false));
        assert_eq!(at([0.0, 0.0], true), (0, false));
        assert_eq!(at([0.0, -1.0], true), (button::DOWN, false));
    }

    #[test]
    fn ahead_is_where_the_head_looks() {
        let left = Quat::from_yaw(std::f32::consts::FRAC_PI_2);
        assert_eq!(Mine::new().walked(left, [0, 20_000]), [-20_000, 0]);
        assert_eq!(Mine::new().walked(Quat::IDENTITY, [0, 20_000]), [0, 20_000]);
    }
}

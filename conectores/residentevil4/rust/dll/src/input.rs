//! O que a pessoa quer, do teclado, do mouse e do controle, sem depender do tipo de controle escolhido no jogo.
//!
//! No controle: LT mira, RT atira, A usa, X recarrega, B corre, LB golpeia com a faca, RB chama Ashley, Y abre a maleta, Back o mapa,
//! e o direcional troca de arma. No teclado, as teclas do jogo seguem (as do `input.ini`), e aqui entram as que ele não tem.

use std::sync::OnceLock;

use mb_loader::pad::Gamepad;
use mb_third_person::quick::Wish;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MBUTTON, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::places::held;
use crate::weapons::Pick;

/// Os botões do XInput.
mod button {
    pub const UP: u16 = 0x1;
    pub const DOWN: u16 = 0x2;
    pub const LEFT: u16 = 0x4;
    pub const RIGHT: u16 = 0x8;
    pub const BACK: u16 = 0x20;
    pub const R3: u16 = 0x80;
    pub const LB: u16 = 0x100;
    pub const RB: u16 = 0x200;
    pub const A: u16 = 0x1000;
    pub const B: u16 = 0x2000;
    pub const X: u16 = 0x4000;
    pub const Y: u16 = 0x8000;
    /// Os que viram outra coisa durante a partida; os outros passam como estão.
    pub const OURS: u16 = UP | DOWN | LEFT | RIGHT | BACK | R3 | LB | RB | A | B | X | Y;
}

/// Um gatilho apertado.
const PULL: u8 = 40;

/// O que o controle pede agora.
#[derive(Debug, Clone, Copy, Default)]
pub struct Buttons {
    /// Os que a partida pegou: só voltam ao jogo depois de soltos, para um botão que abriu um menu não apertar outra coisa nele.
    taken: u16,
    pulled: [bool; 2],
    before: u16,
}

impl Buttons {
    pub const fn new() -> Self {
        Self {
            taken: 0,
            pulled: [false; 2],
            before: 0,
        }
    }

    /// Tira do controle o que é nosso. `ours` diz se a partida está nas mãos da pessoa.
    pub fn take(&mut self, pad: &mut Gamepad, ours: bool) {
        self.taken &= pad.buttons;
        for (pulled, trigger) in self
            .pulled
            .iter_mut()
            .zip([pad.left_trigger, pad.right_trigger])
        {
            *pulled &= trigger > PULL;
            *pulled |= ours && trigger > PULL;
        }
        if ours {
            self.taken |= pad.buttons & button::OURS & !self.before;
        }
        self.before = pad.buttons;
        pad.buttons &= !self.taken;
        let triggers = [&mut pad.left_trigger, &mut pad.right_trigger];
        for (trigger, pulled) in triggers.into_iter().zip(self.pulled) {
            if pulled {
                *trigger = 0;
            }
        }
    }
}

/// O que se pede ao mod neste quadro.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Asked {
    pub wish: Wish,
    /// As ações do jogo que o controle aperta, em bits de [`held`].
    pub keys: u32,
    pub run: bool,
    /// Estes contam só na hora em que são apertados.
    pub pick: Option<Pick>,
    pub side: bool,
    pub dodge: bool,
    /// O Espaço do desvio está apertado.
    pub space: bool,
}

/// Do quadro anterior, para achar o que acabou de ser apertado.
#[derive(Debug, Clone, Copy, Default)]
pub struct Before {
    keys: u32,
    buttons: u16,
}

impl Before {
    pub const fn new() -> Self {
        Self {
            keys: 0,
            buttons: 0,
        }
    }

    /// `game` são as ações que o jogo já juntou; `extra`, uma tecla das provas.
    pub fn read(&mut self, buttons: &Buttons, game: u32, wheel: i32, extra: u16) -> Asked {
        let keys = keyboard(extra);
        let new = keys & !self.keys;
        self.keys = keys;
        let on = buttons.taken;
        let pressed = on & !self.buttons;
        self.buttons = on;
        let b = |which: u16| on & which != 0;
        let g = |which: u32| game & which != 0;
        let mut out = Asked {
            wish: Wish {
                aim: buttons.pulled[0] || g(held::AIM),
                fire: buttons.pulled[1] || g(held::FIRE),
                knife: b(button::LB) || keys & key::KNIFE != 0,
                reload: b(button::X) || g(held::RELOAD),
            },
            run: b(button::B),
            dodge: new & key::DODGE != 0,
            space: keys & key::DODGE != 0 && dodges_with_space(),
            side: pressed & button::R3 != 0 || new & key::SIDE != 0,
            ..Asked::default()
        };
        for (button, keys) in [
            (button::A, held::USE),
            (button::RB, held::ASHLEY),
            (button::Y, held::BAG),
            (button::BACK, held::MAP),
        ] {
            if b(button) {
                out.keys |= keys;
            }
        }
        let slot = (0..5).find(|i| new & (key::FIRST << i) != 0);
        out.pick = if let Some(slot) = slot {
            Some(Pick::Slot(slot))
        } else if new & key::GRENADE != 0 || pressed & button::LEFT != 0 {
            Some(Pick::Grenade)
        } else if new & key::LAST != 0 {
            Some(Pick::Last)
        } else if pressed & button::UP != 0 {
            Some(Pick::Slot(0))
        } else if pressed & button::RIGHT != 0 {
            Some(Pick::Slot(1))
        } else if pressed & button::DOWN != 0 {
            Some(Pick::Turn(false))
        } else if wheel != 0 {
            Some(Pick::Turn(wheel > 0))
        } else {
            None
        };
        out
    }
}

/// As teclas que o jogo não tem.
mod key {
    pub const KNIFE: u32 = 1;
    pub const SIDE: u32 = 2;
    pub const GRENADE: u32 = 4;
    pub const LAST: u32 = 8;
    pub const DODGE: u32 = 1 << 9;
    /// A do 1; as outras vêm em seguida.
    pub const FIRST: u32 = 16;
}

/// As que a pessoa pode trocar: o nome na tela Jogar, a de costume e o que faz.
const CHANGEABLE: [(&str, u16, u32); 5] = [
    ("key_knife", b'F' as u16, key::KNIFE),
    ("key_side", VK_MBUTTON.0, key::SIDE),
    ("key_grenade", b'G' as u16, key::GRENADE),
    ("key_last", b'Q' as u16, key::LAST),
    ("key_dodge", VK_SPACE.0, key::DODGE),
];

static CHOSEN: OnceLock<[u16; CHANGEABLE.len()]> = OnceLock::new();

/// As teclas da pessoa, pelo número do Windows. `read` responde por nome; sem resposta, a de costume.
pub fn choose(read: impl Fn(&str) -> Option<u16>) {
    let _ = CHOSEN.set(
        CHANGEABLE
            .map(|(name, usual, _)| read(name).filter(|k| (1..255).contains(k)).unwrap_or(usual)),
    );
}

/// Só com o jogo na frente: em outra janela, a pessoa está fazendo outra coisa.
fn keyboard(extra: u16) -> u32 {
    let chosen = CHOSEN.get();
    let mine = |i: usize| {
        let (_, usual, does) = CHANGEABLE[i];
        (chosen.map_or(usual, |c| c[i]), does)
    };
    let all = [
        mine(0),
        mine(1),
        mine(2),
        mine(3),
        mine(4),
        (u16::from(b'1'), key::FIRST),
        (u16::from(b'2'), key::FIRST << 1),
        (u16::from(b'3'), key::FIRST << 2),
        (u16::from(b'4'), key::FIRST << 3),
        (u16::from(b'5'), key::FIRST << 4),
    ];
    let front = in_front();
    all.into_iter()
        .filter(|(code, _)| {
            // SAFETY: só lê se a tecla está apertada.
            *code == extra || (front && unsafe { GetAsyncKeyState(i32::from(*code)) } < 0)
        })
        .fold(0, |keys, (_, bit)| keys | bit)
}

/// O jogo também usa o Espaço, para a faca; as outras teclas ele não conhece.
fn dodges_with_space() -> bool {
    CHOSEN.get().is_none_or(|c| c[4] == VK_SPACE.0)
}

fn in_front() -> bool {
    let mut owner = 0;
    // SAFETY: consultas sem efeito; `owner` é local.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut owner)) };
    owner == std::process::id()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(buttons: u16, [left_trigger, right_trigger]: [u8; 2]) -> Gamepad {
        Gamepad {
            buttons,
            left_trigger,
            right_trigger,
            ..Gamepad::default()
        }
    }

    #[test]
    fn a_button_pressed_in_the_game_does_not_reach_the_menu_it_opens() {
        let mut buttons = Buttons::new();
        let mut now = pad(button::Y, [0, 255]);
        buttons.take(&mut now, true);
        assert_eq!(
            (now.buttons, [now.left_trigger, now.right_trigger]),
            (0, [0, 0])
        );
        let asked = Before::new().read(&buttons, 0, 0, 0);
        assert!(asked.wish.fire && asked.keys == held::BAG);
        // O menu abriu, e o botão ainda está apertado.
        let mut now = pad(button::Y, [0, 0]);
        buttons.take(&mut now, false);
        assert_eq!(now.buttons, 0);
        buttons.take(&mut pad(0, [0, 0]), false);
        let mut now = pad(button::Y, [0, 200]);
        buttons.take(&mut now, false);
        assert_eq!(
            (now.buttons, [now.left_trigger, now.right_trigger]),
            (button::Y, [0, 200])
        );
    }

    #[test]
    fn a_choice_counts_once() {
        let (mut before, mut buttons) = (Before::new(), Buttons::new());
        buttons.take(&mut pad(button::RIGHT, [0, 0]), true);
        assert_eq!(before.read(&buttons, 0, 0, 0).pick, Some(Pick::Slot(1)));
        assert_eq!(before.read(&buttons, 0, 0, 0).pick, None);
        assert_eq!(
            before.read(&buttons, 0, -120, 0).pick,
            Some(Pick::Turn(false))
        );
        let grenade = u16::from(b'G');
        assert_eq!(
            before.read(&buttons, 0, 0, grenade).pick,
            Some(Pick::Grenade)
        );
        assert_eq!(before.read(&buttons, 0, 0, grenade).pick, None);
    }
}

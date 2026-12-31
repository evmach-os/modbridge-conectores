//! A roda de armas do jogo abre com Y segurado, e no VR se espera que soltar escolha a arma. No jogo não é assim: ao abrir, ele
//! troca de contexto de entrada (`UI_DPad_Wheel`) e já dá o Y por solto; dali em diante só A escolhe e B sai.
//! Aqui a soltura do Y vira um desses dois botões, pelo mesmo caminho dos botões do usuário.

use std::time::{Duration, Instant};

use crate::pad::button;

/// O tempo de o jogo fechá-la sozinho, ou de obedecer ao botão.
const WAIT: Duration = Duration::from_millis(100);
const OBEY: Duration = Duration::from_millis(400);

#[derive(Debug, Default, Clone, Copy)]
enum State {
    #[default]
    Idle,
    /// Y seguro. O usuário apontou algum item com o analógico?
    Held {
        pointed: bool,
    },
    Released {
        at: Instant,
        pointed: bool,
    },
    /// O A já foi. Se ela continuar aberta, B.
    Chosen {
        at: Instant,
    },
}

#[derive(Debug, Default)]
pub(crate) struct Wheel(State);

impl Wheel {
    /// O botão a apertar agora. `open` só é perguntado quando a resposta importa.
    pub fn step(
        &mut self,
        now: Instant,
        pressed: bool,
        pointing: bool,
        open: impl FnOnce() -> bool,
    ) -> Option<u16> {
        if pressed {
            let before = matches!(self.0, State::Held { pointed: true });
            let pointed = before || pointing;
            self.0 = State::Held { pointed };
            return None;
        }
        match self.0 {
            State::Idle => None,
            State::Held { pointed } => {
                self.0 = State::Released { at: now, pointed };
                None
            }
            State::Released { at, pointed } if now - at >= WAIT => {
                let open = open();
                self.0 = match open && pointed {
                    true => State::Chosen { at: now },
                    false => State::Idle,
                };
                open.then_some(if pointed { button::A } else { button::B })
            }
            State::Chosen { at } if now - at >= OBEY => {
                self.0 = State::Idle;
                open().then_some(button::B)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Segura Y por `hold` ms, com o analógico apontado ou não. `obeys`: a roda fecha com o botão.
    fn asked(hold: u64, pointing: bool, obeys: u16) -> Vec<(u64, u16)> {
        let (t, mut wheel) = (Instant::now(), Wheel::default());
        let (mut open, mut out) = (false, Vec::new());
        for ms in (0..3000).step_by(10) {
            open |= ms == 300 && ms < hold;
            let now = t + Duration::from_millis(ms);
            let point = pointing && (400..500).contains(&ms);
            if let Some(button) = wheel.step(now, ms < hold, point, || open) {
                out.push((ms, button));
                open &= button & obeys == 0;
            }
        }
        out
    }

    #[test]
    fn letting_go_chooses_or_leaves_once() {
        let both = button::A | button::B;
        assert_eq!(asked(900, true, both), [(1000, button::A)]);
        assert_eq!(asked(900, false, both), [(1000, button::B)]);
        assert_eq!(
            asked(900, true, button::B),
            [(1000, button::A), (1400, button::B)],
            "o A não a fechou"
        );
    }

    #[test]
    fn a_short_tap_is_left_alone() {
        assert!(asked(150, true, 0).is_empty());
    }
}

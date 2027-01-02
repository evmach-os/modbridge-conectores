//! Levar a pessoa daqui para junto da cena que um amigo acionou. O lugar carrega primeiro, com ela parada onde está. Se vem de longe, a tela
//! escurece, ela salta, e a tela clareia: menos de 100 ms ao todo (pedido de 02/01/2027).

use std::time::{Duration, Instant};

use mb_coop::Pull as Way;
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{function, some};

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Fade = extern "system-unwind" fn(Object, Object, i32, f32, Object, Object);

/// Escurecer, e clarear.
const FADES: Duration = Duration::from_millis(30);
/// No escuro, um quadro ou dois para a câmera chegar junto.
const SETTLES: Duration = Duration::from_millis(25);
/// O lugar não carregou neste tempo: ela fica onde está.
const LOADS: Duration = Duration::from_secs(12);

pub struct Calls {
    fades: GetStatic,
    out: Fade,
    back: Fade,
    /// O escurecimento que as peças do cenário usam com o jogo correndo. O das trocas de parte do jogo pararia tudo.
    kind: i32,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const FADES: &str = "share.FadeManager";
        const FADE: &str = "share.FadeManager.FadeType";
        const HOW: &[&str] = &[FADE, "System.Single", "System.String", "System.Action"];
        let kind = (types.constants(FADE).into_iter()).find(|(name, _)| name == "GIMMICK");
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                fades: function(types, FADES, "get_Instance", &[])?,
                out: function(types, FADES, "requestFadeOutBlack", HOW)?,
                back: function(types, FADES, "requestFadeIn", HOW)?,
                kind: kind
                    .and_then(|(_, n)| i32::try_from(n).ok())
                    .ok_or("não achei o escurecimento das peças")?,
            })
        }
    }

    fn ask(&self, c: Object, fade: Fade) {
        if let Some(fades) = some((self.fades)(c)) {
            let none = std::ptr::null_mut();
            fade(c, fades, self.kind, FADES.as_secs_f32(), none, none);
        }
    }
}

/// O que fazer agora.
#[derive(Debug, PartialEq)]
pub enum Do {
    /// Nada, e a cena ainda não se aciona.
    Wait,
    /// Nada a levar.
    Idle,
    Darken,
    Warp(Way, i32),
    /// Não deu: ela fica.
    Stay,
}

#[derive(Default)]
pub struct Pull {
    /// Para onde, a área de lá, e desde quando.
    going: Option<(Way, i32, Instant)>,
    /// A tela foi escurecida por nós, e quando se clareia.
    dark: Option<Instant>,
    light: Option<Instant>,
}

impl Pull {
    pub fn go(&mut self, way: Way, area: i32, now: Instant) {
        self.going = Some((way, area, now));
    }

    /// O lugar que o jogo precisa carregar.
    pub fn wants(&self) -> Option<[f32; 3]> {
        self.going.map(|(way, ..)| way.at)
    }

    /// Uma vez por quadro. `loaded`: há chão neste lugar?
    pub fn step(&mut self, loaded: impl Fn([f32; 3]) -> bool, now: Instant) -> Do {
        let Some((way, area, since)) = self.going else {
            return Do::Idle;
        };
        match self.dark {
            Some(at) if now.saturating_duration_since(at) < FADES => return Do::Wait,
            None if !loaded(way.at) => {
                if now.saturating_duration_since(since) < LOADS {
                    return Do::Wait;
                }
                self.going = None;
                return Do::Stay;
            }
            None if way.far => {
                self.dark = Some(now);
                // Aconteça o que acontecer com a partida, a tela volta.
                self.light = Some(now + FADES * 3);
                return Do::Darken;
            }
            _ => {}
        }
        self.going = None;
        if self.dark.take().is_some() {
            self.light = Some(now + SETTLES);
        }
        Do::Warp(way, area)
    }

    /// Uma vez por quadro, também sem sala e fora do jogo. Verdadeiro = hora de clarear.
    pub fn lights(&mut self, now: Instant) -> bool {
        self.light.take_if(|at| now >= *at).is_some()
    }

    pub fn darken(calls: &Calls, c: Object) {
        calls.ask(c, calls.out);
    }

    pub fn lighten(calls: &Calls, c: Object) {
        calls.ask(c, calls.back);
    }

    /// Fim da sala. A tela ainda clareia.
    pub fn forget(&mut self) {
        (self.going, self.dark) = (None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn way(far: bool) -> Way {
        Way {
            which: (1, 10_154),
            at: [1.0, 2.0, 3.0],
            far,
        }
    }

    #[test]
    fn from_far_it_goes_dark_for_less_than_a_tenth_of_a_second() {
        let begin = Instant::now();
        let at = |ms| begin + Duration::from_millis(ms);
        let mut p = Pull::default();
        p.go(way(true), 40_201, at(0));
        assert_eq!(p.step(|_| false, at(0)), Do::Wait, "carregando, às claras");
        assert!(!p.lights(at(2_000)) && p.wants().is_some());
        assert_eq!(p.step(|_| true, at(2_000)), Do::Darken);
        assert_eq!(p.step(|_| true, at(2_016)), Do::Wait);
        assert_eq!(p.step(|_| true, at(2_033)), Do::Warp(way(true), 40_201));
        assert!(!p.lights(at(2_050)) && p.lights(at(2_066)));
        assert!(!p.lights(at(2_083)), "uma vez só");
        assert_eq!(p.step(|_| true, at(2_083)), Do::Idle);
    }

    #[test]
    fn a_few_steps_do_not_darken_and_an_unloaded_place_is_given_up() {
        let t = Instant::now();
        let mut p = Pull::default();
        p.go(way(false), 40_201, t);
        assert_eq!(p.step(|_| true, t), Do::Warp(way(false), 40_201));
        assert!(!p.lights(t + LOADS));
        p.go(way(true), 40_201, t);
        assert_eq!(p.step(|_| false, t + LOADS), Do::Stay);
        assert_eq!(p.wants(), None);
    }

    #[test]
    fn the_screen_comes_back_even_if_the_game_stops_in_the_middle() {
        let t = Instant::now();
        let mut p = Pull::default();
        p.go(way(true), 40_201, t);
        assert_eq!(p.step(|_| true, t), Do::Darken);
        p.forget();
        assert!(p.lights(t + Duration::from_millis(100)));
    }
}

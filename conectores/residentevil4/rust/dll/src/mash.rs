//! Apertar depressa a 60 quadros. Em quatro cenas o jogo soma um tanto fixo por aperto, pensado para 30 quadros: a 60, a pessoa teria de
//! apertar com o dobro da pressa. Aqui cada aperto conta também no quadro seguinte, e o ritmo volta a ser o de sempre.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::memory::module_base;

use crate::calls::{Call, redirect};
use crate::game;
use crate::places::mash::*;

static LEFT: Mutex<Echo> = Mutex::new(Echo {
    left: 0,
    since: None,
});

#[derive(Debug, Default)]
struct Echo {
    left: u32,
    since: Option<Instant>,
}

impl Echo {
    /// `pressed` é a resposta do jogo neste quadro; `frame`, quanto ele dura.
    fn answer(&mut self, pressed: bool, frame: f32, now: Instant) -> bool {
        if pressed {
            self.left = (1.0 / 30.0 / frame.max(0.001)).round() as u32;
            self.since = Some(now);
        }
        // O de outra cena não vale nesta.
        let fresh = self
            .since
            .is_some_and(|s| now.duration_since(s) < Duration::from_millis(100));
        let counts = fresh && self.left > 0;
        self.left = self.left.saturating_sub(1);
        counts
    }
}

pub fn start() -> bool {
    redirect(&PLACES.map(|at| Call {
        at,
        to: PRESSED,
        ours: pressed as *const () as usize,
    }))
}

unsafe extern "C" fn pressed(a: u32, b: u32, c: u32, d: u32) -> u32 {
    // SAFETY: a função que estava aqui, com os mesmos argumentos.
    let theirs = unsafe {
        std::mem::transmute::<usize, unsafe extern "C" fn(u32, u32, u32, u32) -> u32>(
            (module_base() + PRESSED) as usize,
        )(a, b, c, d)
    };
    let mut echo = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
    let yes = echo.answer(theirs != 0, game::frame_time(), Instant::now());
    u32::from(yes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(frames: usize, every: usize, frame: f32) -> usize {
        let (mut echo, start) = (Echo::default(), Instant::now());
        (0..frames)
            .filter(|i| {
                let now = start + Duration::from_secs_f32(frame * *i as f32);
                echo.answer(i % every == 0, frame, now)
            })
            .count()
    }

    #[test]
    fn the_same_pace_counts_the_same_at_any_frame_rate() {
        // Dez apertos em dois segundos: a 30 quadros valem 10; a 60, o jogo soma a metade do tempo, e valem 20.
        assert_eq!(counted(60, 6, 1.0 / 30.0), 10);
        assert_eq!(counted(120, 12, 1.0 / 60.0), 20);
    }

    #[test]
    fn an_old_press_is_forgotten() {
        let (mut echo, start) = (Echo::default(), Instant::now());
        assert!(echo.answer(true, 1.0 / 60.0, start));
        assert!(!echo.answer(false, 1.0 / 60.0, start + Duration::from_secs(1)));
    }
}

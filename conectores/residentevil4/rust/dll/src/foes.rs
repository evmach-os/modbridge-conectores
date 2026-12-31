//! Os inimigos em pé (aldeões, fanáticos e soldados) no ritmo de quem anda mirando ([`mb_third_person::foes`]).

use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_loader::memory::{Memory, ProcessMemory, module_base};
use mb_third_person::foes::{Doing, Paces, hurry, pace};

use crate::game;
use crate::places::{body, foe, function};
use crate::video::crowd;

/// Os que têm as mesmas rotinas. O mercador (0x18) e os bichos ficam de fora.
fn stands(kind: u8) -> bool {
    matches!(kind, 0x10..=0x20) && kind != 0x18
}

/// A escolha da pessoa.
static ON: AtomicBool = AtomicBool::new(false);

pub fn adapt(yes: bool) {
    ON.store(yes, Relaxed);
}

static PACES: Mutex<Paces> = Mutex::new(Paces::new());

/// Uma vez por quadro, com a partida andando.
pub fn step(me: [f32; 3], dt: f32) {
    if !ON.load(Relaxed) {
        return;
    }
    let hard = game::hardness();
    let mut paces = PACES.lock().unwrap_or_else(PoisonError::into_inner);
    for at in crowd::pool() {
        let Some([flags]) = game::floats::<1>(at + foe::FLAGS).map(|f| f.map(f32::to_bits)) else {
            continue;
        };
        if flags & foe::ALIVE == 0 || !ProcessMemory.u8(at + foe::KIND).is_some_and(stands) {
            continue;
        }
        let (Some(place), Some([doing, ..]), Some([now])) = (
            game::floats::<3>(at + body::POSITION),
            ProcessMemory.array::<4>(at + body::DOING),
            game::floats::<1>(at + body::PACE),
        ) else {
            continue;
        };
        let metres = (place[0] - me[0]).hypot(place[2] - me[2]) / 1000.0;
        let doing = match doing {
            1 => Doing::Moving,
            2 => Doing::Hurt,
            _ => Doing::Other,
        };
        if let Some(new) = paces.set(at, now, pace(doing, metres, hard)) {
            game::write(at + body::PACE, &[new]);
        }
        if doing != Doing::Moving {
            continue;
        }
        // O jogo conta em trinta avos de segundo.
        if let Some([wait]) = game::floats::<1>(at + foe::NEXT_BLOW)
            && wait > 1.0
        {
            game::write(
                at + foe::NEXT_BLOW,
                &[(wait - hurry(hard, dt) * 30.0).max(1.0)],
            );
        }
    }
    paces.sweep();
}

/// Os golpes deles não acertam enquanto a pessoa apara. São as duas funções do jogo que dizem se um golpe, ou o fogo de uma tocha,
/// chegou nela: com o retorno no começo, a resposta é que não.
pub fn guard(on: bool) {
    static NOW: AtomicBool = AtomicBool::new(false);
    if NOW.swap(on, Relaxed) == on {
        return;
    }
    for (place, begin) in [function::BLOW, function::TORCH] {
        let at = module_base() + place;
        // O primeiro byte é o único que mudamos.
        let ours = begin
            .iter()
            .enumerate()
            .skip(1)
            .all(|(i, b)| ProcessMemory.u8(at + i as u64) == Some(*b));
        if ours {
            ProcessMemory.write(at, &[if on { RETURN } else { begin[0] }]);
        }
    }
}

/// `ret`.
const RETURN: u8 = 0xC3;

/// Nas provas, a vida que eles já tiraram, somada: ela é reposta a cada quadro.
#[cfg(debug_assertions)]
pub static LOST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Nas provas, com `MODBRIDGE_MIRA`: onde está o inimigo vivo mais perto. A arma na mão fica carregada, e o registro diz quem caiu.
#[cfg(debug_assertions)]
pub fn nearest(me: [f32; 3]) -> Option<[f32; 3]> {
    use crate::places::items;
    static HAD: Mutex<Vec<(u64, [f32; 3])>> = Mutex::new(Vec::new());
    // Com `MODBRIDGE_PEGA`, vai até onde um deles caiu, para pegar o que ficou lá.
    static DROP: Mutex<Option<(std::time::Instant, [f32; 3])>> = Mutex::new(None);
    std::env::var_os("MODBRIDGE_MIRA")?;
    let held = ProcessMemory.u32(module_base() + items::BAG + items::EQUIPPED);
    if let Some(item) = held.filter(|i| *i != 0) {
        ProcessMemory.write(u64::from(item) + 8, &80u16.to_le_bytes());
    }
    let mut had = HAD.lock().unwrap_or_else(PoisonError::into_inner);
    let mut alive: Vec<(f32, u64, [f32; 3])> = crowd::pool()
        .filter(|at| ProcessMemory.u8(at + foe::KIND).is_some_and(stands))
        .filter(|at| {
            ProcessMemory
                .u32(at + foe::FLAGS)
                .is_some_and(|f| f & foe::ALIVE != 0)
                && ProcessMemory
                    .array::<2>(at + foe::LIFE)
                    .is_some_and(|l| i16::from_le_bytes(l) > 0)
        })
        .filter_map(|at| {
            let p = game::floats::<3>(at + body::POSITION)?;
            Some(((p[0] - me[0]).hypot(p[2] - me[2]), at, p))
        })
        .collect();
    let gone: Vec<_> = (had.iter())
        .filter(|h| alive.iter().all(|a| a.1 != h.0))
        .copied()
        .collect();
    FELL.fetch_add(gone.len() as u32, Relaxed);
    *had = alive.iter().map(|a| (a.1, a.2)).collect();
    if std::env::var_os("MODBRIDGE_PEGA").is_some() {
        let mut drop = DROP.lock().unwrap_or_else(PoisonError::into_inner);
        match *drop {
            None => *drop = gone.first().map(|g| (std::time::Instant::now(), g.1)),
            Some((since, to)) if since.elapsed().as_millis() > 4000 => {
                if let Some(me) = game::player() {
                    game::write(me + body::POSITION, &to);
                }
                *drop = None;
            }
            _ => {}
        }
    }
    alive.sort_by(|a, b| a.0.total_cmp(&b.0));
    alive.first().filter(|a| a.0 < 25_000.0).map(|a| a.2)
}

/// Nas provas, quantos já caíram.
#[cfg(debug_assertions)]
pub static FELL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Para o registro das provas: o ritmo e a espera dos mais perto.
#[cfg(debug_assertions)]
pub fn told(me: [f32; 3]) -> String {
    let mut all: Vec<_> = crowd::pool()
        .filter(|at| ProcessMemory.u8(at + foe::KIND).is_some_and(stands))
        .filter(|at| {
            ProcessMemory
                .u32(at + foe::FLAGS)
                .is_some_and(|f| f & foe::ALIVE != 0)
        })
        .filter_map(|at| {
            let p = game::floats::<3>(at + body::POSITION)?;
            let far = (p[0] - me[0]).hypot(p[2] - me[2]) / 1000.0;
            let doing = ProcessMemory.array::<4>(at + body::DOING)?;
            let [pace] = game::floats::<1>(at + body::PACE)?;
            let [wait] = game::floats::<1>(at + foe::NEXT_BLOW)?;
            Some((far, doing, pace, wait))
        })
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.truncate(3);
    let lost = LOST.load(Relaxed);
    format!(
        "pegou {}, perdeu {lost}, caíram {}, dificuldade {:.2}, inimigos {all:.2?}",
        crate::pickup::TOOK.load(Relaxed),
        FELL.load(Relaxed),
        game::hardness()
    )
}

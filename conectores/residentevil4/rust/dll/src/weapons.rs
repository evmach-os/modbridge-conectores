//! A arma na mão sem abrir a maleta. Só vale o que está na maleta de quem se controla: o jogo guarda também itens que a pessoa ainda
//! não tem, e o modelo deles não está carregado. A troca acontece no começo do quadro, antes de o jogo separar o que vai desenhar.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::game;
use crate::places::items;

/// As armas de cada atalho, na ordem em que ele passa por elas. As infinitas e as de Ada vêm com as da mesma família.
const HANDGUNS: &[u16] = &[35, 37, 33, 39, 3];
const SHOTGUNS: &[u16] = &[44, 45, 71, 148];
const RIFLES: &[u16] = &[46, 47];
const AUTOMATICS: &[u16] = &[48, 52, 83];
const HEAVY: &[u16] = &[41, 42, 55, 16, 54, 53, 109];
const GRENADES: &[u16] = &[1, 2, 14, 8, 9, 10];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// De 0 a 4, como nas teclas de 1 a 5.
    Slot(usize),
    Grenade,
    /// A próxima (ou a anterior) de todas.
    Turn(bool),
    /// A que estava na mão antes.
    Last,
}

static ASKED: Mutex<Option<Pick>> = Mutex::new(None);
static FRAME: AtomicUsize = AtomicUsize::new(0);
static ON: AtomicBool = AtomicBool::new(false);
static HANDS: Mutex<Hands> = Mutex::new(Hands { now: 0, before: 0 });

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Hands {
    now: u16,
    before: u16,
}

pub fn hook() -> (usize, &'static AtomicUsize) {
    (frame as *const () as usize, &FRAME)
}

/// As funções do jogo foram conferidas.
pub fn allow() {
    ON.store(true, Release);
}

pub fn ask(pick: Pick) {
    *ASKED.lock().unwrap_or_else(PoisonError::into_inner) = Some(pick);
}

/// A arma na mão pode ser recarregada agora: não está cheia, e há munição.
pub fn can_reload(player: u64) -> bool {
    let at = |place: u64| {
        ProcessMemory
            .u32(place)
            .filter(|v| *v >= 0x1_0000)
            .map(u64::from)
    };
    let Some(weapon) = at(player + items::HELD).and_then(|w| at(w + items::OBJECT)) else {
        return true;
    };
    let Some(ask) = at(weapon).and_then(|table| at(table + items::RELOADABLE)) else {
        return true;
    };
    let inside = module_base()..module_base() + items::CODE_END;
    if !inside.contains(&ask) {
        return true;
    }
    // SAFETY: a função que o próprio jogo chama nesse objeto, na thread dele.
    unsafe {
        std::mem::transmute::<usize, unsafe extern "thiscall" fn(u32) -> bool>(ask as usize)(
            weapon as u32,
        )
    }
}

unsafe extern "thiscall" fn frame(this: u32) {
    let asked = (ASKED.lock().unwrap_or_else(PoisonError::into_inner)).take();
    if ON.load(Acquire) {
        turn(asked);
    }
    // SAFETY: o original tem esta assinatura.
    unsafe {
        std::mem::transmute::<usize, unsafe extern "thiscall" fn(u32)>(FRAME.load(Acquire))(this);
    }
}

fn turn(asked: Option<Pick>) {
    let mut hands = HANDS.lock().unwrap_or_else(PoisonError::into_inner);
    let bag = module_base() + items::BAG;
    let now = ProcessMemory
        .u32(bag + items::EQUIPPED)
        .and_then(|at| ProcessMemory.array::<14>(u64::from(at)))
        .filter(|item| item[4] & 1 != 0)
        .map_or(0, |item| u16::from_le_bytes([item[0], item[1]]));
    if now != hands.now {
        if hands.now != 0 {
            hands.before = hands.now;
        }
        hands.now = now;
    }
    let Some(asked) = asked else { return };
    let (Some(player), Some(body)) = (game::player(), game::body()) else {
        return;
    };
    // Atirando ou recarregando, a arma não sai da mão.
    if body.aiming() && matches!(body.doing[2], 2 | 4) {
        return;
    }
    let all = carried(bag);
    let Some(wanted) = choose(asked, now, hands.before, |id| {
        all.iter().any(|(i, _)| *i == id)
    }) else {
        return;
    };
    let Some((_, item)) = all.iter().find(|(id, _)| *id == wanted) else {
        return;
    };
    // SAFETY: as funções foram conferidas antes de `allow`; são as que o jogo usa para a mesma coisa, na thread dele.
    unsafe {
        let base = module_base();
        let open: unsafe extern "thiscall" fn(u32) -> bool =
            std::mem::transmute((base + items::MAY_OPEN.0) as usize);
        let equip: unsafe extern "thiscall" fn(u32, u32) -> bool =
            std::mem::transmute((base + items::EQUIP.0) as usize);
        let show: unsafe extern "C" fn() = std::mem::transmute((base + items::SHOW.0) as usize);
        // Num salto, numa escada ou numa cena, a maleta não abre, e a arma também não troca.
        if open(player as u32) && equip(bag as u32, *item) {
            show();
        }
    }
}

/// O que está na maleta de quem se controla: o número e o lugar de cada item.
fn carried(bag: u64) -> Vec<(u16, u32)> {
    let word = |at| ProcessMemory.u32(bag + at).unwrap_or_default();
    let (first, count) = (word(items::FIRST), word(items::COUNT).min(1024));
    let who = ProcessMemory.array::<1>(bag + items::WHO);
    (0..count)
        .filter_map(|i| {
            let at = first + i * items::SIZE;
            let item = ProcessMemory.array::<14>(u64::from(at))?;
            let mine = item[4] & 1 != 0 && Some([item[5]]) == who && item[13] != 0;
            mine.then(|| (u16::from_le_bytes([item[0], item[1]]), at))
        })
        .collect()
}

/// Que item pôr na mão. Sem valor, fica o que está.
fn choose(asked: Pick, now: u16, before: u16, has: impl Fn(u16) -> bool) -> Option<u16> {
    let after = |list: &[u16], back: bool| {
        let have: Vec<u16> = list.iter().copied().filter(|id| has(*id)).collect();
        let next = match (have.iter().position(|id| *id == now), back) {
            (None, false) => 0,
            (None, true) => have.len().checked_sub(1)?,
            (Some(at), false) => (at + 1) % have.len(),
            (Some(at), true) => (at + have.len() - 1) % have.len(),
        };
        have.get(next).copied()
    };
    let slots = [HANDGUNS, SHOTGUNS, RIFLES, AUTOMATICS, HEAVY];
    let wanted = match asked {
        Pick::Slot(slot) => after(slots.get(slot)?, false),
        Pick::Grenade => after(GRENADES, false),
        Pick::Turn(back) => after(&slots.concat(), back),
        Pick::Last => Some(before).filter(|id| has(*id)),
    };
    wanted.filter(|id| *id != now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_goes_through_what_is_carried() {
        let bag = [35, 39, 44, 1];
        let has = |id| bag.contains(&id);
        assert_eq!(choose(Pick::Slot(0), 44, 0, has), Some(35));
        assert_eq!(choose(Pick::Slot(0), 35, 0, has), Some(39));
        assert_eq!(choose(Pick::Slot(1), 44, 0, has), None);
        assert_eq!(choose(Pick::Slot(2), 44, 0, has), None);
        assert_eq!(choose(Pick::Grenade, 44, 0, has), Some(1));
        assert_eq!(choose(Pick::Turn(false), 44, 0, has), Some(35));
        assert_eq!(choose(Pick::Turn(true), 35, 0, has), Some(44));
        assert_eq!(choose(Pick::Last, 44, 39, has), Some(39));
        assert_eq!(choose(Pick::Last, 44, 41, has), None);
        assert_eq!(choose(Pick::Turn(true), 35, 0, |_| false), None);
    }
}

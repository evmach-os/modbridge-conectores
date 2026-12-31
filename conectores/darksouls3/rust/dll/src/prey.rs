//! De quem cada inimigo vai atrás. O jogo escolhe, entre os adversários que o inimigo conhece, o de maior nota, e quem joga aqui quase sempre
//! ganha. Com um amigo no mundo, entre a pessoa e os amigos vale a regra da sala: o mais perto.
//!
//! Só muda a escolha entre eles. Quem o inimigo ainda não viu continua sem ser alvo, e quem luta com outra criatura continua com ela.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Mutex, Once, PoisonError};

use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::awake::hook;
use crate::spent;
use crate::world::Being;

/// "Qual adversário é o alvo?": recebe quem o inimigo conhece e devolve o de maior nota, ou nada.
const PICK: u64 = 0x42_13B0;
const PICK_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x08, 0x48, 0x89, 0x74, 0x24, 0x10, 0x57, 0x48, 0x83, 0xEC, 0x30, 0x48,
];
/// Onde fica quem ele conhece, a partir dos alvos dele; e ali, o primeiro.
const KNOWN: u64 = 0x10;
const FIRST: u64 = 0x08;
/// Um conhecido: o próximo, a parte que a escolha devolve, a nota e o número do personagem. Só vale o que é desta classe: há também sons,
/// lugares e companheiros.
const FOE_CLASS: u64 = 0x276_0500;
const NEXT: u64 = 0x10;
const INFO: u64 = 0x20;
const SCORE: u64 = 0x30;
const HANDLE: u64 = 0x50;
const MOST: usize = 128;

type Pick = unsafe extern "system" fn(usize, usize) -> usize;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// Há amigos no mundo: sem eles, a escolha é toda do jogo.
static ANY: AtomicBool = AtomicBool::new(false);
static WANTED: Mutex<Option<Wanted>> = Mutex::new(None);

#[derive(Default)]
struct Wanted {
    /// A pessoa e os amigos.
    ours: Vec<u32>,
    /// Quem cada inimigo deve perseguir, pela lista de quem ele conhece.
    each: HashMap<u64, u32>,
}

/// Entre os conhecidos, o que tem este número, se o jogo ainda conta com ele.
fn known<M: Memory>(m: &M, list: u64, class: u64, handle: u32) -> Option<u64> {
    let first = m.ptr(list + FIRST);
    std::iter::successors(first, |at| m.ptr(at + NEXT))
        .take(MOST)
        .find(|at| {
            m.ptr(*at) == Some(class)
                && m.u32(at + HANDLE) == Some(handle)
                && m.u32(at + SCORE).is_some_and(|s| f32::from_bits(s) > 0.0)
        })
        .map(|at| at + INFO)
}

impl Wanted {
    /// O alvo no lugar de `picked`, o do jogo.
    fn instead<M: Memory>(&self, m: &M, list: u64, class: u64, picked: u64) -> Option<u64> {
        let want = *self.each.get(&list)?;
        let now = m.u32(picked - INFO + HANDLE)?;
        (now != want && self.ours.contains(&now)).then_some(())?;
        known(m, list, class, want)
    }
}

unsafe extern "system" fn pick(list: usize, unused: usize) -> usize {
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    let picked =
        unsafe { std::mem::transmute::<usize, Pick>(ORIGINAL.load(Acquire))(list, unused) };
    if picked == 0 || !ANY.load(Acquire) || spent::still() {
        return picked;
    }
    let wanted = WANTED.lock().unwrap_or_else(PoisonError::into_inner);
    let class = module_base() + FOE_CLASS;
    let other = (wanted.as_ref())
        .and_then(|w| w.instead(&ProcessMemory, list as u64, class, picked as u64));
    other.map_or(picked, |at| at as usize)
}

/// Uma vez; sem amigos no mundo, não muda nada.
pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        hook(
            module_base() + PICK,
            PICK_CODE,
            pick as Pick as usize,
            &ORIGINAL,
        );
    });
}

/// De quem cada um vai atrás, com a preferência de antes: ele só troca por alguém mais perto de verdade.
fn choose(all: &[Being], before: &HashMap<u64, u32>) -> Wanted {
    let up = |b: &&Being| b.health[0] > 0;
    let friends = all.iter().filter(|b| b.made && !b.hostile()).filter(up);
    let friends: Vec<_> = friends.map(|b| (b.handle, b.position)).collect();
    let me = all.iter().find(|b| b.player);
    if friends.is_empty() {
        return Wanted::default();
    }
    let place = me.filter(up).map(|b| b.position);
    let foes = all.iter().filter(|b| b.hostile()).filter(up);
    let each = foes.filter_map(|foe| {
        let list = foe.targets? + KNOWN;
        let old = before.get(&list).copied();
        let old = old.filter(|old| friends.iter().any(|(id, _)| id == old));
        let friend = mb_darksouls3_coop::prey(foe.position, place, &friends, old, false);
        // Quem morreu aqui não é alvo; sem amigo por perto, a escolha fica com o jogo.
        Some((list, friend.or(me.filter(up).map(|b| b.handle))?))
    });
    let each = each.collect();
    let ours = friends.iter().map(|(id, _)| *id);
    Wanted {
        ours: ours.chain(me.map(|b| b.handle)).collect(),
        each,
    }
}

/// Quem está no mundo agora. Uma vez por passo.
pub fn see(all: &[Being]) {
    let mut wanted = WANTED.lock().unwrap_or_else(PoisonError::into_inner);
    let new = choose(all, &wanted.take().unwrap_or_default().each);
    ANY.store(!new.each.is_empty(), Release);
    *wanted = Some(new);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    const CLASS: u64 = BASE + 0x3F00;
    const ME: u32 = 0x1000_0000;
    const FRIEND: u32 = 0x1007_0001;
    const OTHER: u32 = 0x1004_0007;

    #[test]
    fn the_choice_changes_only_between_us_and_only_to_who_it_knows() {
        let m = Fake::new(0x4000);
        let list = BASE + 0x100;
        let at = |i: u64| BASE + 0x1000 + i * 0x100;
        m.pointer(list + FIRST, at(0));
        for (i, handle) in [ME, FRIEND, OTHER].into_iter().enumerate() {
            let i = i as u64;
            m.pointer(at(i), CLASS);
            m.number(at(i) + HANDLE, handle as i32);
            m.number(at(i) + SCORE, 1f32.to_bits() as i32);
            if i < 2 {
                m.pointer(at(i) + NEXT, at(i + 1));
            }
        }
        let wants = |who| Wanted {
            ours: vec![ME, FRIEND],
            each: [(list, who)].into(),
        };
        let instead = |who, picked| wants(who).instead(&m, list, CLASS, picked + INFO);
        assert_eq!(instead(FRIEND, at(0)), Some(at(1) + INFO));
        assert_eq!(instead(ME, at(1)), Some(at(0) + INFO));
        assert_eq!(instead(ME, at(0)), None, "já é ele");
        assert_eq!(instead(FRIEND, at(2)), None, "luta com outra criatura");
        m.number(at(1) + SCORE, 0f32.to_bits() as i32);
        assert_eq!(instead(FRIEND, at(0)), None, "já o esqueceu");
        m.number(at(1) + SCORE, 1f32.to_bits() as i32);
        m.pointer(at(1), CLASS + 8);
        assert_eq!(instead(FRIEND, at(0)), None, "é um som, não alguém");
        let nobody = Wanted::default();
        assert_eq!(nobody.instead(&m, list, CLASS, at(0) + INFO), None);
    }
}

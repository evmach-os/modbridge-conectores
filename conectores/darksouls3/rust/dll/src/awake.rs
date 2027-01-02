//! O jogo só anima e deixa pensar quem está perto da pessoa ou na tela dela: longe, um inimigo anda um quadro a cada trinta, ou nenhum.
//! No co-op, em volta de um amigo tem de ser igual a em volta da pessoa: ele aparece, age, e os inimigos dali reparam nele.
//!
//! A marca de "sempre ativo" é do jogo, que a apaga a cada quadro; por isso ela é posta logo antes de ele decidir quem atualiza.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering::*};

use mb_loader::hooks::InlineHook;
use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::{gentle, objects, spent, world};

/// Onde o jogo decide quem atualiza no quadro, e como a função começa nesta versão.
const CHOOSE: u64 = 0x8D_DFA0;
const CODE: [u8; 16] = [
    0x48, 0x8B, 0xC4, 0x55, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48, 0x8D,
];
const ACTIVE: u64 = 0x1A08;
const ALWAYS: u8 = 2;
/// Até onde os inimigos em volta de um amigo ficam acordados: a distância em que o jogo os mantém em volta da pessoa.
const AROUND_M: f32 = 40.0;

/// A lista de quem os inimigos podem ver, ouvir e atacar. O jogo a refaz de tempos em tempos só com a pessoa e as criaturas do mapa: um amigo
/// criado aqui fica fora dela, e nenhum inimigo o enxerga. Ele entra logo depois de cada vez que ela é refeita.
const TARGETS: u64 = 0x41_79B0;
const TARGETS_CODE: [u8; 16] = [
    0x40, 0x56, 0x48, 0x83, 0xEC, 0x40, 0x0F, 0x29, 0x74, 0x24, 0x20, 0x48, 0x8B, 0xF1, 0x0F, 0x28,
];
/// A função do jogo que acrescenta um personagem à lista. Quem sai do mundo é tirado por ele mesmo.
const ADD: u64 = 0x41_84B0;
const ADD_CODE: [u8; 10] = [0x48, 0x89, 0x5C, 0x24, 0x08, 0x57, 0x48, 0x83, 0xEC, 0x20];
const TARGETS_MOST: u64 = 4096;

type Targets = unsafe extern "system" fn(usize, f32);
type Add = unsafe extern "system" fn(usize, *const u64);
type Choose = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static TARGETS_ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// Quem estava bem longe só é olhado de novo a cada tantos quadros (um quarto de segundo), cada um na sua vez: são centenas no mapa.
const TURNS: u64 = 16;
const FAR_M: f32 = AROUND_M + 15.0;

#[derive(Default)]
struct Far {
    frame: u64,
    who: HashSet<u64>,
}

impl Far {
    /// Este fica para outro quadro.
    fn waits(&self, chr: u64) -> bool {
        // Os endereços vêm alinhados: os bits de baixo são iguais.
        self.who.contains(&chr) && (chr >> 6) % TURNS != self.frame % TURNS
    }

    fn saw(&mut self, chr: u64, far: bool) {
        if far {
            self.who.insert(chr);
        } else {
            self.who.remove(&chr);
        }
    }
}

thread_local! {
    static FAR: RefCell<Far> = RefCell::new(Far::default());
}

/// Os amigos e quem está em volta deles.
fn awake<M: Memory>(m: &M, all: u64, far: &mut Far) -> Vec<u64> {
    let mut who = world::friends(m, all);
    let places: Vec<_> = who.iter().filter_map(|f| world::where_is(m, *f)).collect();
    if places.is_empty() {
        return who;
    }
    far.frame += 1;
    // Quem saiu do mundo não fica na conta para sempre.
    if far.frame.is_multiple_of(600) {
        far.who.clear();
    }
    let near = |chr| {
        if far.waits(chr) {
            return false;
        }
        let Some(at) = world::where_is(m, chr) else {
            return false;
        };
        let apart = (places.iter())
            .map(|p| world::distance(*p, at))
            .fold(f32::MAX, f32::min);
        far.saw(chr, apart > FAR_M);
        apart <= AROUND_M
    };
    who.extend(world::present(m, all, near));
    who
}

unsafe extern "system" fn choose(all: usize, b: usize, c: usize, d: usize) -> usize {
    let time = spent::AWAKE.start();
    let m = &ProcessMemory;
    let ours = !spent::still();
    for friend in ours
        .then(|| world::friends(m, all as u64))
        .into_iter()
        .flatten()
    {
        if let Some(id) = m.u32(friend + world::CHR_HANDLE) {
            gentle::keep(friend, id);
        }
    }
    if ours {
        gentle::keep_copies();
    }
    for chr in ours
        .then(|| FAR.with_borrow_mut(|far| awake(m, all as u64, far)))
        .into_iter()
        .flatten()
    {
        if let Some([now]) = m.array::<1>(chr + ACTIVE)
            && now & ALWAYS == 0
        {
            m.write(chr + ACTIVE, &[now | ALWAYS]);
        }
    }
    drop(time);
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    unsafe { std::mem::transmute::<usize, Choose>(ORIGINAL.load(Acquire))(all, b, c, d) }
}

/// Os amigos que ainda não estão na lista de alvos.
fn missing<M: Memory>(m: &M, list: u64, friends: Vec<u64>) -> Vec<u64> {
    let (first, end) = (m.ptr(list), m.ptr(list + 8));
    let listed: Vec<u64> = match (first, end) {
        (Some(first), Some(end)) if end >= first && (end - first) / 8 <= TARGETS_MOST => {
            let all = m.block(first, (end - first) as usize).unwrap_or_default();
            let each = all.as_chunks::<8>().0.iter();
            each.map(|b| u64::from_le_bytes(*b)).collect()
        }
        _ => return Vec::new(),
    };
    (friends.into_iter())
        .filter(|f| !listed.contains(f))
        .collect()
}

unsafe extern "system" fn targets(list: usize, seconds: f32) {
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    unsafe {
        std::mem::transmute::<usize, Targets>(TARGETS_ORIGINAL.load(Acquire))(list, seconds);
    }
    if spent::still() {
        return;
    }
    let _time = spent::TARGETS.start();
    let m = &ProcessMemory;
    let base = module_base();
    let Some(all) = objects::get(objects::WORLD) else {
        return;
    };
    for friend in missing(m, list as u64, world::friends(m, all)) {
        // SAFETY: função conferida pelo começo em `start`, na mesma thread em que o jogo mexe na lista; ela copia o endereço.
        unsafe { std::mem::transmute::<usize, Add>((base + ADD) as usize)(list, &friend) };
    }
}

/// Uma vez; sem amigos no mundo, não muda nada.
pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let base = module_base();
        hook(base + CHOOSE, CODE, choose as Choose as usize, &ORIGINAL);
        if ProcessMemory.array::<10>(base + ADD) == Some(ADD_CODE) {
            let to = targets as Targets as usize;
            hook(base + TARGETS, TARGETS_CODE, to, &TARGETS_ORIGINAL);
        } else {
            tracing::warn!("os inimigos não veem os amigos: esta versão do jogo é outra");
        }
    });
}

pub fn hook(at: u64, code: [u8; 16], to: usize, original: &'static AtomicUsize) -> bool {
    if ProcessMemory.array::<16>(at) != Some(code) {
        tracing::warn!("função {at:#x} sem gancho: esta versão do jogo é outra");
        return false;
    }
    // SAFETY: função conferida pelo começo; o desvio passa adiante os mesmos argumentos.
    let done = unsafe {
        InlineHook::new(at as usize, to).and_then(|mut hook| {
            original.store(hook.trampoline(), Release);
            hook.install()?;
            std::mem::forget(hook);
            Ok(())
        })
    };
    if let Err(e) = &done {
        tracing::warn!("função {at:#x} sem gancho: {e}");
    }
    done.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn only_friends_out_of_the_list_enter_it() {
        let m = Fake::new(0x1000);
        let (list, first) = (BASE + 0x100, BASE + 0x200);
        assert!(missing(&m, list, vec![BASE + 8]).is_empty()); // o jogo ainda não fez a lista
        m.pointer(list, first);
        m.pointer(list + 8, first + 16);
        m.pointer(first, BASE + 0x500);
        m.pointer(first + 8, BASE + 0x600);
        let friends = vec![BASE + 0x600, BASE + 0x700];
        assert_eq!(missing(&m, list, friends), [BASE + 0x700]);
    }

    #[test]
    fn who_is_far_waits_for_its_turn_and_who_is_near_never_does() {
        let mut far = Far::default();
        let all: Vec<u64> = (0..64).map(|i| 0x7000_0000 + i * 0x2140).collect();
        all.iter().for_each(|chr| far.saw(*chr, true));
        let mut looked = vec![0; all.len()];
        for frame in 0..TURNS {
            far.frame = frame;
            for (n, chr) in looked.iter_mut().zip(&all) {
                *n += u32::from(!far.waits(*chr));
            }
        }
        assert!(looked.iter().all(|n| *n == 1), "{looked:?}");
        far.saw(all[0], false);
        assert!((0..TURNS).all(|frame| {
            far.frame = frame;
            !far.waits(all[0])
        }));
    }
}

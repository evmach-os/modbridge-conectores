//! Os sorteios que decidem uma luta: qual Diácono fica com a alma, e onde o Sábio de Cristal reaparece. Cada jogo sorteava o seu, e o que um amigo
//! acertava não era o do outro. Com a sala aberta, o próximo passa a depender do anterior: os dois jogos chegam ao mesmo sem trocar mensagem.
//!
//! Os outros sorteios do jogo são de personagens comuns e ficam como estão (`conectores/darksouls3/docs/MARCAS.md`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use mb_loader::memory::module_base;

use crate::awake::hook;

/// A instrução 2003[17] dos roteiros: liga ou desliga uma marca ao acaso, da primeira à última (quem cuida das marcas, primeira, última, lado).
const DRAW: u64 = 0x47_59A0;
const CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x08, 0x48, 0x89, 0x6C, 0x24, 0x10, 0x48, 0x89, 0x74, 0x24, 0x18, 0x57,
];
type Draw = unsafe extern "C" fn(u64, u32, u32, u8);

/// As marcas dos Diáconos e as do Sábio de Cristal.
const FIGHTS: [std::ops::RangeInclusive<u32>; 2] =
    [13_504_810..=13_504_842, 13_304_870..=13_304_884];

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SHARED: AtomicBool = AtomicBool::new(false);
/// O último de cada sorteio desta luta.
static LAST: Mutex<Option<HashMap<(u32, u32), u32>>> = Mutex::new(None);

fn last<T>(f: impl FnOnce(&mut HashMap<(u32, u32), u32>) -> T) -> T {
    let mut all = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    f(all.get_or_insert_default())
}

fn common(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { common(b, a % b) }
}

/// O próximo lugar entre `many`. Passa por todos antes de repetir, porque o roteiro dos Diáconos sorteia de novo enquanto cair num morto.
fn next(before: Option<u32>, many: u32, day: u32) -> u32 {
    let Some(before) = before else {
        return day % many;
    };
    let fits = |step: &u32| common(*step, many) == 1;
    let step = (1 + day % many..).find(fits).unwrap_or(1);
    (before + step) % many
}

/// O dia, igual nos dois computadores: a ordem não é a mesma todo dia.
fn today() -> u32 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |t| (t.as_secs() / 86_400) as u32)
}

fn ours(first: u32, end: u32) -> bool {
    first <= end && (FIGHTS.iter()).any(|f| f.contains(&first) && f.contains(&end))
}

unsafe extern "C" fn draw(flags: u64, first: u32, end: u32, on: u8) {
    let (mut from, mut to) = (first, end);
    if on != 0 && SHARED.load(Acquire) && ours(first, end) {
        let one = last(|all| {
            let one = next(all.get(&(first, end)).copied(), end - first + 1, today());
            all.insert((first, end), one);
            first + one
        });
        tracing::info!("sorteio de {first} a {end}: {one}, o mesmo nos jogos da sala");
        // De uma marca a ela mesma, o sorteio do jogo só tem uma saída.
        (from, to) = (one, one);
    }
    // SAFETY: a função do próprio jogo, com os argumentos dela.
    unsafe { std::mem::transmute::<usize, Draw>(ORIGINAL.load(Acquire))(flags, from, to, on) }
}

/// Uma vez.
pub fn start() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        hook(module_base() + DRAW, CODE, draw as Draw as usize, &ORIGINAL);
    });
}

/// Sem a sala aberta, o acaso do jogo.
pub fn share(open: bool) {
    SHARED.store(open, Release);
}

/// O jogo está carregando: a luta recomeça.
pub fn forget() {
    last(HashMap::clear);
}

/// Só para as provas: o sorteio, pelo caminho do jogo.
#[cfg(debug_assertions)]
pub fn try_one(first: u32, end: u32) {
    const MANAGER: u64 = 0x475_1B08;
    use mb_loader::memory::Memory;
    // Sem sala aberta, a cada passo a regra é desligada.
    share(true);
    if let Some(flags) = mb_loader::memory::ProcessMemory.ptr(module_base() + MANAGER) {
        // SAFETY: só nas provas: a função do jogo, com o objeto das marcas dele.
        unsafe {
            std::mem::transmute::<usize, Draw>((module_base() + DRAW) as usize)(
                flags, first, end, 1,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_one_comes_before_any_repeats() {
        for many in [3, 15, 33] {
            for day in 20_000..20_040 {
                let mut seen = std::collections::HashSet::new();
                let mut one = None;
                for _ in 0..many {
                    one = Some(next(one, many, day));
                    assert!(seen.insert(one), "{many} no dia {day}");
                }
            }
        }
    }

    #[test]
    fn only_the_two_fights_are_shared() {
        assert!(ours(13_504_810, 13_504_842) && ours(13_304_873, 13_304_875));
        assert!(!ours(74_500_185, 74_500_189) && !ours(13_105_675, 13_105_676));
        assert!(!ours(13_304_875, 13_304_873));
    }
}

//! Os itens à espera no mundo: no chão, nos baús e nos corpos. O jogo só olha a marca de recebido quando os põe lá, ao carregar o mapa;
//! quem os pega depois recebe, com a marca ligada ou não. Por isso, o que a sala entrega sai daqui na hora, pela função do próprio jogo.

use std::collections::HashSet;

use mb_loader::memory::{Memory, ProcessMemory, module_base};

/// Tira um item do mundo, como quando a pessoa o pega: (itens do mapa, número dele, liga a marca). A entrega é outra função.
const TAKE: u64 = 0x7C_4670;
const TAKE_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x08, 0x48, 0x89, 0x74, 0x24, 0x18, 0x89, 0x54, 0x24, 0x10, 0x57, 0x48,
];
/// Nos itens do mapa: os largados no chão, os dos objetos (o brilho no chão, os baús) e os dos corpos.
const LISTS: [u64; 3] = [0x18, 0x28, 0x38];
// Um item à espera: o próximo da lista, o número dele, a marca de recebido e o estado.
const NUMBER: u64 = 0x20;
const FLAG: u64 = 0x28;
const STATE: u64 = 0x48;
/// A sala do próprio jogo ainda o está criando.
const UNBORN: u32 = 0x80;
/// Mais do que isto é memória estragada.
const MANY: usize = 4_096;

type Take = unsafe extern "system" fn(usize, u32, u8) -> usize;

/// O número e a marca de cada item à espera.
pub fn waiting<M: Memory>(m: &M, items: u64) -> Vec<(u32, u32)> {
    let mut all = Vec::new();
    for list in LISTS {
        let (mut next, mut seen) = (m.ptr(items + list), HashSet::new());
        while let Some(at) = next.filter(|at| seen.len() < MANY && seen.insert(*at)) {
            let one = (m.u32(at + NUMBER), m.u32(at + FLAG), m.u32(at + STATE));
            if let (Some(number), Some(flag), Some(state)) = one
                && flag as i32 > 0
                && state & UNBORN == 0
            {
                all.push((number, flag));
            }
            next = m.ptr(at);
        }
    }
    all
}

/// Tira do mundo os itens destes números. Só num quadro do jogo, e com o que [`waiting`] acabou de ler.
pub fn take(items: u64, numbers: impl IntoIterator<Item = u32>) {
    let at = module_base() + TAKE;
    if ProcessMemory.array(at) != Some(TAKE_CODE) {
        return;
    }
    for number in numbers {
        // SAFETY: função conferida pelo começo, na linha de execução do jogo; ela procura o número de novo, e não faz nada se ele já saiu.
        unsafe {
            std::mem::transmute::<usize, Take>(at as usize)(items as usize, number, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn everything_with_a_mark_is_found_once() {
        let m = Fake::new(0x4000);
        let put = |at: u64, next: u64, number: i32, flag: i32, state: i32| {
            m.pointer(at, next);
            m.number(at + NUMBER, number);
            m.number(at + FLAG, flag);
            m.number(at + STATE, state);
        };
        let at = |n: u64| BASE + 0x1000 + n * 0x100;
        m.pointer(BASE + 0x28, at(0));
        put(at(0), at(1), 0x13, 54_000_010, 0x40);
        put(at(1), at(2), 0x23, 54_000_020, 0xC0); // ainda nascendo
        put(at(2), at(0), 0x33, -1, 0x40); // sem marca; e a lista dá a volta
        m.pointer(BASE + 0x38, at(3));
        put(at(3), 0, 0x42, 54_000_010, 0);
        assert_eq!(waiting(&m, BASE), [(0x13, 54_000_010), (0x42, 54_000_010)]);
        assert!(waiting(&Fake::new(0x100), BASE).is_empty());
    }
}

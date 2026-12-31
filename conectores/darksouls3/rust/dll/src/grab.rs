//! Dois corpos presos num golpe só: o golpe pelas costas, o contra-ataque depois de aparar e o inimigo que agarra. O jogo guarda isso num
//! lugar só para todos (`ThrowNode`), com o número da linha na tabela dele. Aqui lemos o da pessoa e mandamos o jogo prender os mesmos dois no
//! mundo do amigo, pela função dele. Endereços da versão 1.15.2 (`conectores/darksouls3/docs/MARCAS.md`).

use mb_loader::memory::{Memory, ProcessMemory, module_base};

/// No personagem, o caminho até o agarrão dele.
const MODULES: u64 = 0x1F90;
const MODULE_GRAB: u64 = 0x88;
const GRAB_NODE: u64 = 0x28;
/// No agarrão: de quem é, a linha, o que ele faz e quem é o outro.
const NODE_WHO: u64 = 0x00;
const NODE_LINE: u64 = 0x10;
const NODE_ROLE: u64 = 0x18;
const NODE_OTHER: u64 = 0x20;
const HOLDS: u8 = 1;
const HELD: u8 = 2;
/// Que corpo cada um tem, para a tabela dos agarrões; é o que as duas primeiras casas da linha dizem.
const CHR_BODY: u64 = 0x6C;

/// Prende dois personagens: (quem agarra, quem é agarrado, a linha, 0, 0, -1), como o jogo a chama depois de escolher sozinho.
const START: u64 = 0x5F_B0C0;
const START_CODE: [u8; 16] = [
    0x48, 0x83, 0xEC, 0x48, 0x8B, 0x44, 0x24, 0x78, 0x89, 0x44, 0x24, 0x30, 0x0F, 0xB6, 0x44, 0x24,
];
/// Quem cuida de todos os agarrões: sem ele, a função não pode ser chamada.
const KEEPER: u64 = 0x475_A7A8;
/// A linha de um número.
const LINE: u64 = 0x7F_73C0;
const LINE_CODE: [u8; 16] = [
    0x8B, 0xD1, 0x48, 0x8B, 0x0D, 0xBF, 0xC2, 0xF7, 0x03, 0x48, 0x85, 0xC9, 0x0F, 0x85, 0x4E, 0x01,
];

/// Quem está preso morre ali mesmo: (o agarrão do personagem). É o que o próprio jogo chama quando o golpe mata; sem isto, a vítima se levanta
/// do golpe e só então morre.
const DIES: u64 = 0x9E_C2D0;
const DIES_CODE: [u8; 16] = [
    0x40, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x41, 0x28, 0x48, 0x8B, 0xF9, 0x48, 0x85, 0xC0,
];

/// Preso em alguém agora.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    pub number: u32,
    pub holds: bool,
    /// O outro, pelo número dele no mundo.
    pub other: u32,
}

fn node<M: Memory>(m: &M, chr: u64) -> Option<u64> {
    let grab = m.ptr(m.ptr(chr + MODULES)? + MODULE_GRAB)?;
    let node = m.ptr(grab + GRAB_NODE)?;
    // O próprio agarrão diz de quem é: se não bate, esta versão do jogo é outra.
    (m.ptr(node + NODE_WHO) == Some(chr)).then_some(node)
}

pub fn read<M: Memory>(m: &M, chr: u64) -> Option<Held> {
    let node = node(m, chr)?;
    let [role] = m.array::<1>(node + NODE_ROLE)?;
    let number = m.u32(node + NODE_LINE)?;
    let other = m.u32(node + NODE_OTHER)?;
    let fine = matches!(role, HOLDS | HELD) && i32::try_from(number).is_ok();
    fine.then_some(Held {
        number,
        holds: role == HOLDS,
        other,
    })
}

/// Manda o jogo prender os dois. Falso = ele não pode: um deles já está preso, ou a linha não é para estes corpos.
///
/// # Safety
/// Num quadro do jogo, com os dois personagens achados agora.
pub unsafe fn start(holder: u64, taken: u64, number: u32) -> bool {
    type Line = unsafe extern "system" fn(u32) -> usize;
    type Start = unsafe extern "system" fn(usize, usize, u32, u8, u8, i32) -> i32;
    let (m, base) = (&ProcessMemory, module_base());
    if m.array::<16>(base + START) != Some(START_CODE)
        || m.array::<16>(base + LINE) != Some(LINE_CODE)
        || m.ptr(base + KEEPER).is_none()
    {
        return false;
    }
    let free = |chr| node(m, chr).filter(|n| m.array::<1>(n + NODE_ROLE) == Some([0]));
    let Some((a, b)) = free(holder).zip(free(taken)) else {
        return false;
    };
    // SAFETY: a função foi conferida pelo começo, e só lê a tabela.
    let line = unsafe { std::mem::transmute::<usize, Line>((base + LINE) as usize)(number) } as u64;
    let bodies = [m.u32(holder + CHR_BODY), m.u32(taken + CHR_BODY)];
    if bodies.contains(&None) || bodies != [m.u32(line), m.u32(line + 4)] {
        return false;
    }
    // SAFETY: conferida pelo começo; os dois agarrões são destes personagens, estão livres, e a linha é para os corpos deles.
    let done = unsafe {
        std::mem::transmute::<usize, Start>((base + START) as usize)(
            a as usize, b as usize, number, 0, 0, -1,
        )
    };
    done != -1
}

/// A vida dele acabou enquanto estava preso: fica no chão. Falso = ele não está preso.
///
/// # Safety
/// Num quadro do jogo, com o personagem achado agora.
pub unsafe fn dies(chr: u64) -> bool {
    type Dies = unsafe extern "system" fn(usize);
    let (m, at) = (&ProcessMemory, module_base() + DIES);
    let held = read(m, chr).is_some_and(|h| !h.holds);
    let grab = m
        .ptr(chr + MODULES)
        .and_then(|all| m.ptr(all + MODULE_GRAB));
    let Some(grab) = grab.filter(|_| held && m.array::<16>(at) == Some(DIES_CODE)) else {
        return false;
    };
    // SAFETY: conferida pelo começo; o agarrão é deste personagem, que está preso agora.
    unsafe { std::mem::transmute::<usize, Dies>(at as usize)(grab as usize) };
    true
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn who_is_held_and_by_what() {
        let m = Fake::new(0x4000);
        let (modules, grab, node) = (BASE + 0x2800, BASE + 0x3000, BASE + 0x3400);
        assert_eq!(read(&m, BASE), None);
        m.pointer(BASE + MODULES, modules);
        m.pointer(modules + MODULE_GRAB, grab);
        m.pointer(grab + GRAB_NODE, node);
        m.number(node + NODE_LINE, 110_080);
        m.number(node + NODE_OTHER, 0x77);
        m.number(node + NODE_ROLE, 1);
        assert_eq!(read(&m, BASE), None, "o agarrão é de outro");
        m.pointer(node + NODE_WHO, BASE);
        let held = |holds| Held {
            number: 110_080,
            holds,
            other: 0x77,
        };
        assert_eq!(read(&m, BASE), Some(held(true)));
        m.number(node + NODE_ROLE, 2);
        assert_eq!(read(&m, BASE), Some(held(false)));
        for free in [0, 6] {
            m.number(node + NODE_ROLE, free);
            assert_eq!(read(&m, BASE), None);
        }
    }
}

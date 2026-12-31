//! Trocar para onde vai uma chamada só, num lugar só: a função chamada segue a mesma para o resto do jogo.

use mb_loader::memory::{Memory, ProcessMemory, module_base};

/// Uma chamada: onde ela está, para onde vai hoje e para onde deve ir. Os dois primeiros a partir do começo do jogo.
pub struct Call {
    pub at: u64,
    pub to: u64,
    pub ours: usize,
}

/// Troca todas, ou nenhuma: basta uma não ser a que conhecemos.
pub fn redirect(calls: &[Call]) -> bool {
    let base = module_base();
    let known = calls
        .iter()
        .all(|c| target(base + c.at) == Some(base + c.to));
    known
        && calls.iter().all(|c| {
            let far = (c.ours as u32).wrapping_sub((base + c.at) as u32 + 5);
            ProcessMemory.write(base + c.at + 1, &far.to_le_bytes())
        })
}

/// Para onde vai o salto escrito em `at`.
fn jump(at: u64, code: [u8; 5]) -> Option<u64> {
    let [0xE8 | 0xE9, a, b, c, d] = code else {
        return None;
    };
    Some((at + 5).wrapping_add_signed(i64::from(i32::from_le_bytes([a, b, c, d]))))
}

/// O mesmo, passando pelo atalho que o compilador do jogo pôs no meio.
fn target(at: u64) -> Option<u64> {
    let to = jump(at, ProcessMemory.array(at)?)?;
    let code: [u8; 5] = ProcessMemory.array(to)?;
    if code[0] == 0xE9 {
        jump(to, code)
    } else {
        Some(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_followed_both_ways() {
        assert_eq!(jump(0x1000, [0xE8, 0xFB, 0xFF, 0xFF, 0xFF]), Some(0x1000));
        assert_eq!(jump(0x1000, [0xE9, 0x10, 0, 0, 0]), Some(0x1015));
        assert_eq!(jump(0x1000, [0x90, 0, 0, 0, 0]), None);
    }
}

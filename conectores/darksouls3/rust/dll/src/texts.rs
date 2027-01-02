//! Os nomes que o próprio jogo mostra, no idioma em que a pessoa joga.

use mb_loader::memory::{Memory, u32_at};

/// Tabelas de nomes no jogo e nas duas expansões: a mesma lista, em três lugares.
pub const GOODS: [u64; 3] = [10, 210, 250];
pub const WEAPONS: [u64; 3] = [11, 211, 251];
pub const ARMOR: [u64; 3] = [12, 212, 252];
pub const RINGS: [u64; 3] = [13, 213, 253];
pub const SPELLS: [u64; 3] = [14, 214, 254];
pub const PEOPLE: [u64; 3] = [18, 215, 255];
pub const PLACES: [u64; 3] = [19, 216, 256];
pub const BONFIRES: [u64; 3] = [200, 232, 272];

const TABLES: u64 = 0x08;
const COUNT: u64 = 512;
// Uma tabela: quantas faixas de códigos, onde estão os textos e as faixas.
const TABLE_RANGES: u64 = 0x0C;
const TABLE_TEXTS: u64 = 0x18;
const TABLE_FIRST: u64 = 0x28;
const RANGE: usize = 16;
const MANY: u32 = 100_000;
const LONGEST: u64 = 128;

fn letters<M: Memory>(m: &M, at: u64) -> Option<String> {
    let mut all = Vec::new();
    for i in 0..LONGEST {
        match m.array(at + i * 2).map(u16::from_le_bytes)? {
            0 => break,
            c => all.push(c),
        }
    }
    let text = String::from_utf16_lossy(&all);
    (!text.trim().is_empty()).then_some(text)
}

fn within<M: Memory>(m: &M, table: u64, id: u32) -> Option<String> {
    let count = m.u32(table + TABLE_RANGES).filter(|n| *n <= MANY)? as usize;
    let ranges = m.block(table + TABLE_FIRST, count * RANGE)?;
    let index = ranges.as_chunks::<RANGE>().0.iter().find_map(|r| {
        let (index, first, last) = (u32_at(r, 0)?, u32_at(r, 4)?, u32_at(r, 8)?);
        (first..=last).contains(&id).then(|| index + (id - first))
    })?;
    let at = m.u64(m.ptr(table + TABLE_TEXTS)? + u64::from(index) * 8)?;
    // O texto é contado do começo da tabela; zero = sem nome.
    letters(
        m,
        if at < table {
            (at != 0).then_some(table + at)?
        } else {
            at
        },
    )
}

/// O texto `id`, procurado nas tabelas `kinds`. `texts` = o repositório de textos do jogo.
pub fn find<M: Memory>(m: &M, texts: u64, kinds: [u64; 3], id: u32) -> Option<String> {
    let all = m.ptr(m.ptr(texts + TABLES)?)?;
    kinds
        .iter()
        .filter(|k| **k < COUNT)
        .find_map(|k| within(m, m.ptr(all + k * 8)?, id))
}

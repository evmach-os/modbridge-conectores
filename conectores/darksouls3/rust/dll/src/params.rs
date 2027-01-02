//! As tabelas de números do jogo ("parâmetros"): de quem é cada nome e quais fogueiras existem.

use std::collections::{HashMap, HashSet};

use mb_loader::memory::{Memory, i32_at, u32_at, u64_at};

use crate::texts;

/// Onde cada tabela está no repositório.
pub const WEAPONS: u64 = 0x70;
/// O dano de cada golpe de uma pessoa (`AtkParam_Pc`), e o que liga um golpe a ele (`BehaviorParam_PC`).
pub const BLOWS: u64 = 0x2B0;
pub const LINKS: u64 = 0x418;
pub const ARMORS: u64 = 0xB8;
pub const SPELLS: u64 = 0x460;
pub const EFFECTS: u64 = 0x4A8;
/// Os avisos de botão ("Descansar na fogueira").
pub const BUTTONS: u64 = 0xAD8;
/// Os tipos de personagem.
pub const PEOPLE: u64 = 0x220;
/// O equilíbrio para mais de uma pessoa (`MultiPlayCorrectionParam`).
pub const SHARES: u64 = 0x1588;
/// Em que ponto do corpo cada arma se prende, na mão e guardada (`WepAbsorpPosParam`).
pub const PLACES: u64 = 0x12B8;
const BONFIRES: u64 = 0xF10;
/// Como cada tipo de personagem pensa.
const MINDS: u64 = 0x2F8;

const HOLDER_FILE: u64 = 0x68;
// O arquivo de uma tabela: a quantidade de linhas e a lista delas, com o código e onde a linha começa.
const FILE_COUNT: u64 = 0x08;
const FILE_LINES: u64 = 0x40;
const LINE: usize = 24;
const LINE_AT: usize = 8;

const PERSON_NAME: u64 = 0x08;

/// Uma fogueira do jogo.
#[derive(Clone, Debug, PartialEq)]
pub struct Bonfire {
    /// A marca que liga quando ela é acesa.
    pub flag: u32,
    pub entity: u32,
    pub name: u32,
}

/// Código e endereço de cada linha.
fn lines<M: Memory>(m: &M, params: u64, table: u64) -> Option<Vec<(u32, u64)>> {
    let holder = m.ptr(params + table)?;
    let file = m.ptr(m.ptr(holder + HOLDER_FILE)? + HOLDER_FILE)?;
    let [_, _, low, high] = m.array::<4>(file + FILE_COUNT)?;
    let count = usize::from(u16::from_le_bytes([low, high]));
    let block = m.block(file + FILE_LINES, count * LINE)?;
    let all = block.as_chunks::<LINE>().0.iter();
    Some(
        all.filter_map(|l| Some((u32_at(l, 0)?, file + u64_at(l, LINE_AT)?)))
            .collect(),
    )
}

/// O tipo de movimento de uma arma (`wepmotionCategory`): é ele que começa o número das animações dela.
const WEAPON_MOTION: u64 = 0xE3;

/// A habilidade de uma arma (`swordArtsParamId`).
const WEAPON_SKILL: u64 = 0x194;
/// As dos escudos que têm golpe de escudo próprio. Os outros aparam, ou usam a habilidade da arma da direita.
const BASHES: [u32; 6] = [3200, 3201, 3300, 3301, 3330, 3400];

/// A habilidade desta arma é bater com o escudo?
pub fn is_basher<M: Memory>(m: &M, params: u64, weapon: u32) -> bool {
    let row = self::weapon(m, params, weapon);
    let skill = row.and_then(|row| m.u32(row + WEAPON_SKILL));
    skill.is_some_and(|s| BASHES.contains(&s))
}

#[cfg(debug_assertions)]
pub fn all_weapons<M: Memory>(m: &M, params: u64) -> Option<Vec<(u32, u64)>> {
    lines(m, params, WEAPONS)
}

/// A linha de uma arma, pelo código dela com ou sem reforço.
pub fn weapon<M: Memory>(m: &M, params: u64, weapon: u32) -> Option<u64> {
    line(m, params, WEAPONS, weapon / 10_000 * 10_000)
}

/// A família de uma arma, pelo código dela com ou sem reforço.
pub fn family<M: Memory>(m: &M, params: u64, weapon: u32) -> Option<u8> {
    let row = self::weapon(m, params, weapon)?;
    let [family] = m.array::<1>(row + WEAPON_MOTION)?;
    Some(family)
}

/// A variação de todos os cajados. Talismãs, sinos e chamas são da mesma família, com outras.
const STAFFS: u32 = 0x1005;

/// É um cajado?
pub fn is_staff<M: Memory>(m: &M, params: u64, weapon: u32) -> bool {
    self::weapon(m, params, weapon).and_then(|row| m.u32(row)) == Some(STAFFS)
}

/// Os códigos que uma tabela tem.
pub fn ids<M: Memory>(m: &M, params: u64, table: u64) -> Option<HashSet<u32>> {
    let all = lines(m, params, table)?.into_iter();
    Some(all.map(|(id, _)| id).collect())
}

/// Onde está cada linha de uma tabela.
pub fn places<M: Memory>(m: &M, params: u64, table: u64) -> Option<HashMap<u32, u64>> {
    Some(lines(m, params, table)?.into_iter().collect())
}

/// Onde está uma linha.
pub fn line<M: Memory>(m: &M, params: u64, table: u64, id: u32) -> Option<u64> {
    let all = lines(m, params, table)?;
    all.iter().find(|(line, _)| *line == id).map(|(_, at)| *at)
}

/// Os personagens que têm nome: o código de cada um e o código do texto.
pub fn people<M: Memory>(m: &M, params: u64) -> Option<Vec<(u32, u32)>> {
    let all = lines(m, params, PEOPLE)?.into_iter();
    let all: Vec<_> = all
        .filter_map(|(id, at)| Some((id, m.u32(at + PERSON_NAME)?)))
        .filter(|(_, name)| (1..u32::MAX).contains(name))
        .collect();
    (!all.is_empty()).then_some(all)
}

pub fn bonfires<M: Memory>(m: &M, params: u64) -> Option<Vec<Bonfire>> {
    let all = lines(m, params, BONFIRES)?.into_iter();
    let all: Vec<_> = all
        .filter_map(|(_, at)| {
            let line = m.block(at, 12)?;
            let number = |i: usize| i32_at(&line, i * 4).and_then(|v| u32::try_from(v).ok());
            Some(Bonfire {
                flag: number(0).filter(|f| *f > 0)?,
                entity: number(1)?,
                name: number(2)?,
            })
        })
        .collect();
    (!all.is_empty()).then_some(all)
}

/// Como pensa um personagem deste tipo; `None` = o jogo não tem o tipo. O mapa é que diz qual é a de cada um, mas a de mesmo número quase
/// sempre existe; sem ela, a mais simples.
pub fn mind<M: Memory>(m: &M, params: u64, kind: u32) -> Option<u32> {
    (lines(m, params, PEOPLE)?.iter()).find(|(id, _)| *id == kind)?;
    let minds = lines(m, params, MINDS)?;
    let same = minds.iter().find(|(id, _)| *id == kind);
    same.or(minds.first()).map(|(id, _)| *id)
}

pub fn person<M: Memory>(m: &M, texts: u64, name: u32) -> Option<String> {
    let text = texts::find(m, texts, texts::PEOPLE, name)?;
    Some(text.trim().to_string())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    /// Uma tabela com linhas de até 0x100 bytes, a partir de `room`.
    pub fn table(m: &Fake, at: u64, room: u64, rows: &[(u32, &[(u64, i32)])]) {
        let (inner, file) = (room + 0x100, room + 0x200);
        m.pointer(at, room);
        m.pointer(room + HOLDER_FILE, inner);
        m.pointer(inner + HOLDER_FILE, file);
        m.put(file + FILE_COUNT + 2, &(rows.len() as u16).to_le_bytes());
        for (i, (id, fields)) in rows.iter().enumerate() {
            let head = file + FILE_LINES + (i * LINE) as u64;
            let to = 0x400 + i as u64 * 0x100;
            m.number(head, *id as i32);
            m.pointer(head + LINE_AT as u64, to);
            for (field, v) in *fields {
                m.number(file + to + field, *v);
            }
        }
    }

    pub fn world(m: &Fake, params: u64) {
        let people: &[(u32, &[(u64, i32)])] = &[
            (100, &[(PERSON_NAME, 0)]),
            (511_000, &[(PERSON_NAME, 905_110)]),
        ];
        table(m, params + PEOPLE, params + 0x2000, people);
        let fires: &[(u32, &[(u64, i32)])] = &[
            (1, &[(0, 14_000_001), (4, 4_001_951), (8, 211_201)]),
            (2, &[(0, 0)]),
        ];
        table(m, params + BONFIRES, params + 0x3000, fires);
        table(m, params + MINDS, params + 0x4000, &[(1, &[]), (100, &[])]);
    }

    #[test]
    fn names_and_bonfires_come_from_the_game() {
        let m = Fake::new(0x1_0000);
        world(&m, BASE);
        assert_eq!(people(&m, BASE), Some(vec![(511_000, 905_110)]));
        let fire = Bonfire {
            flag: 14_000_001,
            entity: 4_001_951,
            name: 211_201,
        };
        assert_eq!(bonfires(&m, BASE), Some(vec![fire]));
        assert_eq!(people(&Fake::new(0x1000), BASE), None);
        let minds = [100, 511_000, 7].map(|kind| mind(&m, BASE, kind));
        assert_eq!(minds, [Some(100), Some(1), None]);
    }
}

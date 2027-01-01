//! O tipo de dano do golpe vem do movimento: com a ponta na frente é estocada, atravessando é corte. Só entre os tipos que a própria arma já
//! tem em algum golpe dela: um martelo não passa a estocar, nem uma rapieira a cortar. A força, a energia e o resto são os do golpe do jogo.
//!
//! O tipo muda na linha do golpe, na memória, só enquanto o gesto dura, e depois volta ao que era.

use mb_loader::memory::{Memory, u32_at};

use crate::params;
use crate::world::Write;

/// Na linha de uma arma: a variação, com que começa o número dos golpes dela.
const WEAPON_BLOWS: u64 = 0x00;
/// O número de um golpe é isto, mais a variação x 1000, mais qual deles é.
const PERSON: u32 = 100_000_000;
/// Na linha que liga o golpe ao dano: o que ela aponta (1 = um golpe) e a linha dele.
const LINK_KIND: usize = 0x08;
const LINK_BLOW: u32 = 1;
const LINK_LINE: usize = 0x0C;
/// Na linha do golpe: o tipo (1 corte, 2 pancada, 3 estocada, 4 comum), e o que se ouve e vê ao acertar (0 corte, 1 pancada, 2 estocada).
const KIND: u64 = 0x75;
const TOUCH: u64 = 0x77;
const THRUST: [u8; 2] = [3, 2];
/// Leve, forte e carregado, com uma e com duas mãos, e os de depois de recuar, rolar e correr. Ficam de fora os que prendem o inimigo.
const BLOWS: [u32; 24] = [
    0, 10, 20, 100, 105, 110, 115, 200, 210, 220, 300, 305, 310, 315, 520, 521, 530, 531, 540, 550,
    560, 570, 580, 590,
];

struct Row {
    at: u64,
    own: [u8; 2],
}

/// Os golpes da arma na mão.
pub struct Kinds {
    rows: Vec<Row>,
    thrusts: bool,
    /// O tipo de um golpe dela que não é estocada.
    cut: Option<[u8; 2]>,
    /// O tipo que está valendo agora, se não for o de cada golpe.
    now: Option<[u8; 2]>,
}

impl Kinds {
    pub fn read<M: Memory>(m: &M, tables: u64, weapon: u32) -> Option<Self> {
        let row = params::line(m, tables, params::WEAPONS, weapon / 10_000 * 10_000)?;
        let own = m.u32(row + WEAPON_BLOWS)?;
        let links = params::places(m, tables, params::LINKS)?;
        let blows = params::places(m, tables, params::BLOWS)?;
        let find = |variation: u32, blow: u32| {
            let link = links.get(&(PERSON + variation * 1000 + blow))?;
            let link = m.block(*link, 0x10)?;
            let at = *blows.get(&u32_at(&link, LINK_LINE)?)?;
            (u32_at(&link, LINK_KIND)? & 0xFF == LINK_BLOW).then_some(at)
        };
        let rows: Vec<Row> = BLOWS
            .iter()
            // O golpe que a variação não tem é o da família dela.
            .filter_map(|b| find(own, *b).or_else(|| find(own / 100 * 100, *b)))
            .filter_map(|at| {
                let [kind] = m.array::<1>(at + KIND)?;
                let [touch] = m.array::<1>(at + TOUCH)?;
                let own = [kind, touch];
                (1..=4).contains(&kind).then_some(Row { at, own })
            })
            .collect();
        let cut = rows.iter().map(|r| r.own).find(|k| k[0] != THRUST[0]);
        Some(Self {
            thrusts: rows.iter().any(|r| r.own[0] == THRUST[0]),
            cut,
            rows,
            now: None,
        })
    }

    /// O golpe que vem aí: uma estocada, um corte, ou (`None`) o que o jogo quiser. Devolve o que gravar.
    pub fn choose(&mut self, thrust: Option<bool>) -> Vec<Write> {
        let wanted = match thrust {
            Some(true) => (self.thrusts && self.cut.is_some()).then_some(THRUST),
            Some(false) => self.cut.filter(|_| self.thrusts),
            None => None,
        };
        if wanted == self.now {
            return Vec::new();
        }
        self.now = wanted;
        let kind = |r: &Row| match wanted {
            // Um corte só muda o golpe que era estocada.
            Some(k) if k != THRUST && r.own[0] != THRUST[0] => r.own,
            Some(k) => k,
            None => r.own,
        };
        let each = |r: &Row| {
            let [a, b] = kind(r);
            [(r.at + KIND, vec![a]), (r.at + TOUCH, vec![b])]
        };
        self.rows.iter().flat_map(each).collect()
    }

    /// Para quem testa.
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    pub fn told(&self) -> String {
        let (rows, thrusts) = (self.rows.len(), self.thrusts);
        format!(
            "{rows} golpes, estoca {thrusts}, corte {:?}, agora {:?}",
            self.cut, self.now
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    /// Uma arma com um golpe leve e um forte, de cada tipo dado.
    fn weapon(variation: i32, light: [u8; 2], heavy: [u8; 2]) -> (Fake, Kinds) {
        let m = Fake::new(0x1_0000);
        let kind = |[k, t]: [u8; 2]| [(0x74, i32::from(k) << 8 | i32::from(t) << 24)];
        let weapons: &[(u32, &[(u64, i32)])] = &[(2_010_000, &[(0, variation)])];
        params::tests::table(&m, BASE + params::WEAPONS, BASE + 0x2000, weapons);
        let (l, h) = (kind(light), kind(heavy));
        let blows: &[(u32, &[(u64, i32)])] = &[(2_300_000, &l), (2_300_100, &h)];
        params::tests::table(&m, BASE + params::BLOWS, BASE + 0x4000, blows);
        let links: &[(u32, &[(u64, i32)])] = &[
            (102_300_000, &[(8, 1), (12, 2_300_000)]),
            (102_300_100, &[(8, 1), (12, 2_300_100)]),
        ];
        params::tests::table(&m, BASE + params::LINKS, BASE + 0x6000, links);
        let kinds = Kinds::read(&m, BASE, 2_010_003).unwrap();
        (m, kinds)
    }

    fn after(m: &Fake, k: &mut Kinds, thrust: Option<bool>) -> Vec<[u8; 2]> {
        for (at, bytes) in k.choose(thrust) {
            m.put(at, &bytes);
        }
        let read = |r: &Row| [KIND, TOUCH].map(|f| m.array::<1>(r.at + f).unwrap()[0]);
        k.rows.iter().map(read).collect()
    }

    #[test]
    fn a_long_sword_cuts_and_thrusts_as_the_arm_does_and_goes_back() {
        let (m, mut k) = weapon(2300, [4, 0], [3, 2]);
        assert_eq!(after(&m, &mut k, Some(true)), [[3, 2], [3, 2]]);
        assert_eq!(after(&m, &mut k, Some(false)), [[4, 0], [4, 0]]);
        assert_eq!(after(&m, &mut k, None), [[4, 0], [3, 2]]);
        assert!(k.choose(None).is_empty(), "nada a mudar");
    }

    #[test]
    fn a_weapon_of_one_kind_keeps_it() {
        // Uma maça, e uma rapieira: a variação sem golpes próprios usa os da família.
        for own in [[2, 1], [3, 2]] {
            let (m, mut k) = weapon(2310, own, own);
            assert_eq!(after(&m, &mut k, Some(true)), [own, own]);
            assert_eq!(after(&m, &mut k, Some(false)), [own, own]);
        }
    }
}

//! Os itens que o jogo só entrega uma vez: do chão, dos baús, de um inimigo que não volta, e os itens-chave de quem conversa. A tabela de
//! lotes diz qual marca liga quando a pessoa recebe cada um; é assim que sabemos o que ela pegou, e que ela não ganha o mesmo duas vezes.
//! Quem decide o que cada um recebe é a sala (`mb-coop`); aqui só se lê a marca e se pede o lote ao próprio jogo, que mostra o item.
//!
//! O item de um chefe não passa pela sala: o jogo já o entrega quando a marca da derrota liga (`docs/MARCAS.md`). Mas só se a partida estiver
//! andando nessa hora. Aqui se confere: derrota ligada e item não recebido, por uns segundos, e o pedimos ao jogo. Sem a Espada Serpentina ou as
//! cinzas dos Lordes a história pararia.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory, module_base, u32_at, u64_at};

use crate::chests::Chests;
use crate::flags::Flags;
use crate::{frame, objects, open, texts, treasure};

/// O jogo entrega um lote à pessoa: (itens do mapa, lote, só no próprio mundo).
const AWARD: u64 = 0x7C_10F0;
const AWARD_CODE: [u8; 16] = [
    0x48, 0x8B, 0xC4, 0x55, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48, 0x8D,
];
/// A variável com os itens do mapa.
const MAP_ITEMS: u64 = 0x476_9240;

// As tabelas de lotes e de bens, e o arquivo de uma tabela (o mesmo de `params.rs`).
const LOTS: u64 = 0x5C8;
const GOODS: u64 = 0x148;
const FILE: u64 = 0x68;
const FILE_COUNT: u64 = 0x0A;
const FILE_LINES: u64 = 0x40;
const LINE: usize = 24;
// Um lote: oito itens possíveis, o tipo de cada um e a marca de recebido.
const LOT_SIZE: usize = 0x84;
const LOT_KINDS: usize = 0x20;
const LOT_FLAG: usize = 0x80;
const KIND_GOODS: u32 = 0x4000_0000;
/// De um bem: que tipo ele é, e o dos itens-chave.
const GOODS_TYPE: u64 = 0x3A;
const KEY_ITEM: u8 = 1;
/// Daqui para cima, os lotes são de mapas e de inimigos; abaixo, de chefes, pactos e conversas.
const OF_MAPS: u32 = 3_000_000;
const OF_TALKS: u32 = 3_000;

/// A marca da derrota de cada chefe e o primeiro lote dele: o que o roteiro comum `970` recebe. A marca de recebido é o lote mais 50.000.000.
const BOSSES: [(u32, u32); 25] = [
    (13_000_800, 2_000),
    (13_000_890, 2_010),
    (13_000_830, 2_020),
    (13_010_800, 2_030),
    (13_410_830, 2_040),
    (13_100_800, 2_060),
    (13_200_800, 2_070),
    (13_200_850, 2_080),
    (13_300_850, 2_090),
    (13_300_800, 2_100),
    (13_500_800, 2_110),
    (13_700_850, 2_120),
    (13_700_800, 2_130),
    (13_800_800, 2_140),
    (13_800_830, 2_150),
    (13_900_800, 2_170),
    (14_000_800, 2_180),
    (14_000_830, 2_190),
    (14_100_800, 2_200),
    (14_500_800, 2_300),
    (14_500_860, 2_310),
    (15_000_800, 2_330),
    (15_100_800, 2_340),
    (15_100_850, 2_350),
    (15_110_800, 2_360),
];
const RECEIVED: u32 = 50_000_000;
/// O roteiro do jogo leva uns segundos para entregar. Só depois disto o item é dado por perdido.
const LATE: Duration = Duration::from_secs(15);

/// Os chefes já derrotados cujo item a pessoa ainda não recebeu: (marca de recebido, lote).
fn missing(is_on: impl Fn(u32) -> Option<bool>) -> Vec<(u32, u32)> {
    let owed = BOSSES
        .iter()
        .map(|(boss, lot)| (*boss, lot + RECEIVED, *lot));
    owed.filter(|(boss, got, _)| is_on(*boss) == Some(true) && is_on(*got) == Some(false))
        .map(|(_, got, lot)| (got, lot))
        .collect()
}

/// Um item de entrega única: a marca de recebido é o nome dele na sala.
#[derive(Clone, Debug, PartialEq)]
struct Gift {
    lot: u32,
    kind: u32,
    item: u32,
}

fn lines<M: Memory>(m: &M, params: u64, table: u64) -> Option<Vec<(u32, u64)>> {
    let file = m.ptr(m.ptr(m.ptr(params + table)? + FILE)? + FILE)?;
    let count = usize::from(u16::from_le_bytes(m.array(file + FILE_COUNT)?));
    let block = m.block(file + FILE_LINES, count * LINE)?;
    let all = block.as_chunks::<LINE>().0.iter();
    all.map(|l| Some((u32_at(l, 0)?, file + u64_at(l, 8)?)))
        .collect()
}

/// As marcas que valem: as de um mapa do jogo ou as gerais, de oito algarismos. As curtas são da pessoa (anéis de pacto, frascos).
fn is_shared(flag: u32) -> bool {
    let area = flag / 100_000 % 100;
    flag / 10_000_000 == 5 && (area == 0 || (30..90).contains(&area))
}

fn list<M: Memory>(m: &M, params: u64) -> Option<HashMap<u32, Gift>> {
    let keys: Vec<u32> = lines(m, params, GOODS)?
        .into_iter()
        .filter(|(_, at)| m.array(at + GOODS_TYPE) == Some([KEY_ITEM]))
        .map(|(id, _)| id)
        .collect();
    let mut all = HashMap::new();
    for (lot, at) in lines(m, params, LOTS)? {
        let row = m.block(at, LOT_SIZE)?;
        let flag = u32_at(&row, LOT_FLAG).filter(|f| is_shared(*f));
        let slot = |i: usize| {
            let item = u32_at(&row, i * 4).filter(|n| (1..u32::MAX).contains(n))?;
            Some((u32_at(&row, LOT_KINDS + i * 4)?, item))
        };
        let Some((flag, (kind, item))) = flag.zip((0..8).find_map(slot)) else {
            continue;
        };
        let key = kind == KIND_GOODS && keys.contains(&item);
        if lot >= OF_MAPS || key && lot >= OF_TALKS {
            // Vários lotes com a mesma marca são um só: o jogo entrega a partir do primeiro.
            let gift = all.entry(flag).or_insert(Gift { lot, kind, item });
            if lot < gift.lot {
                *gift = Gift { lot, kind, item };
            }
        }
    }
    (!all.is_empty()).then_some(all)
}

/// A marca de recebido de cada lote que tem uma.
fn marks<M: Memory>(m: &M, params: u64) -> Option<HashMap<u32, u32>> {
    let all = lines(m, params, LOTS)?.into_iter();
    let marked = all.filter_map(|(lot, at)| Some((lot, m.u32(at + LOT_FLAG as u64)?)));
    let marked: HashMap<_, _> = marked.filter(|(_, flag)| *flag as i32 > 0).collect();
    (!marked.is_empty()).then_some(marked)
}

/// Quais já foram recebidos. As marcas vêm de mil em mil: são mais de mil itens, duas vezes por segundo.
fn received<M: Memory>(m: &M, flags: &Flags<M>, all: &HashMap<u32, Gift>) -> Vec<(u32, bool)> {
    let mut words: HashMap<u32, Option<Vec<u8>>> = HashMap::new();
    let one = |id: &u32| {
        let part = words.entry(id / 1000).or_insert_with(|| {
            let first = flags.find(id / 1000 * 1000)?;
            m.block(first.at, 128)
        });
        let n = id % 1000;
        let word = u32_at(part.as_ref()?, n as usize / 32 * 4)?;
        Some((*id, word >> (31 - n % 32) & 1 == 1))
    };
    all.keys().filter_map(one).collect()
}

fn opened() -> Option<Flags<'static, ProcessMemory>> {
    let (flags, field) = (objects::get(objects::FLAGS)?, objects::get(objects::FIELD)?);
    Flags::open(&ProcessMemory, flags, field)
}

#[derive(Default)]
pub struct Gifts(HashMap<u32, Gift>, Late, Shelf);

/// Os baús, e a marca de recebido de cada lote. Vai e volta do quadro do jogo.
#[derive(Clone, Default)]
struct Shelf(Arc<Mutex<(HashMap<u32, u32>, Chests)>>);

/// Os itens de chefe que faltam, e desde quando.
#[derive(Default)]
struct Late(HashMap<u32, Instant>);

impl Late {
    /// Os que passaram da hora. O que chegou, ou outra partida, sai da conta.
    fn due(&mut self, missing: &[(u32, u32)], now: Instant) -> Vec<(u32, u32)> {
        self.0.retain(|id, _| missing.iter().any(|(m, _)| m == id));
        let late = missing.iter().filter(|(id, _)| {
            let since = *self.0.entry(*id).or_insert(now);
            now.duration_since(since) >= LATE
        });
        late.copied().collect()
    }
}

impl Gifts {
    /// `None` = carregando, ou esta versão do jogo é outra.
    pub fn read(&mut self) -> Option<Vec<(u32, bool)>> {
        if ProcessMemory.array(module_base() + AWARD) != Some(AWARD_CODE) {
            return None;
        }
        if self.0.is_empty() {
            self.0 = list(&ProcessMemory, objects::get(objects::PARAMS)?)?;
        }
        Some(received(&ProcessMemory, &opened()?, &self.0))
    }

    /// O nome que o jogo dá ao item.
    pub fn name(&self, id: u32) -> String {
        let name = self.0.get(&id).zip(objects::get(objects::TEXTS));
        let name = name.and_then(|(gift, text)| {
            let kinds = match gift.kind {
                0 => texts::WEAPONS,
                0x1000_0000 => texts::ARMOR,
                0x2000_0000 => texts::RINGS,
                KIND_GOODS => texts::GOODS,
                _ => return None,
            };
            texts::find(&ProcessMemory, text, kinds, gift.item)
        });
        let name = name.unwrap_or_default();
        match name.trim() {
            "" => "Um item".into(),
            name => name.into(),
        }
    }

    /// Entrega, num quadro do jogo, os que a pessoa ainda não tem, e os tira do mundo. O que não der agora a sala pede de novo.
    pub fn give(&self, ids: &[u32]) {
        let lots = ids.iter();
        self.award(
            lots.filter_map(|id| Some((*id, self.0.get(id)?.lot)))
                .collect(),
        );
    }

    /// Carregando: o que o jogo ainda ia entregar conta de novo.
    pub fn leave(&mut self) {
        self.1.0.clear();
    }

    /// Abre os baús cujo item a pessoa já recebeu.
    pub fn open_chests(&self) {
        let Some(table) = objects::creator() else {
            return;
        };
        let shelf = self.2.clone();
        let _ = frame::run(table, move || {
            let m = &ProcessMemory;
            let (Some(all), Some(flags)) = (open::keeper(), opened()) else {
                return;
            };
            let mut shelf = shelf.0.lock().unwrap_or_else(PoisonError::into_inner);
            let (marks, chests) = &mut *shelf;
            if marks.is_empty() {
                let read = objects::get(objects::PARAMS).and_then(|p| self::marks(m, p));
                *marks = read.unwrap_or_default();
            }
            for chest in chests.due(m, all, |lot| flags.get(*marks.get(&lot)?)) {
                // SAFETY: isto é um quadro do jogo, com a partida aberta; a função foi conferida e o objeto, lido agora.
                let done = unsafe { open::use_one(chest) };
                tracing::info!("baú do objeto {}: aberto agora: {done}", chest.index);
            }
        });
    }

    /// O item de um chefe já derrotado que o jogo não entregou. A função dele confere a marca de recebido: ninguém ganha duas vezes.
    pub fn owed_by_bosses(&mut self) {
        let Some(flags) = opened() else {
            return;
        };
        let late = self.1.due(&missing(|id| flags.get(id)), Instant::now());
        if !late.is_empty() {
            tracing::info!("item de chefe que o jogo não entregou: {late:?}");
            self.award(late);
        }
    }

    fn award(&self, lots: Vec<(u32, u32)>) {
        let Some(table) = objects::creator().filter(|_| !lots.is_empty()) else {
            return;
        };
        let _ = frame::run(table, move || {
            type Award = unsafe extern "system" fn(usize, i32, u8);
            let code = module_base() + AWARD;
            let Some(items) = ProcessMemory.ptr(module_base() + MAP_ITEMS) else {
                return;
            };
            let has = |id| opened().and_then(|f| f.get(id)) == Some(true);
            // Um lote pode trazer o seguinte junto: vale o que esta entrega ligar, e não só o que foi pedido.
            let before = treasure::waiting(&ProcessMemory, items);
            let old = |flag: &u32| has(*flag) && lots.iter().all(|(id, _)| id != flag);
            let old: Vec<u32> = before.iter().map(|w| w.1).filter(old).collect();
            for (id, lot) in &lots {
                // A cada um, de novo: o anterior pode ter trazido este.
                if opened().and_then(|f| f.get(*id)) != Some(false) {
                    continue;
                }
                // SAFETY: função conferida em `read`, na linha de execução do jogo, com uma partida aberta e um lote da tabela dele.
                unsafe {
                    let award = std::mem::transmute::<usize, Award>(code as usize);
                    award(items as usize, *lot as i32, 0);
                }
            }
            // O mesmo item não fica no chão, à espera de ser pego outra vez.
            let mut left = treasure::waiting(&ProcessMemory, items);
            left.retain(|(_, flag)| has(*flag) && !old.contains(flag));
            treasure::take(items, left.into_iter().map(|w| w.0));
        });
    }
}

/// Para quem testa: entrega um lote. Dentro de um quadro do jogo.
#[cfg(debug_assertions)]
pub fn test_award(lot: i32) -> Option<()> {
    type Award = unsafe extern "system" fn(usize, i32, u8);
    let items = ProcessMemory.ptr(module_base() + MAP_ITEMS)?;
    // SAFETY: só nos testes, na linha de execução do jogo, com uma partida aberta e um lote da tabela dele.
    unsafe {
        let award = std::mem::transmute::<usize, Award>((module_base() + AWARD) as usize);
        award(items as usize, lot, 0);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flags::tests::{FIELD, MAN};
    use crate::params::tests::table;
    use mb_loader::fake::{BASE, Fake};

    /// Cada chefe da lista tem o seu lote, e cada pessoa o recebe uma vez: pelo jogo ou, se ele não entregou, por aqui.
    #[test]
    fn every_boss_gives_its_item_once() {
        let mut lots: Vec<_> = BOSSES.iter().map(|b| b.1).collect();
        lots.sort_unstable();
        lots.dedup();
        assert_eq!(lots.len(), BOSSES.len());
        for (boss, _) in crate::flags::BOSSES {
            let lot = BOSSES.iter().find(|b| b.0 == boss).expect("sem lote").1;
            let got = lot + RECEIVED;
            let game = |on: &'static [bool; 2]| {
                move |id| match id {
                    _ if id == boss => Some(on[0]),
                    _ if id == got => Some(on[1]),
                    _ => Some(false),
                }
            };
            assert!(missing(game(&[false, false])).is_empty(), "de pé");
            assert!(missing(game(&[true, true])).is_empty(), "já recebeu");
            let owed = missing(game(&[true, false]));
            assert_eq!(owed, [(got, lot)]);
            let (mut late, now) = (Late::default(), Instant::now());
            assert!(late.due(&owed, now).is_empty(), "o jogo ainda entrega");
            assert_eq!(late.due(&owed, now + LATE), owed);
            assert!(late.due(&[], now + LATE).is_empty());
            assert!(late.due(&owed, now + LATE).is_empty(), "outra partida");
        }
        assert!(missing(|_| None).is_empty(), "carregando");
    }

    #[test]
    fn only_what_is_given_once_counts() {
        let m = Fake::new(0x1_0000);
        let goods = KIND_GOODS as i32;
        table(
            &m,
            BASE + GOODS,
            BASE + 0x1000,
            &[(2_137, &[(GOODS_TYPE, 1)]), (240, &[])],
        );
        let lot = |item: i32, flag: i32| [(0, item), (0x20, goods), (0x80, flag)];
        let rows = [
            (2_000, lot(2_137, 50_002_000)),   // de um chefe
            (50_600, lot(240, 50_006_600)),    // de uma conversa, e não é item-chave
            (56_200, lot(2_137, 50_006_623)),  // item-chave
            (56_211, lot(2_137, 50_006_623)),  // o mesmo, por outro caminho
            (4_000_010, lot(240, 54_000_010)), // do chão
            (4_000_020, lot(240, 0)),          // cai toda vez
            (4_000_505, lot(240, 6_600)),      // da pessoa
            (9_930_000, lot(240, 59_930_000)), // de nenhum mapa
        ];
        let rows: Vec<(u32, &[(u64, i32)])> = rows.iter().map(|(id, r)| (*id, &r[..])).collect();
        table(&m, BASE + LOTS, BASE + 0x4000, &rows);
        let all = list(&m, BASE).unwrap();
        let mut lots: Vec<_> = all.iter().map(|(flag, g)| (*flag, g.lot)).collect();
        lots.sort_unstable();
        assert_eq!(lots, [(50_006_623, 56_200), (54_000_010, 4_000_010)]);
    }

    #[test]
    fn what_was_received_is_read_in_blocks() {
        let m = Fake::new(0x5000);
        crate::flags::tests::world(&m);
        crate::flags::tests::turn(&m, 14_000_045, true);
        let gift = |lot| Gift {
            lot,
            kind: 0,
            item: 1,
        };
        let all = [14_000_045, 14_000_046, 14_100_000].map(|id| (id, gift(id)));
        let flags = Flags::open(&m, MAN, FIELD).unwrap();
        let mut read = received(&m, &flags, &all.into());
        read.sort_unstable();
        // O último é de um mapa que este jogo não tem.
        assert_eq!(read, [(14_000_045, true), (14_000_046, false)]);
    }
}

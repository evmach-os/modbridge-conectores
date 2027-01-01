//! Os baús. O jogo monta todos fechados ao carregar um mapa, e o roteiro reabre os que esta pessoa abriu. O item que veio de um amigo não passa
//! por aí: a pessoa o recebe, e o baú continuava fechado e vazio.
//!
//! Uma regra só, para todos: baú cujo item a pessoa já recebeu, e que continua fechado, se abre pela função do próprio jogo ([`open::use_one`]).
//! Vale na hora, ao recarregar e no mapa que não estava carregado quando o item veio. Nada é entregue aqui.

use std::collections::HashMap;

use mb_loader::memory::{Memory, i32_at};

use crate::open::{self, Usable};

/// Do bloco de objetos ao mapa dele, e do mapa às listas de eventos: uma por tipo, com quantos são e onde estão.
const MAP_EVENTS: u64 = 0x28;
const KINDS: u64 = 0x138;
const TREASURE: u64 = 4;
const USABLE: u64 = 7;
const EVENT_KIND: u64 = 0x0C;
const EVENT_DATA: u64 = 0x20;
// Um tesouro: a peça em que está, o lote e se fica dentro de um baú.
const TREASURE_PART: usize = 0x08;
const TREASURE_LOT: usize = 0x10;
const TREASURE_INSIDE: usize = 0x40;
const TREASURE_SIZE: usize = 0x44;
// Um objeto que se usa: o número dele, a peça e o tipo.
const USABLE_PART: usize = 0x04;
const USABLE_TYPE: usize = 0x0C;
const USABLE_SIZE: usize = 0x10;
/// Os tipos que ocupam mais lugares na lista de objetos: a porta tem quatro lados, e a que só abre por um, dois.
const DOOR: u8 = 1;
const ONE_WAY: u8 = 3;
/// O que se usa uma vez só, como um baú.
const ONCE: u8 = 0;
/// Mais do que isto é memória estragada.
const MANY: u32 = 8_000;
/// Quantas leituras seguidas (duas por segundo) um baú de mapa recém-carregado fica fechado antes de ser aberto: o roteiro do jogo vem primeiro.
const SETTLE: u32 = 6;
/// Quantas vezes se tenta abrir um que não abre.
const TRIES: u32 = 20;

/// Um baú de um mapa: a posição na lista de objetos, o número dele e o lote que está dentro.
#[derive(Clone, Debug, PartialEq)]
struct Chest {
    index: i32,
    entity: i32,
    lot: u32,
}

/// Os dados dos eventos de um tipo. `None` = o mapa está pela metade.
fn events<M: Memory>(m: &M, map: u64, kind: u64, size: usize) -> Option<Vec<Vec<u8>>> {
    let list = map + KINDS + kind * 0x10;
    let count = m.u32(list).filter(|n| *n <= MANY)?;
    if count == 0 {
        return Some(Vec::new());
    }
    let rows = m.block(m.ptr(list + 8)?, count as usize * 8)?;
    let rows = rows
        .as_chunks::<8>()
        .0
        .iter()
        .map(|r| u64::from_le_bytes(*r));
    let data = rows.map(|row| {
        (u64::from(m.u32(row + EVENT_KIND)?) == kind).then_some(())?;
        m.block(m.ptr(row + EVENT_DATA)?, size)
    });
    data.collect()
}

/// Todos os baús com tesouro de um mapa.
fn of_map<M: Memory>(m: &M, map: u64) -> Option<Vec<Chest>> {
    let inside = events(m, map, TREASURE, TREASURE_SIZE)?;
    let inside: HashMap<i32, u32> = inside
        .iter()
        .filter(|t| t[TREASURE_INSIDE] != 0)
        .filter_map(|t| {
            let lot = u32::try_from(i32_at(t, TREASURE_LOT)?).ok()?;
            Some((i32_at(t, TREASURE_PART)?, lot))
        })
        .collect();
    let (mut index, mut all) = (0, Vec::new());
    for usable in events(m, map, USABLE, USABLE_SIZE)? {
        let lot = inside.get(&i32_at(&usable, USABLE_PART)?);
        if let Some(lot) = lot.filter(|_| usable[USABLE_TYPE] == ONCE) {
            all.push(Chest {
                index,
                entity: i32_at(&usable, 0)?,
                lot: *lot,
            });
        }
        index += match usable[USABLE_TYPE] {
            DOOR => 4,
            ONE_WAY => 2,
            _ => 1,
        };
    }
    Some(all)
}

/// O que se sabe de um baú fechado.
#[derive(Default)]
struct Closed {
    /// Já o vimos fechado e sem o item recebido: quando o item vier, abre na hora.
    ours: bool,
    waited: u32,
    asked: u32,
}

/// Os baús dos mapas carregados.
#[derive(Default)]
pub struct Chests {
    /// Os de cada bloco, com o mapa de que foram lidos.
    maps: HashMap<u64, (u64, Vec<Chest>)>,
    closed: HashMap<(u64, i32), Closed>,
}

impl Chests {
    /// Os que têm de se abrir agora. `received` = a pessoa já recebeu este lote? `None` = o lote não tem marca.
    pub fn due<M: Memory>(
        &mut self,
        m: &M,
        all: u64,
        received: impl Fn(u32) -> Option<bool>,
    ) -> Vec<Usable> {
        let blocks = open::blocks(m, all);
        let maps: HashMap<u64, u64> = blocks
            .iter()
            .filter_map(|b| Some((b.at, m.ptr(b.map + MAP_EVENTS)?)))
            .collect();
        self.maps.retain(|at, (map, _)| maps.get(at) == Some(map));
        let mut closed = HashMap::new();
        let mut due = Vec::new();
        for block in &blocks {
            let Some(map) = maps.get(&block.at) else {
                continue;
            };
            if !self.maps.contains_key(&block.at)
                && let Some(chests) = of_map(m, *map)
            {
                self.maps.insert(block.at, (*map, chests));
            }
            let chests = self.maps.get(&block.at).into_iter().flat_map(|m| &m.1);
            for chest in chests {
                let Some(now) = block.object(chest.index) else {
                    continue;
                };
                // Já aberto, abrindo ou sem corpo no mundo. O número confere se a posição é mesmo a dele.
                if now.entity != chest.entity || !now.is_closed() {
                    continue;
                }
                let Some(has) = received(chest.lot) else {
                    continue;
                };
                let key = (*map, chest.index);
                let mut known = self.closed.remove(&key).unwrap_or_default();
                if has {
                    known.waited += 1;
                    if (known.ours || known.waited >= SETTLE) && known.asked < TRIES {
                        known.asked += 1;
                        due.push(Usable {
                            block: block.at,
                            index: chest.index,
                        });
                        if known.asked == TRIES {
                            tracing::warn!("baú {} (lote {}): não abriu", chest.entity, chest.lot);
                        }
                    }
                } else {
                    known = Closed {
                        ours: true,
                        ..Closed::default()
                    };
                }
                closed.insert(key, known);
            }
        }
        self.closed = closed;
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    const LIST: u64 = BASE + 0x100;
    const INFO: u64 = BASE + 0x300;
    const MAP: u64 = BASE + 0x400;
    const OBJECTS: u64 = BASE + 0x4000;
    const LOT: u32 = 3_000_100;

    fn kind(m: &Fake, kind: u64, rows: &[&[(u64, i32)]]) {
        let (list, at) = (MAP + KINDS + kind * 0x10, BASE + 0x1000 + kind * 0x200);
        m.number(list, rows.len() as i32);
        m.pointer(list + 8, at);
        for (i, fields) in rows.iter().enumerate() {
            let row = at + 0x40 + i as u64 * 0x70;
            m.pointer(at + i as u64 * 8, row);
            m.number(row + EVENT_KIND, kind as i32);
            m.pointer(row + EVENT_DATA, row + 0x28);
            for (field, v) in *fields {
                m.number(row + 0x28 + field, *v);
            }
        }
    }

    /// Uma porta (quatro lugares), uma alavanca e o baú da peça 30: o quinto lugar é da alavanca, e o sexto, do baú.
    fn game() -> Fake {
        let m = Fake::new(0x8000);
        m.number(BASE + open::BLOCKS, 1);
        m.pointer(BASE + open::BLOCK_LIST, LIST);
        m.pointer(LIST, INFO);
        m.pointer(INFO + MAP_EVENTS, MAP);
        m.pointer(LIST + open::BLOCK_OBJECTS as u64, OBJECTS);
        m.number(LIST + open::BLOCK_COUNT as u64, 6);
        let usable = |entity, part, how| [(0, entity), (4, part), (0x0C, how)];
        let rows = [usable(1, 10, 1), usable(2, 20, 0), usable(3, 30, 0)];
        kind(&m, USABLE, &[&rows[0], &rows[1], &rows[2]]);
        let treasure = |part, lot, inside| [(8, part), (0x10, lot), (0x40, inside)];
        // O da peça 20 está em volta dela, e não dentro.
        let rows = [treasure(20, 7, 0), treasure(30, LOT as i32, 1)];
        kind(&m, TREASURE, &[&rows[0], &rows[1]]);
        for i in 0..6 {
            m.number(OBJECTS + i * open::OBJECT as u64 + 0x50, 100 + i as i32);
        }
        m.number(OBJECTS + 5 * open::OBJECT as u64 + 0x0C, 3);
        m
    }

    fn doing(m: &Fake, what: i32) {
        m.number(OBJECTS + 5 * open::OBJECT as u64 + 0x54, what);
    }

    #[test]
    fn a_chest_opens_as_soon_as_its_item_comes_from_a_friend() {
        let (m, mut chests) = (game(), Chests::default());
        let mut due = |has| chests.due(&m, BASE, |lot| (lot == LOT).then_some(has));
        assert_eq!(due(false), []);
        let chest = Usable {
            block: LIST,
            index: 5,
        };
        assert_eq!(due(true), [chest]);
        // O jogo a abriu: não se pede de novo.
        doing(&m, 3);
        assert_eq!(due(true), []);
        doing(&m, 4);
        assert_eq!(due(true), []);
    }

    /// O mapa carrega com o item já recebido: o roteiro do jogo tem a vez dele, e só depois o baú é aberto por aqui.
    #[test]
    fn after_loading_the_games_own_script_goes_first() {
        let (m, mut chests) = (game(), Chests::default());
        let mut due = || chests.due(&m, BASE, |_| Some(true)).len();
        let asked: Vec<_> = (0..SETTLE).map(|_| due()).collect();
        assert_eq!(asked.iter().sum::<usize>(), 1);
        assert_eq!(asked.last(), Some(&1));
        // O que não abre não é pedido para sempre.
        let more: usize = (0..100).map(|_| due()).sum();
        assert_eq!(more, TRIES as usize - 1);
        // E o que o roteiro já abriu fica em paz.
        doing(&m, 4);
        let mut fresh = Chests::default();
        assert!((0..20).all(|_| fresh.due(&m, BASE, |_| Some(true)).is_empty()));
    }

    #[test]
    fn what_is_not_a_chest_or_has_no_mark_is_left_alone() {
        let m = game();
        let mut chests = Chests::default();
        assert!((0..20).all(|_| chests.due(&m, BASE, |_| None).is_empty()));
        // A posição já não é a dele: outra lista de objetos.
        m.number(OBJECTS + 5 * open::OBJECT as u64 + 0x0C, 9);
        assert!((0..20).all(|_| chests.due(&m, BASE, |_| Some(true)).is_empty()));
        let empty = Fake::new(0x1000);
        assert!(chests.due(&empty, BASE, |_| Some(true)).is_empty());
        assert!(chests.closed.is_empty() && chests.maps.is_empty());
    }
}

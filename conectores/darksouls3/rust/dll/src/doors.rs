//! As portas e os atalhos dos mapas que o jogo tem carregados. Cada mapa diz quais objetos a pessoa usa (portas, baús, alavancas, elevadores),
//! e a marca que liga quando ela os usa. O nome, em japonês, diz o que cada um é: entram portas, escadas de descer, alavancas e elevadores, e
//! só os que ficam feitos para sempre: o que vai e volta não tem marca. Baú é saque, e a porta de um chefe se abre com a vitória.

use std::collections::HashSet;

use mb_loader::memory::{Memory, f32_at, i32_at, u32_at, u64_at};

// O repositório dos mapas: a lista de baldes, e em cada um os mapas, encadeados.
const BUCKETS: u64 = 0x7C;
const BUCKET_LIST: u64 = 0x80;
/// Um mapa carregado, e o arquivo dele.
const MAP_SIZE: usize = 0x80;
const MAP_FILE: usize = 0x60;
const MAGIC: [u8; 4] = *b"MSB ";
// O arquivo: tabelas em sequência, cada uma com as linhas e, no fim, onde começa a próxima.
const FIRST: u64 = 0x10;
const TABLE_LINES: usize = 0x04;
const TABLE_NAME: u64 = 0x08;
const TABLE_LIST: u64 = 0x10;
const EVENTS: &str = "EVENT_PARAM_ST";
const EVENT_KIND: usize = 0x0C;
const EVENT_DATA: usize = 0x20;
/// As peças do mapa: onde cada uma fica e, na ficha dela, o número.
const PARTS: &str = "PARTS_PARAM_ST";
const PART_POSITION: usize = 0x20;
const PART_ENTITY: usize = 0xB0;
/// Um objeto que se usa, e a marca dele.
const USABLE: i32 = 7;
const USABLE_FLAG: u64 = 0x10;
/// Mais do que isto é memória estragada.
const MANY: usize = 20_000;

const WANTED: [&str; 8] = [
    "扉",
    "門",
    "梯子",
    "はしご",
    "ハシゴ",
    "レバー",
    "エレベ",
    "リフト",
];
const UNWANTED: [&str; 2] = ["ボス", "宝箱"];

fn text<M: Memory>(m: &M, at: u64) -> Option<String> {
    let mut letters = Vec::new();
    for i in 0..64 {
        let letter = u16::from_le_bytes(m.array(at + i * 2)?);
        if letter == 0 {
            break;
        }
        letters.push(letter);
    }
    Some(String::from_utf16_lossy(&letters))
}

/// Os arquivos dos mapas carregados agora.
fn files<M: Memory>(m: &M, maps: u64) -> Vec<u64> {
    let count = m.u32(maps + BUCKETS).filter(|n| (1..=256).contains(n));
    let list = m.ptr(maps + BUCKET_LIST).zip(count);
    let list = list.and_then(|(at, n)| m.block(at, n as usize * 8));
    let mut todo: Vec<u64> = (list.unwrap_or_default().as_chunks::<8>().0.iter())
        .map(|b| u64::from_le_bytes(*b))
        .filter(|at| *at != 0)
        .collect();
    let (mut seen, mut files) = (HashSet::new(), Vec::new());
    while let Some(map) = todo.pop() {
        if seen.len() > 256 || !seen.insert(map) {
            continue;
        }
        let Some(block) = m.block(map, MAP_SIZE) else {
            continue;
        };
        let file = u64_at(&block, MAP_FILE).filter(|at| m.array(*at) == Some(MAGIC));
        files.extend(file);
        // O próximo do balde é outro objeto da mesma classe.
        let class = u64_at(&block, 0);
        let near = (8..MAP_SIZE).step_by(8).filter_map(|i| u64_at(&block, i));
        todo.extend(near.filter(|at| m.ptr(*at).is_some() && m.u64(*at) == class));
    }
    files
}

fn wanted(name: &str) -> bool {
    WANTED.iter().any(|w| name.contains(w)) && !UNWANTED.iter().any(|w| name.contains(w))
}

/// As linhas de uma das tabelas do arquivo.
fn table<M: Memory>(m: &M, file: u64, name: &str) -> Option<Vec<u64>> {
    let mut at = file + FIRST;
    // Um mapa tem seis tabelas.
    for _ in 0..8 {
        let head = m.block(at, 0x10)?;
        let lines = u32_at(&head, TABLE_LINES)? as usize;
        let lines = Some(lines).filter(|n| (1..=MANY).contains(n))?;
        let list = m.block(at + TABLE_LIST, lines * 8)?;
        if text(m, m.ptr(at + TABLE_NAME)?)? == name {
            let lines = list.as_chunks::<8>().0.iter().take(lines - 1);
            return Some(lines.map(|e| u64::from_le_bytes(*e)).collect());
        }
        at = u64_at(&list, (lines - 1) * 8).filter(|n| *n != 0)?;
    }
    None
}

/// As marcas das portas de um mapa.
fn of_file<M: Memory>(m: &M, file: u64) -> Option<Vec<u32>> {
    let door = |event: u64| {
        let event = m.block(event, EVENT_DATA + 8)?;
        if i32_at(&event, EVENT_KIND)? != USABLE || !wanted(&text(m, u64_at(&event, 0)?)?) {
            return None;
        }
        let flag = m.u32(u64_at(&event, EVENT_DATA)? + USABLE_FLAG)?;
        // As que valem para sempre começam por 6 e têm o milhar zero.
        (flag / 10_000_000 == 6 && flag / 1000 % 10 == 0).then_some(flag)
    };
    let events = table(m, file, EVENTS)?;
    Some(events.into_iter().filter_map(door).collect())
}

/// Onde fica a peça com este número, num dos mapas carregados.
pub fn place_of<M: Memory>(m: &M, maps: u64, entity: u32) -> Option<[f32; 3]> {
    let here = |part: u64| {
        let part = m.block(part, PART_ENTITY + 8)?;
        if m.u32(u64_at(&part, PART_ENTITY)?)? != entity {
            return None;
        }
        let at = |i: usize| f32_at(&part, PART_POSITION + i * 4);
        Some([at(0)?, at(1)?, at(2)?])
    };
    let parts = files(m, maps)
        .into_iter()
        .filter_map(|file| table(m, file, PARTS));
    parts.flatten().find_map(here)
}

/// Para quem testa: as peças com número até `far` metros daqui, com o nome, o número e o lugar.
#[cfg(debug_assertions)]
pub fn parts_near<M: Memory>(m: &M, maps: u64, here: [f32; 3], far: f32) -> Vec<String> {
    let told = |part: u64| {
        let block = m.block(part, PART_ENTITY + 8)?;
        let entity = m.u32(u64_at(&block, PART_ENTITY)?)?;
        let at = |i: usize| f32_at(&block, PART_POSITION + i * 4);
        let to = [at(0)?, at(1)?, at(2)?];
        let turned = f32_at(&block, PART_POSITION + 16)?;
        let near = entity != u32::MAX && entity != 0 && crate::world::distance(here, to) < far;
        near.then_some(())?;
        let name = text(m, u64_at(&block, 0)?)?;
        Some(format!("{name} {entity} {to:.2?} giro {turned:.0}"))
    };
    let parts = files(m, maps)
        .into_iter()
        .filter_map(|file| table(m, file, PARTS));
    parts.flatten().filter_map(told).collect()
}

/// As portas que já vimos; os mapas entram e saem da memória.
#[derive(Default)]
pub struct Doors {
    read: HashSet<u64>,
    pub all: Vec<u32>,
}

impl Doors {
    pub fn look<M: Memory>(&mut self, m: &M, maps: u64) {
        let files = files(m, maps);
        self.read.retain(|f| files.contains(f));
        for file in files {
            // Lido pela metade, enquanto carrega: fica para a próxima.
            if self.read.contains(&file) {
                continue;
            }
            if let Some(doors) = of_file(m, file) {
                self.read.insert(file);
                self.all.extend(doors);
                self.all.sort_unstable();
                self.all.dedup();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    fn write(m: &Fake, at: u64, text: &str) {
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        m.put(at, &bytes);
    }

    /// Um mapa com estes objetos, a partir de `at`.
    fn map(m: &Fake, at: u64, next: u64, objects: &[(&str, i32, i32)]) {
        let file = at + 0x100;
        m.pointer(at, BASE + 0x10);
        m.pointer(at + 0x20, next);
        m.pointer(at + MAP_FILE as u64, file);
        m.put(file, &MAGIC);
        let (first, events, names) = (file + FIRST, at + 0x200, at + 0x800);
        write(m, names, "MODEL_PARAM_ST");
        m.number(first + 4, 1);
        m.pointer(first + TABLE_NAME, names);
        m.pointer(first + TABLE_LIST, events);
        write(m, names + 0x40, EVENTS);
        m.number(events + 4, objects.len() as i32 + 1);
        m.pointer(events + TABLE_NAME, names + 0x40);
        for (i, (name, kind, flag)) in objects.iter().enumerate() {
            let i = i as u64;
            let (event, said) = (at + 0x400 + i * 0x60, names + 0x80 + i * 0x40);
            m.pointer(events + TABLE_LIST + i * 8, event);
            write(m, said, name);
            m.pointer(event, said);
            m.number(event + EVENT_KIND as u64, *kind);
            m.pointer(event + EVENT_DATA as u64, event + 0x30);
            m.number(event + 0x30 + USABLE_FLAG, *flag);
        }
    }

    #[test]
    fn only_doors_that_stay_open_count() {
        let m = Fake::new(0x8000);
        let (a, b, buckets) = (BASE + 0x2000, BASE + 0x4000, BASE + 0x800);
        m.number(BASE + 0x100 + BUCKETS, 3);
        m.pointer(BASE + 0x100 + BUCKET_LIST, buckets);
        m.pointer(buckets + 8, a);
        let first = [
            ("副塔_扉 1", 7, 64_000_250),
            ("ボス部屋扉（表）", 7, 64_000_260),
            ("宝箱の扉", 7, 64_000_300),
            ("塔_レバー", 7, 64_000_310),
            ("エレベータ_レバー（下）", 7, 0),
            ("扉", 7, 0),
            ("扉", 4, 64_000_251),
        ];
        map(&m, a, b, &first);
        map(&m, b, 0, &[("ハシゴ", 7, 63_100_400)]);
        let mut doors = Doors::default();
        doors.look(&m, BASE + 0x100);
        assert_eq!(doors.all, [63_100_400, 64_000_250, 64_000_310]);
        // Um mapa que saiu da memória continua na lista.
        m.pointer(a + 0x20, 0);
        doors.look(&m, BASE + 0x100);
        assert_eq!((doors.all.len(), doors.read.len()), (3, 1));
        Doors::default().look(&Fake::new(0x100), BASE + 0x1000);
    }

    #[test]
    fn a_part_is_found_by_its_number() {
        let m = Fake::new(0x4000);
        let (maps, a, bucket) = (BASE + 0x100, BASE + 0x2000, BASE + 0x800);
        m.number(maps + BUCKETS, 1);
        m.pointer(maps + BUCKET_LIST, bucket);
        m.pointer(bucket, a);
        map(&m, a, 0, &[("扉", 7, 64_000_250)]);
        // A segunda tabela passa a ser a das peças.
        write(&m, a + 0x840, PARTS);
        let (part, sheet) = (a + 0x400, a + 0x600);
        m.pointer(part + PART_ENTITY as u64, sheet);
        m.number(sheet, 4_001_951);
        for (i, v) in [1.0f32, 2.0, 3.0].iter().enumerate() {
            m.put(part + PART_POSITION as u64 + i as u64 * 4, &v.to_le_bytes());
        }
        assert_eq!(place_of(&m, maps, 4_001_951), Some([1.0, 2.0, 3.0]));
        assert_eq!(place_of(&m, maps, 4_001_952), None);
    }
}

//! O corpo que a pessoa criou: rosto, corpo e roupa, num texto que outro Dark Souls III entende; e como o jogo daqui o faz de novo.
//!
//! O jogo já cria gente assim: os personagens humanos dele têm a mesma ficha de quem joga. O pedido de criação comum só faz inimigos; por
//! isso, quando o pedido é nosso e traz um corpo, montamos aqui a ficha e chamamos o caminho dos humanos.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Mutex, Once, OnceLock, PoisonError};

use mb_loader::hooks::{InlineHook, VtableHook};
use mb_loader::memory::{Memory, ProcessMemory, module_base, u32_at};

use crate::{objects, params, world};

/// O começo do texto: o jogo e a versão deste formato.
const MARK: &str = "ds3-2:";
// Na ficha da pessoa (`PlayerGameData`).
/// Os atributos, sem o nível; sem eles o jogo não deixa usar a arma nem o feitiço.
const TRAITS: u64 = 0x44;
const TRAIT_COUNT: usize = 11;
/// Inteligência e fé já com os bônus.
const LEARNED: u64 = 0x218;
/// Os feitiços escolhidos, cada um com o código e a quantidade; depois deles, qual está em uso.
const SPELLS: u64 = 0x470;
const SPELL_LIST: u64 = 0x18;
const SPELL_COUNT: usize = 14;
const SPELL_NOW: u64 = 0x88;
const LEVEL: u64 = 0x70;
const SEX: u64 = 0xAA;
const CLASS: u64 = 0xAE;
/// O que está nas mãos agora, e depois o código de cada peça.
const STANCE: u64 = 0x2B8;
const STANCES: usize = 7;
const WORN: u64 = 0x32C;
const PIECES: usize = 22;
const ARMOR: std::ops::Range<usize> = 12..16;
const WEAPONS: usize = 10;
/// O rosto e as formas do corpo, com um cabeçalho do próprio jogo.
const FACE: u64 = 0x6AC;
const FACE_SIZE: usize = 0xF4;
const FACE_HEAD: [u8; 12] = *b"FACE\x03\0\0\0\xF4\0\0\0";
const CLASSES: u8 = 10;
/// A primeira ficha de classe nas tabelas do jogo.
const CLASS_LINE: u32 = 3000;
const NOTHING: u32 = u32::MAX;
const SIZE: usize = 6 + FACE_SIZE + (STANCES + PIECES + TRAIT_COUNT + 2 + SPELL_COUNT + 1) * 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    sex: u8,
    class: u8,
    level: u32,
    face: [u8; FACE_SIZE],
    stance: [u32; STANCES],
    worn: [u32; PIECES],
    traits: [u32; TRAIT_COUNT],
    learned: [u32; 2],
    spells: [u32; SPELL_COUNT],
    spell: u32,
}

impl Person {
    /// Como segura as armas, e quais são.
    pub fn arms(&self) -> ([u32; STANCES], [u32; 6]) {
        (self.stance, std::array::from_fn(|i| self.worn[i]))
    }
}

fn numbers<const N: usize>(block: &[u8]) -> [u32; N] {
    std::array::from_fn(|i| u32_at(block, i * 4).unwrap_or(NOTHING))
}

/// O feitiço escolhido. `at` = a ficha.
pub fn spell<M: Memory>(m: &M, at: u64) -> Option<u32> {
    let magic = m.ptr(at + SPELLS)?;
    let now = m
        .u32(magic + SPELL_NOW)
        .filter(|n| *n < SPELL_COUNT as u32)?;
    (m.u32(magic + SPELL_LIST + u64::from(now) * 8)).filter(|id| *id != NOTHING && *id != 0)
}

impl Person {
    /// `at` = a ficha.
    pub fn read<M: Memory>(m: &M, at: u64) -> Option<Self> {
        let [sex] = m.array::<1>(at + SEX)?;
        let [class] = m.array::<1>(at + CLASS)?;
        let magic = m.ptr(at + SPELLS)?;
        let list = numbers::<{ SPELL_COUNT * 2 }>(&m.block(magic + SPELL_LIST, SPELL_COUNT * 8)?);
        let person = Self {
            sex,
            class,
            level: m.u32(at + LEVEL)?,
            face: m.array(at + FACE)?,
            stance: numbers(&m.block(at + STANCE, STANCES * 4)?),
            worn: numbers(&m.block(at + WORN, PIECES * 4)?),
            traits: numbers(&m.block(at + TRAITS, TRAIT_COUNT * 4)?),
            learned: numbers(&m.block(at + LEARNED, 8)?),
            spells: std::array::from_fn(|i| list[i * 2]),
            spell: m.u32(magic + SPELL_NOW)?,
        };
        person.sane().then_some(person)
    }

    fn sane(&self) -> bool {
        self.face.starts_with(&FACE_HEAD)
            && self.sex < 2
            && self.class < CLASSES
            && (1..=802).contains(&self.level)
            && self.stance[0] < 4
            && self.stance[1..3].iter().all(|hand| *hand < 3)
            && (self.traits.iter().chain(&self.learned)).all(|t| *t < 1000)
            && (self.spell == NOTHING || self.spell < SPELL_COUNT as u32)
    }

    pub fn text(&self) -> String {
        let mut all = vec![self.sex, self.class];
        all.extend(self.level.to_le_bytes());
        all.extend(self.face);
        let rest = (self.stance.iter().chain(&self.worn)).chain(&self.traits);
        let rest = rest.chain(&self.learned).chain(&self.spells);
        all.extend(rest.chain([&self.spell]).flat_map(|v| v.to_le_bytes()));
        let hex: String = all.iter().map(|b| format!("{b:02x}")).collect();
        MARK.to_string() + &hex
    }

    /// Veio de outro computador: só entra o que tem a forma certa.
    pub fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix(MARK).filter(|h| h.len() == SIZE * 2)?;
        let pairs = hex.as_bytes().as_chunks::<2>().0.iter();
        let all: Option<Vec<u8>> = pairs
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok())
            .collect();
        let all = all?;
        let rest = &all[6 + FACE_SIZE..];
        let person = Self {
            sex: all[0],
            class: all[1],
            level: u32_at(&all, 2)?,
            face: all[6..6 + FACE_SIZE].try_into().ok()?,
            stance: numbers(rest),
            worn: numbers(&rest[STANCES * 4..]),
            traits: numbers(&rest[(STANCES + PIECES) * 4..]),
            learned: numbers(&rest[(STANCES + PIECES + TRAIT_COUNT) * 4..]),
            spells: numbers(&rest[(STANCES + PIECES + TRAIT_COUNT + 2) * 4..]),
            spell: u32_at(rest, (STANCES + PIECES + TRAIT_COUNT + 2 + SPELL_COUNT) * 4)?,
        };
        person.sane().then_some(person)
    }

    /// Tira o que este jogo não tem: uma arma de um mod, ou de uma expansão que falta.
    fn known<M: Memory>(mut self, m: &M, tables: u64) -> Self {
        let weapons = params::ids(m, tables, params::WEAPONS).unwrap_or_default();
        let armors = params::ids(m, tables, params::ARMORS).unwrap_or_default();
        for (i, code) in self.worn.iter_mut().enumerate() {
            let fine = match i {
                // Os dois últimos algarismos são o reforço da arma.
                _ if i < WEAPONS => weapons.contains(&(*code / 100 * 100)),
                _ if ARMOR.contains(&i) => armors.contains(code),
                _ => false,
            };
            if !fine {
                *code = NOTHING;
            }
        }
        let spells = params::ids(m, tables, params::SPELLS).unwrap_or_default();
        for spell in self.spells.iter_mut().filter(|s| !spells.contains(s)) {
            *spell = NOTHING;
        }
        self
    }

    /// Mudou só o que se veste.
    pub fn same_body(&self, other: &Self) -> bool {
        (self.sex, self.class, self.face) == (other.sex, other.class, other.face)
    }

    fn dress(&self, sheet: u64) -> bool {
        let bytes = |all: &[u32]| -> Vec<u8> { all.iter().flat_map(|v| v.to_le_bytes()).collect() };
        ProcessMemory.write(sheet + STANCE, &bytes(&self.stance))
            && ProcessMemory.write(sheet + WORN, &bytes(&self.worn))
            && ProcessMemory.write(sheet + TRAITS, &bytes(&self.traits))
            && ProcessMemory.write(sheet + LEARNED, &bytes(&self.learned))
            && ProcessMemory.ptr(sheet + SPELLS).is_some_and(|magic| {
                let list = self.spells.map(|s| [s, u32::from(s != NOTHING)]);
                ProcessMemory.write(magic + SPELL_LIST, &bytes(list.as_flattened()))
                    && ProcessMemory.write(magic + SPELL_NOW, &self.spell.to_le_bytes())
            })
    }
}

/// Uma função do jogo: onde está, a partir do começo do executável, e como começa. Só vale se começar assim.
type Function = (u64, [u8; 16]);

const fn code(text: &str) -> [u8; 16] {
    let (hex, mut out, mut i) = (text.as_bytes(), [0u8; 16], 0);
    const fn digit(c: u8) -> u8 {
        if c <= b'9' { c - b'0' } else { c - b'a' + 10 }
    }
    while i < 16 {
        out[i] = digit(hex[i * 2]) << 4 | digit(hex[i * 2 + 1]);
        i += 1;
    }
    out
}

/// Monta o personagem de um pedido: é aqui que entramos.
const BUILD: Function = (0x89_E020, code("40555356574156488dac2470ffffff48"));
/// Uma ficha vazia, e o que a enche a partir de uma linha das tabelas.
const NEW_SHEET: Function = (0x59_7160, code("405356574883ec3048c7442420feffff"));
const FIND_LINE: Function = (0xE2_7760, code("40574883ec4048c7442420feffffff48"));
const FILL_SHEET: Function = (0x59_BA40, code("405556574154415541564157488dac24"));
const SET_FACE: Function = (0x5A_8150, code("4881c198060000e9b4bdfeff90e8e67b"));
const SET_SEX: Function = (0x5A_8160, code("448b89840000004183c8ff8891aa0000"));
/// O número dele no mundo, e no lugar onde nasce.
const HANDLE: Function = (0xA2_B840, code("8b05ea2bb903448b0ddb2bb9034c8bd1"));
const ENTITY: Function = (0x9F_92C0, code("4533c983c8ffc701ffff000085d27904"));
const PLACE_CARD: Function = (0x5F_40A0, code("488b052969f703c74108ffffffffc741"));
const SHEET_CARD: Function = (0x5F_4100, code("40534883ec208b4210488bd9c7410406"));
const ALLOCATE: Function = (0x177_7A00, code("498b004d8bc84c8bc2488bd1498bc948"));
const HUMAN: Function = (0x8B_5AC0, code("488bc45556574154415541564157488d"));
const CONNECT: Function = (0x8B_E200, code("40534883ec204883b99020000000488b"));
const SET_KIND: Function = (0x8B_9900, code("85d2784a534883ec20488bd9488b8938"));
const PLACE: Function = (0x89_0070, code("48895c24084889742410574883ec200f"));
const COPY_WORN: Function = (0x86_9E40, code("4885d2740c4881c2b0020000e90ffbff"));
const WEAR: Function = (0x8C_0D20, code("48897c242041564883ec20488b014c8b"));
const FIND_KIND: Function = (0xE3_5440, code("41564883ec4048c7442420feffffff48"));
const ALL: [Function; 18] = [
    BUILD, NEW_SHEET, FIND_LINE, FILL_SHEET, SET_FACE, SET_SEX, HANDLE, ENTITY, PLACE_CARD,
    SHEET_CARD, ALLOCATE, HUMAN, CONNECT, SET_KIND, PLACE, COPY_WORN, WEAR, FIND_KIND,
];
/// Um inimigo nota quem o atacou.
const NOTICE: Function = (0x41_F590, code("4885d27433534883ec30488bd9488d4c"));
/// A tabela de funções de quem joga, e nela "que tipo de personagem é este".
const HUMAN_TABLE: u64 = 0x285_7158;
const KIND_SLOT: usize = 0x178 / 8;
/// De onde sai a memória dos personagens.
const HEAP: u64 = 0x479_C258;
const HUMAN_SIZE: usize = 0x21A0;
/// O desenho de quem não é fantasma.
const PLAIN: u32 = 5;

// No personagem.
const KIND_LINE: u64 = 0x08;
const DRAWN_WORN: u64 = 0x20A0;
const SHEET: u64 = 0x1FA0;
/// A última coisa a fazer: ele começa a valer.
const START: u64 = 0x70;
/// De quanto em quanto tempo o jogo o atualiza, e a marca de "a cada quadro".
const ACTIVE: u64 = 0x1A08;
const ALWAYS: u8 = 2;

fn at(f: Function) -> usize {
    (module_base() + f.0) as usize
}

/// Chama uma função do jogo pelo endereço conferido.
macro_rules! game {
    ($f:expr, ($($t:ty),*) $(-> $r:ty)?, $($v:expr),*) => {
        std::mem::transmute::<usize, unsafe extern "system" fn($($t),*) $(-> $r)?>(at($f))($($v),*)
    };
}

#[repr(C, align(16))]
struct Room<const N: usize>([u8; N]);

/// O corpo do próximo pedido, e o tipo de personagem dele.
static NEXT: Mutex<Option<(Person, u32)>> = Mutex::new(None);
static BUILD_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static KIND_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// O tipo de quem está nascendo agora; `NOTHING` = ninguém.
static BIRTH: AtomicU32 = AtomicU32::new(NOTHING);

pub fn expect(next: Option<(Person, u32)>) {
    *NEXT.lock().unwrap_or_else(PoisonError::into_inner) = next;
}

type Build = unsafe extern "system" fn(usize, usize, usize, u32, u32) -> usize;

unsafe extern "system" fn build(
    who: usize,
    seat: usize,
    order: usize,
    index: u32,
    n: u32,
) -> usize {
    let next = (NEXT.lock().unwrap_or_else(PoisonError::into_inner)).take();
    if let Some((person, kind)) = next {
        // SAFETY: as funções foram conferidas antes de ligar o gancho, e isto é o passo de criação do próprio jogo.
        let made = unsafe { human(seat, order, index, &person, kind) };
        BIRTH.store(NOTHING, Release);
        if let Some(made) = made {
            return made;
        }
        tracing::error!("o jogo não criou o corpo do amigo com o rosto dele");
    }
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    unsafe {
        std::mem::transmute::<usize, Build>(BUILD_ORIGINAL.load(Acquire))(
            who, seat, order, index, n,
        )
    }
}

type KindOf = unsafe extern "system" fn(usize) -> usize;

/// Um humano do mapa recebe o tipo depois de nascer, mas ao nascer o jogo já o procura: quem vem de um pedido não tem mapa de onde tirar.
unsafe extern "system" fn kind_of(who: usize) -> usize {
    // SAFETY: gravado antes de o gancho existir.
    let slot = unsafe { std::mem::transmute::<usize, KindOf>(KIND_ORIGINAL.load(Acquire))(who) };
    let kind = BIRTH.load(Acquire);
    if kind != NOTHING && slot != 0 && ProcessMemory.ptr(slot as u64 + KIND_LINE).is_none() {
        // SAFETY: função conferida; o lugar é do personagem que está nascendo neste instante, nesta linha de execução.
        unsafe { game!(FIND_KIND, (usize, u32), slot, kind) };
    }
    slot
}

/// # Safety
/// Dentro do passo de criação do jogo, com as funções conferidas.
unsafe fn human(seat: usize, order: usize, index: u32, p: &Person, kind: u32) -> Option<usize> {
    let m = &ProcessMemory;
    let data = objects::get(objects::GAME_DATA)? as usize;
    let world = objects::get(objects::WORLD)?;
    let area = m.u32(m.ptr(world + 8)? + 0x18)? + 2;
    let heap = m.ptr(module_base() + HEAP)? as usize;
    // SAFETY: contrato de quem chama.
    unsafe {
        let sheet = game!(NEW_SHEET, (usize) -> usize, data);
        if sheet == 0 {
            return None;
        }
        let mut line = Room([0u8; 16]);
        line.0[..4].fill(0xFF);
        game!(
            FIND_LINE,
            (*mut u8, u32),
            line.0.as_mut_ptr(),
            CLASS_LINE + u32::from(p.class)
        );
        game!(
            FILL_SHEET,
            (usize, usize, *mut u8, u8),
            data,
            sheet,
            line.0.as_mut_ptr(),
            0
        );
        game!(SET_SEX, (usize, u8), sheet, p.sex);
        let face = Room(p.face);
        game!(SET_FACE, (usize, *const u8), sheet, face.0.as_ptr());
        let to = sheet as u64;
        m.write(to + LEVEL, &p.level.to_le_bytes());
        m.write(to + CLASS, &[p.class]);
        p.dress(to);

        let (mut handle, mut entity) = ([0u32; 2], [0u32; 2]);
        game!(HANDLE, (*mut u32, u32, u32) -> usize, handle.as_mut_ptr(), area, index);
        game!(ENTITY, (*mut u32, u32, u32) -> usize, entity.as_mut_ptr(), area, index);
        let (mut place, mut card) = (Room([0u8; 0x50]), Room([0u8; 0x30]));
        game!(
            PLACE_CARD, (*mut u8, usize, u32, u32, usize, i32, u32) -> usize,
            place.0.as_mut_ptr(), seat, handle[0], PLAIN, 0, -1, entity[0]
        );
        game!(SHEET_CARD, (*mut u8, usize) -> usize, card.0.as_mut_ptr(), sheet);
        let room = game!(ALLOCATE, (usize, usize, usize) -> usize, HUMAN_SIZE, 16, heap);
        if room == 0 {
            return None;
        }
        // O jogo não escreve em tudo o que lê: o que sobrou de outro uso desta memória não pode valer.
        std::ptr::write_bytes(
            std::ptr::with_exposed_provenance_mut::<u8>(room),
            0,
            HUMAN_SIZE,
        );
        BIRTH.store(kind, Release);
        let who = game!(HUMAN, (usize, *mut u8, *mut u8) -> usize, room, place.0.as_mut_ptr(), card.0.as_mut_ptr());
        BIRTH.store(NOTHING, Release);
        game!(CONNECT, (usize), who);
        game!(SET_KIND, (usize, u32), who, kind);
        show(who as u64, to);
        let turn = m.array::<4>(order as u64 + 0x10)?;
        let mut turned = Room([0u8; 16]);
        turned.0[4..8].copy_from_slice(&turn);
        game!(
            PLACE,
            (usize, usize, *const u8),
            who,
            order,
            turned.0.as_ptr()
        );
        // Quem nasce de um pedido fica fora da conta de distância do jogo, que o deixaria parado e invisível: este está sempre ativo.
        let [active] = m.array::<1>(who as u64 + ACTIVE)?;
        m.write(who as u64 + ACTIVE, &[active | ALWAYS]);
        let start = m.ptr(m.ptr(who as u64)? + START)? as usize;
        std::mem::transmute::<usize, unsafe extern "system" fn(usize)>(start)(who);
        Some(who)
    }
}

/// O que a ficha diz que ele veste passa para o corpo.
///
/// # Safety
/// O personagem existe, isto é um quadro do jogo e as funções foram conferidas.
unsafe fn show(who: u64, sheet: u64) {
    if let Some(drawn) = ProcessMemory.ptr(who + DRAWN_WORN) {
        // SAFETY: contrato de quem chama.
        unsafe {
            game!(COPY_WORN, (usize, usize), drawn as usize, sheet as usize);
            game!(WEAR, (usize), who as usize);
        }
    }
}

/// Para quem testa: troca armas (lugar e código) e o feitiço da pessoa, com atributos para usá-los. Dentro de um quadro do jogo.
#[cfg(debug_assertions)]
pub fn arm_me(worn: &[(usize, u32)], spell: Option<u32>) -> Option<bool> {
    let m = &ProcessMemory;
    let me = m.ptr(objects::get(objects::WORLD)? + crate::world::WORLD_PLAYER)?;
    let sheet = m.ptr(me + SHEET)?;
    let mut p = Person::read(m, sheet)?;
    for (at, code) in worn {
        *p.worn.get_mut(*at)? = *code;
    }
    p.traits = [40; TRAIT_COUNT];
    p.learned = [5; 2];
    if let Some(spell) = spell {
        (p.spells[0], p.spell) = (spell, 0);
    }
    // SAFETY: só nos testes, com a pessoa achada agora, dentro de um quadro.
    let done = p.dress(sheet);
    unsafe { show(me, sheet) };
    Some(done)
}

/// O que alguém com corpo de pessoa tem nas mãos: como segura, qual das armas de cada uma (a esquerda e a direita) e qual feitiço.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub grasp: u32,
    pub hands: [u32; 2],
    pub spell: u32,
}

fn held_by<M: Memory>(m: &M, sheet: u64) -> Option<Held> {
    let [grasp, left, right] = numbers(&m.block(sheet + STANCE, 12)?);
    let spell = m.u32(m.ptr(sheet + SPELLS)? + SPELL_NOW)?;
    let fine = grasp < 4 && left < 3 && right < 3;
    fine.then_some(Held {
        grasp,
        hands: [left, right],
        // Sem feitiço nenhum, o primeiro lugar.
        spell: if spell < SPELL_COUNT as u32 { spell } else { 0 },
    })
}

pub fn held(who: u64) -> Option<Held> {
    held_by(&ProcessMemory, ProcessMemory.ptr(who + SHEET)?)
}

/// Põe isto nas mãos dele, se for outra coisa. Falso = ficou como estava.
///
/// # Safety
/// Num quadro do jogo, com o personagem achado agora.
pub unsafe fn hold(who: u64, new: Held) -> bool {
    let m = &ProcessMemory;
    let Some(sheet) = m.ptr(who + SHEET).filter(|_| ready()) else {
        return false;
    };
    let fine = new.grasp < 4 && new.hands.iter().all(|h| *h < 3) && new.spell < SPELL_COUNT as u32;
    let Some(old) = held_by(m, sheet).filter(|old| fine && *old != new) else {
        return false;
    };
    if old.spell != new.spell
        && let Some(magic) = m.ptr(sheet + SPELLS)
    {
        m.write(magic + SPELL_NOW, &new.spell.to_le_bytes());
    }
    if (old.grasp, old.hands) != (new.grasp, new.hands) {
        let all = [new.grasp, new.hands[0], new.hands[1]].map(u32::to_le_bytes);
        m.write(sheet + STANCE, all.as_flattened());
        // SAFETY: contrato de quem chama; `ready` conferiu as funções.
        unsafe { show(who, sheet) };
    }
    true
}

/// Troca a roupa de um corpo que já existe. Dentro de um quadro do jogo.
pub fn change(id: u32, p: &Person) -> bool {
    let m = &ProcessMemory;
    let world = objects::get(objects::WORLD);
    let who = world.and_then(|w| world::made(m, w, id));
    let Some((who, sheet)) = who.and_then(|w| Some((w, m.ptr(w + SHEET)?))) else {
        return false;
    };
    let tables = objects::get(objects::PARAMS);
    let p = tables.map_or(p.clone(), |t| p.clone().known(m, t));
    // SAFETY: achado agora, neste quadro; é um corpo nosso, e as funções foram conferidas ao criá-lo.
    p.dress(sheet) && {
        unsafe { show(who, sheet) };
        true
    }
}

/// O inimigo dono de `targets` passa a ver `who`. Dentro de um quadro do jogo, com os dois lidos nele.
pub fn notice(targets: u64, who: u64) -> bool {
    let (at_notice, code) = NOTICE;
    if ProcessMemory.array::<16>(module_base() + at_notice) != Some(code) {
        return false;
    }
    // SAFETY: função conferida; os dois objetos estão vivos neste quadro (contrato de quem chama).
    unsafe { game!(NOTICE, (usize, usize), targets as usize, who as usize) };
    true
}

/// Existe enquanto um corpo com rosto está nascendo. Achado ao abrir o jogo: da outra vez ele caiu aí, e agora o amigo vem como sempre.
static TRYING: OnceLock<PathBuf> = OnceLock::new();
static OFF: AtomicBool = AtomicBool::new(false);
const TRYING_FILE: &str = "criando-corpo.txt";

/// `dir` = a pasta de dados deste jogo. Devolve falso se o jogo caiu da outra vez.
pub fn remember(dir: &Path) -> bool {
    let file = dir.join(TRYING_FILE);
    let fell = std::fs::remove_file(&file).is_ok();
    OFF.store(fell, Release);
    let _ = TRYING.set(file);
    !fell
}

pub fn trying() {
    if let Some(file) = TRYING.get() {
        let _ = std::fs::write(
            file,
            "O ModBridge apaga este arquivo quando o corpo do amigo aparece.",
        );
    }
}

pub fn fine() {
    if let Some(file) = TRYING.get() {
        let _ = std::fs::remove_file(file);
    }
}

/// Pronto para criar gente? Liga os ganchos na primeira vez.
pub fn ready() -> bool {
    static ONCE: Once = Once::new();
    if OFF.load(Acquire) {
        return false;
    }
    ONCE.call_once(|| {
        if let Err(e) = start() {
            tracing::error!("o amigo aparece com o corpo do costume: {e}");
        }
    });
    BUILD_ORIGINAL.load(Acquire) != 0
}

fn start() -> Result<(), String> {
    let base = module_base();
    let wrong = ALL
        .iter()
        .find(|(at, code)| ProcessMemory.array::<16>(base + at) != Some(*code));
    if let Some((at, _)) = wrong {
        return Err(format!("a função {at:x} é outra nesta versão do jogo"));
    }
    let table = base + HUMAN_TABLE;
    let mut object = std::ptr::with_exposed_provenance_mut::<usize>(table as usize);
    // SAFETY: funções e tabela do executável do jogo, que nunca sai da memória, conferidas acima; os desvios têm as mesmas assinaturas.
    unsafe {
        let mut kind = VtableHook::new(
            (&raw mut object).cast(),
            KIND_SLOT,
            kind_of as KindOf as usize,
        )
        .map_err(|e| e.to_string())?;
        KIND_ORIGINAL.store(kind.original(), Release);
        kind.install().map_err(|e| e.to_string())?;
        std::mem::forget(kind);
        let mut hook =
            InlineHook::new(at(BUILD), build as Build as usize).map_err(|e| e.to_string())?;
        let original = hook.trampoline();
        BUILD_ORIGINAL.store(original, Release);
        hook.install().map_err(|e| {
            BUILD_ORIGINAL.store(0, Release);
            e.to_string()
        })?;
        std::mem::forget(hook);
    }
    Ok(())
}

/// O corpo que chegou, já sem o que este jogo não tem.
pub fn received(text: &str) -> Option<Person> {
    let tables = objects::get(objects::PARAMS)?;
    Some(Person::parse(text)?.known(&ProcessMemory, tables))
}

/// Para quem testa: os atributos da pessoa passam a ser estes, todos iguais. Dentro de um quadro do jogo.
#[cfg(debug_assertions)]
pub fn traits_of_me(all: u32) -> Option<bool> {
    let m = &ProcessMemory;
    let me = m.ptr(objects::get(objects::WORLD)? + crate::world::WORLD_PLAYER)?;
    let bytes = [all; TRAIT_COUNT].map(u32::to_le_bytes);
    Some(m.write(m.ptr(me + SHEET)? + TRAITS, bytes.as_flattened()))
}

/// Para quem testa: o mesmo corpo com esta arma na mão direita, segurada assim.
#[cfg(debug_assertions)]
pub fn armed(text: &str, code: u32, grasp: u32) -> Option<String> {
    let mut p = Person::parse(text)?;
    p.worn[1] = code;
    p.stance[0] = grasp;
    p.stance[2] = 0;
    p.traits = [40; TRAIT_COUNT];
    Some(p.text())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    fn sheet() -> Fake {
        let m = Fake::new(0x1000);
        m.put(BASE + SEX, &[1]);
        m.put(BASE + CLASS, &[6]);
        m.number(BASE + LEVEL, 27);
        m.put(BASE + FACE, &FACE_HEAD);
        m.put(BASE + FACE + 0x40, &[0x6E, 0x80]);
        m.number(BASE + STANCE, 1);
        for i in 0..PIECES as u64 {
            m.number(BASE + WORN + i * 4, 30_000_000 + i as i32);
        }
        let magic = BASE + 0x800;
        m.pointer(BASE + SPELLS, magic);
        for i in 0..SPELL_COUNT as u64 {
            m.number(magic + SPELL_LIST + i * 8, 1_200_000 + i as i32);
        }
        m.number(magic + SPELL_NOW, 3);
        m
    }

    #[test]
    fn a_person_goes_and_comes_back_the_same() {
        let p = Person::read(&sheet(), BASE).unwrap();
        let text = p.text();
        assert!(text.len() < 1024 && text.starts_with(MARK));
        assert_eq!(Person::parse(&text), Some(p.clone()));
        assert_eq!((p.spells[13], p.spell), (1_200_013, 3));
        let mut other = p.clone();
        other.worn[12] = NOTHING;
        assert!(other.same_body(&p) && other != p);
        other.face[0x40] = 1;
        assert!(!other.same_body(&p));
    }

    #[test]
    fn a_game_that_fell_uses_the_old_body_next_time() {
        let dir = std::env::temp_dir().join(format!("mb-ds3-corpo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(remember(&dir));
        trying();
        assert!(!remember(&dir) && !ready());
        // Só uma vez: na outra abertura tenta de novo.
        assert!(remember(&dir));
        trying();
        fine();
        assert!(remember(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_is_not_a_person_is_refused() {
        let m = sheet();
        let good = Person::read(&m, BASE).unwrap().text();
        for bad in [
            "",
            "ds3-2:",
            "ds3-2:zz",
            &good[..good.len() - 2],
            &good.replace("ds3-2", "ds3-9"),
        ] {
            assert_eq!(Person::parse(bad), None);
        }
        m.put(BASE + CLASS, &[200]);
        assert_eq!(Person::read(&m, BASE), None);
        m.put(BASE + CLASS, &[6]);
        m.put(BASE + FACE, b"XXXX");
        assert_eq!(Person::read(&m, BASE), None);
    }
}

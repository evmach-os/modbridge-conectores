//! O que o amigo abriu ou acendeu aparece aqui na hora. A marca sozinha não basta: a porta já conta como aberta, mas continua desenhada fechada
//! até o mapa carregar de novo; e a fogueira só ganha a viagem, porque quem a acende é o nível dela, guardado à parte.
//!
//! Nos dois casos a mudança é feita por funções do próprio jogo, dentro de um quadro dele.

use std::sync::{Mutex, OnceLock, PoisonError};

use mb_loader::memory::{Memory, ProcessMemory, i32_at, module_base, u64_at};

use crate::{objects, params};

/// Quem cuida dos objetos que se usam: um bloco por mapa carregado.
const USABLES: u64 = 0x475_2F20;
pub const BLOCKS: u64 = 0x20;
pub const BLOCK_LIST: u64 = 0x28;
const BLOCK: usize = 0xC0;
const BLOCK_MAP: usize = 0x00;
pub const BLOCK_OBJECTS: usize = 0x78;
pub const BLOCK_COUNT: usize = 0x80;
/// Um objeto do bloco.
pub const OBJECT: usize = 0x130;
const OBJECT_ENTITY: usize = 0x0C;
const OBJECT_BODY: usize = 0x50;
const OBJECT_DOING: usize = 0x54;
const OBJECT_STATE: usize = 0x88;
const OBJECT_SIDE: usize = 0xAC;
/// Ninguém o usou ainda. Fica diferente disto quando alguém o usa e quando o roteiro do mapa o dá por usado.
const IDLE: i32 = 0;
/// Ele está no meio da animação.
const MOVING: i32 = 3;
/// As classes de estado que guardam a marca: porta, objeto que vai e volta, e porta que só abre por um lado.
const STATES: [u64; 3] = [0x278_85B8, 0x278_8688, 0x278_8758];
const STATE_FLAG: u64 = 0x10;
const OPEN: u32 = 1;
const NOBODY: u32 = u32::MAX;
/// Mais do que isto é memória estragada.
const MANY_BLOCKS: u32 = 64;
const MANY_OBJECTS: i32 = 8_000;

/// "Outro jogador usou este objeto": bloco, posição, personagem e estado novo. Toca a animação e avisa os roteiros do mapa.
const USE: u64 = 0x4B_B710;
const USE_CODE: [u8; 16] = [
    0x44, 0x89, 0x44, 0x24, 0x18, 0x55, 0x53, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41,
];
/// O nível de uma fogueira, pela entidade; 0 = apagada.
const LEVEL: u64 = 0x54_5C30;
const LEVEL_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x18, 0x56, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8B, 0x05, 0x07, 0x12, 0x21,
];
/// Acende: é o que o jogo chama quando a pessoa acende uma. Também serve para a de um mapa que não está carregado.
const LIGHT: u64 = 0x54_6C30;
const LIGHT_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x08, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x05, 0x07, 0x02, 0x21,
];
/// Pede à fogueira que se acenda no próximo quadro, como quando a pessoa põe a mão nela: com as faíscas, o nível e a marca. Só vale com o mapa
/// dela carregado. Acesa só pelo nível, ela não toca nada disso.
const ASK: u64 = 0x54_6D50;
const ASK_CODE: [u8; 7] = [0x89, 0x0D, 0x02, 0xA5, 0x01, 0x04, 0xC3];
/// Quantas vezes se confere se ela acendeu, antes de pôr o nível nós mesmos.
const CHECKS: u32 = 4;
/// Pede às fogueiras do mapa que se desenhem de novo, no próximo quadro.
const REDRAW: u64 = 0x54_6D30;
const REDRAW_CODE: [u8; 8] = [0xC6, 0x05, 0x25, 0xFC, 0x20, 0x04, 0x01, 0xC3];
/// Quem guarda o nível de cada fogueira.
const FIRES_OWNER: u64 = 0x475_6E48;
const FIRES: u64 = 0xBB0;

type Use = unsafe extern "system" fn(u64, i32, u32, u32) -> u8;
type Level = unsafe extern "system" fn(u32) -> i32;
type Light = unsafe extern "system" fn(u32, u8);
type Ask = unsafe extern "system" fn(u32);
type Redraw = unsafe extern "system" fn();

/// As fogueiras a que pedimos que se acendam, e quantas vezes já conferimos.
static ASKED: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

/// Portas que ainda não puderam se abrir aqui, e quantas vezes já tentamos: trancada por um roteiro, no meio de um movimento ou sem corpo.
static STUCK: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
/// Uns dez segundos.
const TRIES: u32 = 20;

/// Um bloco com os objetos dele, como estavam na hora da leitura.
pub struct Block {
    pub at: u64,
    pub map: u64,
    objects: Vec<u8>,
}

/// Um objeto da lista do jogo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Usable {
    pub block: u64,
    pub index: i32,
}

/// Como está um objeto.
pub struct State {
    pub entity: i32,
    body: i32,
    doing: i32,
}

impl State {
    /// Está no mundo, e ninguém o usou.
    pub fn is_closed(&self) -> bool {
        self.body != -1 && self.doing == IDLE
    }
}

impl Block {
    pub fn object(&self, index: i32) -> Option<State> {
        let all = self.objects.as_chunks::<OBJECT>().0;
        let object = all.get(usize::try_from(index).ok()?)?;
        Some(State {
            entity: i32_at(object, OBJECT_ENTITY)?,
            body: i32_at(object, OBJECT_BODY)?,
            doing: i32_at(object, OBJECT_DOING)?,
        })
    }
}

/// Os blocos dos mapas carregados.
pub fn blocks<M: Memory>(m: &M, all: u64) -> Vec<Block> {
    let count = m
        .u32(all + BLOCKS)
        .filter(|n| (1..=MANY_BLOCKS).contains(n));
    let Some((list, count)) = m.ptr(all + BLOCK_LIST).zip(count) else {
        return Vec::new();
    };
    let read = |at: u64| {
        let block = m.block(at, BLOCK)?;
        let map = u64_at(&block, BLOCK_MAP).filter(|map| *map != 0)?;
        let count = i32_at(&block, BLOCK_COUNT).filter(|n| (1..=MANY_OBJECTS).contains(n))?;
        let objects = m.block(u64_at(&block, BLOCK_OBJECTS)?, count as usize * OBJECT)?;
        Some(Block { at, map, objects })
    };
    let all = (0..u64::from(count)).map(|i| list + i * BLOCK as u64);
    all.filter_map(read).collect()
}

/// Quem cuida dos objetos, com a função de usar conferida.
pub fn keeper() -> Option<u64> {
    ProcessMemory
        .ptr(module_base() + USABLES)
        .filter(|_| known())
}

/// Usa um objeto como se outro jogador o tivesse usado. Falso = o jogo não quis.
///
/// # Safety
/// Só dentro de um quadro do jogo, com [`keeper`] conferido e o objeto lido neste mesmo quadro.
pub unsafe fn use_one(which: Usable) -> bool {
    let f = (module_base() + USE) as usize;
    // SAFETY: as condições são as desta função.
    unsafe { std::mem::transmute::<usize, Use>(f)(which.block, which.index, NOBODY, OPEN) != 0 }
}

/// Os objetos com esta marca: o bloco, a posição nele e se ele pode se abrir agora. Não pode o que não tem corpo e o que já está se mexendo. Os lados de uma porta são
/// objetos à parte, que seguem o principal.
fn usables<M: Memory>(m: &M, all: u64, states: &[u64], flag: u32) -> Vec<(u64, i32, bool)> {
    let mut found = Vec::new();
    for block in blocks(m, all) {
        let is = |object: &[u8]| {
            let state = u64_at(object, OBJECT_STATE).filter(|s| *s != 0)?;
            let ready =
                i32_at(object, OBJECT_BODY)? != -1 && i32_at(object, OBJECT_DOING)? != MOVING;
            let ours = i32_at(object, OBJECT_SIDE)? == 0 && states.contains(&m.ptr(state)?);
            (ours && m.u32(state + STATE_FLAG)? == flag).then_some(ready)
        };
        let ours = (0..).zip(block.objects.as_chunks::<OBJECT>().0);
        found.extend(ours.filter_map(|(i, o)| is(o).map(|ready| (block.at, i, ready))));
    }
    found
}

/// As funções são as desta versão do jogo?
fn known() -> bool {
    static KNOWN: OnceLock<bool> = OnceLock::new();
    *KNOWN.get_or_init(|| {
        let at = |f: u64| module_base() + f;
        let fine = ProcessMemory.array(at(USE)) == Some(USE_CODE)
            && ProcessMemory.array(at(LEVEL)) == Some(LEVEL_CODE)
            && ProcessMemory.array(at(LIGHT)) == Some(LIGHT_CODE)
            && ProcessMemory.array(at(ASK)) == Some(ASK_CODE)
            && ProcessMemory.array(at(REDRAW)) == Some(REDRAW_CODE);
        if !fine {
            tracing::warn!("portas e fogueiras do amigo só aparecem ao recarregar: outra versão");
        }
        fine
    })
}

/// Mostra agora o que esta marca, que acabou de ser ligada, muda no mundo. Sem o mapa carregado, a marca já basta para a porta.
///
/// # Safety
/// Só dentro de um quadro do jogo, com a partida aberta.
pub unsafe fn show(flag: u32) {
    if !known() {
        return;
    }
    let (m, base) = (&ProcessMemory, module_base());
    let f = |at: u64| (base + at) as usize;
    // SAFETY: as condições são as desta função.
    if !unsafe { unlock(flag) } {
        stuck().push((flag, 0));
    }
    let fires = objects::get(objects::PARAMS).and_then(|p| params::bonfires(m, p));
    let mut fires = (fires.into_iter().flatten()).filter(|fire| fire.flag == flag);
    if let Some(fire) = fires.next().filter(|_| fires_are_here()) {
        // SAFETY: funções conferidas pelo começo; a lista das fogueiras existe, a entidade veio da tabela do jogo, e isto é um quadro dele.
        let level = unsafe {
            let level = std::mem::transmute::<usize, Level>(f(LEVEL))(fire.entity);
            if level == 0 {
                std::mem::transmute::<usize, Ask>(f(ASK))(fire.entity);
                asked().push((fire.entity, 0));
                crate::notice::lit(fire.entity);
            }
            level
        };
        tracing::info!("marca {flag}: fogueira {} no nível {level}", fire.entity);
    }
}

/// Abre os objetos desta marca. Falso = algum está aqui e não abriu: vale tentar de novo.
///
/// # Safety
/// Como em [`show`], com as funções conferidas.
unsafe fn unlock(flag: u32) -> bool {
    let (m, base) = (&ProcessMemory, module_base());
    let Some(all) = m.ptr(base + USABLES) else {
        return true;
    };
    let mut fine = true;
    for (block, i, ready) in usables(m, all, &STATES.map(|s| base + s), flag) {
        // SAFETY: função conferida pelo começo; o objeto está agora na lista do jogo, e isto é um quadro dele.
        let done = ready && unsafe { use_one(Usable { block, index: i }) };
        if done {
            tracing::info!("marca {flag}: objeto {i} aberto agora");
        }
        fine &= done;
    }
    fine
}

fn stuck() -> std::sync::MutexGuard<'static, Vec<(u32, u32)>> {
    STUCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn asked() -> std::sync::MutexGuard<'static, Vec<(u32, u32)>> {
    ASKED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A lista das fogueiras do jogo existe.
fn fires_are_here() -> bool {
    let owner = ProcessMemory.ptr(module_base() + FIRES_OWNER);
    owner.is_some_and(|o| ProcessMemory.ptr(o + FIRES).is_some())
}

/// Falta abrir alguma porta, ou conferir alguma fogueira.
pub fn any() -> bool {
    !asked().is_empty() || !stuck().is_empty()
}

/// Tenta de novo as portas que não abriram, e confere as fogueiras pedidas. A de um mapa que não está carregado não se acende sozinha: ganha o nível, e aparece acesa quando o mapa vier.
///
/// # Safety
/// Só dentro de um quadro do jogo, com a partida aberta.
pub unsafe fn finish() {
    stuck().retain_mut(|(flag, tries)| {
        *tries += 1;
        // SAFETY: só há portas aqui com as funções conferidas, e as condições são as desta função.
        let done = unsafe { unlock(*flag) };
        if !done && *tries >= TRIES {
            tracing::warn!("marca {flag}: a porta não abriu aqui; abre quando o mapa recarregar");
        }
        !done && *tries < TRIES
    });
    if !fires_are_here() {
        return;
    }
    let f = |at: u64| (module_base() + at) as usize;
    asked().retain_mut(|(entity, checks)| {
        // SAFETY: só há pedidos com as funções conferidas; a lista das fogueiras existe, e isto é um quadro do jogo.
        let level = || unsafe { std::mem::transmute::<usize, Level>(f(LEVEL))(*entity) };
        *checks += 1;
        if level() == 0 && *checks < CHECKS {
            return true;
        }
        let here = level() != 0;
        if !here {
            // SAFETY: as mesmas condições.
            unsafe {
                std::mem::transmute::<usize, Light>(f(LIGHT))(*entity, 0);
                std::mem::transmute::<usize, Redraw>(f(REDRAW))();
            }
        }
        tracing::info!(
            "fogueira {entity}: nível {}, acesa na tela: {here}",
            level()
        );
        false
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    const CLASS: u64 = BASE + 0x3F00;

    #[test]
    fn a_flag_finds_only_the_door_that_can_open_now() {
        let m = Fake::new(0x4000);
        let find = |flag| usables(&m, BASE, &[CLASS], flag);
        assert_eq!(find(64_000_250), []); // carregando
        let (list, objects, states) = (BASE + 0x100, BASE + 0x1000, BASE + 0x3000);
        m.number(BASE + BLOCKS, 2);
        m.pointer(BASE + BLOCK_LIST, list);
        // O primeiro bloco está vazio, como o de um mapa que saiu da memória.
        let block = list + BLOCK as u64;
        m.pointer(block + BLOCK_MAP as u64, 1);
        m.pointer(block + BLOCK_OBJECTS as u64, objects);
        m.number(block + BLOCK_COUNT as u64, 3);
        let object = |i: u64| objects + i * OBJECT as u64;
        for i in 0..3 {
            let state = states + i * 0x20;
            m.pointer(object(i) + OBJECT_STATE as u64, state);
            m.pointer(state, CLASS);
            m.number(state + STATE_FLAG, 64_000_250);
        }
        m.number(object(0) + OBJECT_SIDE as u64, 1); // o outro lado de uma porta
        m.number(states + 0x40 + STATE_FLAG, 64_000_251);
        assert_eq!(find(64_000_250), [(block, 1, true)]);
        assert_eq!(find(64_000_251), [(block, 2, true)]);
        assert_eq!(find(64_000_252), []);

        m.number(object(1) + OBJECT_DOING as u64, MOVING);
        assert_eq!(find(64_000_250), [(block, 1, false)], "fica para depois");
        m.number(object(1) + OBJECT_DOING as u64, 4);
        assert_eq!(find(64_000_250), [(block, 1, true)]);
        m.number(object(1) + OBJECT_BODY as u64, -1); // ainda sem corpo no mundo
        assert_eq!(find(64_000_250), [(block, 1, false)]);
        m.pointer(states + 0x40, CLASS + 8); // uma classe que não guarda a marca
        assert_eq!(find(64_000_251), []);
    }
}

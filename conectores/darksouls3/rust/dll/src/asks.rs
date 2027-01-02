//! O que alguém pede ao corpo: golpear, defender, aparar, rolar. O jogo lê isso uma vez por quadro, da pessoa e de todo personagem; aqui
//! lemos o que a pessoa pediu e entregamos ao corpo de um amigo o que ele pediu no jogo dele.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::hooks::InlineHook;
use mb_loader::memory::{Memory, ProcessMemory, module_base};

/// A leitura de cada quadro, e como ela começa nesta versão do jogo.
const READ: u64 = 0x99_1100;
const CODE: [u8; 16] = [
    0x41, 0x56, 0x48, 0x83, 0xEC, 0x40, 0x48, 0xC7, 0x44, 0x24, 0x20, 0xFE, 0xFF, 0xFF, 0xFF, 0x48,
];
/// Quantas flechas ou virotes há para a arma de uma das mãos.
const AMMO: u64 = 0x8B_B060;
const AMMO_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x08, 0x48, 0x89, 0x6C, 0x24, 0x10, 0x48, 0x89, 0x74, 0x24, 0x18, 0x57,
];
/// De quem são os pedidos; e, no personagem, o caminho até eles e até a energia dos feitiços.
const WHO: u64 = 0x08;
const MODULES: u64 = 0x1F90;
const MODULE_ASKS: u64 = 0x80;
const MODULE_HEALTH: u64 = 0x18;
const ENERGY: u64 = 0xE4;
const ENERGY_MOST: u64 = 0xE8;
/// Um bit por pedido.
const NOW: u64 = 0x10;
const BEFORE: u64 = 0x18;
/// A tabela de funções do tempo de um quadro.
const TIME: u64 = 0x274_57D8;
/// Pular: dura um quadro, e só vale disparando, com o `0x20` junto.
const JUMP: u64 = 0x4000;
/// Golpe, golpe forte, defender, habilidade da outra mão (aparar), correr, recuar, rolar, pular e o feitiço de cada mão. Usar e pegar ficam de fora: agiriam no mundo daqui.
const SHARED: u64 =
    0x1 | 0x2 | 0x4 | 0x8 | 0x20 | 0x1000 | 0x2000 | JUMP | 0x8000 | 0x1_0000 | 0x20_0000;
/// O jogo tem 25 pedidos, e este é o de todos eles.
const ALL: u64 = 0x1FF_FFFF;
/// Ficam de fora de propósito: usar e pegar, e usar um item.
const LEFT_OUT: u64 = 0x10 | 0x80;
/// Se a sala se cala, ninguém fica defendendo para sempre.
const LASTS: Duration = Duration::from_secs(60);
/// Um toque dura pelo menos isto: a pessoa pode soltar antes de o amigo saber que ela apertou.
const TAP: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Default)]
struct Given {
    bits: u64,
    until: Option<Instant>,
    /// O que ainda segura do pedido anterior.
    tail: u64,
    tail_until: Option<Instant>,
    /// O que ele tem, no jogo dele, para gastar com feitiços e com o arco.
    energy: u32,
    ammo: u32,
}

impl Given {
    fn now(&self, at: Instant) -> u64 {
        let live = |bits, until: Option<Instant>| {
            if until.is_some_and(|u| at < u) {
                bits
            } else {
                0
            }
        };
        live(self.bits, self.until) | live(self.tail, self.tail_until)
    }

    fn next(&self, [bits, energy, ammo]: [u64; 3], at: Instant) -> Self {
        Self {
            bits,
            energy: energy as u32,
            ammo: ammo as u32,
            until: Some(at + LASTS),
            tail: self.now(at),
            tail_until: Some(at + TAP),
        }
    }
}

/// As cópias de inimigos que são pessoas: a inteligência daqui pede golpes como quem joga, e quem decide os golpes é o jogo do dono.
static HUSHED: Mutex<Option<HashMap<u64, Instant>>> = Mutex::new(None);
/// Vale por pouco tempo: se a sala para de guiá-lo, ele volta a lutar sozinho.
const HUSH: Duration = Duration::from_millis(300);
/// O que a cópia ainda decide: defender e correr.
const OWN: u64 = 0x4 | 0x20;

/// Por um instante, este corpo não golpeia, não rola nem usa nada por conta própria.
pub fn hush(at: u64) {
    start();
    let mut all = HUSHED.lock().unwrap_or_else(PoisonError::into_inner);
    let all = all.get_or_insert_default();
    let now = Instant::now();
    all.retain(|_, until| now < *until);
    all.insert(at, now + HUSH);
}

fn is_hushed(at: u64) -> bool {
    let all = HUSHED.lock().unwrap_or_else(PoisonError::into_inner);
    let until = all.as_ref().and_then(|all| all.get(&at));
    until.is_some_and(|until| Instant::now() < *until)
}

type Read = unsafe extern "system" fn(usize, usize) -> usize;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static MINE: AtomicU64 = AtomicU64::new(0);
/// O que a pessoa pede agora, e o que pediu desde a última pergunta.
static HELD: AtomicU64 = AtomicU64::new(0);
static SINCE: AtomicU64 = AtomicU64::new(0);
/// Os pedidos da pessoa que o corpo do amigo não recebe, e os que já foram para o log.
static UNKNOWN: AtomicU64 = AtomicU64::new(0);
static NOTED: AtomicU64 = AtomicU64::new(0);
static AMMO_LEFT: AtomicU64 = AtomicU64::new(1);
pub static TEST_AMMO: AtomicUsize = AtomicUsize::new(0);
static AMMO_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static GIVEN: Mutex<Option<HashMap<u64, Given>>> = Mutex::new(None);

unsafe extern "system" fn read(asks: usize, time: usize) -> usize {
    let at = asks as u64;
    if at == MINE.load(Acquire) {
        let raw = asked(at);
        UNKNOWN.fetch_or(raw & ALL & !SHARED & !LEFT_OUT, AcqRel);
        let bits = raw & SHARED;
        HELD.store(bits, Release);
        SINCE.fetch_or(bits, AcqRel);
    } else if is_hushed(at) {
        ProcessMemory.write(at + NOW, &(asked(at) & OWN).to_le_bytes());
    }
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    unsafe { std::mem::transmute::<usize, Read>(ORIGINAL.load(Acquire))(asks, time) }
}

type Ammo = unsafe extern "system" fn(usize, u32) -> u32;

/// O corpo de um amigo não carrega flechas: vale a conta do jogo dele.
unsafe extern "system" fn ammo(who: usize, hand: u32) -> u32 {
    let at = modules(who as u64).and_then(|all| ProcessMemory.ptr(all + MODULE_ASKS));
    let given = GIVEN.lock().unwrap_or_else(PoisonError::into_inner);
    let his = (given.as_ref()).and_then(|g| Some(g.get(&at?)?.ammo));
    drop(given);
    if let Some(his) = his {
        return his;
    }
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    let count =
        unsafe { std::mem::transmute::<usize, Ammo>(AMMO_ORIGINAL.load(Acquire))(who, hand) };
    // Quem testa dá flechas a quem não tem.
    if cfg!(debug_assertions) && TEST_AMMO.load(Relaxed) > 0 {
        return TEST_AMMO.load(Relaxed) as u32;
    }
    if at == Some(MINE.load(Acquire)) {
        AMMO_LEFT.store(u64::from(count.min(999)), Release);
    }
    count
}

fn modules(who: u64) -> Option<u64> {
    ProcessMemory.ptr(who + MODULES)
}

/// Onde está a energia de quem faz estes pedidos.
fn energy(at: u64) -> Option<u64> {
    ProcessMemory.ptr(modules(ProcessMemory.ptr(at + WHO)?)? + MODULE_HEALTH)
}

fn asked(at: u64) -> u64 {
    ProcessMemory
        .array::<8>(at + NOW)
        .map_or(0, u64::from_le_bytes)
}

/// Quem faz estes pedidos está defendendo?
pub fn guards(at: u64) -> bool {
    asked(at) & 0x4 != 0
}

/// O tempo do quadro, como o jogo o passa.
#[repr(C)]
struct Time {
    table: u64,
    seconds: f32,
}

/// O jogo só lê os pedidos de quem tem uma pessoa ou uma inteligência no comando. O corpo de um amigo não tem nenhuma das duas: a leitura
/// dele é aqui, uma vez por quadro. Chamado pelo jogo, no quadro dele, depois de o movimento estar decidido.
pub fn drive(at: u64, seconds: f32) {
    let original = ORIGINAL.load(Acquire);
    let given = GIVEN.lock().unwrap_or_else(PoisonError::into_inner);
    let his = (given.as_ref()).and_then(|g| g.get(&at).copied());
    drop(given);
    let Some(his) = his.filter(|_| original != 0) else {
        return;
    };
    let bits = his.now(Instant::now());
    let m = &ProcessMemory;
    if let Some(energy) = energy(at) {
        if m.u32(energy + ENERGY_MOST)
            .is_some_and(|most| most < his.energy)
        {
            m.write(energy + ENERGY_MOST, &his.energy.to_le_bytes());
        }
        m.write(energy + ENERGY, &his.energy.to_le_bytes());
    }
    m.write(at + BEFORE, &asked(at).to_le_bytes());
    m.write(at + NOW, &bits.to_le_bytes());
    let time = Time {
        table: module_base() + TIME,
        seconds,
    };
    // SAFETY: a função foi conferida ao ligar o gancho; `at` é de um personagem que o jogo está atualizando agora.
    unsafe {
        std::mem::transmute::<usize, Read>(original)(at as usize, (&raw const time) as usize);
    }
}

fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let at = module_base() + READ;
        if ProcessMemory.array::<16>(at) != Some(CODE) {
            tracing::warn!("os amigos não repetem os movimentos: esta versão do jogo é outra");
            return;
        }
        // SAFETY: função conferida pelo começo; o desvio tem a mesma assinatura e passa tudo adiante.
        let done = unsafe {
            InlineHook::new(at as usize, read as Read as usize).and_then(|mut hook| {
                ORIGINAL.store(hook.trampoline(), Release);
                hook.install()?;
                std::mem::forget(hook);
                Ok(())
            })
        };
        if let Err(e) = done {
            tracing::warn!("os amigos não repetem os movimentos: {e}");
        }
        let at = module_base() + AMMO;
        if ProcessMemory.array::<16>(at) != Some(AMMO_CODE) {
            tracing::warn!("os amigos não atiram com arco: esta versão do jogo é outra");
            return;
        }
        // SAFETY: como acima.
        let done = unsafe {
            InlineHook::new(at as usize, ammo as Ammo as usize).and_then(|mut hook| {
                AMMO_ORIGINAL.store(hook.trampoline(), Release);
                hook.install()?;
                std::mem::forget(hook);
                Ok(())
            })
        };
        if let Err(e) = done {
            tracing::warn!("os amigos não atiram com arco: {e}");
        }
    });
}

/// `at` = onde ficam os pedidos da pessoa. O que ela pediu desde a última vez, no nome que o mesmo jogo entende.
pub fn mine(at: u64) -> String {
    start();
    if MINE.swap(at, AcqRel) != at {
        HELD.store(0, Release);
        SINCE.store(0, Release);
    }
    let unknown = UNKNOWN.load(Acquire);
    let new = unknown & !NOTED.swap(unknown, AcqRel);
    if new != 0 {
        tracing::info!("pedidos {new:x} da pessoa não vão para os amigos");
    }
    let left = energy(at).and_then(|e| ProcessMemory.u32(e + ENERGY));
    let bits = SINCE.swap(0, AcqRel) | HELD.load(Acquire);
    text([bits, left.unwrap_or(0).into(), AMMO_LEFT.load(Acquire)])
}

/// Os pedidos, a energia e a munição. Sem pedido, nada: o que sobra só importa na hora de usar.
fn text([bits, energy, ammo]: [u64; 3]) -> String {
    if bits == 0 {
        String::new()
    } else {
        format!("{bits:x} {energy:x} {ammo:x}")
    }
}

/// O que [`mine`] deu tem um ataque? Defender, correr, recuar, rolar e pular não ferem.
pub fn attacks(asks: &str) -> bool {
    parse(asks)[0] & !(0x4 | 0x20 | 0x1000 | 0x2000 | JUMP | 0x20_0000) != 0
}

/// Um golpe ou a defesa: quem está parado e pede isto se mexe logo.
pub fn shows(asks: &str) -> bool {
    parse(asks)[0] & 0x7 != 0
}

/// Vem de outro computador: só passa o que conhecemos.
fn parse(what: &str) -> [u64; 3] {
    let mut all = (what.split(' ')).map(|n| u64::from_str_radix(n, 16).unwrap_or(0));
    let mut next = || all.next().unwrap_or(0);
    [next() & SHARED, next().min(9999), next().min(999)]
}

/// O corpo de um amigo passa a pedir isto. `at` = onde ficam os pedidos dele.
pub fn give(at: u64, what: &str) {
    start();
    let mut all = GIVEN.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    let all = all.get_or_insert_default();
    all.retain(|_, g| g.until.is_some_and(|u| now < u));
    let old = all.get(&at).copied().unwrap_or_default();
    let mut new = parse(what);
    if new[0] == 0 {
        // Soltou: o arco dispara agora, com o que ele tinha.
        (new[1], new[2]) = (old.energy.into(), old.ammo.into());
    }
    all.insert(at, old.next(new, now));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_asks_travel() {
        assert_eq!(text([0, 90, 5]), "");
        assert_eq!(parse(&text([0x1024, 93, 12])), [0x1024, 93, 12]);
        // Usar (0x10) e usar item (0x80) agiriam no mundo daqui.
        assert_eq!(parse("ff"), [0x2F, 0, 0]);
        assert_eq!(parse("1 fffffff fffff"), [1, 9999, 999]);
        assert_eq!(parse("x"), [0; 3]);
        // O pulo e o rolamento vão como o jogo os pede, e não são ataques.
        assert_eq!(parse("4020 0 0")[0], 0x4020);
        assert!(shows("4 0 0") && shows("1 0 0") && !shows("20 0 0") && !shows(""));
        assert!(!attacks("4020 0 0") && !attacks("202000 0 0") && attacks("1 0 0"));
    }

    #[test]
    fn a_tap_lasts_and_a_silent_room_lets_go() {
        let t = Instant::now();
        let g = Given::default().next([0x4, 9, 1], t);
        assert_eq!(g.now(t + Duration::from_secs(5)), 0x4);
        let g = g.next([0; 3], t + Duration::from_secs(5));
        assert_eq!(g.now(t + Duration::from_millis(5_050)), 0x4);
        assert_eq!(g.now(t + Duration::from_millis(5_100)), 0);
        assert_eq!(Given::default().next([1, 0, 0], t).now(t + LASTS), 0);
    }
}

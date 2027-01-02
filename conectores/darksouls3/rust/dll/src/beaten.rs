//! O chefe que um amigo derrotou com o mapa já aberto aqui. Os roteiros do chefe só conferem a derrota quando começam: sem ajuda, ele
//! continuaria de pé na arena, às vezes tapando a saída, e a cena dele ainda tocaria. Aqui esses roteiros voltam ao começo, pela função do
//! próprio jogo, como num descanso: veem a derrota, tiram o chefe dali e terminam (`conectores/darksouls3/docs/MARCAS.md`). Se a luta daqui já
//! tinha começado, esse roteiro acabou: aí o chefe cai, como numa derrota comum.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory, module_base, peek, u32_at, u64_at};

use crate::world::distance;

/// Volta um roteiro à primeira instrução, com as condições limpas.
const RESTART: u64 = 0x45_67A0;
const RESTART_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x10, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0xF9, 0xE8, 0xDE, 0x19,
];

// Um roteiro em andamento: o número, quem tem o arquivo (e nele o arquivo), a linha dele no arquivo e a próxima instrução.
const HOLDER: u64 = 0x80;
const HOLDER_FILE: u64 = 0x08;
pub const LINE: u64 = 0x88;
/// Os valores com que o mapa chamou este roteiro: os comuns servem a várias peças, e a marca de cada uma vem aqui.
const GIVEN: u64 = 0x98;
pub const NEXT: u64 = 0xA0;
// O arquivo: onde ficam as instruções e os valores delas.
const FILE_STEPS: u64 = 0x28;
const FILE_VALUES: u64 = 0x78;
const FILE_SWAPS: u64 = 0x58;
// A linha: quantas instruções, a primeira delas e se o descanso o faz recomeçar.
const LINE_COUNT: usize = 0x08;
const LINE_FIRST: usize = 0x10;
const LINE_SWAPS: usize = 0x18;
const LINE_FIRST_SWAP: usize = 0x20;
const LINE_REST: usize = 0x28;
const LINE_SIZE: usize = 0x30;
const RESTARTS: u32 = 1;
/// Cada troca: em que instrução, em que ponto dos valores dela, de que ponto dos recebidos, e quantos bytes.
const SWAP: u64 = 0x20;
const SWAP_TO: usize = 0x08;
const SWAP_FROM: usize = 0x10;
/// Cada instrução: o grupo, o número e onde estão os valores.
const STEP: u64 = 0x20;
const STEP_VALUES: usize = 0x10;
/// "Conforme esta marca, pule, termine ou vá para": grupo e números. A marca é o segundo valor.
const ON_FLAG: (u32, [u32; 3]) = (1003, [1, 2, 101]);
/// Mostra a barra de vida do chefe: é o roteiro que o esconde ou começa a luta.
const BAR: (u32, u32) = (2003, 11);
/// "Herdeiro do Fogo destruído" e "Lorde das Cinzas caído": o roteiro que espera a queda do chefe e dá as almas dela.
const PAYS: [(u32, u32); 2] = [(2003, 12), (2003, 74)];
/// Espera a pessoa apertar um botão: enquanto ele roda, o aviso fica na tela.
const BUTTON: (u32, u32) = (3, 24);
/// Os grupos abaixo deste são esperas: ali ele não está no meio de uma cena.
const ACTIONS: u32 = 1000;
/// "Espere tantos segundos".
const CLOCK: u32 = 1001;
/// A derrota é conferida logo no começo, ou depois de um preparo mais longo, mas antes de esperar por qualquer coisa: o da Dançarina arruma a sala dela
/// em 22 instruções.
const START: u64 = 12;
/// Mais instruções do que isto é memória estragada.
const LONG: u64 = 500;
/// Quem ainda estiver numa cena é visto quando ela acabar.
const TIME: Duration = Duration::from_secs(60);
/// Na luta dos dois, a queda dele chega junto com a marca, e o jogo faz o resto.
const FALL: Duration = Duration::from_secs(2);
const MOVED_M: f32 = 1.0;

struct Beaten {
    flag: u32,
    /// Falso = uma parede falsa, uma alavanca: não há luta nem almas, e o roteiro dela vale mesmo que o descanso não o recomece.
    boss: bool,
    /// Desde quando a pessoa não está lutando: a queda do chefe daqui, se foi uma luta dos dois, termina sozinha.
    calm: Option<Instant>,
    since: Instant,
    /// O roteiro que o esconde já voltou ao começo.
    hidden: bool,
    /// Caiu aqui: as almas dele, quem dá é o jogo.
    fell: bool,
    /// Onde ele estava quando o vimos.
    at: Option<[f32; 3]>,
    done: Vec<u32>,
    /// O que já se sabe de cada roteiro, pelo número, pela linha e pelos valores recebidos: são centenas, conferidos a cada quadro, e o arquivo não muda.
    known: HashMap<(u32, u64, u64), Looks>,
}

/// O que um roteiro tem a ver com a derrota de um chefe.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Looks {
    /// Nada, ou já não recomeça.
    No,
    /// Confere a derrota quando começa.
    Yes,
    /// E é o que esconde o chefe ou começa a luta.
    Bar,
    /// Dá as almas quando o chefe cai. Para ele, sumir é cair: sem voltar ao começo, pagaria além da vitória.
    Pays,
}

static ALL: Mutex<Vec<Beaten>> = Mutex::new(Vec::new());
static ANY: AtomicBool = AtomicBool::new(false);
/// Sumiram sem cair: falta a vitória na tela, que traz as almas deles.
static UNPAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn with<T>(f: impl FnOnce(&mut Vec<Beaten>) -> T) -> T {
    let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
    let r = f(&mut all);
    ANY.store(!all.is_empty(), Release);
    r
}

/// Os chefes que sumiram sem cair desde a última vez.
pub fn unpaid() -> Vec<u32> {
    std::mem::take(&mut *UNPAID.lock().unwrap_or_else(PoisonError::into_inner))
}

/// O jogo está carregando: os roteiros vão começar de novo sozinhos, já com a derrota.
pub fn forget() {
    if ANY.load(Acquire) {
        with(Vec::clear);
    }
}

/// Um amigo derrotou este chefe, e a pessoa está no mapa dele.
pub fn ask(flag: u32) {
    watch(flag, true);
}

/// Um amigo fez isto, que não é um chefe: o roteiro que confere esta marca volta ao começo e mostra como ficou.
pub fn again(flag: u32) {
    watch(flag, false);
}

fn watch(flag: u32, boss: bool) {
    with(|all| {
        all.retain(|b| b.flag != flag);
        all.push(Beaten {
            flag,
            boss,
            calm: None,
            since: Instant::now(),
            hidden: false,
            fell: false,
            at: None,
            done: Vec::new(),
            known: HashMap::new(),
        });
    });
}

/// De tempos em tempos: a pessoa está lutando? Volta os chefes (as marcas) que ninguém escondeu até agora.
pub fn tick(fighting: bool) -> Vec<u32> {
    if !ANY.load(Acquire) {
        return Vec::new();
    }
    with(|all| {
        for b in &mut *all {
            b.calm = (!fighting).then(|| b.calm.unwrap_or_else(Instant::now));
        }
        all.retain(|b| b.calm.is_none_or(|at| at.elapsed() < TIME));
        let left = |b: &&Beaten| b.boss && !b.hidden && !b.fell && b.since.elapsed() >= FALL;
        all.iter().filter(left).map(|b| b.flag).collect()
    })
}

/// Um dos que `tick` voltou está perto da pessoa, em `at`, com esta vida. Deve cair? Só se a luta daqui já começou: ela está lutando, ou ele anda. O que
/// espera por ela, ou o que o jogo escondeu, fica parado.
pub fn falls(flag: u32, fighting: bool, at: [f32; 3], health: i32) -> bool {
    with(|all| {
        let boss = all.iter_mut().find(|b| b.flag == flag);
        boss.is_some_and(|b| {
            let dead = health <= 0;
            b.fell = dead || fighting || distance(*b.at.get_or_insert(at), at) > MOVED_M;
            b.fell && !dead
        })
    })
}

/// As instruções de um roteiro: onde estão, e quantas.
struct Steps {
    file: u64,
    at: u64,
    count: u64,
    restarts: bool,
    /// As trocas de valores, e os recebidos.
    swaps: (u64, u64),
    given: u64,
}

fn steps<M: Memory>(m: &M, script: u64, line: u64) -> Option<Steps> {
    let file = m.ptr(m.ptr(script + HOLDER)? + HOLDER_FILE)?;
    let line = m.block(line, LINE_SIZE)?;
    // Sem trocas, o começo delas é -1.
    let swaps = match u64::from(u32_at(&line, LINE_SWAPS)?) {
        0 => (0, 0),
        n => (
            file + m.u64(file + FILE_SWAPS)? + u64_at(&line, LINE_FIRST_SWAP)?,
            n,
        ),
    };
    Some(Steps {
        file,
        at: file + m.u64(file + FILE_STEPS)? + u64_at(&line, LINE_FIRST)?,
        count: u64_at(&line, LINE_COUNT)?,
        restarts: u32_at(&line, LINE_REST)? == RESTARTS,
        swaps,
        given: m.u64(script + GIVEN)?,
    })
}

/// O grupo e o número de cada instrução de um roteiro. `line` = a linha dele, em [`LINE`].
pub fn kinds<M: Memory>(m: &M, script: u64, line: u64) -> Option<Vec<(u32, u32)>> {
    let all = steps(m, script, line)?;
    // Mais do que isto é memória estragada, ou um roteiro que faz bem mais do que acordar alguém.
    let count = Some(all.count).filter(|n| (1..=LONG).contains(n))?;
    let whole = m.block(all.at, (count * STEP) as usize)?;
    let whole = whole.as_chunks::<{ STEP as usize }>().0.iter();
    whole
        .map(|s| Some((u32_at(s, 0)?, u32_at(s, 4)?)))
        .collect()
}

/// O que este roteiro tem a ver com a marca, lido de uma vez.
fn looks<M: Memory>(m: &M, all: &Steps, flag: u32, boss: bool) -> Option<Looks> {
    if all.count == 0 {
        return Some(Looks::No);
    }
    let values = all.file + m.u64(all.file + FILE_VALUES)?;
    let kind = |s: &[u8]| Some((u32_at(s, 0)?, u32_at(s, 4)?));
    let whole = m.block(all.at, (all.count.min(LONG) * STEP) as usize)?;
    let whole = whole.as_chunks::<{ STEP as usize }>().0;
    let has = |what: &[(u32, u32)]| {
        let mut kinds = whole.iter().filter_map(|s| kind(s));
        kinds.any(|k| what.contains(&k))
    };
    let pays = boss && has(&PAYS);
    // O que roda uma vez só fica como está, menos o que paga a vitória e o que oferece um botão: sem o chefe, "Remover espada" continuaria na tela.
    if boss && !all.restarts && !pays && !has(&[BUTTON]) {
        return Some(Looks::No);
    }
    let wait = |s: &[u8; STEP as usize]| {
        kind(s).is_some_and(|(g, _)| g == CLOCK || (1..ACTIONS).contains(&g))
    };
    let ready = whole.iter().position(wait).unwrap_or(whole.len());
    let first = &whole[..ready.max(START as usize).min(whole.len())];
    let received = if boss { None } else { received(m, all, flag) };
    let received = received.unwrap_or_default();
    let mut steps = first.iter().enumerate();
    let sees = steps.any(|(i, s)| {
        let asks = kind(s).is_some_and(|(g, n)| g == ON_FLAG.0 && ON_FLAG.1.contains(&n));
        let at = u64_at(s, STEP_VALUES).filter(|at| (*at as i64) >= 0);
        let same = || at.and_then(|at| m.u32(values + at + 4)) == Some(flag);
        asks && (received.contains(&(i as u32)) || same())
    });
    if !sees {
        return Some(Looks::No);
    }
    Some(if has(&[BAR]) {
        Looks::Bar
    } else if pays {
        Looks::Pays
    } else {
        Looks::Yes
    })
}

/// Em que instruções a marca conferida é a que este roteiro recebeu do mapa.
fn received<M: Memory>(m: &M, all: &Steps, flag: u32) -> Option<Vec<u32>> {
    let (at, count) = all.swaps;
    if count == 0 {
        return None;
    }
    let swaps = m.block(at, (count.min(LONG) * SWAP) as usize)?;
    let ours = swaps.as_chunks::<{ SWAP as usize }>().0.iter().filter(|s| {
        // O segundo valor da instrução.
        u64_at(*s, SWAP_TO) == Some(4)
            && u64_at(*s, SWAP_FROM).and_then(|from| m.u32(all.given + from)) == Some(flag)
    });
    ours.map(|s| u32_at(s, 0)).collect()
}

/// Está só esperando, e não no meio de uma cena.
fn waits<M: Memory>(m: &M, script: u64, all: &Steps) -> Option<bool> {
    // A de agora, onde ele espera, é a que veio antes da próxima.
    let now = u64::from(m.u32(script + NEXT)?.checked_sub(1)?);
    Some(now < all.count && m.u32(all.at + now * STEP)? < ACTIONS)
}

/// O jogo vai avaliar este roteiro: ele deve voltar ao começo? Uma vez cada um.
fn due<M: Memory>(m: &M, script: u64, number: u32, line: u64, given: u64) -> bool {
    with(|all| {
        for b in all.iter_mut().filter(|b| !b.done.contains(&number)) {
            let which = (number, line, given);
            let known = b.known.get(&which).copied();
            if known == Some(Looks::No) {
                continue;
            }
            let Some(steps) = steps(m, script, line) else {
                continue;
            };
            let Some(kind) = known.or_else(|| looks(m, &steps, b.flag, b.boss)) else {
                continue;
            };
            b.known.insert(which, kind);
            // Quem mostra a barra ainda está esperando: a luta com ele nem começou. Os outros ficam para depois da luta.
            let bar = kind == Looks::Bar && b.boss;
            // O que paga só volta se o chefe sumiu por aqui. Numa luta de verdade, é ele quem dá as almas.
            let soon = match kind {
                Looks::No => false,
                Looks::Bar => true,
                Looks::Pays => b.hidden,
                // Escondido, a luta daqui nem começou: não há o que esperar.
                Looks::Yes => !b.boss || b.hidden || b.calm.is_some(),
            };
            if !soon || waits(m, script, &steps) != Some(true) {
                continue;
            }
            b.done.push(number);
            if bar && !b.hidden && !b.fell {
                b.hidden = true;
                let mut unpaid = UNPAID.lock().unwrap_or_else(PoisonError::into_inner);
                unpaid.push(b.flag);
            }
            return true;
        }
        false
    })
}

/// Para quem testa: os arquivos de roteiros vistos até agora.
#[cfg(debug_assertions)]
static FILES: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// Para quem testa: os objetos que os mapas registram como escada.
#[cfg(debug_assertions)]
pub fn ladders<M: Memory>(m: &M) -> Vec<u32> {
    const LADDER: (u32, u32) = (2009, 0);
    let files = FILES.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let of = |file: u64| {
        let count = m.u64(file + FILE_STEPS - 8)?.min(200_000);
        let at = file + m.u64(file + FILE_STEPS)?;
        let values = file + m.u64(file + FILE_VALUES)?;
        let all = m.block(at, (count * STEP) as usize)?;
        let all = all.as_chunks::<{ STEP as usize }>().0.iter();
        let ladders = all.filter(|s| u32_at(*s, 0).zip(u32_at(*s, 4)) == Some(LADDER));
        // Onde começa a escada é o terceiro valor.
        let entity =
            |s: &[u8; STEP as usize]| m.u32(values + u64::from(u32_at(s, STEP_VALUES)?) + 8);
        Some(ladders.filter_map(entity).collect::<Vec<_>>())
    };
    files.into_iter().filter_map(of).flatten().collect()
}

/// Antes de o jogo avaliar um roteiro.
///
/// # Safety
/// Só na avaliação de roteiros do jogo, com o roteiro que ele passou.
pub unsafe fn before(script: usize, number: u32) {
    #[cfg(debug_assertions)]
    if let Some(file) =
        (ProcessMemory.ptr(script as u64 + HOLDER)).and_then(|h| ProcessMemory.ptr(h + HOLDER_FILE))
    {
        let mut all = FILES.lock().unwrap_or_else(PoisonError::into_inner);
        if !all.contains(&file) {
            all.push(file);
        }
    }
    if !ANY.load(Acquire) {
        return;
    }
    let m = &ProcessMemory;
    // SAFETY: o roteiro é um objeto do jogo em uso agora; a linha dele, se não servir, é recusada na leitura.
    let [line, given] = unsafe { [LINE, GIVEN].map(|at| peek::<u64>(script as u64 + at)) };
    if !due(m, script as u64, number, line, given) {
        return;
    }
    let at = module_base() + RESTART;
    if m.array(at) != Some(RESTART_CODE) {
        return;
    }
    tracing::info!("roteiro {number}: volta ao começo, um amigo já fez isto");
    // SAFETY: a função foi conferida pelo código dela, e o roteiro é o que o jogo ia avaliar agora.
    unsafe {
        std::mem::transmute::<usize, unsafe extern "system" fn(usize)>(at as usize)(script);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    /// Um roteiro com estas instruções (grupo, número, marca), parado na de número `now`.
    fn script(m: &Fake, rest: i32, now: i32, steps: &[(i32, i32, i32)]) -> u64 {
        let (at, holder) = (BASE + 0x100, BASE + 0x900);
        let (file, line) = (BASE + 0x400, BASE + 0x800);
        m.pointer(at + HOLDER, holder);
        m.pointer(holder + HOLDER_FILE, file);
        m.pointer(at + LINE, line);
        m.number(at + NEXT, now + 1);
        // Os longos vão para depois de tudo.
        let (first, values) = if steps.len() > 14 {
            (0x1000, 0x2000)
        } else {
            (0x100, 0x300)
        };
        m.pointer(file + FILE_STEPS, first);
        m.pointer(file + FILE_VALUES, values);
        m.pointer(line + LINE_COUNT as u64, steps.len() as u64);
        m.pointer(line + LINE_FIRST as u64, 0x40);
        m.number(line + LINE_REST as u64, rest);
        m.pointer(line + LINE_FIRST_SWAP as u64, u64::MAX);
        for (i, (group, id, flag)) in steps.iter().enumerate() {
            let i = i as u64;
            let to = file + first + 0x40 + i * STEP;
            m.number(to, *group);
            m.number(to + 4, *id);
            m.pointer(to + STEP_VALUES as u64, i * 8);
            m.number(file + values + i * 8 + 4, *flag);
        }
        at
    }

    #[test]
    fn the_kinds_of_a_script_are_read_in_order() {
        let m = Fake::new(0x4000);
        let at = script(&m, 1, 0, &INTRO);
        let line = m.ptr(at + LINE).unwrap();
        let all = [(2004, 1), (1003, 2), (0, 0), (2002, 4), (2003, 11)];
        assert_eq!(kinds(&m, at, line), Some(all.to_vec()));
        assert_eq!(kinds(&m, at, 0), None);
    }

    const VORDT: i32 = 13_000_800;
    const INTRO: [(i32, i32, i32); 5] = [
        (2004, 1, 0),
        (1003, 2, VORDT),
        (0, 0, 0),
        (2002, 4, 0),
        (2003, 11, 0),
    ];

    /// Espera a queda, dá as almas e liga a marca.
    const PAID: [(i32, i32, i32); 4] = [(1003, 2, VORDT), (0, 0, 0), (4, 2, 0), (2003, 12, 0)];

    #[test]
    fn only_a_waiting_script_that_checks_the_defeat_starts_over() {
        let sees = |rest, now, steps: &[_], flag| {
            let m = Fake::new(0x4000);
            let at = script(&m, rest, now, steps);
            let all = super::steps(&m, at, BASE + 0x800)?;
            Some(looks(&m, &all, flag, true)? != Looks::No && waits(&m, at, &all)?)
        };
        let boss = VORDT as u32;
        assert_eq!(sees(1, 2, &INTRO, boss), Some(true));
        assert_eq!(sees(1, 3, &INTRO, boss), Some(false), "no meio da cena");
        assert_eq!(sees(0, 2, &INTRO, boss), Some(false), "roda uma vez só");
        let mut late = vec![(2004, 1, 0); 38];
        late.extend(INTRO);
        assert_eq!(sees(1, 40, &late, boss), Some(true), "um preparo longo");
        late[20] = (3, 0, 7);
        assert_eq!(sees(1, 40, &late, boss), Some(false), "já esperou por algo");
        let sword = [(1003, 2, VORDT), (3, 0, 1), (3, 24, 2), (0, 0, 0)];
        assert_eq!(sees(0, 2, &sword, boss), Some(true), "tira o aviso");
        assert_eq!(sees(0, 2, &PAID, boss), Some(true), "o que paga");
        assert_eq!(sees(1, 2, &INTRO, 14_000_800), Some(false), "outro chefe");
        let waits = [(3, 0, VORDT), (0, 0, 0)];
        assert_eq!(
            sees(1, 1, &waits, boss),
            Some(false),
            "este vê a marca na hora"
        );
        assert!(super::steps(&Fake::new(0x100), BASE + 0x1000, BASE).is_none());
    }

    /// Um roteiro comum: a marca não está escrita nele, vem de quem o chamou. Assim são as paredes falsas e as alavancas.
    #[test]
    fn a_shared_script_is_known_by_the_mark_it_was_given() {
        const WALL: u32 = 14_000_433;
        let m = Fake::new(0x1000);
        let at = script(&m, 0, 2, &[(1003, 101, 0), (3, 26, 0), (0, 0, 0)]);
        let (file, line, given) = (BASE + 0x400, BASE + 0x800, BASE + 0xA00);
        m.pointer(at + GIVEN, given);
        m.number(given, 7);
        m.number(given + 8, WALL as i32);
        m.pointer(file + FILE_SWAPS, 0x380);
        m.number(line + LINE_SWAPS as u64, 1);
        m.pointer(line + LINE_FIRST_SWAP as u64, 0x20);
        let swap = file + 0x3A0;
        m.number(swap, 0);
        m.pointer(swap + SWAP_TO as u64, 4);
        m.pointer(swap + SWAP_FROM as u64, 8);
        let all = super::steps(&m, at, line).expect("lido");
        assert_eq!(looks(&m, &all, WALL, false), Some(Looks::Yes));
        assert_eq!(looks(&m, &all, WALL + 1, false), Some(Looks::No));
        assert_eq!(waits(&m, at, &all), Some(true));
    }

    #[test]
    fn each_one_once_and_never_during_a_fight() {
        let m = Fake::new(0x1000);
        let other = Fake::new(0x1000);
        let at = script(&m, 1, 2, &INTRO);
        let loose = script(&other, 1, 2, &INTRO[..3]);
        let line = BASE + 0x800;
        let due = |m: &Fake, at| {
            let number = if std::ptr::eq(m, &other) { 15 } else { 10 };
            super::due(m, at, number, line, 0)
        };
        let third = Fake::new(0x1000);
        let pays = script(&third, 0, 2, &PAID);
        let pays = || super::due(&third, pays, 11, line, 0);
        assert!(!due(&m, at));
        ask(VORDT as u32);
        assert!(!due(&other, loose), "não se sabe se ela está lutando");
        assert!(tick(true).is_empty(), "a queda dele ainda pode chegar");
        assert!(!due(&other, loose));
        with(|all| all[0].since -= FALL);
        assert_eq!(tick(false), [VORDT as u32]);
        let falls = |fighting, x| falls(VORDT as u32, fighting, [x, 0.0, 0.0], 9);
        assert!(!falls(false, 5.0) && !falls(false, 5.5), "parado: espera");
        assert!(falls(false, 7.0), "ele anda: a luta já começou");
        assert!(tick(true).is_empty(), "uma queda só");
        forget();
        assert!(unpaid().is_empty(), "as de quem caiu, o jogo já deu");
        ask(VORDT as u32);
        assert!(falls(true, 5.0), "a pessoa está lutando");
        ask(VORDT as u32);
        with(|all| all[0].since -= FALL);
        assert!(!super::falls(VORDT as u32, true, [0.0; 3], 0));
        assert!(tick(true).is_empty(), "já tinha caído na luta dos dois");
        ask(VORDT as u32);
        with(|all| all[0].since -= FALL);
        tick(false);
        assert!(due(&other, loose) && !due(&other, loose));
        assert!(!pays(), "o chefe ainda está de pé: pode cair na luta");
        tick(true);
        assert!(due(&m, at) && !due(&m, at), "este, na hora");
        assert!(pays() && !pays(), "sumiu: a sala paga, e o jogo não");
        assert_eq!((unpaid(), unpaid()), (vec![VORDT as u32], vec![]));
        assert!(tick(true).is_empty(), "já escondido");
        tick(false);
        with(|all| all[0].calm = Instant::now().checked_sub(TIME));
        tick(false);
        assert!(!ANY.load(Acquire) && unpaid().is_empty());
        ask(VORDT as u32);
        forget();
        assert!(!ANY.load(Acquire), "o mapa recarregou");
        again(VORDT as u32);
        assert!(
            due(&other, loose) && !due(&other, loose),
            "não é um chefe: na hora"
        );
        assert!(tick(false).is_empty(), "nem há quem derrubar");
        forget();
    }
}

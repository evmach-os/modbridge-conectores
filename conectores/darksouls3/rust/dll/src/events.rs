//! O que o jogo manda um corpo fazer, pelo nome: subir um degrau, beber, levar o susto de um golpe aparado. Os roteiros do jogo disparam isso
//! numa fila de cada corpo. Aqui lemos a da pessoa e a dos inimigos, e disparamos o mesmo no corpo que os repete.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use mb_darksouls3_coop::{Deed, Deeds};
use mb_loader::hooks::InlineHook;
use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::acts;
use crate::world::{self, Being};

/// Põe um evento na fila de um corpo: (a fila, o evento). Todo evento passa por aqui.
const PUSH: u64 = 0xD9_13E0;
const PUSH_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x08, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0xFA, 0x8B, 0x51, 0x08,
];
/// Do personagem até o comportamento dele; dali, a fila e a lista de nomes.
const MODULES: u64 = 0x1F90;
const MODULE_MOVES: u64 = 0x28;
const MOVES_BODY: u64 = 0x10;
const BODY_GRAPH: u64 = 0x28;
const GRAPH_NAMES: u64 = 0xA0;
const GRAPH_QUEUE: u64 = 0xB8;
const NAMES: u64 = 0x40;
const NAMES_COUNT: u64 = 0x48;
/// O susto de quem teve o golpe aparado, em qualquer inimigo.
const PARRIED: &str = "W_DamageParry";
/// De tão perto se apara.
const NEAR_M: f32 = 6.0;
/// O corpo do amigo também apara aqui: o mesmo susto não vale duas vezes.
const TWICE: Duration = Duration::from_millis(1_500);
/// Se ninguém perguntar, não cresce.
const MOST: usize = 256;

/// O evento como o jogo o guarda.
#[repr(C)]
struct Event {
    id: i32,
    pad: i32,
    more: [u64; 2],
}

type Push = unsafe extern "system" fn(usize, usize);

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// As filas que escutamos, e o que passou nelas.
type Heard = (Vec<u64>, Vec<(u64, i32)>);
static HEARD: Mutex<Heard> = Mutex::new((Vec::new(), Vec::new()));

unsafe extern "system" fn push(queue: usize, event: usize) {
    let mut heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
    let (all, said) = &mut *heard;
    if said.len() < MOST
        && all.contains(&(queue as u64))
        && let Some(id) = ProcessMemory.u32(event as u64)
    {
        said.push((queue as u64, id as i32));
    }
    drop(heard);
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    unsafe { std::mem::transmute::<usize, Push>(ORIGINAL.load(Acquire))(queue, event) }
}

fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let at = module_base() + PUSH;
        if ProcessMemory.array::<16>(at) != Some(PUSH_CODE) {
            tracing::warn!("os amigos não repetem escadas e itens: esta versão do jogo é outra");
            return;
        }
        // SAFETY: função conferida pelo começo; o desvio tem a mesma assinatura e passa tudo adiante.
        let done = unsafe {
            InlineHook::new(at as usize, push as Push as usize).and_then(|mut hook| {
                ORIGINAL.store(hook.trampoline(), Release);
                hook.install()?;
                std::mem::forget(hook);
                Ok(())
            })
        };
        if let Err(e) = done {
            tracing::warn!("os amigos não repetem escadas e itens: {e}");
        }
    });
}

fn graph<M: Memory>(m: &M, chr: u64) -> Option<u64> {
    let moves = m.ptr(m.ptr(chr + MODULES)? + MODULE_MOVES)?;
    m.ptr(m.ptr(moves + MOVES_BODY)? + BODY_GRAPH)
}

fn name<M: Memory>(m: &M, graph: u64, id: i32) -> Option<String> {
    let all = m.ptr(graph + GRAPH_NAMES)?;
    let id = u64::try_from(id).ok()?;
    if id >= u64::from(m.u32(all + NAMES_COUNT)?) {
        return None;
    }
    // O último bit diz de quem é a memória do nome.
    let text = u64::from_le_bytes(m.array(m.ptr(all + NAMES)? + id * 8)?) & !1;
    let text = m.block(text, 64)?;
    let text = text.split(|b| *b == 0).next()?;
    let fine = !text.is_empty() && text.iter().all(u8::is_ascii_graphic);
    fine.then(|| String::from_utf8_lossy(text).into_owned())
}

/// O número deste nome nesta lista. Ela tem milhares e é a mesma para todos: o que já foi achado só é conferido.
fn number<M: Memory>(m: &M, graph: u64, wanted: &str) -> Option<i32> {
    static FOUND: Mutex<BTreeMap<String, i32>> = Mutex::new(BTreeMap::new());
    let is = |id: &i32| name(m, graph, *id).as_deref() == Some(wanted);
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(id) = found.get(wanted).copied().filter(is) {
        return Some(id);
    }
    let count = m.u32(m.ptr(graph + GRAPH_NAMES)? + NAMES_COUNT)?;
    let id = (0..count.min(20_000) as i32).find(is)?;
    found.insert(wanted.into(), id);
    Some(id)
}

/// O nome do movimento deste número, neste corpo.
pub fn name_of(chr: u64, id: i32) -> Option<String> {
    name(&ProcessMemory, graph(&ProcessMemory, chr)?, id)
}

/// Tudo o que este corpo sabe fazer.
#[cfg(debug_assertions)]
pub fn names(chr: u64) -> Vec<String> {
    let m = &ProcessMemory;
    let all = graph(m, chr).into_iter();
    all.flat_map(|g| (0..5_000).filter_map(move |id| Some(format!("{id} {}", name(m, g, id)?))))
        .collect()
}

fn queue_of(chr: u64) -> Option<u64> {
    let m = &ProcessMemory;
    m.ptr(graph(m, chr)? + GRAPH_QUEUE)
}

/// Passa a escutar também este corpo.
#[cfg(debug_assertions)]
pub fn listen(chr: u64) {
    start();
    let mut heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
    heard.0.extend(queue_of(chr));
}

/// Tudo o que se faz numa escada começa assim.
pub const LADDER: &str = "W_Ladder";

/// O que a pessoa faz que não é luta, nem gesto, nem andar: usar um item, e tudo numa escada.
fn is_hers(name: &str) -> bool {
    ["W_Item", "W_QuickItem", LADDER]
        .iter()
        .any(|start| name.starts_with(start))
}

/// Escuta a pessoa e os inimigos perto dela, só com um amigo no mundo.
#[derive(Default)]
pub struct Ears {
    deeds: Deeds,
}

impl Ears {
    /// Uma vez por leitura: põe na pessoa o que passou desde a última.
    pub fn see(&mut self, beings: &mut [Being], now: i64) {
        let friends = beings.iter().any(|b| b.made);
        let Some((me, others)) = beings.split_first_mut().filter(|(me, _)| me.player) else {
            return;
        };
        let near = |b: &&mut Being| {
            let close = world::distance(b.position, me.position) < NEAR_M;
            friends && (b.is_human() || b.hostile() && close)
        };
        let near: Vec<_> = (others.iter_mut().filter(near))
            .map(|b| (b.chr, b.kind, b.is_human().then_some(b.handle)))
            .collect();
        if friends {
            start();
        }
        let mut new = Vec::new();
        let hers = heard(me.chr).into_iter().filter(|name| is_hers(name));
        new.extend(hers.map(|name| Deed { name, kind: None }));
        for (chr, kind, human) in &near {
            let all = heard_ids(*chr);
            if let Some(handle) = human {
                acts::heard(*chr, *handle, &all);
            }
            for (name, _) in all {
                if name.starts_with(PARRIED) && startled(*chr) {
                    new.push(Deed {
                        name,
                        kind: Some(*kind),
                    });
                }
            }
        }
        let hers = friends.then_some(me.chr).into_iter();
        let queues = hers.chain(near.iter().map(|(chr, ..)| *chr));
        let queues: Vec<_> = queues.filter_map(queue_of).collect();
        let mut all = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
        if !cfg!(debug_assertions) || friends {
            all.1.retain(|(q, _)| queues.contains(q));
            all.0 = queues;
        }
        drop(all);
        for b in others.iter_mut().filter(|b| b.is_human()) {
            b.act = acts::now(b.handle, b.doing);
        }
        let stays = world::is_ladder(me.shown);
        me.deeds = self.deeds.tell(&new, stays, now).to_string();
        if cfg!(debug_assertions) && !new.is_empty() {
            tracing::info!("feitos: {}", me.deeds);
        }
    }
}

/// Este inimigo levou o susto agora? Falso = já tinha levado há pouco.
fn startled(chr: u64) -> bool {
    static LAST: Mutex<Vec<(u64, Instant)>> = Mutex::new(Vec::new());
    let mut all = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|(_, at)| at.elapsed() < TWICE);
    let new = all.iter().all(|(who, _)| *who != chr);
    if new {
        all.push((chr, Instant::now()));
    }
    new
}

/// O corpo do amigo faz o mesmo que ele fez. Vem de outro computador: só passa o que [`Ears`] mandaria.
///
/// # Safety
/// Num quadro do jogo, com o personagem achado agora.
pub unsafe fn repeat(chr: u64, name: &str) -> bool {
    // SAFETY: a mesma condição.
    is_hers(name) && unsafe { fire(chr, name) }
}

/// O inimigo que ele aparou leva o susto aqui também, uma vez.
///
/// # Safety
/// Num quadro do jogo, com o personagem achado agora.
pub unsafe fn startle(chr: u64, name: &str) -> bool {
    // SAFETY: a mesma condição.
    name.starts_with(PARRIED) && startled(chr) && unsafe { fire(chr, name) }
}

/// Larga a escada: o amigo já saiu dela.
///
/// # Safety
/// Num quadro do jogo, com o personagem achado agora.
pub unsafe fn stand(chr: u64) -> bool {
    // SAFETY: a mesma condição.
    unsafe { fire(chr, "W_Idle") }
}

/// O que este corpo fez desde a última pergunta, pelo nome.
pub fn heard(chr: u64) -> Vec<String> {
    heard_ids(chr).into_iter().map(|(name, _)| name).collect()
}

/// O mesmo, com o número de cada um.
fn heard_ids(chr: u64) -> Vec<(String, i32)> {
    let m = &ProcessMemory;
    let Some(graph) = graph(m, chr) else {
        return vec![];
    };
    let Some(queue) = m.ptr(graph + GRAPH_QUEUE) else {
        return vec![];
    };
    let mut heard = HEARD.lock().unwrap_or_else(PoisonError::into_inner);
    let (his, rest) = std::mem::take(&mut heard.1)
        .into_iter()
        .partition::<Vec<_>, _>(|(q, _)| *q == queue);
    heard.1 = rest;
    drop(heard);
    his.into_iter()
        .filter_map(|(_, id)| {
            let name = name(m, graph, id);
            let name = name.or_else(|| cfg!(debug_assertions).then(|| format!("#{id}")));
            Some((name?, id))
        })
        .collect()
}

/// Manda o corpo fazer isto. Não passa pela nossa escuta: não é novidade para ninguém.
///
/// # Safety
/// Num quadro do jogo, com o personagem achado agora.
pub unsafe fn fire(chr: u64, what: &str) -> bool {
    let (m, push) = (&ProcessMemory, module_base() + PUSH);
    let to = graph(m, chr).and_then(|g| {
        Some((
            what.strip_prefix('#')
                .and_then(|n| n.parse().ok())
                .or_else(|| number(m, g, what))?,
            m.ptr(g + GRAPH_QUEUE)?,
        ))
    });
    let Some((id, queue)) = to else {
        return false;
    };
    let push = match ORIGINAL.load(Acquire) {
        0 if m.array::<16>(push) == Some(PUSH_CODE) => push as usize,
        0 => return false,
        hooked => hooked,
    };
    let event = Event {
        id,
        pad: 0,
        more: [0; 2],
    };
    // SAFETY: conferida pelo começo; a fila é deste personagem, e o jogo copia o evento.
    unsafe {
        std::mem::transmute::<usize, Push>(push)(queue as usize, (&raw const event) as usize);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn a_body_knows_its_moves_by_name() {
        let m = Fake::new(0x6000);
        let at = |n: u64| BASE + 0x2800 + n * 0x100;
        m.pointer(BASE + MODULES, at(0));
        m.pointer(at(0) + MODULE_MOVES, at(1));
        m.pointer(at(1) + MOVES_BODY, at(2));
        m.pointer(at(2) + BODY_GRAPH, at(3));
        m.pointer(at(3) + GRAPH_NAMES, at(4));
        m.pointer(at(4) + NAMES, at(5));
        m.number(at(4) + NAMES_COUNT, 2);
        // O jogo marca no último bit de quem é o texto.
        m.pointer(at(5), at(6) | 1);
        m.pointer(at(5) + 8, at(7));
        m.put(at(6), b"W_Idle\0");
        m.put(at(7), b"W_LadderUpLeft\0");
        let graph = graph(&m, BASE).unwrap();
        assert_eq!(name(&m, graph, 0).as_deref(), Some("W_Idle"));
        assert_eq!(number(&m, graph, "W_LadderUpLeft"), Some(1));
        assert_eq!(number(&m, graph, "W_Fly"), None);
        assert_eq!(name(&m, graph, 2), None);
        assert_eq!(name(&m, graph, -1), None);
    }

    #[test]
    fn only_items_and_ladders_are_repeated() {
        assert!(is_hers("W_ItemDrinkStart_Upper") && is_hers("W_LadderCoastLeft"));
        assert!(!is_hers("W_Move") && !is_hers("W_DeathStart") && !is_hers(PARRIED));
    }

    #[test]
    fn a_scare_counts_once() {
        assert!(startled(7) && !startled(7) && startled(8));
    }
}

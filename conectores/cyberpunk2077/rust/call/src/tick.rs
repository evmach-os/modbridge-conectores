//! O gancho no laço do jogo e a fila do que rodar nele.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::mpsc::sync_channel;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_rtti::memory::{ProcessMemory, module_base};
use mb_loader::hooks::InlineHook;

use crate::inside::Inside;
use crate::layout::{self, Layout};

type Tick = extern "system-unwind" fn(*mut u8, f32) -> usize;
type Job = Box<dyn FnOnce(&Inside) + Send>;
type Every = Box<dyn FnMut(&Inside) + Send>;

/// Quanto do quadro a fila pode usar. O que sobrar fica para o próximo.
const BUDGET: Duration = Duration::from_millis(2);
/// Mais pedidos parados que isto = o jogo não está andando; os novos são recusados.
const MAX_WAITING: usize = 1024;
const RETRY: Duration = Duration::from_secs(2);

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static LAYOUT: OnceLock<&'static Layout> = OnceLock::new();
static HOOK: Mutex<Option<InlineHook>> = Mutex::new(None);
static QUEUE: Mutex<VecDeque<Job>> = Mutex::new(VecDeque::new());
/// Evita pegar a trava num quadro sem nada a fazer.
static WAITING: AtomicBool = AtomicBool::new(false);
static EVERY: Mutex<Vec<Every>> = Mutex::new(Vec::new());
static FRAMES: AtomicU64 = AtomicU64::new(0);
static PANICS: AtomicU32 = AtomicU32::new(0);
/// Por que ainda não dá para agir no jogo.
static WHY: Mutex<String> = Mutex::new(String::new());
static NEXT_TRY: AtomicU64 = AtomicU64::new(0);
/// Quadros entre uma tentativa de abrir e outra.
const TRY_EVERY: u64 = 30;

thread_local! {
    static INSIDE: RefCell<Option<Inside>> = const { RefCell::new(None) };
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Instala o gancho. Repetir não faz mal. Em erro nada muda no jogo. Fica até o jogo fechar: sem pedidos, só conta.
pub fn turn_on() -> Result<(), String> {
    let mut hook = lock(&HOOK);
    if hook.is_some() {
        return Ok(());
    }
    let base = module_base();
    let layout = layout::verify(&ProcessMemory, base)?;
    let _ = LAYOUT.set(layout);
    let target = (base + u64::from(layout.tick.rva)) as usize;
    // SAFETY: `verify` conferiu cada byte da função; `frame` tem a assinatura dela.
    let mut new = unsafe { InlineHook::new(target, frame as Tick as usize) }
        .map_err(|e| format!("não preparei o gancho no quadro do jogo: {e}"))?;
    ORIGINAL.store(new.trampoline(), SeqCst);
    let start = Instant::now();
    loop {
        // SAFETY: o trampolim já está guardado, e esta biblioteca nunca é descarregada.
        match unsafe { new.install() } {
            Ok(()) => break,
            Err(e) if start.elapsed() > RETRY => {
                return Err(format!("não instalei o gancho no quadro do jogo: {e}"));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    *hook = Some(new);
    Ok(())
}

/// Roda `job` na thread do jogo e espera a resposta, até `limit`.
///
/// Não chame de dentro da thread do jogo: ela esperaria por si mesma. Se o tempo acabar com o pedido na fila, ele é
/// descartado; se já estiver rodando, termina sozinho.
pub fn run<T: Send + 'static>(
    limit: Duration,
    job: impl FnOnce(&Inside) -> T + Send + 'static,
) -> Result<T, String> {
    if ORIGINAL.load(Acquire) == 0 {
        return Err("as ações no jogo não estão ligadas".into());
    }
    let (send, receive) = sync_channel(1);
    let deadline = Instant::now() + limit;
    {
        let mut queue = lock(&QUEUE);
        if queue.len() >= MAX_WAITING {
            return Err("o jogo não está respondendo".into());
        }
        queue.push_back(Box::new(move |inside| {
            if Instant::now() < deadline {
                let _ = send.send(job(inside));
            }
        }));
        WAITING.store(true, Release);
    }
    receive.recv_timeout(limit).map_err(|e| match e {
        std::sync::mpsc::RecvTimeoutError::Timeout => {
            format!("o jogo não respondeu a tempo: {}", summary())
        }
        std::sync::mpsc::RecvTimeoutError::Disconnected => {
            "a ação falhou por um erro interno".to_string()
        }
    })
}

/// Roda `job` em todo quadro em que o jogo estiver pronto, até ele fechar. Tem de ser rápido.
pub fn every_frame(job: impl FnMut(&Inside) + Send + 'static) {
    lock(&EVERY).push(Box::new(job));
}

/// Roda `job` agora, de dentro de um gancho nosso noutra função do jogo. `None` = esta não é a thread do jogo, ou ele ainda não abriu.
pub fn here<T>(job: impl FnOnce(&Inside) -> T) -> Option<T> {
    INSIDE.with(|slot| slot.try_borrow().ok()?.as_ref().map(job))
}

/// Quadros desde que ligou e falhas internas, para o log.
pub fn summary() -> String {
    format!(
        "ações no jogo: {} quadros, {} falhas {}",
        FRAMES.load(Relaxed),
        PANICS.load(Relaxed),
        lock(&WHY)
    )
}

extern "system-unwind" fn frame(engine: *mut u8, time: f32) -> usize {
    FRAMES.fetch_add(1, Relaxed);
    if catch_unwind(work).is_err() {
        PANICS.fetch_add(1, Relaxed);
    }
    // SAFETY: o trampolim da função original, com a mesma assinatura.
    let original: Tick = unsafe { std::mem::transmute(ORIGINAL.load(Acquire)) };
    original(engine, time)
}

fn work() {
    let waiting = WAITING.load(Acquire);
    let mut every = lock(&EVERY);
    if !waiting && every.is_empty() {
        return;
    }
    INSIDE.with(|cell| {
        if cell.borrow().is_none() {
            let Some(layout) = LAYOUT.get() else { return };
            // Antes de os tipos existirem não há o que chamar: a fila espera.
            let frame = FRAMES.load(Relaxed);
            if frame < NEXT_TRY.load(Relaxed) {
                return;
            }
            NEXT_TRY.store(frame + TRY_EVERY, Relaxed);
            match Inside::open(layout) {
                Ok(inside) => {
                    lock(&WHY).clear();
                    *cell.borrow_mut() = Some(inside);
                }
                Err(e) => *lock(&WHY) = e,
            }
        }
        // Emprestado só para ler: o que rodar aqui pode passar por um gancho nosso, que usa `here`.
        let slot = cell.borrow();
        let Some(inside) = slot.as_ref() else { return };
        inside.new_frame();
        for job in every.iter_mut() {
            if catch_unwind(AssertUnwindSafe(|| job(inside))).is_err() {
                PANICS.fetch_add(1, Relaxed);
            }
        }
        let start = Instant::now();
        while start.elapsed() < BUDGET {
            let next = {
                let mut queue = lock(&QUEUE);
                let next = queue.pop_front();
                WAITING.store(!queue.is_empty(), Release);
                next
            };
            let Some(job) = next else { break };
            if catch_unwind(AssertUnwindSafe(|| job(inside))).is_err() {
                PANICS.fetch_add(1, Relaxed);
            }
        }
    });
}

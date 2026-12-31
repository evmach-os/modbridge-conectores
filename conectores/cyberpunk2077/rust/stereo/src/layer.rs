//! Mãos, arma e corpo carregado na mesma câmera do mundo.
//!
//! O jogo desenha a primeira pessoa num plano à parte, com campo de visão, perto e longe e conta de profundidade próprios,
//! para a arma não entrar nas paredes. Num monitor funciona; no headset o que está nesse plano cobre o que está mais perto,
//! e o tamanho não bate com o do resto do corpo.
//!
//! A câmera desse plano nasce igual à do mundo, e uma função põe a lente própria por cima. Aqui essa função não roda para
//! ele: a câmera fica a do mundo, nos dois olhos. Os outros planos seguem como são.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_rtti::memory::{Memory, ProcessMemory, module_base};
use mb_loader::hooks::{HookError, InlineHook};

use crate::eyes::camera;
use crate::layout::{self, Code};
use crate::wide;

/// A lente própria de um plano.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PlaneLens {
    pub fov: f32,
    pub zoom: f32,
    pub shift: [f32; 2],
    /// O que o plano faz com a profundidade depois da projeção: `escala * p + soma`.
    pub depth: [f32; 2],
    /// Perto e longe.
    pub planes: [f32; 2],
    focus: [f32; 7],
}

const _: () = assert!(size_of::<PlaneLens>() == 0x3C);

/// `(lente do plano, câmera)`.
type Plane = extern "system-unwind" fn(*const PlaneLens, *mut u8) -> usize;

/// Quem usa o gancho.
#[derive(Clone, Copy)]
pub(crate) enum User {
    /// Um olho, com a lente larga.
    Wide = 1,
    /// Os dois olhos.
    Both = 2,
}

/// Na vista, as câmeras dos planos e, mais adiante, a lente própria de cada um.
const CAMERAS: u64 = 0xE0;
const CAMERA_STEP: u64 = 0x3E0;
const LENSES: u64 = 0x2470;
const LENS_STEP: u64 = 0x10;
const FIRST_PERSON: u64 = 2;

const RETRY: Duration = Duration::from_secs(2);

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static USERS: AtomicU8 = AtomicU8::new(0);
static HOOK: Mutex<Option<InlineHook>> = Mutex::new(None);
/// PROVA: desligados até estarem vistos no jogo.
static JOINED: AtomicBool = AtomicBool::new(false);
static LISTED: AtomicBool = AtomicBool::new(false);
static LIST_HOOK: Mutex<Option<InlineHook>> = Mutex::new(None);
static LIST_BACK: AtomicUsize = AtomicUsize::new(0);
/// PROVA: a lista de destino: 0 mundo, 1 fundo (só para ver na foto quais peças são da primeira pessoa).
static LIST_TO: AtomicU8 = AtomicU8::new(0);
/// PROVA: peças da primeira pessoa, as que mudaram de lista, e as dos outros planos.
static LIST_SEEN: AtomicU32 = AtomicU32::new(0);
static LIST_MOVED: AtomicU32 = AtomicU32::new(0);
static LIST_OTHERS: AtomicU32 = AtomicU32::new(0);
/// Por que a lista não foi trocada.
static LIST_ERROR: Mutex<String> = Mutex::new(String::new());
static COUNT: AtomicU64 = AtomicU64::new(0);
static PANICS: AtomicU64 = AtomicU64::new(0);
/// A lente que o jogo queria no plano, para o log.
static WANTED: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];

/// PROVA: ver `LIST_TO`.
#[doc(hidden)]
pub fn list_to_background(yes: bool) {
    LIST_TO.store(u8::from(yes), Release);
}

/// Primeira pessoa na câmera do mundo (`lens`) e na lista de desenho do mundo (`list`), ou como o jogo faz. Vale do próximo
/// quadro em diante.
///
/// O gancho da lista só entra no primeiro pedido, e pode levar até 2 s: não chame da thread do jogo.
pub fn join(lens: bool, list: bool) {
    if list {
        watch_list(module_base());
    }
    JOINED.store(lens, Release);
    LISTED.store(list, Release);
}

pub(crate) fn joined() -> bool {
    JOINED.load(Acquire)
}

pub fn summary() -> String {
    let wanted = WANTED.each_ref().map(|v| f32::from_bits(v.load(Relaxed)));
    format!(
        "primeira pessoa: {} quadros na câmera do mundo, {} falhas, lista do mundo: {} (peças: {} de {}, outras {}); o jogo queria {wanted:?}{}",
        COUNT.load(Relaxed),
        PANICS.load(Relaxed),
        LISTED.load(Relaxed),
        LIST_MOVED.load(Relaxed),
        LIST_SEEN.load(Relaxed),
        LIST_OTHERS.load(Relaxed),
        LIST_ERROR.lock().unwrap_or_else(PoisonError::into_inner),
    )
}

/// Prepara a troca da lista. Sem ela o resto funciona: o motivo fica em [`summary`].
fn watch_list(base: u64) {
    let result = layout::verify_list_once(&ProcessMemory, base, list_ready()).and_then(|()| {
        let at = base + u64::from(layout::LIST.rva);
        // SAFETY: os bytes da função acabaram de ser conferidos.
        unsafe { watch_list_at(at as usize) }
    });
    *LIST_ERROR.lock().unwrap_or_else(PoisonError::into_inner) = result
        .err()
        .map(|e| format!("; a lista é a do jogo: {e}"))
        .unwrap_or_default();
}

fn list_ready() -> bool {
    LIST_HOOK
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some()
}

/// # Safety
/// `at` é o começo de uma função que recebe o plano da peça no quarto argumento.
#[doc(hidden)]
pub unsafe fn watch_list_at(at: usize) -> Result<(), String> {
    let mut hook = LIST_HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    if hook.is_none() {
        // SAFETY: contrato desta função; o desvio só muda o quarto argumento.
        let new = unsafe { InlineHook::new(at, on_list as *const () as usize) }
            .map_err(|e| e.to_string())?;
        LIST_BACK.store(new.trampoline(), SeqCst);
        *hook = Some(new);
    }
    match hook.as_mut() {
        // SAFETY: o desvio já lê a volta, e esta biblioteca nunca é descarregada.
        Some(hook) => retry(|| unsafe { hook.install() }).map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// Na frente de [`layout::LIST`]: o plano 2 (primeira pessoa) vira 0 (mundo). Roda muitas vezes por quadro.
#[unsafe(naked)]
extern "C" fn on_list() {
    core::arch::naked_asm!(
        "cmp r9b, 2",
        "jne 3f",
        "lock inc dword ptr [rip + {seen}]",
        "cmp byte ptr [rip + {on}], 0",
        "je 2f",
        "movzx r9d, byte ptr [rip + {to}]",
        "lock inc dword ptr [rip + {moved}]",
        "2:",
        "jmp qword ptr [rip + {back}]",
        "3:",
        "lock inc dword ptr [rip + {others}]",
        "jmp qword ptr [rip + {back}]",
        to = sym LIST_TO,
        seen = sym LIST_SEEN,
        moved = sym LIST_MOVED,
        others = sym LIST_OTHERS,
        on = sym LISTED,
        back = sym LIST_BACK,
    )
}

pub(crate) fn turn_on(user: User) -> Result<(), String> {
    let base = module_base();
    let code = checked(base)?;
    // SAFETY: `checked` conferiu cada byte da função no executável do processo.
    unsafe { turn_on_in(base, code, user) }
}

/// A função do jogo, conferida.
pub(crate) fn checked(base: u64) -> Result<&'static Code, String> {
    // Já conferido; se o gancho não saiu, o código difere de propósito.
    let ready = HOOK
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some();
    if ready {
        layout::WIDE
            .first()
            .map(|w| &w.plane)
            .ok_or_else(String::new)
    } else {
        layout::verify_plane(&ProcessMemory, base)
    }
}

/// # Safety
/// `code` existe em `base`, com a assinatura de [`Plane`], até o processo acabar.
pub(crate) unsafe fn turn_on_in(base: u64, code: &Code, user: User) -> Result<(), String> {
    let mut hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    if hook.is_none() {
        // SAFETY: contrato desta função; o desvio tem a mesma assinatura.
        let new = unsafe {
            InlineHook::new(
                (base + u64::from(code.rva)) as usize,
                on_plane as *const () as usize,
            )
        }
        .map_err(|e| format!("não preparei o gancho da primeira pessoa: {e}"))?;
        ORIGINAL.store(new.trampoline(), SeqCst);
        *hook = Some(new);
    }
    if let Some(hook) = hook.as_mut() {
        // SAFETY: o desvio já lê o trampolim, e esta biblioteca nunca é descarregada.
        retry(|| unsafe { hook.install() })
            .map_err(|e| format!("não instalei o gancho da primeira pessoa: {e}"))?;
    }
    COUNT.store(0, Relaxed);
    USERS.fetch_or(user as u8, SeqCst);
    Ok(())
}

/// O gancho sai quando ninguém mais usa.
pub(crate) fn turn_off(user: User) -> Result<(), String> {
    let mut hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    if USERS.fetch_and(!(user as u8), SeqCst) & !(user as u8) != 0 {
        return Ok(());
    }
    let list = LIST_HOOK
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
        // SAFETY: o executável do jogo nunca é descarregado.
        .map_or(Ok(()), |list| retry(|| unsafe { list.uninstall() }))
        .map_err(|e| format!("o gancho da lista de desenho ficou no lugar: {e}"));
    list.and(match hook.as_mut() {
        // SAFETY: idem.
        Some(hook) => retry(|| unsafe { hook.uninstall() })
            .map_err(|e| format!("o gancho da primeira pessoa ficou no lugar: {e}")),
        None => Ok(()),
    })
}

pub(crate) fn retry(mut f: impl FnMut() -> Result<(), HookError>) -> Result<(), HookError> {
    let start = Instant::now();
    loop {
        match f() {
            Err(HookError::Busy(_)) if start.elapsed() < RETRY => {
                std::thread::sleep(Duration::from_millis(2));
            }
            r => return r,
        }
    }
}

extern "system-unwind" fn on_plane(plane: *const PlaneLens, this: *mut u8) -> usize {
    // SAFETY: o trampolim é a função original, com a mesma assinatura.
    let original = unsafe { std::mem::transmute::<usize, Plane>(ORIGINAL.load(Acquire)) };
    let users = USERS.load(Acquire);
    // SAFETY: os argumentos que o jogo passou para a própria função.
    let join = users != 0 && guarded(|| unsafe { ours(plane, this, users) }).unwrap_or(false);
    if join {
        COUNT.fetch_add(1, Relaxed);
        wide::forget_hands();
        return 0;
    }
    if users & User::Wide as u8 == 0 {
        return original(plane, this);
    }
    // SAFETY: idem.
    match guarded(|| unsafe { wide::plane_lens(plane, this) }).flatten() {
        Some(wider) => original(&wider, this),
        None => original(plane, this),
    }
}

/// Uma falha nossa devolve o plano ao jogo.
fn guarded<T>(f: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(f))
        .inspect_err(|_| {
            PANICS.fetch_add(1, Relaxed);
            JOINED.store(false, SeqCst);
        })
        .ok()
}

/// É o plano da primeira pessoa, na vista de quem joga?
///
/// # Safety
/// `plane` é uma lente e `this` uma câmera de desenho, as duas legíveis.
unsafe fn ours(plane: *const PlaneLens, this: *const u8, users: u8) -> bool {
    // SAFETY: contrato desta função.
    let two = unsafe { this.add(camera::FLAGS).read() } & 1 != 0;
    let mine = if two {
        users & User::Both as u8 != 0
    } else {
        // SAFETY: idem.
        users & User::Wide as u8 != 0 && unsafe { wide::is_ours(this) }
    };
    // Outras vistas também chamam a função. Só na de quem joga a lente está na tabela, ao lado da câmera.
    let view = (this.addr() as u64).wrapping_sub(CAMERAS + FIRST_PERSON * CAMERA_STEP);
    if !mine
        || ProcessMemory.u64(view.wrapping_add(LENSES + FIRST_PERSON * LENS_STEP))
            != Some(plane.addr() as u64)
    {
        return false;
    }
    // SAFETY: idem.
    let lens = unsafe { plane.read_unaligned() };
    let wanted = [
        lens.fov,
        lens.zoom,
        lens.shift[0],
        lens.shift[1],
        lens.depth[0],
        lens.depth[1],
        lens.planes[0],
        lens.planes[1],
    ];
    for (to, v) in WANTED.iter().zip(wanted) {
        to.store(v.to_bits(), Relaxed);
    }
    joined()
}

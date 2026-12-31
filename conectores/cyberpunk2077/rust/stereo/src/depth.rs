//! A profundidade de cada quadro, como o jogo a entrega ao Streamline para o DLSS. Só lemos.
//!
//! O jogo marca os buffers com `slSetTag` e logo depois, na mesma thread e na mesma lista de comandos, chama
//! `slEvaluateFeature`. No fim dessa chamada sabemos qual buffer é a profundidade, de que quadro, e em que estado está:
//! é o momento certo de copiá-la.
//!
//! Estruturas descritas a partir de `sl_core_types.h` e `sl_struct.h` do Streamline, (c) 2022-2023 NVIDIA CORPORATION,
//! MIT.

use std::cell::Cell;
use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::hooks::{HookError, InlineHook};

const DEPTH: u32 = 0;
const MOTION: u32 = 1;
const OUTPUT: u32 = 4;
const DLSS: u32 = 0;
const RAY_RECONSTRUCTION: u32 = 1001;
const VALID_UNTIL_PRESENT: u32 = 1;

#[repr(C)]
struct Base {
    next: *const c_void,
    kind: [u32; 4],
    version: usize,
}

#[repr(C)]
struct Resource {
    base: Base,
    kind: u8,
    native: *mut c_void,
    memory: *mut c_void,
    view: *mut c_void,
    state: u32,
}

#[repr(C)]
struct Tag {
    base: Base,
    resource: *const Resource,
    buffer: u32,
    lifecycle: u32,
    /// Topo, esquerda, largura, altura.
    extent: [u32; 4],
}

#[repr(C)]
struct Viewport {
    base: Base,
    value: u32,
}

const _: () = {
    assert!(std::mem::offset_of!(Resource, native) == 0x28);
    assert!(std::mem::offset_of!(Resource, state) == 0x40);
    assert!(size_of::<Tag>() == 0x40);
};

/// Um buffer do jogo. O ponteiro só vale durante o aviso, salvo `until_present`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Buffer {
    /// `ID3D12Resource*`. O formato está na descrição dele.
    pub resource: *mut c_void,
    /// `D3D12_RESOURCE_STATES` em que está nesta lista de comandos.
    pub state: u32,
    /// Topo, esquerda, largura e altura da parte usada.
    pub extent: [u32; 4],
    /// O jogo promete não mexer nele até mostrar o quadro.
    pub until_present: bool,
}

/// O que o jogo entregou para um quadro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    pub depth: Buffer,
    /// Vetores de movimento, se vieram junto.
    pub motion: Option<Buffer>,
    /// Largura e altura da imagem pronta, se o jogo disse.
    pub output: Option<[u32; 2]>,
    /// O nome do quadro no Streamline: o mesmo que vai em `slSetConstants` e `slPCLSetMarker`.
    pub frame: *const c_void,
    /// `ID3D12GraphicsCommandList*` aberta. O que for gravado nela acontece logo depois do DLSS deste quadro.
    pub commands: *mut c_void,
    pub viewport: u32,
    pub ray_reconstruction: bool,
}

/// Chamado na thread de desenho do jogo: não aloque nem espere. Se mudar o estado de um buffer, devolva-o.
pub type Listener = fn(&Frame);

/// Avisado em cada `slSetTag`, com os argumentos do jogo, na thread que depois avalia.
pub type Note = unsafe fn(*const c_void, *const c_void, u32, *mut c_void);
/// Pode avaliar no lugar do jogo: recebe os argumentos de `slEvaluateFeature` e as duas funções sem desvio. `None` = não fez
/// nada, e a chamada do jogo segue.
pub type Instead = unsafe fn(
    u32,
    *const c_void,
    *const *const c_void,
    u32,
    *mut c_void,
    (Evaluate, SetTag),
) -> Option<i32>;

pub type SetTag =
    unsafe extern "system-unwind" fn(*const c_void, *const c_void, u32, *mut c_void) -> i32;
pub type Evaluate = unsafe extern "system-unwind" fn(
    u32,
    *const c_void,
    *const *const c_void,
    u32,
    *mut c_void,
) -> i32;

#[derive(Clone, Copy)]
struct Tagged {
    viewport: u32,
    commands: *mut c_void,
    depth: Option<Buffer>,
    motion: Option<Buffer>,
    output: Option<[u32; 2]>,
}

thread_local! {
    static TAGGED: Cell<Option<Tagged>> = const { Cell::new(None) };
}

static LISTENER: AtomicUsize = AtomicUsize::new(0);
static SET_TAG: AtomicUsize = AtomicUsize::new(0);
static EVALUATE: AtomicUsize = AtomicUsize::new(0);
static NOTE: AtomicUsize = AtomicUsize::new(0);
static INSTEAD: AtomicUsize = AtomicUsize::new(0);
static FRAMES: AtomicU64 = AtomicU64::new(0);
static WITHOUT: AtomicU64 = AtomicU64::new(0);
static HOOKS: Mutex<Vec<InlineHook>> = Mutex::new(Vec::new());

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// Avisa `listener` a cada quadro com DLSS (ou DLAA, ou Ray Reconstruction). Com o DLSS desligado não há aviso.
pub fn watch(listener: Listener) -> Result<(), String> {
    let name: Vec<u16> = "sl.interposer.dll\0".encode_utf16().collect();
    let find = |function: &CStr| {
        // SAFETY: textos terminados em zero.
        let at = unsafe {
            let module = GetModuleHandleW(name.as_ptr());
            if module.is_null() {
                return Err("o jogo não usa o Streamline".to_string());
            }
            GetProcAddress(module, function.as_ptr())
        };
        if at.is_null() {
            return Err(format!("o Streamline não tem {function:?}"));
        }
        Ok(at as usize)
    };
    let (tag, evaluate) = (find(c"slSetTag")?, find(c"slEvaluateFeature")?);
    // SAFETY: funções exportadas pelo Streamline 2, com estas assinaturas; ele só sai quando o jogo fecha.
    unsafe { watch_in(tag, evaluate, listener) }
}

/// Para de avisar. Os ganchos ficam, só repassando.
pub fn stop() {
    LISTENER.store(0, Release);
}

/// Deixa alguém ver as marcas e avaliar no lugar do jogo, enquanto os ganchos de [`watch`] existirem. `None` = como antes.
pub fn intercept(who: Option<(Note, Instead)>) {
    let (note, instead) = who.map_or((0, 0), |(n, i)| (n as usize, i as usize));
    NOTE.store(note, Release);
    INSTEAD.store(instead, Release);
}

/// Quadros com e sem profundidade, para o log.
pub fn summary() -> String {
    format!(
        "profundidade: {} quadros, {} sem",
        FRAMES.load(Relaxed),
        WITHOUT.load(Relaxed)
    )
}

/// [`watch`] com as funções já achadas, para os testes.
///
/// # Safety
/// Os endereços são `slSetTag` e `slEvaluateFeature`, ou funções com as mesmas assinaturas, que nunca saem da memória.
#[doc(hidden)]
pub unsafe fn watch_in(tag: usize, evaluate: usize, listener: Listener) -> Result<(), String> {
    let mut hooks = HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    if hooks.is_empty() {
        let mut made = Vec::with_capacity(2);
        for (target, detour, original) in [
            (tag, on_set_tag as *const () as usize, &SET_TAG),
            (evaluate, on_evaluate as *const () as usize, &EVALUATE),
        ] {
            // SAFETY: contrato desta função. Se a segunda falhar, soltar a primeira remove o gancho dela.
            made.push(
                unsafe { install(target, detour, original) }
                    .map_err(|e| format!("não instalei o gancho da profundidade: {e}"))?,
            );
        }
        *hooks = made;
    }
    FRAMES.store(0, Relaxed);
    WITHOUT.store(0, Relaxed);
    LISTENER.store(listener as *const () as usize, Release);
    Ok(())
}

/// # Safety
/// O de [`InlineHook::new`].
unsafe fn install(
    target: usize,
    detour: usize,
    original: &AtomicUsize,
) -> Result<InlineHook, HookError> {
    // SAFETY: contrato desta função.
    let mut hook = unsafe { InlineHook::new(target, detour) }?;
    original.store(hook.trampoline(), SeqCst);
    let start = Instant::now();
    loop {
        // SAFETY: o desvio já lê o trampolim, e esta biblioteca nunca é descarregada.
        match unsafe { hook.install() } {
            Err(HookError::Busy(_)) if start.elapsed() < Duration::from_secs(2) => {
                std::thread::sleep(Duration::from_millis(2));
            }
            r => return r.map(|()| hook),
        }
    }
}

unsafe extern "system-unwind" fn on_set_tag(
    viewport: *const c_void,
    tags: *const c_void,
    count: u32,
    commands: *mut c_void,
) -> i32 {
    if LISTENER.load(Acquire) != 0 {
        // SAFETY: argumentos que o jogo passou para `slSetTag`.
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
            note(viewport.cast(), tags.cast(), count, commands);
        }));
    }
    let other = NOTE.load(Acquire);
    if other != 0 {
        // SAFETY: só `intercept` grava ali, sempre uma `Note`; argumentos do jogo.
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
            std::mem::transmute::<usize, Note>(other)(viewport, tags, count, commands);
        }));
    }
    // SAFETY: a função original, com os mesmos argumentos.
    unsafe {
        std::mem::transmute::<usize, SetTag>(SET_TAG.load(Acquire))(viewport, tags, count, commands)
    }
}

/// # Safety
/// Os argumentos são os de uma chamada válida a `slSetTag`.
unsafe fn note(viewport: *const Viewport, tags: *const Tag, count: u32, commands: *mut c_void) {
    if viewport.is_null() || tags.is_null() || count > 64 {
        return;
    }
    // SAFETY: contrato desta função.
    let (viewport, tags) = unsafe {
        (
            (*viewport).value,
            std::slice::from_raw_parts(tags, count as usize),
        )
    };
    let mut all = TAGGED
        .get()
        // Para tirar um buffer o jogo passa a lista nula: os outros continuam valendo.
        .filter(|t| t.viewport == viewport && (t.commands == commands || commands.is_null()))
        .unwrap_or(Tagged {
            viewport,
            commands,
            depth: None,
            motion: None,
            output: None,
        });
    for tag in tags {
        // SAFETY: `resource` é nulo ou aponta para a descrição, viva durante a chamada.
        let buffer = unsafe { tag.resource.as_ref() }
            .filter(|r| !r.native.is_null())
            .map(|r| Buffer {
                resource: r.native,
                state: r.state,
                extent: tag.extent,
                until_present: tag.lifecycle == VALID_UNTIL_PRESENT,
            });
        match tag.buffer {
            DEPTH => all.depth = buffer,
            MOTION => all.motion = buffer,
            OUTPUT => {
                all.output = buffer
                    .map(|b| [b.extent[2], b.extent[3]])
                    .filter(|s| !s.contains(&0));
            }
            _ => {}
        }
    }
    TAGGED.set(Some(all));
}

unsafe extern "system-unwind" fn on_evaluate(
    feature: u32,
    frame: *const c_void,
    inputs: *const *const c_void,
    count: u32,
    commands: *mut c_void,
) -> i32 {
    // SAFETY: preenchidas antes de os ganchos existirem.
    let (original, set_tag) = unsafe {
        (
            std::mem::transmute::<usize, Evaluate>(EVALUATE.load(Acquire)),
            std::mem::transmute::<usize, SetTag>(SET_TAG.load(Acquire)),
        )
    };
    let other = INSTEAD.load(Acquire);
    let done = (other != 0).then(|| {
        // SAFETY: só `intercept` grava ali, sempre uma `Instead`; argumentos do jogo.
        catch_unwind(AssertUnwindSafe(|| unsafe {
            std::mem::transmute::<usize, Instead>(other)(
                feature,
                frame,
                inputs,
                count,
                commands,
                (original, set_tag),
            )
        }))
    });
    let result = match done {
        Some(Ok(Some(result))) => result,
        // SAFETY: a função original, com os mesmos argumentos.
        _ => unsafe { original(feature, frame, inputs, count, commands) },
    };
    let listener = LISTENER.load(Acquire);
    if listener != 0 && matches!(feature, DLSS | RAY_RECONSTRUCTION) {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let tagged = TAGGED.take();
            // SAFETY: argumentos que o jogo passou para `slEvaluateFeature`; a primeira entrada é a vista.
            let viewport = unsafe {
                (count > 0 && !inputs.is_null())
                    .then(|| (*inputs).cast::<Viewport>().as_ref())
                    .flatten()
                    .map(|v| v.value)
            };
            let found = tagged
                .filter(|t| t.commands == commands && Some(t.viewport) == viewport)
                .and_then(|t| Some((t, t.depth?)));
            let Some((t, depth)) = found else {
                WITHOUT.fetch_add(1, Relaxed);
                return;
            };
            FRAMES.fetch_add(1, Relaxed);
            // SAFETY: só `watch_in` grava ali, sempre um `Listener`.
            let listener = unsafe { std::mem::transmute::<usize, Listener>(listener) };
            listener(&Frame {
                depth,
                motion: t.motion,
                output: t.output,
                frame,
                commands,
                viewport: t.viewport,
                ray_reconstruction: feature == RAY_RECONSTRUCTION,
            });
        }));
    }
    result
}

//! O gancho. Dentro do jogo só há leitura conferida pelo Windows, contas e atômicos: nenhuma alocação ou espera.

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_rtti::memory::{ProcessMemory, module_base};
use mb_loader::hooks::{HookError, InlineHook};
use mb_vr::camera::{Blend, Steady};
use mb_vr::hands::WORLD;
use mb_vr::head::{self, HeadSlot};
use mb_vr::history::History;
use mb_vr::math::{Pose, Quat, Vec3};

use crate::layout::{self, Layout, Source};
use crate::view::{CameraData, axes};

/// `(sistema, saída) -> saída`. Uma exceção do próprio jogo pode atravessar.
type Build = extern "system-unwind" fn(*mut c_void, *mut c_void) -> *mut c_void;
/// `(sistema, saída, dados) -> saída`.
type Make = extern "system-unwind" fn(*mut c_void, *mut c_void, *const CameraData) -> *mut c_void;

/// Quanto insistir quando uma thread do jogo está bem no trecho trocado.
const RETRY: Duration = Duration::from_secs(2);

/// O jogo em que estamos. Nunca é liberado: uma chamada pode estar no meio.
struct Target {
    base: u64,
    layout: &'static Layout,
    make: Make,
    /// O começo copiado da função original.
    original: AtomicUsize,
}

static TARGET: AtomicPtr<Target> = AtomicPtr::new(std::ptr::null_mut());
/// Falso = o desvio só repassa. Vale mesmo que o gancho não possa ser removido.
static ENABLED: AtomicBool = AtomicBool::new(false);
static BLEND: Mutex<Blend> = Mutex::new(Blend::new());
static STEADY: Mutex<Steady> = Mutex::new(Steady::new());
/// O que a atualização do quadro somou, para a vegetação usar igual.
static SENT: HeadSlot = HeadSlot::new();

/// As últimas câmeras montadas, para [`head_of`].
static HISTORY: Mutex<History> = Mutex::new(History::new());
/// Imagens com a cabeça achada, soma dos atrasos em µs, e imagens sem.
static FOUND: AtomicU64 = AtomicU64::new(0);
static DELAY: AtomicU64 = AtomicU64::new(0);
static LOST: AtomicU64 = AtomicU64::new(0);

/// Ver [`rest`].
static RESTING: AtomicBool = AtomicBool::new(false);
/// Ver [`set_riding`].
static RIDING: OnceLock<fn() -> bool> = OnceLock::new();
/// Ver [`set_aside`].
static ASIDE: AtomicU32 = AtomicU32::new(0);

static FRAMES: AtomicU64 = AtomicU64::new(0);
static MOVED: AtomicU64 = AtomicU64::new(0);
static UNREADABLE: AtomicU64 = AtomicU64::new(0);
/// Quadros em que outra câmera mandou (a imagem vai para a tela parada), e a tabela virtual da última.
static OTHERS: AtomicU64 = AtomicU64::new(0);
static LAST_OTHER: AtomicU64 = AtomicU64::new(0);
/// Quadros sem a cabeça por estar solta (menu, carregamento), e por o headset não ter mandado a pose.
static RESTED: AtomicU64 = AtomicU64::new(0);
static HEADLESS: AtomicU64 = AtomicU64::new(0);
/// Travadas do jogo: quantas passaram de [`HITCH`], e a maior, em µs.
static HITCHES: AtomicU64 = AtomicU64::new(0);
static LONGEST: AtomicU64 = AtomicU64::new(0);
static LAST_FRAME: Mutex<Option<Instant>> = Mutex::new(None);
const HITCH: Duration = Duration::from_millis(100);
static PANICS: AtomicU64 = AtomicU64::new(0);

struct Installed {
    hook: InlineHook,
    target: &'static Target,
}

static INSTALLED: Mutex<Option<Installed>> = Mutex::new(None);

/// Liga a câmera pela cabeça. Em erro nada muda no jogo, e o texto diz o motivo. Repetir não faz mal.
///
/// Pode levar até 2 s: não chame da thread do jogo.
pub fn turn_on() -> Result<(), String> {
    let base = module_base();
    let layout = layout::verify(&ProcessMemory, base);
    // Já ligado, o código difere de propósito.
    if ENABLED.load(SeqCst) {
        return Ok(());
    }
    // SAFETY: `verify` conferiu cada byte das funções no executável do processo.
    unsafe { install(base, layout) }
}

/// Desliga e devolve o código original. Mesmo com erro, a câmera já voltou ao normal.
pub fn turn_off() -> Result<(), String> {
    let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    ENABLED.store(false, SeqCst);
    SENT.publish(None);
    WORLD.publish(None);
    head::FOLLOWING.stop("câmera desligada");
    let Some(i) = installed.as_mut() else {
        return Ok(());
    };
    // SAFETY: o executável do jogo nunca é descarregado.
    retry(|| unsafe { i.hook.uninstall() })
        .map_err(|e| format!("a câmera voltou ao normal, mas o gancho ficou no lugar: {e}"))
}

/// A cabeça da câmera que aponta para `forward`, com `up` para cima (no mundo do jogo). `None` se não fomos nós que a
/// montamos. Rápida: pode ser chamada no `Present`.
pub fn head_of(forward: [f32; 3], up: [f32; 3]) -> Option<Pose> {
    made_with(forward, up).map(|(head, _)| head)
}

/// Quem sabe se o jogador está num veículo, fora de cena. Chamada a cada quadro na thread do jogo. Vale a primeira.
pub fn set_riding(riding: fn() -> bool) {
    let _ = RIDING.set(riding);
}

/// Põe a câmera ao lado do meio da cabeça, em metros (+ = direita): no olho principal, quando o jogo só desenha um.
/// Zero = no meio. Vale do próximo quadro em diante.
pub fn set_aside(metres: f32) {
    ASIDE.store(metres.to_bits(), Relaxed);
}

/// Solta a câmera, como num menu: ela volta a ser a do jogo na hora, e na volta segue a cabeça sem transição.
pub fn rest(on: bool, why: &'static str) {
    if RESTING.swap(on, SeqCst) != on && on && ENABLED.load(Acquire) {
        SENT.publish(None);
        WORLD.publish(None);
        head::FOLLOWING.stop(why);
    }
}

/// Quando a cabeça da câmera que aponta assim foi lida.
pub fn read_of(forward: [f32; 3], up: [f32; 3]) -> Option<Instant> {
    if !ENABLED.load(Acquire) {
        return None;
    }
    let vector = |[x, y, z]: [f32; 3]| Vec3::new(x, y, z);
    let now = Instant::now();
    let history = HISTORY.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, _, age) = history.find(now, vector(forward), vector(up))?;
    now.checked_sub(age)
}

/// [`head_of`], e quanto essa câmera estava ao lado do meio da cabeça.
pub fn made_with(forward: [f32; 3], up: [f32; 3]) -> Option<(Pose, f32)> {
    if !ENABLED.load(Acquire) {
        return None;
    }
    let vector = |[x, y, z]: [f32; 3]| Vec3::new(x, y, z);
    let found = HISTORY.lock().unwrap_or_else(PoisonError::into_inner).find(
        Instant::now(),
        vector(forward),
        vector(up),
    );
    match found {
        Some((head, aside, delay)) => {
            FOUND.fetch_add(1, Relaxed);
            DELAY.fetch_add(delay.as_micros() as u64, Relaxed);
            Some((head, aside))
        }
        None => {
            LOST.fetch_add(1, Relaxed);
            None
        }
    }
}

/// Contagem desde a última vez que ligou, para o log.
pub fn summary() -> String {
    let found = FOUND.load(Relaxed);
    let delay = DELAY.load(Relaxed) as f64 / 1000.0 / found.max(1) as f64;
    format!(
        "câmera: {} quadros, {} com a cabeça, {} sem leitura, {} de outra câmera (a última: {:#x}), {} falhas, {} solta, {} sem a pose do headset, {} travadas (a maior: {} ms); imagens com a pose exata: {found} (atraso médio {delay:.0} ms), sem: {}",
        FRAMES.load(Relaxed),
        MOVED.load(Relaxed),
        UNREADABLE.load(Relaxed),
        OTHERS.load(Relaxed),
        LAST_OTHER.load(Relaxed),
        PANICS.load(Relaxed),
        RESTED.load(Relaxed),
        HEADLESS.load(Relaxed),
        HITCHES.load(Relaxed),
        LONGEST.load(Relaxed) / 1000,
        LOST.load(Relaxed)
    )
}

/// Liga com um formato já conferido. Separada de [`turn_on`] para os testes usarem um jogo falso.
///
/// # Safety
/// Se `layout` for `Ok`, as funções dele existem em `base`, com as assinaturas descritas nele, até o processo acabar.
#[doc(hidden)]
pub unsafe fn install(base: u64, layout: Result<&'static Layout, String>) -> Result<(), String> {
    let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    if ENABLED.load(SeqCst) {
        return Ok(());
    }
    // Se da última vez não deu para remover, o código no lugar ainda é o nosso.
    let stuck = installed
        .as_ref()
        .is_some_and(|i| i.target.base == base && i.hook.is_installed());
    if !stuck {
        let layout = layout?;
        if !installed
            .as_ref()
            .is_some_and(|i| i.target.base == base && i.target.layout == layout)
        {
            // SAFETY: contrato desta função.
            *installed = Some(unsafe { prepare(base, layout) }?);
        }
    }
    let i = installed.as_mut().expect("preparado acima");
    TARGET.store(std::ptr::from_ref(i.target).cast_mut(), SeqCst);
    *BLEND.lock().unwrap_or_else(PoisonError::into_inner) = Blend::new();
    *STEADY.lock().unwrap_or_else(PoisonError::into_inner) = Steady::new();
    SENT.publish(None);
    *HISTORY.lock().unwrap_or_else(PoisonError::into_inner) = History::new();
    for counter in [
        &FRAMES,
        &MOVED,
        &UNREADABLE,
        &OTHERS,
        &LAST_OTHER,
        &PANICS,
        &FOUND,
        &DELAY,
        &LOST,
    ] {
        counter.store(0, Relaxed);
    }
    // SAFETY: `TARGET` já aponta para o trampolim, e esta biblioteca nunca é descarregada.
    retry(|| unsafe { i.hook.install() })
        .map_err(|e| format!("não instalei o gancho da câmera: {e}"))?;
    ENABLED.store(true, SeqCst);
    Ok(())
}

/// # Safety
/// O de [`install`].
unsafe fn prepare(base: u64, layout: &'static Layout) -> Result<Installed, String> {
    let address = |rva: u32| (base + u64::from(rva)) as usize;
    // SAFETY: contrato de `install`.
    let hook = unsafe { InlineHook::new(address(layout.build.rva), detour as *const () as usize) }
        .map_err(|e| format!("não preparei o gancho da câmera: {e}"))?;
    // SAFETY: idem; a assinatura é a de `Layout::make`.
    let make = unsafe { std::mem::transmute::<usize, Make>(address(layout.make.rva)) };
    let target = Box::leak(Box::new(Target {
        base,
        layout,
        make,
        original: AtomicUsize::new(hook.trampoline()),
    }));
    Ok(Installed { hook, target })
}

fn retry(mut f: impl FnMut() -> Result<(), HookError>) -> Result<(), HookError> {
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

/// Entrada do desvio: acrescenta o endereço de volta como terceiro argumento e segue. `r8` está livre, porque a função
/// original só tem dois argumentos.
#[unsafe(naked)]
extern "system-unwind" fn detour(this: *mut c_void, out: *mut c_void) -> *mut c_void {
    std::arch::naked_asm!("mov r8, [rsp]", "jmp {}", sym build)
}

extern "system-unwind" fn build(this: *mut c_void, out: *mut c_void, back: u64) -> *mut c_void {
    // SAFETY: gravado antes do gancho e nunca liberado.
    let target = unsafe { &*TARGET.load(Acquire) };
    let camera =
        catch_unwind(AssertUnwindSafe(|| camera(target, this, back))).unwrap_or_else(|_| {
            PANICS.fetch_add(1, Relaxed);
            ENABLED.store(false, SeqCst);
            None
        });
    match camera {
        Some(data) => (target.make)(this, out, &data),
        None => {
            // SAFETY: o trampolim é a função original, com a mesma assinatura.
            let original =
                unsafe { std::mem::transmute::<usize, Build>(target.original.load(Relaxed)) };
            original(this, out)
        }
    }
}

/// Os dados da câmera com a cabeça somada, ou `None` para deixar o jogo como está.
fn camera(target: &Target, this: *mut c_void, back: u64) -> Option<CameraData> {
    if !ENABLED.load(Acquire) {
        return None;
    }
    let layout = target.layout;
    let from = back.wrapping_sub(target.base);
    let tick = from == u64::from(layout.tick_return);
    // Todos os outros (mira das armas, teste de interação) ficam com a câmera do jogo.
    if !tick && from != u64::from(layout.foliage_return) {
        return None;
    }
    let riding = RIDING.get().is_some_and(|riding| riding());
    let reading = layout::read(&ProcessMemory, target.base, layout, this.addr() as u64)
        .map(|r| r.riding(layout, riding));
    if !tick {
        let mut data = reading?.data;
        data.steady_again(&*STEADY.try_lock().ok()?);
        return data.with_head(SENT.read()?);
    }
    // A mira das mãos continua com a rotação do jogo; só a imagem fica firme.
    let steady = reading.map(|r| {
        let mut data = r.data;
        if let Ok(mut steady) = STEADY.try_lock() {
            data.steady(&mut steady, r.source);
        }
        data
    });
    FRAMES.fetch_add(1, Relaxed);
    let now = Instant::now();
    let resting = RESTING.load(Acquire);
    let gaze = head::SLOT.read();
    if let Ok(mut last) = LAST_FRAME.try_lock()
        && let Some(took) = last.replace(now).map(|at| now - at)
    {
        HITCHES.fetch_add((took > HITCH).into(), Relaxed);
        LONGEST.fetch_max(took.as_micros() as u64, Relaxed);
    }
    if resting {
        RESTED.fetch_add(1, Relaxed);
    } else if gaze.is_none() {
        HEADLESS.fetch_add(1, Relaxed);
    }
    let pose = reading.filter(|_| !resting).and_then(|r| {
        // Só esta thread usa a trava; se não for assim, este quadro fica sem a cabeça, e não espera.
        BLEND.try_lock().ok()?.step(now, gaze, r.source)
    });
    match &reading {
        None => _ = UNREADABLE.fetch_add(1, Relaxed),
        Some(r) if r.source != Source::Player => {
            OTHERS.fetch_add(1, Relaxed);
            LAST_OTHER.store(r.camera, Relaxed);
        }
        Some(_) => {}
    }
    let aside = f32::from_bits(ASIDE.load(Relaxed));
    let pose = pose.map(|mut p| {
        p.position = p.position + p.rotation.rotate(Vec3::new(aside, 0.0, 0.0));
        p
    });
    let data = pose.and_then(|p| steady?.with_head(p));
    SENT.publish(pose.filter(|_| data.is_some()));
    MOVED.fetch_add(data.is_some().into(), Relaxed);
    if let Some((d, gaze)) = data.zip(gaze) {
        let [x, y, z, w] = d.rotation;
        HISTORY.lock().unwrap_or_else(PoisonError::into_inner).push(
            now,
            gaze,
            aside,
            Quat::new(x, y, z, w),
            &axes(),
        );
    }
    WORLD.publish(
        data.zip(pose)
            .zip(reading)
            .map(|((d, head), r)| d.world(r.data.rotation, head)),
    );
    let turning = data.filter(|_| reading.is_some_and(|r| r.source == Source::Player));
    if turning.is_none() && !resting {
        head::FOLLOWING.because(match &reading {
            None => "câmera do jogo ilegível",
            Some(r) if r.source != Source::Player => "outra câmera no comando",
            Some(_) if gaze.is_none() => "o headset não manda a cabeça",
            Some(_) => "câmera com rotação ou posição inválida",
        });
    }
    head::FOLLOWING.publish(turning.map(|d| d.fov.to_radians()));
    data
}

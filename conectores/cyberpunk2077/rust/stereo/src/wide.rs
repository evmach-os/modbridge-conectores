//! A lente larga do modo `depth`: o jogo desenha uma imagem só, que cobre a visão dos dois olhos.
//!
//! O jogo monta a câmera da vista do jogador em duas funções, usadas quase só para isso: uma faz a câmera do mundo, e a
//! outra dá a cada plano (as mãos e a arma, por exemplo) a lente própria dele. Trocamos a lente nas duas, sempre numa
//! cópia dos dados: o que é do jogo fica como está.

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_cyberpunk_rtti::memory::{ProcessMemory, module_base};
use mb_loader::hooks::InlineHook;
use mb_vr::head::FOLLOWING;
use mb_vr::lens::zoomed;
use mb_vr::math::Fov;

use crate::eyes::{Window, camera, window};
use crate::layer::{self, PlaneLens, User, retry};
use crate::layout::{self, Wide};

/// `(câmera, dados, posição anterior) -> câmera`.
type Make = extern "system-unwind" fn(*mut u8, *const Data, *const c_void) -> *mut u8;
/// O que o jogo passa para montar a câmera de uma vista. Só a lente muda.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Data {
    rotation: [f32; 4],
    position: [i32; 4],
    before: [f32; 4],
    shift: [f32; 2],
    fov: f32,
    aspect: f32,
    planes: [f32; 2],
    zoom: f32,
    /// Bit 2: dois olhos.
    flags: u8,
    rest: [u8; 0x4B],
}

const _: () = {
    assert!(size_of::<Data>() == 0xA0);
    assert!(std::mem::offset_of!(Data, fov) == 0x38);
    assert!(std::mem::offset_of!(Data, zoom) == 0x48);
    assert!(std::mem::offset_of!(Data, flags) == 0x4C);
};
/// Os dados do jogo acabam aqui; o resto de [`Data`] é só alinhamento.
const DATA: usize = 0x98;

static MAKE: AtomicUsize = AtomicUsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicBool = AtomicBool::new(false);
/// [`Window`] em pedaços. Uma troca pela metade dura no máximo um quadro.
static LENS: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static CAMERAS: AtomicU64 = AtomicU64::new(0);
static PLANES: AtomicU64 = AtomicU64::new(0);
static PANICS: AtomicU64 = AtomicU64::new(0);
/// O campo de visão e a proporção que o jogo queria, para o log.
static WANTED: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// Escala, soma e perto do plano das mãos. Escala zero = ainda não visto.
static HANDS: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
static HOOK: Mutex<Option<InlineHook>> = Mutex::new(None);

/// Como a profundidade das mãos e da arma é gravada: `escala * p + soma`, com o `p` de uma projeção que começa em `near`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandsDepth {
    pub scale: f32,
    pub offset: f32,
    pub near: f32,
}

/// Dá à vista do jogador a lente `fov`. Vale do próximo quadro em diante; repetir só troca a lente.
///
/// Pode levar até 2 s: não chame da thread do jogo.
pub fn turn_on(fov: Fov) -> Result<(), String> {
    if ENABLED.load(SeqCst) {
        set_lens(fov);
        return Ok(());
    }
    let base = module_base();
    let ready = HOOK
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some();
    let layout = if ready {
        // Já conferido; se um gancho não saiu, o código difere de propósito.
        layout::WIDE.first().ok_or_else(String::new)
    } else {
        layout::verify_wide(&ProcessMemory, base)
    };
    let layout = layout.and_then(|l| layer::checked(base).map(|_| l));
    // SAFETY: `verify_wide` e `checked` conferiram cada byte das funções no executável do processo.
    unsafe { turn_on_in(base, layout, fov) }
}

/// [`turn_on`] com um formato já conferido, para os testes usarem um jogo falso.
///
/// # Safety
/// Se `layout` for `Ok`, as funções dele existem em `base`, com as assinaturas descritas nele, até o processo acabar.
#[doc(hidden)]
pub unsafe fn turn_on_in(base: u64, layout: Result<&Wide, String>, fov: Fov) -> Result<(), String> {
    let layout = layout?;
    let mut hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    set_lens(fov);
    for counter in [&CAMERAS, &PLANES, &PANICS] {
        counter.store(0, Relaxed);
    }
    if hook.is_none() {
        // SAFETY: contrato desta função; o desvio tem a mesma assinatura.
        let new = unsafe {
            InlineHook::new(
                (base + u64::from(layout.camera.rva)) as usize,
                on_make as *const () as usize,
            )
        }
        .map_err(|e| format!("não preparei o gancho da lente: {e}"))?;
        MAKE.store(new.trampoline(), SeqCst);
        *hook = Some(new);
    }
    if let Some(hook) = hook.as_mut() {
        // SAFETY: o desvio já lê o trampolim, e esta biblioteca nunca é descarregada. Desligado, só repassa.
        retry(|| unsafe { hook.install() })
            .map_err(|e| format!("não instalei o gancho da lente: {e}"))?;
    }
    // SAFETY: contrato desta função.
    unsafe { layer::turn_on_in(base, &layout.plane, User::Wide) }?;
    ENABLED.store(true, SeqCst);
    Ok(())
}

/// Troca a lente. Rápida: pode ser chamada no `Present`.
pub fn set_lens(fov: Fov) {
    let w = window(fov);
    for (to, v) in LENS.iter().zip([w.fov, w.aspect, w.shift_x, w.shift_y]) {
        to.store(v.to_bits(), Relaxed);
    }
}

/// Um menu usa a câmera do jogador para mostrar outra coisa, como o personagem no inventário: a lente é a do jogo até
/// `false`.
pub fn pause(paused: bool) {
    PAUSED.store(paused, Release);
}

/// Devolve a lente do jogo. Mesmo com erro, a imagem já voltou ao normal.
pub fn turn_off() -> Result<(), String> {
    ENABLED.store(false, SeqCst);
    let mut result = layer::turn_off(User::Wide);
    let mut hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(hook) = hook.as_mut() {
        // SAFETY: o executável do jogo nunca é descarregado.
        if let Err(e) = retry(|| unsafe { hook.uninstall() }) {
            result = Err(format!(
                "a lente voltou ao normal, mas um gancho ficou no lugar: {e}"
            ));
        }
    }
    result
}

/// As mãos gravam a profundidade como o resto.
pub(crate) fn forget_hands() {
    HANDS[0].store(0, Relaxed);
}

/// A câmera de um plano nasce da nossa, com a nossa proporção.
///
/// # Safety
/// `this` é uma câmera de desenho legível.
pub(crate) unsafe fn is_ours(this: *const u8) -> bool {
    // SAFETY: contrato desta função.
    let aspect = unsafe { this.add(camera::ASPECT).cast::<u32>().read_unaligned() };
    ENABLED.load(Acquire) && aspect == LENS[1].load(Relaxed)
}

/// A conta da profundidade das mãos, se o jogo já as desenhou com esta lente.
pub fn hands_depth() -> Option<HandsDepth> {
    let [scale, offset, near] = [0, 1, 2].map(|i| f32::from_bits(HANDS[i].load(Relaxed)));
    let valid = scale > 0.0 && offset > 0.0 && near > 0.0 && scale + offset < 1.5;
    valid.then_some(HandsDepth {
        scale,
        offset,
        near,
    })
}

/// O campo de visão vertical, em graus, e a proporção que o jogo pediu para a última vista. Muda com a mira.
pub fn wanted() -> Option<[f32; 2]> {
    let wanted = [0, 1].map(|i| f32::from_bits(WANTED[i].load(Relaxed)));
    (wanted[0] > 1.0 && wanted[0] < 170.0 && wanted[1] > 0.1).then_some(wanted)
}

/// Contagem desde a última vez que ligou, para o log.
pub fn summary() -> String {
    let [fov, aspect] = [0, 1].map(|i| f32::from_bits(WANTED[i].load(Relaxed)));
    format!(
        "lente larga: {} câmeras (o jogo queria {fov:.1}° e {aspect:.3}), {} planos, {} falhas, mãos {:?}",
        CAMERAS.load(Relaxed),
        PLANES.load(Relaxed),
        PANICS.load(Relaxed),
        hands_depth(),
    )
}

fn lens() -> Window {
    let at = |i: usize| f32::from_bits(LENS[i].load(Relaxed));
    Window {
        fov: at(0),
        aspect: at(1),
        shift_x: at(2),
        shift_y: at(3),
    }
}

/// Uma falha nossa desliga a lente e deixa o jogo como estava.
fn guarded<T>(f: impl FnOnce() -> Option<T>) -> Option<T> {
    if !ENABLED.load(Acquire) {
        return None;
    }
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| {
        PANICS.fetch_add(1, Relaxed);
        ENABLED.store(false, SeqCst);
        None
    })
}

extern "system-unwind" fn on_make(
    out: *mut u8,
    data: *const Data,
    before: *const c_void,
) -> *mut u8 {
    // SAFETY: o trampolim é a função original, com a mesma assinatura.
    let original = unsafe { std::mem::transmute::<usize, Make>(MAKE.load(Acquire)) };
    // SAFETY: os dados que o jogo passou para a própria função, de `DATA` bytes; ela só os lê.
    match guarded(|| unsafe { wider(data) }) {
        Some(ours) => original(out, &ours, before),
        None => original(out, data, before),
    }
}

/// # Safety
/// `data` aponta para `DATA` bytes legíveis.
unsafe fn wider(data: *const Data) -> Option<Data> {
    let mut ours = std::mem::MaybeUninit::<Data>::zeroed();
    // SAFETY: contrato desta função; zeros e quaisquer bytes são válidos em `Data`.
    let mut ours = unsafe {
        std::ptr::copy_nonoverlapping(data.cast::<u8>(), ours.as_mut_ptr().cast(), DATA);
        ours.assume_init()
    };
    // Sem perspectiva, com os dois olhos, num menu, ou fora da câmera do jogador (menu principal, cena): não é a nossa.
    if ours.fov <= 0.0 || ours.flags & 4 != 0 || PAUSED.load(Acquire) || FOLLOWING.read().is_none()
    {
        return None;
    }
    WANTED[0].store(zoomed(ours.fov, ours.zoom).to_bits(), Relaxed);
    WANTED[1].store(ours.aspect.to_bits(), Relaxed);
    let w = lens();
    ours.fov = w.fov;
    ours.aspect = w.aspect;
    ours.shift = [w.shift_x, w.shift_y];
    ours.zoom = 1.0;
    CAMERAS.fetch_add(1, Relaxed);
    Some(ours)
}

/// # Safety
/// `plane` é uma lente e `this` uma câmera de desenho, as duas legíveis.
pub(crate) unsafe fn plane_lens(plane: *const PlaneLens, this: *const u8) -> Option<PlaneLens> {
    // SAFETY: contrato desta função.
    if !unsafe { is_ours(this) } {
        return None;
    }
    let w = lens();
    // SAFETY: idem.
    let mut ours = unsafe { plane.read_unaligned() };
    if ours.depth[1] > 0.0 {
        for (to, v) in HANDS
            .iter()
            .zip([ours.depth[0], ours.depth[1], ours.planes[0]])
        {
            to.store(v.to_bits(), Relaxed);
        }
    }
    ours.fov = w.fov;
    ours.zoom = 1.0;
    ours.shift = [w.shift_x, w.shift_y];
    PLANES.fetch_add(1, Relaxed);
    Some(ours)
}

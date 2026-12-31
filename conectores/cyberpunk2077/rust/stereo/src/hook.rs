//! Os ganchos. Dentro do jogo só há contas e atômicos: nenhuma alocação ou espera.

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_rtti::memory::{Memory, ProcessMemory, module_base};
use mb_loader::hooks::InlineHook;

use crate::eyes::{Eyes, PARALLEL, Window, camera};
use crate::layer::{self, retry};
use crate::layout::{self, Layout, monitor as field};
use crate::monitor;

type Construct = extern "system-unwind" fn(*mut u8) -> *mut u8;
type Fill = extern "system-unwind" fn(*mut u8, usize, *const f32) -> usize;
type Number = extern "system-unwind" fn(*mut c_void) -> f32;
type Matrices = extern "system-unwind" fn(*mut u8) -> usize;

/// O jogo pergunta a distância da arma uma vez por quadro com dois olhos.
const RECENT: Duration = Duration::from_millis(250);

/// O jogo em que estamos. Nunca é liberado: uma chamada pode estar no meio.
struct Target {
    base: u64,
    layout: &'static Layout,
    construct: usize,
    separation: usize,
    weapon_separation: usize,
    matrices: usize,
}

static TARGET: AtomicPtr<Target> = AtomicPtr::new(std::ptr::null_mut());
/// O jogo recebeu o nosso monitor.
static READY: AtomicBool = AtomicBool::new(false);
/// Falso = os desvios só repassam, e o monitor responde que não está ligado.
static ENABLED: AtomicBool = AtomicBool::new(false);

/// [`Eyes`] em pedaços: distância, meio, esquerdo, direito. Uma troca pela metade dura no máximo um quadro.
static VALUES: [AtomicU32; 13] = [const { AtomicU32::new(0) }; 13];

static CENTRES: AtomicU64 = AtomicU64::new(0);
static EYES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static PANICS: AtomicU64 = AtomicU64::new(0);
/// Milissegundos (mais um) do último quadro montado com dois olhos. Zero = nenhum.
static LAST: AtomicU64 = AtomicU64::new(0);

struct Installed {
    target: &'static Target,
    construct: InlineHook,
    /// Distância do mundo, distância da arma e matrizes.
    live: [InlineHook; 3],
    /// O interruptor do jogo, como estava.
    switches: Option<[u8; 2]>,
}

/// Por que a primeira pessoa não entrou na câmera do mundo.
/// Dois olhos ligados, mas agora não há o que mostrar neles.
static PAUSED: AtomicBool = AtomicBool::new(false);
static LAYER: Mutex<String> = Mutex::new(String::new());

static INSTALLED: Mutex<Option<Installed>> = Mutex::new(None);

fn installed() -> MutexGuard<'static, Option<Installed>> {
    INSTALLED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Põe o nosso monitor no caminho. Chame quando a DLL entra, antes de o jogo criar o vídeo: depois é tarde.
///
/// O jogo continua com uma imagem só até [`turn_on`]. Em erro nada muda, e o texto diz o motivo.
pub fn prepare() -> Result<(), String> {
    if installed().is_some() {
        return Ok(());
    }
    let base = module_base();
    let layout = layout::verify(&ProcessMemory, base);
    // SAFETY: `verify` conferiu cada byte das funções no executável do processo.
    unsafe { prepare_in(base, layout) }
}

/// O jogo já criou o vídeo com o nosso monitor?
pub fn ready() -> bool {
    READY.load(Acquire)
}

/// Pede os dois olhos ao jogo. Vale do próximo quadro em diante; repetir só troca as lentes.
///
/// Pode levar até 2 s: não chame da thread do jogo.
pub fn turn_on(eyes: &Eyes) -> Result<(), String> {
    let mut installed = installed();
    let i = installed
        .as_mut()
        .ok_or("o modo de dois olhos não foi preparado na abertura do jogo")?;
    if !ready() {
        return Err("o jogo ainda não criou o vídeo".into());
    }
    set_eyes(eyes);
    if ENABLED.load(SeqCst) {
        return Ok(());
    }
    for counter in [&CENTRES, &EYES[0], &EYES[1], &PANICS, &LAST] {
        counter.store(0, Relaxed);
    }
    for at in 0..i.live.len() {
        // SAFETY: os desvios já leem os trampolins em `TARGET`, e esta biblioteca nunca é descarregada.
        if let Err(e) = retry(|| unsafe { i.live[at].install() }) {
            for hook in &mut i.live[..at] {
                // SAFETY: o executável do jogo nunca é descarregado. Se falhar, o gancho só repassa.
                let _ = retry(|| unsafe { hook.uninstall() });
            }
            return Err(format!("não instalei os ganchos dos dois olhos: {e}"));
        }
    }
    let l = i.target.layout;
    let switch = |rva| i.target.switch(rva);
    i.switches.get_or_insert_with(|| {
        [l.switch_override, l.switch_stereo].map(|rva| switch(rva).load(SeqCst))
    });
    // Fica assim: sem os dois olhos o jogo não olha este, e um quadro em voo não procura o entrelaçador do monitor.
    switch(l.switch_side_by_side).store(1, SeqCst);
    switch(l.switch_stereo).store(u8::from(!PAUSED.load(SeqCst)), SeqCst);
    switch(l.switch_override).store(1, SeqCst);
    ENABLED.store(true, SeqCst);
    // Sem isto os dois olhos continuam certos, só as mãos ficam no plano do jogo.
    if layer::joined() {
        *LAYER.lock().unwrap_or_else(PoisonError::into_inner) =
            layer::turn_on(layer::User::Both).err().unwrap_or_default();
    }
    Ok(())
}

/// Com `true` o jogo volta a uma imagem só, sem tirar os ganchos: tela inicial, carregamento e cenas não têm dois olhos.
/// Pode ser chamada a cada quadro, no `Present`: se [`turn_on`] ou [`turn_off`] estiver no meio, fica para o próximo.
pub fn pause(on: bool) {
    if PAUSED.load(Acquire) == on {
        return;
    }
    let Ok(installed) = INSTALLED.try_lock() else {
        return;
    };
    PAUSED.store(on, SeqCst);
    if let Some(i) = installed.as_ref().filter(|_| ENABLED.load(SeqCst)) {
        let at = i.target.layout.switch_stereo;
        i.target.switch(at).store(u8::from(!on), SeqCst);
        if on {
            LAST.store(0, Relaxed);
        }
    }
}

/// Troca a distância entre os olhos e as lentes. Pode ser chamada a cada quadro.
pub fn set_eyes(eyes: &Eyes) {
    let windows = [eyes.centre, eyes.eye[0], eyes.eye[1]];
    let numbers = windows
        .iter()
        .flat_map(|w| [w.fov, w.aspect, w.shift_x, w.shift_y]);
    for (to, v) in VALUES
        .iter()
        .zip(std::iter::once(eyes.separation).chain(numbers))
    {
        to.store(v.to_bits(), Relaxed);
    }
}

/// Volta para uma imagem só, com o jogo aberto. Mesmo com erro, o jogo já voltou ao normal.
pub fn turn_off() -> Result<(), String> {
    let mut installed = installed();
    ENABLED.store(false, SeqCst);
    let Some(i) = installed.as_mut() else {
        return Ok(());
    };
    let l = i.target.layout;
    if let Some([on, stereo]) = i.switches.take() {
        i.target.switch(l.switch_override).store(on, SeqCst);
        i.target.switch(l.switch_stereo).store(stereo, SeqCst);
    }
    let mut result = layer::turn_off(layer::User::Both);
    for hook in &mut i.live {
        // SAFETY: o executável do jogo nunca é descarregado.
        if let Err(e) = retry(|| unsafe { hook.uninstall() }) {
            result = Err(format!(
                "a imagem voltou ao normal, mas um gancho ficou no lugar: {e}"
            ));
        }
    }
    result
}

/// O jogo está montando quadros com os dois olhos agora? Os quadros prontos chegam à tela um pouco depois da troca.
pub fn drawing_both() -> bool {
    let last = LAST.load(Relaxed);
    ENABLED.load(Acquire) && last != 0 && now().saturating_sub(last) < RECENT.as_millis() as u64
}

/// Contagem desde a última vez que ligou, para o log.
pub fn summary() -> String {
    format!(
        "dois olhos: monitor {}, câmeras do meio {}, esquerda {}, direita {}, {} falhas, funções desconhecidas {:#x}; {}{}",
        if ready() { "pronto" } else { "ausente" },
        CENTRES.load(Relaxed),
        EYES[0].load(Relaxed),
        EYES[1].load(Relaxed),
        PANICS.load(Relaxed),
        monitor::UNKNOWN.load(Relaxed),
        layer::summary(),
        LAYER.lock().unwrap_or_else(PoisonError::into_inner),
    )
}

/// O que o monitor responde ao jogo.
pub(crate) fn asked() -> bool {
    ENABLED.load(Acquire)
}

/// [`prepare`] com um formato já conferido, para os testes usarem um jogo falso.
///
/// # Safety
/// Se `layout` for `Ok`, as funções e os dados dele existem em `base`, com as assinaturas descritas nele, até o
/// processo acabar.
#[doc(hidden)]
pub unsafe fn prepare_in(base: u64, layout: Result<&'static Layout, String>) -> Result<(), String> {
    let mut installed = installed();
    let layout = layout?;
    let ours = monitor::create_factory().expose_provenance() as u64;
    let late = || {
        layout
            .existing_monitor(&ProcessMemory, base)
            .is_some_and(|m| ProcessMemory.u64(m + field::FACTORY as u64) != Some(ours))
    };
    const LATE: &str =
        "o jogo já criou o vídeo: os dois olhos só ficam disponíveis na próxima abertura";
    if late() {
        return Err(LATE.into());
    }
    let hook = |rva: u32, detour: usize| {
        // SAFETY: contrato desta função; os desvios têm a mesma assinatura das funções.
        unsafe { InlineHook::new((base + u64::from(rva)) as usize, detour) }
            .map_err(|e| format!("não preparei os ganchos dos dois olhos: {e}"))
    };
    let construct = hook(layout.monitor.rva, on_construct as *const () as usize)?;
    let live = [
        hook(layout.separation.rva, on_separation as *const () as usize)?,
        hook(
            layout.weapon_separation.rva,
            on_weapon_separation as *const () as usize,
        )?,
        hook(layout.matrices.rva, on_matrices as *const () as usize)?,
    ];
    let target: &'static Target = Box::leak(Box::new(Target {
        base,
        layout,
        construct: construct.trampoline(),
        separation: live[0].trampoline(),
        weapon_separation: live[1].trampoline(),
        matrices: live[2].trampoline(),
    }));
    now();
    READY.store(false, SeqCst);
    TARGET.store(std::ptr::from_ref(target).cast_mut(), SeqCst);
    let i = installed.insert(Installed {
        target,
        construct,
        live,
        switches: None,
    });
    // SAFETY: `TARGET` já aponta para os trampolins, e esta biblioteca nunca é descarregada.
    let result = retry(|| unsafe { i.construct.install() })
        .map_err(|e| format!("não instalei o gancho do monitor: {e}"))
        // O jogo pode ter passado por ali enquanto preparávamos.
        .and_then(|()| if late() { Err(LATE.into()) } else { Ok(()) });
    if result.is_err() {
        // SAFETY: o executável do jogo nunca é descarregado. Se falhar, o desvio só repassa.
        let _ = retry(|| unsafe { i.construct.uninstall() });
        *installed = None;
        // `TARGET` fica: uma chamada pode estar no meio. Os desvios só repassam.
    }
    result
}

impl Target {
    fn switch(&self, rva: u32) -> &'static std::sync::atomic::AtomicU8 {
        let at = std::ptr::with_exposed_provenance_mut((self.base + u64::from(rva)) as usize);
        // SAFETY: um byte de dados do jogo, que existe até o processo acabar (contrato de `prepare_in`).
        unsafe { std::sync::atomic::AtomicU8::from_ptr(at) }
    }
}

fn target() -> &'static Target {
    // SAFETY: gravado antes de qualquer gancho e nunca liberado.
    unsafe { &*TARGET.load(Acquire) }
}

fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

extern "system-unwind" fn on_construct(this: *mut u8) -> *mut u8 {
    let target = target();
    // SAFETY: o trampolim é a função original, com a mesma assinatura.
    let original = unsafe { std::mem::transmute::<usize, Construct>(target.construct) };
    let out = original(this);
    // SAFETY: o objeto que o construtor acabou de montar, de `field::SIZE` bytes.
    unsafe {
        // Um monitor 3D de verdade: o modo é dele.
        if this.is_null() || this.add(field::LOADED).read() != 0 {
            return out;
        }
        let put = |at: usize, v: usize| this.add(at).cast::<usize>().write_unaligned(v);
        put(field::CREATE, monitor::create_factory as *const () as usize);
        put(
            field::DESTROY,
            monitor::destroy_factory as *const () as usize,
        );
        put(
            field::FACTORY,
            monitor::create_factory().expose_provenance(),
        );
        // O que o construtor faz quando acha o monitor.
        let [width, height] = field::GRID_SIZE;
        this.add(field::GRID_WIDTH)
            .cast::<u32>()
            .write_unaligned(width);
        this.add(field::GRID_HEIGHT)
            .cast::<u32>()
            .write_unaligned(height);
        let fill = std::mem::transmute::<usize, Fill>(
            (target.base + u64::from(target.layout.grid.rva)) as usize,
        );
        fill(this.add(field::GRID), (width * height) as usize, &f32::MAX);
        this.add(field::LOADED).write(1);
    }
    READY.store(true, Release);
    out
}

fn separation() -> Option<f32> {
    ENABLED
        .load(Acquire)
        .then(|| f32::from_bits(VALUES[0].load(Relaxed)))
}

extern "system-unwind" fn on_separation(this: *mut c_void) -> f32 {
    separation().unwrap_or_else(|| {
        // SAFETY: o trampolim é a função original, com a mesma assinatura.
        unsafe { std::mem::transmute::<usize, Number>(target().separation)(this) }
    })
}

extern "system-unwind" fn on_weapon_separation(this: *mut c_void) -> f32 {
    match separation() {
        Some(v) => {
            LAST.store(now(), Relaxed);
            v
        }
        // SAFETY: idem.
        None => unsafe { std::mem::transmute::<usize, Number>(target().weapon_separation)(this) },
    }
}

extern "system-unwind" fn on_matrices(this: *mut u8) -> usize {
    if ENABLED.load(Acquire) {
        // SAFETY: a câmera que o jogo passou para a própria função, de `camera::SIZE` bytes.
        let adjusted = catch_unwind(AssertUnwindSafe(|| unsafe { adjust(this) }));
        if adjusted.is_err() {
            PANICS.fetch_add(1, Relaxed);
            ENABLED.store(false, SeqCst);
        }
    }
    // SAFETY: o trampolim é a função original, com a mesma assinatura.
    unsafe { std::mem::transmute::<usize, Matrices>(target().matrices)(this) }
}

fn window(which: usize) -> Window {
    let at = |i: usize| f32::from_bits(VALUES[1 + which * 4 + i].load(Relaxed));
    Window {
        fov: at(0),
        aspect: at(1),
        shift_x: at(2),
        shift_y: at(3),
    }
}

/// Dá a lente certa à câmera do meio e às dos olhos. As outras (telas do mundo, sombras) ficam como estão.
///
/// # Safety
/// `this` aponta para uma câmera de desenho que só esta thread está montando.
unsafe fn adjust(this: *mut u8) {
    // SAFETY: contrato desta função; os campos estão dentro da câmera.
    unsafe {
        let number = |at: usize| this.add(at).cast::<f32>();
        let flags = this.add(camera::FLAGS).read();
        let which = match (flags & 3, this.add(camera::EYE).read()) {
            (2, eye @ 1..=2) => usize::from(eye),
            (1, _) => 0,
            _ => return,
        };
        if number(camera::FOV).read_unaligned() == 0.0 {
            return;
        }
        let w = window(which);
        for (at, v) in [
            (camera::FOV, w.fov),
            (camera::ASPECT, w.aspect),
            (camera::ZOOM, 1.0),
            (camera::SHIFT_X, w.shift_x),
            (camera::SHIFT_Y, w.shift_y),
            (camera::CONVERGENCE, PARALLEL),
        ] {
            number(at).write_unaligned(v);
        }
        match which {
            0 => &CENTRES,
            eye => &EYES[eye - 1],
        }
        .fetch_add(1, Relaxed);
    }
}

//! O gancho. Dentro do jogo só há contas e atômicos: nenhuma alocação ou espera.

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_rtti::memory::{ProcessMemory, module_base};
use mb_cyberpunk_stereo::Eyes;
use mb_loader::hooks::{HookError, InlineHook};

use crate::apart;
use crate::flat::{self, BLOCK_BYTES, Depth, Map, Panel};
use crate::layout::{self, Layout};

type Canvas = extern "system-unwind" fn(*mut c_void, u32, u32, u32, u32, u8);
type Open = extern "system-unwind" fn(*const u32, u32, u32, u32) -> *mut u8;
type Close = extern "system-unwind" fn(*const u32);
type Point = extern "system-unwind" fn(*mut c_void, *mut f32, *const f32) -> *mut f32;
/// A tela do HUD ocupando a superfície inteira.
const WHOLE: Map = Map {
    scale: [1.0; 2],
    offset: [0.0; 2],
};
/// Como [`Point`], pela câmera de um olho: 1 = esquerdo, 2 = direito, outro valor = a do meio.
type EyePoint = extern "system-unwind" fn(*mut c_void, *mut f32, *const f32, u8) -> *mut f32;
type Compose = extern "system-unwind" fn(usize, *const u8, usize, usize) -> usize;
type Bind = extern "system-unwind" fn(u32, u32, u32);

/// Quanto insistir quando uma thread do jogo está bem no trecho trocado.
const RETRY: Duration = Duration::from_secs(2);
/// Onde o jogo liga a câmera nos shaders.
const CAMERA_SLOT: u32 = 1;
/// A curvatura da tela, horizontal e vertical, nos ajustes de efeito.
const CURVE: usize = 0x30;

/// O jogo em que estamos. Nunca é liberado: uma chamada pode estar no meio.
struct Target {
    canvas: usize,
    open: usize,
    close: usize,
    bind: usize,
    project: [usize; 2],
    unproject: usize,
    compose: usize,
}

static TARGET: AtomicPtr<Target> = AtomicPtr::new(std::ptr::null_mut());
/// [`OFF`] = os desvios só repassam.
static MODE: AtomicU32 = AtomicU32::new(OFF);
const OFF: u32 = 0;
/// Um HUD em cada metade da imagem.
const EYES: u32 = 1;
/// Um HUD só, numa imagem só.
const SINGLE: u32 = 2;
/// O HUD vai para uma superfície à parte, na tela inteira: só os pontos do mundo mudam.
const MARKERS: u32 = 3;
/// Os ganchos estão no lugar.
static HOOKED: AtomicBool = AtomicBool::new(false);
/// O tamanho da tela inteira em [`SINGLE`]. O jogo também usa a câmera plana para telinhas internas.
static SCREEN: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// Pergunta se o jogo monta os dois olhos agora. Com uma imagem só, os pontos do mundo ficam como estão.
static BOTH: std::sync::OnceLock<fn() -> bool> = std::sync::OnceLock::new();
/// Os três [`Map`], escala x, y e deslocamento x, y: olho esquerdo (ou a imagem só), direito e pontos do mundo.
/// Uma troca pela metade dura no máximo um quadro.
static MAPS: [[AtomicU32; 4]; 3] = [const { [const { AtomicU32::new(0) }; 4] }; 3];
const WORLD: usize = 2;
/// Os dois [`Depth`]: olho esquerdo e direito.
static DEPTHS: [[AtomicU32; 5]; 2] = [const { [const { AtomicU32::new(0) }; 5] }; 2];
static MOVED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static PANICS: AtomicU64 = AtomicU64::new(0);

/// A tela, as três contas do mundo e a composição.
static INSTALLED: Mutex<Option<[InlineHook; 5]>> = Mutex::new(None);

fn installed() -> MutexGuard<'static, Option<[InlineHook; 5]>> {
    INSTALLED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Põe o HUD de cada olho no lugar certo. Vale do próximo quadro em diante; repetir só troca as lentes.
///
/// Em erro nada muda, e o texto diz o motivo. Pode levar até 2 s: não chame da thread do jogo.
pub fn turn_on(eyes: &Eyes) -> Result<(), String> {
    prepare()?;
    set_eyes(eyes);
    install()?;
    MODE.store(EYES, SeqCst);
    Ok(())
}

/// Prepara o HUD de uma imagem só: põe os ganchos, que apenas repassam até o primeiro [`set_single`].
///
/// Pode levar até 2 s: não chame da thread do jogo. [`turn_off`] desfaz.
pub fn turn_on_single() -> Result<(), String> {
    prepare()?;
    MODE.store(OFF, SeqCst);
    install()
}

/// O jogo desenha uma imagem só (modo por profundidade): `map` leva a tela do HUD, de -1 a 1, para dentro dela, e
/// `screen` é o tamanho da tela em pontos. Os marcadores do mundo continuam em cima do seu ponto.
///
/// Só atômicos: pode ser chamada no `Present`, a cada quadro. `None` deixa o jogo como é: chame assim em menus, no mapa
/// e no carregamento, que o jogo desenha do mesmo jeito que o HUD. Sem efeito antes de [`turn_on_single`].
pub fn set_single(map: Option<(Map, [u32; 2])>) {
    let Some((map, screen)) = map else {
        // Não mexe no modo dos dois olhos.
        let _ = MODE.compare_exchange(SINGLE, OFF, SeqCst, SeqCst);
        return;
    };
    if !valid(&map) || !HOOKED.load(Acquire) || MODE.load(Acquire) == EYES {
        return;
    }
    store(0, &map);
    store(WORLD, &map.inverse());
    for (to, v) in SCREEN.iter().zip(screen) {
        to.store(v, Relaxed);
    }
    MODE.store(SINGLE, SeqCst);
}

fn prepare() -> Result<(), String> {
    if installed().is_none() {
        let base = module_base();
        let layout = layout::verify(&ProcessMemory, base)?;
        // SAFETY: `verify` conferiu cada byte das funções no executável do processo.
        unsafe { prepare_in(base, layout, mb_cyberpunk_stereo::drawing_both)? };
    }
    Ok(())
}

/// Para quem mostra a superfície de [`crate::apart`] num painel: `map` leva a tela do HUD para a imagem do jogo, como em
/// [`set_single`], mas a tela não é encolhida. Só os marcadores do mundo mudam, para cair no seu ponto.
pub fn set_markers(map: Option<Map>) {
    let Some(map) = map else {
        let _ = MODE.compare_exchange(MARKERS, OFF, SeqCst, SeqCst);
        return;
    };
    if valid(&map) && HOOKED.load(Acquire) && MODE.load(Acquire) != EYES {
        store(WORLD, &map.inverse());
        MODE.store(MARKERS, SeqCst);
    }
}

/// O jogo desenha um HUD por olho, e os ganchos dele estão no lugar?
pub(crate) fn eyes_on() -> bool {
    MODE.load(Acquire) == EYES
}

fn valid(map: &Map) -> bool {
    map.scale.iter().all(|s| s.is_finite() && *s > 0.0) && map.offset.iter().all(|o| o.is_finite())
}

fn install() -> Result<(), String> {
    if HOOKED.load(SeqCst) {
        return Ok(());
    }
    for counter in [&MOVED[0], &MOVED[1], &PANICS] {
        counter.store(0, Relaxed);
    }
    if let Some(hooks) = installed().as_mut() {
        for at in 0..hooks.len() {
            // SAFETY: os desvios já leem os trampolins em `TARGET`, e esta biblioteca nunca é descarregada.
            if let Err(e) = retry(|| unsafe { hooks[at].install() }) {
                for hook in &mut hooks[..at] {
                    // SAFETY: o executável do jogo nunca é descarregado. Se falhar, o desvio só repassa.
                    let _ = retry(|| unsafe { hook.uninstall() });
                }
                return Err(format!("não instalei os ganchos do HUD: {e}"));
            }
        }
    }
    HOOKED.store(true, SeqCst);
    Ok(())
}

/// Troca as lentes. Pode ser chamada a cada quadro.
pub fn set_eyes(eyes: &Eyes) {
    let panel = Panel::new(16.0 / 9.0);
    let [left, right] = flat::maps(eyes, &panel);
    let maps = [left, right, flat::world_map(eyes, &panel)];
    for (i, m) in maps.iter().enumerate() {
        store(i, m);
    }
    for (to, d) in DEPTHS.iter().zip(Depth::of(eyes, &panel)) {
        let numbers = d.centre.into_iter().chain(d.eye).chain([d.panel]);
        for (to, v) in to.iter().zip(numbers) {
            to.store(v.to_bits(), Relaxed);
        }
    }
}

fn store(which: usize, m: &Map) {
    let numbers = m.scale.into_iter().chain(m.offset);
    for (to, v) in MAPS[which].iter().zip(numbers) {
        to.store(v.to_bits(), Relaxed);
    }
}

/// Devolve o HUD ao jogo. Mesmo com erro, ele já voltou ao normal.
pub fn turn_off() -> Result<(), String> {
    MODE.store(OFF, SeqCst);
    HOOKED.store(false, SeqCst);
    let mut installed = installed();
    let mut result = Ok(());
    for hook in installed.iter_mut().flatten() {
        // SAFETY: o executável do jogo nunca é descarregado.
        if let Err(e) = retry(|| unsafe { hook.uninstall() }) {
            result = Err(format!(
                "o HUD voltou ao normal, mas um gancho ficou no lugar: {e}"
            ));
        }
    }
    result
}

/// Contagem desde a última vez que ligou, para o log.
pub fn summary() -> String {
    format!(
        "HUD: esquerda {}, direita {}, {} falhas",
        MOVED[0].load(Relaxed),
        MOVED[1].load(Relaxed),
        PANICS.load(Relaxed)
    )
}

/// Prepara com um formato já conferido, para os testes usarem um jogo falso.
///
/// # Safety
/// As funções de `layout` existem em `base`, com as assinaturas descritas nele, até o processo acabar.
#[doc(hidden)]
pub unsafe fn prepare_in(
    base: u64,
    layout: &'static Layout,
    both: fn() -> bool,
) -> Result<(), String> {
    BOTH.get_or_init(|| both);
    let at = |rva: u32| (base + u64::from(rva)) as usize;
    let hook = |rva: u32, detour: usize| {
        // SAFETY: contrato desta função; os desvios têm a mesma assinatura das funções.
        unsafe { InlineHook::new(at(rva), detour) }
            .map_err(|e| format!("não preparei os ganchos do HUD: {e}"))
    };
    let hooks = [
        hook(layout.canvas.rva, on_canvas as *const () as usize)?,
        hook(layout.project.rva, on_project as *const () as usize)?,
        hook(layout.project_eye.rva, on_project_eye as *const () as usize)?,
        hook(layout.unproject.rva, on_unproject as *const () as usize)?,
        hook(layout.compose.rva, on_compose as *const () as usize)?,
    ];
    let target = Box::leak(Box::new(Target {
        canvas: hooks[0].trampoline(),
        open: at(layout.open.rva),
        close: at(layout.close.rva),
        bind: at(layout.bind.rva),
        project: [hooks[1].trampoline(), hooks[2].trampoline()],
        unproject: hooks[3].trampoline(),
        compose: hooks[4].trampoline(),
    }));
    TARGET.store(target, SeqCst);
    *installed() = Some(hooks);
    Ok(())
}

fn target() -> &'static Target {
    // SAFETY: gravado antes de o gancho existir e nunca liberado.
    unsafe { &*TARGET.load(Acquire) }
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

fn map(eye: usize) -> Map {
    let at = |i: usize| f32::from_bits(MAPS[eye][i].load(Relaxed));
    Map {
        scale: [at(0), at(1)],
        offset: [at(2), at(3)],
    }
}

fn depth(eye: usize) -> Depth {
    let at = |i: usize| f32::from_bits(DEPTHS[eye][i].load(Relaxed));
    Depth {
        centre: [at(0), at(1)],
        eye: [at(2), at(3)],
        panel: at(4),
    }
}

extern "system-unwind" fn on_canvas(
    this: *mut c_void,
    width: u32,
    height: u32,
    stages: u32,
    buffer: u32,
    eye: u8,
) {
    let which = match (MODE.load(Acquire), eye) {
        (EYES, 1 | 2) => Some(usize::from(eye - 1)),
        (SINGLE, 0) if [width, height] == [0, 1].map(|i| SCREEN[i].load(Relaxed)) => Some(0),
        // Nos dois olhos, olho zero é um quadro com uma imagem só, como nos menus.
        _ => None,
    };
    if let Some(which) = which {
        let ours = || {
            let whole = MODE.load(Acquire) == EYES && apart::begin_eye(eye, [width, height]);
            let map = if whole { WHOLE } else { map(which) };
            draw(which, map, width, height, stages, buffer, eye)
        };
        match catch_unwind(AssertUnwindSafe(ours)) {
            Ok(true) => return,
            Ok(false) => {}
            Err(_) => {
                PANICS.fetch_add(1, Relaxed);
                MODE.store(OFF, SeqCst);
            }
        }
    }
    // SAFETY: o trampolim é a função original, com a mesma assinatura.
    let original = unsafe { std::mem::transmute::<usize, Canvas>(target().canvas) };
    original(this, width, height, stages, buffer, eye);
}

/// O mapa dos pontos do mundo, se o HUD deste quadro é movido.
fn world() -> Option<Map> {
    let moved = match MODE.load(Acquire) {
        EYES => BOTH.get().is_some_and(|f| f()),
        SINGLE | MARKERS => true,
        _ => false,
    };
    moved.then(|| map(WORLD))
}

/// Um marcador (nome, missão, dano) sai na direção do ponto do mundo a que está preso.
extern "system-unwind" fn on_project(
    view: *mut c_void,
    out: *mut f32,
    point: *const f32,
) -> *mut f32 {
    // SAFETY: o trampolim é a função original, com a mesma assinatura; ela devolve `out`, dois números.
    unsafe {
        let original = std::mem::transmute::<usize, Point>(target().project[0]);
        let result = original(view, out, point);
        if let Some(map) = world()
            && !result.is_null()
        {
            let to = result.cast::<[f32; 2]>();
            to.write_unaligned(map.apply(to.read_unaligned()));
        }
        result
    }
}

/// O mesmo ponto visto por um olho. O jogo só usa a diferença para a câmera do meio: ver [`Depth`].
extern "system-unwind" fn on_project_eye(
    view: *mut c_void,
    out: *mut f32,
    point: *const f32,
    eye: u8,
) -> *mut f32 {
    // SAFETY: idem; as duas funções têm a mesma vista e o mesmo ponto.
    unsafe {
        let original = std::mem::transmute::<usize, EyePoint>(target().project[1]);
        let result = original(view, out, point, eye);
        let Some(map) = world().filter(|_| !result.is_null()) else {
            return result;
        };
        let to = result.cast::<[f32; 2]>();
        let seen = to.read_unaligned();
        if MODE.load(Acquire) != EYES || !matches!(eye, 1 | 2) {
            to.write_unaligned(map.apply(seen));
            return result;
        }
        let mut centre = [0.0f32; 2];
        let middle = std::mem::transmute::<usize, Point>(target().project[0]);
        middle(view, centre.as_mut_ptr(), point);
        let mut at = map.apply(centre);
        let depth = depth(usize::from(eye - 1));
        at[0] += if apart::split() {
            // A imagem de cada olho é o próprio painel.
            depth.tangent(centre[0], seen[0]) / Panel::new(16.0 / 9.0).reach()[0]
        } else {
            depth.shift(centre[0], seen[0])
        };
        to.write_unaligned(at);
        result
    }
}

extern "system-unwind" fn on_unproject(v: *mut c_void, o: *mut f32, p: *const f32) -> *mut f32 {
    // SAFETY: idem; a entrada são dois números.
    unsafe {
        let original = std::mem::transmute::<usize, Point>(target().unproject);
        match world() {
            Some(map) if !p.is_null() => {
                let at = map.undo(p.cast::<[f32; 2]>().read_unaligned());
                original(v, o, at.as_ptr())
            }
            _ => original(v, o, p),
        }
    }
}

/// O jogo curva a tela do HUD ao compor, em volta do meio da imagem inteira: cada olho ficaria com um lado da curva.
/// Aqui a curva sai dos ajustes durante a composição e volta em seguida.
extern "system-unwind" fn on_compose(a: usize, work: *const u8, c: usize, d: usize) -> usize {
    // SAFETY: `work` é o que o jogo passa, lido como a função original o lê.
    let _flat = world().and_then(|_| unsafe { Flat::new(work) });
    // SAFETY: o trampolim é a função original; os dois últimos parâmetros vão junto, por garantia.
    let original = unsafe { std::mem::transmute::<usize, Compose>(target().compose) };
    original(a, work, c, d)
}

/// Os ajustes sem curva, até sair do escopo.
struct Flat {
    at: *mut [f32; 2],
    curve: [f32; 2],
}

impl Flat {
    /// # Safety
    /// `work` é o trabalho da composição do HUD.
    unsafe fn new(work: *const u8) -> Option<Self> {
        // SAFETY: contrato; são os mesmos passos da função original. Os ajustes ficam num objeto comum do jogo.
        unsafe {
            let pointer = |at: *const u8| {
                let p = at.cast::<*const u8>().read_unaligned();
                (!p.is_null()).then_some(p)
            };
            if work.is_null() {
                return None;
            }
            let object = pointer(work)?;
            let get = pointer(pointer(object)?.add(0x20))?;
            let get = std::mem::transmute::<
                *const u8,
                extern "system-unwind" fn(*const u8) -> *const u8,
            >(get);
            let view = get(object);
            if view.is_null() {
                return None;
            }
            let settings = match pointer(view.add(0xF90)) {
                Some(own) => own,
                None => pointer(pointer(pointer(view.add(0x168))?.add(0x58))?.add(0x10))?,
            };
            let at = settings.add(CURVE).cast::<[f32; 2]>().cast_mut();
            let curve = at.read_unaligned();
            // Zero: já está reto, talvez por outro quadro em andamento, que o devolve. Fora disto, não são os ajustes.
            let good = curve != [0.0; 2] && curve.iter().all(|c| (0.0..1.0).contains(c));
            good.then(|| {
                at.write_unaligned([0.0; 2]);
                Self { at, curve }
            })
        }
    }
}

impl Drop for Flat {
    fn drop(&mut self) {
        // SAFETY: o quadro que pediu a composição ainda está em andamento, e segura os ajustes.
        unsafe { self.at.write_unaligned(self.curve) };
    }
}

/// O que a função original faz, com o nosso bloco. Falso = nada foi feito.
fn draw(
    which: usize,
    map: Map,
    width: u32,
    height: u32,
    stages: u32,
    buffer: u32,
    eye: u8,
) -> bool {
    let block = flat::block(width, height, eye, &map);
    let target = target();
    // SAFETY: as três funções foram conferidas, e são chamadas como a original as chama; `open` devolve
    // `BLOCK_BYTES` bytes para escrever, ou nulo.
    unsafe {
        let to = std::mem::transmute::<usize, Open>(target.open)(&buffer, 0, 0, BLOCK_BYTES as u32);
        if to.is_null() {
            return false;
        }
        to.copy_from_nonoverlapping(block.as_ptr().cast(), BLOCK_BYTES);
        std::mem::transmute::<usize, Close>(target.close)(&buffer);
        std::mem::transmute::<usize, Bind>(target.bind)(CAMERA_SLOT, buffer, stages);
    }
    MOVED[which].fetch_add(1, Relaxed);
    true
}

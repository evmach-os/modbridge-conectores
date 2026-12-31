//! O HUD numa superfície à parte. O jogo o desenha sozinho, com alfa, e só depois o põe sobre a imagem: entre uma coisa e
//! outra, quem escuta copia a superfície, e ela é limpa para o jogo não pôr nada.

use std::cell::Cell;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

use mb_cyberpunk_rtti::memory::{ProcessMemory, module_base};
use mb_cyberpunk_stereo::layout::Code;
use mb_loader::hooks::InlineHook;

use crate::hook::{eyes_on, retry};
use crate::layout;

/// O nome da superfície do HUD, com a camada no byte de cima.
const NAME: u32 = 0x31CF_52F9;
/// `D3D12_RESOURCE_STATE_RENDER_TARGET`.
pub const RENDER_TARGET: u32 = 4;
const ENTRY: usize = 0xB0;

/// A superfície do HUD de um quadro, recém-desenhada.
#[derive(Debug, Clone, Copy)]
pub struct Surface {
    /// `ID3D12GraphicsCommandList*` aberta, logo depois do HUD.
    pub commands: *mut c_void,
    /// `ID3D12Resource*`, em [`RENDER_TARGET`]: cor já multiplicada pelo alfa. Se mudar o estado, devolva-o.
    pub resource: *mut c_void,
    pub size: [u16; 2],
    pub layer: u8,
    /// 0 = a tela de sempre. 1 e 2 = só o HUD do olho esquerdo, e depois só o do direito: ver [`set_split`].
    pub eye: u8,
}

/// Chamado na thread de desenho do jogo: não aloque nem espere. Verdadeiro = fiquei com ele, o jogo não deve mostrá-lo.
pub type Listener = fn(&Surface) -> bool;

type Pass = extern "system-unwind" fn(usize, *const u8, usize, usize) -> usize;
type Viewport = extern "system-unwind" fn(*const Area);
type Lookup = extern "system-unwind" fn(*const u8, *mut u32, *const u32, u8) -> *mut u32;
type Transition = extern "system-unwind" fn(*mut u8, u32, u32, u32);
type Barrier = extern "system" fn(*mut c_void, u32, *const c_void);
type Clear = extern "system" fn(*mut c_void, usize, *const [f32; 4], u32, *const c_void);

/// Uma parte da superfície, como o jogo a passa ao desenho: canto, tamanho, e a profundidade.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
struct Area {
    at: [u32; 2],
    size: [u32; 2],
    depth: [f32; 2],
}

/// O passe que esta thread desenha agora.
#[derive(Clone, Copy)]
struct Drawing {
    work: *const u8,
    /// O último olho começado, e o tamanho da tela.
    eye: u8,
    screen: [u32; 2],
}

thread_local! {
    static DRAWING: Cell<Option<Drawing>> = const { Cell::new(None) };
}

/// Formato de uma versão do jogo.
pub struct Apart {
    /// Desenha a interface: `(contexto, trabalho)`.
    pub pass: Code,
    /// `(tabela, saída, nome, índice)`: o número da superfície com esse nome.
    pub lookup: Code,
    /// `(contexto da thread, número, estado, parte)`: pede a troca, que fica na lista de espera do contexto.
    pub transition: Code,
    /// `(parte)`: onde os próximos desenhos caem. Sempre passa por funções do D3D12, então quem chama não conta com nenhum
    /// registrador na volta.
    pub viewport: Code,
    /// Onde está o endereço da tabela de texturas.
    pub textures: u32,
}

pub const LAYOUTS: &[(&str, Apart)] = &[(
    "2.51",
    Apart {
        pass: Code {
            name: "passe da interface",
            rva: 0x359_6330,
            len: 0x866,
            sha256: "4f02dade81b191d7f064dc468c03fed036c8871b35486b81c29cc65a4aca8a29",
        },
        lookup: Code {
            name: "superfície pelo nome",
            rva: 0x35A_C4A0,
            len: 0xF5,
            sha256: "20bd7be4e429adcf0483eb6cc8e80944bc0b274ae38448e5dc4dbd42bc0844d5",
        },
        transition: Code {
            name: "trocar o estado de uma textura",
            rva: 0x390_2590,
            len: 0xCD,
            sha256: "e8a709333d66c423f9fc4f52420b3ec555fb708d4a9c9e898536aead8484a83f",
        },
        viewport: Code {
            name: "parte da superfície a desenhar",
            rva: 0x390_0590,
            len: 0xF5,
            sha256: "a20732d29d2f70841a89b68aaea76addf50f952e8ca3e31465f39c28ca761534",
        },
        textures: 0x4FD_3DB8,
    },
)];

struct Target {
    pass: usize,
    lookup: usize,
    transition: usize,
    viewport: usize,
    textures: usize,
}

static TARGET: OnceLock<Target> = OnceLock::new();
/// O passe e a parte da superfície.
static HOOKS: Mutex<Option<[InlineHook; 2]>> = Mutex::new(None);
static LISTENER: AtomicUsize = AtomicUsize::new(0);
static SPLIT: AtomicBool = AtomicBool::new(false);
/// Superfícies entregues, sem superfície, e falhas.
static COUNT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Entrega a superfície do HUD a cada quadro. Pode levar até 2 s: não chame da thread do jogo.
pub fn listen(listener: Listener) -> Result<(), String> {
    let mut hooks = HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    if hooks.is_none() {
        let base = module_base();
        // Os outros ganchos deste crate podem já estar no lugar: confere só o que este usa.
        let version = layout::version(&ProcessMemory, base)?;
        let (_, a) = LAYOUTS
            .iter()
            .find(|(name, _)| *name == version.name)
            .ok_or("não conheço a superfície do HUD desta versão")?;
        layout::check_codes(
            &ProcessMemory,
            base,
            [&a.pass, &a.lookup, &a.transition, &a.viewport],
        )?;
        let at = |rva: u32| base as usize + rva as usize;
        let hook = |code: &Code, detour: usize| {
            // SAFETY: `check_codes` conferiu cada byte; os desvios têm a mesma assinatura. O passe só é chamado por tabela.
            unsafe { InlineHook::new(at(code.rva), detour) }
                .map_err(|e| format!("não preparei a superfície do HUD: {e}"))
        };
        let new = [
            hook(&a.pass, on_pass as *const () as usize)?,
            hook(&a.viewport, on_viewport as *const () as usize)?,
        ];
        let _ = TARGET.set(Target {
            pass: new[0].trampoline(),
            viewport: new[1].trampoline(),
            lookup: at(a.lookup.rva),
            transition: at(a.transition.rva),
            textures: at(a.textures),
        });
        *hooks = Some(new);
    }
    COUNT.iter().for_each(|c| c.store(0, Relaxed));
    LISTENER.store(listener as usize, SeqCst);
    for h in hooks.iter_mut().flatten() {
        // SAFETY: o desvio já lê o trampolim em `TARGET`, e esta biblioteca nunca é descarregada.
        retry(|| unsafe { h.install() }).map_err(|e| {
            LISTENER.store(0, SeqCst);
            format!("não instalei a superfície do HUD: {e}")
        })?;
    }
    Ok(())
}

/// O HUD volta a ser mostrado pelo jogo. Mesmo com erro, já voltou.
pub fn stop() -> Result<(), String> {
    SPLIT.store(false, SeqCst);
    LISTENER.store(0, SeqCst);
    let mut hooks = HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut result = Ok(());
    for h in hooks.iter_mut().flatten() {
        // SAFETY: o executável do jogo nunca é descarregado.
        if let Err(e) = retry(|| unsafe { h.uninstall() }) {
            result = Err(e.to_string());
        }
    }
    result
}

/// Quando o jogo desenha os dois olhos, em vez de meia tela para cada um: a tela inteira para o esquerdo, que é entregue e
/// limpa, e a tela inteira para o direito. O jogo não mostra nenhum dos dois, então só ligue com lugar para as cópias.
/// Vale do próximo passe em diante.
pub fn set_split(on: bool) {
    SPLIT.store(on, Release);
}

pub(crate) fn split() -> bool {
    SPLIT.load(Acquire)
}

/// O jogo vai desenhar o HUD do olho `eye`. Verdadeiro = na tela inteira.
pub(crate) fn begin_eye(eye: u8, screen: [u32; 2]) -> bool {
    let Some(mut drawing) = DRAWING.get() else {
        return false;
    };
    if eye == 2 && drawing.eye == 1 {
        deliver(drawing.work, 1);
    }
    (drawing.eye, drawing.screen) = (eye, screen);
    DRAWING.set(Some(drawing));
    true
}

extern "system-unwind" fn on_viewport(area: *const Area) {
    let Some(target) = TARGET.get() else { return };
    // SAFETY: o trampolim é a função original.
    let original = unsafe { std::mem::transmute::<usize, Viewport>(target.viewport) };
    if let Some(d) = DRAWING.get().filter(|d| d.eye != 0 && !area.is_null()) {
        // SAFETY: o jogo passa uma parte inteira.
        let asked = unsafe { area.read_unaligned() };
        let [width, height] = d.screen;
        let half = [width / 2, height];
        if asked.size == half && asked.at == [half[0] * u32::from(d.eye - 1), 0] {
            return original(&Area {
                at: [0; 2],
                size: d.screen,
                ..asked
            });
        }
    }
    original(area);
}

pub fn summary() -> String {
    let [given, missing, failed] = [0, 1, 2].map(|i| COUNT[i].load(Relaxed));
    format!("superfície do HUD: {given} entregues, {missing} sem superfície, {failed} falhas")
}

extern "system-unwind" fn on_pass(a: usize, work: *const u8, c: usize, d: usize) -> usize {
    let Some(target) = TARGET.get() else { return 0 };
    // SAFETY: o trampolim é a função original; os dois últimos parâmetros vão junto, por garantia.
    let original = unsafe { std::mem::transmute::<usize, Pass>(target.pass) };
    if split() && eyes_on() && !work.is_null() {
        DRAWING.set(Some(Drawing {
            work,
            eye: 0,
            screen: [0; 2],
        }));
    }
    let result = original(a, work, c, d);
    // Um passe sem os dois olhos (menu) é entregue como sempre.
    deliver(work, DRAWING.take().map_or(0, |d| d.eye));
    result
}

fn deliver(work: *const u8, eye: u8) {
    let Some(target) = TARGET.get() else { return };
    let listener = LISTENER.load(Acquire);
    if listener != 0 && !work.is_null() {
        // SAFETY: só `listen` grava, e sempre um `Listener`; `work` é o que o jogo passou.
        let give = || unsafe {
            give(
                target,
                work,
                eye,
                std::mem::transmute::<usize, Listener>(listener),
            )
        };
        let count = match catch_unwind(AssertUnwindSafe(give)) {
            Ok(Some(())) => 0,
            Ok(None) => 1,
            Err(_) => {
                LISTENER.store(0, SeqCst);
                2
            }
        };
        COUNT[count].fetch_add(1, Relaxed);
    }
}

/// O contexto de desenho desta thread, que o passe acabou de usar.
fn context() -> *mut u8 {
    let slots: *const *const u8;
    // SAFETY: gs:[0x58] é a tabela de variáveis de thread; a primeira é a do executável, onde o jogo guarda o contexto.
    unsafe {
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) slots, options(nostack, readonly, preserves_flags));
        (*slots).add(0x198).cast::<*mut u8>().read_unaligned()
    }
}

/// # Safety
/// `work` é o trabalho do passe da interface, que acabou de desenhar nesta thread.
unsafe fn give(target: &Target, work: *const u8, eye: u8, listener: Listener) -> Option<()> {
    // SAFETY: contrato; são os mesmos passos do passe, nas mesmas posições.
    unsafe {
        let flags = work.add(0x30).read();
        if flags & 2 == 0 {
            return None;
        }
        let layer = if flags & 1 != 0 {
            0
        } else {
            work.add(0x34).cast::<u32>().read_unaligned()
        };
        let owner = work.add(8).cast::<*const *const u8>().read_unaligned();
        if owner.is_null() || (*owner).is_null() {
            return None;
        }
        let name = (layer << 24) ^ NAME;
        let mut id = 0u32;
        let lookup = std::mem::transmute::<usize, Lookup>(target.lookup);
        lookup(*owner, &mut id, &name, work.add(0x38).read());
        if id == 0 || id > i32::MAX as u32 {
            return None;
        }
        let entry = (target.textures as *const *const u8)
            .read()
            .add((id as usize - 1) * ENTRY);
        let at = |offset: usize| entry.add(offset).cast::<usize>().read_unaligned();
        let resource = at(0x2F1D8) as *mut c_void;
        let nested = at(0x2F218) as *const *const usize;
        let view = if !nested.is_null() && !(*nested).is_null() {
            **nested
        } else {
            at(0x2F1F0)
        };
        let context = context();
        if resource.is_null() || view == 0 || context.is_null() {
            return None;
        }
        let commands = context.add(0x30).cast::<*mut c_void>().read();
        if commands.is_null() {
            return None;
        }
        let table = *commands.cast::<*const usize>();
        std::mem::transmute::<usize, Transition>(target.transition)(
            context,
            id,
            RENDER_TARGET,
            u32::MAX,
        );
        // As trocas pedidas só valem quando a lista de espera é gravada.
        let waiting = context.add(0x534).cast::<u32>();
        if *waiting != 0 {
            let barrier = std::mem::transmute::<usize, Barrier>(*table.add(26));
            barrier(
                commands,
                *waiting,
                context.add(0x528).cast::<*const c_void>().read(),
            );
            *waiting = 0;
        }
        let size = |offset: usize| entry.add(offset).cast::<u16>().read_unaligned();
        let surface = Surface {
            commands,
            resource,
            size: [size(0x2F226), size(0x2F228)],
            layer: layer as u8,
            eye,
        };
        // O desenho de um olho só não serve ao jogo.
        if listener(&surface) || eye != 0 {
            let clear = std::mem::transmute::<usize, Clear>(*table.add(48));
            clear(commands, view, &[0.0; 4], 0, std::ptr::null());
        }
        Some(())
    }
}

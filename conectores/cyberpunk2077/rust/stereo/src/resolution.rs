//! O tamanho da imagem do jogo em VR, e o modo do DLSS dele.
//!
//! Os dois olhos dividem a imagem do jogo: num monitor de 2560 x 1440 sobram 1280 x 1440 para cada um, bem menos do que o
//! headset mostra. A cada quadro o jogo compara a resolução da opção com a aplicada e, se diferem, aplica o vídeo de novo. Aqui a
//! opção é trocada só durante essa conferência. Depois de aplicar, o jogo escolhe na lista dele a opção igual ao tamanho
//! aplicado, e a grava; o nosso não está na lista e viraria o primeiro dela, 1024 x 768, então ali vai o do jogador. A aplicada fica como o jogo a deixou, porque o mundo é desenhado no tamanho dela. A janela passa das
//! bordas do monitor; nada muda no Windows.
//!
//! O modo do DLSS entra na mesma conferência, e do mesmo jeito: a opção do jogador é trocada só enquanto o jogo a compara.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_cyberpunk_rtti::memory::{ProcessMemory, module_base};
use mb_loader::hooks::InlineHook;

use crate::layer::retry;
use crate::layout::{self, Code};

/// `(opções de vídeo)`; o resto dos argumentos só passa adiante.
type Check = extern "system-unwind" fn(*mut u8, usize, usize, usize) -> usize;
/// `(largura, altura, monitor)`.
type Keep = extern "system-unwind" fn(u32, u32, usize, usize) -> usize;

/// Compara as opções com o que está aplicado e, se preciso, chama [`APPLY`].
const CHECK: Code = Code {
    name: "conferir o vídeo",
    rva: 0x34E_13D0,
    len: 0x6E7,
    sha256: "26add60380ee0e2d95e47aa55c0e7d16a4a285c94eadbde45fec23c797806ff1",
};

/// O começo da função, com tudo o que lê a largura e a altura.
const APPLY: Code = Code {
    name: "aplicar o vídeo",
    rva: 0x34E_1D90,
    len: 0x3D7,
    sha256: "22ae34615a4c09324221993c14f8a269de2a412ed7a75df9c2e9c38e7278dc9e",
};

/// O começo da função que escolhe a opção igual ao tamanho aplicado.
const KEEP: Code = Code {
    name: "guardar a resolução",
    rva: 0x5F_1E30,
    len: 0x100,
    sha256: "556714b6556e16aef1162b1c4c41089d4d332fdf1e2defe73ccdecf05e6b8366",
};

/// Campos das opções de vídeo.
const WIDTH: usize = 0x8C;
const HEIGHT: usize = 0x90;
/// O modo do DLSS, e o já aplicado.
const DLSS: usize = 0xD0;
const DLSS_APPLIED: usize = 0x140;
/// Um byte: o Ray Reconstruction. O aplicado fica em 0x13C.
/// A resolução já aplicada.
const APPLIED: [usize; 2] = [0x18, 0x1C];
const WINDOW: usize = 0x98;
/// A tela cheia exclusiva só aceita os modos do monitor.
const EXCLUSIVE: u8 = 2;

/// Largura nos 32 bits altos, altura nos baixos. Zero = a da opção.
static WANTED: AtomicU64 = AtomicU64::new(0);
/// A opção do jogador, no mesmo formato.
static CHOSEN: AtomicU64 = AtomicU64::new(0);
/// Nenhum modo pedido.
const NONE: u32 = u32::MAX;
static DLSS_WANTED: AtomicU32 = AtomicU32::new(NONE);
/// Aplicar de novo, mesmo com o modo igual: o tamanho dele pode ter mudado.
static AGAIN: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_KEEP: AtomicUsize = AtomicUsize::new(0);
static CHANGED: AtomicU32 = AtomicU32::new(0);
static INSTALLED: Mutex<Vec<InlineHook>> = Mutex::new(Vec::new());

/// Pede uma imagem de `width` x `height`. Chame antes de o jogo criar o vídeo: ele só olha ao aplicá-lo.
pub fn ask(width: u32, height: u32) -> Result<(), String> {
    install()?;
    WANTED.store(pack([width, height]), SeqCst);
    Ok(())
}

/// Pede um modo do DLSS, no número que o jogo usa. `None` = o do jogador. Vale no próximo quadro, e a opção dele não muda.
pub fn ask_dlss(mode: Option<u32>) -> Result<(), String> {
    if mode.is_some() {
        install()?;
    }
    DLSS_WANTED.store(mode.unwrap_or(NONE), SeqCst);
    AGAIN.store(true, SeqCst);
    Ok(())
}

fn install() -> Result<(), String> {
    let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    if installed.is_empty() {
        let base = module_base();
        for code in [&CHECK, &APPLY, &KEEP] {
            layout::verify_code(&ProcessMemory, base, code)?;
        }
        // Primeiro o que protege a opção do jogador: sem ele, a imagem não muda de tamanho.
        let hooks = [
            (&KEEP, on_keep as *const () as usize, &ORIGINAL_KEEP),
            (&CHECK, on_check as *const () as usize, &ORIGINAL),
        ];
        let mut ready = Vec::new();
        for (code, ours, original) in hooks {
            let fail =
                |e: &dyn std::fmt::Display| format!("não instalei o gancho \"{}\": {e}", code.name);
            let at = (base + u64::from(code.rva)) as usize;
            // SAFETY: o começo da função foi conferido byte a byte, e o desvio repassa os quatro registradores.
            let hook = unsafe { InlineHook::new(at, ours) }.map_err(|e| fail(&e))?;
            original.store(hook.trampoline(), SeqCst);
            ready.push(hook);
            // SAFETY: o original já aponta para o trampolim, e esta biblioteca nunca é descarregada.
            retry(|| unsafe { ready.last_mut().expect("acabou de entrar").install() })
                .map_err(|e| fail(&e))?;
        }
        *installed = ready;
    }
    Ok(())
}

fn pack([width, height]: [u32; 2]) -> u64 {
    u64::from(width) << 32 | u64::from(height)
}

fn unpack(size: u64) -> [u32; 2] {
    [(size >> 32) as u32, size as u32]
}

extern "system-unwind" fn on_keep(width: u32, height: u32, c: usize, d: usize) -> usize {
    // SAFETY: gravado antes de o gancho existir; é a função original.
    let original = unsafe { std::mem::transmute::<usize, Keep>(ORIGINAL_KEEP.load(Acquire)) };
    let (size, chosen) = (pack([width, height]), CHOSEN.load(Acquire));
    let ours = size == WANTED.load(Acquire) && chosen != 0;
    let [width, height] = unpack(if ours { chosen } else { size });
    original(width, height, c, d)
}

/// Quantas vezes o jogo aplicou outro tamanho, para o log. Mais do que umas poucas é defeito: cada uma refaz a imagem.
pub fn summary() -> String {
    let changed = CHANGED.load(Relaxed);
    format!("resolução: tamanho do headset aplicado {changed} vezes")
}

#[cfg(debug_assertions)]
static OPTIONS: AtomicUsize = AtomicUsize::new(0);

/// As opções de vídeo do jogo, em números de 32 bits a partir do começo. Só para testes.
#[cfg(debug_assertions)]
pub fn options() -> Vec<u32> {
    let at = OPTIONS.load(Acquire) as *const u32;
    if at.is_null() {
        return Vec::new();
    }
    // SAFETY: o jogo guarda as opções até fechar, e a função dele lê até 0x1A4.
    (0..0x1A8 / 4)
        .map(|i| unsafe { at.add(i).read_volatile() })
        .collect()
}

extern "system-unwind" fn on_check(options: *mut u8, b: usize, c: usize, d: usize) -> usize {
    #[cfg(debug_assertions)]
    OPTIONS.store(options as usize, Release);
    // SAFETY: gravado antes de o gancho existir; é a função original.
    let original = unsafe { std::mem::transmute::<usize, Check>(ORIGINAL.load(Acquire)) };
    let mode = DLSS_WANTED.load(Acquire);
    if !options.is_null() && AGAIN.swap(false, AcqRel) {
        // SAFETY: o campo que o jogo compara com a opção. Diferente dela, o jogo aplica e o escreve de novo.
        unsafe {
            options
                .add(DLSS_APPLIED)
                .cast::<u32>()
                .write_unaligned(NONE)
        };
    }
    if options.is_null() || mode == NONE {
        return check_size(original, options, b, c, d);
    }
    // SAFETY: as opções que o jogo passou para a própria função, que lê este mesmo campo.
    unsafe {
        let at = options.add(DLSS).cast::<u32>();
        let chosen = at.read_unaligned();
        at.write_unaligned(mode);
        let out = check_size(original, options, b, c, d);
        // Se o próprio jogo mudou a opção ali dentro, vale a dele.
        if at.read_unaligned() == mode {
            at.write_unaligned(chosen);
        }
        out
    }
}

fn check_size(original: Check, options: *mut u8, b: usize, c: usize, d: usize) -> usize {
    let wanted = WANTED.load(Acquire);
    // SAFETY: as opções que o jogo passou para a própria função, que lê estes mesmos campos.
    if wanted == 0 || options.is_null() || unsafe { options.add(WINDOW).read() } == EXCLUSIVE {
        return original(options, b, c, d);
    }
    let wanted = unpack(wanted);
    // SAFETY: idem.
    unsafe {
        let get = |at: [usize; 2]| at.map(|at| options.add(at).cast::<u32>().read_unaligned());
        let put = |v: [u32; 2]| {
            for (at, v) in [WIDTH, HEIGHT].into_iter().zip(v) {
                options.add(at).cast::<u32>().write_unaligned(v);
            }
        };
        let (chosen, before) = (get([WIDTH, HEIGHT]), get(APPLIED));
        CHOSEN.store(pack(chosen), Release);
        put(wanted);
        let out = original(options, b, c, d);
        // Se o próprio jogo mudou a opção ali dentro, vale a dele.
        if get([WIDTH, HEIGHT]) == wanted {
            put(chosen);
        }
        if get(APPLIED) != before {
            CHANGED.fetch_add(1, Relaxed);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static APPLIES: AtomicU32 = AtomicU32::new(0);

    fn read(options: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(options[at..at + 4].try_into().unwrap())
    }

    /// Como o jogo: só aplica se a opção e o aplicado diferem.
    extern "system-unwind" fn game(options: *mut u8, b: usize, c: usize, d: usize) -> usize {
        assert_eq!((b, c, d), (2, 3, 4));
        // SAFETY: o teste passa um bloco deste tamanho.
        let options = unsafe { std::slice::from_raw_parts_mut(options, 0x100) };
        let size = [read(options, WIDTH), read(options, HEIGHT)];
        if size != APPLIED.map(|at| read(options, at)) {
            for (at, v) in APPLIED.into_iter().zip(size) {
                options[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
            APPLIES.fetch_add(1, SeqCst);
        }
        5
    }

    #[test]
    fn the_size_asked_is_applied_once_and_the_option_stays() {
        ORIGINAL.store(game as *const () as usize, SeqCst);
        let mut options = [0u8; 0x100];
        options[WIDTH..WIDTH + 4].copy_from_slice(&2560u32.to_le_bytes());
        options[HEIGHT..HEIGHT + 4].copy_from_slice(&1440u32.to_le_bytes());
        // Três quadros: o que ficou aplicado, e quantas vezes o jogo aplicou.
        let mut frames = |window: u8| {
            options[WINDOW] = window;
            let before = APPLIES.load(SeqCst);
            for _ in 0..3 {
                assert_eq!(on_check(options.as_mut_ptr(), 2, 3, 4), 5);
                assert_eq!([WIDTH, HEIGHT].map(|at| read(&options, at)), [2560, 1440]);
            }
            (
                APPLIED.map(|at| read(&options, at)),
                APPLIES.load(SeqCst) - before,
            )
        };
        assert_eq!(frames(1), ([2560, 1440], 1));
        WANTED.store(4128 << 32 | 2208, SeqCst);
        assert_eq!(frames(1), ([4128, 2208], 1));
        assert_eq!(frames(EXCLUSIVE), ([2560, 1440], 1));

        // O tamanho a guardar: o nosso vira o do jogador; qualquer outro passa.
        extern "system-unwind" fn keep(w: u32, h: u32, c: usize, d: usize) -> usize {
            assert_eq!((c, d), (3, 4));
            (w * 10_000 + h) as usize
        }
        ORIGINAL_KEEP.store(keep as *const () as usize, SeqCst);
        assert_eq!(on_keep(4128, 2208, 3, 4), 2560_1440);
        assert_eq!(on_keep(1920, 1080, 3, 4), 1920_1080);
        WANTED.store(0, SeqCst);
    }
}

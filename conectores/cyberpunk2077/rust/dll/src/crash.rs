//! Só para testes: quem estava chamando quem na hora de uma falha. O jogo se encerra sozinho, e às vezes não deixa rastro.

use std::ffi::CStr;
use std::fmt::Write as _;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::time::Duration;

use mb_loader::filelog::FileLog;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, SYMBOL_INFO,
    SymFromAddr, SymInitialize,
};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameA, GetModuleHandleExW,
};
use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// O jogo e os drivers resolvem algumas falhas sozinhos: só as primeiras interessam.
const MOST: u32 = 6;
/// Quantas funções dizer, e quantas seguidas da mesma biblioteca.
const CALLS: usize = 60;
const SAME: u32 = 4;

static SEEN: AtomicU32 = AtomicU32::new(0);
/// A falha à espera de quem a escreva: código, endereço e topo da pilha.
static FAULT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static WAITING: AtomicBool = AtomicBool::new(false);

/// Quem escreve é outra thread: a que falhou pode não ter mais pilha.
pub fn watch(log: &FileLog) {
    static ONCE: OnceLock<()> = OnceLock::new();
    let log = log.clone();
    ONCE.get_or_init(|| {
        let work = move || {
            loop {
                std::thread::sleep(Duration::from_millis(5));
                if WAITING.load(Acquire) {
                    let [code, at, stack] = [0, 1, 2].map(|i| FAULT[i].load(Relaxed));
                    log.line(format!("falha {code:#x} em {}:{}", name(at), calls(stack)));
                    WAITING.store(false, Release);
                }
            }
        };
        let made = std::thread::Builder::new()
            .name("modbridge-falhas".into())
            .spawn(work);
        if made.is_ok() {
            // SAFETY: a função fica na DLL, que só sai com o processo.
            unsafe { AddVectoredExceptionHandler(1, Some(on_exception)) };
        }
    });
}

unsafe extern "system" fn on_exception(info: *mut EXCEPTION_POINTERS) -> i32 {
    // SAFETY: o Windows entrega ponteiros válidos durante a chamada.
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &*(*info).ContextRecord) };
    // Memória, instrução, pilha ou monte inválidos; os outros são avisos e exceções de C++.
    let code = record.ExceptionCode as u32;
    let fatal = matches!(
        code,
        0xC000_0005 | 0xC000_001D | 0xC000_0094 | 0xC000_0096 | 0xC000_00FD | 0xC000_0374
    );
    if fatal && SEEN.fetch_add(1, Relaxed) < MOST && !WAITING.load(Acquire) {
        FAULT[0].store(code.into(), Relaxed);
        FAULT[1].store(record.ExceptionAddress as u64, Relaxed);
        FAULT[2].store(context.Rsp, Relaxed);
        WAITING.store(true, Release);
        for _ in 0..300 {
            if !WAITING.load(Acquire) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// O que na pilha parece um endereço de volta.
fn calls(stack: u64) -> String {
    let mut text = String::new();
    let mut found = 0;
    let mut around = MEMORY_BASIC_INFORMATION::default();
    let size = size_of_val(&around);
    // SAFETY: aceita qualquer endereço; escreve em `around`.
    if unsafe { VirtualQuery(stack as *const _, &mut around, size) } == 0 {
        return text;
    }
    // O trecho já usado da pilha vai até o começo dela.
    let end = around.BaseAddress as u64 + around.RegionSize as u64;
    let _ = write!(text, " ({} KB de pilha)", (end - stack) / 1024);
    let (mut last, mut run) = (std::ptr::null_mut(), 0);
    for at in (stack..end).step_by(8) {
        // SAFETY: dentro da pilha da thread, parada no aviso.
        let word = unsafe { (at as *const u64).read_volatile() };
        if let Some(module) = module(word) {
            run = if module == last { run + 1 } else { 0 };
            last = module;
            if run >= SAME {
                continue;
            }
            let _ = write!(text, "\n    {}", name(word));
            found += 1;
            if found == CALLS {
                break;
            }
        }
    }
    text
}

fn module(at: u64) -> Option<HMODULE> {
    let mut module: HMODULE = std::ptr::null_mut();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: aceita qualquer endereço; escreve em `module`.
    let ok = unsafe { GetModuleHandleExW(flags, at as *const u16, &mut module) };
    (ok != 0 && !module.is_null()).then_some(module)
}

/// `biblioteca+distância função`.
fn name(at: u64) -> String {
    #[repr(C)]
    struct Symbol {
        info: SYMBOL_INFO,
        more: [i8; 256],
    }
    static READY: OnceLock<()> = OnceLock::new();
    let Some(module) = module(at) else {
        return format!("{at:#x}");
    };
    // SAFETY: estruturas completas, com o tamanho dito; só a thread das falhas usa a biblioteca de símbolos aqui.
    unsafe {
        let process = GetCurrentProcess();
        READY.get_or_init(|| {
            SymInitialize(process, std::ptr::null(), 1);
        });
        let mut path = [0u8; 260];
        GetModuleFileNameA(module, path.as_mut_ptr(), 259);
        let path = CStr::from_bytes_until_nul(&path).unwrap_or_default();
        let path = path.to_string_lossy();
        let file = path.rsplit('\\').next().unwrap_or_default().to_string();
        let mut symbol: Symbol = std::mem::zeroed();
        symbol.info.SizeOfStruct = size_of::<SYMBOL_INFO>() as u32;
        symbol.info.MaxNameLen = 255;
        let mut past = 0;
        let mut text = format!("{file}+{:#x}", at - module as u64);
        if SymFromAddr(process, at, &mut past, &mut symbol.info) != 0 {
            let name = CStr::from_ptr(symbol.info.Name.as_ptr());
            let _ = write!(text, " {}", name.to_string_lossy());
        }
        text
    }
}

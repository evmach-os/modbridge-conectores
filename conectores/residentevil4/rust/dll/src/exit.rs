//! Nas provas: de onde o jogo pediu para fechar.

use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock};

use mb_loader::filelog::FileLog;
use mb_loader::hooks::InlineHook;
use mb_loader::memory::module_base;
use windows::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{s, w};

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static LOG: OnceLock<FileLog> = OnceLock::new();
static HOOK: Mutex<Option<InlineHook>> = Mutex::new(None);

pub fn watch(log: &FileLog) -> Result<(), String> {
    let _ = LOG.set(log.clone());
    // SAFETY: função do sistema, com esta assinatura; o original é guardado antes da troca.
    unsafe {
        let module = GetModuleHandleW(w!("kernel32.dll")).map_err(|e| e.to_string())?;
        let target = GetProcAddress(module, s!("ExitProcess")).ok_or("sem ExitProcess")?;
        let mut hook = InlineHook::new(target as usize, leave as *const () as usize)
            .map_err(|e| e.to_string())?;
        ORIGINAL.store(hook.trampoline(), Release);
        hook.install().map_err(|e| e.to_string())?;
        *HOOK.lock().unwrap() = Some(hook);
    }
    Ok(())
}

unsafe extern "system" fn leave(code: u32) {
    let mut frames = [std::ptr::null_mut(); 40];
    // SAFETY: espaço nosso; o original tem esta assinatura.
    unsafe {
        let n = RtlCaptureStackBackTrace(0, &mut frames, None);
        if let Some(log) = LOG.get() {
            let base = module_base();
            let from: Vec<String> = frames[..n as usize]
                .iter()
                .map(|f| (*f as u64).wrapping_sub(base))
                .filter(|f| *f < 0x0137_D000)
                .map(|f| format!("{:X}", f + 0x40_0000))
                .collect();
            log.line(format!("o jogo pediu para sair ({code}): {from:?}"));
        }
        std::mem::transmute::<usize, unsafe extern "system" fn(u32)>(ORIGINAL.load(Acquire))(code);
    }
}

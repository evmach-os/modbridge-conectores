//! O jogo começa direto no modo offline, sem tentar entrar nem mostrar o acordo do online.
//!
//! A tela de título tem uma marca para isso, que o próprio jogo liga quando a pessoa escolhe jogar offline ou recusa o acordo. Nós a
//! ligamos assim que a tela nasce. Nenhum acordo é aceito, e as opções e o save da pessoa não mudam.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

use mb_loader::filelog::FileLog;
use mb_loader::hooks::InlineHook;
use mb_loader::memory::{Memory, ProcessMemory, module_base};

/// Quem prepara a tela de título, e como a função começa nesta versão do jogo.
const TITLE: u64 = 0xBD_94A0;
const CODE: [u8; 16] = [
    0x48, 0x8B, 0xC4, 0x55, 0x48, 0x8B, 0xEC, 0x48, 0x81, 0xEC, 0x80, 0x00, 0x00, 0x00, 0x48, 0xC7,
];
/// Na tela de título: começar offline.
const OFFLINE: u64 = 0x184;
/// Quem cuida da rede do jogo, e a marca de que ela pode ser usada. O jogo muda as duas sempre juntas.
const NETWORK: u64 = 0x475_6E48;
const ALLOWED: u64 = 0x0A;

type Prepare = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static DONE: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn prepare(title: usize, a: usize, b: usize, c: usize) -> usize {
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    let answer =
        unsafe { std::mem::transmute::<usize, Prepare>(ORIGINAL.load(Acquire))(title, a, b, c) };
    if let Some(marks) = marks(&ProcessMemory, title as u64, module_base() + NETWORK) {
        let done = marks.map(|(at, value)| ProcessMemory.write(at, &[value]));
        DONE.store(done == [true; 2], Release);
    }
    answer
}

/// Onde escrever, e o quê: o mesmo que o jogo faz quando a pessoa recusa o acordo.
fn marks<M: Memory>(m: &M, title: u64, network: u64) -> Option<[(u64, u8); 2]> {
    Some([(title + OFFLINE, 1), (m.ptr(network)? + ALLOWED, 0)])
}

/// Chame ao abrir, antes da tela de título. Sem isto o jogo pergunta como sempre, e a internet continua fechada do mesmo jeito.
pub fn start(log: &FileLog) {
    let at = module_base() + TITLE;
    if ProcessMemory.array::<16>(at) != Some(CODE) {
        log.line("o jogo vai mostrar o acordo do online: não reconheci a tela de título");
        return;
    }
    // SAFETY: função conferida pelo começo; o desvio tem a mesma assinatura e passa tudo adiante.
    let done = unsafe {
        InlineHook::new(at as usize, prepare as Prepare as usize).and_then(|mut hook| {
            ORIGINAL.store(hook.trampoline(), Release);
            hook.install()?;
            std::mem::forget(hook);
            Ok(())
        })
    };
    match done {
        Ok(()) => log.line("o jogo começa direto no modo offline"),
        Err(e) => log.line(format!("o jogo vai mostrar o acordo do online: {e}")),
    }
}

/// A tela de título já nasceu offline.
#[cfg(debug_assertions)]
pub fn done() -> bool {
    DONE.load(Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn the_title_starts_as_if_the_terms_had_been_refused() {
        let m = Fake::new(0x40);
        // A rede ainda não existe: nada muda.
        assert_eq!(marks(&m, 0x5000, BASE), None);
        m.pointer(BASE, BASE + 0x20);
        let want = [(0x5000 + OFFLINE, 1), (BASE + 0x20 + ALLOWED, 0)];
        assert_eq!(marks(&m, 0x5000, BASE), Some(want));
    }
}

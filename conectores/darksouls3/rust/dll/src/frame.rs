//! Entrar no quadro do jogo, para o que só pode rodar na linha de execução dele ([`mb_loader::frame`]). O gancho fica em quem cria
//! personagens a pedido, que o jogo atualiza a cada quadro com uma partida aberta, mesmo sem foco.

use std::sync::atomic::{AtomicUsize, Ordering::*};

use mb_loader::frame;
use mb_loader::hooks::VtableHook;
use mb_loader::memory::{Memory, ProcessMemory};

/// A função de cada quadro, na tabela da classe.
const UPDATE: usize = 2;

type Update = unsafe extern "system" fn(usize, usize);

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn update(creator: usize, about: usize) {
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    unsafe { std::mem::transmute::<usize, Update>(ORIGINAL.load(Acquire))(creator, about) };
    let _time = crate::spent::FRAME.start();
    if frame::turn() > 0 {
        tracing::error!("erro interno dentro de um quadro do jogo");
    }
}

/// `table` = a tabela de funções de quem cria personagens.
pub fn run<T: Send + 'static>(
    table: u64,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    start(table)?;
    frame::soon(work).ok_or_else(|| "o jogo está parado ou carregando".into())
}

/// Roda `work` em todos os quadros daqui em diante. Só há um.
pub fn each(table: u64, work: fn()) -> Result<(), String> {
    frame::each(work);
    start(table)
}

/// Liga o gancho, uma vez.
fn start(table: u64) -> Result<(), String> {
    if ORIGINAL.load(Acquire) != 0 {
        return Ok(());
    }
    (ProcessMemory.ptr(table)).ok_or("não achei onde entrar no quadro do jogo")?;
    let mut object = std::ptr::with_exposed_provenance_mut::<usize>(table as usize);
    // SAFETY: a tabela é do executável do jogo, que nunca sai da memória, e o desvio tem a assinatura da função desta versão.
    unsafe {
        let mut hook = VtableHook::new((&raw mut object).cast(), UPDATE, update as Update as usize)
            .map_err(|e| e.to_string())?;
        ORIGINAL.store(hook.original(), Release);
        hook.install().map_err(|e| {
            ORIGINAL.store(0, Release);
            e.to_string()
        })?;
        std::mem::forget(hook);
    }
    Ok(())
}

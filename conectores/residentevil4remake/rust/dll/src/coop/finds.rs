//! O item que a pessoa pega pela primeira vez abre uma tela que para o jogo dela. Na sala o dos amigos segue, e ela ficava parada no meio da
//! luta (relato de 02/01/2027). O jogo pergunta a `isNeedFirstGetFlow` se é para abrir, e já responde que não nos Mercenários e para algumas
//! chaves: o item entra no inventário e a marca de descoberto se liga do mesmo jeito. Com alguém na sala, a resposta é sempre essa.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_loader::hooks::InlineHook;
use mb_re_types::db::Db;
use mb_re_types::engine::Object;

const BAG: &str = "chainsaw.InventoryManager";

type Asks = extern "system-unwind" fn(Object, Object, i32) -> bool;

static REAL: AtomicUsize = AtomicUsize::new(0);
static HOOK: Mutex<Option<InlineHook>> = Mutex::new(None);
static TOGETHER: AtomicBool = AtomicBool::new(false);

/// Há um amigo nesta partida? Uma vez por quadro; falso no fim da sala.
pub fn together(yes: bool) {
    TOGETHER.store(yes, Release);
}

extern "system-unwind" fn asks(c: Object, bag: Object, item: i32) -> bool {
    // SAFETY: a original foi guardada antes do gancho, com esta assinatura.
    let real = unsafe { std::mem::transmute::<usize, Asks>(REAL.load(Acquire)) };
    let stops = real(c, bag, item);
    if stops && TOGETHER.load(Acquire) {
        super::tell(&format!("item {item}: novo, e sem parar o jogo"));
        return false;
    }
    stops
}

/// Sem isto, o primeiro de cada item para a pessoa, como no jogo sozinho.
pub fn hook(types: &Db) -> Result<(), String> {
    let mut kept = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.is_some() {
        return Ok(());
    }
    let target = types.address(BAG, "isNeedFirstGetFlow", &[])? as usize;
    // SAFETY: a assinatura é a que o banco diz; o jogo e esta DLL não são descarregados.
    unsafe {
        let mut hook = InlineHook::new(target, asks as Asks as usize).map_err(|e| e.to_string())?;
        REAL.store(hook.trampoline(), Release);
        hook.install().map_err(|e| e.to_string())?;
        *kept = Some(hook);
    }
    Ok(())
}

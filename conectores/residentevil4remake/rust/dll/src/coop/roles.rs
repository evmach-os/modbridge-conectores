//! O inimigo que espera com um papel (o que desce o morro, o que trabalha na horta) só começa e só larga o papel quando alguém entra na área
//! dele (`_RoleActionStartArea`, `_RoleActionEndArea` da ficha). Até lá ele não nota ninguém. O jogo só pergunta pelos jogadores da lista
//! dele, e o corpo de um amigo não está nela: quem hospeda via o inimigo parado no alto enquanto o amigo passava embaixo (sessão de
//! 01/01/2027). Aqui a mesma pergunta é feita também com o lugar de cada amigo: a regra é uma só para todos os papéis.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_loader::hooks::InlineHook;
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::Four;

const SHEET: &str = "chainsaw.EnemySpawnParam";

type Starts = extern "system-unwind" fn(Object, Object, *const Four) -> bool;
type Ends = extern "system-unwind" fn(Object, Object, Object, *const Four) -> bool;

static STARTS: AtomicUsize = AtomicUsize::new(0);
static ENDS: AtomicUsize = AtomicUsize::new(0);
static HOOKS: Mutex<Vec<InlineHook>> = Mutex::new(Vec::new());
/// Onde está cada amigo de pé, no jogo dele.
static FRIENDS: Mutex<Vec<[f32; 3]>> = Mutex::new(Vec::new());
/// As fichas que um amigo já acionou, para o registro dizer cada uma uma vez.
static TOLD: Mutex<Option<HashSet<usize>>> = Mutex::new(None);

/// Uma vez por quadro; vazio no fim da sala.
pub fn friends(all: &[[f32; 3]]) {
    let mut now = FRIENDS.lock().unwrap_or_else(PoisonError::into_inner);
    now.clear();
    now.extend_from_slice(all);
}

/// Algum amigo aciona esta ficha?
fn any(sheet: Object, asks: impl Fn(&Four) -> bool) -> bool {
    // Uma cópia: o jogo não é chamado com a lista presa.
    let all = FRIENDS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let found = all.iter().any(|[x, y, z]| asks(&Four([*x, *y, *z, 0.0])));
    if found {
        let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
        if told.get_or_insert_default().insert(sheet.addr()) {
            super::tell("um amigo entrou na área de um inimigo que esperava: ele age aqui também");
        }
    }
    found
}

extern "system-unwind" fn starts(c: Object, sheet: Object, at: *const Four) -> bool {
    // SAFETY: a original foi guardada antes do gancho, com esta assinatura.
    let real = unsafe { std::mem::transmute::<usize, Starts>(STARTS.load(Acquire)) };
    real(c, sheet, at) || any(sheet, |at| real(c, sheet, at))
}

extern "system-unwind" fn ends(c: Object, sheet: Object, body: Object, at: *const Four) -> bool {
    // SAFETY: a original foi guardada antes do gancho, com esta assinatura.
    let real = unsafe { std::mem::transmute::<usize, Ends>(ENDS.load(Acquire)) };
    real(c, sheet, body, at) || any(sheet, |at| real(c, sheet, body, at))
}

/// Sem isto, o inimigo com um papel só age para quem joga no computador que hospeda.
pub fn hook(types: &Db) -> Result<(), String> {
    let mut hooks = HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    if !hooks.is_empty() {
        return Ok(());
    }
    let all = [
        ("isRoleActionStart", starts as Starts as usize, &STARTS),
        ("isRoleActionEnd", ends as Ends as usize, &ENDS),
    ];
    for (name, ours, real) in all {
        let target = types.address(SHEET, name, &[])? as usize;
        // SAFETY: a assinatura é a que o banco diz; o jogo e esta DLL não são descarregados.
        unsafe {
            let mut hook = InlineHook::new(target, ours).map_err(|e| e.to_string())?;
            real.store(hook.trampoline(), Release);
            hook.install().map_err(|e| e.to_string())?;
            hooks.push(hook);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_friend_in_the_area_counts_as_the_person_here() {
        let inside = |at: &Four| at.0[0] > 10.0;
        friends(&[[1.0, 0.0, 0.0]]);
        assert!(!any(std::ptr::null_mut(), inside));
        friends(&[[1.0, 0.0, 0.0], [11.0, 0.0, 0.0]]);
        assert!(any(std::ptr::null_mut(), inside));
        friends(&[]);
        assert!(!any(std::ptr::null_mut(), inside), "a sala acabou");
    }
}

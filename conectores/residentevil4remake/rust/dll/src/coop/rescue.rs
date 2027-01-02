//! O inimigo que segura um amigo pode levar o chute da pessoa daqui. O botão do chute aparece quando o jogo pergunta a um inimigo por perto se
//! ele está vulnerável (`isEnableFatal`) e a quê (`getAvailableFatalType`): enquanto ele segura um amigo, a resposta é sim, ao chute. Depois
//! é tudo do jogo: o golpe acerta, e quem segura alguém e apanha de outro o solta (`onHitDamageFromGrappleSave`).
//!
//! Vale para os inimigos que têm essa última função, os que o próprio jogo já deixa o parceiro interromper. Um gigante não é um deles.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::virtuals;

const HEAD: &str = "chainsaw.EnemyHeadUpdater";
/// `PlayerDefine.FatalType.RoundKick`: o chute que só bate. O outro pode virar um golpe que prende os dois.
const KICK: i32 = 1;
/// Os dois chutes.
const KICKS: i32 = 3;

type Open = extern "system-unwind" fn(Object, Object, Object) -> bool;
type To = extern "system-unwind" fn(Object, Object) -> i32;

/// As cabeças dos inimigos que seguram um amigo agora.
static HOLDING: Mutex<Option<HashSet<usize>>> = Mutex::new(None);
/// De cada classe trocada, pelo lugar da primeira função na tabela dela, as duas do jogo.
static REAL: Mutex<Option<HashMap<u64, [usize; 2]>>> = Mutex::new(None);
static SLOT: std::sync::OnceLock<i16> = std::sync::OnceLock::new();

pub struct Calls {
    open: i16,
    to: i16,
    /// O que ele faz quando outra pessoa o acerta enquanto segura alguém, e a função de quem não faz nada.
    saved: i16,
    nothing: u64,
}

fn holds(head: Object) -> bool {
    let all = HOLDING.lock().unwrap_or_else(PoisonError::into_inner);
    all.as_ref().is_some_and(|all| all.contains(&head.addr()))
}

fn real(head: Object) -> Option<[usize; 2]> {
    let (at, _) = virtuals::entry(head, *SLOT.get()?)?;
    let all = REAL.lock().unwrap_or_else(PoisonError::into_inner);
    all.as_ref()?.get(&at).copied()
}

extern "system-unwind" fn open(c: Object, head: Object, who: Object) -> bool {
    let own = real(head).is_some_and(|[open, _]| {
        // SAFETY: guardada antes da troca, com esta assinatura.
        let real = unsafe { std::mem::transmute::<usize, Open>(open) };
        real(c, head, who)
    });
    own || holds(head)
}

extern "system-unwind" fn to(c: Object, head: Object) -> i32 {
    let own = real(head).map_or(0, |[_, to]| {
        // SAFETY: guardada antes da troca, com esta assinatura.
        let real = unsafe { std::mem::transmute::<usize, To>(to) };
        real(c, head)
    });
    with_kick(own, holds(head))
}

/// O que já valia continua valendo.
fn with_kick(own: i32, holds: bool) -> i32 {
    if holds && own & KICKS == 0 {
        own | KICK
    } else {
        own
    }
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        let slot = |name: &str| {
            let found = types.slot(HEAD, name);
            found.ok_or_else(|| format!("não achei {name}"))
        };
        Ok(Self {
            open: slot("isEnableFatal")?,
            to: slot("getAvailableFatalType")?,
            saved: slot("onHitDamageFromGrappleSave")?,
            nothing: types.address(HEAD, "onHitDamageFromGrappleSave", &[])?,
        })
    }

    /// Uma vez por quadro: os que seguram um amigo. Devolve os que o soltam se outra pessoa os acertar.
    pub fn set(&self, heads: &[Object]) -> HashSet<usize> {
        let fit = heads.iter().filter(|head| self.prepare(**head));
        let fit: HashSet<_> = fit.map(|head| head.addr()).collect();
        let mut all = HOLDING.lock().unwrap_or_else(PoisonError::into_inner);
        *all = Some(fit.clone());
        fit
    }

    /// Põe as nossas funções na classe deste. Falso = ele não é dos que soltam quem seguram.
    fn prepare(&self, head: Object) -> bool {
        let saved = virtuals::entry(head, self.saved);
        if saved.is_none_or(|(_, does)| does == self.nothing) {
            return false;
        }
        let entries = virtuals::entry(head, self.open).zip(virtuals::entry(head, self.to));
        let Some(((open_at, open_now), (to_at, to_now))) = entries else {
            return false;
        };
        _ = SLOT.set(self.open);
        {
            let mut all = REAL.lock().unwrap_or_else(PoisonError::into_inner);
            let all = all.get_or_insert_default();
            if all.contains_key(&open_at) {
                return true;
            }
            all.insert(open_at, [open_now as usize, to_now as usize]);
        }
        // SAFETY: o banco diz que estes são os números delas, e as nossas têm a mesma assinatura; a DLL nunca é descarregada.
        let done = unsafe {
            virtuals::replace(to_at, to as To as usize)
                .and_then(|()| virtuals::replace(open_at, open as Open as usize))
        };
        if let Err(why) = &done {
            super::tell(&format!("o chute em quem segura um amigo não vale: {why}"));
        }
        done.is_ok()
    }
}

/// Fim da sala: ninguém segura um amigo.
pub fn end() {
    *HOLDING.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_who_holds_a_friend_gains_the_kick() {
        assert_eq!(with_kick(0, false), 0);
        assert_eq!(with_kick(0, true), KICK);
        // De joelhos ou tonto, ou vulnerável à faca: o que o jogo já dava continua.
        assert_eq!(with_kick(2, true), 2);
        assert_eq!(with_kick(4, true), 4 | KICK);
    }
}

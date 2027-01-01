//! A escada que não deixa subir. O jogo a fecha para a pessoa enquanto um inimigo está registrado nela (`CurrentUser`). Quem passa a ser movido
//! por outro jogo no meio da subida para aqui sem terminar, e o registro dele ficaria para sempre. `endUse` é a função com que o próprio jogo
//! encerra um uso: tira o registro e libera os degraus. Só vale para quem já não está nela.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list::array;
use mb_re_types::object::{Kinds, Slot, function, some};

use super::tell;

const LADDER: &str = "chainsaw.GmUprightLadder";
const BASE: &str = "chainsaw.GmLadderBase";
/// `GmUprightLadder.UserType.Enemy`.
const FOE: u32 = 2;
/// Mais longe do que isto do pé da escada, no chão, ele não está nela.
const OFF_M: f32 = 2.0;
/// Por quanto tempo isso tem de durar.
const SURE: Duration = Duration::from_secs(2);

type Is = extern "system-unwind" fn(Object, Object) -> bool;
type End = extern "system-unwind" fn(Object, Object, u32);

pub struct Calls {
    ladder: Kinds<()>,
    user: Slot,
    works: Slot,
    who: Slot,
    shut: Is,
    end: End,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                ladder: Kinds::of(types, [(LADDER.to_string(), ())])?,
                user: Slot::of(types, LADDER, "<CurrentUser>k__BackingField")?,
                works: Slot::of(types, BASE, "_UserWorks")?,
                who: Slot::of(types, "chainsaw.GmLadderBase.UserWork", "User")?,
                shut: function(types, LADDER, "checkBanPlayer", &[])?,
                end: function(types, BASE, "endUse", &[])?,
            })
        }
    }

    pub fn is_one(&self, part: Object) -> bool {
        self.ladder.find(part).is_some()
    }

    fn users(&self, part: Object) -> Vec<u32> {
        let works = self.works.get(part).map(array).unwrap_or_default();
        let works = works.into_iter().filter_map(some);
        works
            .filter_map(|w| ProcessMemory.u32(self.who.at(w)?))
            .collect()
    }
}

/// Onde está um inimigo, e se é outro jogo que o move. `None`: não está no mundo.
pub type Whose = Option<([f32; 3], bool)>;

/// Ele já não está nela, e ninguém daqui vai terminar a subida dele?
fn is_left(ladder: [f32; 3], foe: Whose) -> bool {
    foe.is_none_or(|(at, away)| away && (at[0] - ladder[0]).hypot(at[2] - ladder[2]) > OFF_M)
}

#[derive(Default)]
pub struct Ladders {
    /// Desde quando cada um está registrado sem estar na escada.
    left: HashMap<(u32, u32), Instant>,
    told: HashSet<u32>,
}

impl Ladders {
    /// `all`: as escadas carregadas, com o lugar; `me`: a pessoa daqui, de pé.
    pub fn step(
        &mut self,
        c: Object,
        calls: &Calls,
        all: &[(u32, Object, [f32; 3])],
        me: Option<[f32; 3]>,
        foe: impl Fn(u32) -> Whose,
    ) {
        let now = Instant::now();
        let mut left = HashMap::new();
        for (code, part, at) in all {
            let kind = calls.user.at(*part).and_then(|at| ProcessMemory.u32(at));
            if kind == Some(FOE) {
                for who in calls.users(*part) {
                    if !is_left(*at, foe(who)) {
                        continue;
                    }
                    let since = *self.left.get(&(*code, who)).unwrap_or(&now);
                    left.insert((*code, who), since);
                    if now - since >= SURE {
                        (calls.end)(c, *part, who);
                        left.remove(&(*code, who));
                        tell(&format!(
                            "escada {code}: o inimigo {who:#010x} já não está nela: liberada"
                        ));
                    }
                }
            }
            // O motivo, para o registro: uma vez por escada.
            let near = me.is_some_and(|me| (me[0] - at[0]).hypot(me[2] - at[2]) < OFF_M);
            if near && (calls.shut)(c, *part) && self.told.insert(*code) {
                tell(&format!(
                    "escada {code}: fechada para a pessoa daqui; quem a usa: {kind:?} {:x?}",
                    calls.users(*part)
                ));
            }
        }
        self.left = left;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_who_is_off_the_ladder_and_led_elsewhere_loses_it() {
        let ladder = [20.7, 0.1, -10.6];
        assert!(is_left(ladder, None), "morreu ou saiu do mundo");
        assert!(is_left(ladder, Some(([30.0, 0.0, 0.0], true))));
        assert!(
            !is_left(ladder, Some(([20.9, 3.0, -10.6], true))),
            "no meio dela"
        );
        assert!(
            !is_left(ladder, Some(([30.0, 0.0, 0.0], false))),
            "o jogo daqui cuida dele"
        );
    }
}

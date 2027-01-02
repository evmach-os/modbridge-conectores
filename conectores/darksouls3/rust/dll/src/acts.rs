//! Os golpes de um inimigo que tem o corpo de uma pessoa: um invasor, ou alguém da história que se zangou. Uma criatura golpeia por um número de
//! animação; ele, pelos movimentos de quem joga, que dependem da arma na mão. Por isso cada golpe leva junto a arma, o jeito de segurar e o feitiço.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::{events, person, world};

/// Golpear, rolar, recuar, usar um item, atirar e enfeitiçar. Andar e apanhar são de cada corpo.
const ACTS: [&str; 16] = [
    "W_Attack",
    "W_BackStep",
    "W_ChainShot",
    "W_ChargeShot",
    "W_CircleStep",
    "W_DoubleAttack",
    "W_DrawStanceRight",
    "W_FourWay",
    "W_Item",
    "W_Jump",
    "W_Magic",
    "W_Parry",
    "W_QuickMagic",
    "W_Rolling",
    "W_SpecialAttack",
    "W_SwordArts",
];
/// O mesmo movimento, só da cintura para cima: o jogo pede os dois juntos.
const UPPER: &str = "_Upper";

pub fn is_act(name: &str) -> bool {
    // `W_Attack3000` é golpe de criatura.
    let digits = name.bytes().rev().take_while(u8::is_ascii_digit).count();
    digits < 3 && ACTS.iter().any(|start| name.starts_with(start))
}

/// Um golpe: o número do movimento na lista do corpo, igual em todo computador, se foi pedido também só da cintura para cima, e o que ele tem nas mãos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Act {
    id: u32,
    upper: bool,
    pub held: person::Held,
}

const ID: u32 = 13;

impl Act {
    /// Num número só, o que a sala leva de um golpe.
    fn code(self) -> i32 {
        let person::Held {
            grasp,
            hands: [left, right],
            spell,
        } = self.held;
        let parts = [
            (self.id, 0, ID),
            (self.upper.into(), ID, 1),
            (grasp, ID + 1, 2),
            (left, ID + 3, 2),
            (right, ID + 5, 2),
            (spell, ID + 7, 4),
        ];
        let put = |(v, at, size): (u32, u32, u32)| (v & ((1 << size) - 1)) << at;
        parts.into_iter().map(put).sum::<u32>() as i32
    }

    fn read(code: i32) -> Option<Self> {
        let code = u32::try_from(code).ok()?;
        let get = |at: u32, size: u32| code >> at & ((1 << size) - 1);
        let held = person::Held {
            grasp: get(ID + 1, 2),
            hands: [get(ID + 3, 2), get(ID + 5, 2)],
            spell: get(ID + 7, 4),
        };
        let fine = code >> (ID + 11) == 0 && held.hands.iter().all(|h| *h < 3);
        fine.then_some(Self {
            id: get(0, ID),
            upper: get(ID, 1) == 1,
            held,
        })
    }
}

/// Dos movimentos ouvidos juntos, os que são golpes, na ordem: o número, e se veio também o da cintura para cima.
fn pick(heard: &[(String, i32)]) -> Vec<(u32, bool)> {
    let has = |wanted: &str| heard.iter().any(|(name, _)| name == wanted);
    let whole = |(name, _): &&(String, i32)| !name.strip_suffix(UPPER).is_some_and(has);
    let acts = heard.iter().filter(|(name, _)| is_act(name)).filter(whole);
    acts.filter_map(|(name, id)| {
        let id = u32::try_from(*id).ok().filter(|id| id >> ID == 0)?;
        Some((id, has(&format!("{name}{UPPER}"))))
    })
    .collect()
}

/// O golpe em curso de alguém: qual, desde quando, e se é o mesmo de novo.
struct Now {
    code: i32,
    since: Instant,
    again: bool,
}

static ALL: Mutex<BTreeMap<u32, Now>> = Mutex::new(BTreeMap::new());
/// O corpo leva uns quadros para começar; e nenhum golpe passa disto.
const STARTS: Duration = Duration::from_millis(250);
const MOST: Duration = Duration::from_secs(4);

fn began(handle: u32, code: i32) {
    let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
    let again = all.get(&handle).is_some_and(|a| a.code == code);
    let since = Instant::now();
    all.insert(handle, Now { code, since, again });
}

/// O que se ouviu dele desde a última leitura.
pub fn heard(chr: u64, handle: u32, names: &[(String, i32)]) {
    for (id, upper) in pick(names) {
        let held = person::held(chr).unwrap_or_default();
        began(handle, Act { id, upper, held }.code());
    }
}

/// O golpe dele agora. O mesmo duas vezes seguidas some por uma leitura: sem isto, a sala contaria um só.
pub fn now(handle: u32, doing: i32) -> Option<i32> {
    let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
    let act = all.get_mut(&handle)?;
    let age = act.since.elapsed();
    if age > MOST || age > STARTS && !world::is_act(doing) {
        all.remove(&handle);
        return None;
    }
    (!std::mem::take(&mut act.again)).then_some(act.code)
}

/// A cópia faz o mesmo, com a mesma arma. O número vem de outro computador: só passa o que [`heard`] mandaria.
///
/// # Safety
/// Num quadro do jogo, com o personagem achado agora.
pub unsafe fn repeat(chr: u64, handle: u32, code: i32) -> bool {
    let Some(act) = Act::read(code) else {
        return false;
    };
    let Some(name) = events::name_of(chr, act.id as i32).filter(|n| is_act(n)) else {
        return false;
    };
    // SAFETY: a mesma condição.
    let done = unsafe {
        person::hold(chr, act.held);
        let done = events::fire(chr, &name);
        if act.upper {
            events::fire(chr, &format!("{name}{UPPER}"));
        }
        done
    };
    if done {
        began(handle, code);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_human_foe_repeats_blows_and_not_steps() {
        let acts = ["W_AttackRightLight1", "W_Rolling", "W_ItemDrinkStart"];
        assert!(acts.into_iter().all(is_act));
        let others = ["W_Move", "W_DamageMiddle", "W_Attack3000", "W_Idle"];
        assert!(!others.into_iter().any(is_act));
    }

    #[test]
    fn a_blow_goes_in_one_number_with_what_is_in_the_hands() {
        let held = person::Held {
            grasp: 3,
            hands: [1, 2],
            spell: 5,
        };
        for (id, upper) in [(1085, false), (4196, true)] {
            let act = Act { id, upper, held };
            assert_eq!(Act::read(act.code()), Some(act));
        }
        assert_eq!(Act::read(-1), None);
        assert_eq!(Act::read(i32::MAX), None, "mais do que um golpe diz");
        assert_eq!(Act::read(3 << (ID + 3)), None, "não há quarta arma");
    }

    #[test]
    fn a_pair_is_one_blow() {
        let heard = |all: &[(&str, i32)]| -> Vec<(String, i32)> {
            all.iter().map(|(n, id)| ((*n).into(), *id)).collect()
        };
        let pair = [
            ("W_MagicFireRight_Upper", 9),
            ("W_Move", 1),
            ("W_MagicFireRight", 8),
        ];
        assert_eq!(pick(&heard(&pair)), [(8, true)]);
        assert_eq!(pick(&heard(&pair[..2])), [(9, false)], "atira andando");
        assert_eq!(pick(&heard(&pair[2..])), [(8, false)]);
    }

    #[test]
    fn the_same_blow_again_is_seen_as_another() {
        began(0x77, 1085);
        assert_eq!(now(0x77, 0), Some(1085));
        began(0x77, 1085);
        assert_eq!(now(0x77, 0), None);
        assert_eq!(now(0x77, 0), Some(1085));
        began(0x77, 1086);
        assert_eq!(now(0x77, 0), Some(1086));
    }
}

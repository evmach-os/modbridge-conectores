//! As peças do cenário que guardam um inimigo até alguém o soltar: o armário, o duto, o monte de lixo, o saco pendurado e a porta de
//! emboscada. O jogo já o criou, mas ele fica preso ao movimento da peça, sem lugar no mundo ([`mb_coop::Someone::waits`]).
//!
//! Cada peça tem um passo de espera (`RoutineType`), e é por ele que se sabe se o inimigo já saiu. Para soltá-lo, a peça recebe o que o jogo
//! faz quando é a pessoa daqui que chega: no armário, o toque de alguém (`onContact`) libera a animação e passa ao passo seguinte; no duto e
//! no monte, uma marca da história faz só isso. A animação da peça leva o inimigo até o fim da entrada.

use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Kinds, Slot, function};

type Permit = extern "system-unwind" fn(Object, Object);
type Do = extern "system-unwind" fn(Object, Object);

/// O que solta o inimigo.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Out {
    /// A animação da peça é liberada, e ela passa ao passo 1.
    Moves,
    /// Só passa ao passo 1: a animação começa nele.
    Steps,
    /// A função que o tiro no saco chama.
    Bursts,
    /// Já é das coisas que se dividem ([`super::things`]): aberta num jogo, abre no outro.
    Shared,
}

/// A classe, o campo que diz de quem é, até que passo ele espera, e o que o solta.
const LAIRS: &[(&str, &str, u32, Out)] = &[
    (
        "GmFireGanadoAppearanceLocker",
        "_EnemyContextID",
        0,
        Out::Moves,
    ),
    ("GmDuctEnemySpawn", "_Character", 0, Out::Steps),
    ("GmGarbagePileEnemySpawn", "_Character", 0, Out::Steps),
    ("GmMysteryBagEnemy", "_Character", 1, Out::Bursts),
    ("GmAppearanceDoor", "_EnemyContextID", 2, Out::Shared),
];

/// A última parte da espera do armário: o jogo já pôs o inimigo dentro. `_IsJack`, que parecia dizer isso, é só uma opção da peça.
const SHUT_IN: u32 = 3;

/// Uma classe dessas, com os campos dela.
#[derive(Clone, Copy)]
struct Lair {
    who: Slot,
    routine: Slot,
    /// A parte do passo: recomeça do zero a cada passo novo, e fica logo depois dele.
    part: Option<Slot>,
    /// O passo da classe de cima, no duto e no monte: 0 = ainda junta a peça e o inimigo, 1 = pronta, 2 = acabou.
    base: Option<Slot>,
    motion: Option<Slot>,
    last: u32,
    out: Out,
}

pub struct Calls {
    kinds: Kinds<Lair>,
    permit: Permit,
    burst: Do,
}

/// Como a peça está agora.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Now {
    routine: u32,
    base: Option<u32>,
    /// No armário: ele já está dentro, e a peça parada à espera.
    held: Option<bool>,
}

impl Now {
    fn waits(self, last: u32) -> bool {
        self.routine <= last && self.base.is_none_or(|b| b < 2)
    }

    /// Antes disto a peça se abriria vazia, e ele ficaria preso nela.
    fn is_ready(self, last: u32) -> bool {
        self.waits(last) && self.base.is_none_or(|b| b == 1) && self.held.unwrap_or(true)
    }
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        let one = |&(class, who, last, out): &(&str, &str, u32, Out)| {
            let class = format!("chainsaw.{class}");
            let slot = |field: &str| Slot::of(types, &class, field);
            let part = ["_Rno", "_Rno0"].iter().find_map(|n| slot(n).ok());
            let lair = Lair {
                who: slot(who)?,
                routine: slot("_Routine")?,
                part,
                base: slot("_BaseRoutine").ok(),
                motion: slot("_Motion").ok(),
                last,
                out,
            };
            let lacks = match out {
                Out::Moves => part.is_none() || lair.motion.is_none(),
                Out::Steps => part.is_none() || lair.base.is_none(),
                Out::Bursts | Out::Shared => false,
            };
            if lacks {
                return Err(format!("{class}: falta um campo"));
            }
            Ok((class, lair))
        };
        let all: Result<Vec<_>, String> = LAIRS.iter().map(one).collect();
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                kinds: Kinds::of(types, all?)?,
                permit: function(
                    types,
                    "chainsaw.GimmickUtillity",
                    "permitMotionPlay",
                    &["via.motion.Motion"],
                )?,
                burst: function(
                    types,
                    "chainsaw.GmMysteryBagEnemy",
                    "requestBreakRoutine",
                    &[],
                )?,
            })
        }
    }

    pub fn is_one(&self, part: Object) -> bool {
        self.kinds.find(part).is_some()
    }

    /// O `ContextID` de quem esta peça guarda, se ele ainda espera.
    pub fn waiting(&self, part: Object) -> Option<Object> {
        let lair = self.kinds.find(part)?;
        self.now(&lair, part)?.waits(lair.last).then_some(())?;
        lair.who.get(part)
    }

    fn now(&self, lair: &Lair, part: Object) -> Option<Now> {
        let number = |slot: Slot| ProcessMemory.u32(slot.at(part)?);
        Some(Now {
            routine: number(lair.routine)?,
            base: match lair.base {
                Some(slot) => Some(number(slot)?),
                None => None,
            },
            held: match lair.part.filter(|_| lair.out == Out::Moves) {
                Some(part) => Some(number(part)? == SHUT_IN),
                None => None,
            },
        })
    }

    /// Solta o inimigo. Falso = a peça ainda não está pronta: a sala pede de novo.
    pub fn release(&self, c: Object, part: Object) -> bool {
        self.try_release(c, part).is_some()
    }

    fn try_release(&self, c: Object, part: Object) -> Option<()> {
        let lair = self.kinds.find(part)?;
        self.now(&lair, part)?.is_ready(lair.last).then_some(())?;
        match lair.out {
            Out::Shared => return None,
            Out::Bursts => {
                (self.burst)(c, part);
                return (!self.now(&lair, part)?.waits(lair.last)).then_some(());
            }
            Out::Moves | Out::Steps => {}
        }
        let at = lair.routine.at(part)?;
        // O jogo escreve os dois de uma vez, e por isso eles são vizinhos.
        (lair.part?.at(part)? == at + 4).then_some(())?;
        if lair.out == Out::Moves {
            (self.permit)(c, lair.motion?.get(part)?);
        }
        ProcessMemory.write(at, &1u64.to_le_bytes()).then_some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(routine: u32, base: Option<u32>, held: Option<bool>) -> Now {
        Now {
            routine,
            base,
            held,
        }
    }

    #[test]
    fn he_waits_until_the_piece_moves_and_leaves_only_when_he_is_in_it() {
        // O armário: antes de o inimigo estar preso a ele, abrir o deixaria vazio.
        assert!(now(0, None, Some(false)).waits(0));
        assert!(!now(0, None, Some(false)).is_ready(0));
        assert!(now(0, None, Some(true)).is_ready(0));
        assert!(!now(1, None, Some(true)).waits(0), "abrindo");
        // O duto.
        assert!(now(0, Some(0), None).waits(0));
        assert!(!now(0, Some(0), None).is_ready(0));
        assert!(now(0, Some(1), None).is_ready(0));
        assert!(!now(0, Some(2), None).waits(0), "já saiu noutro save");
        // A porta: até começar a se abrir.
        assert!(now(2, None, None).waits(2) && !now(3, None, None).waits(2));
    }
}

//! O portão grande (`GmBigDoor`). Aberto por alguém, ele conta os quadros desde que uma pessoa deste jogo esteve perto, e no zero se fecha;
//! na sala a contagem é renovada, e ele não chega lá. Na sala, aberto por um, fica aberto para todos ([`mb_coop::doors::Stays`]).

use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Slot, function};

type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type SetNumber = extern "system-unwind" fn(Object, Object, i32);

pub const NAME: &str = "chainsaw.GmBigDoor";

/// Os passos dele (`RoutineType`).
const CLOSED: i32 = 0;
const CLOSE: i32 = 1;
const OPEN: i32 = 2;
/// Quantos quadros ele espera sem ninguém perto. Renovado a cada olhada: sobra mesmo a 240 quadros por segundo.
const WAIT: i32 = 120;

pub struct Calls {
    step: Number,
    set_step: SetNumber,
    locked: Is,
    left: Slot,
    front: Slot,
    opened: Slot,
}

/// Fechando-se já conta como fechado: é assim que o jogo de quem o abriu avisa os outros.
fn is_open(step: i32) -> bool {
    !matches!(step, CLOSED | CLOSE)
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                step: function(types, NAME, "get_Routine", &[])?,
                set_step: function(types, NAME, "set_Routine", &[])?,
                locked: function(types, NAME, "get_IsLocked", &[])?,
                left: Slot::of(types, NAME, "IsAnyOneCloseToDoor")?,
                front: Slot::of(types, NAME, "Front")?,
                opened: Slot::of(types, NAME, "IsOpen")?,
            })
        }
    }

    pub fn is_locked(&self, c: Object, gate: Object) -> bool {
        (self.locked)(c, gate)
    }

    /// Quanto está aberto, na conta das portas comuns: de 0 a 100.
    pub fn value(&self, c: Object, gate: Object) -> f32 {
        f32::from(u8::from(is_open((self.step)(c, gate))) * 100)
    }

    /// Para que lado ele se abre, como número.
    pub fn side(&self, gate: Object) -> i32 {
        let Some(at) = self.front.at(gate) else {
            return 0;
        };
        let mut front = [0u8];
        i32::from(ProcessMemory.read(at, &mut front) && front[0] != 0)
    }

    /// Com o movimento inteiro, para o lado do amigo: o que `openByEmNpc` escreve quando um companheiro o abre. No passo `ForceOpened` ele
    /// pulava aberto enquanto o amigo ainda o empurrava (relato de 02/01/2027). No meio de um movimento, não se mexe nele.
    pub fn open(&self, c: Object, gate: Object, side: i32) {
        if !is_open((self.step)(c, gate)) {
            self.mark(&self.front, gate, side != 0);
            self.mark(&self.opened, gate, true);
            (self.set_step)(c, gate, OPEN);
        }
        self.wait(gate, WAIT);
    }

    pub fn hold(&self, gate: Object) {
        self.wait(gate, WAIT);
    }

    /// Com o movimento do próprio jogo: a contagem sozinha não fecha o que a história abriu (`ForceOpened`).
    pub fn close(&self, c: Object, gate: Object) {
        self.wait(gate, 0);
        if is_open((self.step)(c, gate)) {
            self.mark(&self.opened, gate, false);
            (self.set_step)(c, gate, CLOSE);
        }
    }

    fn mark(&self, field: &Slot, gate: Object, on: bool) {
        let Some(at) = field.at(gate) else { return };
        // SAFETY: um sim ou não de um objeto vivo do jogo, na etapa em que ele deixa mexer no cenário.
        unsafe { std::ptr::with_exposed_provenance_mut::<u8>(at as usize).write(on.into()) };
    }

    fn wait(&self, gate: Object, frames: i32) {
        let Some(at) = self.left.at(gate) else { return };
        let mut now = [0u8; 4];
        if ProcessMemory.read(at, &mut now) {
            // SAFETY: um número de um objeto vivo do jogo, na etapa em que ele deixa mexer no cenário.
            unsafe { std::ptr::with_exposed_provenance_mut::<i32>(at as usize).write(frames) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closing_gate_is_shut_for_the_others() {
        assert_eq!(
            [0, 1, 2, 3, 4].map(is_open),
            [false, false, true, true, true]
        );
    }
}

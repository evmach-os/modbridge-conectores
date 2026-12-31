//! Os pedidos do mercador, os dos papéis azuis. Cada jogo conta os seus, e o amigo que entregasse a víbora deixaria o outro com o pedido
//! aberto e sem víbora para achar. O que se divide é só "está cumprido": o jogo daqui o fecha pelo caminho dele, e cada
//! um busca a própria recompensa.

use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list::objects;
use mb_re_types::object::{Slot, function, some};

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Update = extern "system-unwind" fn(Object, Object, u32, i32);

pub struct Calls {
    manager: GetStatic,
    orders: Get,
    update: Update,
    id: Slot,
    phase: Slot,
    /// O número que o jogo dá a cada pedido, em ordem: na sala, um pedido é o lugar dele aqui.
    all: Vec<u32>,
    phases: Phases,
    /// `QuestResult.Completed`.
    completed: i32,
}

/// Em que pé está um pedido, nos números do jogo.
#[derive(Clone, Copy)]
struct Phases {
    open: u32,
    /// Cumprido, e com a recompensa por buscar ou já buscada.
    done: [u32; 2],
}

impl Phases {
    fn is_done(self, phase: u32) -> bool {
        self.done.contains(&phase)
    }

    /// Um amigo o cumpriu. `Some(true)` = fechar o daqui; `Some(false)` = já está; nada = o jogo ainda não o abriu.
    fn close(self, phase: u32) -> Option<bool> {
        (phase == self.open || self.is_done(phase)).then_some(phase == self.open)
    }
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const ALL: &str = "chainsaw.QuestManager";
        const ORDER: &str = "chainsaw.QuestOrder";
        let value = |of: &str, name: &str| {
            let all = types.constants(of).into_iter();
            let found = all.filter(|(n, _)| n == name).map(|(_, v)| v).next();
            found.ok_or(format!("não achei {of}.{name}"))
        };
        let phase = |name| value("chainsaw.QuestOrder.Phase", name).map(|v| v as u32);
        let mut all: Vec<_> = types.constants("chainsaw.QuestID");
        all.retain(|(name, _)| name != "Invalid");
        all.sort();
        if all.is_empty() {
            return Err("não achei os pedidos".into());
        }
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                manager: function(types, ALL, "get_Instance", &[])?,
                orders: function(types, ALL, "get_Orders", &[])?,
                update: function(
                    types,
                    ALL,
                    "updateQuest",
                    &["chainsaw.QuestID", "chainsaw.QuestResult"],
                )?,
                id: Slot::of(types, ORDER, "<QID>k__BackingField")?,
                phase: Slot::of(types, ORDER, "<CurrPhase>k__BackingField")?,
                all: all.into_iter().map(|(_, id)| id as u32).collect(),
                phases: Phases {
                    open: phase("InProgress")?,
                    done: [phase("Completed")?, phase("QuestEnd")?],
                },
                completed: value("chainsaw.QuestResult", "Completed")? as i32,
            })
        }
    }

    /// O lugar e o pé de cada pedido deste jogo.
    fn read(&self, c: Object) -> Vec<(u32, u32)> {
        let all = some((self.manager)(c)).and_then(|m| some((self.orders)(c, m)));
        let one = |order: Object| {
            let order = some(order)?;
            let id = ProcessMemory.u32(self.id.at(order)?)?;
            let n = self.all.iter().position(|a| *a == id)?;
            Some((n as u32, ProcessMemory.u32(self.phase.at(order)?)?))
        };
        let all = all.map(objects).unwrap_or_default();
        all.into_iter().filter_map(one).collect()
    }

    /// Os que a pessoa daqui já cumpriu.
    pub fn done(&self, c: Object) -> Vec<u32> {
        let all = self.read(c).into_iter();
        let all = all.filter(|(_, phase)| self.phases.is_done(*phase));
        all.map(|(n, _)| n).collect()
    }

    /// Um amigo cumpriu este. Falso = aqui ele ainda não abriu.
    pub fn close(&self, c: Object, n: u32) -> bool {
        let phase = self.read(c).into_iter().find(|(at, _)| *at == n);
        let Some(open) = phase.and_then(|(_, phase)| self.phases.close(phase)) else {
            return false;
        };
        if let (true, Some(m)) = (open, some((self.manager)(c))) {
            super::tell(&format!("pedido do mercador {n}: um amigo o cumpriu"));
            (self.update)(c, m, self.all[n as usize], self.completed);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_closed_once_and_only_when_it_is_open() {
        let phases = Phases {
            open: 3,
            done: [4, 5],
        };
        assert_eq!(phases.close(3), Some(true));
        assert_eq!(phases.close(4), Some(false));
        assert_eq!(phases.close(5), Some(false));
        // Antes de abrir, fechar deixaria o jogo com um pedido cumprido que nunca começou.
        assert_eq!(phases.close(1), None);
        assert!(!phases.is_done(3) && phases.is_done(5));
    }
}

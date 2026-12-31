//! O canhão e a metralhadora fixa são de um só de cada vez ([`mb_coop::busy`]). O jogo já não deixa usar uma peça cujo uso foi pedido
//! (`_RequestedUse`, olhado pela conta do botão das duas): é isso que se liga aqui enquanto o amigo está nela. O inimigo não passa por essa
//! conta: a metralhadora o chama, e a chamada se cancela pela função do próprio jogo. A catapulta fica de fora: só os inimigos a usam.

use std::time::{Duration, Instant};

use mb_coop::busy::{self, Busy, User};
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Kinds, Slot, function};

use super::tell;

/// De quanto em quanto tempo se procuram as peças carregadas.
const LOOK: Duration = Duration::from_secs(1);
/// `GmInstalledMachineGun.UserKind`.
const FOE: u32 = 1;
const PLAYER: u32 = 2;

type Do = extern "system-unwind" fn(Object, Object);

#[derive(Clone, Copy)]
enum Seat {
    Cannon,
    Gun,
}

pub struct Calls {
    seats: Kinds<Seat>,
    asked: Slot,
    cannon: Slot,
    gun: Slot,
    /// A metralhadora desiste do inimigo que chamou.
    dismiss: Do,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const CANNON: &str = "chainsaw.GmCannonV2";
        const GUN: &str = "chainsaw.GmInstalledMachineGun";
        Ok(Self {
            seats: Kinds::of(
                types,
                [(CANNON.into(), Seat::Cannon), (GUN.into(), Seat::Gun)],
            )?,
            asked: Slot::of(types, "chainsaw.GmOMUnitBase", "_RequestedUse")?,
            cannon: Slot::of(types, CANNON, "_User")?,
            gun: Slot::of(types, GUN, "_UserKind")?,
            // SAFETY: a assinatura é a que o banco diz, no formato do motor.
            dismiss: unsafe { function(types, GUN, "requestCancelPullInEnemy", &[])? },
        })
    }

    pub fn is_one(&self, part: Object) -> bool {
        self.seats.find(part).is_some()
    }

    /// Quem daqui está nela.
    fn user(&self, part: Object) -> Option<User> {
        match self.seats.find(part)? {
            Seat::Cannon => self.cannon.get(part).map(|_| User::Me),
            Seat::Gun => match ProcessMemory.u32(self.gun.at(part)?)? {
                PLAYER => Some(User::Me),
                FOE => Some(User::Foe),
                _ => None,
            },
        }
    }

    fn hold(&self, c: Object, part: Object, on: bool) {
        if on && matches!(self.seats.find(part), Some(Seat::Gun)) {
            (self.dismiss)(c, part);
        }
        if let Some(at) = self.asked.at(part).filter(|_| self.is_one(part)) {
            let at = std::ptr::with_exposed_provenance_mut::<u8>(at as usize);
            // SAFETY: um sim ou não de um objeto vivo do jogo, na etapa em que ele deixa mexer no cenário.
            unsafe { at.write(u8::from(on)) };
        }
    }
}

#[derive(Default)]
pub struct Seats {
    near: Vec<(u32, usize)>,
    looked: Option<Instant>,
    busy: Busy,
    used: Vec<(u32, User)>,
}

impl Seats {
    /// Um quadro. `things`: as peças destas que estão carregadas; `friends`: as que os amigos usam.
    pub fn step(
        &mut self,
        c: Object,
        calls: &Calls,
        things: impl FnOnce() -> Vec<(u32, Object)>,
        friends: impl IntoIterator<Item = u32>,
    ) {
        let now = Instant::now();
        // Com uma por perto, em todo quadro: a que saiu do cenário já não é de ninguém, e o lugar dela pode ser de outra coisa.
        if !self.near.is_empty() || self.looked.is_none_or(|at| now - at >= LOOK) {
            self.looked = Some(now);
            let all = things().into_iter();
            self.near = all.map(|(n, part)| (n, part.expose_provenance())).collect();
        }
        let used = self.near.iter();
        let used: Vec<_> = used
            .filter_map(|(n, part)| Some((*n, calls.user(object(*part))?)))
            .collect();
        if used != self.used {
            tell(&format!("peça de um só: {:?} -> {used:?}", self.used));
            self.used = used;
        }
        let (hold, free) = self.busy.step(&self.used, friends);
        for (list, on) in [(hold, true), (free, false)] {
            for (_, part) in self.near.iter().filter(|(n, _)| list.contains(n)) {
                calls.hold(c, object(*part), on);
            }
        }
    }

    pub fn text(&self, hosts: bool) -> Option<String> {
        busy::write(&self.used, hosts)
    }

    pub fn end(&mut self, c: Object, calls: &Calls) {
        let (_, free) = self.busy.step(&[], []);
        for (_, part) in self.near.iter().filter(|(n, _)| free.contains(n)) {
            calls.hold(c, object(*part), false);
        }
        *self = Self::default();
    }
}

fn object(at: usize) -> Object {
    std::ptr::with_exposed_provenance_mut(at)
}

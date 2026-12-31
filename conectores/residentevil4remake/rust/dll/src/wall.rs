//! A parede na frente da arma. O jogo olha para a arma da animação dele e, se ela encosta numa parede, abaixa o braço e não deixa
//! atirar. Em VR a arma está na mão da pessoa, noutro lugar: quem manda é o cano que ela vê.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::*};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Slot, function};
use mb_re_types::virtuals;

/// Quem abaixa o braço perto de uma parede.
const ARMS: &str = "chainsaw.CharacterBuriedArmCorrectorUnit";
const PLAYER: &str = "chainsaw.PlayerBaseContext";

type Is = extern "system-unwind" fn(Object, Object) -> bool;
type SetBool = extern "system-unwind" fn(Object, Object, bool);

/// A pessoa com uma arma na mão (`PlayerBaseContext`). Zero = o jogo decide.
static OURS: AtomicUsize = AtomicUsize::new(0);
static ENABLED: AtomicUsize = AtomicUsize::new(0);
static OWNER: OnceLock<Slot> = OnceLock::new();

extern "system-unwind" fn enabled(context: Object, unit: Object) -> bool {
    let ours = OURS.load(Relaxed);
    let owner = || OWNER.get()?.get(unit);
    if ours != 0 && owner().is_some_and(|o| o.addr() == ours) {
        return false;
    }
    // SAFETY: gravado antes de esta função entrar na tabela, com o que estava nela.
    let original = unsafe { std::mem::transmute::<usize, Is>(ENABLED.load(Acquire)) };
    original(context, unit)
}

pub struct Wall {
    record: u64,
    slot: i16,
    owner: Slot,
    blocked: SetBool,
}

impl Wall {
    pub fn find(types: &Db) -> Result<Self, String> {
        let arms = types.find(ARMS).ok_or("não achei o braço na parede")?;
        let mut methods = types.methods(arms).into_iter();
        let enable = methods.find(|m| m.name == "get_Enable" && m.slot >= 0);
        Ok(Self {
            record: types.record(arms),
            slot: enable.ok_or("não achei quem liga o braço na parede")?.slot,
            owner: Slot::of(types, ARMS, "<PlayerContext>k__BackingField")?,
            // SAFETY: a assinatura é a que o banco diz.
            blocked: unsafe { function(types, PLAYER, "set_IsGunWallHit", &["System.Boolean"])? },
        })
    }

    /// Uma vez por quadro, com a arma na mão da pessoa: `wall` = há uma parede entre a mão e a boca do cano.
    pub fn step(&self, context: Object, player: Object, wall: bool) {
        if ENABLED.load(Relaxed) == 0
            && let Some((at, original)) = virtuals::entry_of(self.record, self.slot)
        {
            _ = OWNER.set(self.owner);
            ENABLED.store(original as usize, Release);
            // SAFETY: o banco diz que este é o número dela, e a nossa tem a mesma assinatura; a DLL nunca é descarregada.
            _ = unsafe { virtuals::replace(at, enabled as Is as usize) };
        }
        OURS.store(player.addr(), Relaxed);
        (self.blocked)(context, player, wall);
    }

    pub fn rest(&self) {
        OURS.store(0, Relaxed);
    }
}

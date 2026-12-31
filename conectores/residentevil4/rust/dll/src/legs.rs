//! As pernas de quem mira andando. O jogo põe todos os ossos na pose de mirar parado; logo depois, e antes de ele montar as matrizes,
//! somamos os passos ([`mb_third_person::legs`]) nos ossos de baixo. O tronco, os braços e a arma seguem os dele.

use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_loader::memory::{Memory, ProcessMemory};
use mb_third_person::legs::{Legs, Pose, Stride};

use crate::game;
use crate::places::bones;

/// As medidas são milímetros.
const STRIDE: Stride = Stride {
    length: 1400.0,
    swing: 0.45,
    knee: 0.8,
};

static POSE: AtomicUsize = AtomicUsize::new(0);
static NOW: Mutex<Now> = Mutex::new(Now {
    legs: Legs::new(),
    pose: None,
    player: 0,
    kept: [None; COUNT],
});

/// Quadril, e coxa, joelho e pé de cada lado.
const COUNT: usize = 7;

struct Now {
    legs: Legs,
    pose: Option<Pose>,
    player: u64,
    /// O giro que o jogo tinha deixado em cada osso, e o que pusemos: um osso que ele não move não acumula o nosso.
    kept: [Option<([f32; 3], [f32; 3])>; COUNT],
}

fn now() -> std::sync::MutexGuard<'static, Now> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

/// O desvio e onde guardar a função do jogo.
pub fn hook() -> (usize, &'static AtomicUsize) {
    (posed as *const () as usize, &POSE)
}

/// O passo deste quadro, `[direita, frente]`, e o maior possível.
pub fn plan(step: [f32; 2], full: f32, dt: f32) {
    let mut now = now();
    now.pose = now.legs.walk(step, full, &STRIDE, dt);
}

unsafe extern "C" fn posed(model: u32, motion: u32, extra: i32) {
    // SAFETY: o original tem esta assinatura, e os argumentos são os do jogo.
    unsafe {
        type Posed = unsafe extern "C" fn(u32, u32, i32);
        std::mem::transmute::<usize, Posed>(POSE.load(Acquire))(model, motion, extra);
    }
    let player = u64::from(model);
    if game::player() != Some(player) {
        return;
    }
    // O corpo, ou uma camada da mira que cobre o corpo todo.
    let motion = u64::from(motion);
    let layer = ProcessMemory.u32(player + bones::LAYER).map(u64::from);
    let partial = || {
        ProcessMemory
            .u32(motion + bones::FLAGS)
            .is_none_or(|f| f & bones::PARTIAL != 0)
    };
    if motion == player + bones::BODY || (layer == Some(motion) && !partial()) {
        now().apply(player);
    }
}

impl Now {
    fn apply(&mut self, player: u64) {
        if self.player != player {
            self.player = player;
            self.kept = [None; COUNT];
        }
        if self.pose.is_none() && self.kept.iter().all(Option::is_none) {
            return;
        }
        let Some(bones) = lower(player) else { return };
        let pose = self.pose.unwrap_or_default();
        let add = [
            [0.0, pose.hips, 0.0],
            [pose.thigh[0], 0.0, 0.0],
            [pose.knee[0], 0.0, 0.0],
            [pose.ankle[0], 0.0, 0.0],
            [pose.thigh[1], 0.0, 0.0],
            [pose.knee[1], 0.0, 0.0],
            [pose.ankle[1], 0.0, 0.0],
        ];
        for ((bone, add), kept) in bones.into_iter().zip(add).zip(&mut self.kept) {
            let at = bone + bones::TURN;
            let Some(found) = game::three(at) else {
                continue;
            };
            let own = match *kept {
                Some((own, ours)) if ours == found => own,
                _ => found,
            };
            let ours: [f32; 3] = std::array::from_fn(|i| own[i] + add[i]);
            game::write(at, &ours);
            *kept = self.pose.map(|_| (own, ours));
        }
    }
}

/// Os ossos de baixo, na ordem de [`Now::apply`]; sem valor, este corpo não é o de Leon.
fn lower(player: u64) -> Option<[u64; COUNT]> {
    let mut all = [0u64; bones::LAST + 1];
    let mut next = player + bones::NEXT;
    for bone in &mut all {
        *bone = u64::from(ProcessMemory.u32(next).filter(|b| *b >= 0x1_0000)?);
        next = *bone + bones::NEXT;
    }
    let knee = game::three(all[bones::LEGS[0] + 1] + bones::PLACE)?;
    let [left, right] = bones::LEGS;
    (knee[1] < -300.0).then(|| {
        [
            bones::HIPS,
            left,
            left + 1,
            left + 2,
            right,
            right + 1,
            right + 2,
        ]
        .map(|i| all[i])
    })
}

//! A granada sai da mão com a força do arremesso. O jogo a joga sempre com a mesma velocidade, do meio da animação; aqui ela parte da
//! mão da pessoa, com a velocidade que a mão tinha. O resto (quicar, explodir, o dano) continua do jogo.

use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Four, Slot};
use mb_re_types::virtuals;
use mb_vr::math::Vec3;
use mb_vr_hands::throw::launch;

const SHELL: &str = "chainsaw.GrenadeShell";
const THROWER: &str = "chainsaw.ThrowingGrenadeGenerator";
/// O jogo solta a granada no meio da animação de arremesso, um pouco depois de a mão se abrir.
const WAIT: Duration = Duration::from_millis(2500);
/// Sem granada até aqui, o jogo não vai soltá-la: a pressa acaba.
const HURRIES: Duration = Duration::from_millis(800);
/// A velocidade que o jogo dá. Fora disto, o campo não é o que se pensa, e nada é trocado.
const SANE: std::ops::Range<f32> = 1.0..80.0;

type Setup = extern "system-unwind" fn(Object, Object);
type Fire = extern "system-unwind" fn(Object, Object, *const Four, *const Four) -> usize;

/// O arremesso que a mão acabou de fazer.
#[derive(Debug, Clone, Copy)]
struct Going {
    at: Instant,
    from: Vec3,
    speed: Vec3,
}

static GOING: Mutex<Option<Going>> = Mutex::new(None);
static SETUP: AtomicUsize = AtomicUsize::new(0);
static FIRE: AtomicUsize = AtomicUsize::new(0);
static MOVES: OnceLock<Slot> = OnceLock::new();
#[cfg(debug_assertions)]
static OLD: OnceLock<Slot> = OnceLock::new();

/// Só para as provas: a granada no ar, seguida até parar.
#[cfg(debug_assertions)]
static FLYING: Mutex<Option<(usize, Slot, Instant)>> = Mutex::new(None);

#[cfg(debug_assertions)]
fn follow() {
    let mut flying = FLYING.lock().unwrap_or_else(PoisonError::into_inner);
    let Some((shell, slot, since)) = *flying else {
        return;
    };
    if since.elapsed() > Duration::from_secs(4) {
        *flying = None;
        return;
    }
    let shell: Object = std::ptr::with_exposed_provenance_mut(shell);
    let read = |i: u64| {
        ProcessMemory
            .u32(slot.at(shell)? + 4 * i)
            .map(f32::from_bits)
    };
    if let (Some(x), Some(y), Some(z)) = (read(0), read(1), read(2)) {
        let t = since.elapsed().as_secs_f32();
        crate::carry::note(format!("no ar {t:.3} {x:.3} {y:.3} {z:.3}"));
    }
}

/// A mão se abriu em `from`, no mundo, indo a `speed` (m/s).
pub fn thrown(from: Vec3, speed: Vec3) {
    let going = Going {
        at: Instant::now(),
        from,
        speed: launch(speed),
    };
    *GOING.lock().unwrap_or_else(PoisonError::into_inner) = Some(going);
}

/// A mão já se abriu e a granada ainda não saiu? Enquanto isso, a animação do arremesso corre depressa.
pub fn is_waiting() -> bool {
    going().is_some_and(|g| g.at.elapsed() < HURRIES)
}

fn going() -> Option<Going> {
    let going = *GOING.lock().unwrap_or_else(PoisonError::into_inner);
    going.filter(|g| g.at.elapsed() < WAIT && g.from.is_finite() && g.speed.is_finite())
}

extern "system-unwind" fn fire(
    context: Object,
    thrower: Object,
    at: *const Four,
    turn: *const Four,
) -> usize {
    // SAFETY: gravado antes de esta função entrar na tabela, com o que estava nela.
    let original = unsafe { std::mem::transmute::<usize, Fire>(FIRE.load(Acquire)) };
    let hand = going().map(|g| Four([g.from.x, g.from.y, g.from.z, 0.0]));
    #[cfg(debug_assertions)]
    if !at.is_null() {
        // SAFETY: o vetor que o jogo passou.
        let was = unsafe { (*at).0 };
        crate::carry::note(format!("granada: do jogo {was:?}; da mão {:?}", going()));
    }
    original(context, thrower, hand.as_ref().map_or(at, |h| h), turn)
}

extern "system-unwind" fn setup(context: Object, shell: Object) {
    // SAFETY: a mesma de cima.
    let original = unsafe { std::mem::transmute::<usize, Setup>(SETUP.load(Acquire)) };
    original(context, shell);
    // A cópia da granada de um amigo não gasta o arremesso da mão daqui.
    if crate::coop::shells::is_others(shell) {
        return;
    }
    let Some((going, at)) = going().zip(MOVES.get().and_then(|m| m.at(shell))) else {
        return;
    };
    // Um arremesso, uma granada.
    *GOING.lock().unwrap_or_else(PoisonError::into_inner) = None;
    let read = |i: u64| ProcessMemory.u32(at + 4 * i).map(f32::from_bits);
    let (Some(x), Some(y), Some(z)) = (read(0), read(1), read(2)) else {
        return;
    };
    let usual = Vec3::new(x, y, z).length();
    #[cfg(debug_assertions)]
    crate::carry::note(format!(
        "granada solta {} ms depois da mão; o jogo daria {usual:.1} m/s, a mão deu {:?}",
        going.at.elapsed().as_millis(),
        going.speed
    ));
    if !SANE.contains(&usual) {
        return;
    }
    #[cfg(debug_assertions)]
    if let Some(slot) = OLD.get()
        // SAFETY: o objeto está vivo: o jogo acabou de passá-lo.
        && unsafe { mb_re_types::object::keep(shell) }
    {
        let shell = shell.expose_provenance();
        *FLYING.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((shell, *slot, Instant::now()));
    }
    let v = going.speed;
    let place: *mut [f32; 3] = std::ptr::with_exposed_provenance_mut(at as usize);
    // SAFETY: o campo da velocidade deste objeto, que o jogo acabou de escrever nesta mesma chamada.
    unsafe { place.write([v.x, v.y, v.z]) };
}

pub struct Grenade {
    /// O registro de cada classe e o número da função na tabela dela.
    shell: (u64, i16),
    thrower: (u64, i16),
}

impl Grenade {
    pub fn find(types: &Db) -> Result<Self, String> {
        let of = |class: &str, name: &str| {
            let found = types
                .find(class)
                .ok_or_else(|| format!("não achei {class}"))?;
            let mut methods = types.methods(found).into_iter();
            let method = methods.find(|m| m.name == name && m.slot >= 0);
            let slot = method
                .ok_or_else(|| format!("não achei {class}.{name}"))?
                .slot;
            Ok::<_, String>((types.record(found), slot))
        };
        _ = MOVES.set(Slot::of(types, SHELL, "_CurrentMoveVec")?);
        #[cfg(debug_assertions)]
        {
            _ = OLD.set(Slot::of(types, SHELL, "_OldPosition")?);
        }
        Ok(Self {
            shell: of(SHELL, "setupThrowingParam")?,
            thrower: of(THROWER, "requestFire")?,
        })
    }

    /// Uma vez por quadro: as tabelas só existem depois da primeira granada na mão.
    pub fn step(&self) {
        #[cfg(debug_assertions)]
        follow();
        for (at, before, new) in [
            (self.shell, &SETUP, setup as Setup as usize),
            (self.thrower, &FIRE, fire as Fire as usize),
        ] {
            if before.load(Relaxed) != 0 {
                continue;
            }
            let Some((place, original)) = virtuals::entry_of(at.0, at.1) else {
                continue;
            };
            before.store(original as usize, Release);
            // SAFETY: o banco diz que este é o número dela, e a nossa tem a mesma assinatura; a DLL nunca é descarregada.
            if unsafe { virtuals::replace(place, new) }.is_err() {
                before.store(0, Release);
            }
        }
    }
}

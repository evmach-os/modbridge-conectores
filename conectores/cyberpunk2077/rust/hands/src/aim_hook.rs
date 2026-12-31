//! A troca do raio do disparo: um ponteiro na tabela virtual dele. Nenhum código do jogo muda.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_cyberpunk_rtti::memory::{ProcessMemory, module_base};
use mb_loader::hooks::VtableHook;
use mb_vr::hands::{HANDS, WORLD};
use mb_vr::math::{Pose, Vec3};
use mb_vr::{Hand, InputState};

use crate::act;
use crate::aim::{Shot, from_hand, steady};
use crate::layout::{self, BOARD, Layout, SHOOT_SLOT};

type Shoot = extern "system-unwind" fn(*mut u8, *mut u8, *mut u8) -> u8;

static ENABLED: AtomicBool = AtomicBool::new(false);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static INSTALLED: Mutex<Option<(u64, VtableHook)>> = Mutex::new(None);

static SHOTS: AtomicU32 = AtomicU32::new(0);
/// Quantos ms depois do aperto saiu o último tiro.
static AFTER: AtomicU64 = AtomicU64::new(0);
static TURNED: AtomicU32 = AtomicU32::new(0);
static PANICS: AtomicU32 = AtomicU32::new(0);
/// Quanto a mão virou o último tiro, em graus.
static ANGLE: AtomicU32 = AtomicU32::new(0);

/// As últimas direções que escrevemos: o mesmo disparo pode passar duas vezes, e só gira uma.
static WRITTEN: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// O tiro passa a sair pela mão direita. Em erro nada muda no jogo. Repetir não faz mal.
pub fn turn_on() -> Result<(), String> {
    if ENABLED.load(SeqCst) {
        return Ok(());
    }
    let base = module_base();
    let layout = layout::verify_aim(&ProcessMemory, base)?;
    // SAFETY: `verify_aim` conferiu a função e a tabela no executável do processo, que nunca é descarregado.
    unsafe { install(base, layout) }
}

/// Desliga e devolve a tabela original. Mesmo com erro, o tiro já é o do jogo.
pub fn turn_off() -> Result<(), String> {
    ENABLED.store(false, SeqCst);
    let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    let Some((_, hook)) = installed.as_mut() else {
        return Ok(());
    };
    // SAFETY: a tabela é do executável do jogo.
    unsafe { hook.uninstall() }
        .map_err(|e| format!("o tiro voltou ao normal, mas a troca ficou no lugar: {e}"))
}

/// Contagem desde a última vez que ligou, para o log.
pub fn summary() -> String {
    format!(
        "mira: {} tiros do jogador, {} pela mão (o último virou {:.1}°), {} falhas, último aperto a {} ms do tiro",
        SHOTS.load(Relaxed),
        TURNED.load(Relaxed),
        f32::from_bits(ANGLE.load(Relaxed)),
        PANICS.load(Relaxed),
        AFTER.load(Relaxed)
    )
}

/// # Safety
/// `layout` descreve a tabela e a função que existem em `base` até o processo acabar.
#[doc(hidden)]
pub unsafe fn install(base: u64, layout: &'static Layout) -> Result<(), String> {
    let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    let failed = |e| format!("não liguei a mira pela mão: {e}");
    if installed.as_ref().is_none_or(|(b, _)| *b != base) {
        let mut table = (base + u64::from(layout.vt_ray)) as usize;
        // SAFETY: contrato desta função; `table` faz o papel de um objeto com essa tabela.
        let hook = unsafe {
            VtableHook::new(
                (&raw mut table).cast(),
                SHOOT_SLOT / 8,
                shoot as *const () as usize,
            )
        };
        *installed = Some((base, hook.map_err(failed)?));
    }
    let (_, hook) = installed.as_mut().expect("preparado acima");
    ORIGINAL.store(hook.original(), SeqCst);
    for counter in [&SHOTS, &TURNED, &PANICS, &ANGLE] {
        counter.store(0, Relaxed);
    }
    // SAFETY: contrato desta função; `ORIGINAL` já está gravado.
    unsafe { hook.install() }.map_err(failed)?;
    ENABLED.store(true, SeqCst);
    Ok(())
}

extern "system-unwind" fn shoot(ray: *mut u8, effect: *mut u8, out: *mut u8) -> u8 {
    if ENABLED.load(Acquire) && catch_unwind(AssertUnwindSafe(|| turn(effect))).is_err() {
        PANICS.fetch_add(1, Relaxed);
        ENABLED.store(false, SeqCst);
    }
    // SAFETY: gravado antes da troca; é a função original, com a mesma assinatura.
    let original = unsafe { std::mem::transmute::<usize, Shoot>(ORIGINAL.load(Relaxed)) };
    original(ray, effect, out)
}

/// Escreve no quadro do disparo a posição e a direção da mão. Roda em várias threads do jogo ao mesmo tempo, uma por
/// chumbinho, cada uma com o seu quadro.
fn turn(effect: *mut u8) {
    let (Some(view), Some(input)) = (WORLD.read(), HANDS.read()) else {
        return;
    };
    let Some(aim) = aim_of(&input) else {
        return;
    };
    // SAFETY: a função original, conferida byte a byte, lê este mesmo quadro logo em seguida.
    let shot = unsafe { Shot::find(effect.add(BOARD).cast::<*mut u8>().read()) };
    let Some(shot) = shot else { return };
    SHOTS.fetch_add(1, Relaxed);
    AFTER.store(crate::act::pulled_ago().unwrap_or(0), Relaxed);
    let raw = shot.read();
    if WRITTEN.iter().any(|w| w.load(Relaxed) == key(raw.forward)) {
        return;
    }
    let hand = view.place(aim, &crate::axes());
    if let Some(new) = from_hand(raw, &view, hand) {
        shot.write(new);
        WRITTEN[NEXT.fetch_add(1, Relaxed) % WRITTEN.len()].store(key(new.forward), Relaxed);
        TURNED.fetch_add(1, Relaxed);
        let cos = (raw.forward.x * new.forward.x
            + raw.forward.y * new.forward.y
            + raw.forward.z * new.forward.z)
            / raw.forward.length();
        ANGLE.store(cos.clamp(-1.0, 1.0).acos().to_degrees().to_bits(), Relaxed);
    }
}

fn key(v: Vec3) -> u64 {
    (u64::from(v.x.to_bits()) << 32 | u64::from(v.y.to_bits()))
        ^ u64::from(v.z.to_bits()).rotate_left(16)
}

/// De onde e para onde o próximo tiro sai, no espaço do headset: a mesma conta do disparo, com as mãos de agora. No mundo do
/// jogo é `WORLD.read()?.place(aim, &axes())`, com a frente em +Y.
pub fn aim() -> Option<Pose> {
    aim_of(&HANDS.read()?)
}

/// Para onde a arma aponta, no espaço do headset: a mão dela ou, se a outra a firma, as duas.
pub(crate) fn aim_of(input: &InputState) -> Option<Pose> {
    let (armed, free) = if act::fit().left_handed {
        (Hand::Left, Hand::Right)
    } else {
        (Hand::Right, Hand::Left)
    };
    let (armed, free) = (input.hand(armed), input.hand(free));
    let mut aim = armed.aim?;
    if act::supported()
        && let Some((a, b)) = armed.grip.zip(free.grip)
    {
        aim = steady(aim, a.pose.position, b.pose.position);
    }
    Some(aim)
}

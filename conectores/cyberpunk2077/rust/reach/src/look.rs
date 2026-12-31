//! O raio do olhar do jogador, que escolhe com o que ele interage, virado para o alvo da mão.
//!
//! O jogo pede a câmera e monta o raio logo em seguida. O gancho fica entre as duas coisas: só a direção muda, e só a do
//! jogador. Tudo o que vem depois (distância, paredes, aviso na tela, botão) continua sendo do jogo.

use std::arch::naked_asm;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_rtti::memory::{Memory, ProcessMemory, module_base};
use mb_loader::hooks::InlineHook;
use mb_vr::math::{Quat, Vec3};

use crate::layout;

/// Um alvo mais velho que isto não vale mais: a parte que escolhe parou.
const FRESH_NS: u64 = 150_000_000;
const RETRY: Duration = Duration::from_secs(2);

static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static HOOK: Mutex<Option<InlineHook>> = Mutex::new(None);
/// O alvo: 3 números, o jogador dono do olhar e até quando vale. O jogo monta o raio na mesma thread que escolhe o alvo ou
/// logo depois dela; um valor misturado só apontaria errado num quadro, e a sequência evita até isso.
static SEQUENCE: AtomicU32 = AtomicU32::new(0);
static POINT: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
static OWNER: AtomicU64 = AtomicU64::new(0);
static UNTIL: AtomicU64 = AtomicU64::new(0);
static RAYS: AtomicU32 = AtomicU32::new(0);
static TURNED: AtomicU32 = AtomicU32::new(0);

fn now_ns() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_nanos() as u64 + 1
}

/// O olhar do jogador (endereço do objeto) vai para `point`. Repita a cada quadro; parar de chamar devolve o olhar.
pub fn aim(player: u64, point: Vec3) {
    SEQUENCE.fetch_add(1, AcqRel);
    for (slot, v) in POINT.iter().zip([point.x, point.y, point.z]) {
        slot.store(v.to_bits(), Relaxed);
    }
    OWNER.store(player, Relaxed);
    UNTIL.store(now_ns() + FRESH_NS, Relaxed);
    SEQUENCE.fetch_add(1, Release);
}

/// Devolve o olhar agora.
pub fn clear() {
    UNTIL.store(0, Relaxed);
}

fn wanted(owner: u64) -> Option<Vec3> {
    if UNTIL.load(Relaxed) <= now_ns() {
        return None;
    }
    let before = SEQUENCE.load(Acquire);
    let [x, y, z] = [0, 1, 2].map(|i| f32::from_bits(POINT[i].load(Relaxed)));
    let same = OWNER.load(Relaxed) == owner;
    std::sync::atomic::fence(Acquire);
    let stable = before.is_multiple_of(2) && SEQUENCE.load(Relaxed) == before;
    (same && stable).then(|| Vec3::new(x, y, z))
}

pub fn summary() -> String {
    format!(
        "olhar: {} raios do jogo, {} virados para a mão",
        RAYS.load(Relaxed),
        TURNED.load(Relaxed)
    )
}

/// Instala o gancho. Repetir não faz mal; em erro nada muda. Sem [`aim`], o olhar é o do jogo.
pub fn turn_on() -> Result<(), String> {
    let base = module_base();
    let layout = layout::verify(&ProcessMemory, base)?;
    // SAFETY: `verify` conferiu o trecho inteiro em volta deste ponto.
    unsafe { install((base + u64::from(layout.look_site)) as usize) }
}

/// Tira o gancho.
pub fn turn_off() -> Result<(), String> {
    clear();
    let mut hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(h) = hook.as_mut() else {
        return Ok(());
    };
    // SAFETY: esta biblioteca nunca é descarregada, então quem estiver no desvio termina em paz.
    unsafe { h.uninstall() }
        .map_err(|e| format!("o olhar voltou ao do jogo, mas o gancho ficou: {e}"))
}

/// # Safety
/// `site` é a instrução logo depois da chamada que escreve a câmera em `[rbp-0x70]`, com o dono do olhar em `rsi` e a pilha
/// alinhada, num módulo que nunca é descarregado.
#[doc(hidden)]
pub unsafe fn install(site: usize) -> Result<(), String> {
    let mut hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    let failed = |e| format!("não liguei o olhar pela mão: {e}");
    if hook.is_none() {
        // SAFETY: contrato desta função; `after_camera` preserva tudo o que o trecho usa.
        let new = unsafe { InlineHook::new(site, after_camera as *const () as usize) };
        let new = new.map_err(failed)?;
        TRAMPOLINE.store(new.trampoline(), SeqCst);
        *hook = Some(new);
    }
    let h = hook.as_mut().expect("preparado acima");
    if h.is_installed() {
        return Ok(());
    }
    let start = Instant::now();
    loop {
        // SAFETY: o trampolim já está guardado.
        match unsafe { h.install() } {
            Ok(()) => return Ok(()),
            Err(e) if start.elapsed() > RETRY => return Err(failed(e)),
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// Entre a câmera e o raio. Logo depois de uma chamada só o `rax` e os registradores que nós preservamos podem importar.
#[unsafe(naked)]
unsafe extern "system" fn after_camera() {
    naked_asm!(
        "push rax",
        "sub rsp, 0x28",
        "mov rcx, rsi",
        "lea rdx, [rbp-0x70]",
        "call {turn}",
        "add rsp, 0x28",
        "pop rax",
        "jmp qword ptr [rip + {trampoline}]",
        turn = sym turn,
        trampoline = sym TRAMPOLINE,
    )
}

/// `user`: o dono do olhar (+0x10 = o objeto). `camera`: posição (4 números) e rotação.
extern "system" fn turn(user: u64, camera: *mut [f32; 8]) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        RAYS.fetch_add(1, Relaxed);
        let Some(point) = ProcessMemory.ptr(user + 0x10).and_then(wanted) else {
            return;
        };
        // SAFETY: a câmera que o jogo acabou de escrever na pilha dele.
        let camera = unsafe { &mut *camera };
        if let Some(q) = toward(camera, point) {
            camera[4..].copy_from_slice(&q);
            TURNED.fetch_add(1, Relaxed);
        }
    }));
}

/// A rotação da câmera com a frente (+Y) virada para `point`, pelo caminho mais curto.
fn toward(camera: &[f32; 8], point: Vec3) -> Option<[f32; 4]> {
    let [x, y, z, _, qx, qy, qz, qw] = *camera;
    let q = Quat::new(qx, qy, qz, qw);
    let size = qx * qx + qy * qy + qz * qz + qw * qw;
    let d = point - Vec3::new(x, y, z);
    let distance = d.length();
    if !(0.5..1.5).contains(&size) || !(0.05..50.0).contains(&distance) {
        return None;
    }
    let from = q.normalized().rotate(Vec3::new(0.0, 1.0, 0.0));
    let to = d * (1.0 / distance);
    let dot = from.x * to.x + from.y * to.y + from.z * to.z;
    // Atrás da cabeça não: a mão ali não quer usar o que está na frente dos olhos.
    if dot < -0.5 {
        return None;
    }
    let arc = Quat::new(
        from.y * to.z - from.z * to.y,
        from.z * to.x - from.x * to.z,
        from.x * to.y - from.y * to.x,
        1.0 + dot,
    )
    .normalized();
    let r = (arc * q).normalized();
    Some([r.x, r.y, r.z, r.w])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vira_para_o_ponto() {
        let camera = [1.0, 2.0, 3.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        for point in [
            Vec3::new(1.5, 3.0, 2.0),
            Vec3::new(1.0, 5.0, 3.0),
            Vec3::new(3.0, 2.0, 3.0),
        ] {
            let [x, y, z, w] = toward(&camera, point).unwrap();
            let f = Quat::new(x, y, z, w).rotate(Vec3::new(0.0, 1.0, 0.0));
            let d = point - Vec3::new(1.0, 2.0, 3.0);
            let want = d * (1.0 / d.length());
            assert!((f - want).length() < 1e-5, "{f:?} {want:?}");
        }
        assert_eq!(toward(&camera, Vec3::new(1.0, -3.0, 3.0)), None, "atrás");
        assert_eq!(toward(&camera, Vec3::new(1.0, 2.0, 3.0)), None, "em cima");
        assert_eq!(toward(&camera, Vec3::new(f32::NAN, 2.0, 3.0)), None);
        assert_eq!(toward(&[0.0; 8], Vec3::new(1.0, 2.0, 3.0)), None);
    }

    #[test]
    fn o_alvo_e_so_do_dono_e_vence() {
        aim(7, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(wanted(7), Some(Vec3::new(1.0, 2.0, 3.0)));
        assert_eq!(wanted(8), None);
        clear();
        assert_eq!(wanted(7), None);
    }
}

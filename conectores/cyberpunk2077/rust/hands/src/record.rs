//! Só nas compilações de teste: grava a pose do jogador quadro a quadro, a do jogo e a nossa, para as contas do corpo serem
//! feitas sobre poses de verdade. A memória é reservada antes: no quadro só se copia.
//!
//! O arquivo: `u32` ossos; por osso `u64` nome, `i32` pai e 12 `f32` da pose de repouso; e, por quadro, [`HEAD`] `f32` (ms,
//! lugar, câmera, mira, cabeça e corpo) e as duas poses, 12 `f32` por osso.

use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use mb_vr::hands::WorldView;
use mb_vr::math::{Pose, Quat};

use crate::act;
use mb_vr_hands::limb::Bone;

/// ms, lugar; câmera, mira e cabeça; o corpo; o rumo dos gestos.
const HEAD: usize = 2 + 7 + 4 + 7 + 4 + 1;
const EACH: usize = 12;

static ON: AtomicBool = AtomicBool::new(false);
static TAPE: Mutex<Option<Tape>> = Mutex::new(None);

struct Tape {
    /// Quadros que ainda cabem.
    left: usize,
    /// Grava um a cada tantos.
    every: usize,
    seen: usize,
    start: Instant,
    names: Vec<u64>,
    out: Vec<u8>,
    /// A pose cujo quadro está pela metade.
    open: Option<usize>,
}

/// Começa a gravar `frames` quadros, no máximo 2.000, um a cada `every`.
pub fn start(frames: usize, every: usize) {
    let frames = frames.min(2000);
    let bones = 256;
    let size = bones * 2 * EACH * 4 + HEAD * 4;
    *TAPE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Tape {
        left: frames,
        every: every.max(1),
        seen: 0,
        start: Instant::now(),
        names: Vec::with_capacity(bones),
        out: Vec::with_capacity(size * (frames + 1)),
        open: None,
    });
    ON.store(true, Release);
}

/// O que foi gravado, e os nomes dos ossos. Para a gravação.
pub fn take() -> Option<(Vec<u8>, Vec<u64>)> {
    ON.store(false, Release);
    let tape = TAPE.lock().unwrap_or_else(PoisonError::into_inner).take()?;
    Some((tape.out, tape.names))
}

fn put(out: &mut Vec<u8>, values: &[f32]) {
    for v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

fn pose(out: &mut Vec<u8>, bones: &[Bone]) {
    for b in bones {
        put(out, &b.position);
        put(out, &b.rotation);
        put(out, &b.scale);
    }
}

fn place(out: &mut Vec<u8>, p: Pose) {
    let (a, q) = (p.position, p.rotation);
    put(out, &[a.x, a.y, a.z, q.x, q.y, q.z, q.w]);
}

/// A pose do jogo, antes de nós.
pub(crate) fn before(
    bones: &[Bone],
    names: &[u64],
    parents: &[i16],
    rest: &[Bone],
    view: &WorldView,
    turn: Quat,
) {
    if !ON.load(Acquire) {
        return;
    }
    let mut tape = TAPE.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(tape) = tape.as_mut().filter(|t| t.left > 0) else {
        return;
    };
    if tape.names.is_empty() {
        if names.len() > tape.names.capacity() || rest.len() != names.len() {
            return;
        }
        tape.names.extend_from_slice(names);
        tape.out
            .extend_from_slice(&(names.len() as u32).to_le_bytes());
        for ((name, parent), rest) in names.iter().zip(parents).zip(rest) {
            tape.out.extend_from_slice(&name.to_le_bytes());
            tape.out
                .extend_from_slice(&i32::from(*parent).to_le_bytes());
            pose(&mut tape.out, std::slice::from_ref(rest));
        }
    }
    // Outro esqueleto do jogador: um arquivo tem um só.
    if tape.names != names {
        return;
    }
    tape.seen += 1;
    if !tape.seen.is_multiple_of(tape.every) {
        return;
    }
    tape.left -= 1;
    let out = &mut tape.out;
    let ms = tape.start.elapsed().as_secs_f32() * 1000.0;
    put(out, &[ms, f32::from(act::spot() as u8)]);
    place(out, view.camera);
    let q = view.aim;
    put(out, &[q.x, q.y, q.z, q.w]);
    place(out, view.head);
    put(out, &[turn.x, turn.y, turn.z, turn.w, act::yaw()]);
    pose(out, bones);
    tape.open = Some(bones.as_ptr().expose_provenance());
}

/// A mesma pose, como vai para o jogo. `bones` só é lido se for a do quadro aberto por [`before`].
///
/// # Safety
/// Se for a mesma pose passada a [`before`] nesta chamada do gancho, ela continua viva.
pub(crate) unsafe fn after(bones: *const Bone) {
    if !ON.load(Acquire) {
        return;
    }
    let mut tape = TAPE.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(tape) = tape.as_mut() else { return };
    if tape
        .open
        .take_if(|open| *open == bones.expose_provenance())
        .is_some()
    {
        // SAFETY: contrato desta função; a quantidade é a dos nomes, conferida em `before`.
        let bones = unsafe { std::slice::from_raw_parts(bones, tape.names.len()) };
        pose(&mut tape.out, bones);
    }
}

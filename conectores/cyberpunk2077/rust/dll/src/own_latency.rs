//! A baixa latência do mod (`mb-latency`) no lugar do Reflex do Cyberpunk. O jogo chama o dele no começo de cada quadro: é ali que a nossa espera.

use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_framegen::reflex;
use mb_latency::service::{self, Place};
use mb_vr_d3d12::config::Latency;

static IN_VR: AtomicBool = AtomicBool::new(false);
/// No headset e no monitor.
static CHOICE: Mutex<[Latency; 2]> = Mutex::new([Latency::On, Latency::Game]);

/// O que o arquivo pede para o VR.
pub fn configure(choice: Latency) {
    CHOICE.lock().unwrap_or_else(PoisonError::into_inner)[0] = choice;
    follow();
}

/// E para o monitor, sem VR.
pub fn on_monitor(choice: Latency) {
    CHOICE.lock().unwrap_or_else(PoisonError::into_inner)[1] = choice;
    follow();
}

/// O VR ligou ou desligou.
pub fn in_vr(on: bool) {
    IN_VR.store(on, Release);
    follow();
}

fn follow() {
    // Presa até o fim: as duas trocas são uma só.
    let choice = CHOICE.lock().unwrap_or_else(PoisonError::into_inner);
    let [vr, monitor] = *choice;
    let now = if IN_VR.load(Acquire) { vr } else { monitor };
    match now.ours() {
        Some(mode) => {
            service::choose(Some((mode, Place::Game)));
            reflex::replace(Some(|| {
                service::begin();
            }));
        }
        None => {
            // A nossa sai do driver antes de o do jogo voltar.
            service::choose(None);
            reflex::replace(None);
        }
    }
}

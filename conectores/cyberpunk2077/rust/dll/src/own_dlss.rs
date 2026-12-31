//! O DLSS do mod (`mb-dlss`) no lugar do do Cyberpunk. O jogo já entrega ao Streamline tudo o que
//! o nosso precisa: aqui só se liga um ao outro.

use std::sync::atomic::{AtomicBool, Ordering::*};

use mb_cyberpunk_stereo::depth;
use mb_dlss::service;
use mb_framegen::per_eye::{self, whole};
use mb_vr_d3d12::Log;

static ON: AtomicBool = AtomicBool::new(false);

/// Repetir não faz mal. Enquanto o nosso não está pronto, vale o do jogo.
pub fn turn(on: bool, log: &Log) -> Result<(), String> {
    if ON.load(Acquire) == on {
        return Ok(());
    }
    if on {
        per_eye::observe()?;
        let game = std::env::current_exe().map_err(|e| e.to_string())?;
        let log = log.clone();
        let folders = game.parent().map(Into::into).into_iter().collect();
        service::configure(folders, move |text| log.line(text));
        depth::intercept(Some((per_eye::note_tags, per_eye::evaluate)));
        whole::hand_to(Some(service::draw));
    } else {
        whole::hand_to(None);
        depth::intercept(None);
    }
    ON.store(on, Release);
    Ok(())
}

//! O tamanho da imagem do jogo: o do olho do headset enquanto a pessoa está no mundo em 3D, e o da pessoa no resto. As opções do
//! jogo não mudam: só a janela, que ele acompanha sozinho.

use std::sync::atomic::{AtomicBool, Ordering::*};
use std::time::{Duration, Instant};

use mb_loader::filelog::FileLog;
use mb_vr_d3d12::config::EYE_SIZE;
use mb_vr_d3d12::{fit, screen};

/// A pessoa quer a resolução do headset (`stereo.resolution`).
pub static SHARP: AtomicBool = AtomicBool::new(true);
/// O mundo está sendo desenhado em volta da cabeça: um olho e depois o outro, ou uma imagem só para os dois.
static WORLD: AtomicBool = AtomicBool::new(false);

/// De quanto em quanto tempo olhar.
const STEP: Duration = Duration::from_millis(20);

/// Avisa, a cada quadro, se ele é do mundo em 3D.
pub fn world(on: bool) {
    WORLD.store(on, Relaxed);
}

/// Quem mexe na janela não pode ser a thread do desenho, que ela espera.
pub fn start(log: &FileLog) -> Result<(), String> {
    let log = log.clone();
    let work = move || {
        let mut now = None;
        loop {
            std::thread::sleep(STEP);
            let eye = || screen::headset_eye().unwrap_or(EYE_SIZE.into());
            let wanted = (WORLD.load(Relaxed) && SHARP.load(Relaxed)).then(eye);
            if wanted == now {
                continue;
            }
            now = wanted;
            let begun = Instant::now();
            let done = wanted.map_or_else(fit::give_back, fit::fit);
            let took = begun.elapsed().as_millis();
            log.line(match (done, wanted) {
                (Err(e), _) => format!("tamanho da imagem: {e}"),
                (_, Some((w, h))) => format!("cada olho em {w}x{h}, em {took} ms"),
                (_, None) => format!("a imagem voltou ao tamanho do jogo, em {took} ms"),
            });
        }
    };
    let thread = std::thread::Builder::new().name("modbridge-tamanho".into());
    thread.spawn(work).map(drop).map_err(|e| e.to_string())
}

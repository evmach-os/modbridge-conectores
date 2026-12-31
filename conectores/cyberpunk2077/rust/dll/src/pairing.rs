//! O que há guardado do quadro que o jogo está mostrando. Quem decide se a imagem serve é o [`Parts`].

use mb_vr::head::FOLLOWING;
use mb_vr_d3d12::whole::{Found, Parts};

use crate::{buffers, hud_layer};

static PARTS: Parts = Parts::new();

/// Roda no `Present`: sem espera.
pub fn whole() -> bool {
    #[cfg(debug_assertions)]
    stall("mostrar");
    let number = mb_framegen::presenting_frame().unwrap_or(0);
    let found = || {
        let camera = mb_framegen::presenting_camera()
            .is_some_and(|c| mb_cyberpunk_camera::read_of(c.forward, c.up).is_some());
        let [depth, motion] = buffers::has(number);
        Found {
            camera,
            depth,
            motion,
            hud: hud_layer::has(number),
        }
    };
    PARTS.whole(number, (!FOLLOWING.stopped()).then(found))
}

/// Só para testes: quantas vezes faltou cada parte.
#[cfg(debug_assertions)]
pub fn summary() -> String {
    PARTS.summary()
}

/// Só para testes: a próxima passagem por `place` demora `ms`.
#[cfg(debug_assertions)]
static STALL: std::sync::Mutex<(String, u64)> = std::sync::Mutex::new((String::new(), 0));

#[cfg(debug_assertions)]
pub fn set_stall(place: &str, ms: u64) {
    *STALL.lock().unwrap_or_else(|e| e.into_inner()) = (place.into(), ms.min(1500));
}

#[cfg(debug_assertions)]
pub fn stall(place: &str) {
    let ms = {
        let mut wanted = STALL.lock().unwrap_or_else(|e| e.into_inner());
        if wanted.0 != place {
            return;
        }
        std::mem::take(&mut *wanted).1
    };
    std::thread::sleep(std::time::Duration::from_millis(ms));
}

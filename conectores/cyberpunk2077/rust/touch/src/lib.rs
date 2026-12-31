//! # mb-cyberpunk-touch
//!
//! Tocar as telas do mundo do Cyberpunk 2077 com o dedo: máquinas de venda, computadores, elevadores, teclados e painéis.
//!
//! ```text
//!  telas por perto ─► [ink: os botões desenhados nela]
//!  ponta do dedo ───► [pick: onde o dedo está na tela] ─► [finger: apertou? arrastou?] ─► [press: a ação do próprio botão]
//! ```
//!
//! A mão só diz qual botão foi tocado. Preço, senha, permissão, som e animação continuam sendo do jogo.
//!
//! - [`mb_vr_hands::touch`]: do dedo no mundo ao ponto na tela; apertar, soltar e arrastar. Serve a qualquer jogo;
//! - `pick`: a função do jogo que diz que ponto da tela um raio acerta;
//! - `ink`: os botões e as listas de uma tela;
//! - `press`: a ação de cada tipo de botão;
//! - [`world`]: a ligação com o jogo, quadro a quadro;
//! - [`layout`]: endereços e a conferência do código antes de ligar.
//!
//! O caminho foi achado com o código MIT de `dariulone/cyberpunk-vr-port` e conferido no executável; as notas estão em
//! `conectores/cyberpunk2077/docs/rtti-notes.md`, §15. Código próprio, sem RED4ext, redscript nem Cyber Engine Tweaks.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

#[cfg(all(windows, target_arch = "x86_64"))]
mod ink;
pub mod layout;
#[cfg(all(windows, target_arch = "x86_64"))]
mod pick;
#[cfg(all(windows, target_arch = "x86_64"))]
mod press;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod world;

pub use mb_vr_hands::touch::tip::Index;

static TOUCHING: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

static AHEAD: AtomicU32 = AtomicU32::new(0);

/// Ajuste do usuário, de -0,1 a 0,1 m: quanto a ponta do dedo fica além da calculada. Vale na hora.
pub fn set_finger_ahead(meters: f32) {
    let sane = if meters.is_finite() {
        meters.clamp(-0.1, 0.1)
    } else {
        0.0
    };
    AHEAD.store(sane.to_bits(), Relaxed);
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
fn finger_ahead() -> f32 {
    f32::from_bits(AHEAD.load(Relaxed))
}

type Source = fn() -> [Option<Index>; 2];
static SOURCE: Mutex<Option<Source>> = Mutex::new(None);

/// Quem sabe onde estão os indicadores (esquerdo, direito) desenhados no jogo. É chamado a cada quadro, na thread do jogo.
/// `None` numa mão, ou sem fonte nenhuma, usa a estimativa a partir do controle.
pub fn set_index(source: Source) {
    *SOURCE.lock().unwrap_or_else(PoisonError::into_inner) = Some(source);
}

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
fn index() -> [Option<Index>; 2] {
    let source = *SOURCE.lock().unwrap_or_else(PoisonError::into_inner);
    source.map_or([None; 2], |f| f())
}

/// Que dedos (esquerdo, direito) estão numa tela agora. O lateral e o gatilho dessa mão não devem fazer outra coisa.
///
/// Falso ao desligar. Sem trava: pode ser chamada de qualquer thread.
pub fn touching() -> [bool; 2] {
    [0, 1].map(|i| TOUCHING[i].load(Relaxed))
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn set_touching(hands: [bool; 2]) {
    for (to, on) in TOUCHING.iter().zip(hands) {
        to.store(on, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fonte_do_indicador() {
        use mb_vr::math::Vec3;
        assert_eq!(super::index(), [None; 2]);
        super::set_index(|| {
            let at = Vec3::new(1.0, 2.0, 3.0);
            [None, Some(super::Index { at, straight: true })]
        });
        assert!(super::index()[0].is_none() && super::index()[1].is_some_and(|i| i.straight));
    }

    #[test]
    fn ponta_do_dedo() {
        for (pedido, vale) in [(-0.02, -0.02), (-1.0, -0.1), (5.0, 0.1), (f32::NAN, 0.0)] {
            super::set_finger_ahead(pedido);
            assert_eq!(super::finger_ahead(), vale);
        }
    }
}

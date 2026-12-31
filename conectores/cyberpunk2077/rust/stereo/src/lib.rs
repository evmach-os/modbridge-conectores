//! # mb-cyberpunk-stereo
//!
//! O Cyberpunk 2077 2.51 já sabe desenhar os dois olhos num quadro só: é o modo do monitor Samsung Odyssey 3D. A cena é
//! percorrida uma vez, e cada olho sai numa metade da imagem. Aqui nós fazemos o papel do monitor e damos ao jogo a
//! distância entre os olhos e as lentes do headset.
//!
//! ```text
//!  câmera (com a cabeça) ─► [trava: há monitor 3D?] ─► duas câmeras, ± metade da distância ─► esquerda | direita
//!                                                         └─ cada uma com a lente do seu olho
//! ```
//!
//! - [`prepare`] uma vez, quando a DLL entra, antes de o jogo criar o vídeo. O jogo segue com uma imagem só.
//! - [`turn_on`] e [`turn_off`] a qualquer momento, com o jogo aberto.
//! - [`eyes`]: as contas; [`layout`]: endereços e a conferência do código antes de ligar;
//! - [`effects`]: desliga a vinheta e outros efeitos de tela enquanto o VR está ligado;
//! - [`layer`]: mãos, arma e corpo carregado na câmera do mundo;
//! - [`resolution`]: a imagem do tamanho que o headset pede, e não do monitor;
//! - [`wide`]: a lente que cobre os dois olhos, para o jogo desenhar uma imagem só;
//! - [`depth`]: a profundidade que o jogo entrega ao Streamline, para reconstruir um olho a partir do outro.
//!
//! Achados e provas: `conectores/cyberpunk2077/docs/rtti-notes.md`, §9. O caminho pelo modo do monitor e o que cada função do
//! monitor devolve vêm do estudo de `cyberpunk-vr-port`, (c) 2026 dariulone, MIT; o código aqui é próprio.

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod depth;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod effects;
pub mod eyes;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod hook;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod layer;
pub mod layout;
#[cfg(all(windows, target_arch = "x86_64"))]
mod monitor;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod resolution;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod wide;

pub use eyes::Eyes;
#[cfg(all(windows, target_arch = "x86_64"))]
pub use hook::{drawing_both, pause, prepare, ready, set_eyes, summary, turn_off, turn_on};

//! # mb-cyberpunk-hud
//!
//! Com os dois olhos ligados, o Cyberpunk desenha o HUD uma vez em cada metade da imagem, sempre no mesmo ponto. As lentes
//! do headset são tortas para fora, então o mesmo ponto fica uns 14° mais para o lado em cada olho, e as duas imagens
//! não se juntam. Aqui a câmera plana com que o jogo desenha o HUD ganha a posição certa para cada olho: um painel
//! parado a 2 m, à frente da cabeça.
//!
//! - [`turn_on`] depois de `mb_cyberpunk_stereo::turn_on`, com as mesmas lentes; [`turn_off`] antes do dele;
//! - [`turn_on_single`] e [`set_single`]: o mesmo quando o jogo desenha uma imagem só e a outra é reconstruída;
//! - [`apart`]: o HUD numa superfície à parte, para quem quiser compô-lo;
//! - [`flat`]: as contas; [`layout`]: endereços e a conferência do código antes de ligar.
//!
//! Menus, mapa e telas inteiras não passam por aqui: o jogo os desenha com uma imagem só.
//!
//! Achados e provas: `conectores/cyberpunk2077/docs/rtti-notes.md`, §10. O formato do bloco e a ideia de mover o HUD de cada olho vêm
//! do estudo de `cyberpunk-vr-port`, (c) 2026 dariulone, MIT; o código aqui é próprio.

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod apart;
pub mod flat;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod hook;
pub mod layout;

pub use flat::Map;
#[cfg(all(windows, target_arch = "x86_64"))]
pub use hook::{set_eyes, set_markers, set_single, summary, turn_off, turn_on, turn_on_single};

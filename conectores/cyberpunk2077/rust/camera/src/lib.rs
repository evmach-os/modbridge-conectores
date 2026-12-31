//! # mb-cyberpunk-camera
//!
//! A câmera do Cyberpunk 2077 segue a cabeça do usuário, em 6DoF. Os dois olhos ainda recebem a mesma imagem.
//!
//! ```text
//!  câmeras do jogo ─► pose do jogo (+0x500) ─► [gancho: soma a cabeça] ─► câmera de imagem ─► desenho
//!                          └─► mira, movimento, save: leem daqui, sem mudança
//! ```
//!
//! - [`turn_on`] e [`turn_off`] são a entrada da DLL. Desligado, não há gancho no jogo.
//! - [`layout`]: endereços, formatos e a conferência do código antes de ligar;
//! - [`view`]: a câmera do jogo em bytes.
//!
//! As contas (câmera firme, entrada suave, com que cabeça cada imagem foi feita) são do `mb-vr`, para qualquer jogo.
//!
//! A pose vem do `mb_vr::head::SLOT`. Como a função foi achada: `conectores/cyberpunk2077/docs/rtti-notes.md`, §8.
//! Código próprio, sem RED4ext, redscript nem Cyber Engine Tweaks.

#[cfg(all(windows, target_arch = "x86_64"))]
pub mod hook;
pub mod layout;
pub mod view;

#[cfg(all(windows, target_arch = "x86_64"))]
pub use hook::{
    head_of, made_with, read_of, rest, set_aside, set_riding, summary, turn_off, turn_on,
};

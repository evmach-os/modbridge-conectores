//! # mb-cyberpunk-reach
//!
//! Pegar, usar e tocar as coisas do Cyberpunk 2077 com a mão.
//!
//! ```text
//!  coisas em volta ─► [pick: qual a mão quer] ─► [look: o olhar do jogo vai para ela] ─► aviso e destaque do jogo
//!  lateral apertado ────────────────────────────► botão de usar ───────────────────────► a ação do próprio jogo
//! ```
//!
//! A mão só escolhe. O que dá para fazer, o som, a animação e as regras continuam sendo do jogo, e por isso o mesmo caminho
//! serve para itens, caixas, portas, botões, elevadores, máquinas e pessoas.
//!
//! - [`mb_vr_hands::reach`]: a escolha da coisa e da resposta, que serve a qualquer jogo;
//! - [`look`]: o gancho no olhar do jogador;
//! - [`world`]: a ligação com o jogo, quadro a quadro;
//! - [`layout`]: endereços e a conferência do código antes de ligar.
//!
//! O lugar do gancho foi achado com o código MIT de `dariulone/cyberpunk-vr-port` e conferido no executável; as notas estão em
//! `conectores/cyberpunk2077/docs/rtti-notes.md`, §13. Código próprio, sem RED4ext, redscript nem Cyber Engine Tweaks.

#[cfg(all(windows, target_arch = "x86_64"))]
mod boards;
pub mod layout;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod look;
pub use mb_vr_hands::reach::{pick, talk};
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod world;
#[cfg(all(windows, target_arch = "x86_64"))]
pub use world::near;

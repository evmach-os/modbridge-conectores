//! # mb-cyberpunk-call
//!
//! Executa funções do Cyberpunk 2077 pelo nome, na thread do jogo.
//!
//! ```text
//!  outra thread ─► run(|g| g.call(...)) ─► fila ─► [começo do quadro do jogo] ─► resposta
//! ```
//!
//! - [`tick`]: o gancho no laço do jogo e a fila. Sem [`turn_on`], não há nada trocado no jogo;
//! - [`inside`]: achar objetos e chamar funções. Só existe dentro da thread do jogo;
//! - [`value`]: valores nos tipos do jogo;
//! - [`script`]: a linguagem de uma linha do console de desenvolvimento;
//! - [`layout`]: endereços e a conferência do código antes de ligar.
//!
//! Toda chamada é conferida antes: a função existe naquele objeto, a quantidade e o tipo de cada valor batem. O que não
//! dá para conferir é se o jogo aceita a chamada naquele momento.
//!
//! O formato da chamada foi conferido no executável e com o código MIT de `dariulone/cyberpunk-vr-port`; as notas estão em
//! `conectores/cyberpunk2077/docs/rtti-notes.md`, §12. Código próprio, sem RED4ext, redscript nem Cyber Engine Tweaks.

#![cfg(all(windows, target_arch = "x86_64"))]

pub mod inside;
pub mod layout;
pub mod script;
pub mod tick;
pub mod value;

pub use inside::{Arg, Inside, Reply};
pub use tick::{every_frame, here, run, summary, turn_on};
pub use value::Held;

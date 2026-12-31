//! # mb-cyberpunk-rtti
//!
//! Lê o Cyberpunk 2077 pelo sistema de tipos (RTTI) da própria REDengine 4. **Só leitura**: nada aqui escreve no jogo
//! nem chama código dele. Código próprio, sem RED4ext, redscript nem Cyber Engine Tweaks.
//!
//! - [`version`]: versões conhecidas (SHA-256 → endereços). Fora da lista, nada liga;
//! - [`memory`], [`map`], [`names`], [`rtti`]: a base, sobre uma interface de memória que os testes imitam;
//! - [`game`], [`space`], [`state`]: jogador e NPCs até o `EntityState` do contrato;
//! - [`session`]: a entrada que a DLL chama ([`session::start`]);
//! - [`dump`]: lista de tipos, só em debug;
//! - [`pe`], [`symbols`]: leitura do executável no disco, para o analisador `mb-cyberpunk-rtti-scan`.
//!
//! Como cada endereço foi achado: `conectores/cyberpunk2077/docs/rtti-notes.md`.

#[cfg(debug_assertions)]
pub mod dump;
pub mod game;
pub mod map;
pub use mb_loader::memory;
pub mod names;
pub mod pe;
pub mod rtti;
#[cfg(windows)]
pub mod session;
pub mod space;
pub mod state;
pub mod symbols;
pub mod version;

//! # mb-cyberpunk-act
//!
//! As ações dos scripts no Cyberpunk 2077: criar e comandar personagens e agir com o jogador.
//! Nada é trocado no jogo antes do primeiro pedido de ação; quem só lê não muda nada.

#[cfg(windows)]
mod actions;
pub mod companion;
pub mod crew;
pub mod items;
pub mod order;
#[cfg(windows)]
mod partners;
#[cfg(windows)]
mod player;
#[cfg(windows)]
mod world;

#[cfg(windows)]
pub use actions::Actions;
#[cfg(windows)]
pub use partners::Scripts;

/// O que este crate responde: a DLL o anuncia ao conectar.
pub const CAPABILITIES: &[&str] = &[
    "world.spawn",
    "world.despawn",
    "npc.move_to",
    "npc.follow",
    "npc.look_at",
    "npc.attack",
    "npc.say",
    "companion.spawn",
    "companion.control",
    "player.teleport",
    "player.inventory",
    "player.equip",
];

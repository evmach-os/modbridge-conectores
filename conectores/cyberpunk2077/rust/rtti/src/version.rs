//! Versões do jogo conhecidas. Fora desta lista, nada liga.
//!
//! Os endereços saem do analisador (`mb-cyberpunk-rtti-scan`), que os refaz a cada atualização do jogo.

use sha2::{Digest, Sha256};

/// Endereços (RVA) e tamanhos de uma versão.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameVersion {
    pub name: &'static str,
    /// SHA-256 do executável.
    pub sha256: &'static str,
    /// Data de compilação no cabeçalho PE.
    pub timestamp: u32,
    /// Sistema de tipos: o objeto e o byte que diz se já foi iniciado.
    pub type_system: u32,
    pub type_system_vtable: u32,
    pub type_system_ready: u32,
    pub name_pool: u32,
    /// Ponteiro global `GEngine`.
    pub engine: u32,
    /// Atualização por quadro do motor: `CBaseEngine::ProcessBaseLoopFrame`.
    pub tick: u32,
    pub vt_engine: u32,
    pub vt_game_instance: u32,
    pub vt_entity_registry: u32,
    pub vt_player_system: u32,
    pub vt_camera_system: u32,
    pub vt_stat_pools: u32,
    pub vt_transactions: u32,
}

pub const VERSIONS: &[GameVersion] = &[GameVersion {
    name: "2.51",
    sha256: "d9e567071cf23b4d7ba2cc6c2e9c2333da43292aba3a5a5405c4752b90d299b2",
    timestamp: 0x6B0D_CF48,
    type_system: 0x5B0_8188,
    type_system_vtable: 0x441_DED0,
    type_system_ready: 0x563_AD87,
    name_pool: 0x56D_4780,
    engine: 0x4FC_5C20,
    tick: 0xE0_5A00,
    vt_engine: 0x49C_CEB8,
    vt_game_instance: 0x49F_0A50,
    vt_entity_registry: 0x469_76B8,
    vt_player_system: 0x499_ED28,
    vt_camera_system: 0x47F_CB18,
    vt_stat_pools: 0x480_C390,
    vt_transactions: 0x477_D7F8,
}];

/// SHA-256 em hexadecimal.
pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Versão pelo SHA-256 do executável.
pub fn find(sha256: &str) -> Option<&'static GameVersion> {
    VERSIONS
        .iter()
        .find(|v| v.sha256.eq_ignore_ascii_case(sha256))
}

//! Endereços do olhar do jogador. Fora desta tabela, ou com um byte diferente, nada liga.

use mb_cyberpunk_rtti::memory::Memory;
use mb_cyberpunk_rtti::version::{GameVersion, VERSIONS, sha256_hex};

/// Uma versão do jogo (endereços em RVA).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub game: &'static GameVersion,
    /// O trecho que pede a câmera e monta o raio do olhar: início, tamanho e SHA-256.
    pub look: (u32, u32, &'static str),
    /// A instrução logo depois de a câmera ser escrita.
    pub look_site: u32,
}

pub const LAYOUTS: &[Layout] = &[Layout {
    game: &VERSIONS[0],
    look: (
        0x24F_C8D7,
        0xA0,
        "0c32889e0163ab647ef1ed42ffc2cfeb8905a2de1837d892ee4119418882bb34",
    ),
    look_site: 0x24F_C911,
}];

/// Versão do executável carregado em `base`, com o código conferido byte a byte.
pub fn verify(memory: &impl Memory, base: u64) -> Result<&'static Layout, String> {
    let timestamp = memory
        .u32(base + 0x3C)
        .and_then(|pe| memory.u32(base + u64::from(pe) + 8))
        .ok_or("não consegui ler o executável")?;
    let layout = LAYOUTS
        .iter()
        .find(|l| l.game.timestamp == timestamp)
        .ok_or_else(|| format!("versão desconhecida do jogo (compilação {timestamp:08x})"))?;
    let (rva, len, sha256) = layout.look;
    let found = memory
        .block(base + u64::from(rva), len as usize)
        .map(|b| sha256_hex(&b));
    if found.as_deref() != Some(sha256) {
        return Err(
            "o código do olhar não é o esperado; outro programa pode ter mexido ali".into(),
        );
    }
    Ok(layout)
}

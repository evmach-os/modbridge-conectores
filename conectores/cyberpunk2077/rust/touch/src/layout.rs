//! Endereços das funções que acham o ponto da tela. Fora desta tabela, ou com um byte diferente, nada liga.

use mb_cyberpunk_rtti::memory::Memory;
use mb_cyberpunk_rtti::version::{GameVersion, VERSIONS, sha256_hex};

/// Trecho de código que tem de ser idêntico: início (RVA), tamanho e SHA-256.
pub type Code = (u32, u32, &'static str);

/// Uma versão do jogo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub game: &'static GameVersion,
    /// Telas com malha própria: `(_, &componente, &raio, &saída, &espelhado) -> bool`.
    pub mesh: Code,
    /// Telas que são um retângulo; a mesma assinatura.
    pub plane: Code,
    /// Guarda a resposta das duas e solta a anterior.
    pub answer: Code,
    /// `(componente, &saída)`: uma referência forte ao que o componente mostra, ou nada.
    pub shown: Code,
    /// Solta uma referência forte.
    pub release: Code,
    /// Vetor de componentes de uma entidade.
    pub components: u32,
}

pub const LAYOUTS: &[Layout] = &[Layout {
    game: &VERSIONS[0],
    mesh: (
        0x1A3_17D0,
        0xE55,
        "ed7233812df5f4aafc50896a59c00a84f535b23aad73ec78839a394ccc0fd4b2",
    ),
    plane: (
        0x1A3_2630,
        0x431,
        "c91388c4b229bce02bb8d57bc77c5a59dfae6395d0c82b17fc381e95c4aa82fa",
    ),
    answer: (
        0x1A3_00F0,
        0xE8,
        "d5111a62c0860aa6b82938a9e969901dfab6ad46e6be3f7648ef4b3f7c1885f5",
    ),
    shown: (
        0x1A2_D830,
        0x98,
        "414e1d15db2d9b91e35a2ed5528d7237ed8c47defb8f64a95495cb0e2cd3f453",
    ),
    release: (
        0x28_8DE0,
        0xB0,
        "1e111345e62cce02b8340d856619f4a119fcae74b3931086f93dfb8defe76bec",
    ),
    components: 0xA0,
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
    for (rva, len, sha256) in [
        layout.mesh,
        layout.plane,
        layout.answer,
        layout.shown,
        layout.release,
    ] {
        let found = memory
            .block(base + u64::from(rva), len as usize)
            .map(|b| sha256_hex(&b));
        if found.as_deref() != Some(sha256) {
            return Err(format!(
                "o código das telas não é o esperado em {rva:#x}; outro programa pode ter mexido ali"
            ));
        }
    }
    Ok(layout)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um executável de mentira: só o cabeçalho, com a data de compilação dada.
    struct Fake(u32);

    impl Memory for Fake {
        fn read(&self, addr: u64, buf: &mut [u8]) -> bool {
            let value: u32 = match addr {
                0x1_003C => 0x80,
                0x1_0088 => self.0,
                _ => 0,
            };
            for (to, from) in buf.iter_mut().zip(value.to_le_bytes()) {
                *to = from;
            }
            true
        }
    }

    #[test]
    fn versao_desconhecida_ou_codigo_mexido_nao_liga() {
        assert!(verify(&Fake(1), 0x1_0000).unwrap_err().contains("versão"));
        let known = Fake(LAYOUTS[0].game.timestamp);
        assert!(verify(&known, 0x1_0000).unwrap_err().contains("código"));
    }
}

//! Endereços da interface. Fora desta tabela, ou com um byte diferente, nada liga. Tudo em RVA.

use mb_cyberpunk_rtti::memory::Memory;
use mb_cyberpunk_rtti::version::VERSIONS;
use mb_cyberpunk_stereo::layout::{Code, hash};

/// Uma versão do jogo.
///
/// Antes de pôr um gancho, leia quem chama: dentro do jogo, o compilador às vezes sabe quais registradores uma função
/// pequena não toca e conta com eles depois da volta. Um desvio em Rust os estraga. Chamadas por tabela não têm isso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub name: &'static str,
    pub timestamp: u32,
    /// Monta e liga a câmera plana da interface: `(contexto, largura, altura, estágios, buffer, olho)`.
    pub canvas: Code,
    /// Abre um buffer para escrita: `(&buffer, 0, início, bytes) -> memória`.
    pub open: Code,
    /// Fecha: `(&buffer)`.
    pub close: Code,
    /// Liga o buffer aos shaders: `(lugar, buffer, estágios)`.
    pub bind: Code,
    /// Do mundo para a tela da interface, de duas formas, e o caminho de volta: `(vista, saída, entrada) -> saída`.
    pub project: Code,
    pub project_eye: Code,
    pub unproject: Code,
    /// Compõe o HUD sobre a imagem: `(contexto, trabalho)`.
    pub compose: Code,
}

pub const LAYOUTS: &[Layout] = &[Layout {
    name: "2.51",
    timestamp: VERSIONS[0].timestamp,
    canvas: Code {
        name: "câmera plana da interface",
        rva: 0x348_7940,
        len: 0x36E,
        sha256: "e28e2ff1a574610a9e5e8df79a77ca2cc9c1c6f2b05999a58a9bbe01825d344c",
    },
    open: Code {
        name: "abrir buffer",
        rva: 0x38E_9320,
        len: 0x179,
        sha256: "1400e071cbfbd628ee4fde73199d9a178aaf1648be44f42171ae3e50d2831d09",
    },
    close: Code {
        name: "fechar buffer",
        rva: 0x38E_94A0,
        len: 0x137,
        sha256: "f7083c0d8131e2dd0c85f7ffa691ade6f70fc89181a0f742e84a5be314b9398d",
    },
    bind: Code {
        name: "ligar buffer",
        rva: 0x38E_8C80,
        len: 0x1B2,
        sha256: "e44ca60daa541c1b3e89f4c3a52597f17a4c4000f395f3cd7baf535f615f0e96",
    },
    project: Code {
        name: "mundo para a tela",
        rva: 0x1A6_B380,
        len: 0x51,
        sha256: "24a725e20a25d1f1888a3185c9b6c9720e3769500c6ac652dff29150761b8a8a",
    },
    project_eye: Code {
        name: "mundo para a tela de um olho",
        rva: 0x1A6_B430,
        len: 0x51,
        sha256: "44d3c1e5e49fac2513c29beecd0c1d9ef2a2e9e08942d38d1da56d6b5e3d8af9",
    },
    unproject: Code {
        name: "tela para o mundo",
        rva: 0x1A6_B3E0,
        len: 0x3B,
        sha256: "f7f741c81b597e19c43f320067b0198b626967c5705ae8aff079aa7fd2dfb2cf",
    },
    compose: Code {
        name: "composição do HUD",
        rva: 0x359_8050,
        len: 0x277E,
        sha256: "403068f9c2797d61b8394eaa46266a1a6c74f33fb00fcca7f22556427544bd4b",
    },
}];

impl Layout {
    pub fn codes(&self) -> impl Iterator<Item = &Code> {
        [
            &self.canvas,
            &self.open,
            &self.close,
            &self.bind,
            &self.project,
            &self.project_eye,
            &self.unproject,
            &self.compose,
        ]
        .into_iter()
    }
}

/// Versão do executável carregado em `base`, com o código conferido byte a byte.
pub fn verify(memory: &impl Memory, base: u64) -> Result<&'static Layout, String> {
    let layout = version(memory, base)?;
    check(memory, base, layout)?;
    Ok(layout)
}

/// Só reconhece a versão, sem conferir o código.
pub(crate) fn version(memory: &impl Memory, base: u64) -> Result<&'static Layout, String> {
    let timestamp = memory
        .u32(base + 0x3C)
        .and_then(|pe| memory.u32(base + u64::from(pe) + 8))
        .ok_or("não consegui ler o executável")?;
    LAYOUTS
        .iter()
        .find(|l| l.timestamp == timestamp)
        .ok_or_else(|| format!("versão desconhecida do jogo (compilação {timestamp:08x})"))
}

pub fn check(memory: &impl Memory, base: u64, l: &Layout) -> Result<(), String> {
    check_codes(memory, base, l.codes())
}

pub(crate) fn check_codes<'a>(
    memory: &impl Memory,
    base: u64,
    codes: impl IntoIterator<Item = &'a Code>,
) -> Result<(), String> {
    for code in codes {
        if hash(memory, base, code).as_deref() != Some(code.sha256) {
            return Err(format!(
                "o código do jogo não é o esperado em {:#x} ({}); outro programa pode ter mexido ali",
                code.rva, code.name
            ));
        }
    }
    Ok(())
}

//! Endereços do modo de dois olhos. Fora desta tabela, ou com um byte diferente, nada liga. Tudo em RVA.

use mb_cyberpunk_rtti::memory::Memory;
use mb_cyberpunk_rtti::version::{VERSIONS, sha256_hex};

/// Trecho de código que tem de ser idêntico.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Code {
    pub name: &'static str,
    pub rva: u32,
    pub len: u32,
    pub sha256: &'static str,
}

/// Uma versão do jogo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub name: &'static str,
    pub timestamp: u32,
    /// Construtor do objeto do monitor: `(objeto) -> objeto`. Roda uma vez, quando o jogo cria o vídeo.
    pub monitor: Code,
    /// Enche a grade de profundidade do monitor: `(vetor, quantidade, valor)`.
    pub grid: Code,
    /// Distância entre os olhos, do mundo e da arma: `(plataforma) -> f32`.
    pub separation: Code,
    pub weapon_separation: Code,
    /// Monta as matrizes de uma câmera: `(câmera)`.
    pub matrices: Code,
    /// Só conferidos: a trava, o bit do quadro, o produtor da vista, a cópia dos olhos e a reconstrução do plano da arma.
    pub checked: &'static [Code],
    /// Onde a tabela da plataforma guarda as distâncias entre os olhos.
    pub platform_table: u32,
    /// Ponteiro para a plataforma de vídeo.
    pub platform: u32,
    /// Interruptores do jogo, um byte cada: usar o nosso valor; dois olhos; deixar lado a lado, sem entrelaçar.
    pub switch_override: u32,
    pub switch_stereo: u32,
    pub switch_side_by_side: u32,
}

/// Na plataforma, o objeto do monitor.
pub const PLATFORM_MONITOR: u64 = 0x4680;

/// Campos do objeto do monitor.
pub mod monitor {
    pub const LOADED: usize = 0;
    pub const FACTORY: usize = 8;
    pub const INTERFACE: usize = 0x10;
    pub const CREATE: usize = 0x18;
    pub const DESTROY: usize = 0x20;
    pub const GRID: usize = 0x13A0;
    pub const GRID_WIDTH: usize = 0x13C0;
    pub const GRID_HEIGHT: usize = 0x13C4;
    pub const SIZE: usize = 0x13E0;
    /// O tamanho que o próprio jogo usa.
    pub const GRID_SIZE: [u32; 2] = [80, 72];
}

pub const LAYOUTS: &[Layout] = &[Layout {
    name: "2.51",
    timestamp: VERSIONS[0].timestamp,
    monitor: Code {
        name: "criar monitor",
        rva: 0x345_D0B0,
        len: 0x20C,
        sha256: "6ee814210d193d1a4a10c7a94786a404c0c2995f7c752bf4ba3084eea671933a",
    },
    grid: Code {
        name: "encher grade",
        rva: 0x346_0780,
        len: 0x1ED,
        sha256: "8c81d4f818b3584f8b8cea3eeb779dabcbd3cbfc07f7d70c1de3552dcb6c2c51",
    },
    separation: Code {
        name: "distância entre os olhos",
        rva: 0x33D_C320,
        len: 0x5C,
        sha256: "e29de03b23a192d6836d860b29ac668e763f4dc9fe4a599b8d71d508667bbb28",
    },
    weapon_separation: Code {
        name: "distância entre os olhos na arma",
        rva: 0x33D_C380,
        len: 0x73,
        sha256: "30aaaca50efa7b9d2f51ba29c5af56333fd08e71ceb6b7e6cd146525fe461b65",
    },
    matrices: Code {
        name: "montar matrizes",
        rva: 0x5E_3A90,
        len: 0xA57,
        sha256: "d87a49488d1e57eef341b0a031846f2814c9f177f39dd685885e41205774fe1e",
    },
    checked: &[
        Code {
            name: "abrir monitor",
            rva: 0x345_D670,
            len: 0x267,
            sha256: "3b2f14a0661d2c344a1a2185485ed46f8ed55dc6312f605e85ab0ee294afb40f",
        },
        Code {
            name: "trava do modo 3D",
            rva: 0x342_A74F,
            len: 0x5B,
            sha256: "a59697b6ecbe791fd93f9cd1e1b00b2cac805e4c626d5f1beb974138999cf0c0",
        },
        Code {
            name: "bit do quadro com dois olhos",
            rva: 0x342_ADD9,
            len: 0x7B,
            sha256: "8d3c0dd5cbd2b818fa369fc735c798f23244c5c3daff7dfb5ed1e50fb8667332",
        },
        Code {
            name: "produtor da vista",
            rva: 0x346_479E,
            len: 0x65C,
            sha256: "319ed09cc0e042ecbc84f1f9294225b1489d6f4975f1661bc322cf61ae4f305a",
        },
        Code {
            name: "copiar câmera para os olhos",
            rva: 0x5E_5D40,
            len: 0x304,
            sha256: "18a413ad27960a60698ffb6ec907c3c85d93b0aacc6ab783716915cc9dea1125",
        },
        Code {
            name: "refazer câmera da arma",
            rva: 0x5E_4960,
            len: 0x4A7,
            sha256: "2d32951e51c4659853e1b7defa1a67fa31179a5d50681fb8d3f5f296f7b9d3a6",
        },
    ],
    platform_table: 0x49A_2160,
    platform: 0x4FC_2BE0,
    switch_override: 0x4CE_1418,
    switch_stereo: 0x4CE_1498,
    switch_side_by_side: 0x4CE_1518,
}];

/// As duas funções da lente do modo `depth` ([`crate::wide`]). Conferidas à parte: esse modo liga com o jogo aberto, quando
/// as outras já podem estar trocadas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wide {
    pub timestamp: u32,
    /// `(câmera, dados, posição anterior) -> câmera`. Só o produtor da vista chama.
    pub camera: Code,
    /// `(lente do plano, câmera)`.
    pub plane: Code,
}

/// Escolhe a lista de desenho de uma peça: `plano + 10 * passada`, com o plano no quarto argumento. Todas as peças passam por
/// aqui, a cada quadro ou quando entram na cena. A ideia vem do estudo de `cyberpunk-vr-port`, (c) 2026 dariulone, MIT; o
/// lugar na 2.51 foi achado e conferido por nós.
pub const LIST: Code = Code {
    name: "lista de desenho de uma peça",
    rva: 0x349_D9B0,
    len: 0x2A,
    sha256: "0d3ec684ff95f3476751d8e62ebbdff4d0f38609af2ae121ba25d6165e567045",
};

pub const WIDE: &[Wide] = &[Wide {
    timestamp: VERSIONS[0].timestamp,
    camera: Code {
        name: "câmera da vista do jogador",
        rva: 0x5E_2CD0,
        len: 0x30D,
        sha256: "7645bb30bb9dbc5b72fc65b94af0b9965690ba93b1a58041966586c408fa0a6e",
    },
    plane: Code {
        name: "lente de um plano",
        rva: 0x5E_26E0,
        len: 0x26C,
        sha256: "b11fe060bd10af40398b868224fb7bf6f3e7a69bce15b93de332aa520f57874d",
    },
}];

pub fn verify_wide(memory: &impl Memory, base: u64) -> Result<&'static Wide, String> {
    let timestamp = timestamp(memory, base)?;
    let wide = WIDE
        .iter()
        .find(|l| l.timestamp == timestamp)
        .ok_or_else(|| format!("versão desconhecida do jogo (compilação {timestamp:08x})"))?;
    check_code(memory, base, &wide.camera)?;
    Ok(wide)
}

/// À parte da outra: o modo de dois olhos também a usa, e ela pode já estar trocada.
pub fn verify_plane(memory: &impl Memory, base: u64) -> Result<&'static Code, String> {
    let timestamp = timestamp(memory, base)?;
    let wide = WIDE
        .iter()
        .find(|l| l.timestamp == timestamp)
        .ok_or_else(|| format!("versão desconhecida do jogo (compilação {timestamp:08x})"))?;
    check_code(memory, base, &wide.plane)?;
    Ok(&wide.plane)
}

/// [`LIST`] é o esperado? `ready`: já foi conferido, e o código pode estar trocado por nós.
pub fn verify_list_once(memory: &impl Memory, base: u64, ready: bool) -> Result<(), String> {
    if ready {
        return Ok(());
    }
    let timestamp = timestamp(memory, base)?;
    if !WIDE.iter().any(|l| l.timestamp == timestamp) {
        return Err(format!(
            "versão desconhecida do jogo (compilação {timestamp:08x})"
        ));
    }
    check_code(memory, base, &LIST)
}

impl Layout {
    pub fn codes(&self) -> impl Iterator<Item = &Code> {
        [
            &self.monitor,
            &self.grid,
            &self.separation,
            &self.weapon_separation,
            &self.matrices,
        ]
        .into_iter()
        .chain(self.checked)
    }

    /// O objeto do monitor, se o jogo já criou o vídeo.
    pub fn existing_monitor(&self, memory: &impl Memory, base: u64) -> Option<u64> {
        let platform = memory.ptr(base + u64::from(self.platform))?;
        memory.ptr(platform + PLATFORM_MONITOR)
    }
}

/// Versão do executável carregado em `base`, com o código conferido byte a byte.
pub fn verify(memory: &impl Memory, base: u64) -> Result<&'static Layout, String> {
    let timestamp = timestamp(memory, base)?;
    let layout = LAYOUTS
        .iter()
        .find(|l| l.timestamp == timestamp)
        .ok_or_else(|| format!("versão desconhecida do jogo (compilação {timestamp:08x})"))?;
    check(memory, base, layout)?;
    Ok(layout)
}

fn timestamp(memory: &impl Memory, base: u64) -> Result<u32, String> {
    memory
        .u32(base + 0x3C)
        .and_then(|pe| memory.u32(base + u64::from(pe) + 8))
        .ok_or_else(|| "não consegui ler o executável".into())
}

fn check_code(memory: &impl Memory, base: u64, code: &Code) -> Result<(), String> {
    let found = hash(memory, base, code).ok_or(format!("não consegui ler: {}", code.name))?;
    if found != code.sha256 {
        return Err(format!(
            "o código do jogo não é o esperado em {:#x} ({}); outro programa pode ter mexido ali",
            code.rva, code.name
        ));
    }
    Ok(())
}

/// Um trecho avulso, com a versão conferida.
pub fn verify_code(memory: &impl Memory, base: u64, code: &Code) -> Result<(), String> {
    let timestamp = timestamp(memory, base)?;
    if !LAYOUTS.iter().any(|l| l.timestamp == timestamp) {
        return Err(format!(
            "versão desconhecida do jogo (compilação {timestamp:08x})"
        ));
    }
    check_code(memory, base, code)
}

pub fn check(memory: &impl Memory, base: u64, l: &Layout) -> Result<(), String> {
    for code in l.codes() {
        check_code(memory, base, code)?;
    }
    for (i, rva) in [l.separation.rva, l.weapon_separation.rva]
        .into_iter()
        .enumerate()
    {
        let slot = memory.u64(base + u64::from(l.platform_table) + 8 * i as u64);
        if slot != Some(base + u64::from(rva)) {
            return Err("a tabela da plataforma de vídeo não é a esperada".into());
        }
    }
    Ok(())
}

/// SHA-256 de um trecho.
pub fn hash(memory: &impl Memory, base: u64, code: &Code) -> Option<String> {
    memory
        .block(base + u64::from(code.rva), code.len as usize)
        .map(|b| sha256_hex(&b))
}

//! Endereços e formatos da câmera. Fora desta tabela, ou com um byte diferente, nada liga.

use mb_cyberpunk_rtti::memory::{Memory, u32_at, u64_at};
use mb_cyberpunk_rtti::version::{VERSIONS, sha256_hex};
pub use mb_vr::camera::Source;

/// Trecho de código que tem de ser idêntico: início, tamanho e SHA-256 (endereços em RVA).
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
    /// `CameraSystem`: monta a câmera de imagem da câmera ativa. `(sistema, saída) -> saída`. É o ponto do gancho.
    pub build: Code,
    /// Monta a câmera de imagem a partir de uma pose. `(sistema, saída, dados) -> saída`.
    pub make: Code,
    /// Atualização do `CameraSystem` a cada quadro, que chama `build` e guarda o resultado.
    pub tick: Code,
    /// Visibilidade da vegetação, que monta a mesma câmera de novo.
    pub foliage: Code,
    /// Para onde `build` volta quando chamada por `tick`.
    pub tick_return: u32,
    /// Idem, em `foliage`. Precisa da mesma câmera, senão as plantas somem na borda da imagem.
    pub foliage_return: u32,
    pub vt_camera_system: u32,
    /// Câmeras que o jogador controla: primeira pessoa e terceira pessoa dos veículos.
    pub vt_fpp: u32,
    pub vt_vehicle: u32,
    /// A que passa de uma para a outra, por uns 0,3 s.
    pub vt_vehicle_blend: u32,
}

pub const LAYOUTS: &[Layout] = &[Layout {
    name: "2.51",
    timestamp: VERSIONS[0].timestamp,
    build: Code {
        name: "montar câmera ativa",
        rva: 0x23E_6770,
        len: 0x15D,
        sha256: "54c1a73934416b6b3e177a1b88d20fb39cc163763ae4e27fd1a2a8e645a01c43",
    },
    make: Code {
        name: "montar câmera",
        rva: 0x23E_8640,
        len: 0x321,
        sha256: "f33e1f5987d4ccccd7783e340575b411760e35c92519ea54e6f47eb19dd70b71",
    },
    tick: Code {
        name: "atualizar câmeras",
        rva: 0x23E_46B0,
        len: 0x48D,
        sha256: "f3cd6a2844136ddccc45fe37abb4939144cf7680b7a6e9f9ecfc5b055d93c488",
    },
    foliage: Code {
        name: "visibilidade da vegetação",
        rva: 0xEA_3D10,
        len: 0x14C,
        sha256: "b747ae76730cc742d99657bb89a761bc0f17a719376ff92a2cee391cd9154b87",
    },
    tick_return: 0x23E_49CC,
    foliage_return: 0xEA_3D91,
    vt_camera_system: VERSIONS[0].vt_camera_system,
    vt_fpp: 0x47A_E3F8,
    vt_vehicle: 0x482_AC68,
    vt_vehicle_blend: 0x482_1BE0,
}];

/// Posição de `build` na tabela virtual do `CameraSystem`.
pub const BUILD_SLOT: u32 = 0x2E8;

/// Campos do `CameraSystem`.
pub mod system {
    /// Pilha de câmeras: dados e quantidade. A última é a que manda.
    pub const STACK: usize = 0x48;
    pub const STACK_LEN: usize = 0x54;
    /// A câmera de imagem guardada: posição (3 inteiros) e rotação em +0x10.
    pub const IMAGE: usize = 0x60;
    /// Pose do jogo, no formato que `make` recebe.
    pub const DATA: usize = 0x500;
    /// Câmera especial que toma o lugar da pilha: referência fraca (objeto, contador).
    pub const OVERRIDE: usize = 0x5E0;
    pub const OVERRIDE_COUNT: usize = 0x5E8;
    pub const END: usize = 0x5F0;
}

/// Tamanho de cada câmera da pilha.
pub const STACK_ENTRY: u64 = 0x20;
/// `gameFPPCameraComponent.headingLocked` (RTTI): o jogo prende o olhar.
pub const HEADING_LOCKED: u64 = 0x3F6;

/// Versão do executável carregado em `base`, com o código das funções conferido byte a byte.
pub fn verify(memory: &impl Memory, base: u64) -> Result<&'static Layout, String> {
    let timestamp = memory
        .u32(base + 0x3C)
        .and_then(|pe| memory.u32(base + u64::from(pe) + 8))
        .ok_or("não consegui ler o executável")?;
    let layout = LAYOUTS
        .iter()
        .find(|l| l.timestamp == timestamp)
        .ok_or_else(|| format!("versão desconhecida do jogo (compilação {timestamp:08x})"))?;
    check(memory, base, layout)?;
    Ok(layout)
}

/// Confere o código, os pontos de chamada e a tabela virtual.
pub fn check(memory: &impl Memory, base: u64, l: &Layout) -> Result<(), String> {
    for code in [l.build, l.make, l.tick, l.foliage] {
        let found = hash(memory, base, &code).ok_or(format!("não consegui ler: {}", code.name))?;
        if found != code.sha256 {
            return Err(format!(
                "o código do jogo não é o esperado em {:#x} ({}); outro programa pode ter mexido ali",
                code.rva, code.name
            ));
        }
    }
    // `call build` na atualização: E8 + distância.
    let call = memory.block(base + u64::from(l.tick_return) - 5, 5);
    let direct = call.as_deref().is_some_and(|c| {
        c[0] == 0xE8 && u32_at(c, 1).map(|d| l.tick_return.wrapping_add(d)) == Some(l.build.rva)
    });
    // `call [rax+2E8h]` na vegetação.
    let call = memory.block(base + u64::from(l.foliage_return) - 6, 6);
    let through_table = call
        .as_deref()
        .is_some_and(|c| c[..2] == [0xFF, 0x90] && u32_at(c, 2) == Some(BUILD_SLOT));
    if !direct || !through_table {
        return Err("quem chama a função da câmera não é quem se esperava".into());
    }
    let slot = memory.u64(base + u64::from(l.vt_camera_system + BUILD_SLOT));
    if slot != Some(base + u64::from(l.build.rva)) {
        return Err("a tabela do sistema de câmeras não é a esperada".into());
    }
    Ok(())
}

/// SHA-256 de um trecho.
pub fn hash(memory: &impl Memory, base: u64, code: &Code) -> Option<String> {
    memory
        .block(base + u64::from(code.rva), code.len as usize)
        .map(|b| sha256_hex(&b))
}

/// Leitura do `CameraSystem` num quadro.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub source: Source,
    pub data: crate::view::CameraData,
    /// Posição já guardada para a imagem, para o diagnóstico.
    pub image: [i32; 3],
    /// Tabela virtual (RVA) da câmera que manda.
    pub camera: u64,
}

impl Reading {
    /// O jogo prende o olhar em primeira pessoa também ao dirigir. Se `riding`, quem olha em volta é o usuário.
    pub fn riding(mut self, l: &Layout, riding: bool) -> Self {
        if riding && self.source == Source::Game && self.camera == u64::from(l.vt_fpp) {
            self.source = Source::Player;
        }
        self
    }
}

/// Lê o sistema em `this`. `None` se não for ele ou se algo não puder ser lido. Não aloca.
pub fn read(memory: &impl Memory, base: u64, l: &Layout, this: u64) -> Option<Reading> {
    if memory.ptr(this)? != base + u64::from(l.vt_camera_system) {
        return None;
    }
    let mut b = [0u8; system::END];
    if !memory.read(this, &mut b) {
        return None;
    }
    let data = crate::view::CameraData::from_bytes(
        b[system::DATA..].first_chunk().expect("cabe no bloco"),
    );
    let int = |at| u32_at(&b, at).map(|v| v as i32);
    let image = [
        int(system::IMAGE)?,
        int(system::IMAGE + 4)?,
        int(system::IMAGE + 8)?,
    ];

    let object = u64_at(&b, system::OVERRIDE)?;
    let count = u64_at(&b, system::OVERRIDE_COUNT)?;
    if object != 0 && count != 0 && memory.u32(count)? != 0 {
        return Some(Reading {
            source: Source::Special,
            data,
            image,
            camera: 0,
        });
    }
    let len = u32_at(&b, system::STACK_LEN)?;
    if len == 0 || len > 64 {
        return None;
    }
    let top = u64_at(&b, system::STACK)? + u64::from(len - 1) * STACK_ENTRY;
    let component = memory.ptr(top)?;
    let camera = memory.ptr(component)?.checked_sub(base)?;
    let free = [l.vt_vehicle, l.vt_vehicle_blend]
        .map(u64::from)
        .contains(&camera)
        || camera == u64::from(l.vt_fpp) && memory.u8(component + HEADING_LOCKED)? == 0;
    let source = if free { Source::Player } else { Source::Game };
    Some(Reading {
        source,
        data,
        image,
        camera,
    })
}

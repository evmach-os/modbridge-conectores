//! Endereços da chamada de funções. Fora desta tabela, ou com um byte diferente, nada liga.

use mb_cyberpunk_rtti::memory::Memory;
use mb_cyberpunk_rtti::version::{GameVersion, VERSIONS, sha256_hex};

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
    pub game: &'static GameVersion,
    /// Um quadro do jogo: `(motor, tempo)`.
    pub tick: Code,
    /// `rtti::Function::CallNative(função, pilha) -> bool`.
    pub call_native: Code,
    /// `rtti::Function::InternalCall(função, pilha, nulo) -> bool`, para as funções de script.
    pub call_script: Code,
    /// Cria uma referência forte: `(referência, objeto)`.
    pub hold: Code,
    /// Cria um texto do motor: `(texto, bytes com zero no fim)`.
    pub text: Code,
    /// `rtti::ClassType::CreateObject(classe, tamanho, zerar) -> objeto`, já com os valores padrão.
    pub create: Code,
    /// Tabela virtual da pilha de uma chamada, e as funções que ela tem de ter.
    pub stack_vtable: u32,
    pub stack_functions: [u32; 7],
}

pub const LAYOUTS: &[Layout] = &[Layout {
    game: &VERSIONS[0],
    tick: Code {
        name: "quadro do jogo",
        rva: 0xE0_5CD0,
        len: 0x74D,
        sha256: "7d125e410ee7ba993c843f03cffcab60bf7538ca0833ea662d8b2f54c00e9efb",
    },
    call_native: Code {
        name: "chamar função nativa",
        rva: 0x30_D280,
        len: 0x10D,
        sha256: "fa06f0ad4d314f918562d851c951db5ada55b05ce05a8670851724bd9f27b944",
    },
    call_script: Code {
        name: "chamar função de script",
        rva: 0x30_C230,
        len: 0x505,
        sha256: "84a0ef00685ac638d381c3eec40ce7308da8bc5877ec37fe4d7a6a3de65888c2",
    },
    hold: Code {
        name: "segurar um objeto",
        rva: 0x2A_0700,
        len: 0x29,
        sha256: "3292a2434f5910f8e55c19b8c61f4baef0e564e10afc780466d0038b3e3f6a21",
    },
    text: Code {
        name: "criar um texto",
        rva: 0x29_8220,
        len: 0x40,
        sha256: "427a1e3170b68a32a370f63daa9132ae2e946eecbe53b9a22d509f2d721c9cc0",
    },
    create: Code {
        name: "criar um objeto",
        rva: 0x2F_EB60,
        len: 0x129,
        sha256: "aa61ada6e6cf6392b82fecd97826a315d4f9c4d1d2318d1496581e298322ead4",
    },
    stack_vtable: 0x441_AC28,
    stack_functions: [
        0x35_8720, 0x35_88F0, 0x35_8900, 0x28_C3F0, 0x35_8750, 0x35_88A0, 0x35_86F0,
    ],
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
    let l = layout;
    for code in [
        l.tick,
        l.call_native,
        l.call_script,
        l.hold,
        l.text,
        l.create,
    ] {
        let found = memory
            .block(base + u64::from(code.rva), code.len as usize)
            .map(|b| sha256_hex(&b));
        if found.as_deref() != Some(code.sha256) {
            return Err(format!(
                "o código do jogo não é o esperado em {:#x} ({}); outro programa pode ter mexido ali",
                code.rva, code.name
            ));
        }
    }
    for (i, f) in l.stack_functions.iter().enumerate() {
        let at = base + u64::from(l.stack_vtable) + 8 * i as u64;
        if memory.u64(at) != Some(base + u64::from(*f)) {
            return Err("a pilha de chamadas do jogo não é a esperada".into());
        }
    }
    Ok(layout)
}

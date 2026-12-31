//! Endereços do controle no jogo. Fora desta tabela, ou com um byte diferente, nada liga.

use mb_cyberpunk_rtti::memory::Memory;
use mb_cyberpunk_rtti::version::{VERSIONS, sha256_hex};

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
    /// Lê o controle (`XInputGetState`) e faz os eventos de botão.
    pub read_pad: Code,
    /// O controle existe? Também por `XInputGetState`.
    pub has_pad: Code,
    /// Entrega os eventos do controle, só com a janela do jogo na frente.
    pub deliver: Code,
    /// Som: o controle existe? `(índice) -> bool`.
    pub can_rumble: Code,
    /// Som: vibrar. `(saída, grave, agudo) -> resultado`, de 0 a 1.
    pub rumble: Code,
    /// Ponteiros de importação: `XInputGetState` e `GetForegroundWindow`.
    pub iat_get_state: u32,
    pub iat_foreground: u32,
    /// Para onde `GetForegroundWindow` volta em `deliver`.
    pub foreground_return: u32,
    /// Raio de um disparo. `(raio, efeito, saída) -> resultado`.
    pub shoot: Code,
    /// Procura um valor no quadro de dados do efeito: garante o formato que [`crate::aim`] lê.
    pub find_value: Code,
    /// Copia a pose animada para o esqueleto. `(grafo, contexto, pose, nível de detalhe)`.
    pub pose: Code,
    /// Faz o objeto de um item no mundo, sem inventário.
    pub create_item: Code,
    /// Copia o pedido que `create_item` recebe: garante o formato dele.
    pub copy_order: Code,
    /// Põe um componente num lugar. `(componente, WorldTransform)`.
    pub place: Code,
    /// Trechos que garantem de onde lemos: a lista de entidades e o pedido pronto.
    pub loose_reads: [Code; 5],
    /// Tabela virtual do raio; `shoot` fica em [`SHOOT_SLOT`].
    pub vt_ray: u32,
}

/// Posição de `shoot` na tabela virtual do raio.
pub const SHOOT_SLOT: usize = 0x128;
/// O quadro de dados, no efeito.
pub const BOARD: usize = 0x48;

pub const LAYOUTS: &[Layout] = &[Layout {
    name: "2.51",
    timestamp: VERSIONS[0].timestamp,
    read_pad: Code {
        name: "ler o controle",
        rva: 0xA9_B5F0,
        len: 0x8B1,
        sha256: "7a04aa29a941a22874b1cd598687f58c65e77a3aa4fe3f22ebcce3eeddf7b3d4",
    },
    has_pad: Code {
        name: "procurar o controle",
        rva: 0xA9_C340,
        len: 0x1C,
        sha256: "5e233c72128a61bd759ac251d1f46849d34a1550fe0c22bce787b22b3cf033dc",
    },
    deliver: Code {
        name: "entregar os botões",
        rva: 0xA7_F9F0,
        len: 0x33E,
        sha256: "7fa94e70b651ee37889dc4db7f0a5f75191a2a820102703fa30cc65c123a4644",
    },
    can_rumble: Code {
        name: "procurar quem vibra",
        rva: 0x3DB_24F0,
        len: 0x1B,
        sha256: "03b5abd87531a3142e0994b32e136d2030b73625142e5b85cbb9a4eaaa616b49",
    },
    rumble: Code {
        name: "vibrar",
        rva: 0x3DB_2570,
        len: 0x65,
        sha256: "6f1a8dbc41ae50a3edd62eeed69978efa54d6378e7d59d37b33437d9760f99ea",
    },
    iat_get_state: 0x425_FF78,
    iat_foreground: 0x425_FC78,
    foreground_return: 0xA7_FB13,
    shoot: Code {
        name: "raio do disparo",
        rva: 0x1E3_3050,
        len: 0x51B,
        sha256: "e93d3f3c6b0be186af4caa3096d791e744894e669d02af56d8b88592b3be0bd4",
    },
    find_value: Code {
        name: "dados do disparo",
        rva: 0x19F_0990,
        len: 0xD5,
        sha256: "817d4630d72489f12e9332b8d993dbe74146b71dcfb8a8e7b53fd6a2fe9dc691",
    },
    pose: Code {
        name: "pose do corpo",
        rva: 0x38A_C3B0,
        len: 0x2B1,
        sha256: "999aa057cc4bc59539c30e52e1388743f6c6c2df1441097b766af46666e43389",
    },
    create_item: Code {
        name: "fábrica de itens",
        rva: 0x228_1600,
        len: 0x1C1,
        sha256: "40fcb396bc6855c622b225a51d1225a832ef92d01ef00eca0bb142aa1c30579f",
    },
    copy_order: Code {
        name: "pedido à fábrica de itens",
        rva: 0x228_17D0,
        len: 0x13C,
        sha256: "6fc9028a084fba6def17a08e98ccfdb0ba845ce0ebbe0ac60f105bdc7f946249",
    },
    place: Code {
        name: "lugar de um componente",
        rva: 0x180_F7B0,
        len: 0xD1,
        sha256: "a9821e8cb993463aea150cbc3f566e3f65d573988844b7f1f449eecfd7ce64d2",
    },
    loose_reads: [
        Code {
            name: "a lista de entidades, em quem a guarda",
            rva: 0x228_1310,
            len: 0x92,
            sha256: "79cd7d1d38ba44690addee77fea14452a1404d6ef60ff8f3a9247a0bcbaf0670",
        },
        Code {
            name: "a lista de entidades, na fábrica",
            rva: 0x252_57F0,
            len: 0x53,
            sha256: "9066db7ddca041fa789a8acd4d1ed745787aa213398a580546d122bb0a13b210",
        },
        Code {
            name: "tirar da lista de entidades",
            rva: 0x178_D9E0,
            len: 0xA3,
            sha256: "42f5dcef71c1884e4243bd491d000413256323da499c892e078cc14e14c595d1",
        },
        Code {
            name: "procurar na lista de entidades",
            rva: 0x178_E120,
            len: 0x6E,
            sha256: "898eb44cbd573e5348f967abdb942973a40d3f0b0882788682dc9a4e866fd452",
        },
        Code {
            name: "o pedido pronto",
            rva: 0x228_5010,
            len: 0x67,
            sha256: "e7820485a0b0212e221442a91e91cfa48d0b8325d9a28f423b00067325a6efb5",
        },
    ],
    vt_ray: 0x475_3E68,
}];

/// A janela do jogo, no objeto que `deliver` tem em RSI.
pub const WINDOW: usize = 0x1D0;
/// O número do controle, na saída de vibração.
pub const RUMBLE_INDEX: usize = 0x18;

/// Versão do executável carregado em `base`, com o código das funções conferido byte a byte.
pub fn verify(memory: &impl Memory, base: u64) -> Result<&'static Layout, String> {
    let layout = version(memory, base)?;
    check(memory, base, layout)?;
    Ok(layout)
}

/// O mesmo, para a mira: uma parte não depende da outra.
pub fn verify_aim(memory: &impl Memory, base: u64) -> Result<&'static Layout, String> {
    let layout = version(memory, base)?;
    check_aim(memory, base, layout)?;
    Ok(layout)
}

/// O mesmo, para os braços.
pub fn verify_arm(memory: &impl Memory, base: u64) -> Result<&'static Layout, String> {
    let layout = version(memory, base)?;
    same(memory, base, &[layout.pose])?;
    Ok(layout)
}

/// O mesmo, para os objetos sem item. Confere uma vez só.
pub fn verify_loose(memory: &impl Memory, base: u64) -> Result<&'static Layout, String> {
    static CHECKED: std::sync::OnceLock<Result<&'static Layout, String>> =
        std::sync::OnceLock::new();
    CHECKED
        .get_or_init(|| {
            let layout = version(memory, base)?;
            same(
                memory,
                base,
                &[layout.create_item, layout.copy_order, layout.place],
            )?;
            same(memory, base, &layout.loose_reads)?;
            Ok(layout)
        })
        .clone()
}

fn version(memory: &impl Memory, base: u64) -> Result<&'static Layout, String> {
    let timestamp = memory
        .u32(base + 0x3C)
        .and_then(|pe| memory.u32(base + u64::from(pe) + 8))
        .ok_or("não consegui ler o executável")?;
    LAYOUTS
        .iter()
        .find(|l| l.timestamp == timestamp)
        .ok_or_else(|| format!("versão desconhecida do jogo (compilação {timestamp:08x})"))
}

/// Confere o código. Os ponteiros de importação estão dentro dele: se o código é o esperado, eles também são.
pub fn check(memory: &impl Memory, base: u64, l: &Layout) -> Result<(), String> {
    same(
        memory,
        base,
        &[l.read_pad, l.has_pad, l.deliver, l.can_rumble, l.rumble],
    )
}

/// Confere o raio do disparo e a tabela dele.
pub fn check_aim(memory: &impl Memory, base: u64, l: &Layout) -> Result<(), String> {
    same(memory, base, &[l.shoot, l.find_value])?;
    let slot = memory.u64(base + u64::from(l.vt_ray) + SHOOT_SLOT as u64);
    if slot != Some(base + u64::from(l.shoot.rva)) {
        return Err("a tabela do raio do disparo não é a esperada".into());
    }
    Ok(())
}

fn same(memory: &impl Memory, base: u64, all: &[Code]) -> Result<(), String> {
    for code in all {
        let found = hash(memory, base, code).ok_or(format!("não consegui ler: {}", code.name))?;
        if found != code.sha256 {
            return Err(format!(
                "o código do jogo não é o esperado em {:#x} ({}); outro programa pode ter mexido ali",
                code.rva, code.name
            ));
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

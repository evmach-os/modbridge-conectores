//! As funções do jogo que fazem um corpo, cada uma com o começo dela.

use std::ffi::c_void;

use mb_loader::memory::module_base;

pub type Place = (u64, &'static [u8]);

/// A lista de arquivos do jogo: nome e número, de 8 em 8 bytes.
pub const FILES: u64 = 0x007F_C650;
/// Quem lê os arquivos.
pub const READER: u64 = 0x0085_3118;
/// Quem guarda os personagens da sala, e quem guarda as peças dos modelos.
pub const CROWD: u64 = 0x007F_DB04;
pub const PIECES: u64 = 0x0080_7150;
/// A tabela de um personagem sem inteligência nenhuma.
pub const PLAIN: u64 = 0x0071_6E40;

/// Começa a ler um arquivo (`cdecl`: nome, destino, três zeros, modo, quem pede e a linha). Devolve um número para perguntar por ele.
pub const LOAD: Place = (0x001A_CBD0, &[0x55, 0x8B, 0xEC, 0x56, 0x6A, 0x58, 0x68]);
pub type Load = unsafe extern "C" fn(u32, *mut u32, u32, u32, u32, u32, *const c_void, u32) -> i32;
/// Já leu? (`thiscall`) 1 = sim, negativo = não deu.
pub const POLL: Place = (
    0x001A_C5B0,
    &[0x55, 0x8B, 0xEC, 0x8B, 0x45, 0x0C, 0x8B, 0x55, 0x08],
);
pub type Poll = unsafe extern "thiscall" fn(u32, u32, *mut u32) -> i32;
/// As texturas de um arquivo: pedir e perguntar (`cdecl`).
pub const PAINT: Place = (0x0055_8B30, &[0x55, 0x8B, 0xEC, 0x8B, 0x0D]);
pub type Paint = unsafe extern "C" fn(u32, u32);
pub const PAINTED: Place = (0x0055_1FE0, &[0x55, 0x8B, 0xEC, 0x83, 0x3D]);
pub type Painted = unsafe extern "C" fn(u32) -> bool;

/// Um pacote de texturas pelo número dele, como o jogo faz nas cenas (`cdecl`: o número, 0).
pub const PACK: Place = (0x0055_8AB0, &[0x55, 0x8B, 0xEC, 0x8B, 0x0D]);
pub type Pack = unsafe extern "C" fn(u32, u32);
/// Os pacotes na memória: em cada um, o número e se está pronto.
pub const PACKS: u64 = 0x00CB_D930;
pub const PACK_SIZE: u64 = 12;
pub const PACK_ID: u64 = 4;
pub const PACK_READY: u64 = 0xB;
pub const PACK_COUNT: u64 = 0x40;

/// Onde uma linha bate no chão, numa parede ou num objeto (`thiscall`: o mapa sólido, de, até, onde bateu, para onde a face olha, 0, 0).
/// Devolve zero quando passa livre.
pub const RAY: Place = (
    0x0019_4160,
    &[0x55, 0x8B, 0xEC, 0x8B, 0x45, 0x10, 0x56, 0x8B, 0x75, 0x14],
);
pub type Ray = unsafe extern "thiscall" fn(
    u32,
    *const [f32; 3],
    *const [f32; 3],
    *mut [f32; 3],
    *mut [f32; 3],
    u32,
    u32,
) -> u32;
pub const SOLIDS: u64 = 0x007F_9A7C;

/// Um personagem novo na sala (`thiscall`: a lista, o tipo).
pub const NEW: Place = (
    0x001B_23F0,
    &[
        0x55, 0x8B, 0xEC, 0x56, 0x57, 0x8B, 0xF9, 0x8B, 0x47, 0x08, 0x48,
    ],
);
pub type New = unsafe extern "thiscall" fn(u32, u32) -> u32;
/// O modelo e os ossos dele (`thiscall`: personagem, modelo, texturas).
pub const DRESS: Place = (
    0x0025_EBA0,
    &[0x55, 0x8B, 0xEC, 0x56, 0x57, 0x8B, 0x7D, 0x08],
);
pub type Dress = unsafe extern "thiscall" fn(u32, u32, u32) -> u32;
/// Mais uma peça (`thiscall`: a lista, modelo, texturas), e pô-la no corpo (`thiscall`: personagem, peça).
pub const PIECE: Place = (0x0025_E780, &[0x55, 0x8B, 0xEC, 0x56, 0x6A, 0x00, 0xE8]);
pub type Piece = unsafe extern "thiscall" fn(u32, u32, u32) -> u32;
pub const WEAR: Place = (
    0x0025_C5B0,
    &[0x55, 0x8B, 0xEC, 0x8B, 0x81, 0x5C, 0x01, 0x00, 0x00, 0x85],
);
pub type Wear = unsafe extern "thiscall" fn(u32, u32);
/// Tira uma peça do corpo e a devolve (`thiscall`: personagem, peça).
pub const DROP: Place = (
    0x0025_CA10,
    &[0x55, 0x8B, 0xEC, 0x8B, 0x81, 0x5C, 0x01, 0x00, 0x00, 0x56],
);
/// Um movimento (`cdecl`: personagem, onde ele fica, os quadros, os tempos, quadros de mistura, modo, começo, mais um).
pub const MOTION: Place = (0x0026_11A0, &[0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x5C, 0xA1]);
pub type Motion = unsafe extern "C" fn(u32, u32, u32, u32, u32, u32, f32, u32) -> i32;
/// Um quadro do movimento: a pose e as matrizes (`cdecl`: personagem, zero).
pub const MOVE: Place = (0x0026_2B90, &[0x55, 0x8B, 0xEC, 0x81, 0xEC, 0x38, 0x01]);
pub type Move = unsafe extern "C" fn(u32, u32) -> i32;
/// O lugar de cada osso no mundo, pelo do osso de que ele sai (`thiscall`: personagem).
pub const JOIN: Place = (
    0x0025_BED0,
    &[0x55, 0x8B, 0xEC, 0x81, 0xEC, 0x80, 0x00, 0x00, 0x00, 0xA1],
);
pub type Join = unsafe extern "thiscall" fn(u32);

pub const ALL: [(Place, &str); 14] = [
    (LOAD, "ler um arquivo"),
    (POLL, "se o arquivo foi lido"),
    (PAINT, "ler as texturas"),
    (PACK, "ler um pacote de texturas"),
    (RAY, "onde há chão e parede"),
    (PAINTED, "se as texturas estão prontas"),
    (NEW, "um personagem novo"),
    (DRESS, "o modelo de um personagem"),
    (PIECE, "uma peça de modelo"),
    (WEAR, "vestir uma peça"),
    (DROP, "tirar uma peça"),
    (MOTION, "começar um movimento"),
    (MOVE, "um quadro do movimento"),
    (JOIN, "o lugar dos ossos"),
];

/// A função num lugar já conferido, com a assinatura de `F`.
pub fn function<F: Copy>(place: Place) -> F {
    let at = (module_base() + place.0) as usize;
    assert_eq!(size_of::<F>(), size_of::<usize>());
    // SAFETY: `F` é sempre um ponteiro para função, do tamanho conferido acima.
    unsafe { std::mem::transmute_copy(&at) }
}

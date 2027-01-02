//! A cabeça do personagem da pessoa: onde ela está neste quadro, no esqueleto que o jogo anima (Havok), para a vista do VR ficar presa a ela; e
//! escondida no corpo que ele desenha, para o capacete não tapar a vista.

use std::sync::Once;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};

use mb_loader::memory::{Memory, ProcessMemory, f32_at, module_base};
use mb_vr::math::Vec3;

use crate::world::CHR_MODULES;
use crate::{awake, worn};

/// Quem anima o corpo (`SprjChrBehaviorModule`), nele quem recebe a pose, e nele a pose (`hkaPose`).
const MODULE_BEHAVIOR: u64 = 0x28;
const IMPORTER: u64 = 0x28;
const POSE: u64 = 0x38;
/// Na pose: o esqueleto, e as juntas em relação ao corpo.
const POSE_MODEL: u64 = 0x18;
/// No esqueleto: os ossos (nome e mais 8 bytes cada) e quantos são.
const BONES: u64 = 0x28;
const BONE_SIZE: u64 = 16;
const MOST_BONES: u32 = 512;
/// Uma junta do Havok (lugar, giro e tamanho) ou uma matriz do corpo desenhado (três linhas): doze números.
const JOINT_SIZE: u64 = 48;
const NAME: &[u8; 5] = b"Head\0";
/// Os que levam as armas.
const LEFT_ARM: &[u8] = b"L_Weapon\0";
const RIGHT_ARM: &[u8] = b"R_Weapon\0";
/// Com zero, as contas de quem desenha poderiam dividir por ele.
const HIDDEN: f32 = 0.001;

/// O corpo desenhado, com a armadura (`ChrAsmModel`), no personagem.
const CHR_DRAWN: u64 = 0x20B0;
/// Nele: o modelo, e nele os dados, com quantos ossos são e a lista deles (o nome de cada um, em UTF-16).
const DRAWN_MODEL: u64 = 0x10;
const MODEL_DATA: u64 = 0x08;
const DATA_BONES: u64 = 0x18;
const DATA_LIST: u64 = 0x20;
const LIST_SIZE: u64 = 0x30;
const LIST_NAME: u64 = 0x20;
/// As duas listas de matrizes que o jogo desenha, uma por osso.
const DRAWN_LISTS: [u64; 2] = [0x60, 0x78];
/// Monta essas listas a cada quadro (`Util_ApplyChrMdlMtxAndBodyScale`).
const DRESS: u64 = 0xC3_7670;
const DRESS_CODE: [u8; 16] = [
    0x48, 0x8B, 0xC4, 0x48, 0x89, 0x58, 0x08, 0x48, 0x89, 0x68, 0x10, 0x48, 0x89, 0x70, 0x18, 0x48,
];
type Dress = unsafe extern "system" fn(usize, usize, usize, usize, usize, usize, usize);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// O corpo desenhado que fica sem cabeça; 0 = nenhum.
static HEADLESS: AtomicU64 = AtomicU64::new(0);

/// O esqueleto em que a cabeça já foi procurada, e o número dela mais um; 0 = não tem.
static KNOWN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn bone<M: Memory>(m: &M, skeleton: u64) -> Option<u64> {
    let count = m.u32(skeleton + BONES + 8).filter(|n| *n <= MOST_BONES)?;
    let bones = m.ptr(skeleton + BONES)?;
    (0..u64::from(count)).find(|i| {
        // O Havok marca o último bit dos textos que são dele.
        let name = m.u64(bones + i * BONE_SIZE).map(|p| p & !1);
        name.and_then(|p| m.array(p)).as_ref() == Some(NAME)
    })
}

/// A junta da cabeça, em relação ao corpo.
fn joint<M: Memory>(m: &M, chr: u64) -> Option<u64> {
    let behavior = m.ptr(m.ptr(chr + CHR_MODULES)? + MODULE_BEHAVIOR)?;
    let pose = m.ptr(behavior + IMPORTER)? + POSE;
    let skeleton = m.ptr(pose)?;
    if KNOWN[0].load(Acquire) != skeleton {
        KNOWN[1].store(bone(m, skeleton).map_or(0, |i| i + 1), Release);
        KNOWN[0].store(skeleton, Release);
    }
    let which = KNOWN[1].load(Acquire).checked_sub(1)?;
    let count = m.u32(pose + POSE_MODEL + 8)?;
    (which < u64::from(count)).then_some(m.ptr(pose + POSE_MODEL)? + which * JOINT_SIZE)
}

/// Onde está a cabeça, a partir dos pés e com o corpo virado para a frente, nos nossos eixos. Os modelos do jogo olham para -Z, com a esquerda
/// em +X.
pub fn place<M: Memory>(m: &M, chr: u64) -> Option<Vec3> {
    let model = joint(m, chr)?;
    let all = m.block(model, 12)?;
    let at = |i: usize| f32_at(&all, i * 4);
    let found = Vec3::new(-at(0)?, at(1)?, at(2)?);
    // Um corpo de gente: fora disto, a leitura é outra coisa.
    (found.is_finite() && found.length() < 3.0).then_some(found)
}

/// O corpo desenhado de um personagem.
pub fn drawn<M: Memory>(m: &M, chr: u64) -> Option<u64> {
    m.ptr(chr + CHR_DRAWN)
}

/// O personagem que fica sem cabeça deste quadro em diante; `None` = todos a têm.
pub fn hide(m: &ProcessMemory, chr: Option<u64>) {
    let drawn = chr.and_then(|c| m.ptr(c + CHR_DRAWN)).unwrap_or(0);
    if HEADLESS.swap(drawn, AcqRel) == 0 && drawn != 0 {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            awake::hook(
                module_base() + DRESS,
                DRESS_CODE,
                dress as Dress as usize,
                &ORIGINAL,
            );
        });
    }
}

/// O número de um osso no corpo desenhado.
fn drawn_bone<M: Memory>(m: &M, drawn: u64, wanted: &[u8]) -> Option<u64> {
    let data = m.ptr(m.ptr(drawn + DRAWN_MODEL)? + MODEL_DATA)?;
    let count = m.u32(data + DATA_BONES).filter(|n| *n <= MOST_BONES)?;
    let list = m.ptr(data + DATA_LIST)?;
    (0..u64::from(count)).find(|i| {
        // Os textos não ficam alinhados, e `ptr` os recusaria.
        let name = m.u64(list + i * LIST_SIZE + LIST_NAME);
        let name = name.and_then(|p| m.block(p, wanted.len() * 2));
        name.is_some_and(|n| {
            n.iter().step_by(2).eq(wanted) && n.iter().skip(1).step_by(2).all(|b| *b == 0)
        })
    })
}

/// A matriz encolhida até virar um ponto, no lugar em que estava.
fn shrunk(matrix: &[u8; JOINT_SIZE as usize]) -> [u8; JOINT_SIZE as usize] {
    let mut all = *matrix;
    for (i, number) in all.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        // O quarto número de cada linha é o lugar.
        if i % 4 != 3 {
            *number = (f32::from_le_bytes(*number) * HIDDEN).to_le_bytes();
        }
    }
    all
}

unsafe extern "system" fn dress(
    drawn: usize,
    place: usize,
    now: usize,
    last: usize,
    other: usize,
    order: usize,
    sizes: usize,
) {
    // SAFETY: a função do jogo, com os argumentos dele.
    unsafe {
        std::mem::transmute::<usize, Dress>(ORIGINAL.load(Acquire))(
            drawn, place, now, last, other, order, sizes,
        );
    }
    let drawn = drawn as u64;
    if HEADLESS.load(Acquire) != drawn {
        return;
    }
    /// O corpo em que os ossos já foram procurados, e o número de cada um mais um.
    static FOUND: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
    let m = &ProcessMemory;
    let Some(model) = m.ptr(drawn + DRAWN_MODEL) else {
        return;
    };
    if FOUND[0].load(Acquire) != model {
        for (to, name) in FOUND[1..].iter().zip([&NAME[..], LEFT_ARM, RIGHT_ARM]) {
            to.store(drawn_bone(m, drawn, name).map_or(0, |i| i + 1), Release);
        }
        FOUND[0].store(model, Release);
    }
    let bone = |i: usize| FOUND[i].load(Acquire).checked_sub(1);
    worn::place(m, drawn, [bone(2), bone(3)]);
    let Some(which) = FOUND[1].load(Acquire).checked_sub(1) else {
        return;
    };
    for list in DRAWN_LISTS {
        let at = m.ptr(drawn + list).map(|l| l + which * JOINT_SIZE);
        if let Some((at, matrix)) = at.and_then(|at| Some((at, m.array(at)?))) {
            m.write(at, &shrunk(&matrix));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn the_head_is_found_by_its_name() {
        let m = Fake::new(0x1000);
        let (skeleton, bones, names) = (BASE, BASE + 0x100, BASE + 0x200);
        m.put(skeleton + BONES, &bones.to_le_bytes());
        m.put(skeleton + BONES + 8, &3u32.to_le_bytes());
        for (i, name) in [&b"Neck\0"[..], b"Head\0", b"HeadX\0"].iter().enumerate() {
            let at = names + i as u64 * 16;
            m.put(at, name);
            m.put(bones + i as u64 * BONE_SIZE, &(at | 1).to_le_bytes());
        }
        assert_eq!(bone(&m, skeleton), Some(1));
        m.put(names + 16, b"Hand\0");
        assert_eq!(bone(&m, skeleton), None);
    }

    #[test]
    fn the_drawn_head_is_found_by_its_name_and_shrinks_in_its_place() {
        let m = Fake::new(0x1000);
        let (drawn, model, data) = (BASE, BASE + 0x100, BASE + 0x200);
        let (list, names) = (BASE + 0x300, BASE + 0x500);
        m.pointer(drawn + DRAWN_MODEL, model);
        m.pointer(model + MODEL_DATA, data);
        m.put(data + DATA_BONES, &3u32.to_le_bytes());
        m.pointer(data + DATA_LIST, list);
        for (i, name) in ["Neck\0", "HeadX\0", "Head\0"].iter().enumerate() {
            let at = names + 4 + i as u64 * 0x20;
            let wide: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            m.put(at, &wide);
            m.pointer(list + i as u64 * LIST_SIZE + LIST_NAME, at);
        }
        assert_eq!(drawn_bone(&m, drawn, NAME), Some(2));

        let mut matrix = [0; 48];
        for (i, to) in matrix.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *to = (i as f32).to_le_bytes();
        }
        let small = shrunk(&matrix);
        let at = |i: usize| f32_at(&small, i * 4).unwrap();
        assert_eq!([at(3), at(7), at(11)], [3.0, 7.0, 11.0]);
        assert!((0..12).filter(|i| i % 4 != 3).all(|i| at(i) < 0.02));
    }
}

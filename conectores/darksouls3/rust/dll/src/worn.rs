//! Em VR, as armas da pessoa que não estão nas mãos aparecem no corpo, no lugar em que a mão as pega (`carry.rs`).
//!
//! O corpo desenhado (`ChrAsmModel`) tem lugar para as seis armas, com quatro peças cada, e o jogo já carrega todas; só não cria as que não
//! estão escolhidas. Aqui ele as cria, pela função dele, como cria a arma da outra mão quando a pessoa empunha uma só com as duas: presas a um
//! ponto do corpo. Depois cada uma vai para o lugar dela, pela pose da própria peça. Fora do VR o jogo volta a não criá-las.
//! Nada muda no equipamento, no save nem no que os amigos veem.

use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory, f32_at, module_base};
use mb_vr::math::Pose;
use mb_vr_hands::belt::EACH;

use crate::{awake, objects, params};

/// Monta as peças de uma arma: o corpo desenhado, as armas da pessoa, outro, os arquivos da arma, e qual das seis.
const BUILD: u64 = 0xC3_9B50;
const BUILD_CODE: [u8; 16] = [
    0x4C, 0x89, 0x4C, 0x24, 0x20, 0x4C, 0x89, 0x44, 0x24, 0x18, 0x48, 0x89, 0x54, 0x24, 0x10, 0x55,
];
/// Onde está um ponto do corpo no mundo: o corpo desenhado, a resposta, o número do ponto, sempre 1.
const POINT: u64 = 0xC4_4820;
const POINT_CODE: [u8; 16] = [
    0x48, 0x8B, 0xC4, 0x55, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48, 0x8D, 0x68, 0xA1,
];
/// Copia uma pose para outra, com lugar para os ossos dela.
const COPY: u64 = 0xD3_3CD0;
const COPY_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x08, 0x48, 0x89, 0x74, 0x24, 0x10, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x48,
];
type Build = unsafe extern "system" fn(usize, usize, usize, usize, usize);
type Point = unsafe extern "system" fn(usize, *mut Room, i32, i32) -> i32;
type Copy = unsafe extern "system" fn(usize, usize);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// Nas armas da pessoa: a escolhida de cada mão. O bloco inteiro cabe nisto.
const CHOSEN: usize = 0x0C;
const ARMS: usize = 0x200;
/// No corpo desenhado: o lugar dele no mundo, a pose, como ele segura as armas, as peças e, por peça, onde ela está presa e a pose dela.
const WORLD: u64 = 0x20;
const DRAWN_POSE: u64 = 0x50;
const GRASP: u64 = 0x410;
const PIECES: u64 = 0x2A8;
const HELD: u64 = 0xD8;
const HELD_SIZE: u64 = 0x50;
const POSES: u64 = 0xE0;
const POSE_SIZE: u64 = 0x18;
/// O que mudou, para quem desenha: as poses das peças e o jeito de prendê-las.
const CHANGED: u64 = 0xF8;
const NEWS: u64 = 0x40_0000 | 0x20_0000;
/// Segurar assim = nenhuma arma nas mãos: o jogo prende a peça no corpo.
const PUT_AWAY: u32 = 0;
/// Em onde ela está presa: o modelo, o jeito (2 = a um ponto do corpo; 0x80 = tem pose própria) e o ponto.
const HELD_MODEL: u64 = 0x10;
const HELD_WAY: u64 = 0x38;
const TO_A_POINT: u8 = 2;
const OWN_POSE: u8 = 0x80;
const HELD_POINT: u64 = 0x3A;
/// No modelo, a pose de repouso. Numa pose: se cada osso conta do de cima (0) ou do modelo, quantos são e as matrizes.
const MODEL_REST: u64 = 0x48;
const POSE_KIND: u64 = 0x08;
const POSE_COUNT: u64 = 0x0C;
const POSE_LIST: u64 = 0x10;
/// Um arco tem setenta.
const MOST_BONES: u32 = 256;
/// A primeira peça de cada uma das três armas, da mão esquerda e da direita, e quantas são por arma.
const FIRST: [[u64; EACH]; 2] = [[7, 11, 15], [19, 23, 27]];
const PARTS: u64 = 4;
/// Na linha da arma, a dos lugares dela; e, nesta, o ponto do corpo da primeira peça na mão direita e, depois, na esquerda.
const WEAPON_PLACES: u64 = 0x170;
const PLACES_HAND: u64 = 0x04;
/// Sem notícia das mãos por este tempo, as armas voltam a ser só do jogo.
const FRESH: Duration = Duration::from_millis(500);

/// Uma matriz do jogo: três linhas, com o lugar no fim de cada uma.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place([[f32; 4]; 3]);

#[repr(align(16))]
struct Room([f32; 16]);

impl Place {
    #[cfg(test)]
    const SAME: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);

    /// De uma pose nos eixos do jogo.
    fn of(pose: Pose) -> Self {
        let [x, y, z, _] = pose.to_matrix().0;
        Self([x, y, z])
    }

    fn read<M: Memory>(m: &M, at: u64) -> Option<Self> {
        let raw = m.array::<48>(at)?;
        let n = |i: usize| f32_at(&raw, i * 4).unwrap_or(f32::NAN);
        let all = Self([0, 1, 2].map(|r| [0, 1, 2, 3].map(|c| n(r * 4 + c))));
        all.is_sound().then_some(all)
    }

    fn is_sound(&self) -> bool {
        self.0.iter().flatten().all(|v| v.is_finite())
    }

    fn raw(&self) -> Vec<u8> {
        let all = self.0.iter().flatten();
        all.flat_map(|v| v.to_le_bytes()).collect()
    }

    fn then(&self, o: &Self) -> Self {
        let (a, b) = (&self.0, &o.0);
        Self([0, 1, 2].map(|r| {
            [0, 1, 2, 3].map(|c| {
                let sum: f32 = (0..3).map(|i| a[r][i] * b[i][c]).sum();
                sum + if c == 3 { a[r][3] } else { 0.0 }
            })
        }))
    }

    /// `None` = ela achata tudo, e não tem volta.
    fn back(&self) -> Option<Self> {
        let m = &self.0;
        let minor = |r: usize, c: usize| {
            let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
            let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let whole: f32 = (0..3).map(|c| m[0][c] * minor(0, c)).sum();
        if whole.abs() < 1e-9 {
            return None;
        }
        let turn = [0, 1, 2].map(|r| [0, 1, 2].map(|c| minor(c, r) / whole));
        Some(Self([0, 1, 2].map(|r| {
            let t: [f32; 3] = turn[r];
            let at: f32 = (0..3).map(|i| t[i] * m[i][3]).sum();
            [t[0], t[1], t[2], -at]
        })))
    }
}

/// Onde vai cada arma que não está na mão: o osso que a levaria, a partir do corpo, nos eixos do jogo.
pub type Wanted = [[Option<Pose>; EACH]; 2];

struct Now {
    at: Instant,
    wanted: Wanted,
    codes: [[u32; EACH]; 2],
    /// Do osso da mão ao ponto em que a arma se prende, por mão e ponto: não muda num corpo.
    grips: HashMap<(usize, i32), Place>,
    drawn: u64,
}

static NOW: Mutex<Option<Now>> = Mutex::new(None);
/// O corpo desenhado da pessoa, com alguma arma a mostrar; 0 = nenhum.
static DRAWN: AtomicU64 = AtomicU64::new(0);
/// Por arma: que peças estão no lugar, para quem testa.
#[cfg(debug_assertions)]
static TOLD: Mutex<String> = Mutex::new(String::new());

/// A cada quadro, com a vista nos olhos.
pub fn wear(drawn: u64, wanted: Wanted, codes: [[u32; EACH]; 2]) {
    start();
    let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    let old = now.take().filter(|n| n.drawn == drawn);
    let grips = old.map(|n| n.grips).unwrap_or_default();
    *now = Some(Now {
        at: Instant::now(),
        wanted,
        codes,
        grips,
        drawn,
    });
    let some = wanted.iter().flatten().any(Option::is_some);
    DRAWN.store(if some { drawn } else { 0 }, Release);
}

/// A vista saiu dos olhos.
pub fn rest() {
    DRAWN.store(0, Release);
}

fn is_wanted(drawn: u64, hand: usize, n: usize) -> bool {
    if drawn == 0 || DRAWN.load(Acquire) != drawn {
        return false;
    }
    let now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    let now = now.as_ref().filter(|n| n.at.elapsed() < FRESH);
    now.and_then(|now| *now.wanted.get(hand)?.get(n)?).is_some()
}

unsafe extern "system" fn build(drawn: usize, arms: usize, c: usize, files: usize, which: usize) {
    let m = &ProcessMemory;
    // SAFETY: gravado antes de o gancho existir.
    let game = unsafe { std::mem::transmute::<usize, Build>(ORIGINAL.load(Acquire)) };
    let ours = || {
        let (hand, n) = (
            m.u32(which as u64)? as usize,
            m.u32(which as u64 + 4)? as usize,
        );
        is_wanted(drawn as u64, hand, n).then_some(())?;
        let all = m.array::<ARMS>(arms as u64)?;
        let chosen = CHOSEN + hand * 4;
        let now = all[chosen..chosen + 4].try_into().map(u32::from_le_bytes);
        (now.ok()? as usize != n).then_some(())?;
        let copy = COPIES.get(hand)?.get(n)?;
        copy.take(all, hand, n);
        ARMS_AT.store(arms as u64, Release);
        Some((copy.at(), m.u32(drawn as u64 + GRASP)?))
    };
    let Some((copy, grasp)) = ours() else {
        // SAFETY: os argumentos são os do jogo.
        return unsafe { game(drawn, arms, c, files, which) };
    };
    let put = |v: u32| m.write(drawn as u64 + GRASP, &v.to_le_bytes());
    put(PUT_AWAY);
    // SAFETY: as armas são uma cópia das do jogo, que ele só lê e que nunca some; o resto é dele.
    unsafe { game(drawn, copy, c, files, which) };
    put(grasp);
}

/// As armas da pessoa, como se esta fosse a escolhida. A peça guarda onde elas estão e as lê de novo a cada quadro: a cópia fica para sempre.
#[repr(align(16))]
struct Copied(UnsafeCell<[u8; ARMS]>);

// SAFETY: só a linha do jogo que monta o corpo escreve nela; são números soltos, sem nada que dependa de um conjunto deles.
unsafe impl Sync for Copied {}

static COPIES: [[Copied; EACH]; 2] =
    [const { [const { Copied(UnsafeCell::new([0; ARMS])) }; EACH] }; 2];
/// As armas da pessoa, no jogo.
static ARMS_AT: AtomicU64 = AtomicU64::new(0);

impl Copied {
    fn at(&self) -> usize {
        self.0.get().expose_provenance()
    }

    fn take(&self, mut all: [u8; ARMS], hand: usize, n: usize) {
        let chosen = CHOSEN + hand * 4;
        all[chosen..chosen + 4].copy_from_slice(&(n as u32).to_le_bytes());
        // SAFETY: a memória é nossa, e quem a lê na hora vê o número de antes ou o de agora.
        unsafe { self.0.get().write_volatile(all) };
    }
}

/// Onde está um ponto do corpo agora, no mundo.
fn point(drawn: u64, id: i32) -> Option<Place> {
    let mut room = Room([0.0; 16]);
    // SAFETY: função conferida em `start`, na linha do jogo, com o corpo que ele acabou de montar.
    let found = unsafe {
        std::mem::transmute::<usize, Point>((module_base() + POINT) as usize)(
            drawn as usize,
            &raw mut room,
            id,
            1,
        )
    };
    let r = room.0;
    let all = Place([0, 1, 2].map(|i| [r[i * 4], r[i * 4 + 1], r[i * 4 + 2], r[i * 4 + 3]]));
    (found & 0xFF != 0 && all.is_sound()).then_some(all)
}

/// O ponto do corpo em que esta arma se prende quando está na mão.
fn grip_point<M: Memory>(m: &M, code: u32, hand: usize) -> Option<i32> {
    let tables = objects::get(objects::PARAMS)?;
    let weapon = params::weapon(m, tables, code)?;
    let places = params::line(m, tables, params::PLACES, m.u32(weapon + WEAPON_PLACES)?)?;
    let id = m.array::<2>(places + PLACES_HAND + (1 - hand.min(1) as u64) * 2)?;
    Some(i16::from_le_bytes(id).into()).filter(|id| *id > 0)
}

/// Depois de o jogo montar o corpo deste quadro, na linha dele. `bones`: onde estão, no corpo desenhado, os ossos que levam as armas.
pub fn place(m: &ProcessMemory, drawn: u64, bones: [Option<u64>; 2]) {
    if drawn == 0 || DRAWN.load(Acquire) != drawn || ORIGINAL.load(Acquire) == 0 {
        return;
    }
    let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(now) = now.as_mut().filter(|n| n.drawn == drawn) else {
        return;
    };
    let Some(world) = Place::read(m, drawn + WORLD) else {
        return;
    };
    if let Some(all) = m.array::<ARMS>(ARMS_AT.load(Acquire)) {
        for (hand, n) in (0..2).flat_map(|h| (0..EACH).map(move |n| (h, n))) {
            COPIES[hand][n].take(all, hand, n);
        }
    }
    #[cfg(debug_assertions)]
    let mut told = String::new();
    let mut moved = false;
    for (hand, n) in (0..2).flat_map(|h| (0..EACH).map(move |n| (h, n))) {
        let Some(wanted) = now.wanted[hand][n] else {
            continue;
        };
        let code = now.codes[hand][n];
        let mut grip = || {
            let id = grip_point(m, code, hand)?;
            if let Some(known) = now.grips.get(&(hand, id)) {
                return Some(*known);
            }
            let list = m.ptr(drawn + DRAWN_POSE + POSE_LIST)?;
            let bone = world.then(&Place::read(m, list + bones[hand]? * 48)?);
            let new = bone.back()?.then(&point(drawn, id)?);
            now.grips.insert((hand, id), new);
            Some(new)
        };
        let Some(grip) = grip() else { continue };
        let to = world.then(&Place::of(wanted)).then(&grip);
        let did = lay(m, drawn, FIRST[hand][n], to);
        moved |= did.is_some_and(|d| d > 0);
        #[cfg(debug_assertions)]
        {
            use std::fmt::Write as _;
            let _ = writeln!(
                told,
                "mão {hand} arma {n} ({code}): {did:?} peças, em {wanted:.2?}"
            );
        }
    }
    if moved && let Some(news) = m.u64(drawn + CHANGED) {
        m.write(drawn + CHANGED, &(news | NEWS).to_le_bytes());
    }
    #[cfg(debug_assertions)]
    {
        *TOLD.lock().unwrap_or_else(PoisonError::into_inner) = told;
    }
}

/// Leva as peças de uma arma para `to`, no mundo: a primeira fica ali, e as outras a acompanham. Devolve quantas.
fn lay(m: &ProcessMemory, drawn: u64, first: u64, to: Place) -> Option<usize> {
    let held = m.ptr(drawn + HELD)?;
    let stands = |i: u64| {
        m.ptr(drawn + PIECES + i * 8)?;
        let at = held + i * HELD_SIZE;
        m.ptr(at + HELD_MODEL)?;
        let [way] = m.array::<1>(at + HELD_WAY)?;
        (way & 0xF == TO_A_POINT).then_some(())?;
        let id = i16::from_le_bytes(m.array(at + HELD_POINT)?);
        Some((at, way, point(drawn, id.into())?))
    };
    let (_, _, was) = stands(first)?;
    let by = to.then(&was.back()?);
    let mut done = 0;
    for i in first..first + PARTS {
        let Some((at, way, stands)) = stands(i) else {
            continue;
        };
        let change = stands.back()?.then(&by).then(&stands);
        if pose(m, drawn, i, at, &change).is_some() {
            m.write(at + HELD_WAY, &[way | OWN_POSE]);
            done += 1;
        }
    }
    Some(done)
}

/// A pose de uma peça: a de repouso do modelo dela, movida por `change`.
fn pose(m: &ProcessMemory, drawn: u64, i: u64, held: u64, change: &Place) -> Option<()> {
    let rest = m.ptr(held + HELD_MODEL)? + MODEL_REST;
    let pose = m.ptr(drawn + POSES)? + i * POSE_SIZE;
    let count = m
        .u32(rest + POSE_COUNT)
        .filter(|n| (1..=MOST_BONES).contains(n))?;
    if m.u32(pose + POSE_COUNT) != Some(count) {
        // SAFETY: função conferida em `start`; as duas são poses do jogo, lidas agora, na linha dele.
        unsafe {
            std::mem::transmute::<usize, Copy>((module_base() + COPY) as usize)(
                pose as usize,
                rest as usize,
            );
        }
    }
    (m.u32(pose + POSE_COUNT) == Some(count)).then_some(())?;
    let (from, to) = (m.ptr(rest + POSE_LIST)?, m.ptr(pose + POSE_LIST)?);
    // Contados do osso de cima, só o primeiro leva os outros junto.
    let moved = if m.u32(rest + POSE_KIND)? == 0 {
        1
    } else {
        count
    };
    for bone in 0..u64::from(moved) {
        let new = change.then(&Place::read(m, from + bone * 48)?);
        m.write(to + bone * 48, &new.raw());
    }
    Some(())
}

fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let same = |at, code| ProcessMemory.array::<16>(module_base() + at) == Some(code);
        if !same(POINT, POINT_CODE) || !same(COPY, COPY_CODE) {
            tracing::warn!("VR: só a arma empunhada aparece no corpo: esta versão do jogo é outra");
            return;
        }
        let to = build as Build as usize;
        awake::hook(module_base() + BUILD, BUILD_CODE, to, &ORIGINAL);
    });
}

/// Para quem testa: o que foi posto no corpo, e como cada peça está presa.
#[cfg(debug_assertions)]
pub fn told(drawn: u64) -> String {
    use std::fmt::Write as _;
    let m = &ProcessMemory;
    let mut out = TOLD.lock().unwrap_or_else(PoisonError::into_inner).clone();
    for (hand, n) in (0..2).flat_map(|h| (0..EACH).map(move |n| (h, n))) {
        for i in FIRST[hand][n]..FIRST[hand][n] + PARTS {
            let line = || {
                let piece = m.ptr(drawn + PIECES + i * 8);
                let at = m.ptr(drawn + HELD)? + i * HELD_SIZE;
                let model = m.ptr(at + HELD_MODEL)?;
                let way = m.array::<1>(at + HELD_WAY)?;
                let id = i16::from_le_bytes(m.array(at + HELD_POINT)?);
                let rest = model + MODEL_REST;
                let (kind, count) = (m.u32(rest + POSE_KIND), m.u32(rest + POSE_COUNT));
                let own = m.ptr(drawn + POSES)? + i * POSE_SIZE;
                let own = (m.u32(own + POSE_KIND), m.u32(own + POSE_COUNT));
                Some(format!(
                    "peça {i} ({hand},{n}) peça {piece:x?} jeito {way:x?} ponto {id} repouso {kind:?}/{count:?} dela {own:?}"
                ))
            };
            if let Some(line) = line() {
                let _ = writeln!(out, "{line}");
            }
        }
    }
    let _ = writeln!(
        out,
        "corpo: pose {:?}, segura {:?}",
        m.u32(drawn + DRAWN_POSE + POSE_KIND),
        m.u32(drawn + GRASP)
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_vr::math::{Quat, Vec3};

    fn some(x: f32, angle: f32) -> Place {
        let turn = Quat::from_axis_angle(Vec3::new(0.6, 0.0, 0.8), angle);
        Place::of(Pose::new(Vec3::new(x, 1.0, -2.0), turn))
    }

    fn near(a: &Place, b: &Place) -> bool {
        let pairs = a.0.iter().flatten().zip(b.0.iter().flatten());
        pairs.into_iter().all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn a_place_and_the_way_back_are_nothing() {
        let a = some(0.5, 1.1);
        assert!(near(&a.then(&a.back().unwrap()), &Place::SAME));
        assert!(near(&a.back().unwrap().then(&a), &Place::SAME));
        assert!(Place([[0.0; 4]; 3]).back().is_none());
    }

    #[test]
    fn a_pose_moves_a_point_the_same_way() {
        let pose = Pose::new(Vec3::new(1.0, 2.0, 3.0), Quat::from_yaw(0.7));
        let at = Vec3::new(0.3, -0.2, 0.5);
        let way = Place::of(pose).then(&Place([
            [1.0, 0.0, 0.0, at.x],
            [0.0, 1.0, 0.0, at.y],
            [0.0, 0.0, 1.0, at.z],
        ]));
        let to = pose.transform_point(at);
        let got = way.0.map(|r| r[3]);
        assert!(to.distance(Vec3::new(got[0], got[1], got[2])) < 1e-5);
    }

    #[test]
    fn what_hangs_from_a_point_ends_where_it_was_sent() {
        let (point, to) = (some(0.2, 0.4), some(-1.0, 2.0));
        let by = to.then(&point.back().unwrap());
        let own = point.back().unwrap().then(&by).then(&point);
        assert!(near(&point.then(&own), &to));
    }
}

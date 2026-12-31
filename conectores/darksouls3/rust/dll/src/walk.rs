//! Levar um personagem do jogo aonde um script pediu: a cada quadro, depois de a inteligência do jogo decidir para onde ele anda, o
//! nosso rumo entra no lugar do dela. Em linha reta: quem desvia de paredes e buracos é o jogo, e só até certo ponto.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::hooks::VtableHook;
use mb_loader::memory::{Memory, ProcessMemory};

/// A função que decide o movimento, na tabela da classe.
const UPDATE: usize = 9;
// O que ela decide: o rumo no mundo (duas vezes), quanto virar e para onde ficar virado.
const COURSE: [u64; 2] = [0x10, 0xA0];
const TURN: u64 = 0x20;
const FACING: u64 = 0x40;
/// O personagem, os módulos dele e, no dos pedidos de ação, o golpe que a inteligência do jogo quer dar.
const BODY: u64 = 0x2D8;
const MODULES: u64 = 0x1F90;
const REQUESTS: u64 = 0x80;
const STRIKE: u64 = 0x114;
const NO_STRIKE: i32 = -1;
/// Um rumo vale por pouco tempo: se quem manda parar, o jogo volta a decidir sozinho.
const LASTS: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Course {
    /// Para onde, de comprimento 1, ou [`sprint`]; zero = parado, só virado.
    pub ahead: [f32; 2],
    /// O giro do corpo, em radianos do jogo.
    pub yaw: f32,
    /// Não deixa a inteligência do jogo atacar no caminho.
    pub calm: bool,
}

/// A força do rumo de quem dispara; 1 = correndo.
pub static SPRINT: AtomicU32 = AtomicU32::new(2.0f32.to_bits());

pub fn sprint() -> f32 {
    f32::from_bits(SPRINT.load(Relaxed))
}

type Update = unsafe extern "system" fn(usize, f32, usize);

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// Quem já andou por nossa conta desde a última ordem: o jogo só move quem está por perto.
static MOVED: Mutex<Vec<u64>> = Mutex::new(Vec::new());
static COURSES: Mutex<Option<HashMap<u64, (Course, Instant)>>> = Mutex::new(None);

fn courses() -> std::sync::MutexGuard<'static, Option<HashMap<u64, (Course, Instant)>>> {
    COURSES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `who` = quem decide o movimento do personagem.
pub fn steer(who: u64, course: Course) {
    let until = Instant::now() + LASTS;
    courses()
        .get_or_insert_default()
        .insert(who, (course, until));
}

fn moved() -> std::sync::MutexGuard<'static, Vec<u64>> {
    MOVED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Uma ordem nova: ainda não sabemos se o jogo está movendo `who`.
pub fn expect(who: u64) {
    moved().retain(|w| *w != who);
}

pub fn obeyed(who: u64) -> bool {
    moved().contains(&who)
}

fn course_of(who: u64) -> Option<Course> {
    let mut all = courses();
    let (course, until) = *all.as_ref()?.get(&who)?;
    if until < Instant::now() {
        all.as_mut()?.remove(&who);
        return None;
    }
    Some(course)
}

fn bytes(v: [f32; 3]) -> [u8; 16] {
    let mut all = [0; 16];
    for (to, v) in all.as_chunks_mut::<4>().0.iter_mut().zip(v) {
        *to = v.to_le_bytes();
    }
    all
}

/// Quanto falta virar, do giro que o corpo tem neste quadro: medido antes, ele passaria do ponto e voltaria, sem parar.
fn left<M: Memory>(m: &M, who: u64, yaw: f32) -> f32 {
    let now = (m.ptr(who + BODY)).and_then(|chr| crate::world::yaw_now(m, chr));
    let turn = now.map_or(0.0, |now| yaw - now);
    turn.sin().atan2(turn.cos())
}

/// O que gravar, e onde.
fn writes(who: u64, c: Course, turn: f32) -> [(u64, [u8; 16]); 4] {
    let ahead = bytes([c.ahead[0], 0.0, c.ahead[1]]);
    [
        (who + COURSE[0], ahead),
        (who + COURSE[1], ahead),
        (who + TURN, bytes([0.0, turn, 0.0])),
        (who + FACING, bytes([0.0, c.yaw, 0.0])),
    ]
}

fn strike<M: Memory>(m: &M, who: u64) -> Option<u64> {
    let modules = m.ptr(m.ptr(who + BODY)? + MODULES)?;
    Some(m.ptr(modules + REQUESTS)? + STRIKE)
}

unsafe extern "system" fn update(who: usize, seconds: f32, about: usize) {
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    unsafe { std::mem::transmute::<usize, Update>(ORIGINAL.load(Acquire))(who, seconds, about) };
    if crate::spent::still() {
        return;
    }
    let _time = crate::spent::WALK.start();
    if let Some(course) = course_of(who as u64) {
        let turn = left(&ProcessMemory, who as u64, course.yaw);
        for (at, what) in writes(who as u64, course, turn) {
            ProcessMemory.write(at, &what);
        }
        if course.calm
            && let Some(at) = strike(&ProcessMemory, who as u64)
        {
            ProcessMemory.write(at, &NO_STRIKE.to_le_bytes());
        }
        let mut all = moved();
        if !all.contains(&(who as u64)) {
            all.push(who as u64);
        }
    }
    if let Some(at) = strike(&ProcessMemory, who as u64) {
        crate::asks::drive(at - STRIKE, seconds);
    }
}

/// Liga o gancho na classe dos personagens do jogo, uma vez. `table` = a tabela de funções dela.
pub fn start(table: u64) -> Result<(), String> {
    if ORIGINAL.load(Acquire) != 0 {
        return Ok(());
    }
    ProcessMemory
        .ptr(table)
        .ok_or("não achei quem decide o movimento")?;
    let mut object = std::ptr::with_exposed_provenance_mut::<usize>(table as usize);
    // SAFETY: a tabela é do executável do jogo, que nunca sai da memória, e o desvio tem a assinatura da função desta versão.
    unsafe {
        let mut hook = VtableHook::new((&raw mut object).cast(), UPDATE, update as Update as usize)
            .map_err(|e| e.to_string())?;
        ORIGINAL.store(hook.original(), Release);
        hook.install().map_err(|e| {
            ORIGINAL.store(0, Release);
            e.to_string()
        })?;
        std::mem::forget(hook);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_course_is_for_one_and_ends_alone() {
        let course = Course {
            ahead: [0.0, 1.0],
            yaw: 0.5,
            calm: true,
        };
        steer(0x1000, course);
        assert_eq!(course_of(0x1000), Some(course));
        assert_eq!(course_of(0x2000), None);
        std::thread::sleep(LASTS + Duration::from_millis(20));
        assert_eq!(course_of(0x1000), None);
        let all = writes(0x1000, course, 0.1);
        assert_eq!(all[0].0, 0x1010);
        assert_eq!(all[0].1[8..12], 1.0f32.to_le_bytes());
        assert_eq!(all[3].1[4..8], 0.5f32.to_le_bytes());
    }
}

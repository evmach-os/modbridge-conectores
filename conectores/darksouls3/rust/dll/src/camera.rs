//! Virar a câmera: o analógico direito, empurrado até ela chegar. O jogo refaz os ângulos dela a cada quadro, então escrevê-los não
//! adianta, e o controle respeita paredes, mira presa e limites dele.

use std::f32::consts::{PI, TAU};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory, f32_at};

use crate::objects;

const FIELD_CAMERA: u64 = 0x28;
/// A frente e o lugar da câmera.
const AHEAD: u64 = 0x30;

/// Perto o bastante, em radianos.
const CLOSE: f32 = 0.017;
/// Daqui para longe, o analógico vai inteiro.
const FAR: f32 = 0.35;
/// O jogo ignora empurrões menores que isto.
const LEAST: f32 = 0.45;
/// Sem chegar mais perto por este tempo, é o limite da câmera (ou ela está presa num inimigo).
const STUCK: Duration = Duration::from_millis(300);
const LONGEST: Duration = Duration::from_secs(5);
/// Quadros e radianos para notar que a pessoa joga com o eixo invertido.
const NOTICE: u32 = 8;
const WRONG_WAY: f32 = 0.03;

/// Giro para a direita e inclinação para cima, em radianos; 0 olha para +Z.
type Angles = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    Angles(Angles),
    Point([f32; 3]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    There,
    /// Parou antes: o que faltou, em radianos.
    Short(Angles),
}

struct Turn {
    aim: Aim,
    since: Instant,
    /// A menor distância até agora, e quando.
    best: (f32, Instant),
    axes: [Axis; 2],
}

/// Um eixo do analógico: para que lado ele leva, descoberto empurrando.
#[derive(Clone, Copy)]
struct Axis {
    side: f32,
    began: Option<f32>,
    frames: u32,
}

static TURN: Mutex<Option<Turn>> = Mutex::new(None);
static ENDED: Mutex<Option<End>> = Mutex::new(None);
/// O lado de cada eixo, para a próxima vez.
static SIDES: Mutex<[f32; 2]> = Mutex::new([1.0; 2]);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A volta mais curta.
fn short(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}

/// Do contrato (0 = +z, 90 = -x; positivo olha para baixo) para o daqui, e de volta: é a mesma conta.
pub fn turned([yaw, pitch]: [f32; 2]) -> [f32; 2] {
    [-yaw.to_radians(), -pitch.to_radians()]
}

pub fn toward(from: [f32; 3], to: [f32; 3]) -> Angles {
    let [x, y, z] = [0, 1, 2].map(|i| to[i] - from[i]);
    [x.atan2(z), y.atan2(x.hypot(z))]
}

fn read<M: Memory>(m: &M, field: u64) -> Option<(Angles, [f32; 3])> {
    let block = m.block(m.ptr(field + FIELD_CAMERA)? + AHEAD, 32)?;
    let at = |i: usize| f32_at(&block, i * 4).filter(|v| v.is_finite());
    let ahead = [at(0)?, at(1)?, at(2)?];
    Some((toward([0.0; 3], ahead), [at(4)?, at(5)?, at(6)?]))
}

/// Para onde a câmera olha agora e onde ela está.
pub fn now() -> Option<(Angles, [f32; 3])> {
    read(&ProcessMemory, objects::get(objects::FIELD)?)
}

pub fn turn(aim: Aim) {
    let at = Instant::now();
    let axes = lock(&SIDES).map(|side| Axis {
        side,
        began: None,
        frames: 0,
    });
    *lock(&ENDED) = None;
    *lock(&TURN) = Some(Turn {
        aim,
        since: at,
        best: (f32::MAX, at),
        axes,
    });
}

/// O alvo andou.
pub fn follow(point: [f32; 3]) {
    if let Some(t) = lock(&TURN).as_mut() {
        t.aim = Aim::Point(point);
    }
}

pub fn stop() {
    *lock(&TURN) = None;
}

#[cfg(test)]
pub fn finish(end: End) {
    *lock(&ENDED) = Some(end);
}

/// Como terminou o último pedido, uma vez.
pub fn ended() -> Option<End> {
    lock(&ENDED).take()
}

impl Axis {
    /// Quanto empurrar para vencer o que falta.
    fn push(&mut self, left: f32) -> f32 {
        if left.abs() < CLOSE / 2.0 {
            self.began = None;
            return 0.0;
        }
        let began = *self.began.get_or_insert(left);
        self.frames += 1;
        if left.abs() > began.abs() + WRONG_WAY && left * began > 0.0 && self.frames > NOTICE {
            *self = Self {
                side: -self.side,
                began: Some(left),
                frames: 0,
            };
        }
        let strength = LEAST + (1.0 - LEAST) * (left.abs() / FAR).min(1.0);
        strength.copysign(left) * self.side
    }
}

impl Turn {
    fn step(&mut self, (angles, at): (Angles, [f32; 3]), now: Instant) -> Result<[f32; 2], End> {
        let want = match self.aim {
            Aim::Angles(a) => a,
            Aim::Point(p) => toward(at, p),
        };
        let left = [short(want[0] - angles[0]), want[1] - angles[1]];
        let far = left[0].hypot(left[1]);
        if left.iter().all(|v| v.abs() < CLOSE) {
            return Err(End::There);
        }
        if far < self.best.0 - CLOSE / 4.0 {
            self.best = (far, now);
        }
        if now - self.best.1 > STUCK || now - self.since > LONGEST {
            return Err(End::Short(left));
        }
        Ok([self.axes[0].push(left[0]), self.axes[1].push(left[1])])
    }
}

/// O analógico direito deste quadro. Chamado na leitura do controle.
pub fn stick() -> Option<[f32; 2]> {
    let mut turn = lock(&TURN);
    let step = turn.as_mut()?.step(now()?, Instant::now());
    if let Some(t) = turn.as_ref() {
        *lock(&SIDES) = t.axes.map(|a| a.side);
    }
    match step {
        Ok(push) => Some(push),
        Err(end) => {
            *turn = None;
            *lock(&ENDED) = Some(end);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uma câmera de mentira, que anda com o analógico; `sides` = os eixos invertidos ou não.
    fn run(aim: Aim, sides: [f32; 2], top: f32) -> (Angles, End) {
        let start = Instant::now();
        let axis = Axis {
            side: 1.0,
            began: None,
            frames: 0,
        };
        let mut turn = Turn {
            aim,
            since: start,
            best: (f32::MAX, start),
            axes: [axis; 2],
        };
        let mut at = [3.0, 0.0];
        for frame in 0..600 {
            let now = start + Duration::from_millis(16) * frame;
            match turn.step((at, [0.0, 1.0, 0.0]), now) {
                Ok(push) => {
                    at[0] = short(at[0] + push[0] * sides[0] * 0.05);
                    at[1] = (at[1] + push[1] * sides[1] * 0.05).clamp(-top, top);
                }
                Err(end) => return (at, end),
            }
        }
        panic!("não terminou");
    }

    #[test]
    fn it_gets_there_by_the_short_way_even_with_inverted_axes() {
        for sides in [[1.0, 1.0], [-1.0, 1.0], [1.0, -1.0]] {
            let (at, end) = run(Aim::Angles([-3.0, 0.5]), sides, 1.2);
            assert_eq!(end, End::There, "{sides:?}");
            assert!(short(at[0] + 3.0).abs() < CLOSE && (at[1] - 0.5).abs() < CLOSE);
        }
        let (at, end) = run(Aim::Point([10.0, 1.0, 0.0]), [1.0; 2], 1.2);
        assert_eq!(end, End::There);
        assert!((at[0] - PI / 2.0).abs() < CLOSE);
    }

    #[test]
    fn the_limit_of_the_camera_ends_the_turn() {
        let (at, end) = run(Aim::Angles([3.0, 1.5]), [1.0; 2], 0.8);
        assert_eq!(at[1], 0.8);
        assert!(matches!(end, End::Short([_, up]) if (up - 0.7).abs() < 0.01));
    }

    #[test]
    fn the_contract_looks_to_the_same_side() {
        let [yaw, up] = turned([90.0, 30.0]);
        let ahead = toward([0.0; 3], [-1.0, 0.0, 0.0]);
        assert!((yaw - ahead[0]).abs() < 1e-5 && up < 0.0);
    }
}

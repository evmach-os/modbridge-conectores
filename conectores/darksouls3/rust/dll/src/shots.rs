//! As flechas, os virotes e os feitiços da pessoa saem para onde as mãos apontam. Todo projétil nasce de uma função só do jogo, com um
//! pedido que diz de quem ele é, o que é, de onde sai e para onde.

use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering::*};

use mb_loader::memory::{Memory, ProcessMemory, f32_at, module_base};
use mb_vr::hands::HANDS;
use mb_vr::math::{Pose, Quat, Vec3};

use crate::{awake, objects, steady, swings, vr, world};

/// Cria um projétil: (quem cuida deles, onde pôr o número do novo, o pedido).
const CREATE: u64 = 0x98_0F60;
const CREATE_CODE: [u8; 16] = [
    0x40, 0x53, 0x56, 0x57, 0x48, 0x81, 0xEC, 0xB0, 0x08, 0x00, 0x00, 0x48, 0xC7, 0x44, 0x24, 0x58,
];
type Create = unsafe extern "system" fn(usize, usize, usize) -> usize;
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// No pedido: de quem é, que projétil é, e de onde sai: três linhas com os eixos e, no fim de cada uma, o lugar.
const OWNER: u64 = 0x00;
const KIND: u64 = 0x10;
/// O ponto do corpo de que ele sai. Com um, o jogo refaz o lugar e a direção a partir do personagem; sem, vale o que está em `PLACE`.
const POINT: u64 = 0x18;
const NO_POINT: i32 = -1;
const PLACE: u64 = 0x40;

/// Para os testes: de quem é cada projétil que nasceu, qual é, e de que ponto do corpo.
#[cfg(debug_assertions)]
pub static BORN: std::sync::Mutex<Vec<(u32, i32, i32)>> = std::sync::Mutex::new(Vec::new());

unsafe extern "system" fn create(all: usize, out: usize, asked: usize) -> usize {
    #[cfg(debug_assertions)]
    if let Ok(mut born) = BORN.try_lock() {
        let read = |at| ProcessMemory.u32(asked as u64 + at).unwrap_or(0);
        born.push((read(OWNER), read(KIND) as i32, read(POINT) as i32));
        let extra = born.len().saturating_sub(500);
        born.drain(..extra);
    }
    look(asked as u64);
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    unsafe { std::mem::transmute::<usize, Create>(ORIGINAL.load(Acquire))(all, out, asked) }
}

/// O projétil da pessoa passa a sair para onde ela aponta. `None` = fica como o jogo quis.
fn look(asked: u64) -> Option<()> {
    let m = &ProcessMemory;
    let eyes = vr::eyes()?;
    let input = HANDS.read()?;
    let me = m.ptr(objects::get(objects::WORLD)? + world::WORLD_PLAYER)?;
    if m.u32(me + world::CHR_HANDLE) != Some(m.u32(asked + OWNER)?) || steady::is_locked() {
        return None;
    }
    let body = world::being(m, me)?;
    let raw = m.block(asked + PLACE, 48)?;
    let rows: [f32; 12] = std::array::from_fn(|i| f32_at(&raw, i * 4).unwrap_or(f32::NAN));
    if !rows.iter().all(|v| v.is_finite()) {
        return None;
    }
    let front = vr::heading(body.yaw);
    let hands = [0, 1].map(|i| {
        let hand = &input.hands[i];
        let way = swings::crossbow(&input, i).or(hand.aim.map(|a| a.rotation))?;
        let pose = Pose::new(hand.grip?.pose.position, way);
        Some(eyes.place(pose, front))
    });
    // Na besta, como no arco, o lugar de onde o jogo diz que o tiro sai ainda não está pronto: vale o da mão.
    let shoots = shooting(body.doing).and_then(|left| {
        let held = |i: usize| swings::crossbow(&input, i).and(hands[i]);
        if left {
            held(0).or_else(|| held(1))
        } else {
            held(1).or_else(|| held(0))
        }
    });
    let axes = Axes::of(body.yaw);
    let feet = Vec3::new(body.position[0], body.position[1], body.position[2]);
    let from = axes.ours(Vec3::new(rows[3], rows[7], rows[11]) - feet);
    let (from, way) = match swings::bow() {
        // Sem puxar a corda com a mão (pelos botões), vale para onde a mão do arco aponta.
        Some(bow) => {
            let hand = hands[0]?;
            let way = bow.way().map(|w| eyes.way(w, front));
            let way = way.unwrap_or(hand.rotation.rotate(Vec3::FORWARD));
            (hand.position + way * TIP, way)
        }
        None => match shoots {
            Some(hand) => {
                let way = hand.rotation.rotate(Vec3::FORWARD);
                (hand.position + way * TIP, way)
            }
            None => (from, way(hands, from)?),
        },
    };
    let to = axes.game(from) + feet;
    let mut rows = axes.aimed(rows, way);
    [rows[3], rows[7], rows[11]] = [to.x, to.y, to.z];
    let bytes: Vec<u8> = rows.iter().flat_map(|v| v.to_le_bytes()).collect();
    m.write(asked + PLACE, &bytes);
    m.write(asked + POINT, &NO_POINT.to_le_bytes());
    if cfg!(debug_assertions) {
        let kind = m.u32(asked + KIND)? as i32;
        tracing::info!("teste: projétil {kind} de {from:.2?} para {way:.3?}");
    }
    Some(())
}

/// O golpe é o tiro de uma besta? E é o da mão esquerda?
fn shooting(doing: i32) -> Option<bool> {
    (doing / 1_000_000 == i32::from(swings::CROSSBOW))
        .then_some(matches!(doing % 1_000_000 / 1_000, 36..=38))
}

/// A flecha nasce a esta distância da mão do arco.
const TIP: f32 = 0.2;
/// Mais longe que isto das mãos, ele não sai delas: cai do céu, ou brota do chão.
const FAR: f32 = 1.1;

/// Para onde aponta a mão de que sai o que nasce em `from`, tudo a partir do corpo.
fn way(hands: [Option<Pose>; 2], from: Vec3) -> Option<Vec3> {
    let near = hands.into_iter().flatten().min_by(|a, b| {
        let far = |p: &Pose| p.position.distance(from);
        far(a).total_cmp(&far(b))
    })?;
    let ahead = near.rotation.rotate(Vec3::FORWARD);
    (near.position.distance(from) < FAR).then_some(ahead)
}

/// Os eixos de um corpo no mundo do jogo: direita, cima e frente.
struct Axes([Vec3; 3]);

impl Axes {
    fn of(yaw: f32) -> Self {
        let (s, c) = yaw.sin_cos();
        Self([Vec3::new(-c, 0.0, s), Vec3::UP, Vec3::new(-s, 0.0, -c)])
    }

    /// Do mundo do jogo para o corpo, nos nossos eixos.
    fn ours(&self, v: Vec3) -> Vec3 {
        let [right, up, front] = self.0;
        Vec3::new(v.dot(right), v.dot(up), -v.dot(front))
    }

    fn game(&self, v: Vec3) -> Vec3 {
        let [right, up, front] = self.0;
        right * v.x + up * v.y - front * v.z
    }

    /// O que ia para a frente do corpo vai para `way`; o que abria para os lados continua abrindo.
    fn aimed(&self, mut rows: [f32; 12], way: Vec3) -> [f32; 12] {
        let side = Quat::from_yaw((-way.x).atan2(-way.z));
        let up = way.y.clamp(-1.0, 1.0).asin();
        let turn = side * Quat::from_axis_angle(Vec3::RIGHT, up);
        for i in 0..3 {
            let axis = Vec3::new(rows[i], rows[4 + i], rows[8 + i]);
            let to = self.game(turn.rotate(self.ours(axis)));
            [rows[i], rows[4 + i], rows[8 + i]] = [to.x, to.y, to.z];
        }
        rows
    }
}

/// Com o VR ligado. Uma vez só.
pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        awake::hook(
            module_base() + CREATE,
            CREATE_CODE,
            create as Create as usize,
            &ORIGINAL,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) -> bool {
        a.distance(b) < 2e-3
    }

    /// Lido no jogo: um feitiço lançado com o corpo a -33 graus.
    const SEEN: [f32; 12] = [
        -0.839, 0.0, 0.545, 0.067, 0.0, 1.0, 0.0, -56.249, -0.545, 0.0, -0.839, 566.506,
    ];

    #[test]
    fn what_leaves_the_body_goes_where_the_hand_points() {
        let axes = Axes::of((-33.0f32).to_radians());
        let front = |r: [f32; 12]| Vec3::new(r[2], r[6], r[10]);
        assert!(near(axes.ours(front(SEEN)), Vec3::FORWARD), "como o jogo");
        for way in [
            Vec3::FORWARD,
            Vec3::new(0.5, 0.0, -0.8),
            Vec3::new(-0.3, 0.6, -0.7),
        ] {
            let way = way.normalized().unwrap();
            let to = axes.aimed(SEEN, way);
            assert!(near(axes.ours(front(to)), way));
            assert_eq!([to[3], to[7], to[11]], [SEEN[3], SEEN[7], SEEN[11]]);
            // Sem espelhar: a direita continua à direita, no nível do chão.
            assert!(to[4].abs() < 2e-3);
            let right = axes.ours(Vec3::new(to[0], to[4], to[8]));
            assert!(right.dot(way.cross(Vec3::UP)) > 0.0);
        }
    }

    #[test]
    fn a_crossbow_shoots_from_the_hand_that_fired_it() {
        // Lidos no jogo: a da direita, e a mesma com as duas mãos.
        assert_eq!(shooting(46_030_000), Some(false));
        assert_eq!(shooting(46_034_000), Some(false));
        assert_eq!(shooting(46_038_500), Some(true));
        assert_eq!(shooting(23_030_000), None);
    }

    #[test]
    fn a_spell_goes_where_its_hand_points() {
        let at = |x, y, z, yaw| Some(Pose::new(Vec3::new(x, y, z), Quat::from_yaw(yaw)));
        let hands = [at(0.0, 1.4, -0.6, 0.0), at(0.1, 1.4, -0.1, 1.0)];
        let spell = way(hands, Vec3::new(0.15, 1.4, -0.2)).unwrap();
        assert!(near(spell, Quat::from_yaw(1.0).rotate(Vec3::FORWARD)));
        // Um que cai do céu é do jogo.
        assert!(way(hands, Vec3::new(0.0, 6.0, -4.0)).is_none());
    }
}

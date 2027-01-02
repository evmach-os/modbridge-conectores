//! Os braços do personagem vão até as mãos da pessoa. Logo depois de o jogo animar o corpo, e antes de ele desenhar e de contar os golpes,
//! os ossos dos dois braços mudam na própria pose: a arma, o escudo e o acerto vão junto.
//!
//! Os modelos do jogo olham para -Z com a esquerda em +X: espelhados em X, ficam nos nossos eixos, e as contas são as do Kit.

use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, Once, PoisonError};
use std::time::Instant;

use mb_loader::memory::{Memory, ProcessMemory, f32_at, module_base};
use mb_vr::hands::HANDS;
use mb_vr::head::SLOT;
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr_hands::bow::nocked;
use mb_vr_hands::hand::Hand;
use mb_vr_hands::limb::{Arm, Bone, Limb, hanging, model, put};
use mb_vr_hands::mount::Bones;

use crate::{awake, carry, head, objects, screen, swings, vr, world, worn};

/// Gera a pose de um personagem, a cada quadro (recebe o `SprjChrBehaviorModule`).
const ANIMATE: u64 = 0x9A_3960;
const ANIMATE_CODE: [u8; 16] = [
    0x48, 0x8B, 0xC4, 0x55, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48, 0x8D, 0x68, 0xA1,
];
/// Põe em dia as juntas em relação à de cima (`hkaPose::syncLocalSpace`).
const SYNC: u64 = 0x126_C500;
const SYNC_CODE: [u8; 11] = [
    0x4C, 0x8B, 0xDC, 0x53, 0x48, 0x81, 0xEC, 0xB0, 0x00, 0x00, 0x00,
];
type Animate = unsafe extern "system" fn(usize);
type Sync = unsafe extern "system" fn(usize);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// No módulo: de quem é, e quem recebe a pose; neste, a pose.
const MODULE_OWNER: u64 = 0x08;
const IMPORTER: u64 = 0x28;
const POSE: u64 = 0x38;
/// Na pose: as juntas em relação à de cima, quantas são, a marca de cada uma e se as contas em relação ao corpo estão em dia.
const POSE_LOCAL: u64 = 0x08;
const POSE_MARKS: u64 = 0x28;
const POSE_IN_SYNC: u64 = 0x38;
/// A marca de uma junta que o jogo deve refazer em relação ao corpo.
const STALE: u32 = 2;
/// No esqueleto: de quem cada osso sai, os ossos (nome e mais 8 bytes) e a pose de repouso.
const PARENTS: u64 = 0x18;
const BONES: u64 = 0x28;
const BONE_SIZE: u64 = 16;
const REST: u64 = 0x38;
const MOST_BONES: usize = 512;
const JOINT_SIZE: usize = size_of::<Bone>();

/// Em quanto tempo os braços saem da animação para as mãos, e voltam, em segundos.
const EASE: f32 = 0.15;
/// Do osso da mão à palma, onde fica o controle: à frente, e para dentro.
const PALM: f32 = 0.08;
const DEEP: f32 = 0.02;
/// Com a arma nas duas mãos, a esquerda a segura a esta distância da direita, para o lado do pomo.
const APART: f32 = 0.12;
/// Na besta, ela a apoia por baixo, a esta distância à frente da direita e acima dela.
const AHEAD: f32 = 0.24;
const ABOVE: f32 = 0.03;
/// Ela vai ao cabo com a mão da pessoa a menos disto dele, e o solta a mais disto.
const GRABS: f32 = 0.25;
const LETS_GO: f32 = 0.4;

/// Um osso do jogo nos nossos eixos, e de volta.
fn mirrored(mut bone: Bone) -> Bone {
    bone.position[0] = -bone.position[0];
    bone.rotation[1] = -bone.rotation[1];
    bone.rotation[2] = -bone.rotation[2];
    bone
}

fn bones(raw: &[u8]) -> Vec<Bone> {
    let four =
        |b: &[u8], at: usize| std::array::from_fn(|i| f32_at(b, at + i * 4).unwrap_or(f32::NAN));
    (raw.as_chunks::<JOINT_SIZE>().0.iter())
        .map(|b| {
            mirrored(Bone {
                position: four(b, 0),
                rotation: four(b, 16),
                scale: four(b, 32),
            })
        })
        .collect()
}

fn raw(bone: Bone) -> [u8; JOINT_SIZE] {
    let bone = mirrored(bone);
    let mut all = [0; JOINT_SIZE];
    let numbers = (bone.position.iter())
        .chain(&bone.rotation)
        .chain(&bone.scale);
    for (to, v) in all.as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
        *to = v.to_le_bytes();
    }
    all
}

/// O que não muda num esqueleto.
pub struct Skeleton {
    at: u64,
    pub names: Vec<String>,
    pub parents: Vec<i16>,
    sides: [Side; 2],
    /// O peito e o quadril, com o giro de repouso de cada um.
    trunk: [(usize, Quat); 2],
}

struct Side {
    shoulder: usize,
    arm: Arm,
    hand: Hand,
    /// O osso que leva a arma.
    weapon: Option<usize>,
}

impl Skeleton {
    fn read<M: Memory>(m: &M, at: u64) -> Option<Self> {
        let count = m.u32(at + BONES + 8)? as usize;
        if count == 0 || count > MOST_BONES {
            return None;
        }
        let list = m.ptr(at + BONES)?;
        let names: Vec<String> = (0..count as u64)
            .map(|i| {
                // O Havok marca o último bit dos textos que são dele.
                let text = m
                    .u64(list + i * BONE_SIZE)
                    .and_then(|p| m.block(p & !1, 32));
                let text = text.unwrap_or_default();
                let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
                String::from_utf8_lossy(&text[..end]).into_owned()
            })
            .collect();
        let parents = m.block(m.ptr(at + PARENTS)?, count * 2)?;
        let parents: Vec<i16> = (parents.as_chunks::<2>().0.iter())
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let rest = bones(&m.block(m.ptr(at + REST)?, count * JOINT_SIZE)?);
        let whole: Vec<Bone> = (0..count)
            .map(|i| {
                let mut bone = rest[i];
                if let Some(p) = model(&rest, &parents, i) {
                    bone.position = [p.position.x, p.position.y, p.position.z, 1.0];
                    bone.rotation = [p.rotation.x, p.rotation.y, p.rotation.z, p.rotation.w];
                }
                bone
            })
            .collect();
        let side = |letter: char, right: bool| {
            let find = |name: &str| names.iter().position(|n| *n == format!("{letter}_{name}"));
            let wrist = find("Hand")?;
            let mut digits = [wrist; 20];
            for (i, name) in ["Finger0", "Finger01", "Finger02"].iter().enumerate() {
                digits[i] = find(name)?;
            }
            // O jogo não tem os ossos de dentro da palma: no lugar deles, a própria mão.
            for f in 0..4 {
                digits[3 + 4 * f] = wrist;
                for (j, end) in ["", "1", "2"].iter().enumerate() {
                    digits[4 + 4 * f + j] = find(&format!("Finger{}{end}", f + 1))?;
                }
            }
            Some(Side {
                shoulder: find("Clavicle")?,
                arm: [find("UpperArm")?, find("Forearm")?, wrist],
                hand: Hand::find(&whole, &parents, wrist, &digits, right)?,
                weapon: find("Weapon"),
            })
        };
        let sides = [side('L', false)?, side('R', true)?];
        let named = |name: &str| names.iter().position(|n| n == name);
        // O quadril é de onde a coluna sai.
        let hip = usize::try_from(parents[named("Spine")?]).ok()?;
        let still = |i: usize| Some((i, model(&rest, &parents, i)?.rotation));
        let trunk = [still(named("Spine2")?)?, still(hip)?];
        Some(Self {
            at,
            names,
            parents,
            sides,
            trunk,
        })
    }
}

/// O punho do controle (-Z vai pelo cabo, para o lado do polegar) nos eixos de [`Hand`] (direita, frente, polegar para cima). Assim o que
/// a mão segura sai pelo cabo do controle, em qualquer headset.
fn pointing(grip: Quat) -> Quat {
    grip * Quat::from_axis_angle(Vec3::RIGHT, std::f32::consts::PI)
}

/// Leva um braço à mão da pessoa, que está em `place` a partir do corpo. `wrist` = o giro do osso da mão, quando não é o do controle.
fn follow(
    all: &mut [Bone],
    s: &Skeleton,
    which: usize,
    place: Pose,
    wrist: Option<Quat>,
    weight: f32,
) -> Option<()> {
    let side = &s.sides[which];
    let turn = pointing(place.rotation);
    let palm = turn.rotate(Vec3::new(DEEP * side.hand.palm(), PALM, 0.0));
    let hers = side.hand.wrist(turn);
    let wrist = wrist.unwrap_or(hers);
    let palm = (wrist * hers.conjugate()).rotate(palm);
    let to = Pose::new(place.position - palm, wrist);
    let at = |i: usize| model(all, &s.parents, i).map(|p| p.position);
    let pole = hanging(
        at(side.arm[0])?,
        at(s.sides[1 - which].arm[0])?,
        Vec3::UP,
        which == 1,
    );
    let limb = Limb::new(all, side.arm, Some(side.shoulder));
    limb.follow(all, &s.parents, to, pole, weight)
}

/// O lugar da mão esquerda no cabo que a direita segura.
fn pommel(right: Pose) -> Pose {
    let back = right.rotation.rotate(-Vec3::FORWARD) * APART;
    Pose::new(right.position + back, right.rotation)
}

/// Os punhos de quem segura uma besta que aponta para `aim`, com a direita em `at`: a direita como numa pistola, com o polegar para cima, e
/// a esquerda por baixo, com a palma para cima.
fn on_the_crossbow(at: Vec3, aim: Quat) -> [Pose; 2] {
    let quarter = std::f32::consts::FRAC_PI_2;
    let ahead = Vec3::FORWARD * AHEAD + Vec3::UP * ABOVE;
    let back = Vec3::new(0.0, 0.0, 1.0);
    [
        Pose::new(
            at + aim.rotate(ahead),
            aim * Quat::from_axis_angle(back, quarter),
        ),
        Pose::new(at, aim * Quat::from_axis_angle(Vec3::RIGHT, quarter)),
    ]
}

/// Onde fica a mão esquerda numa arma das duas mãos, com a pessoa a segurá-la em `place`. `None` = ela está longe dele, e a mão é livre.
fn on_the_handle(place: Pose, left: Vec3, held: bool) -> Option<Pose> {
    let far = (left - place.position).length();
    (far < if held { LETS_GO } else { GRABS }).then_some(place)
}

#[derive(Default)]
struct State {
    /// A mão esquerda está no cabo da arma da direita.
    both: bool,
    skeleton: Option<Skeleton>,
    /// Um esqueleto em que os braços não foram achados.
    unknown: u64,
    weight: [f32; 2],
    last: Option<Instant>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// O jogo está com os braços: a pessoa sobe, usa algo do cenário, está presa no golpe de alguém ou morreu.
pub fn is_busy(body: &world::Being) -> bool {
    body.held.is_some()
        || body.health[0] <= 0
        || [body.doing, body.shown]
            .iter()
            .any(|d| world::is_scene(*d) || world::is_ladder(*d))
}

fn pose_of<M: Memory>(m: &M, module: u64) -> Option<u64> {
    Some(m.ptr(module + IMPORTER)? + POSE)
}

fn move_arms(m: &ProcessMemory, module: u64, me: u64, body: &world::Being) -> Option<()> {
    let input = HANDS.read();
    let eyes = vr::eyes();
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let state = state.get_or_insert_default();
    let now = Instant::now();
    let passed = (state.last.replace(now)).map_or(1.0, |t| (now - t).as_secs_f32());
    let Some((input, eyes)) = input.zip(eyes) else {
        state.weight = [0.0; 2];
        carry::rest();
        worn::rest();
        return None;
    };
    let pose = pose_of(m, module)?;
    let at = m.ptr(pose)?;
    if state.skeleton.as_ref().is_none_or(|s| s.at != at) && state.unknown != at {
        state.skeleton = Skeleton::read(m, at);
        if state.skeleton.is_none() {
            state.unknown = at;
            tracing::warn!("VR: não achei os braços do personagem: eles ficam com a animação");
        }
    }
    let s = state.skeleton.as_ref().filter(|s| s.at == at)?;
    let sync = module_base() + SYNC;
    if m.array(sync) != Some(SYNC_CODE) {
        return None;
    }
    // SAFETY: função conferida pelo começo, que recebe a pose e só termina as contas dela, na linha em que o jogo acabou de gerá-la.
    unsafe { std::mem::transmute::<usize, Sync>(sync as usize)(pose as usize) };
    let list = m.ptr(pose + POSE_LOCAL)?;
    let count = m.u32(pose + POSE_LOCAL + 8)? as usize;
    if count != s.names.len() {
        return None;
    }
    let mut all = bones(&m.block(list, count * JOINT_SIZE)?);
    let before = all.clone();
    let busy = is_busy(body);
    let two = world::hands_of(m, me)
        .is_some_and(|(_, grasp)| matches!(grasp, world::BOTH_ON_LEFT | world::BOTH_ON_RIGHT));
    // A besta aponta para onde o virote vai, e não para onde o punho do controle aponta.
    let shoots = [0, 1].map(|i| swings::crossbow(&input, i));
    let [left, right] = [0, 1].map(|i| {
        let grip = input.hands[i].grip?.pose;
        Some(shoots[i].map_or(grip, |aim| on_the_crossbow(grip.position, aim)[1]))
    });
    let bow = swings::bow();
    // Com a corda puxada, as mãos ficam longe uma da outra.
    let left = left.map(|l| {
        let turn = bow.map_or(l.rotation, |b| b.held(l.rotation));
        Pose::new(l.position, turn)
    });
    let handle = (right.zip(left).filter(|_| two && bow.is_none())).and_then(|(right, left)| {
        let place = shoots[1].map_or(pommel(right), |aim| on_the_crossbow(right.position, aim)[0]);
        on_the_handle(place, left.position, state.both)
    });
    state.both = handle.is_some();
    // Com a corda puxada, a flecha aponta para onde vai.
    let drawn = bow.filter(|b| b.draws()).and_then(|b| b.way());
    let drawn = drawn.and_then(|way| {
        let [left, right] = [0, 1].map(|i| model(&all, &s.parents, s.sides[i].arm[2]));
        let (left, right) = (left?, right?);
        let way = eyes.way(way, vr::heading(body.yaw));
        nocked(right.rotation, left.position - right.position, way)
    });
    let hands = [handle.or(left), right];
    for (which, hand) in hands.into_iter().enumerate() {
        let seen = hand.filter(|_| !busy);
        let to = if seen.is_some() { 1.0 } else { 0.0 };
        let step = passed / EASE;
        state.weight[which] += (to - state.weight[which]).clamp(-step, step);
        if let Some(grip) = seen {
            let place = eyes.place(grip, vr::heading(body.yaw));
            let wrist = drawn.filter(|_| which == 1);
            follow(&mut all, s, which, place, wrist, state.weight[which]);
        }
    }
    let turn = vr::heading(body.yaw);
    let trunk = s.trunk.map(|(i, rest)| {
        let now = model(&all, &s.parents, i)?;
        let turn = (now.rotation * rest.conjugate()).normalized();
        Some(Pose::new(now.position, turn))
    });
    if let [Some(chest), Some(hip)] = trunk {
        let grip = |i: usize| input.hands[i].grip.map(|g| eyes.place(g.pose, turn));
        let now = carry::Now {
            bones: Bones { chest, hip },
            head: SLOT.read().map(|h| eyes.place(h, turn)),
            hands: [0, 1].map(|i| Some((grip(i)?.position, input.hands[i].squeeze))),
            acting: busy || screen::has_menu(),
        };
        let put = carry::step(me, &now);
        // Antes de a empunhada sair da mão: as outras se prendem como ela na mão.
        if let Some(drawn) = head::drawn(m, me) {
            let lies = |which: usize, at: Pose| {
                let at = lying(&all, &s.sides[which], at)?;
                Some(Pose::new(
                    Vec3::new(-at.position.x, at.position.y, at.position.z),
                    Quat::new(at.rotation.x, -at.rotation.y, -at.rotation.z, at.rotation.w),
                ))
            };
            let others = [0, 1].map(|i| put.others[i].map(|at| lies(i, at?)));
            worn::wear(drawn, others, put.codes);
        }
        for (side, at) in s.sides.iter().zip(put.stowed) {
            if let Some(at) = at {
                stow(&mut all, &s.parents, side, at);
            }
        }
        for (i, shield) in carry::shields().into_iter().enumerate() {
            if let Some(at) = grip(i).filter(|_| shield && !busy) {
                let side = at.rotation.rotate(Vec3::RIGHT);
                upright(&mut all, &s.parents, &s.sides[i], side, state.weight[i]);
            }
        }
    }
    write(m, pose, list, &before, &all, &s.parents)
}

/// Com zero, as contas de quem desenha poderiam dividir por ele.
const UNSEEN: f32 = 0.001;

/// O jogo prende o escudo com a ponta para o lado dos dedos: no corpo dele o braço fica caído. Quem joga ergue o braço, e ele ficaria de
/// ponta-cabeça: aqui o topo vai para o lado do polegar. `side`: a direita da mão; `part`: quanto o braço já é o da pessoa.
fn upright(all: &mut [Bone], parents: &[i16], held: &Side, side: Vec3, part: f32) -> Option<()> {
    let weapon = held.weapon?;
    let now = model(all, parents, weapon)?;
    let turn = Quat::from_axis_angle(side, std::f32::consts::PI * part);
    put(
        all,
        parents,
        weapon,
        Pose::new(now.position, turn * now.rotation),
    )
}

/// O osso que leva a arma desta mão, se uma mão a segurasse em `at`.
fn lying(all: &[Bone], side: &Side, at: Pose) -> Option<Pose> {
    let [x, y, z, w] = all[side.weapon?].rotation;
    let wrist = side.hand.wrist(pointing(at.rotation));
    Some(Pose::new(at.position, wrist * Quat::new(x, y, z, w)))
}

/// A arma sai da mão e vai para `at`, como se uma mão a segurasse ali.
fn stow(all: &mut [Bone], parents: &[i16], side: &Side, at: Pose) -> Option<()> {
    let weapon = side.weapon?;
    put(all, parents, weapon, lying(all, side, at)?)?;
    if carry::is_hidden() {
        all[weapon].scale = [UNSEEN; 4];
    }
    Some(())
}

/// Escreve os ossos que mudaram, e marca o que sai deles para o jogo refazer.
fn write(
    m: &ProcessMemory,
    pose: u64,
    list: u64,
    before: &[Bone],
    all: &[Bone],
    parents: &[i16],
) -> Option<()> {
    let marks = m.ptr(pose + POSE_MARKS)?;
    let mut stale = vec![false; all.len()];
    for (i, bone) in all.iter().enumerate() {
        let moved = *bone != before[i];
        let above = usize::try_from(parents[i]).is_ok_and(|p| stale[p]);
        stale[i] = moved || above;
        if moved {
            m.write(list + (i * JOINT_SIZE) as u64, &raw(*bone));
        }
        if stale[i] {
            let mark = marks + i as u64 * 4;
            let now = m.u32(mark)? | STALE;
            m.write(mark, &now.to_le_bytes());
        }
    }
    if stale.contains(&true) {
        m.write(pose + POSE_IN_SYNC, &[0]);
    }
    Some(())
}

unsafe extern "system" fn animate(module: usize) {
    // SAFETY: a função do jogo, com o argumento dele.
    unsafe { std::mem::transmute::<usize, Animate>(ORIGINAL.load(Acquire))(module) };
    let m = &ProcessMemory;
    let me = objects::get(objects::WORLD).and_then(|w| m.ptr(w + world::WORLD_PLAYER));
    let owner = m.ptr(module as u64 + MODULE_OWNER);
    let Some(me) = me.filter(|me| Some(*me) == owner) else {
        return;
    };
    if let Some(body) = world::being(m, me) {
        move_arms(m, module as u64, me, &body);
        swings::each_frame(m, module as u64, &body);
    }
}

/// Com o VR ligado. Uma vez só; sem headset, os braços ficam com a animação.
pub fn start() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        awake::hook(
            module_base() + ANIMATE,
            ANIMATE_CODE,
            animate as Animate as usize,
            &ORIGINAL,
        );
    });
}

/// Os ossos do personagem agora, para quem testa: número, de quem sai, nome, lugar e giro a partir do corpo, nos nossos eixos.
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub fn told(m: &ProcessMemory, chr: u64) -> Option<String> {
    let behavior = m.ptr(m.ptr(chr + world::CHR_MODULES)? + 0x28)?;
    let pose = pose_of(m, behavior)?;
    let list = m.ptr(pose + POSE_LOCAL)?;
    let s = m.ptr(pose)?;
    let count = m.u32(s + BONES + 8)? as usize;
    let all = bones(&m.block(list, count * JOINT_SIZE)?);
    let names = m.ptr(s + BONES)?;
    let parents = m.block(m.ptr(s + PARENTS)?, count * 2)?;
    let parents: Vec<i16> = (parents.as_chunks::<2>().0.iter())
        .map(|b| i16::from_le_bytes(*b))
        .collect();
    let line = |i: usize| {
        let name = m.u64(names + i as u64 * BONE_SIZE);
        let name = name.and_then(|p| m.block(p & !1, 32)).unwrap_or_default();
        let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
        let name = String::from_utf8_lossy(&name[..end]).into_owned();
        let at = model(&all, &parents, i).map(|p| (p.position, p.rotation));
        format!("{i} {} {name} {at:?}", parents[i])
    };
    Some((0..count).map(line).collect::<Vec<_>>().join("\n"))
}

/// Para quem testa: onde o jogo guarda uma junta, e o nome e o lugar dela.
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub fn joint(m: &ProcessMemory, chr: u64, which: usize) -> Option<String> {
    let behavior = m.ptr(m.ptr(chr + world::CHR_MODULES)? + 0x28)?;
    let pose = pose_of(m, behavior)?;
    let by = (which * JOINT_SIZE) as u64;
    let (local, whole) = (m.ptr(pose + POSE_LOCAL)?, m.ptr(pose + 0x18)?);
    let told = told(m, chr)?;
    let line = told.lines().nth(which)?;
    Some(format!("{:x} {:x} {line}", local + by, whole + by))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bone_goes_to_our_axes_and_comes_back_the_same() {
        let bone = Bone {
            position: [1.0, 2.0, 3.0, 0.5],
            rotation: [0.1, 0.2, 0.3, 0.9],
            scale: [1.0, 1.0, 1.0, 0.0],
        };
        assert_eq!(bones(&raw(bone)), [bone]);
        assert_eq!(mirrored(mirrored(bone)), bone);
        assert_eq!(mirrored(bone).position[0], -1.0);
    }

    #[test]
    fn the_left_hand_takes_the_handle_when_it_is_near() {
        // A lâmina em pé: o pomo fica embaixo.
        let up = Quat::from_axis_angle(Vec3::RIGHT, std::f32::consts::FRAC_PI_2);
        let near = |a: Vec3, b: Vec3| a.distance(b) < 1e-5;
        let right = Pose::new(Vec3::new(0.2, 1.2, -0.4), up);
        let near_it = Vec3::new(0.1, 1.05, -0.4);
        let place = on_the_handle(pommel(right), near_it, false).unwrap();
        assert!(near(place.position, Vec3::new(0.2, 1.2 - APART, -0.4)));
        let farther = Vec3::new(-0.1, 1.08, -0.3);
        assert!(on_the_handle(pommel(right), farther, false).is_none());
        assert!(
            on_the_handle(pommel(right), farther, true).is_some(),
            "não solta à toa"
        );
        assert!(on_the_handle(pommel(right), Vec3::new(-0.4, 1.0, -0.2), true).is_none());
    }

    #[test]
    fn a_crossbow_is_held_like_a_pistol_and_rests_on_the_left_palm() {
        let (at, aim) = (Vec3::new(0.2, 1.3, -0.4), Quat::from_yaw(0.5));
        let way = aim.rotate(Vec3::FORWARD);
        let [left, right] = on_the_crossbow(at, aim);
        let near = |a: Vec3, b: Vec3| a.distance(b) < 1e-5;
        // O cano sai pelos nós dos dedos, com o polegar para cima.
        assert!(near(right.rotation.rotate(-Vec3::UP), way));
        assert!(near(right.rotation.rotate(Vec3::FORWARD), Vec3::UP));
        // A palma da esquerda é o lado direito do punho.
        assert!(near(left.rotation.rotate(Vec3::RIGHT), Vec3::UP));
        assert!((left.position - at).dot(way) > 0.2);
    }

    #[test]
    fn the_handle_goes_out_by_the_thumb() {
        let turn = pointing(Quat::IDENTITY);
        let near = |a: Vec3, b: Vec3| a.distance(b) < 1e-5;
        assert!(near(turn.rotate(Vec3::new(0.0, 0.0, 1.0)), Vec3::FORWARD));
        assert!(near(turn.rotate(Vec3::new(0.0, 1.0, 0.0)), -Vec3::UP));
        assert!(near(turn.rotate(Vec3::new(1.0, 0.0, 0.0)), Vec3::RIGHT));
    }
}

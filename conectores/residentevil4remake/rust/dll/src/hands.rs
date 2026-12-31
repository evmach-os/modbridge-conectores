//! As mãos e a arma do personagem vão para onde estão as mãos da pessoa, e o tiro sai do cano. A animação do jogo continua valendo
//! no resto: muda só a pose dos braços, logo antes do desenho.

use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::joints::{Four, Joints, Place, numbers};
use mb_re_types::name::number;
use mb_re_types::object::function;
use mb_re_types::virtuals;
use mb_vr::HandInput;
use mb_vr::hands::{HANDS, WorldView};
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr::runtime::InputState;
use mb_vr_hands::aim::{onto, steady};
use mb_vr_hands::body::Body;
use mb_vr_hands::fingers::{Context as Doing, Live, shape};
use mb_vr_hands::flip::turned;
use mb_vr_hands::gadget::{Did as Lamp, Reach};
use mb_vr_hands::hand::Hand;
use mb_vr_hands::limb::{Bone, Limb, hanging, mix, model, quat, reach_toward};
use mb_vr_hands::slash::Slash;
use mb_vr_hands::torso::Room;
use mb_vr_hands::{mirror, puppet};

use crate::acts::{self, Acts};
use crate::bag::Bag;
use crate::camera::AXES;
use crate::carry::{self, Carry, Holding};
use crate::coop::limbs::{self, Mine};
use crate::grenade::Grenade;
use crate::laser::Laser;
use crate::magazine::Magazine;
use crate::offers::Offers;
use crate::player::Player;
use crate::scope::Scoped;
use crate::torch::Torch;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type GetFour = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;
type Fire = extern "system-unwind" fn(Object, Object, *const Four, *const Four) -> usize;

/// Onde começa cada braço na lista: antes deles, só o peito.
pub const ARM: [usize; 2] = [1, 21];
pub const EACH: usize = 20;
pub const ROOT: u32 = number("root");
const HIP: u32 = number("Hip");
pub const HEAD: u32 = number("Head");
pub const NECK: u32 = number("Neck_0");
pub const SPINE: u32 = number(CHEST);
/// Até onde o corpo gira para o peito ficar de frente.
const TWIST: f32 = 1.0;
/// O pescoço fica pelo menos isto atrás dos olhos: ele joga curvado, e a gola taparia o que está preso no peito.
const ROOM: Room = Room {
    behind: 0.13,
    below: 0.0,
    slack: 0.05,
};
/// O peito, e de cada lado o ombro, o braço e a mão com os dedos; e a junta de cima de cada um, contada dentro do braço.
const CHEST: &str = "Spine_2";
const PARTS: [(&str, Option<usize>); EACH] = [
    ("Shoulder", None),
    ("UpperArm", Some(0)),
    ("Forearm", Some(1)),
    ("Hand", Some(2)),
    ("Thumb1", Some(3)),
    ("Thumb2", Some(4)),
    ("Thumb3", Some(5)),
    ("IndexF1", Some(3)),
    ("IndexF2", Some(7)),
    ("IndexF3", Some(8)),
    ("MiddleF1", Some(3)),
    ("MiddleF2", Some(10)),
    ("MiddleF3", Some(11)),
    ("Palm", Some(3)),
    ("RingF1", Some(13)),
    ("RingF2", Some(14)),
    ("RingF3", Some(15)),
    ("PinkyF1", Some(13)),
    ("PinkyF2", Some(17)),
    ("PinkyF3", Some(18)),
];
/// Polegar, e de cada dedo o osso dentro da palma e as três juntas. Só o anelar e o mínimo têm o osso da palma: ele vale para todos. O último número não é usado.
const DIGITS: [usize; 20] = [
    4, 5, 6, 13, 7, 8, 9, 13, 10, 11, 12, 13, 14, 15, 16, 13, 17, 18, 19, 13,
];
/// Da junta da mão à palma: para a frente e para o lado dela.
const PALM: [f32; 2] = [0.08, 0.02];
/// Mais longe que isto da mão, a arma está guardada.
pub const HELD: f32 = 0.3;
/// A outra mão perto disto de onde a animação a põe na arma a segura também; e solta mais longe.
const JOIN: f32 = 0.12;
const LEAVE: f32 = 0.2;
/// Quanto leva para a arma se assentar na mão quando a animação muda o jeito de segurar.
const SETTLE: f32 = 0.08;
/// Uma mira mais velha que isto não é deste tiro.
const FRESH: Duration = Duration::from_millis(100);

pub struct Hands {
    joints: Joints,
    names: Vec<u32>,
    parents: Vec<i16>,
    body: Get,
    head_updater: Get,
    equipment: Get,
    weapon: Get,
    reloading: Is,
    owner: Get,
    transform: Get,
    is_gun: Is,
    /// No meio de um golpe da faca.
    combating: Is,
    carry: Carry,
    acts: Acts,
    magazine: Magazine,
    /// `None` = falta algo no jogo: a arma atira para onde ele quer, e o resto do VR continua.
    shots: Option<Shots>,
    /// `None` = a granada sai com a velocidade fixa do jogo.
    grenade: Option<Grenade>,
    scoped: Option<Scoped>,
    torch: Option<Torch>,
    /// O que ficou de fora, para o registro.
    pub lacking: Vec<String>,
    weapon_id: Number,
    state: Mutex<State>,
}

/// O tiro pelo cano, e o ponto de onde ele cai.
struct Shots {
    muzzle: [GetFour; 2],
    shells: Get,
    /// O número de `requestFire` na tabela da classe dos tiros.
    fire: i16,
    laser: Laser,
    wall: crate::wall::Wall,
}

/// Uma parte que o VR pode dispensar: se faltar, fica o aviso no lugar dela.
fn optional<T>(what: &str, found: Result<T, String>, lacking: &mut Vec<String>) -> Option<T> {
    found
        .map_err(|e| lacking.push(format!("sem {what}: {e}")))
        .ok()
}

struct State {
    live: [Live; 2],
    /// As mãos do esqueleto, achadas no repouso.
    found: Option<[Hand; 2]>,
    /// Como a arma fica na mão, e quando se viu isso.
    grip: Option<(Quat, Instant)>,
    joined: bool,
    /// A outra mão segura a arma, ou uma peça dela.
    other_full: bool,
    /// A mão que segura a lanterna.
    lamp: Option<usize>,
    /// Canhoto: o que pusemos na outra mão, e como o jogo o prendia.
    lent: Option<Lent>,
    slash: Slash,
    /// Para onde o corpo da pessoa está virado, e quando se viu isso.
    body: Body,
    seen: Option<Instant>,
    /// O corpo do personagem está virado por nós.
    turned: bool,
}

/// De onde sai o próximo tiro.
#[derive(Clone, Copy)]
struct Barrel {
    shells: usize,
    at: Four,
    turn: Four,
    seen: Instant,
}

static BARREL: Mutex<Option<Barrel>> = Mutex::new(None);
/// Os lugares da tabela em que entramos, e a função do jogo que estava em cada um: a pistola, a espingarda e a besta têm classes de tiro
/// diferentes.
static FIRES: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
/// O número de `requestFire` nas tabelas delas.
static FIRE_SLOT: AtomicUsize = AtomicUsize::new(0);

/// A função do jogo que dispara os tiros desta classe.
fn game_fire(shells: Object) -> Option<Fire> {
    let (at, _) = virtuals::entry(shells, FIRE_SLOT.load(Acquire) as i16)?;
    let all = FIRES.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, original) = all.iter().find(|f| f.0 == at)?;
    // SAFETY: gravado antes de `fire` entrar neste lugar, com o que estava nele.
    Some(unsafe { std::mem::transmute::<usize, Fire>(*original as usize) })
}

#[cfg(debug_assertions)]
pub static WHERE: Mutex<String> = Mutex::new(String::new());
#[cfg(debug_assertions)]
pub static FIRED: Mutex<String> = Mutex::new(String::new());

extern "system-unwind" fn fire(
    context: Object,
    shells: Object,
    at: *const Four,
    turn: *const Four,
) -> usize {
    let Some(original) = game_fire(shells) else {
        #[cfg(debug_assertions)]
        crate::carry::note("tiro sem a função do jogo".into());
        return 0;
    };
    let barrel = *BARREL.lock().unwrap_or_else(PoisonError::into_inner);
    let ours = barrel.filter(|b| b.shells == shells.addr() && b.seen.elapsed() < FRESH);
    #[cfg(debug_assertions)]
    if !at.is_null() && !turn.is_null() {
        // SAFETY: os dois vetores que o jogo passou.
        let was = unsafe { (*at, *turn) };
        let ours = ours.map(|b| (b.at.0, b.turn.0));
        let pulled = *crate::pad::PULLED
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let late = pulled.map(|at| at.elapsed().as_millis());
        let what = format!("do jogo {was:?}; do cano {ours:?}; {late:?} ms depois do gatilho");
        crate::carry::note(format!("tiro {what}"));
        crate::shot::fired(shells, barrel.map(|b| (b.at, b.turn)));
        *FIRED.lock().unwrap_or_else(PoisonError::into_inner) = what;
    }
    // Só para os testes: o lugar ou a direção do próprio jogo, para comparar.
    #[cfg(debug_assertions)]
    if let Some(b) = ours {
        let mine = crate::carry::written("tiro.txt");
        let at = if mine.contains("lugar") { at } else { &b.at };
        let turn = if mine.contains("rumo") { turn } else { &b.turn };
        return original(context, shells, at, turn);
    }
    match ours {
        Some(b) => original(context, shells, &b.at, &b.turn),
        None => original(context, shells, at, turn),
    }
}

pub fn pose(p: Place) -> Pose {
    let [x, y, z] = p.position;
    Pose::new(Vec3::new(x, y, z), quat(p.rotation).normalized())
}

pub fn bone(p: Place) -> Bone {
    let [x, y, z] = p.position;
    Bone {
        position: [x, y, z, 1.0],
        rotation: p.rotation,
        scale: [1.0; 4],
    }
}

fn some(o: Object) -> Option<Object> {
    (!o.is_null()).then_some(o)
}

/// Só para os testes: até onde a conta foi.
macro_rules! trace {
    ($($what:tt)*) => {
        #[cfg(debug_assertions)]
        {
            *WHERE.lock().unwrap_or_else(PoisonError::into_inner) = format!($($what)*);
        }
    };
}

/// A arma que no canhoto passamos para a outra mão.
#[derive(Debug, Clone, Copy)]
struct Lent {
    object: usize,
    /// Onde o jogo a prende.
    back: Place,
    /// Onde a pusemos.
    ours: Place,
}

impl Lent {
    /// Ela ainda está onde a pusemos? Se o jogo a prendeu de novo (acabou de ser sacada), vale o lugar dele.
    fn still(&self, object: usize, now: &Place) -> bool {
        let [a, b] = [pose(*now), pose(self.ours)].map(|p| p.position);
        object == self.object && a.distance(b) < 0.05
    }
}

/// O peito e os dois braços, pelos números dos nomes, e a junta de cima de cada um: iguais em todos os personagens de pé.
pub fn arms() -> (Vec<u32>, Vec<i16>) {
    let mut names = vec![CHEST.to_string()];
    let mut parents = vec![-1];
    for (side, first) in ["L", "R"].into_iter().zip(ARM) {
        names.extend(PARTS.map(|(name, _)| format!("{side}_{name}")));
        parents.extend(PARTS.map(|(_, up)| up.map_or(0, |up| (first + up) as i16)));
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    (numbers(&names), parents)
}

/// As mãos de um esqueleto na pose de repouso. `all` = as juntas de [`arms`].
pub fn shapes(
    joints: &Joints,
    parents: &[i16],
    context: Object,
    all: &[Object],
) -> Option<[Hand; 2]> {
    let local: Vec<Bone> = std::iter::once(bone(Place {
        position: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
    }))
    .chain(all[1..].iter().map(|j| bone(joints.rest(context, *j))))
    .collect();
    let rest: Option<Vec<Bone>> = (0..local.len())
        .map(|i| Some(bone(at_place(model(&local, parents, i)?))))
        .collect();
    let rest = rest?;
    let find = |side: usize| {
        let digits = DIGITS.map(|d| ARM[side] + d);
        Hand::find(&rest, parents, ARM[side] + 3, &digits, side == 1)
    };
    Some([find(0)?, find(1)?])
}

/// O contrário de [`pose`].
pub fn at_place(p: Pose) -> Place {
    let (p, q) = (p.position, p.rotation);
    Place {
        position: [p.x, p.y, p.z],
        rotation: [q.x, q.y, q.z, q.w],
    }
}

impl Hands {
    pub fn find(types: &Db) -> Result<Self, String> {
        let at = |of, name| types.address(of, name, &[]).map(|a| a as usize);
        let (names, parents) = arms();
        macro_rules! function {
            ($of:literal, $name:literal, $kind:ty) => {{
                let at = at($of, $name)?;
                // SAFETY: o banco diz que ali está esta função; a assinatura é a do motor para ela.
                unsafe { std::mem::transmute::<usize, $kind>(at) }
            }};
        }
        #[cfg(debug_assertions)]
        if let Err(e) = crate::shot::find(types) {
            crate::carry::note(format!("sem a medida dos tiros: {e}"));
        }
        let mut lacking = Vec::new();
        let shots = optional(
            "a mira e o tiro pelo cano",
            Shots::find(types),
            &mut lacking,
        );
        let grenade = optional("a força do arremesso", Grenade::find(types), &mut lacking);
        let scoped = optional("a luneta", Scoped::find(types), &mut lacking);
        let torch = optional("a lanterna", Torch::find(types), &mut lacking);
        Ok(Self {
            joints: Joints::find(types)?,
            names,
            parents,
            body: function!("chainsaw.CharacterContext", "get_BodyGameObject", Get),
            head_updater: function!("chainsaw.CharacterContext", "get_HeadUpdater", Get),
            equipment: function!("chainsaw.PlayerHeadUpdater", "get_Equipment", Get),
            weapon: function!("chainsaw.Equipment", "getEquipWeapon", Get),
            reloading: function!("chainsaw.PlayerBaseContext", "get_IsReloading", Is),
            owner: function!("via.Component", "get_GameObject", Get),
            transform: function!("via.GameObject", "get_Transform", Get),
            is_gun: function!("chainsaw.Equipment", "get_IsEquipGun", Is),
            combating: function!("chainsaw.PlayerBaseContext", "get_IsCombating", Is),
            carry: Carry::find(types)?,
            acts: Acts::new(Bag::find(types)?, Offers::find(types)?),
            magazine: Magazine::find(types)?,
            shots,
            grenade,
            scoped,
            torch,
            lacking,
            weapon_id: function!("chainsaw.PlayerEquipment", "get_EquipWeaponID", Number),
            state: Mutex::new(State {
                live: [const { Live::new() }; 2],
                found: None,
                grip: None,
                joined: false,
                other_full: false,
                lamp: None,
                lent: None,
                slash: Slash::default(),
                body: Body::new(),
                seen: None,
                turned: false,
            }),
        })
    }

    /// Ninguém no comando: na volta, as mãos partem da animação.
    pub fn rest(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.live = [const { Live::new() }; 2];
        state.grip = None;
        state.joined = false;
        state.body = Body::new();
        state.seen = None;
        drop(state);
        self.acts.rest();
        self.lower();
        *BARREL.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Vira o corpo do personagem com o da pessoa, em volta dos olhos. O jogo só o vira quando anda ou mira: parado, a gola ficaria
    /// na frente de quem olha para outro lado. É só o desenho: para o jogo, ele continua onde estava. Uma vez por quadro, antes de
    /// [`Self::step`]. `eyes` = os olhos a partir da junta da cabeça. Devolve onde eles estão no mundo, sem contar o quanto o corpo
    /// recua para o pescoço não ficar na frente da pessoa; e a altura do chão em que ele pisa.
    pub fn face(
        &self,
        player: &Player,
        aim: Quat,
        (head, eyes): (Pose, Vec3),
        under: Vec3,
    ) -> Option<(Vec3, f32)> {
        let context = player.context;
        let whole = some((self.body)(context, player.who))?;
        let whole = some((self.transform)(context, whole))?;
        let all = [ROOT, HEAD, NECK, SPINE];
        let [root, skull, neck, chest] = self.joints.of(context, whole, &all)?[..] else {
            return None;
        };
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let dt = state.seen.map_or(0.0, |t| (now - t).as_secs_f32());
        state.seen = Some(now);
        // Só para os testes: com `fixo.txt`, o corpo não vira, e a câmera pode vê-lo de fora.
        #[cfg(debug_assertions)]
        let dt = if carry::asked("fixo.txt") { 0.0 } else { dt };
        if dt > 0.0 {
            state.body.step(head, None, dt.min(0.1));
        }
        state.turned = true;
        let at = pose(self.joints.whole(context, whole));
        // Os olhos a partir da raiz não dependem de como ela está virada.
        let from_root = pose(self.joints.world(context, root)).inverse();
        let [skull, neck, chest] =
            [skull, neck, chest].map(|j| from_root * pose(self.joints.world(context, j)));
        let eyes = skull.transform_point(eyes);
        // A animação balança e adianta a cabeça; a vista fica em cima de onde ele pisa.
        let feet = at.position;
        let still = Vec3::new(feet.x, at.transform_point(eyes).y, feet.z);
        let front = Quat::from_yaw(aim.heading() + state.body.yaw());
        // É o peito que olha para a frente: a pose de combate o torce, e um lado da gola subiria até o olho.
        let twist = chest.rotation.heading();
        let turn = front * Quat::from_yaw(PI - twist.clamp(-TWIST, TWIST));
        let from_eyes = turn.rotate(neck.position - eyes);
        let Vec3 { x, y, z } = front.conjugate().rotate(from_eyes);
        let back = ROOM.shift(Vec3::new(x, y, -z));
        let back = front.rotate(Vec3::new(back.x, 0.0, -back.z));
        let to = Pose::new(still + under + back - turn.rotate(eyes), turn);
        let local = at.inverse() * to;
        let (p, q) = (local.position, local.rotation.normalized());
        let to = Place {
            position: [p.x, p.y, p.z],
            rotation: [q.x, q.y, q.z, q.w],
        };
        self.joints.set_local(context, root, &to);
        Some((still, at.position.y))
    }

    /// A pessoa está `below` metros abaixo dos olhos do personagem, e o jogo ainda não o agachou: o corpo desce com ela. Logo depois de
    /// [`Self::face`].
    pub fn lower_body(&self, player: &Player, below: f32, front: Quat) {
        let down = puppet::missing(below);
        if down == 0.0 {
            return;
        }
        let context = player.context;
        let whole = some((self.body)(context, player.who));
        let whole = whole.and_then(|b| some((self.transform)(context, b)));
        if let Some(whole) = whole {
            _ = limbs::kneel(context, whole, down, front.rotate(Vec3::FORWARD));
        }
    }

    /// Fora do mundo: só quem foi agarrado se mexe.
    pub fn caught(&self, player: &Player, held: bool) {
        self.acts.caught(player, held, self.carry.has_knife());
        if self.acts.grasp().is_none()
            && let Some(equipment) = self.equipment_of(player)
        {
            self.carry.let_go(player.context, equipment);
        }
    }

    /// Sem VR, ninguém segura nada por nós.
    pub fn let_go(&self, player: &Player) {
        self.acts.let_go();
        if let Some(equipment) = self.equipment_of(player) {
            self.carry.let_go(player.context, equipment);
        }
    }

    /// Agarrada, a pessoa vê na própria mão a faca que pegou. Logo antes de o motor fechar a pose para o desenho.
    pub fn grasped(&self, player: &Player, view: &WorldView) -> Option<()> {
        let (side, part) = self.acts.grasp()?;
        let (at, way) = place(&HANDS.read()?.hands[side], view)?;
        let equipment = self.equipment_of(player)?;
        let hand = Pose::new(at, way);
        (self.carry).grasp(&self.joints, player.context, equipment, hand, part)
    }

    /// A junta da cabeça, no mundo.
    pub fn skull(&self, player: &Player) -> Option<Pose> {
        let context = player.context;
        let whole = some((self.body)(context, player.who))?;
        let whole = some((self.transform)(context, whole))?;
        let skull = *(self.joints.of(context, whole, &[HEAD]))?.first()?;
        Some(pose(self.joints.world(context, skull)))
    }

    /// Onde o corpo está pisando, e para onde está virado.
    pub fn feet(&self, player: &Player) -> Option<Pose> {
        let context = player.context;
        let whole = some((self.body)(context, player.who))?;
        let whole = some((self.transform)(context, whole))?;
        Some(pose(self.joints.whole(context, whole)))
    }

    /// Onde o tronco está (embaixo do pescoço, na altura do chão), e para onde o corpo está virado.
    pub fn trunk(&self, player: &Player) -> Option<Pose> {
        let context = player.context;
        let whole = some((self.body)(context, player.who))?;
        let whole = some((self.transform)(context, whole))?;
        let neck = *(self.joints.of(context, whole, &[NECK]))?.first()?;
        let neck = pose(self.joints.world(context, neck)).position;
        let Pose { position, rotation } = pose(self.joints.whole(context, whole));
        Some(Pose::new(Vec3::new(neck.x, position.y, neck.z), rotation))
    }

    /// Devolve o corpo ao jogo: numa cena, ou fora do VR.
    pub fn straighten(&self, player: &Player) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !std::mem::take(&mut state.turned) {
            return;
        }
        let context = player.context;
        let whole = some((self.body)(context, player.who));
        let whole = whole.and_then(|b| some((self.transform)(context, b)));
        let Some(root) = whole.and_then(|w| self.joints.of(context, w, &[ROOT])) else {
            return;
        };
        let to = self.joints.rest(context, root[0]);
        self.joints.set_local(context, root[0], &to);
        if let Some(equipment) = self.equipment_of(player) {
            self.carry.stop(context, equipment);
        }
        if let Some(gun) = self.held(player).filter(|_| self.has_gun(player)) {
            self.carry.laser(context, gun.transform, false);
        }
    }

    /// Leva os braços até as mãos da pessoa. Uma vez por quadro, antes do primeiro olho. Devolve para onde a arma empunhada aponta.
    ///
    /// `acting` = o jogo move o corpo inteiro: os braços voltam à animação.
    pub fn step(&self, player: &Player, view: &WorldView, acting: bool) -> Option<Quat> {
        let context = player.context;
        trace!("sem mãos");
        let input = HANDS.read()?;
        let turned = (self.state.lock().unwrap_or_else(PoisonError::into_inner))
            .body
            .yaw();
        let lamp = self.lamp(player, view, &input, acting);
        let lamps = [0, 1].map(|side| lamp.hand == Some(side) || lamp.busy[side]);
        let did = (self.acts).step(player, view, &input, self.carry.at_place(), lamps, turned);
        trace!("sem corpo");
        let body = some((self.body)(context, player.who))?;
        let body = some((self.transform)(context, body))?;
        trace!("sem juntas");
        let all = self.joints.of(context, body, &self.names)?;
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let state = &mut *state;
        if state.found.is_none() {
            state.found = shapes(&self.joints, &self.parents, context, &all);
        }
        trace!("sem formas");
        let found = state.found?;
        trace!("sem ossos");
        let mut bones = Vec::with_capacity(all.len());
        bones.push(bone(self.joints.world(context, all[0])));
        bones.extend(
            all[1..]
                .iter()
                .map(|j| bone(self.joints.local(context, *j))),
        );
        let held = self.held(player);
        if let Some(grenade) = &self.grenade {
            grenade.step();
        }
        // O que pusemos na outra mão no quadro anterior volta para onde o jogo a prende.
        if let (Some(held), Some(lent)) = (&held, state.lent.take())
            && lent.still(
                held.transform.addr(),
                &self.joints.within(context, held.transform),
            )
        {
            self.joints.set_within(context, held.transform, &lent.back);
        }
        // Numa animação do corpo inteiro ela é só do jogo.
        let held = held.filter(|_| !acting);
        // O que esticou o braço no quadro anterior não se soma.
        let parents = &self.parents;
        // No canhoto, cada braço faz o que o outro fazia.
        let left_handed = acts::left_handed();
        let mut kept = None;
        if left_handed && !acting {
            let gun = held.as_ref().zip(model(&bones, parents, ARM[1] + 3));
            kept = gun.map(|(g, hand)| {
                let place = pose(self.joints.whole(context, g.transform));
                mirror::pose(hand.inverse() * place)
            });
            mirror::swap(&mut bones, ARM, EACH);
        }
        let limbs = ARM.map(|a| {
            for i in [a + 2, a + 3] {
                bones[i].position = bone(self.joints.rest(context, all[i])).position;
            }
            Limb::new(&bones, [a + 1, a + 2, a + 3], Some(a))
        });
        let wrists = ARM.map(|a| model(&bones, parents, a + 3));
        let armed = usize::from(!left_handed);
        let free = 1 - armed;
        let (main, other) = (wrists[armed]?, wrists[free]?);
        trace!("sem arma nem alcance");
        let now = Instant::now();

        let is_gun = held.is_some() && self.has_gun(player);
        let gun = held.as_ref().filter(|_| is_gun).map(|g| {
            let was = pose(self.joints.whole(context, g.transform));
            let place = kept.map_or(was, |kept| main * kept);
            Gun {
                object: g.object,
                transform: g.transform,
                was,
                place,
            }
        });
        let gun = gun.filter(|g| g.place.position.distance(main.position) < HELD);
        let asked = input.hands.each_ref().map(|h| place(h, view));
        let shoulders = [0, 1].map(|side| model(&bones, parents, limbs[side].arm[0]));
        let (left, right) = (shoulders[0]?.position, shoulders[1]?.position);
        let poles = [
            hanging(left, right, Vec3::UP, false),
            hanging(right, left, Vec3::UP, true),
        ];
        let mut aim = None;
        let mut on_gun = None;
        if let (Some(gun), Some((grip, way))) = (&gun, asked[armed]) {
            let way = match asked[free].filter(|_| did.support) {
                Some((front, _)) => steady(Pose::new(grip, way), grip, front).rotation,
                None => way,
            };
            // Como a animação segura a arma, a partir da mão. A frente da arma é +Z.
            let held = (main.rotation.conjugate() * gun.place.rotation).normalized();
            let (before, seen) = state.grip.unwrap_or((held, now));
            let part = ((now - seen).as_secs_f32() / SETTLE).clamp(0.0, 1.0);
            let held = mix(before, held, part);
            state.grip = Some((held, now));
            let turned = way * Quat::from_yaw(PI);
            let wrist = (turned * held.conjugate()).normalized();
            let to = Pose::new(grip - wrist.rotate(palm(armed)), wrist);
            limbs[armed].extend(&mut bones, parents, to.position)?;
            let end = reach_toward(&mut bones, parents, limbs[armed].arm, to, poles[armed])?;
            let to = Pose::new(end, wrist);
            let along = held.rotate(Vec3::new(0.0, 0.0, 1.0));
            found[armed].trigger_along(&mut bones, &shape(&input.hands[armed]), along);
            // O que vai junto com a mão: o cano, e a outra mão quando segura a arma.
            let moved = to * main.inverse();
            on_gun = (other.position.distance(main.position) < HELD).then_some(moved * other);
            aim = Some(way);
            let id = (self.equipment_of(player)).map_or(-1, |e| (self.weapon_id)(context, e));
            if let Some(shots) = &self.shots {
                let muzzle = shots.load(context, gun, moved, way, id);
                // Quem diz se há parede na frente é a arma na mão da pessoa: da mão até a boca do cano.
                let wall = shots.laser.wall(context, gun.object, to.position, muzzle);
                #[cfg(debug_assertions)]
                crate::shot::near(wall);
                #[cfg(debug_assertions)]
                let ours = !crate::carry::asked("parede.txt");
                #[cfg(not(debug_assertions))]
                let ours = true;
                if ours {
                    shots.wall.step(context, player.who, wall);
                }
            }
            // A arma vista da mão da pessoa, nos eixos da mira.
            let seen = Pose::new(grip, way).inverse() * moved * gun.place;
            (self.magazine).step(context, [gun.object, gun.transform], id, did.shown, seen);
            // Pela luneta, quem mostra o ponto é a cruz dela.
            let scoped = (self.scoped.as_ref()).is_some_and(|s| s.step(context, gun.object));
            if let Some(shots) = &self.shots {
                let shown = (!scoped).then_some((gun.object, view));
                shots.laser.step(context, shown);
            }
            // O desenho do jogo sairia da arma da animação: o ponto é nosso.
            self.carry.laser(context, gun.transform, false);
        } else {
            state.grip = None;
            self.lower();
            *BARREL.lock().unwrap_or_else(PoisonError::into_inner) = None;
            self.free(
                state,
                armed,
                &mut bones,
                &limbs[armed],
                poles[armed],
                &found[armed],
                &input.hands[armed],
                asked[armed],
                now,
                acting,
            );
        }

        let near = on_gun.zip(asked[free]).is_some_and(|(there, (grip, _))| {
            let palm = there.position + there.rotation.rotate(palm(free));
            palm.distance(grip) < if state.joined { LEAVE } else { JOIN }
        });
        let reloading = gun.is_some() && (self.reloading)(context, player.who);
        // Com o painel aberto, a outra mão mostra a palma: chegar perto dela não é segurar a arma com as duas.
        let palm_up = mb_vr::hands::PALM.load(Relaxed) && !state.joined;
        // A mão que segura a lanterna não segura a arma também.
        let joins = near && !did.busy && !palm_up && lamp.hand != Some(free);
        state.joined = joins || did.support || reloading;
        state.other_full = state.joined || did.busy;
        let mut full = [state.other_full; 2];
        full[armed] |= carry::holding() != Holding::Nothing;
        full = [0, 1].map(|side| full[side] || lamp.hand == Some(side));
        mb_vr::hands::FULL.mark(full);
        match on_gun.filter(|_| state.joined) {
            Some(mut there) => {
                // A telha leva a mão que a puxa.
                if let Some(way) = aim {
                    there.position = there.position + way.rotate(did.pulled);
                }
                limbs[free].extend(&mut bones, parents, there.position)?;
                reach_toward(&mut bones, parents, limbs[free].arm, there, poles[free])?;
                // Na recarga por animação, os dedos são os dela.
                if !reloading {
                    found[free].hug(&mut bones);
                }
            }
            None => self.free(
                state,
                free,
                &mut bones,
                &limbs[free],
                poles[free],
                &found[free],
                &input.hands[free],
                asked[free],
                now,
                acting,
            ),
        }

        for (joint, bone) in all.iter().zip(&bones).skip(1) {
            let [x, y, z, _] = bone.position;
            let to = Place {
                position: [x, y, z],
                rotation: bone.rotation,
            };
            self.joints.set_local(context, *joint, &to);
        }
        let hip = self.joints.of(context, body, &[HIP]);
        if let Some((hip, equipment)) = hip.zip(self.equipment_of(player)) {
            let bones = [all[0], hip[0]].map(|j| pose(self.joints.world(context, j)));
            let hand = asked[armed].filter(|_| !lamps[armed]);
            let hand = hand.map(|(grip, _)| (grip, input.hands[armed].squeeze));
            (self.carry).step(player, self.acts.bag(), equipment, bones, hand, acting);
        }
        if let (Some(held), Some(kept)) = (&held, kept)
            && let Some(hand) = model(&bones, parents, ARM[armed] + 3)
        {
            let Pose {
                position: p,
                rotation: q,
            } = hand * kept;
            let to = Place {
                position: [p.x, p.y, p.z],
                rotation: [q.x, q.y, q.z, q.w],
            };
            let back = self.joints.within(context, held.transform);
            // Já agora, para o laser do jogo sair desta mão; e de novo antes do desenho.
            self.joints.set_whole(context, held.transform, &to);
            state.lent = Some(Lent {
                object: held.transform.addr(),
                back,
                ours: self.joints.within(context, held.transform),
            });
            (self.carry).hold(held.transform.expose_provenance(), to);
        }
        let knife = held.as_ref().filter(|_| carry::holding() == Holding::Knife);
        if let Some((held, (at, way))) = knife.zip(asked[armed]) {
            self.flip(context, state, held, Pose::new(at, way), did.flipped);
        }
        match knife {
            Some(held) => self.slash(player, state, held, now, did.swung),
            None => state.slash.rest(),
        }
        trace!(
            "feito: gestos {did:?}, arma {}, juntas {}, pedido {asked:?}, estava {other:?} {main:?}",
            gun.is_some(),
            state.joined
        );
        // Com a granada, a mira do jogo segue a mão; ao lançar, o arremesso.
        let grenade = asked[armed].filter(|_| carry::holding() == Holding::Grenade);
        did.thrown.or(aim).or(grenade.map(|(_, way)| way))
    }

    /// A faca na mão, com a pegada virada `part`: gira em volta do punho `hand`.
    fn flip(&self, context: Object, state: &mut State, held: &Held, hand: Pose, part: f32) {
        let now = pose(self.joints.whole(context, held.transform));
        self.carry.knife_is(hand.inverse() * now);
        if part <= 0.0 {
            return;
        }
        let to = carry::spot(turned(now, hand, part));
        let back = self.joints.within(context, held.transform);
        self.joints.set_whole(context, held.transform, &to);
        let ours = self.joints.within(context, held.transform);
        // No canhoto ela já estava num lugar nosso: a volta é para o do jogo.
        let back = state.lent.map_or(back, |lent| lent.back);
        state.lent = Some(Lent {
            object: held.transform.addr(),
            back,
            ours,
        });
        (self.carry).hold(held.transform.expose_provenance(), to);
    }

    /// O jogo só conta o golpe da faca no meio da animação dele: para essa conta, ela refaz o caminho da mão.
    fn slash(&self, player: &Player, state: &mut State, held: &Held, now: Instant, swung: bool) {
        let context = player.context;
        let hand = self.joints.whole(context, held.transform);
        let counts = (self.combating)(context, player.who);
        #[cfg(debug_assertions)]
        let counts = counts && !crate::carry::asked("sem-golpe.txt");
        let Some(to) = state.slash.step(now, pose(hand), swung, counts) else {
            return;
        };
        let Pose {
            position: p,
            rotation: q,
        } = to;
        let to = Place {
            position: [p.x, p.y, p.z],
            rotation: [q.x, q.y, q.z, q.w],
        };
        // Antes do desenho ela volta para a mão: é lá que o quadro seguinte a encontra.
        let there = self.joints.within(context, held.transform);
        state.lent.get_or_insert(Lent {
            object: held.transform.addr(),
            back: there,
            ours: there,
        });
        self.joints.set_whole(context, held.transform, &to);
        // A que se vê fica na mão.
        (self.carry).hold(held.transform.expose_provenance(), hand);
    }

    /// Logo antes de o motor fechar a pose para o desenho.
    pub fn place_carried(&self, context: Object) {
        self.carry.place(&self.joints, context);
    }

    /// A lanterna, antes dos gestos: a mão que a pega não faz outra coisa.
    fn lamp(&self, player: &Player, view: &WorldView, input: &InputState, acting: bool) -> Lamp {
        let c = player.context;
        let bones = || {
            let body = some((self.body)(c, player.who))?;
            let body = some((self.transform)(c, body))?;
            let bones = self.joints.of(c, body, &[SPINE, HIP])?;
            Some([bones[0], bones[1]].map(|j| pose(self.joints.world(c, j))))
        };
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((torch, bones)) = self.torch.as_ref().zip(bones()) else {
            state.lamp = None;
            return Lamp::default();
        };
        let armed = usize::from(!acts::left_handed());
        let mut empty = [!state.other_full; 2];
        empty[armed] = carry::holding() == Holding::Nothing
            && !carry::pending()
            && !carry::returning()
            && !self.carry.at_place();
        let hands = [0, 1].map(|side| {
            let hand = &input.hands[side];
            let (at, way) = place(hand, view)?;
            let reach = Reach {
                at,
                squeeze: hand.squeeze,
                trigger: hand.trigger,
                empty: empty[side],
            };
            Some((Pose::new(at, way), reach))
        });
        let home = carry::belt(bones, acts::left_handed());
        let did = torch.step(player, home, hands, acting, carry::keeps());
        state.lamp = did.hand.filter(|_| !acting);
        drop(state);
        for (side, strength) in did.pulse.into_iter().enumerate() {
            if strength > 0.0 {
                acts::feel_in(side, strength);
            }
        }
        did
    }

    /// `way` = para onde a pessoa olha ou mira.
    pub fn light(&self, player: &Player, way: Quat) {
        if let Some(torch) = &self.torch {
            torch.place(&self.joints, player, way, carry::is_visible());
        }
    }

    pub fn give_light_back(&self, player: &Player) {
        if let Some(torch) = &self.torch {
            torch.stop(&self.joints, player);
        }
    }

    pub fn has_light(&self) -> bool {
        self.torch.as_ref().is_some_and(Torch::is_ours)
    }

    /// Uma mão sem arma segue o controle, e os dedos também.
    #[expect(
        clippy::too_many_arguments,
        reason = "um só lugar a chama, com o que já calculou"
    )]
    fn free(
        &self,
        state: &mut State,
        side: usize,
        bones: &mut [Bone],
        limb: &Limb,
        pole: Vec3,
        hand: &Hand,
        input: &HandInput,
        asked: Option<(Vec3, Quat)>,
        now: Instant,
        acting: bool,
    ) {
        let lamp = state.lamp == Some(side);
        let doing = Doing {
            animated: acting,
            carrying: lamp,
            ..Doing::default()
        };
        let drawn = state.live[side].step(now, input, &doing);
        let animated = model(bones, &self.parents, limb.arm[2]);
        let Some((animated, (grip, way))) = animated.zip(asked) else {
            return;
        };
        // Da mão da pessoa (frente −Z, polegar +Y) para a do esqueleto (frente +Y, polegar +Z).
        let bent = if lamp { crate::torch::bent() } else { 0.0 };
        let turn = way * Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), -FRAC_PI_2 - bent);
        let wrist = hand.wrist(turn);
        let to = grip - wrist.rotate(palm(side));
        let to = Pose::new(
            animated.position.lerp(to, drawn.follow),
            mix(animated.rotation, wrist, drawn.follow),
        );
        // O que ele segura (faca, granada) fica nos dedos da animação.
        let full =
            side == usize::from(!acts::left_handed()) && carry::holding() != Holding::Nothing;
        let there = limb.extend(bones, &self.parents, to.position);
        if there
            .and_then(|()| reach_toward(bones, &self.parents, limb.arm, to, pole))
            .is_some()
            && !full
        {
            hand.close(bones, &drawn.shape, drawn.follow);
        }
    }

    /// O corpo como acabou de ser posto, para os amigos do co-op: a cabeça e as mãos que o headset vê, e para onde ele está virado. `head` = os
    /// olhos no mundo. Logo depois de [`Self::step`].
    pub fn shown(&self, player: &Player, head: Pose) -> Option<Mine> {
        let context = player.context;
        let input = HANDS.read()?;
        let whole = some((self.body)(context, player.who))?;
        let whole = some((self.transform)(context, whole))?;
        let wrists = ARM.map(|a| self.names[a + 3]);
        let [root, left, right] = self
            .joints
            .of(context, whole, &[ROOT, wrists[0], wrists[1]])?[..]
        else {
            return None;
        };
        let found = (self.state.lock().unwrap_or_else(PoisonError::into_inner)).found?;
        let hand = |side: usize, joint| {
            let seen = &input.hands[side];
            (seen.grip.is_some() && seen.aim.is_some()).then(|| {
                let wrist = pose(self.joints.world(context, joint));
                let fingers = shape(seen);
                let all = [fingers.thumb, fingers.index, fingers.rest];
                let at = mb_vr_hands::friend::shown(&found[side], wrist, palm(side));
                (at, all)
            })
        };
        Some(Mine {
            feet: pose(self.joints.whole(context, whole)).position,
            heading: pose(self.joints.world(context, root)).rotation.heading(),
            head,
            hands: [hand(0, left), hand(1, right)],
            left_handed: acts::left_handed(),
        })
    }

    /// `chainsaw.PlayerEquipment`.
    fn equipment_of(&self, player: &Player) -> Option<Object> {
        let head = some((self.head_updater)(player.context, player.who))?;
        some((self.equipment)(player.context, head))
    }

    fn has_gun(&self, player: &Player) -> bool {
        (self.equipment_of(player)).is_some_and(|e| (self.is_gun)(player.context, e))
    }

    fn held(&self, player: &Player) -> Option<Held> {
        let context = player.context;
        let equipment = self.equipment_of(player)?;
        let object = some((self.weapon)(context, equipment))?;
        let owner = some((self.owner)(context, object))?;
        let transform = some((self.transform)(context, owner))?;
        Some(Held { object, transform })
    }

    /// Nenhuma arma na mão: nem luneta, nem ponto da mira.
    fn lower(&self) {
        if let Some(scoped) = &self.scoped {
            scoped.stop();
        }
        if let Some(shots) = &self.shots {
            shots.laser.rest();
            shots.wall.rest();
        }
    }
}

impl Shots {
    fn find(types: &Db) -> Result<Self, String> {
        // Só para as provas: o VR continua quando falta algo daqui?
        #[cfg(debug_assertions)]
        if crate::carry::asked("sem-mira.txt") {
            return Err("tirada de propósito".into());
        }
        const SHELLS: &str = "chainsaw.BulletShellGenerator";
        let shells = types
            .find(SHELLS)
            .ok_or_else(|| format!("não achei {SHELLS}"))?;
        let mut methods = types.methods(shells).into_iter();
        let fire = methods.find(|m| m.name == "requestFire" && m.slot >= 0);
        let laser = Laser::find(types)?;
        // SAFETY: as assinaturas são as que o banco diz; os vetores voltam pelo endereço.
        unsafe {
            Ok(Self {
                laser,
                fire: fire.ok_or("não achei o disparo")?.slot,
                muzzle: [
                    function(types, "chainsaw.Arms", "getMuzzleJointPosition", &[])?,
                    function(types, "chainsaw.Arms", "getMuzzleJointRotation", &[])?,
                ],
                shells: function(types, "chainsaw.Gun", "get_ShellGenerator", &[])?,
                wall: crate::wall::Wall::find(types)?,
            })
        }
    }

    /// O próximo tiro sai do cano e bate onde a mira da arma aponta.
    /// Devolve a boca dele.
    fn load(&self, context: Object, gun: &Gun, moved: Pose, way: Quat, id: i32) -> Vec3 {
        let [mut at, mut turn] = [Four::default(); 2];
        (self.muzzle[0])(&mut at, context, gun.object);
        (self.muzzle[1])(&mut turn, context, gun.object);
        let [x, y, z, _] = at.0;
        let muzzle = gun.was.inverse().transform_point(Vec3::new(x, y, z));
        let at = (moved * gun.place).transform_point(muzzle);
        // Só uma arma de fogo tem quem gere os tiros.
        let shells = self.shells_of(context, gun.object);
        let muzzle = Pose::new(at, way);
        let line = crate::sights::of(id).line(muzzle);
        let target = if at.is_finite() {
            self.laser.aim(context, gun.object, line)
        } else {
            None
        };
        #[cfg(debug_assertions)]
        {
            *crate::laser::MUZZLE
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = format!("cano {id} {muzzle:?} {line:?}");
        }
        // A frente do tiro é +Z.
        let turn = target.map_or(way, |t| onto(muzzle, t)) * Quat::from_yaw(PI);
        let barrel = shells.filter(|_| at.is_finite()).map(|shells| Barrel {
            shells: shells.addr(),
            at: Four([at.x, at.y, at.z, 0.0]),
            turn: Four([turn.x, turn.y, turn.z, turn.w]),
            seen: Instant::now(),
        });
        *BARREL.lock().unwrap_or_else(PoisonError::into_inner) = barrel;
        if let Some(shells) = shells {
            self.enter(shells);
        }
        at
    }

    /// Entra no disparo desta classe de tiros, uma vez em cada uma.
    fn enter(&self, shells: Object) {
        let Some((at, original)) = virtuals::entry(shells, self.fire) else {
            return;
        };
        let mut all = FIRES.lock().unwrap_or_else(PoisonError::into_inner);
        if original == fire as Fire as usize as u64 || all.iter().any(|f| f.0 == at) {
            return;
        }
        FIRE_SLOT.store(self.fire as usize, Release);
        all.push((at, original));
        // SAFETY: `requestFire` é da classe de que todas estas descendem: o número e a assinatura são os mesmos em todas. A DLL nunca é
        // descarregada.
        if unsafe { virtuals::replace(at, fire as Fire as usize) }.is_err() {
            all.pop();
        }
    }

    fn shells_of(&self, context: Object, gun: Object) -> Option<Object> {
        some((self.shells)(context, gun))
    }
}

struct Gun {
    /// `chainsaw.Arms`.
    object: Object,
    /// `via.Transform`.
    transform: Object,
    /// Onde o jogo a pôs, e onde ela está na mão da animação que usamos: só não são o mesmo lugar no canhoto.
    was: Pose,
    place: Pose,
}

/// O que está na mão, arma de fogo ou não.
struct Held {
    object: Object,
    transform: Object,
}

/// Da junta da mão à palma, nos eixos dela: os dedos vão para fora do corpo na pose de repouso, e a palma olha para baixo.
pub fn palm(side: usize) -> Vec3 {
    let [front, down] = PALM;
    Vec3::new(if side == 0 { front } else { -front }, -down, 0.0)
}

/// Onde está a empunhadura do controle no mundo do jogo, e para onde ele aponta.
fn place(hand: &HandInput, view: &WorldView) -> Option<(Vec3, Quat)> {
    let (grip, aim) = hand.grip.zip(hand.aim)?;
    let at = view.place(grip.pose, &AXES).position;
    let way = view.place(aim, &AXES).rotation;
    (at.is_finite()).then_some((at, way))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_the_shots_the_rest_goes_on() {
        let mut lacking = Vec::new();
        let gone: Result<(), _> = Err("não achei o campo ShellBuf".to_string());
        assert_eq!(optional("a mira", gone, &mut lacking), None);
        assert_eq!(optional("a luneta", Ok(1), &mut lacking), Some(1));
        assert_eq!(lacking, ["sem a mira: não achei o campo ShellBuf"]);
    }
}

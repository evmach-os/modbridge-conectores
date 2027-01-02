//! As armas que a pessoa tem ficam presas no corpo do personagem, e a mão as pega e guarda ali. O jogo já cria o modelo de cada uma e o
//! esconde: aqui ele só é mostrado e posto no lugar, pela conta de [`mb_vr_hands::mount`].

use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::acts;
use crate::bag::Bag;
use crate::places::{self, Places};
use crate::player::{Player, part};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::joints::{Joints, Place};
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr_hands::flip::turned;
use mb_vr_hands::hold::{Ask as Wish, Hold, Kind, Now, Slot, Thing};
use mb_vr_hands::holster::Size;
use mb_vr_hands::mount::{Bones, Carrier, Mount, Shell, Worn};

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type ById = extern "system-unwind" fn(Object, Object, i32) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type SetIs = extern "system-unwind" fn(Object, Object, bool);
type Ask = extern "system-unwind" fn(Object, Object);
type AskBoth = extern "system-unwind" fn(Object, Object, bool, bool);

/// Os números das armas (`chainsaw.WeaponID`): curtas, longas, facas e granadas.
const SHORT: &[i32] = &[4000, 4001, 4002, 4003, 4004, 4500, 4501, 4502];
const LONG: &[i32] = &[
    4100, 4101, 4102, 4200, 4201, 4202, 4400, 4401, 4402, 4600, 4900, 4901, 4902,
];
const KNIVES: &[i32] = &[5000, 5001, 5002, 5003, 5004, 5005, 5006];
const GRENADES: &[i32] = &[5400, 5401, 5402];
/// O que a pessoa tem muda pouco: olhar de novo a cada tantos quadros.
const AGAIN: u32 = 30;
/// Apontada para baixo.
fn down() -> Quat {
    Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), -FRAC_PI_2)
}

/// A jaqueta em volta do osso do peito, medida em fotos de fora: na altura dele, e mais aberta embaixo.
const JACKET: Shell = Shell {
    side: 0.15,
    front: 0.19,
    back: 0.12,
    flare: 0.1,
};

const SHIRT: Shell = Shell {
    front: 0.14,
    ..JACKET
};

/// Os lugares: os dois ombros e os dois quadris, como em [`places::ROOM`], a faca e três granadas.
fn mounts() -> [Mount; PLACES] {
    // De lado, com o cabo para fora: é a face da arma que encosta na roupa.
    let flat = Quat::from_yaw(FRAC_PI_2) * down();
    let chest = |degrees: f32, up, turn, half, reach| {
        let worn = Worn {
            around: degrees.to_radians(),
            up,
            turn,
            half,
        };
        JACKET.mount(Carrier::Chest, &worn, reach)
    };
    let inner = |degrees: f32, up: f32| {
        let worn = Worn {
            around: degrees.to_radians(),
            up,
            turn: Quat::IDENTITY,
            half: 0.032,
        };
        SHIRT.mount(Carrier::Chest, &worn, 0.1)
    };
    [
        // Nas costas, de cano para baixo: a mão a pega pelo cabo, por cima do ombro.
        chest(140.0, 0.08, flat, 0.03, 0.17),
        chest(-140.0, 0.08, flat, 0.03, 0.17),
        // A pistola, no quadril da mão da arma, por fora da jaqueta.
        Mount {
            on: Carrier::Hip,
            at: Vec3::new(0.23, -0.04, -0.04),
            turn: down(),
            reach: 0.15,
        },
        Mount {
            on: Carrier::Hip,
            at: Vec3::new(-0.2, -0.05, 0.1),
            turn: down(),
            reach: 0.13,
        },
        Mount {
            // Ele joga curvado: a faca fica no peito, por cima da gola, que sobe até perto dos olhos e tapa o que estiver mais baixo ou
            // mais para dentro.
            at: Vec3::new(-0.1, 0.0, -0.23),
            ..chest(-28.0, 0.0, flat, 0.015, 0.13)
        },
        // Uma sobre a outra, na abertura da jaqueta: é o que se vê ao olhar para baixo, entre os dois lados da gola. Ali a roupa é a
        // camisa, uns 5 cm mais para dentro.
        inner(0.0, 0.04),
        inner(0.0, -0.06),
        inner(0.0, -0.16),
    ]
}

/// A lanterna: deitada na cintura, do lado esquerdo de quem é destro, à frente da arma daquele quadril.
pub fn belt([chest, hip]: [Pose; 2], left_handed: bool) -> (Pose, f32) {
    let belt = Mount {
        on: Carrier::Hip,
        at: Vec3::new(-0.21, 0.02, -0.12),
        turn: Quat::IDENTITY,
        reach: 0.12,
    };
    // Só para as provas: outro lugar, do `cinto.txt`.
    #[cfg(debug_assertions)]
    let belt = {
        let said = written("cinto.txt");
        let n: Vec<f32> = said
            .split_whitespace()
            .filter_map(|w| w.parse().ok())
            .collect();
        match n[..] {
            [x, y, z] => Mount {
                at: Vec3::new(x, y, z),
                ..belt
            },
            _ => belt,
        }
    };
    (belt.place(&around([chest, hip]), left_handed), belt.reach)
}

/// O motor guarda as juntas com a frente em +Z.
fn around(bones: [Pose; 2]) -> Bones {
    let half = Quat::from_yaw(PI);
    let [chest, hip] = bones.map(|p| Pose::new(p.position, p.rotation * half));
    Bones { chest, hip }
}

const PLACES: usize = 8;
const KNIFE: usize = 4;
const GRENADE: usize = 5;

pub struct Carry {
    by_id: ById,
    in_hand: Number,
    owner: Get,
    transform: Get,
    drawn: Is,
    set_drawn: SetIs,
    child: Get,
    /// O tipo de quem desenha o laser.
    laser: u64,
    take_knife: Ask,
    put_away: AskBoth,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// O número da arma de cada lugar.
    homes: [Option<i32>; PLACES],
    places: Places,
    age: u32,
    /// Quando pegar, guardar e sacar de novo.
    hold: Hold,
    /// O lugar com algo em que a mão da arma está.
    at: Option<usize>,
    /// A granada que a pessoa pegou: o jogo só diz que ela está na mão enquanto a prepara.
    ready: Option<i32>,
    /// As que estão à mostra por nós.
    shown: Vec<i32>,
    /// Onde cada uma foi posta neste quadro: o `via.Transform` dela.
    put: Vec<(usize, Place)>,
    /// Como a faca fica na mão, visto do punho dela: aprendido com a faca empunhada.
    knife: Option<Pose>,
    /// A faca que está à mostra na mão de quem foi agarrado.
    grasped: Option<i32>,
    #[cfg(debug_assertions)]
    moved: Vec<(usize, [f32; 3])>,
}

/// Só para os testes: outros lugares, do `mover.txt`.
#[cfg(debug_assertions)]
fn moved() -> Vec<(usize, [f32; 3])> {
    let text = written("mover.txt");
    let line = |l: &str| {
        let n: Vec<f32> = l
            .split_whitespace()
            .filter_map(|w| w.parse().ok())
            .collect();
        let [i, x, y, z] = n[..] else { return None };
        ((i as usize) < PLACES).then_some((i as usize, [x, y, z]))
    };
    text.lines().filter_map(line).collect()
}

/// Só para os testes: o que está escrito num arquivo ao lado das perguntas.
#[cfg(debug_assertions)]
pub fn written(name: &str) -> String {
    let file = std::env::var("MODBRIDGE_PERGUNTA").unwrap_or_default();
    let file = std::path::Path::new(&file).with_file_name(name);
    std::fs::read_to_string(file).unwrap_or_default()
}

/// Só para os testes: há um arquivo com este nome ao lado das perguntas?
#[cfg(debug_assertions)]
pub fn asked(name: &str) -> bool {
    std::env::var_os("MODBRIDGE_PERGUNTA")
        .is_some_and(|f| std::path::Path::new(&f).with_file_name(name).exists())
}

/// Só para os testes: uma resposta, gravada fora do quadro.
#[cfg(debug_assertions)]
pub fn answer(path: std::path::PathBuf, text: impl Into<Vec<u8>>) {
    mb_loader::later::write(path, text, |_| {});
}

/// Só para os testes: os últimos pedidos ao jogo, em `pedidos.txt`.
#[cfg(debug_assertions)]
pub fn note(what: String) {
    let Some(file) = std::env::var_os("MODBRIDGE_PERGUNTA") else {
        return;
    };
    let file = std::path::Path::new(&file).with_file_name("pedidos.txt");
    mb_loader::filelog::append_later(file, format!("{what}\n"));
}

/// Só para os testes: onde está cada lugar.
#[cfg(debug_assertions)]
pub static SEEN: Mutex<String> = Mutex::new(String::new());

/// A mão se fechou num lugar do corpo: até abrir, isso não ergue a arma.
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn busy() -> bool {
    BUSY.load(Relaxed)
}

/// A granada volta ao corpo sem ser lançada.
static BACK: AtomicBool = AtomicBool::new(false);

pub fn put_back() {
    BACK.store(true, Relaxed);
}

/// A granada saiu da mão.
static GONE: AtomicBool = AtomicBool::new(false);

pub fn thrown() {
    GONE.store(true, Relaxed);
}

/// As armas guardadas aparecem no corpo? Sem isso, os lugares continuam: a mão pega e guarda neles do mesmo jeito.
static VISIBLE: AtomicBool = AtomicBool::new(true);

pub fn visible(on: bool) {
    VISIBLE.store(on, Relaxed);
}

pub fn is_visible() -> bool {
    VISIBLE.load(Relaxed)
}

/// "Segurar a arma": até a pessoa guardar, ou só enquanto aperta o lateral.
static KEEP: AtomicBool = AtomicBool::new(false);

pub fn keep(on: bool) {
    KEEP.store(on, Relaxed);
}

pub fn keeps() -> bool {
    KEEP.load(Relaxed)
}

fn thing(id: i32) -> Option<Thing> {
    let kind = match id {
        ..=0 => return None,
        id if KNIVES.contains(&id) => Kind::Knife,
        id if GRENADES.contains(&id) => Kind::Grenade,
        _ => Kind::Gun,
    };
    Some(Thing { id, kind })
}

/// O que está na mão da pessoa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holding {
    Nothing,
    Gun,
    Knife,
    Grenade,
}

/// Uma arma, uma faca, uma granada, ou nada.
static HOLDING: AtomicI32 = AtomicI32::new(-1);

/// O que se pediu ao jogo, e até quando esperar a troca: no meio dela a mão ainda tem a arma de antes, que não golpeia nem atira.
static ASKED: Mutex<Option<(i32, Instant)>> = Mutex::new(None);
const CHANGES: Duration = Duration::from_millis(1200);
/// O jogo põe a arma como principal antes de se poder sacá-la.
const SETTLE: Duration = Duration::from_millis(150);

fn asked_for(id: i32) {
    *ASKED.lock().unwrap_or_else(PoisonError::into_inner) = Some((id, Instant::now() + CHANGES));
}

/// A arma que o jogo tirou está voltando: a mão continua fechada nela, e não pega nem golpeia nada.
static RETURNS: AtomicBool = AtomicBool::new(false);

pub fn returning() -> bool {
    RETURNS.load(Relaxed)
}

fn changing(now: i32) -> bool {
    let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    *asked = asked.filter(|(id, until)| *id != now && Instant::now() < *until);
    asked.is_some()
}

/// Falta o jogo sacar a arma pedida? A que já era a principal ele só tira do coldre quando se mira.
pub fn drawing() -> bool {
    let now = HOLDING.load(Relaxed);
    let asked = *ASKED.lock().unwrap_or_else(PoisonError::into_inner);
    asked.is_some_and(|(id, until)| {
        let left = until.saturating_duration_since(Instant::now());
        let gun = SHORT.contains(&id) || LONG.contains(&id);
        gun && now != id && !left.is_zero() && left < CHANGES - SETTLE
    })
}

/// Uma troca está pela metade: a mão que se fecha agora não pega nada do mundo.
pub fn pending() -> bool {
    changing(HOLDING.load(Relaxed))
}

pub fn holding() -> Holding {
    let now = HOLDING.load(Relaxed);
    if changing(now) {
        return Holding::Nothing;
    }
    match thing(now).map(|t| t.kind) {
        Some(Kind::Knife) => Holding::Knife,
        Some(Kind::Grenade) => Holding::Grenade,
        Some(Kind::Gun) => Holding::Gun,
        None => Holding::Nothing,
    }
}

/// Um lugar, como o motor o guarda.
pub fn spot(at: Pose) -> Place {
    let (p, q) = (at.position, at.rotation.normalized());
    Place {
        position: [p.x, p.y, p.z],
        rotation: [q.x, q.y, q.z, q.w],
    }
}

fn some(o: Object) -> Option<Object> {
    (!o.is_null()).then_some(o)
}

impl Carry {
    pub fn find(types: &Db) -> Result<Self, String> {
        macro_rules! function {
            ($of:literal, $name:literal, $kind:ty) => {{
                let at = types.address($of, $name, &[])? as usize;
                // SAFETY: o banco diz que ali está esta função; a assinatura é a do motor para ela.
                unsafe { std::mem::transmute::<usize, $kind>(at) }
            }};
        }
        Ok(Self {
            by_id: function!("chainsaw.Equipment", "getWeapon", ById),
            in_hand: function!("chainsaw.PlayerEquipment", "get_EquipWeaponID", Number),
            owner: function!("via.Component", "get_GameObject", Get),
            transform: function!("via.GameObject", "get_Transform", Get),
            drawn: function!("via.GameObject", "get_DrawSelf", Is),
            set_drawn: function!("via.GameObject", "set_DrawSelf", SetIs),
            child: function!("via.Transform", "get_Child", Get),
            laser: types.record(
                types
                    .find("chainsaw.LaserSightController")
                    .ok_or("sem o tipo do laser")?,
            ),
            take_knife: function!("chainsaw.PlayerEquipment", "requestEquipKnife", Ask),
            put_away: function!("chainsaw.PlayerEquipment", "requestEquipBareHand", AskBoth),
            state: Mutex::default(),
        })
    }

    /// Uma vez por quadro, depois de o corpo estar no lugar. `chest` e `hip` = as juntas no mundo, com a frente em +Z, como o motor
    /// as guarda. `hand` = a mão da arma da pessoa e quanto ela está fechada.
    pub fn step(
        &self,
        player: &Player,
        bag: &Bag,
        equipment: Object,
        [chest, hip]: [Pose; 2],
        hand: Option<(Vec3, f32)>,
        acting: bool,
    ) {
        let context = player.context;
        let bones = around([chest, hip]);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let state = &mut *state;
        if state.age.is_multiple_of(AGAIN) || places::waiting() {
            state.homes = self.homes(player, bag, equipment, &mut state.places);
        }
        state.age = state.age.wrapping_add(1);
        let real = (self.in_hand)(context, equipment);
        let back = BACK.swap(false, Relaxed);
        if GONE.swap(false, Relaxed) || back || real > 0 && Some(real) != state.ready {
            // No meio da troca, a arma de antes ainda está na mão.
            if real <= 0 || back || !changing(real) {
                state.ready = None;
            }
        }
        let now = match state.ready {
            Some(id) if real <= 0 => id,
            _ => real,
        };
        #[cfg(debug_assertions)]
        if state.age % AGAIN == 1 {
            state.moved = moved();
        }
        let mounts = mounts();
        #[cfg(debug_assertions)]
        let mut mounts = mounts;
        #[cfg(debug_assertions)]
        for (i, [x, y, z]) in &state.moved {
            mounts[*i].at = Vec3::new(*x, *y, *z);
        }
        let _before = HOLDING.swap(now, Relaxed);
        #[cfg(debug_assertions)]
        if _before != now {
            note(format!(
                "na mão: {_before} -> {now}, principal {:?}",
                bag.loaded(player)
            ));
        }
        let places = mounts.map(|m| (m.place(&bones, acts::left_handed()), m.reach));
        #[cfg(debug_assertions)]
        {
            let all: Vec<_> = (state.homes.iter().zip(&places))
                .map(|(id, (p, _))| (id, p.position.x, p.position.y, p.position.z))
                .collect();
            let near = state.at;
            *SEEN.lock().unwrap_or_else(PoisonError::into_inner) = format!(
                "na mão {now}, perto {near:?}, mão {hand:?}, {all:?}\ncinto {:?}",
                belt([chest, hip], acts::left_handed()).0.position
            );
        }
        let mut shown = Vec::new();
        state.put.clear();
        for (home, (at, _)) in state.homes.iter().zip(&places) {
            let Some(id) = home.filter(|id| *id != now && VISIBLE.load(Relaxed)) else {
                continue;
            };
            if let Some(put) = self.put(context, equipment, id, at) {
                shown.push(id);
                state.put.push(put);
            }
        }
        // O que saiu do corpo sem ir para a mão (usado, vendido) volta a ser escondido.
        for id in &state.shown {
            if *id != now && !shown.contains(id) {
                self.show(context, equipment, *id, false);
            }
        }
        state.shown = shown;

        if back && GRENADES.contains(&now) {
            (self.put_away)(context, equipment, false, false);
        }
        // Só para as provas: a arma pedida pelo número, como a escolha no HUD.
        #[cfg(debug_assertions)]
        if let Ok(id) = written("saque.txt").trim().parse::<i32>() {
            if let Some(file) = std::env::var_os("MODBRIDGE_PERGUNTA") {
                _ = std::fs::remove_file(std::path::Path::new(&file).with_file_name("saque.txt"));
            }
            asked_for(id);
            note(format!("equipar {id}: {}", bag.equip(player, id)));
        }
        let slots: [Slot; PLACES] = std::array::from_fn(|i| Slot {
            at: places[i].0,
            reach: places[i].1,
            thing: state.homes[i].and_then(thing),
        });
        let did = (state.hold).step(
            Instant::now(),
            &Now {
                slots: &slots,
                hand,
                in_hand: thing(now),
                acting,
                changing: changing(now),
                keep: keeps(),
            },
        );
        state.at = did.place;
        BUSY.store(did.shut, Relaxed);
        if did.pulse > 0.0 {
            acts::feel(did.pulse);
        }
        #[cfg(debug_assertions)]
        if let Some(ask) = did.ask {
            note(format!("mão: {ask:?}, com {now}"));
        }
        match did.ask {
            None => {}
            Some(Wish::PutAway) => {
                asked_for(-1);
                state.ready = None;
                (self.put_away)(context, equipment, false, false);
            }
            Some(Wish::Take(KNIFE)) => {
                asked_for(state.homes[KNIFE].unwrap_or(-1));
                (self.take_knife)(context, equipment);
            }
            Some(Wish::Take(place)) => {
                let Some(id) = state.homes[place] else { return };
                asked_for(id);
                let gave = bag.equip(player, id);
                state.ready = Some(id).filter(|id| gave && GRENADES.contains(id));
            }
            Some(Wish::Again(gun)) => {
                if bag.equip(player, gun) {
                    asked_for(gun);
                } else {
                    state.hold.forget();
                }
            }
        }
        RETURNS.store(state.hold.returns(thing(now)), Relaxed);
    }

    /// A que está na mão também vai para um lugar nosso, neste quadro.
    pub fn hold(&self, transform: usize, place: Place) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.put.push((transform, place));
    }

    /// Põe cada uma no lugar. Logo antes de o motor fechar a pose para o desenho: antes disso, o jogo ainda mexe nas guardadas.
    pub fn place(&self, joints: &Joints, context: Object) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        for (transform, place) in state.put.drain(..) {
            let transform = std::ptr::with_exposed_provenance_mut(transform);
            joints.set_whole(context, transform, &place);
        }
    }

    /// Há uma faca com a pessoa, na mão ou no corpo?
    pub fn has_knife(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.homes[KNIFE].is_some()
    }

    /// Como a faca empunhada está agora, a partir do punho (a frente em −Z).
    pub fn knife_is(&self, seen: Pose) {
        // Mais longe que isto do punho, a animação ainda a traz.
        if seen.position.is_finite() && seen.position.length() < 0.15 {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.knife = Some(seen);
        }
    }

    /// Agarrada, a pessoa vê a faca na própria mão: os braços do personagem são da animação. `hand` = o punho dela no mundo, com a frente em
    /// −Z; `part` = quanto a pegada virou. Antes de o motor fechar a pose para o desenho.
    pub fn grasp(
        &self,
        joints: &Joints,
        context: Object,
        equipment: Object,
        hand: Pose,
        part: f32,
    ) -> Option<()> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let now = (self.in_hand)(context, equipment);
        let id = Some(now).filter(|id| KNIVES.contains(id));
        let id = id.or(state.homes[KNIFE])?;
        let object = self.show(context, equipment, id, true)?;
        state.grasped = Some(id);
        // Sem nunca a ter visto na mão: a frente dos modelos é +Z.
        let held = (state.knife).unwrap_or(Pose::new(Vec3::ZERO, Quat::from_yaw(PI)));
        let to = turned(hand * held, hand, part);
        let transform = some((self.transform)(context, object))?;
        joints.set_whole(context, transform, &spot(to));
        Some(())
    }

    /// O agarrão acabou: a faca que não ficou na mão volta a ser do jogo, ou do lugar dela no corpo.
    pub fn let_go(&self, context: Object, equipment: Object) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(id) = state.grasped.take() else {
            return;
        };
        if (self.in_hand)(context, equipment) != id {
            self.show(context, equipment, id, false);
        }
    }

    /// A mão da arma está num lugar do corpo que tem algo.
    pub fn at_place(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.at.is_some()
    }

    /// Fora do mundo, o jogo volta a mandar no que aparece.
    pub fn stop(&self, context: Object, equipment: Object) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let now = (self.in_hand)(context, equipment);
        for id in state.shown.drain(..) {
            if id != now {
                self.show(context, equipment, id, false);
            }
        }
        state.put.clear();
        state.at = None;
        state.age = 0;
        BUSY.store(false, Relaxed);
    }

    /// O que a pessoa tem, e onde cada coisa fica: o jogo só cria o modelo do que está no inventário.
    fn homes(
        &self,
        player: &Player,
        bag: &Bag,
        equipment: Object,
        places: &mut Places,
    ) -> [Option<i32>; PLACES] {
        let context = player.context;
        let have = |id: &i32| some((self.by_id)(context, equipment, *id)).is_some();
        let guns = SHORT.iter().map(|id| (*id, Size::Short));
        let guns = guns.chain(LONG.iter().map(|id| (*id, Size::Long)));
        let guns: Vec<_> = guns.filter(|(id, _)| have(id)).collect();
        let mut homes = [None; PLACES];
        let chosen = places.step(&guns, (self.in_hand)(context, equipment));
        homes[..places::ROOM.len()].copy_from_slice(&chosen);
        homes[KNIFE] = KNIVES.iter().copied().find(have);
        let grenades = GRENADES.iter().copied();
        let grenades = grenades.filter(|id| have(id) && bag.has(player, *id) > 0);
        for (home, id) in homes[GRENADE..].iter_mut().zip(grenades) {
            *home = Some(id);
        }
        homes
    }

    /// O laser que o jogo já prende na arma, apagado até a pessoa comprar o dela. Em volta da cabeça não há cruz no meio da tela: é ele
    /// que mostra para onde a arma aponta.
    pub fn laser(&self, context: Object, transform: Object, on: bool) -> Option<()> {
        let child = some((self.child)(context, transform))?;
        part(child, self.laser)?;
        let object = some((self.owner)(context, child))?;
        if (self.drawn)(context, object) != on {
            (self.set_drawn)(context, object, on);
        }
        Some(())
    }

    fn put(
        &self,
        context: Object,
        equipment: Object,
        id: i32,
        at: &Pose,
    ) -> Option<(usize, Place)> {
        let object = self.show(context, equipment, id, true)?;
        let transform = some((self.transform)(context, object))?;
        self.laser(context, transform, false);
        // A frente dos modelos é +Z.
        let turn = (at.rotation * Quat::from_yaw(PI)).normalized();
        let place = spot(Pose::new(at.position, turn));
        Some((transform.expose_provenance(), place))
    }

    fn show(&self, context: Object, equipment: Object, id: i32, on: bool) -> Option<Object> {
        let weapon = some((self.by_id)(context, equipment, id))?;
        let object = some((self.owner)(context, weapon))?;
        if (self.drawn)(context, object) != on {
            (self.set_drawn)(context, object, on);
        }
        Some(object)
    }
}

//! O barco do lago com dois dentro. Cada jogo tem o seu barco, com quem joga nele ao leme; o amigo aparece no banco da frente. Quem dirige e
//! onde o barco fica é regra comum ([`mb_coop::ride`]): o de quem não dirige segue o do outro. O arpão fica com quem não dirige.
//!
//! O vagonete é a mesma coisa num trilho: o jogo o faz andar sozinho, e o lugar dele é a distância percorrida (`RailDistance`). Quem subiu
//! primeiro marca o ritmo; o do outro o alcança aos poucos ([`mb_coop::ride::catch_up`]).
//!
//! Quem acompanha a pessoa também tem lugar no vagonete, e o jogo só deixa subir com ele já sentado ([`Mate`]). No jogo de um convidado quem
//! o move é a sala: sentado lá, senta-se o daqui, pelo gatilho que ele mesmo usaria.
//!
//! O jet ski é como o barco, só que o lugar dele é o do corpo físico (`_CurrRigid`): o jogo tira dele, em cada quadro, o trecho do percurso.

use std::time::{Duration, Instant};

use mb_coop::Pose;
use mb_coop::ride::{Duty, Place, Rider, Told, Trip, catch_up};
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list::array;
use mb_re_types::object::{Family, Four, Kinds, Slot, function, some, text};
use mb_re_types::words::Words;

use super::tell;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Do = extern "system-unwind" fn(Object, Object);
type GetFour = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;
type SetFour = extern "system-unwind" fn(Object, Object, *const Four);

/// De quanto em quanto tempo se procuram os barcos carregados.
const LOOK: Duration = Duration::from_millis(200);
/// Quanto à frente do leme fica o primeiro amigo, e cada outro atrás dele.
const BOW_M: f32 = 1.7;
const APART_M: f32 = 0.7;
/// No jet ski a Ashley vai atrás do Leon, e o amigo atrás dela.
const STERN_M: f32 = -1.2;

/// O que leva gente dentro.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Boat,
    Rail,
    Ski,
}

/// O jet ski da fuga.
struct Ski {
    manager: GetStatic,
    /// O da pessoa daqui.
    mine: Get,
    runs: Is,
    body: Slot,
    /// O jogo conta o lugar por ele, sem conferir se já existe: antes de o jet ski estar montado, perguntar derruba o jogo.
    solid: Slot,
    place: GetFour,
    turn: GetFour,
    put: SetFour,
    face: SetFour,
}

impl Ski {
    fn find(types: &Db) -> Result<Self, String> {
        const ALL: &str = "chainsaw.JetSkiManager";
        const BODY: &str = "chainsaw.JetSkiRigidBody";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                manager: function(types, ALL, "get_Instance", &[])?,
                mine: function(types, ALL, "get_MainJetSki", &[])?,
                runs: function(types, ALL, "get_IsRunning", &[])?,
                body: Slot::of(types, "chainsaw.GmJetSki", "_CurrRigid")?,
                solid: Slot::of(types, BODY, "<CharacterController>k__BackingField")?,
                place: function(types, BODY, "get_Position", &[])?,
                turn: function(types, BODY, "get_Rotation", &[])?,
                put: function(types, BODY, "set_Position", &["via.vec3"])?,
                face: function(types, BODY, "set_Rotation", &["via.Quaternion"])?,
            })
        }
    }

    fn aboard(&self, c: Object, ski: Object) -> bool {
        some((self.manager)(c))
            .is_some_and(|m| (self.runs)(c, m) && some((self.mine)(c, m)) == Some(ski))
    }

    /// O corpo físico, se já está montado.
    fn body(&self, ski: Object) -> Option<Object> {
        (self.body.get(ski)).filter(|body| self.solid.get(*body).is_some())
    }

    fn take(&self, c: Object, ski: Object, to: Place) {
        if let Some(body) = self.body(ski) {
            let [x, y, z] = to.at;
            (self.put)(c, body, &Four([x, y, z, 0.0]));
            (self.face)(c, body, &Four(to.turn));
        }
    }
}

/// O vagonete. Sem isto, cada um anda no seu.
struct Rail {
    manager: GetStatic,
    /// O carro em que a pessoa daqui está.
    mine: Get,
    step: Slot,
    distance: Slot,
    speed: Slot,
    number: Slot,
}

/// `GmRailCar.Step`: de sentar até acabar de andar.
const RIDING: std::ops::RangeInclusive<u32> = 5..=7;

impl Rail {
    fn find(types: &Db) -> Result<Self, String> {
        const CAR: &str = "chainsaw.GmRailCar";
        const ALL: &str = "chainsaw.RailCarManager";
        let own = |name: &str| Slot::of(types, CAR, &format!("<{name}>k__BackingField"));
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                manager: function(types, ALL, "get_Instance", &[])?,
                mine: function(types, ALL, "getPlayerRailCar", &[])?,
                step: Slot::of(types, CAR, "_CurrentStep")?,
                distance: own("RailDistance")?,
                // Quanto ele andou neste quadro.
                speed: own("FixedSpeed")?,
                number: own("RailNo")?,
            })
        }
    }

    fn aboard(&self, c: Object, car: Object) -> bool {
        let mine = some((self.manager)(c)).and_then(|m| some((self.mine)(c, m)));
        let step = self.step.at(car).and_then(|at| ProcessMemory.u32(at));
        mine == Some(car) && step.is_some_and(|s| RIDING.contains(&s))
    }

    fn real(slot: &Slot, car: Object) -> Option<f32> {
        ProcessMemory.u32(slot.at(car)?).map(f32::from_bits)
    }

    /// Quanto já andou, e em que trilho. A distância vai no lugar do x: na sala ele é um veículo como os outros.
    fn at(&self, car: Object) -> Option<Place> {
        let number = ProcessMemory.u32(self.number.at(car)?)?;
        Some(Place {
            at: [Self::real(&self.distance, car)?, 0.0, number as f32 * APART],
            turn: [0.0, 0.0, 0.0, 1.0],
        })
    }

    fn take(&self, car: Object, from: Place, to: Place, passed: f32) {
        // Numa agulha, um pode estar um instante antes noutro trilho: lá a distância é outra conta.
        if (from.at[2] - to.at[2]).abs() > 1.0 {
            return;
        }
        let Some((at, moved)) = self.distance.at(car).zip(Self::real(&self.speed, car)) else {
            return;
        };
        let more = catch_up(to.at[0] - from.at[0], moved, passed);
        let at = std::ptr::with_exposed_provenance_mut::<f32>(at as usize);
        // SAFETY: um número de um objeto vivo do jogo, na etapa em que ele deixa mexer no cenário.
        unsafe { at.write(at.read() + more) };
    }
}

type Part = extern "system-unwind" fn(Object, Object, Object) -> Object;
type Execute = extern "system-unwind" fn(Object, Object, Object, Object);

/// O lugar do parceiro no vagonete.
struct Mate {
    words: Words,
    crew: Slot,
    mate: Slot,
    mates: Family,
    /// Sentado, e pronto para partir: ter o lugar não basta.
    is_ready: Is,
    alone: Slot,
    object: Get,
    part: Part,
    triggers: Slot,
    trigger: Slot,
    name: Slot,
    execute: Execute,
}

/// O gatilho com que o parceiro se senta.
const RIDE: &str = "RidePartner";
const HOLDER: &str = "chainsaw.InteractHolder";
/// `GmRailCar.Step`: parado, à espera de quem suba.
const WAITING: u32 = 3;
/// O jogo leva um instante para o sentar.
const SIT_AGAIN: Duration = Duration::from_millis(1_500);
/// Mais longe que isto do vagonete daqui, ele é trazido antes.
const BESIDE_M: f32 = 3.0;

impl Mate {
    fn find(types: &Db) -> Result<Self, String> {
        const CAR: &str = "chainsaw.GmRailCar";
        const MATE: &str = "chainsaw.RailCarCrewPartner";
        const TRIGGER: &str = "chainsaw.InteractTrigger";
        let own = |name: &str| Slot::of(types, CAR, &format!("<{name}>k__BackingField"));
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                crew: own("Crew")?,
                mate: own("SubCrew")?,
                mates: Family::of(types, MATE)?,
                alone: Slot::of(types, CAR, "_IsStandAlone")?,
                triggers: Slot::of(types, HOLDER, "_Triggers")?,
                trigger: Slot::of(
                    types,
                    "chainsaw.InteractHolder.TriggerContainer",
                    "_Trigger",
                )?,
                name: Slot::of(types, TRIGGER, "UniqueName")?,
                // As do motor só têm endereço com o jogo aberto: no fim, para não esconderem o que falta acima.
                is_ready: function(types, MATE, "IsRideOnStadbyOK", &[])?,
                execute: function(
                    types,
                    TRIGGER,
                    "execute",
                    &["via.GameObject", "chainsaw.collision.GimmickSensorUserData"],
                )?,
                words: Words::find(types)?,
                object: function(types, "via.Component", "get_GameObject", &[])?,
                part: function(types, "via.GameObject", "getComponent", &["System.Type"])?,
            })
        }
    }

    fn sits(&self, car: Object) -> bool {
        self.mate.get(car).is_some()
    }

    fn is_ready(&self, c: Object, car: Object) -> bool {
        let mate = self.mate.get(car).filter(|m| self.mates.has(*m));
        mate.is_some_and(|m| (self.is_ready)(c, m))
    }

    /// Senta-o. O jogo não confere nada por este caminho: com alguém já no lugar, ele recomeçaria a sentar.
    fn sit(&self, c: Object, car: Object, body: Object) -> Option<()> {
        let alone = ProcessMemory.block(self.alone.at(car)?, 1)?;
        let is_free = self.crew.get(car).is_none() && !self.sits(car) && alone == [0];
        let class = self.words.class(c, HOLDER).filter(|_| is_free)?;
        let holder = some((self.part)(c, some((self.object)(c, car))?, class))?;
        let all = array(self.triggers.get(holder)?).into_iter();
        let mut all = all.filter_map(|key| self.trigger.get(some(key)?));
        let own = all.find(|t| self.name.get(*t).and_then(text).as_deref() == Some(RIDE))?;
        (self.execute)(c, own, body, std::ptr::null_mut());
        Some(())
    }
}

/// O que há de cada veículo neste jogo, um a um: na busca inteira, o primeiro que faltasse esconderia os outros.
#[cfg(test)]
pub fn check(types: &Db) -> [Result<(), String>; 3] {
    [
        Rail::find(types).map(drop),
        Ski::find(types).map(drop),
        Mate::find(types).map(drop),
    ]
}

/// Quanto separa, na conta da sala, um trilho do outro.
const APART: f32 = 1_000.0;

pub struct Calls {
    kinds: Kinds<Kind>,
    rail: Result<Rail, String>,
    ski: Result<Ski, String>,
    mate: Result<Mate, String>,
    aboard: Is,
    place: GetFour,
    turn: GetFour,
    put: SetFour,
    face: SetFour,
    body: Slot,
    warp: Do,
    /// De onde o jogo parte a cada conta, e não do objeto: ele soma aqui o que o barco andou. É no plano da água, e contado a partir do
    /// ponto dele no barco.
    base: Slot,
    /// Para onde o barco olha: é daqui que sai o giro dele.
    looks: [Slot; 2],
    crew: Get,
    /// "Não atira o arpão", do próprio jogo.
    unarmed: Slot,
}

impl Calls {
    /// O que não se achou neste jogo, e o que deixa de funcionar por isso.
    pub fn lacks(&self) -> Vec<String> {
        let all = [
            ("o vagonete", self.rail.as_ref().err()),
            ("o jet ski", self.ski.as_ref().err()),
            ("o lugar do parceiro no vagonete", self.mate.as_ref().err()),
        ];
        let all = all.into_iter();
        all.filter_map(|(what, why)| Some(format!("{what} fica o de cada jogo: {}", why?)))
            .collect()
    }

    pub fn find(types: &Db) -> Result<Self, String> {
        const BOAT: &str = "chainsaw.GmBoat";
        const SPOT: &str = "via.Transform";
        const BODY: &str = "via.physics.CharacterController";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                kinds: Kinds::of(
                    types,
                    [
                        (BOAT.to_string(), Kind::Boat),
                        ("chainsaw.GmRailCar".to_string(), Kind::Rail),
                        ("chainsaw.GmJetSki".to_string(), Kind::Ski),
                    ],
                )?,
                rail: Rail::find(types),
                ski: Ski::find(types),
                mate: Mate::find(types),
                aboard: function(types, BOAT, "get_IsGetOn", &[])?,
                place: function(types, SPOT, "get_Position", &[])?,
                turn: function(types, SPOT, "get_Rotation", &[])?,
                put: function(types, SPOT, "set_Position", &["via.vec3"])?,
                face: function(types, SPOT, "set_Rotation", &["via.Quaternion"])?,
                body: Slot::of(types, BOAT, "_boatCharacterController")?,
                warp: function(types, BODY, "warp", &[])?,
                base: Slot::of(types, BOAT, "_GameObjectPos")?,
                looks: [
                    Slot::of(types, BOAT, "_LookVec")?,
                    Slot::of(types, BOAT, "_BoatLook")?,
                ],
                crew: function(types, BOAT, "get_CrewPL", &[])?,
                unarmed: Slot::of(types, "chainsaw.BoatCrewPL", "_DisableHarpoon")?,
            })
        }
    }

    fn is_aboard(&self, c: Object, part: Object) -> bool {
        match self.kinds.find(part) {
            Some(Kind::Boat) => (self.aboard)(c, part),
            Some(Kind::Rail) => (self.rail.as_ref()).is_ok_and(|r| r.aboard(c, part)),
            Some(Kind::Ski) => (self.ski.as_ref()).is_ok_and(|s| s.aboard(c, part)),
            None => false,
        }
    }

    fn rail(&self, part: Object) -> Option<&Rail> {
        (self.rail.as_ref().ok()).filter(|_| self.kinds.find(part) == Some(Kind::Rail))
    }

    fn ski(&self, part: Object) -> Option<&Ski> {
        (self.ski.as_ref().ok()).filter(|_| self.kinds.find(part) == Some(Kind::Ski))
    }

    fn at(&self, c: Object, boat: &Boat) -> Place {
        let (mut at, mut turn) = (Four([0.0; 4]), Four([0.0; 4]));
        let ski = self.ski(boat.part);
        if let Some((ski, body)) = ski.and_then(|s| Some((s, s.body(boat.part)?))) {
            (ski.place)(&mut at, c, body);
            (ski.turn)(&mut turn, c, body);
        } else {
            (self.place)(&mut at, c, boat.spot);
            (self.turn)(&mut turn, c, boat.spot);
        }
        let [x, y, z, _] = at.0;
        Place {
            at: [x, y, z],
            turn: turn.0,
        }
    }

    fn take(&self, c: Object, boat: &Boat, from: Place, to: Place) {
        if let Some(ski) = self.ski(boat.part) {
            return ski.take(c, boat.part, to);
        }
        let [x, y, z] = to.at;
        (self.put)(c, boat.spot, &Four([x, y, z, 0.0]));
        (self.face)(c, boat.spot, &Four(to.turn));
        let change = |slot: &Slot, how: &dyn Fn([f32; 3]) -> [f32; 3]| {
            if let Some(at) = slot.at(boat.part) {
                let at = std::ptr::with_exposed_provenance_mut::<[f32; 3]>(at as usize);
                // SAFETY: três números de um objeto vivo do jogo, na etapa em que ele deixa mexer no cenário.
                unsafe { at.write(how(at.read())) };
            }
        };
        change(&self.base, &|[bx, by, bz]| {
            [bx + x - from.at[0], by, bz + z - from.at[2]]
        });
        if let Some(ahead) = ahead(to.turn) {
            self.looks.iter().for_each(|l| change(l, &|_| ahead));
        }
        // O corpo físico dele não segue sozinho: na conta seguinte o jogo voltaria ao lugar antigo.
        if let Some(body) = self.body.get(boat.part) {
            (self.warp)(c, body);
        }
    }

    /// Troca o "não atira", e diz como estava.
    fn disarm(&self, c: Object, boat: &Boat, on: bool) -> Option<bool> {
        let at = self.unarmed.at(some((self.crew)(c, boat.part))?)?;
        let at = std::ptr::with_exposed_provenance_mut::<u8>(at as usize);
        // SAFETY: um sim ou não de um objeto vivo do jogo, na etapa em que ele deixa mexer no cenário.
        unsafe {
            let before = at.read() != 0;
            at.write(u8::from(on));
            Some(before)
        }
    }
}

#[derive(Clone, Copy)]
struct Boat {
    code: u32,
    part: Object,
    spot: Object,
}

// SAFETY: são só endereços; quem os usa é a etapa do jogo, que confere antes se o barco ainda existe.
unsafe impl Send for Boat {}

#[derive(Default)]
pub struct Boats {
    trip: Trip,
    near: Vec<Boat>,
    /// Onde o vagonete estava no quadro anterior.
    rolled: Option<f32>,
    looked: Option<Instant>,
    last: Option<Instant>,
    /// O que se diz aos amigos.
    said: String,
    /// O barco em que a pessoa está, e o lugar dela nele.
    mine: Option<(u32, Place, [f32; 3])>,
    duty: Option<Duty>,
    is_ski: bool,
    /// Como o jogo daqui tinha deixado o arpão, antes de ele passar ao amigo.
    before: Option<bool>,
    /// O último pedido para sentar o parceiro.
    sat: Option<Instant>,
}

/// O que fazer com o parceiro que, no jogo de quem hospeda, está sentado num veículo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Escort {
    /// O veículo não está carregado aqui, ou não é dos que precisam dele.
    Leave,
    /// Já está sentado, ou a caminho.
    Sits,
    /// Trazê-lo para aqui, e pedir.
    Bring([f32; 3]),
}

/// O que um amigo disse do veículo em que está.
pub type Other = (Rider, Option<Told>);

impl Boats {
    /// Um quadro. `me` = o lugar da pessoa e para onde ela olha, no sentido do motor; `tie` desempata quem entra junto.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        c: Object,
        calls: &Calls,
        things: impl FnOnce() -> Vec<(u32, Object, Object)>,
        me: ([f32; 3], f32),
        tie: u32,
        others: &[Other],
        ms: i64,
    ) {
        let now = Instant::now();
        let passed = self
            .last
            .replace(now)
            .map_or(0.0, |at| (now - at).as_secs_f32());
        // Com uma por perto, em todo quadro: a que saiu do cenário já não é de ninguém, e o lugar dela pode ser de outra coisa.
        if !self.near.is_empty() || self.looked.is_none_or(|at| now - at >= LOOK) {
            self.looked = Some(now);
            let all = things().into_iter();
            self.near = all
                .map(|(code, part, spot)| Boat { code, part, spot })
                .collect();
        }
        let alive = |b: &&Boat| calls.is_aboard(c, b.part);
        let boat = self.near.iter().find(alive).copied();
        let here = boat.map(|b| (b.code, calls.at(c, &b)));
        let rail = boat.and_then(|b| calls.rail(b.part).map(|r| (r, b.part)));
        let on_rail = rail.and_then(|(r, part)| r.at(part));
        // Com o jogo em pausa a velocidade continua escrita, e só o lugar diz que ele parou.
        let rolled = on_rail.map(|p| p.at[0]);
        let is_rolling = rolled != std::mem::replace(&mut self.rolled, rolled);
        let counted = here.map(|(code, place)| (code, on_rail.unwrap_or(place)));
        let duty = self.trip.step(counted, tie, others, passed, ms);
        if self.duty.map(name) != Some(name(duty)) {
            if self.duty.is_some() || duty != Duty::Out {
                tell(&format!("barco {:?}: {}", here.map(|h| h.0), name(duty)));
            }
            self.duty = Some(duty);
        }
        let (Some(boat), Some((code, mut place))) = (boat, here) else {
            (self.mine, self.before) = (None, None);
            self.said.clear();
            return;
        };
        let seat = place.inside(me.0, 0.0).0;
        if let Duty::Follows(Some(to)) = duty {
            if let Some(((rail, car), from)) = rail.zip(on_rail) {
                if let Some(goal) = self.trip.goal(ms).filter(|_| is_rolling) {
                    rail.take(car, from, goal, passed);
                }
            } else {
                calls.take(c, &boat, place, to);
                place = to;
            }
        }
        // Com alguém para atirar, quem dirige só dirige. Sozinho, volta a ser como o jogo deixou.
        let is_boat = calls.kinds.find(boat.part) == Some(Kind::Boat);
        if is_boat && duty == (Duty::Drives { alone: false }) {
            let was = calls.disarm(c, &boat, true);
            self.before = self.before.or(was);
        } else if let Some(was) = self.before.take() {
            calls.disarm(c, &boat, was);
        }
        self.is_ski = calls.ski(boat.part).is_some();
        self.mine = Some((code, place, seat));
        let rider = self.trip.rider(place, place.outside(seat, 0.0).0, me.1);
        let told = matches!(duty, Duty::Drives { .. }).then_some(Told {
            vehicle: code,
            place: on_rail.unwrap_or(place),
        });
        self.said = rider.map_or_else(String::new, |r| r.write());
        if let Some(told) = told {
            self.said = format!("{} {}", self.said, told.write());
        }
    }

    /// Quem joga aqui está num veículo.
    pub fn is_aboard(&self) -> bool {
        self.mine.is_some()
    }

    pub fn text(&self) -> Option<&str> {
        Some(self.said.as_str()).filter(|s| !s.is_empty())
    }

    /// Onde fica aqui o corpo do amigo número `n` a bordo do mesmo barco: à frente de quem joga, olhando para onde ele olha.
    pub fn seat(&self, rider: &Rider, n: usize, pose: &Pose) -> Option<Pose> {
        let (code, place, tiller) = self.mine?;
        let at = match self.is_ski {
            true => stern(tiller, n),
            false => bow(tiller, n),
        };
        let (at, yaw) = place.outside(at, rider.yaw);
        (code == rider.vehicle).then_some(Pose {
            at,
            // Na sala o giro cresce para o outro lado.
            yaw: -yaw,
            ..*pose
        })
    }

    fn cars<'a>(&'a self, calls: &'a Calls) -> impl Iterator<Item = (&'a Boat, &'a Mate)> {
        let mate = calls.mate.as_ref().ok().into_iter();
        mate.flat_map(move |m| {
            let cars = self.near.iter();
            cars.filter(|b| calls.kinds.find(b.part) == Some(Kind::Rail))
                .map(move |b| (b, m))
        })
    }

    /// O veículo em que o parceiro daqui está sentado, pronto para partir.
    pub fn mate(&self, c: Object, calls: &Calls) -> Option<u32> {
        let mut cars = self.cars(calls);
        cars.find(|(b, m)| m.is_ready(c, b.part))
            .map(|(b, _)| b.code)
    }

    /// Ele está sentado no mesmo vagonete que a pessoa daqui: quem o move é o jogo.
    pub fn has_both(&self, calls: &Calls) -> bool {
        let mut cars = self.cars(calls);
        cars.any(|(b, m)| m.sits(b.part) && m.crew.get(b.part).is_some())
    }

    /// No jogo de quem hospeda ele está sentado neste veículo. `at` = onde o daqui está.
    pub fn escort(&self, c: Object, calls: &Calls, vehicle: u32, at: [f32; 3]) -> Escort {
        // Sentado noutro, fica nesse até descer: tirá-lo a meio do caminho deixaria aquele sem parceiro.
        if self
            .cars(calls)
            .any(|(b, m)| b.code != vehicle && m.sits(b.part))
        {
            return Escort::Sits;
        }
        let mut cars = self.cars(calls);
        let Some((car, mate)) = cars.find(|(b, _)| b.code == vehicle) else {
            return Escort::Leave;
        };
        let step = calls.rail(car.part).and_then(|r| r.step.at(car.part));
        let waits = step.and_then(|at| ProcessMemory.u32(at)) == Some(WAITING);
        if mate.sits(car.part) || !waits {
            return Escort::Sits;
        }
        let place = calls.at(c, car).at;
        let far: f32 = (0..3).map(|i| (place[i] - at[i]).powi(2)).sum();
        Escort::Bring(if far.sqrt() > BESIDE_M { place } else { at })
    }

    /// Pede ao jogo que o sente, sem insistir a cada quadro. `body` = o corpo dele.
    pub fn sit(&mut self, c: Object, calls: &Calls, vehicle: u32, body: Object) {
        let now = Instant::now();
        if self.sat.is_some_and(|at| now - at < SIT_AGAIN) {
            return;
        }
        self.sat = Some(now);
        let mut cars = self.cars(calls);
        let car = cars.find(|(b, _)| b.code == vehicle);
        let done = car.and_then(|(b, m)| m.sit(c, b.part, body)).is_some();
        tell(&format!("o parceiro senta no vagonete {vehicle}: {done}"));
    }

    /// Trocar quem dirige.
    pub fn swap(&mut self, others: &[Other]) {
        self.trip.swap(others);
    }

    pub fn end(&mut self, c: Object, calls: &Calls) {
        let boat = |code| self.near.iter().find(|b| b.code == code).copied();
        if let (Some(was), Some((code, ..))) = (self.before, self.mine)
            && let Some(boat) = boat(code).filter(|b| calls.kinds.find(b.part) == Some(Kind::Boat))
        {
            calls.disarm(c, &boat, was);
        }
        *self = Self::default();
    }
}

fn bow([x, y, z]: [f32; 3], n: usize) -> [f32; 3] {
    [x, y, z + BOW_M - APART_M * n as f32]
}

fn stern([x, y, z]: [f32; 3], n: usize) -> [f32; 3] {
    [x, y, z + STERN_M - APART_M * n as f32]
}

/// Para onde aponta quem tem este giro, no plano da água. `None` = para cima ou para baixo.
fn ahead([x, y, z, w]: [f32; 4]) -> Option<[f32; 3]> {
    let (side, front) = (2.0 * (x * z + w * y), 1.0 - 2.0 * (x * x + y * y));
    let long = side.hypot(front);
    (long > 0.01).then(|| [side / long, 0.0, front / long])
}

fn name(duty: Duty) -> &'static str {
    match duty {
        Duty::Out => "ninguém daqui nele",
        Duty::Drives { alone: true } => "dirigindo, sem mais ninguém",
        Duty::Drives { alone: false } => "dirigindo, com um amigo a bordo",
        Duty::Follows(_) => "a bordo, e um amigo dirige",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_sits_on_the_one_at_the_tiller() {
        let me = [0.1, 0.4, -1.2];
        let far = |n| bow(me, n)[2] - me[2];
        assert!(far(0) > 1.0 && far(1) > 0.5 && far(0) - far(1) > 0.5);
        // No jet ski, atrás da Ashley.
        let back = |n| stern(me, n)[2] - me[2];
        assert!(back(0) < -1.0 && back(0) - back(1) > 0.5);
    }

    #[test]
    fn the_turn_gives_the_way_the_game_notes() {
        // Lidos no jogo, no mesmo instante: o giro do barco e o `_BoatLook`.
        let [x, _, z] = ahead([0.0, 0.990_829_4, 0.0, -0.135_118_74]).unwrap();
        assert!((x + 0.267_79).abs() < 0.001 && (z + 0.963_48).abs() < 0.001);
        // As ondas o inclinam, e ele continua a olhar para o mesmo lado, no plano.
        let [x, y, z] = ahead([0.05, 0.990_829_4, 0.02, -0.135_118_74]).unwrap();
        assert!(y == 0.0 && (x.hypot(z) - 1.0).abs() < 0.001 && z < -0.9);
        let up = std::f32::consts::FRAC_1_SQRT_2;
        assert_eq!(ahead([-up, 0.0, 0.0, up]), None);
    }
}

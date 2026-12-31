//! Um Dark Souls III de mentira, com o mesmo código de co-op da DLL: um mapa, quem está nele e as marcas do save.

#![allow(dead_code)]

use mb_coop::{Ally, AllyOrder, AllyState};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use mb_darksouls3_coop::{
    Act, Coop, Engine, GAME_ID, Line, Look, Make, Mark, Nest, Now, Pose, Rules, Someone, Summoned,
    Topic, View, Way, Write, about, coop, entity_id, offered,
};
use mb_shim::link::{Identity, Link, STATE_CONNECTED, string_value};
use mb_shim::reading::{self, Tracker};
use mb_shim::session::{texts, yes};
use mb_shim::v1::{
    Capability, CommandResult, EntityRef, EntityState, Rotation, Side, Value, Vec3, WorldState,
    command::Op, command_result::Payload, value::Kind,
};

pub const ME: u32 = 0x1006_8000;
const FIRST_MADE: u32 = 0x1007_0000;
/// O que se anda por segundo.
const PACE: f32 = 6.0;

#[derive(Clone, Debug, Default)]
pub struct Person {
    pub name: String,
    pub at: [f32; 3],
    pub yaw: f32,
    pub health: [i32; 2],
    pub hostile: bool,
    pub record: String,
    pub body: String,
    pub made: bool,
    pub friend: bool,
    pub strikes: u32,
    pub striking: bool,
    /// De um inimigo: o golpe em curso ([`Someone::blow`]).
    pub blow: String,
    /// O quadro dele, e o que escolhe a mistura ([`Someone::phase`], [`Someone::blend`]).
    pub phase: Option<f32>,
    pub blend: Vec<f32>,
    /// O que ela pede ao corpo agora ([`Someone::asks`]).
    pub asks: String,
    /// O que ele tem na mão, no nome do jogo.
    pub hand: String,
    /// O que ela faz, nos números do jogo de verdade ([`Someone::flags`]).
    pub flags: u32,
    /// O golpe em que está presa ([`Someone::scene`]).
    pub scene: String,
    /// De um amigo que joga em VR: chegam a cabeça, a mão esquerda e a direita.
    pub vr: [bool; 3],
}

/// Um inimigo num instante de uma luta gravada no jogo de verdade.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    /// Segundos desde o começo.
    pub at_s: f32,
    pub at: [f32; 3],
    /// Graus do contrato.
    pub yaw: f32,
    /// A animação em curso.
    pub doing: i32,
    /// Da pessoa: o que ela pede ao corpo, com `_` no lugar dos espaços.
    pub asks: Option<String>,
    /// O quadro do movimento, e o que escolhe a mistura dele.
    pub phase: Option<f32>,
    pub blend: Vec<f32>,
}

impl Shot {
    /// `SEGUNDOS ID X Y Z GIRO ANIMAÇÃO`, uma por linha. No fim pode vir `=QUADRO` ou `=QUADRO,VALOR,...` (`x` = não se sabe): então a
    /// animação é um movimento qualquer, e não só um golpe.
    pub fn read(line: &str) -> Option<(u32, Self)> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |i: usize| words.get(i)?.parse::<f32>().ok();
        let last = words.get(7).copied().unwrap_or_default();
        let told = last.strip_prefix('=').map(|t| {
            let value = |v: &str| v.parse().unwrap_or(f32::NAN);
            t.split(',').map(value).collect::<Vec<f32>>()
        });
        let shot = Self {
            at_s: number(0)?,
            at: [number(2)?, number(3)?, number(4)?],
            yaw: number(5)?,
            doing: words.get(6)?.parse().ok()?,
            asks: (words.get(7).filter(|_| told.is_none()))
                .map(|w| w.replace('_', " ").trim().into()),
            phase: told.as_ref().and_then(|t| t.first().copied()),
            blend: told.map_or_else(Vec::new, |t| t[1..].to_vec()),
        };
        Some((words.get(1)?.parse().ok()?, shot))
    }

    /// Entre dois instantes, o lugar e o giro deslizam.
    fn between(all: &[Self], at_s: f32) -> Option<Self> {
        let next = all.partition_point(|s| s.at_s <= at_s);
        let (a, b) = (all.get(next.checked_sub(1)?)?, all.get(next)?);
        let k = (at_s - a.at_s) / (b.at_s - a.at_s).max(1e-3);
        let turn = (b.yaw - a.yaw + 180.0).rem_euclid(360.0) - 180.0;
        Some(Self {
            at_s,
            at: std::array::from_fn(|i| a.at[i] + (b.at[i] - a.at[i]) * k),
            yaw: a.yaw + turn * k,
            doing: a.doing,
            asks: a.asks.clone(),
            // Só desliza dentro do mesmo movimento.
            phase: (a.phase.zip(b.phase)).map(|(p, q)| if q > p { p + (q - p) * k } else { p }),
            blend: a.blend.clone(),
        })
    }
}

#[derive(Default)]
pub struct World {
    pub people: BTreeMap<u32, Person>,
    pub marks: BTreeMap<u32, (bool, String, bool)>,
    /// O que se fez em cada uma.
    pub acts: HashMap<u32, (Act, String)>,
    /// Marcas de mapas que não carregaram: o jogo as tem, e a lista não.
    pub far: BTreeMap<u32, bool>,
    /// Os itens de entrega única: já recebido, e quantas vezes o jogo o deu.
    pub items: BTreeMap<u32, (bool, u32)>,
    /// Os elevadores: de que lado estão.
    pub lifts: BTreeMap<u32, bool>,
    /// As cenas que esperam a sala inteira: já vista, e se a pessoa está nela agora.
    pub scenes: BTreeMap<String, (bool, bool)>,
    pub place: String,
    /// Na tela de carregamento, ou no menu.
    pub loading: bool,
    pub said: Vec<String>,
    pub souls: i32,
    /// O que o jogo quis dar por um inimigo, e ficou à espera da sala.
    pub earned: Vec<(u32, i32)>,
    /// Cada aviso de vida zerada: a hora (Unix, em ms), quem, e se ainda estava vivo.
    pub deaths: Vec<(u128, u32, bool)>,
    /// Marcas ligadas por conta de um amigo.
    pub raised: Vec<u32>,
    /// Quantas vezes alguém andou e quantas foi levado.
    pub walked: u32,
    pub jumped: u32,
    /// Quem morrer espera a sala; onde ela mandou nascer; a fogueira em que se está; e a câmera de quem assiste.
    pub held: bool,
    pub back: Option<String>,
    /// Quando quem a sala soltou fica de pé.
    pub rises: Option<Instant>,
    pub resting: Option<String>,
    pub view: Option<View>,
    /// O corpo que a pessoa criou e veste ([`Engine::body`]).
    pub worn: Option<String>,
    /// O que cada inimigo faz sozinho, e desde quando; no fim, recomeça.
    pub films: HashMap<u32, (Vec<Shot>, Instant)>,
    /// O que chegou pela rede de cada inimigo: `MS CHAVE GOLPE QUADRO MISTURA`, as últimas.
    pub heard: VecDeque<String>,
    /// Quem repete uma luta se cura quando fica com menos da metade da vida, um pouco depois: a luta dura.
    pub heals: bool,
    /// Num jogo que o declara (`other_game`): os lugares carregados, os que chegam, quem está escondido, quem já foi derrotado e quem a
    /// sala mandou nascer.
    pub open: Vec<String>,
    pub coming: Vec<String>,
    pub hidden: BTreeSet<u32>,
    pub beaten: BTreeSet<u32>,
    pub summoned: Vec<u32>,
    /// Os de cena desligada, e como cada ficha estava quando o jogo a autorizou.
    pub off: BTreeSet<u32>,
    pub births: BTreeMap<u32, Nest>,
    /// Num jogo que dá um aliado a quem joga: como ele está aqui, e como quem hospeda diz que ele está.
    pub allies: BTreeMap<u32, Ally>,
    pub attended: BTreeMap<u32, AllyState>,
    low: HashMap<u32, Instant>,
    ways: HashMap<u32, (Way, Instant)>,
    asked: Option<(Make, Instant)>,
    born: Option<u32>,
    count: u32,
}

impl World {
    pub fn me(&mut self) -> &mut Person {
        self.people.get_mut(&ME).expect("quem joga")
    }

    pub fn friend(&self) -> Option<(u32, Person)> {
        let mut all = self.people.iter().filter(|(_, p)| p.friend);
        all.next().map(|(id, p)| (*id, p.clone()))
    }

    pub fn strike(&mut self, id: u32, lost: i32) {
        if let Some(p) = self.people.get_mut(&id) {
            let least = i32::from(p.friend);
            let left = (p.health[0] - lost).max(least);
            self.live_with(id, left);
        }
    }

    /// Quem cai rende almas a quem joga, como no jogo de verdade.
    fn live_with(&mut self, id: u32, health: i32) {
        if let Some(p) = self.people.get_mut(&id) {
            if health <= 0 {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                let ms = now.map_or(0, |t| t.as_millis());
                self.deaths.push((ms, id, p.health[0] > 0));
            }
            let fell = p.health[0] > 0 && health <= 0 && !p.made;
            p.health[0] = health;
            if fell {
                self.earned.push((id, 60));
            }
        }
    }

    fn live(&mut self, seconds: f32) {
        let now = Instant::now();
        if self.rises.take_if(|at| now >= *at).is_some() {
            let me = self.me();
            me.health[0] = me.health[1];
        }
        self.ways
            .retain(|_, (_, at)| now - *at < Duration::from_millis(300));
        for (id, (way, _)) in &self.ways {
            if let Some(p) = self.people.get_mut(id) {
                p.at[0] += way.ahead[0] * PACE * seconds;
                p.at[2] += way.ahead[1] * PACE * seconds;
                p.yaw = way.yaw;
                self.walked += u32::from(way.ahead != [0.0; 2]);
            }
        }
        for (id, (film, since)) in &self.films {
            let long = film.last().map_or(0.0, |s| s.at_s);
            let at_s = since.elapsed().as_secs_f32() % long.max(1e-3);
            let shot = Shot::between(film, at_s);
            if let Some((p, shot)) = self
                .people
                .get_mut(id)
                .zip(shot)
                .filter(|(p, _)| p.health[0] > 0)
            {
                (p.at, p.yaw) = (shot.at, shot.yaw);
                if let Some(asks) = shot.asks {
                    p.asks = asks;
                } else {
                    p.striking =
                        shot.phase.is_some() || (3_000..4_000).contains(&(shot.doing % 1_000_000));
                    (p.phase, p.blend) = (shot.phase, shot.blend);
                    p.blow = match shot.phase {
                        // Aqui é o número de um movimento, que usa os 32 bits.
                        Some(_) => (shot.doing as u32).to_string(),
                        None => shot.doing.to_string(),
                    };
                }
            }
        }
        for id in self.films.keys().filter(|_| self.heals) {
            let Some(p) = self.people.get_mut(id) else {
                continue;
            };
            if p.health[0] <= 0 || p.health[0] * 2 >= p.health[1] {
                self.low.remove(id);
            } else if self.low.entry(*id).or_insert(now).elapsed() > Duration::from_millis(900) {
                p.health[0] = p.health[1];
            }
        }
        let ready = |(_, at): &mut (Make, Instant)| now - *at > Duration::from_millis(60);
        if let Some((make, _)) = self.asked.take_if(ready) {
            let id = FIRST_MADE + self.count;
            self.count += 1;
            let made = Person {
                at: make.at,
                yaw: make.yaw,
                health: [326, 326],
                hostile: true,
                record: make.record,
                body: make.body,
                made: true,
                ..Person::default()
            };
            self.people.insert(id, made);
            self.born = Some(id);
        }
    }
}

#[derive(Clone, Default)]
pub struct Fake(Arc<Mutex<World>>);

impl Fake {
    pub fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Engine for Fake {
    fn make(&mut self, make: &Make) -> Result<(), String> {
        let mut w = self.world();
        if w.asked.is_some() {
            return Err("ocupado".into());
        }
        if make.body == "impossivel" {
            return Err("o jogo não fez este corpo".into());
        }
        (w.asked, w.born) = (Some((make.clone(), Instant::now())), None);
        Ok(())
    }
    fn made(&mut self) -> Option<u32> {
        self.world().born.take()
    }
    fn befriend(&mut self, id: u32) {
        if let Some(p) = self.world().people.get_mut(&id) {
            (p.friend, p.hostile) = (true, false);
        }
    }
    fn remove(&mut self, id: u32) {
        assert_ne!(id, ME);
        let gone = self.world().people.remove(&id);
        assert!(gone.is_none_or(|p| p.made), "só o que criamos some");
    }
    fn switches(&mut self) -> Vec<(u32, bool)> {
        let w = self.world();
        w.lifts.iter().map(|(id, on)| (*id, *on)).collect()
    }

    fn switch(&mut self, id: u32, on: bool) -> Result<bool, String> {
        let mut w = self.world();
        let lift = w.lifts.get_mut(&id);
        Ok(lift.map(|side| *side = on).is_some())
    }

    fn allies(&mut self) -> Vec<Ally> {
        let w = self.world();
        let here = w.allies.values().filter(|a| w.people.contains_key(&a.id));
        here.copied().collect()
    }
    fn order(&mut self, id: u32, order: AllyOrder) {
        if let Some(a) = self.world().allies.get_mut(&id) {
            a.order = Some(order);
        }
    }
    fn lay(&mut self, id: u32, down: bool) {
        if let Some(a) = self.world().allies.get_mut(&id) {
            a.state = if down {
                AllyState::Down
            } else {
                AllyState::Following
            };
        }
    }
    fn attend(&mut self, id: u32, state: AllyState) {
        self.world().attended.insert(id, state);
    }

    fn body(&mut self) -> Option<String> {
        self.world().worn.clone()
    }
    fn steer(&mut self, id: u32, way: Way) {
        self.world().ways.insert(id, (way, Instant::now()));
    }
    fn guide(&mut self, id: u32, pose: &Pose) {
        if let Some(p) = self.world().people.get_mut(&id) {
            (p.at, p.yaw) = (pose.at, pose.yaw);
            let hands = pose.body.map(|b| (b.left.is_some(), b.right.is_some()));
            p.vr = hands.map_or([false; 3], |(left, right)| [true, left, right]);
        }
    }
    fn place(&mut self, id: u32, at: [f32; 3], yaw: f32) {
        let mut w = self.world();
        w.jumped += 1;
        if let Some(p) = w.people.get_mut(&id) {
            (p.at, p.yaw) = (at, yaw);
        }
    }
    fn strike(&mut self, id: u32) {
        if let Some(p) = self.world().people.get_mut(&id) {
            p.strikes += 1;
        }
    }
    fn set_health(&mut self, id: u32, health: i32) {
        self.world().live_with(id, health);
    }
    fn add_health(&mut self, id: u32, by: i32) {
        let mut w = self.world();
        if let Some(health) = w.people.get(&id).map(|p| p.health) {
            w.live_with(id, (health[0] + by).clamp(0, health[1]));
        }
    }
    fn ask(&mut self, id: u32, what: &str) {
        if let Some(p) = self.world().people.get_mut(&id) {
            p.asks = what.into();
        }
    }

    fn act(&mut self, id: u32) -> Option<(Act, String)> {
        self.world().acts.get(&id).cloned()
    }
    fn marks(&mut self) -> Option<Vec<Mark>> {
        let w = self.world();
        let mark = |(id, (milestone, name, on)): (&u32, &(bool, String, bool))| Mark {
            id: *id,
            milestone: *milestone,
            name: name.clone(),
            on: *on,
        };
        (!w.loading).then(|| w.marks.iter().map(mark).collect())
    }
    fn raise(&mut self, ids: &[u32]) -> Result<Vec<(u32, bool)>, String> {
        let mut w = self.world();
        if w.loading {
            return Err("carregando".into());
        }
        let mut one = |id: u32| {
            let near = w.marks.get_mut(&id).map(|m| &mut m.2);
            match near {
                Some(on) => *on = true,
                None => match w.far.get_mut(&id) {
                    Some(on) => *on = true,
                    None => return (id, false),
                },
            }
            (id, true)
        };
        Ok(ids.iter().map(|id| one(*id)).collect())
    }
    fn lines(&mut self) -> Vec<Line> {
        let line = |(key, (seen, here)): (&String, &(bool, bool))| Line {
            together: Some(*here),
            ..Line::new(key, Topic::World, "", Now::Mark(*seen))
        };
        self.world().scenes.iter().map(line).collect()
    }
    fn write(&mut self, writes: &[Write]) -> Result<Vec<bool>, String> {
        let mut w = self.world();
        for write in writes {
            // Vista com a sala, ou já vista por um amigo.
            w.scenes.insert(write.key.clone(), (true, false));
        }
        Ok(vec![true; writes.len()])
    }
    fn saves(&self) -> Option<String> {
        std::env::var("MODBRIDGE_SAVES_FALSOS").ok()
    }
    fn say(&mut self, text: &str) {
        self.world().said.push(text.into());
    }
    fn hold(&mut self, on: bool) {
        self.world().held = on;
    }
    fn release(&mut self, place: &str) {
        let mut w = self.world();
        w.back = Some(place.into());
        w.rises = Some(Instant::now() + Duration::from_millis(800));
    }
    fn home(&self) -> Option<String> {
        Some("4002951".into())
    }
    fn resting(&self) -> Option<String> {
        self.world().resting.clone()
    }
    fn watch(&mut self, view: Option<View>) {
        self.world().view = view;
    }
    fn places(&mut self) -> Vec<String> {
        self.world().open.clone()
    }
    /// Todos são do primeiro lugar.
    fn place_of(&self, _: u32) -> Option<String> {
        self.world().open.first().cloned()
    }
    fn spares(&self, _: u32) -> bool {
        false
    }
    fn veil(&mut self, id: u32, on: bool) {
        let mut w = self.world();
        if on {
            w.hidden.insert(id);
        } else {
            w.hidden.remove(&id);
        }
    }
    fn birth(&self, id: u32) -> Option<Nest> {
        self.world().births.get(&id).cloned()
    }
    /// Nasce onde o pedido diz, ou ao lado de quem joga.
    fn summon(&mut self, id: u32, birth: Option<&Nest>) -> Result<Summoned, String> {
        let mut w = self.world();
        w.summoned.push(id);
        if w.beaten.contains(&id) {
            return Ok(Summoned::Fallen);
        }
        if w.off.contains(&id) {
            return Ok(Summoned::Later);
        }
        if !w.people.contains_key(&id) {
            let mut at = w.me().at;
            at[0] += 3.0;
            if let Some(birth) = birth {
                at = birth.at;
                w.births.insert(id, birth.clone());
            }
            let foe = Person {
                name: "Chamado".into(),
                at,
                health: [1000; 2],
                hostile: true,
                ..Person::default()
            };
            w.people.insert(id, foe);
        }
        Ok(Summoned::Comes)
    }
}

fn state(id: u32, p: &Person, w: &World) -> EntityState {
    let yes = |on| Value {
        kind: Some(Kind::BoolValue(on)),
    };
    let tags = match (id == ME, p.hostile) {
        (true, _) => vec!["player".to_string(), "local".into()],
        (false, false) if w.allies.contains_key(&id) => {
            vec!["npc".into(), "friendly".into(), "ally".into()]
        }
        (false, true) => vec!["npc".into(), "hostile".into()],
        (false, false) => vec!["npc".into()],
    };
    let [x, y, z] = p.at.map(f64::from);
    EntityState {
        r#ref: Some(EntityRef {
            game: GAME_ID.into(),
            session: String::new(),
            id: entity_id(id),
        }),
        r#type: if id == ME { "player" } else { "c1430" }.into(),
        name: p.name.clone(),
        position: Some(Vec3 { x, y, z }),
        rotation: Some(Rotation {
            yaw: p.yaw,
            ..Rotation::default()
        }),
        health: p.health[0].into(),
        max_health: p.health[1].into(),
        alive: p.health[0] > 0,
        world: w.place.clone(),
        tags,
        extra: (w
            .births
            .get(&id)
            .map(|b| ("birth".to_string(), b.value()))
            .into_iter())
        .chain([
            ("dynamic".into(), yes(p.made)),
            ("record".into(), string_value(&p.record)),
            (
                "experience".into(),
                Value {
                    kind: Some(Kind::IntValue(50)),
                },
            ),
        ])
        .collect(),
        ..EntityState::default()
    }
}

/// O jogo aberto e ligado a um bridge.
pub struct Game {
    pub fake: Fake,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Game {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Game {
    pub fn open(address: String, capabilities: &[&str], world: World) -> Self {
        let fake = Fake(Arc::new(Mutex::new(world)));
        let stop = Arc::new(AtomicBool::new(false));
        let capabilities: Vec<_> = (capabilities.iter())
            .map(|name| Capability {
                name: (*name).into(),
                version: 1,
                params: about(name, true),
            })
            .collect();
        let (game, end) = (fake.clone(), stop.clone());
        let thread = std::thread::spawn(move || play(address, capabilities, game, &end));
        Self {
            fake,
            stop,
            thread: Some(thread),
        }
    }
}

/// Com `MODBRIDGE_JOGO_FALSO=re4:22377325`, este jogo se apresenta como outro, nessa versão, com as regras de um em que os corpos vão aonde
/// mandamos quadro a quadro: serve de amigo a um jogo de verdade que não é o Dark Souls III.
fn other_game() -> Option<(String, String)> {
    let other = std::env::var("MODBRIDGE_JOGO_FALSO").ok()?;
    let (name, version) = other.split_once(':')?;
    Some((name.into(), version.into()))
}

const OTHER_RULES: Rules = Rules {
    game: "re4",
    saves: "*.sl2",
    unlisted: |_| true,
    guided: true,
    mirrored: true,
    around: 0.0,
    fastest: 0.0,
};

fn play(address: String, capabilities: Vec<Capability>, mut game: Fake, stop: &AtomicBool) {
    let (name, version) = other_game().unwrap_or((GAME_ID.into(), "1.15.2".into()));
    let id = Identity {
        game: name.clone(),
        game_version: version,
        shim_version: "teste".into(),
        instance_id: "jogo-de-mentira".into(),
        side: Side::Both,
        process_id: std::process::id(),
    };
    let mut capabilities = capabilities;
    if name != GAME_ID {
        // As aparências do outro jogo: é quem hospeda que as distribui.
        let looks = ["leon", "policial-motorista", "policial-passageiro"].map(|l| Look::new(l, l));
        let puppet = capabilities.iter_mut().find(|c| c.name == "coop.puppet");
        if let Some(c) = puppet {
            c.params.insert("looks".into(), offered(&looks));
            c.params.insert("allies".into(), yes(true));
        }
        let combat = capabilities.iter_mut().find(|c| c.name == "coop.combat");
        combat.map(|c| c.params.insert("confirmed".into(), yes(true)));
    }
    let link = Link::start(id, address, true, capabilities, HashMap::new());
    let room = if name == GAME_ID {
        coop()
    } else {
        Coop::new(OTHER_RULES)
    };
    let (mut coop, mut tracker, mut before) = (room, Tracker::default(), Vec::new());
    let (began, mut last, mut connected) = (Instant::now(), Instant::now(), false);
    while !stop.load(Relaxed) {
        let (people, now, place, about) = {
            let mut w = game.world();
            w.live(last.elapsed().as_secs_f32());
            last = Instant::now();
            let shown = !w.loading;
            // A pessoa vem primeiro.
            let mut all: Vec<_> = w.people.iter().filter(|_| shown).collect();
            all.sort_by_key(|(id, _)| **id != ME);
            let someone = |(id, p): &(&u32, &Person)| Someone {
                id: **id,
                player: **id == ME,
                at: p.at,
                yaw: p.yaw,
                health: p.health,
                striking: p.striking,
                asks: p.asks.clone(),
                scene: p.scene.clone(),
                hand: p.hand.clone(),
                flags: p.flags,
                blow: p.blow.clone(),
                phase: p.phase,
                blend: p.blend.clone(),
                foe: p.hostile && !w.open.is_empty(),
                ..Someone::default()
            };
            let people: Vec<_> = all.iter().map(someone).collect();
            let now: Vec<_> = (all.iter()).map(|(id, p)| state(**id, p, &w)).collect();
            let about = WorldState {
                world: w.place.clone(),
                save_id: "Teste#3".into(),
                extra: if name == GAME_ID {
                    HashMap::new()
                } else {
                    let list =
                        |all: &[String]| texts(&all.iter().map(String::as_str).collect::<Vec<_>>());
                    let (open, coming) = (list(&w.open), list(&w.coming));
                    HashMap::from([("places".into(), open), ("coming".into(), coming)])
                },
                ..WorldState::default()
            };
            (people, now, w.place.clone(), about)
        };
        let ms = began.elapsed().as_millis() as i64 + 1;
        let was = std::mem::replace(&mut connected, link.state() == STATE_CONNECTED);
        if was && !connected {
            coop.reset(&mut game);
        }
        while let Some(frame) = link.poll_coop_poses() {
            let mut w = game.world();
            for p in frame.poses.iter().filter(|p| p.blow != 0) {
                let (ms, blend) = (frame.time_ms, &p.blend);
                let line = format!("{ms} {:x} {} {} {blend:?}", p.key, p.blow, p.phase);
                w.heard.push_back(line);
            }
            let old = w.heard.len().saturating_sub(20_000);
            w.heard.drain(..old);
            drop(w);
            coop.incoming(&frame, ms);
        }
        while let Some(command) = link.poll_command() {
            let result = match &command.op {
                Some(Op::Coop(r)) => coop.answer(&mut game, &command, r, &people, ms),
                Some(Op::GetWorld(_)) => Some(CommandResult {
                    request_id: command.request_id,
                    payload: Some(Payload::World(about.clone())),
                    ..CommandResult::default()
                }),
                Some(Op::Chat(c)) => {
                    game.say(&c.message);
                    Some(mb_shim::link::plain_result(
                        command.request_id,
                        mb_shim::v1::ResultCode::Ok,
                        "",
                    ))
                }
                _ => Some(reading::answer(&command, &now)),
            };
            result.into_iter().for_each(|r| link.send_result(r));
        }
        if coop.is_sharing() && !people.is_empty() {
            let mut w = game.world();
            let all = w.items.iter().map(|(id, i)| (*id, i.0)).collect();
            for id in coop.items(all, |id| format!("Item {id}")) {
                let item = w.items.get_mut(&id).expect("um item deste jogo");
                *item = (true, item.1 + 1);
            }
        }
        for (enemy, amount) in std::mem::take(&mut game.world().earned) {
            coop.earned(enemy, amount, ms);
        }
        let out = coop.tick(&mut game, &people, &place, ms);
        {
            let mut w = game.world();
            w.souls += out.rewards.iter().sum::<i32>();
            w.raised.extend(&out.raised);
        }
        out.results.into_iter().for_each(|r| link.send_result(r));
        out.events.into_iter().for_each(|e| link.emit_event(e));
        if let Some(frame) = out.poses {
            link.send_coop_poses(frame);
        }
        if connected {
            if !before.is_empty() && !now.is_empty() {
                for event in reading::events(&before, &now) {
                    link.emit_event(event);
                }
            }
            before.clone_from(&now);
            if let Some(snapshot) = tracker.diff(now, link.take_resync()) {
                link.send_snapshot(snapshot);
            }
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    coop.reset(&mut game);
}

pub const HOLLOW: u32 = 0x1004_0044;
pub const KNIGHT: u32 = 0x1004_0048;
pub const BOSS: u32 = 14_000_800;
pub const FIRE: u32 = 14_000_001;
pub const DOOR: u32 = 64_000_250;
/// Uma porta de um mapa que só um dos dois carregou.
pub const FAR_DOOR: u32 = 63_100_251;
pub const ITEM: u32 = 54_000_010;
pub const OTHER_ITEM: u32 = 54_000_020;

/// O começo do jogo: dois inimigos, um chefe por vencer, uma fogueira e uma porta.
pub fn start(name: &str, x: f32) -> World {
    let person = |name: &str, x: f32, health: i32| Person {
        name: name.into(),
        at: [x, 0.0, 0.0],
        health: [health, health],
        ..Person::default()
    };
    let enemy = |x: f32| Person {
        hostile: true,
        record: "c1430:143040".into(),
        ..person("Vazio", x, 400)
    };
    let mark = |id, milestone, name: &str| (id, (milestone, name.to_string(), false));
    World {
        people: [
            (ME, person(name, x, 454)),
            (HOLLOW, enemy(8.0)),
            (KNIGHT, enemy(30.0)),
        ]
        .into(),
        marks: [
            mark(BOSS, true, "Iudex Gundyr"),
            mark(FIRE, true, "Cemitério das Cinzas"),
            mark(DOOR, false, "Porta (Cemitério das Cinzas)"),
        ]
        .into(),
        far: [(FAR_DOOR, false)].into(),
        items: [(ITEM, (false, 0)), (OTHER_ITEM, (false, 0))].into(),
        place: "m40_00".into(),
        ..World::default()
    }
}

/// A sala só liga os aliados de dois jogos se cada jogo contar qual é o dele.
#[test]
fn an_ally_is_told_to_the_room() {
    let mut world = World::default();
    let pal = Person {
        health: [10, 10],
        ..Person::default()
    };
    let ally = Ally {
        id: 7,
        state: AllyState::Following,
        order: Some(AllyOrder::Near),
        captor: None,
        aboard: None,
    };
    world.allies.insert(7, ally);
    let tags = state(7, &pal, &world).tags;
    assert!(
        tags.iter().any(|t| t == "ally"),
        "a sala não sabe do aliado"
    );
}

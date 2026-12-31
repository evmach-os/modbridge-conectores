//! Um Cyberpunk de mentira: o co-op verdadeiro (`mb_cyberpunk_coop::Coop`) sobre um mundo simulado, ligado a um bridge.

#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use mb_cyberpunk_coop::config::Config;
use mb_cyberpunk_coop::loot::Item;
use mb_cyberpunk_coop::motion::{Move, Step};
use mb_cyberpunk_coop::{Coop, Crews, Engine, Pressed, Refusal, Thing, Traits};
use mb_cyberpunk_rtti::session::{self, ActionSource, VrSource};
use mb_cyberpunk_rtti::state::{GAME_ID, Tracker, entity_id};
use mb_shim::link::{Identity, Link, STATE_CONNECTED, plain_result, string_value};
use mb_shim::v1::command::Op;
use mb_shim::v1::command_result::Payload;
use mb_shim::v1::{
    Capability, Command, CommandResult, EntityRef, EntityState, ResultCode, Rotation, Side, Vec3,
    VrFrame, VrHandState, VrHapticsRequest, VrPose, VrRotation, VrStatus,
};

pub const ME: u64 = 0x10;

#[derive(Clone, Default)]
pub struct Npc {
    pub at: [f64; 3],
    pub yaw: f32,
    pub health: f64,
    pub max: f64,
    pub hostile: bool,
    pub quest: bool,
    pub immortal: bool,
    pub ours: bool,
    pub name: String,
    pub record: String,
    pub loot: Vec<Item>,
    /// O jogo oferece o saque dele.
    pub closed: bool,
    /// Morreu pela mão do jogador (o jogo daria recompensa e contaria para missões).
    pub mine: bool,
    /// A aparência pedida.
    pub look: String,
}

#[derive(Clone, Default)]
pub struct Chest {
    pub at: [f64; 3],
    pub quest: bool,
    pub closed: bool,
    pub loot: Vec<Item>,
}

pub struct World {
    pub npcs: BTreeMap<u64, Npc>,
    pub bag: HashMap<u64, i32>,
    pub pressed: Pressed,
    pub walks: u32,
    /// Os baús: o jogo oferece, e o que há neles.
    pub chests: BTreeMap<u64, Chest>,
    /// Avisos mostrados, e a marca de cada corpo.
    pub notices: Vec<String>,
    pub marks: HashMap<u64, String>,
    pub in_menu: bool,
    /// De quem é o próximo golpe.
    pub striker: u64,
    /// Joga em VR, com as mãos erguidas.
    pub hands: bool,
    /// Quanto cada um leva para nascer, e quantos já começaram.
    pub birth: Duration,
    pub births: u32,
    next: u64,
}

impl World {
    pub fn me(&mut self) -> &mut Npc {
        self.npcs.get_mut(&ME).expect("o jogador")
    }

    /// Um golpe do jogador, como o jogo o aplicaria.
    pub fn strike(&mut self, id: u64, amount: f64) {
        if let Some(n) = self.npcs.get_mut(&id).filter(|n| n.health > 0.0) {
            let floor = if n.immortal { 1.0 } else { 0.0 };
            n.health = (n.health - amount).max(floor);
            n.mine |= n.health <= 0.0;
        }
    }
}

#[derive(Clone)]
pub struct Fake(Arc<Mutex<World>>);

impl Fake {
    pub fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().expect("mundo")
    }

    fn npc<T>(&self, id: u64, job: impl FnOnce(&mut Npc) -> T) -> Result<T, Refusal> {
        let id = if id == 0 { ME } else { id };
        let mut world = self.world();
        let npc = world.npcs.get_mut(&id);
        npc.map(job)
            .ok_or_else(|| (ResultCode::NotFound, "não está por perto".into()))
    }
}

fn refuse<T>(why: &str) -> Result<T, Refusal> {
    Err((ResultCode::Unavailable, why.into()))
}

impl Engine for Fake {
    fn turn_on(&self) -> Result<(), Refusal> {
        Ok(())
    }

    fn look(&self, npcs: Vec<u64>) -> Result<(bool, HashMap<u64, Traits>), Refusal> {
        let world = self.world();
        let one = |id: u64| {
            let traits = Traits {
                hostile: world.npcs.get(&id)?.hostile,
                dynamic: false,
                health: None,
            };
            Some((id, traits))
        };
        Ok((false, npcs.into_iter().filter_map(one).collect()))
    }

    fn befriend(&self, npc: u64) -> Result<(), Refusal> {
        self.npc(npc, |n| (n.immortal, n.hostile) = (true, false))
    }

    fn dress(&self, npc: u64, look: &str) -> Result<(), Refusal> {
        self.npc(npc, |n| n.look = look.into())
    }

    fn may_bind(&self, npc: u64) -> Result<(), Refusal> {
        if self.npc(npc, |n| n.quest)? {
            return refuse("é de uma missão");
        }
        Ok(())
    }

    fn guard(&self, entity: u64, on: bool) -> Result<(), Refusal> {
        self.npc(entity, |n| n.immortal = on)
    }

    fn set_health(&self, entity: u64, fraction: f64) -> Result<(), Refusal> {
        self.npc(entity, |n| n.health = n.max * fraction)
    }

    fn hurt(&self, entity: u64, amount: f64) -> Result<(), Refusal> {
        self.npc(entity, |n| {
            let floor = if n.quest { 1.0 } else { 0.0 };
            n.health = (n.health - amount).max(floor).min(n.max);
        })
    }

    fn kill(&self, npc: u64) -> Result<(), Refusal> {
        self.npc(npc, |n| n.health = 0.0)
    }

    fn striker(&self, _npc: u64) -> Result<u64, Refusal> {
        Ok(self.world().striker)
    }

    fn loot(&self, entity: u64) -> Result<Option<Vec<Item>>, Refusal> {
        if let Some(c) = self.world().chests.get(&entity) {
            return Ok(Some(c.loot.clone()));
        }
        self.npc(entity, |n| (n.health <= 0.0).then(|| n.loot.clone()))
    }

    fn trade(&self, body: u64, give: Vec<Item>, remove: Vec<Item>) -> Result<(), Refusal> {
        let take = |loot: &mut Vec<Item>| {
            for r in &remove {
                for i in loot.iter_mut().filter(|i| i.record == r.record) {
                    i.count -= r.count;
                }
            }
            loot.retain(|i| i.count > 0);
        };
        let chest = self
            .world()
            .chests
            .get_mut(&body)
            .map(|c| take(&mut c.loot));
        if body != 0 && chest.is_none() {
            self.npc(body, |n| take(&mut n.loot))?;
        }
        let mut world = self.world();
        for i in give {
            *world.bag.entry(i.record).or_default() += i.count;
        }
        Ok(())
    }

    fn offer_loot(&self, entity: u64, on: bool) -> Result<(), Refusal> {
        if let Some(c) = self.world().chests.get_mut(&entity) {
            c.closed = !on;
            return Ok(());
        }
        self.npc(entity, |n| n.closed = !on)
    }

    fn drive(&self, moves: Vec<Move>) -> Result<(), Refusal> {
        for m in moves {
            let walked = self.npc(m.entity, |n| match m.step {
                Step::Stay => 0,
                Step::Walk { to, .. } => {
                    n.at = to;
                    1
                }
                Step::Teleport { to, yaw } => {
                    (n.at, n.yaw) = (to, yaw);
                    0
                }
            })?;
            self.world().walks += walked;
        }
        Ok(())
    }

    fn seconds(&self) -> Result<i64, Refusal> {
        Ok(30 * 3600)
    }

    fn pressed(&self) -> Pressed {
        self.world().pressed
    }

    fn playing(&self) -> Result<bool, Refusal> {
        Ok(!self.world().in_menu)
    }

    fn things(&self, _center: Option<[f64; 3]>, _radius: f64) -> Result<Vec<Thing>, Refusal> {
        let world = self.world();
        let one = |(id, c): (&u64, &Chest)| Thing {
            id: *id,
            name: "Caixa".into(),
            at: c.at,
            quest: c.quest,
            empty: c.loot.is_empty(),
            ..Thing::default()
        };
        Ok(world.chests.iter().map(one).collect())
    }

    fn notice(&self, text: Option<&str>) -> Result<(), Refusal> {
        self.world().notices.extend(text.map(str::to_owned));
        Ok(())
    }

    fn mark(&self, entity: u64, name: Option<&str>) -> Result<(), Refusal> {
        let mut world = self.world();
        match name {
            Some(name) => drop(world.marks.insert(entity, name.into())),
            None => drop(world.marks.remove(&entity)),
        }
        Ok(())
    }
}

impl VrSource for Fake {
    fn frame(&self) -> VrFrame {
        let pose = |x, y, z| VrPose {
            tracked: true,
            position: Some(Vec3 { x, y, z }),
            rotation: Some(VrRotation {
                w: 1.0,
                ..VrRotation::default()
            }),
            ..VrPose::default()
        };
        let hand = |x| VrHandState {
            pose: Some(pose(x, 1.75, -0.35)),
            ..VrHandState::default()
        };
        VrFrame {
            status: Some(VrStatus {
                active: self.world().hands,
                ..VrStatus::default()
            }),
            head: Some(pose(0.0, 1.6, 0.0)),
            left: Some(hand(-0.25)),
            right: Some(hand(0.25)),
            ..VrFrame::default()
        }
    }

    fn haptics(&self, _request: &VrHapticsRequest) -> Result<(), String> {
        Ok(())
    }
}

/// No lugar do `mb-cyberpunk-act`.
impl ActionSource for Fake {
    fn capabilities(&self) -> Vec<Capability> {
        Vec::new()
    }

    fn execute(&self, command: &Command) -> Option<CommandResult> {
        let ok = plain_result(command.request_id, ResultCode::Ok, "");
        match command.op.as_ref()? {
            Op::SpawnEntity(r) => {
                let birth = {
                    let mut world = self.world();
                    world.births += 1;
                    world.birth
                };
                std::thread::sleep(birth);
                let mut world = self.world();
                world.next += 1;
                let id = world.next;
                let at = r.position.as_ref().map_or([0.0; 3], |p| [p.x, p.y, p.z]);
                let npc = Npc {
                    at,
                    health: 80.0,
                    max: 80.0,
                    ours: true,
                    name: r.name.clone(),
                    record: r.r#type.clone(),
                    ..Npc::default()
                };
                let payload = Some(Payload::Entity(state(id, &npc)));
                world.npcs.insert(id, npc);
                Some(CommandResult { payload, ..ok })
            }
            Op::Despawn(r) => {
                let id = r.entity_id.strip_prefix("0x");
                let id = id.and_then(|h| u64::from_str_radix(h, 16).ok())?;
                self.world().npcs.remove(&id);
                Some(ok)
            }
            _ => None,
        }
    }
}

fn state(id: u64, n: &Npc) -> EntityState {
    let [x, y, z] = n.at;
    let tags: &[&str] = if id == ME {
        &["player", "local"]
    } else {
        &["npc"]
    };
    EntityState {
        r#ref: Some(EntityRef {
            game: GAME_ID.into(),
            session: String::new(),
            id: entity_id(id),
        }),
        r#type: "NPCPuppet".into(),
        name: n.name.clone(),
        position: Some(Vec3 { x, y, z }),
        rotation: Some(Rotation {
            yaw: n.yaw,
            ..Rotation::default()
        }),
        health: n.health,
        max_health: n.max,
        alive: n.health > 0.0,
        tags: tags.iter().map(|t| (*t).into()).collect(),
        extra: [("record".into(), string_value(&n.record))].into(),
        ..EntityState::default()
    }
}

/// O jogo aberto. Soltar o fecha.
pub struct Game {
    pub fake: Fake,
    pub coop: Arc<Coop<Fake>>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Game {
    /// Só o co-op e o mundo, sem bridge.
    pub fn alone(at: [f64; 3], npcs: Vec<(u64, Npc)>) -> (Fake, Arc<Coop<Fake>>) {
        let mut all: BTreeMap<u64, Npc> = npcs.into_iter().collect();
        let me = Npc {
            at,
            health: 300.0,
            max: 300.0,
            ..Npc::default()
        };
        all.insert(ME, me);
        let fake = Fake(Arc::new(Mutex::new(World {
            npcs: all,
            bag: HashMap::new(),
            pressed: Pressed::default(),
            walks: 0,
            chests: BTreeMap::new(),
            notices: Vec::new(),
            marks: HashMap::new(),
            striker: ME,
            in_menu: false,
            hands: false,
            birth: Duration::ZERO,
            births: 0,
            next: 0x9000,
        })));
        let config = Config {
            enabled: true,
            combat: true,
            ..Config::default()
        };
        let crew = || Arc::new(fake.clone());
        let crews = Crews {
            projects: crew(),
            friends: crew(),
            copies: crew(),
        };
        let coop = Arc::new(Coop::new(
            config,
            fake.clone(),
            crews,
            Some(Arc::new(fake.clone())),
        ));
        (fake, coop)
    }

    /// Liga ao bridge em `address`. `npcs` são os do save; o jogador começa em `at`.
    pub fn open(address: String, name: &str, at: [f64; 3], npcs: Vec<(u64, Npc)>) -> Game {
        let (fake, coop) = Game::alone(at, npcs);
        let id = Identity {
            game: GAME_ID.into(),
            game_version: "2.51".into(),
            shim_version: "0.0.0".into(),
            instance_id: format!("falso-{}-{name}", std::process::id()),
            side: Side::Both,
            process_id: std::process::id(),
        };
        let mut capabilities = session::capabilities(false);
        capabilities.extend(coop.capabilities());
        let link = Arc::new(Link::start(id, address, true, capabilities, HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let live = {
            let (coop, link, stop) = (coop.clone(), link.clone(), stop.clone());
            std::thread::spawn(move || coop.live(&link, &stop))
        };
        let game = {
            let (coop, fake, stop) = (coop.clone(), fake.clone(), stop.clone());
            std::thread::spawn(move || run(&coop, &fake, &link, &stop))
        };
        Game {
            fake,
            coop,
            stop,
            threads: vec![live, game],
        }
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Uma leitura do mundo, com o jogador primeiro.
pub fn read(coop: &Coop<Fake>, fake: &Fake) -> Vec<EntityState> {
    let mut now: Vec<_> = {
        let world = fake.world();
        world.npcs.iter().map(|(id, n)| state(*id, n)).collect()
    };
    now.sort_by_key(|e| !e.tags.iter().any(|t| t == "player"));
    now.iter_mut().for_each(|e| coop.describe(e));
    coop.seen();
    now
}

/// O que a sessão de verdade faz: lê, publica e responde.
fn run(coop: &Coop<Fake>, fake: &Fake, link: &Link, stop: &AtomicBool) {
    let mut tracker = Tracker::default();
    let mut connected = false;
    while !stop.load(Ordering::SeqCst) {
        let now = read(coop, fake);
        let was = std::mem::replace(&mut connected, link.state() == STATE_CONNECTED);
        if was && !connected {
            coop.release();
        }
        while let Some(command) = link.poll_command() {
            let mut result = coop
                .execute(&command)
                .unwrap_or_else(|| mb_shim::reading::answer(&command, &now));
            result.request_id = command.request_id;
            link.send_result(result);
        }
        if connected && let Some(s) = tracker.diff(now, link.take_resync()) {
            link.send_snapshot(s);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    coop.release();
}

//! O co-op neste jogo ([`mb_coop`]): o corpo de cada amigo é um personagem sem inteligência, com a aparência dele, que segue as poses.
//! Os inimigos continuam os de cada jogo; o mesmo inimigo tem o mesmo lugar na lista da sala nos dois computadores.

mod body;
mod call;
mod files;

use std::sync::OnceLock;

use mb_coop::{Engine, Ground, Make, Mark, Pose, Rules, Someone, Way, offered};
use mb_loader::filelog::FileLog;
use mb_loader::memory::{Memory, ProcessMemory, module_base};
use mb_shim::session::{Fault, capability};
use mb_shim::v1::{
    Capability, Command, CoopPoseFrame, CoopRequest, Event, Value, command_result::Payload,
    value::Kind,
};

use crate::link::{Being, Classic, Side, known, who};
use crate::places::{body as place, foe};
use crate::{game, link};
use body::Body;
use files::Files;

pub const GAME: &str = "re4-2005";
/// Com a arma na mão, mirando.
pub const AIMING: u32 = 32;
/// O corpo de um amigo não perde vida aqui: quem o fere são os inimigos do jogo dele.
const WHOLE: i32 = 1000;
/// Os números dos corpos dos amigos, longe dos do jogo.
const FRIENDS: u32 = 0xF000_0000;
/// O mais rápido que alguém anda aqui, em m/s: correndo, no barco ou no carrinho da mina.
const FASTEST: f64 = 20.0;

/// O recado que o jogo deixa num inimigo quando um tiro acerta (`thiscall`: o recado, 0, 10 = tiro, a arma, de onde, a distância ao
/// quadrado, a parte do corpo).
const TELL: call::Place = (
    0x001A_EEF0,
    &[0x55, 0x8B, 0xEC, 0x8A, 0x45, 0x08, 0xD9, 0xEE, 0x0C, 0x01],
);
type Tell = unsafe extern "thiscall" fn(u32, u32, u32, u32, *const f32, f32, u32);
const NOTE: u64 = 0x328;
const PARTS: u64 = 0x344;
const PISTOL: u32 = 2;
const CROW: u8 = 0x23;

fn no_mark(_: u32) -> bool {
    false
}

const RULES: Rules = Rules {
    game: GAME,
    saves: "savegame*.sav",
    unlisted: no_mark,
    guided: true,
    mirrored: false,
    around: 0.0,
    fastest: 0.0,
};

pub fn capabilities() -> Vec<Capability> {
    let number = |n| Value {
        kind: Some(Kind::DoubleValue(n)),
    };
    vec![
        capability("coop.pose", &[("max_speed_mps", number(FASTEST))]),
        capability("coop.puppet", &[("looks", offered(&body::looks()))]),
        capability("coop.combat", &[]),
        capability("coop.progress", &[]),
    ]
}

/// As funções do jogo estão onde as conhecemos?
pub fn check(log: &FileLog) -> Result<(), String> {
    _ = LOG.set(log.clone());
    let told = (TELL, "o recado de um tiro");
    let mut all = call::ALL.iter().chain([&told]);
    all.try_for_each(|(place, what)| known(*place, what))
}

static LOG: OnceLock<FileLog> = OnceLock::new();

fn tell(text: &str) {
    if let Some(log) = LOG.get() {
        log.line(format!("co-op: {text}"));
    }
}

struct Friend {
    id: u32,
    body: Body,
    pose: Option<Pose>,
}

#[derive(Default)]
struct Friends {
    files: Files,
    all: Vec<Friend>,
    last: u32,
    making: Option<Make>,
    made: Option<u32>,
}

/// A sala e os corpos dos amigos.
pub struct Club {
    room: mb_coop::Club,
    friends: Friends,
}

impl Default for Club {
    fn default() -> Self {
        Self {
            room: mb_coop::Club::new(RULES),
            friends: Friends::default(),
        }
    }
}

type Said = Result<Option<Payload>, Fault>;

impl Club {
    pub fn is_open(&self) -> bool {
        self.room.is_open()
    }

    pub fn answer(
        &mut self,
        classic: &mut Classic,
        command: &Command,
        request: &CoopRequest,
    ) -> Option<Said> {
        let all = self.people(classic);
        let friends = &mut self.friends;
        let mut hands = Hands { classic, friends };
        self.room.answer(&mut hands, command, request, &all)
    }

    pub fn step(&mut self, classic: &mut Classic) -> Vec<(u64, Said)> {
        let all = self.people(classic);
        let friends = &mut self.friends;
        let mut hands = Hands { classic, friends };
        let late = self.room.step(&mut hands, &all, &Classic::room());
        self.friends.step(!all.is_empty());
        late
    }

    pub fn news(&mut self) -> Vec<Event> {
        self.room.news()
    }

    pub fn poses(&mut self, arrived: &[CoopPoseFrame]) -> Option<CoopPoseFrame> {
        self.room.poses(arrived)
    }

    pub fn close(&mut self, classic: &mut Classic) {
        let friends = &mut self.friends;
        self.room.close(&mut Hands { classic, friends });
    }

    fn people(&self, classic: &mut Classic) -> Vec<Someone> {
        let mut all: Vec<_> = classic.everyone().iter().filter_map(someone).collect();
        if all.is_empty() {
            return all;
        }
        let here = |f: &&Friend| f.body.here(&self.friends.files);
        all.extend(self.friends.all.iter().filter(here).filter_map(|f| {
            let at = game::three(f.body.at + place::POSITION)?;
            let [yaw] = game::floats(f.body.at + place::YAW)?;
            Some(Someone {
                id: f.id,
                at: at.map(|v| v / link::METRE),
                yaw: -yaw.to_degrees(),
                health: [WHOLE; 2],
                ..Someone::default()
            })
        }));
        all
    }
}

/// O mapa sólido da sala, como o próprio jogo o consulta.
struct Solids;

impl Ground for Solids {
    fn hit(&self, from: [f32; 3], to: [f32; 3]) -> Option<[f32; 3]> {
        let [from, to] = [from, to].map(|at| at.map(|v| v * link::METRE));
        let (mut at, mut normal) = ([0.0; 3], [0.0; 3]);
        // SAFETY: conferida em `check`; é a thread do jogo, com a sala aberta, e os quatro lugares são desta função.
        let hit = unsafe {
            call::function::<call::Ray>(call::RAY)(
                (module_base() + call::SOLIDS) as u32,
                &from,
                &to,
                &mut at,
                &mut normal,
                0,
                0,
            )
        };
        (hit != 0).then(|| at.map(|v| v / link::METRE))
    }
}

fn someone(b: &Being) -> Option<Someone> {
    let at = game::three(b.at + place::POSITION)?;
    let [yaw] = game::floats(b.at + place::YAW)?;
    let doing = game::body().filter(|_| b.player);
    let aiming = doing.is_some_and(|d| d.aiming());
    let striking = doing.is_some_and(|d| aiming && d.doing[2] == 2);
    Some(Someone {
        id: b.id,
        player: b.player,
        at: at.map(|v| v / link::METRE),
        yaw: -yaw.to_degrees(),
        health: Classic::life(b)?,
        striking,
        flags: if aiming { AIMING } else { 0 },
        busy: b.player && link::busy(),
        hand: if b.player {
            Classic::hand()
        } else {
            String::new()
        },
        ..Someone::default()
    })
}

impl Friends {
    fn find(&mut self, id: u32) -> Option<&mut Friend> {
        self.all.iter_mut().find(|f| f.id == id)
    }

    /// Nasce quem falta, e cada um anda um quadro.
    fn step(&mut self, playing: bool) {
        if !self.all.is_empty() {
            self.files.keep();
        }
        let files = &self.files;
        self.all.retain(|f| f.body.here(files));
        for f in &mut self.all {
            if let Some(pose) = &f.pose {
                f.body.follow(&self.files, pose);
                // Numa cena só aparece quem é dela.
                if link::busy() {
                    f.body.hide();
                }
            }
        }
        let Some(make) = self.making.as_ref().filter(|_| playing) else {
            return;
        };
        let born = match self.files.step() {
            Ok(false) => return,
            Ok(true) => Body::new(&self.files, &make.look, make.at, make.yaw),
            Err(why) => Err(why),
        };
        let pose = Pose {
            at: make.at,
            yaw: make.yaw,
            ..Pose::default()
        };
        self.making = None;
        match born {
            Ok(body) => {
                self.last += 1;
                let id = FRIENDS | self.last;
                self.made = Some(id);
                self.all.push(Friend {
                    id,
                    body,
                    pose: Some(pose),
                });
            }
            // Sem resposta, a sala desiste sozinha e tenta de novo.
            Err(why) => tell(&why),
        }
    }
}

struct Hands<'a> {
    classic: &'a mut Classic,
    friends: &'a mut Friends,
}

impl Hands<'_> {
    fn being(&mut self, id: u32) -> Option<Being> {
        let all = self.classic.everyone();
        all.into_iter().find(|b| b.id == id)
    }
}

impl Engine for Hands<'_> {
    fn make(&mut self, make: &Make) -> Result<(), String> {
        self.friends.made = None;
        if make.record.is_empty() {
            self.friends.making = Some(make.clone());
            return Ok(());
        }
        let kind = link::read_kind(&make.record).ok_or("não sei criar esse personagem")?;
        let at = make.at.map(|v| v * link::METRE);
        let id = (self.classic.create(kind, at, make.yaw)).map_err(|(_, why)| why)?;
        self.friends.made = Some(id);
        Ok(())
    }

    fn made(&mut self) -> Option<u32> {
        self.friends.made.take()
    }

    fn befriend(&mut self, _: u32) {}

    fn remove(&mut self, id: u32) {
        let friends = &mut *self.friends;
        if let Some(i) = friends.all.iter().position(|f| f.id == id) {
            friends.all.remove(i).body.leave(&friends.files);
        } else if let Some(b) = self.being(id).filter(|b| !b.player) {
            link::leave(b.at);
        }
    }

    fn steer(&mut self, _: u32, _: Way) {}

    fn guide(&mut self, id: u32, pose: &Pose) {
        if let Some(f) = self.friends.find(id) {
            f.pose = Some(*pose);
        }
    }

    fn place(&mut self, id: u32, at: [f32; 3], yaw: f32) {
        if let Some(b) = self.being(id) {
            self.classic
                .carry(b.at, at.map(|v| v * link::METRE), Some(yaw), None);
        }
    }

    fn strike(&mut self, id: u32) {
        if let Some(f) = self.friends.find(id) {
            f.body.shot = true;
        }
    }

    fn set_health(&mut self, id: u32, health: i32) {
        let Some(b) = self.being(id) else { return };
        let _ = Classic::live(&b, health.max(1));
        if health > 0 || b.player {
            return;
        }
        // O corvo não ouve o recado de um tiro: só some.
        if b.kind == CROW {
            link::leave(b.at);
        } else if who(b.kind).is_some_and(|(_, s)| s == Side::Foe) {
            finish(b.at);
        }
    }

    fn add_health(&mut self, id: u32, by: i32) {
        let now = self
            .being(id)
            .and_then(|b| Some((Classic::life(&b)?[0], b)));
        if let Some((now, _)) = now.filter(|(now, _)| *now > 0) {
            self.set_health(id, now + by);
        }
    }

    fn marks(&mut self) -> Option<Vec<Mark>> {
        game::player().map(|_| Vec::new())
    }

    fn raise(&mut self, ids: &[u32]) -> Result<Vec<(u32, bool)>, String> {
        Ok(ids.iter().map(|id| (*id, false)).collect())
    }

    fn saves(&self) -> Option<String> {
        None
    }

    fn say(&mut self, text: &str) {
        tell(text);
    }

    fn ground(&self) -> Option<&dyn Ground> {
        game::player().map(|_| &Solids as &dyn Ground)
    }
}

/// O último golpe de um inimigo que já tem um ponto de vida só: o jogo o recebe como um tiro, e o inimigo cai do jeito dele.
fn finish(at: u64) {
    let pending = ProcessMemory.u8(at + NOTE + 4).unwrap_or(1);
    let alive = ProcessMemory.u32(at + foe::FLAGS).unwrap_or_default() & 0x201 == 1;
    let Some(from) = game::three(at + place::POSITION).filter(|_| pending == 0 && alive) else {
        return;
    };
    // SAFETY: conferida em `check`; o inimigo está vivo neste quadro, e a parte é a primeira do corpo dele.
    unsafe {
        call::function::<Tell>(TELL)(
            (at + NOTE) as u32,
            0,
            10,
            PISTOL,
            from.as_ptr(),
            1.0e6,
            (at + PARTS) as u32,
        );
    }
}

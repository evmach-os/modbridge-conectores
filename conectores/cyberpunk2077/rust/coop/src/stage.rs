//! O que a sala (`mb-coop`) pede, feito neste jogo. A sala conta por números de 32 bits, vida em pontos inteiros e altura no Y; o jogo, por
//! números de 64 bits, vida em parte do todo e altura no Z. E ele é lido de fora: o que se escreve nele só aparece uns quadros depois.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use mb_coop::translate::{Words, swap};
use mb_coop::{Body, Echo, Make, Mark, Pose, Someone};
use mb_cyberpunk_rtti::session::ActionSource;
use mb_cyberpunk_rtti::space::distance;
use mb_cyberpunk_rtti::state::entity_id;
use mb_shim::v1::command::Op;
use mb_shim::v1::command_result::Payload;
use mb_shim::v1::{Command, DespawnRequest, ResultCode, Rotation, SpawnEntityRequest, Vec3};

use crate::motion::{At, Move, Orders, Reach, Step};
use crate::{Coop, DRIVE_MS, Engine, Pressed, Refusal, config, loot, note, parse};

/// `CoopPoseFlag`: arma na mão.
const WEAPON: u32 = 32;
/// O jogo não mostra o nome de um corpo que acabou de nascer.
const NAME_MS: i64 = 2_000;
/// Há quem só mostre a vida depois do primeiro golpe: até lá ela vem cheia, e grande assim, para nenhum golpe da sala ser cortado.
const UNKNOWN: i32 = 1_000_000;

/// Alguém como a leitura o viu, nas contas do jogo.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub id: u64,
    pub player: bool,
    pub at: At,
    pub yaw: f32,
    pub pitch: f32,
    pub health: f64,
    pub max: f64,
    pub alive: bool,
    pub armed: bool,
    pub hostile: bool,
    pub body: Option<Body>,
}

impl Seen {
    /// Em pontos inteiros; quem está de pé tem ao menos um.
    fn points(&self) -> [i32; 2] {
        let max = if self.max > 0.0 {
            (self.max.round() as i32).max(1)
        } else {
            UNKNOWN
        };
        let now = match (self.alive, self.max > 0.0) {
            (false, _) => 0,
            (true, false) => max,
            (true, true) => (self.health.round() as i32).clamp(1, max),
        };
        [now, max]
    }
}

/// Um corpo por nascer.
struct Birth {
    friend: bool,
    name: String,
    done: Receiver<Result<u64, Refusal>>,
}

/// O que a sala já pôs neste jogo.
#[derive(Default)]
pub struct Stage {
    pub words: Words,
    seen: Vec<Seen>,
    echo: Echo,
    /// Aqueles em que os golpes daqui não matam.
    guarded: HashSet<u32>,
    /// Os corpos que criamos: são de amigos?
    made: HashMap<u32, bool>,
    birth: Option<Birth>,
    failed: Option<String>,
    /// Os nomes que ainda vão aparecer: quando, em que corpo e qual.
    names: Vec<(i64, u32, String)>,
    orders: HashMap<u32, Orders>,
    goals: HashMap<u32, Pose>,
    jumps: HashMap<u32, (At, f32)>,
    drove: i64,
    pressed: Pressed,
    /// O último erro dito, para não encher o log.
    last: String,
}

/// Um lugar do jogo, nas contas da sala.
pub fn here(at: At) -> [f32; 3] {
    swap(at.map(|v| v as f32))
}

fn there(at: [f32; 3]) -> At {
    swap(at).map(f64::from)
}

impl Stage {
    pub fn saw(&mut self, seen: Vec<Seen>) {
        self.seen = seen;
    }

    /// Todos os que estão por perto, para a sala.
    pub fn everyone(&mut self) -> Vec<Someone> {
        let (words, echo) = (&mut self.words, &mut self.echo);
        let one = |s: &Seen| {
            let id = words.short(s.id);
            let [now, max] = s.points();
            Someone {
                id,
                player: s.player,
                at: here(s.at),
                yaw: s.yaw,
                pitch: s.pitch,
                health: [echo.read(id, now), max],
                flags: if s.armed { WEAPON } else { 0 },
                foe: s.hostile,
                body: s.body,
                ..Someone::default()
            }
        };
        self.seen.iter().map(one).collect()
    }

    /// Os que estão por perto e passam em `which`, nos números do jogo.
    pub fn people(&mut self, which: impl Fn(&u32) -> bool) -> HashSet<u64> {
        let words = &mut self.words;
        let all = self.seen.iter().map(|s| s.id);
        all.filter(|id| which(&words.short(*id))).collect()
    }

    pub fn near(&self, me: At, radius: f64, without: &HashSet<u64>) -> Vec<u64> {
        let near = |s: &&Seen| !s.player && distance(s.at, me) < radius && !without.contains(&s.id);
        self.seen.iter().filter(near).map(|s| s.id).collect()
    }

    /// Os nomes que já podem aparecer sobre os corpos que ainda estão aqui.
    pub fn due_names(&mut self, now: i64) -> Vec<(u64, String)> {
        let due = self.names.extract_if(.., |(at, ..)| now >= *at);
        let words = &self.words;
        due.map(|(_, id, name)| (words.long(id), name)).collect()
    }

    pub fn play<'a, E: Engine>(&'a mut self, coop: &'a Coop<E>, now: i64) -> Play<'a, E> {
        Play {
            stage: self,
            coop,
            now,
        }
    }
}

/// A sala mexendo neste jogo.
pub struct Play<'a, E> {
    stage: &'a mut Stage,
    coop: &'a Coop<E>,
    now: i64,
}

/// Cria o personagem e o deixa pronto: um segundo ou mais, numa thread.
fn bear<E: Engine>(
    engine: &E,
    crew: &Arc<dyn ActionSource>,
    make: &Make,
    body: &config::Body,
) -> Result<u64, Refusal> {
    let [x, y, z] = there(make.at);
    let request = SpawnEntityRequest {
        r#type: body.record.clone(),
        position: Some(Vec3 { x, y, z }),
        rotation: Some(Rotation {
            yaw: make.yaw,
            ..Rotation::default()
        }),
        name: make.name.clone(),
        ..SpawnEntityRequest::default()
    };
    let command = Command {
        op: Some(Op::SpawnEntity(request)),
        ..Command::default()
    };
    let made = crew.execute(&command);
    let made = made.ok_or_else(|| crate::unsupported("este jogo não cria personagens"))?;
    let Some(Payload::Entity(e)) = made.payload else {
        return Err((made.code(), made.message));
    };
    let id = e.r#ref.and_then(|r| parse(&r.id));
    let id = id.ok_or_else(|| (ResultCode::Error, "personagem sem id".into()))?;
    if make.record.is_empty() {
        if let Err(why) = engine.befriend(id) {
            // Um corpo que pode brigar com o jogador não serve.
            despawn(crew, id);
            return Err(why);
        }
        if let Some(look) = &body.look {
            note("a roupa do amigo", engine.dress(id, look));
        }
    }
    Ok(id)
}

fn despawn(crew: &Arc<dyn ActionSource>, id: u64) {
    let command = Command {
        op: Some(Op::Despawn(DespawnRequest {
            entity_id: entity_id(id),
            ..DespawnRequest::default()
        })),
        ..Command::default()
    };
    if let Some(r) = crew.execute(&command)
        && r.code() != ResultCode::Ok
    {
        tracing::info!("co-op: tirar o boneco: {}", r.message);
    }
}

impl<E: Engine> Play<'_, E> {
    fn engine(&self) -> &E {
        &self.coop.engine
    }

    /// O número dele no jogo; 0 = quem joga.
    fn long(&self, id: u32) -> u64 {
        let id = self.stage.words.long(id);
        let me = self.stage.seen.iter().find(|s| s.player);
        if me.is_some_and(|me| me.id == id) {
            0
        } else {
            id
        }
    }

    fn seen(&self, id: u32) -> Option<&Seen> {
        let id = self.stage.words.long(id);
        self.stage.seen.iter().find(|s| s.id == id)
    }

    /// O mesmo erro a cada quadro encheria o log.
    fn complain(&mut self, what: &str, done: Result<(), Refusal>) {
        if let Err((_, why)) = done
            && why != self.stage.last
        {
            tracing::info!("co-op: {what}: {why}");
            self.stage.last = why;
        }
    }

    /// A leitura só mostra a vida escrita daqui a uns quadros.
    fn wrote(&mut self, id: u32, want: impl Fn(i32) -> i32) {
        if !self.stage.guarded.contains(&id) {
            return;
        }
        if let Some([read, most]) = self.seen(id).map(Seen::points) {
            let shown = self.stage.echo.read(id, read);
            let want = want(shown).min(most);
            if want > 0 {
                self.stage.echo.wrote(id, read, want, self.now);
            }
        }
    }

    fn write(&mut self, id: u32, health: i32) {
        let Some([_, most]) = self.seen(id).map(Seen::points) else {
            return;
        };
        let right = f64::from(health) / f64::from(most);
        let done = self.engine().set_health(self.long(id), right.min(1.0));
        self.complain("mudar a vida", done);
    }

    /// Depois do passo da sala: os corpos andam, em lote, e a vida que o jogo não aceitou vai de novo.
    pub fn finish(mut self) {
        for (id, health) in self.stage.echo.again(self.now) {
            self.write(id, health);
        }
        if self.now - self.stage.drove < DRIVE_MS {
            return;
        }
        self.stage.drove = self.now;
        let mut moves = Vec::new();
        for (id, (to, yaw)) in std::mem::take(&mut self.stage.jumps) {
            moves.push(Move {
                entity: self.stage.words.long(id),
                step: Step::Teleport { to, yaw },
                reach: None,
            });
        }
        for (id, goal) in std::mem::take(&mut self.stage.goals) {
            let Some((at, yaw)) = self.seen(id).map(|s| (s.at, s.yaw)) else {
                continue;
            };
            let orders = self.stage.orders.entry(id).or_default();
            moves.push(Move {
                entity: self.stage.words.long(id),
                step: orders.next(at, yaw, &goal, self.now),
                reach: Some(Reach::of(&goal)),
            });
        }
        if !moves.is_empty() {
            let done = self.engine().drive(moves);
            self.complain("mover", done);
        }
    }
}

impl<E: Engine> mb_coop::Engine for Play<'_, E> {
    // ---- corpos

    fn make(&mut self, make: &Make) -> Result<(), String> {
        if self.stage.birth.is_some() {
            return Err("ainda nasce outro corpo".into());
        }
        self.stage.failed = None;
        let friend = make.record.is_empty();
        let body = if friend {
            self.coop.config.body_of(&make.name, make.peer)
        } else {
            config::Body {
                record: make.record.clone(),
                look: None,
            }
        };
        let (engine, make) = (self.coop.engine.clone(), make.clone());
        let crew = self.coop.crews.of(friend).clone();
        let (tell, done) = channel();
        self.stage.birth = Some(Birth {
            friend,
            name: make.name.clone(),
            done,
        });
        let work = move || {
            // Quem o pediu espera sempre: um corpo que nasce tarde ainda sai do jogo pela sala.
            let _ = tell.send(bear(&*engine, &crew, &make, &body));
        };
        let thread = std::thread::Builder::new().name("co-op: corpo".into());
        thread
            .spawn(work)
            .map(drop)
            .map_err(|e| format!("sem thread para o corpo: {e}"))
    }

    fn made(&mut self) -> Option<u32> {
        let birth = self.stage.birth.as_ref()?;
        let done = match birth.done.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err((ResultCode::Error, "o jogo não criou o corpo".into()))
            }
            Ok(done) => done,
        };
        let birth = self.stage.birth.take()?;
        match done {
            Ok(id) => {
                let id = self.stage.words.short(id);
                self.stage.made.insert(id, birth.friend);
                if birth.friend {
                    let name = (self.now + NAME_MS, id, birth.name);
                    self.stage.names.push(name);
                }
                Some(id)
            }
            Err((_, why)) => {
                tracing::info!("co-op: criar {}: {why}", birth.name);
                self.stage.failed = Some(why);
                None
            }
        }
    }

    fn unmade(&mut self) -> Option<String> {
        self.stage.failed.take()
    }

    /// Já nasce assim: ver `bear`.
    fn befriend(&mut self, _id: u32) {}

    /// O jogo leva um segundo ou mais para tirar cada um.
    fn remove(&mut self, id: u32) {
        let Some(friend) = self.stage.made.remove(&id) else {
            return;
        };
        self.stage.echo.forget(id);
        self.stage.guarded.remove(&id);
        self.stage.names.retain(|(_, of, _)| *of != id);
        self.stage.orders.remove(&id);
        self.stage.goals.remove(&id);
        self.stage.jumps.remove(&id);
        let (engine, crew) = (self.coop.engine.clone(), self.coop.crews.of(friend).clone());
        let id = self.stage.words.long(id);
        std::thread::spawn(move || {
            if friend {
                note("tirar o nome", engine.mark(id, None));
            }
            despawn(&crew, id);
        });
    }

    fn may_bind(&self, id: u32) -> Result<(), String> {
        let may = self.engine().may_bind(self.long(id));
        may.map_err(|(_, why)| why)
    }

    // ---- movimento

    fn guide(&mut self, id: u32, pose: &Pose) {
        let goal = Pose {
            at: swap(pose.at),
            velocity: swap(pose.velocity),
            ..*pose
        };
        self.stage.goals.insert(id, goal);
    }

    /// Só os inimigos: a mente é a do jogo daqui, e a sala os traz de volta quando se afastam.
    fn place(&mut self, id: u32, at: [f32; 3], yaw: f32) {
        self.stage.jumps.insert(id, (there(at), yaw));
    }

    /// O corpo do amigo só imita, e o inimigo luta por conta própria.
    fn strike(&mut self, _id: u32) {}

    // ---- vida

    fn guard(&mut self, id: u32, on: bool) -> Result<bool, String> {
        let done = self.engine().guard(self.long(id), on);
        done.map_err(|(_, why)| why)?;
        if on {
            self.stage.guarded.insert(id);
        } else {
            self.stage.guarded.remove(&id);
            self.stage.echo.forget(id);
        }
        Ok(on)
    }

    fn striker(&self, id: u32) -> Option<u32> {
        let by = self.engine().striker(self.long(id)).unwrap_or(0);
        Some(self.stage.words.known(by))
    }

    fn set_health(&mut self, id: u32, health: i32) {
        if health > 0 {
            self.wrote(id, |_| health);
            return self.write(id, health);
        }
        let long = self.long(id);
        // O jogador só morre pelo próprio jogo.
        if long != 0 {
            _ = self.guard(id, false);
            let done = self.engine().kill(long);
            self.complain("a morte de um inimigo", done);
        }
    }

    fn add_health(&mut self, id: u32, by: i32) {
        self.wrote(id, |shown| shown + by);
        let done = self.engine().hurt(self.long(id), -f64::from(by));
        self.complain("mudar a vida", done);
    }

    // ---- saque

    fn shares_loot(&self) -> bool {
        self.coop.config.combat
    }

    fn loot(&mut self, id: u32) -> Result<Option<Vec<mb_coop::Item>>, String> {
        let there = self.engine().loot(self.long(id));
        let there = there.map_err(|(_, why)| why)?;
        Ok(there.map(|all| all.iter().map(loot::told).collect()))
    }

    fn trade(
        &mut self,
        body: Option<u32>,
        give: &[mb_coop::Item],
        remove: &[mb_coop::Item],
    ) -> Result<(), String> {
        let body = body.map_or(0, |id| self.long(id));
        let (give, remove) = (loot::heard(give)?, loot::heard(remove)?);
        let done = self.engine().trade(body, give, remove);
        done.map_err(|(_, why)| why)
    }

    fn offer(&mut self, id: u32, on: bool) -> Result<(), String> {
        let done = self.engine().offer_loot(self.long(id), on);
        done.map_err(|(_, why)| why)
    }

    fn reaches(&mut self) -> Vec<Option<[f32; 3]>> {
        let pressed = self.engine().pressed();
        let before = std::mem::replace(&mut self.stage.pressed, pressed);
        let mut tries = Vec::new();
        if pressed.button && !before.button {
            tries.push(None);
        }
        for (now, before) in pressed.hands.iter().zip(before.hands) {
            if now.is_some() && before.is_none() {
                tries.push(now.map(here));
            }
        }
        // Com o menu aberto, o mesmo botão faz outra coisa.
        if !tries.is_empty() && !self.engine().playing().unwrap_or(false) {
            tries.clear();
        }
        tries
    }

    // ---- o que este jogo não divide

    fn marks(&mut self) -> Option<Vec<Mark>> {
        None
    }

    fn raise(&mut self, _ids: &[u32]) -> Result<Vec<(u32, bool)>, String> {
        Err("este jogo não divide o progresso".into())
    }

    fn saves(&self) -> Option<String> {
        None
    }

    fn say(&mut self, text: &str) {
        self.coop.tell(text);
    }

    fn note(&mut self, text: &str) {
        tracing::info!("co-op: {text}");
    }
}

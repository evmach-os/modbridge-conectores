//! # mb-cyberpunk-coop
//!
//! O co-op (CONTRACTS §26) no Cyberpunk 2077, com cada um no próprio save.
//!
//! ```text
//!  leitura ─► mb-coop (a sala: o que mandar, golpes, saque) ─► bridge ─► amigo
//!  amigo ─► bridge ─► mb-coop ─► stage (no que isso dá aqui) ─► game (na thread do jogo)
//! ```
//!
//! As regras da sala são as do Kit (`mb-coop`), as mesmas dos outros jogos. Aqui fica o que é deste:
//! - [`config`]: `coop.toml`. Vem desligado; assim, nada daqui é declarado nem chamado no jogo;
//! - `stage`: o que a sala pede, traduzido para este jogo: números de 64 bits, altura no Z, corpos que levam um segundo para nascer;
//! - [`motion`] e [`loot`]: as contas, sem tocar no jogo;
//! - `game`: as chamadas no jogo, atrás de [`Engine`].
//!
//! Os personagens são criados pelo `mb-cyberpunk-act`, que também cuida do limite deles e de tirá-los de cena. Os dos projetos,
//! os corpos dos amigos e as cópias de inimigos têm limites separados ([`Crews`]).

pub mod config;
#[cfg(windows)]
mod game;
pub mod loot;
pub mod motion;
mod stage;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_rtti::session::{ActionSource, VrSource};
use mb_cyberpunk_rtti::space::distance;
use mb_cyberpunk_rtti::state::{GAME_ID, entity_id};
use mb_shim::link::{Link, STATE_CONNECTED, plain_result};
use mb_shim::v1::command::Op;
use mb_shim::v1::command_result::Payload;
use mb_shim::v1::coop_request::Action;
use mb_shim::v1::{
    Capability, Command, CommandReply, CommandResult, CoopLife, CoopPoseFrame, CoopRequest,
    EntityState, Event, GetObjectsRequest, ObjectsResponse, ResultCode, Value, Vec3, WorldObject,
    WorldState, value::Kind as V,
};

use config::Config;
use loot::Item;
use motion::{At, Move};
use stage::{Seen, Stage};

#[cfg(windows)]
pub use game::Cyberpunk;

/// Por que o jogo não fez.
pub type Refusal = (ResultCode, String);

const TICK: Duration = Duration::from_millis(10);
const DRIVE_MS: i64 = 100;
const LOOK_MS: i64 = 1_000;
/// Até onde procurar inimigos: a região do host tem 60 m, e sai a 72.
const LOOK_M: f64 = 75.0;
/// O jogo tem um mundo só.
const WORLD: &str = "night_city";
/// Sem leitura nova por este tempo, a sala dá um passo com a de antes.
const STEP_MS: i64 = 50;
/// Mais que isto por uma resposta, ninguém mais a espera.
const PATIENCE: Duration = Duration::from_secs(30);
/// m/s: o carro mais rápido do jogo, com folga.
const MAX_SPEED: f64 = 120.0;
/// Raio de `world.objects`: o padrão e o máximo do contrato, em metros.
const OBJECTS_M: f64 = 16.0;
const OBJECTS_MAX_M: f64 = 64.0;
/// Avisos esperando a vez; além disto, os mais velhos saem.
const NOTICES: usize = 4;
/// Quanto cada aviso fica na tela, em ms: um tanto fixo e mais um pouco por letra.
const NOTICE_MS: i64 = 2_500;
const NOTICE_CHAR_MS: i64 = 45;
/// Letras de um aviso.
const NOTICE_CHARS: usize = 200;

/// Quantos corpos de amigos: a sala tem até 8 pessoas.
pub const FRIENDS: usize = 7;
/// Quantas cópias de inimigos do host.
pub const COPIES: usize = 8;

/// Quem cria personagens, cada conjunto com o próprio limite: nenhum tira o lugar do outro.
pub struct Crews {
    /// Os dos projetos, e todas as outras ações.
    pub projects: Arc<dyn ActionSource>,
    pub friends: Arc<dyn ActionSource>,
    pub copies: Arc<dyn ActionSource>,
}

impl Crews {
    fn of(&self, friend: bool) -> &Arc<dyn ActionSource> {
        if friend { &self.friends } else { &self.copies }
    }
}

/// Um baú, ou um item solto no chão.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Thing {
    pub id: u64,
    pub item: bool,
    pub name: String,
    pub at: At,
    pub quest: bool,
    /// Pegar é roubo.
    pub owned: bool,
    pub empty: bool,
    pub locked: bool,
    pub dynamic: bool,
}

/// O que está apertado agora.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pressed {
    /// O botão de interagir: no teclado, no controle ou no do headset.
    pub button: bool,
    /// As mãos do VR (esquerda, direita) fechadas e sem nada nelas: onde estão no mapa.
    pub hands: [Option<At>; 2],
}

/// O que só o jogo sabe de um NPC.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Traits {
    pub hostile: bool,
    /// Criado na partida: o id não vale em outro computador.
    pub dynamic: bool,
    /// Vida e máximo de um inimigo: o jogo só deixa ler a de quem já foi ferido.
    pub health: Option<(f64, f64)>,
}

/// As mudanças no jogo. Entidade 0 = o jogador.
pub trait Engine: Send + Sync + 'static {
    /// Sem isto as outras falham. Repetir não faz mal.
    fn turn_on(&self) -> Result<(), Refusal>;
    /// O jogador está em combate? E como é cada um destes NPCs.
    fn look(&self, npcs: Vec<u64>) -> Result<(bool, HashMap<u64, Traits>), Refusal>;
    /// Prepara o corpo de um amigo: em paz com o jogador, e nunca morre.
    fn befriend(&self, npc: u64) -> Result<(), Refusal>;
    /// Troca a aparência do corpo, pelo nome que o jogo dá a ela.
    fn dress(&self, npc: u64, look: &str) -> Result<(), Refusal>;
    /// Recusa personagem de missão: a morte dele aqui avançaria a missão deste save.
    fn may_bind(&self, npc: u64) -> Result<(), Refusal>;
    /// Os golpes daqui não matam.
    fn guard(&self, entity: u64, on: bool) -> Result<(), Refusal>;
    /// Vida de 0 a 1.
    fn set_health(&self, entity: u64, fraction: f64) -> Result<(), Refusal>;
    /// Tira `amount` pontos; negativo, devolve. Em personagem de missão sobra sempre um pouco: quem mata é o dono do save.
    fn hurt(&self, entity: u64, amount: f64) -> Result<(), Refusal>;
    /// Morre sem recompensa.
    fn kill(&self, npc: u64) -> Result<(), Refusal>;
    /// Quem deu o último golpe.
    fn striker(&self, npc: u64) -> Result<u64, Refusal>;
    /// `None` = o jogo ainda não sorteou.
    fn loot(&self, entity: u64) -> Result<Option<Vec<Item>>, Refusal>;
    /// Dá ao jogador e tira do corpo, no mesmo quadro.
    fn trade(&self, body: u64, give: Vec<Item>, remove: Vec<Item>) -> Result<(), Refusal>;
    /// O jogo oferece o saque deste corpo?
    fn offer_loot(&self, entity: u64, on: bool) -> Result<(), Refusal>;
    fn drive(&self, moves: Vec<Move>) -> Result<(), Refusal>;
    /// Hora do jogo, em segundos desde o começo.
    fn seconds(&self) -> Result<i64, Refusal>;
    /// Com o jogo na frente. É consultado o tempo todo: não pode esperar pelo jogo.
    fn pressed(&self) -> Pressed;
    /// O mundo está andando, sem menu aberto?
    fn playing(&self) -> Result<bool, Refusal>;
    /// Os baús (e itens soltos) a até `radius` do ponto; `None` = do jogador.
    fn things(&self, center: Option<At>, radius: f64) -> Result<Vec<Thing>, Refusal>;
    /// Troca o aviso na tela; `None` = tira.
    fn notice(&self, text: Option<&str>) -> Result<(), Refusal>;
    /// Põe uma marca com o nome sobre o corpo, ou tira.
    fn mark(&self, entity: u64, name: Option<&str>) -> Result<(), Refusal>;
}

/// O co-op por cima das outras ações: responde o que é dele e repassa o resto.
pub struct Coop<E> {
    config: Config,
    engine: Arc<E>,
    crews: Crews,
    vr: Option<Arc<dyn VrSource>>,
    core: Mutex<Core>,
    /// Os pedidos à sala, na ordem em que chegaram, e o número de cada um.
    inbox: Mutex<(u64, VecDeque<(u64, CoopRequest)>)>,
    /// A leitura em curso, e a última que acabou.
    reading: Mutex<Vec<Seen>>,
    fresh: Mutex<Option<Vec<Seen>>>,
    /// O que a leitura precisa saber sem esperar pela sala.
    puppets: Mutex<HashSet<u64>>,
    player: Mutex<Option<(u64, At)>>,
    notices: Mutex<VecDeque<String>>,
    traits: Mutex<(bool, HashMap<u64, Traits>)>,
    begun: Instant,
}

/// A sala e o que ela já fez aqui: um passo por vez.
struct Core {
    room: mb_coop::Coop,
    stage: Stage,
    ticked: i64,
    /// As respostas que ainda não foram buscadas, pelo número do pedido.
    answers: HashMap<u64, CommandResult>,
    events: Vec<Event>,
    poses: Vec<CoopPoseFrame>,
}

fn rules() -> mb_coop::Rules {
    mb_coop::Rules {
        game: GAME_ID,
        saves: "",
        unlisted: |_| false,
        guided: true,
        mirrored: false,
        around: 0.0,
        fastest: MAX_SPEED as f32,
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

fn unsupported(why: &str) -> Refusal {
    (ResultCode::Unsupported, why.into())
}

fn flag(on: bool) -> Value {
    Value {
        kind: Some(V::BoolValue(on)),
    }
}

fn number(v: f64) -> Value {
    Value {
        kind: Some(V::DoubleValue(v)),
    }
}

fn parse(id: &str) -> Option<u64> {
    u64::from_str_radix(id.strip_prefix("0x")?, 16).ok()
}

/// Registra o que não deu certo e não precisa parar nada.
fn note(what: &str, done: Result<(), Refusal>) {
    if let Err((_, why)) = done {
        tracing::info!("co-op: {what}: {why}");
    }
}

fn answer(id: u64, done: Result<Payload, Refusal>) -> CommandResult {
    match done {
        Ok(payload) => CommandResult {
            payload: Some(payload),
            ..plain_result(id, ResultCode::Ok, "")
        },
        Err((code, why)) => plain_result(id, code, &why),
    }
}

impl<E: Engine> Coop<E> {
    pub fn new(config: Config, engine: E, crews: Crews, vr: Option<Arc<dyn VrSource>>) -> Self {
        Coop {
            config,
            engine: Arc::new(engine),
            crews,
            vr,
            core: Mutex::new(Core {
                room: mb_coop::Coop::new(rules()),
                stage: Stage::default(),
                ticked: 0,
                answers: HashMap::new(),
                events: Vec::new(),
                poses: Vec::new(),
            }),
            inbox: Mutex::default(),
            reading: Mutex::default(),
            fresh: Mutex::default(),
            puppets: Mutex::default(),
            player: Mutex::default(),
            notices: Mutex::default(),
            traits: Mutex::default(),
            begun: Instant::now(),
        }
    }

    fn now(&self) -> i64 {
        self.begun.elapsed().as_millis() as i64
    }

    // ---- os pedidos

    /// O que este jogo não faz, ou não faz agora.
    fn refuse(&self, action: &Action) -> Result<(), Refusal> {
        let combat = matches!(
            action,
            Action::Life(_)
                | Action::Guard(_)
                | Action::LootRead(_)
                | Action::LootTake(_)
                | Action::LootLock(_)
                | Action::LootRemove(_)
                | Action::Experience(_)
        );
        if combat && !self.config.combat {
            return Err(unsupported(
                "dano e saque divididos estão desligados (coop.toml)",
            ));
        }
        match action {
            Action::Stream(s) if s.enabled => self.engine.turn_on(),
            Action::Life(l)
                if l.dead && l.damage <= 0.0 && l.key == 0 && l.entity_id.is_empty() =>
            {
                Err(unsupported("o jogador só morre pelo próprio jogo"))
            }
            Action::Experience(_) => {
                Err(unsupported("aqui cada jogo cuida da própria experiência"))
            }
            Action::PuppetEquip(_)
            | Action::PuppetAction(_)
            | Action::Door(_)
            | Action::Respawn(_)
            | Action::Terms(_)
            | Action::Invite(_)
            | Action::Menu(_)
            | Action::Confirmed(_)
            | Action::Summon(_)
            | Action::ProgressWatch(_)
            | Action::ProgressApply(_) => {
                Err(unsupported("o Cyberpunk ainda não faz isto no co-op"))
            }
            _ => Ok(()),
        }
    }

    /// Quem joga vai sem número: carregar um save pode trocar o dele.
    fn unnamed(&self, action: &mut Action) {
        let id = match action {
            Action::Share(s) => &mut s.entity_id,
            Action::Life(CoopLife {
                key: 0, entity_id, ..
            }) => entity_id,
            _ => return,
        };
        let me = lock(&self.player).map(|(id, _)| id);
        if me.is_some() && parse(id) == me {
            id.clear();
        }
    }

    fn ask(&self, action: Option<Action>) -> u64 {
        let mut inbox = lock(&self.inbox);
        inbox.0 += 1;
        let turn = inbox.0;
        let request = CoopRequest {
            action,
            ..CoopRequest::default()
        };
        inbox.1.push_back((turn, request));
        turn
    }

    /// A resposta ao pedido `turn`: um corpo leva um segundo ou mais para nascer.
    fn wait(&self, turn: u64) -> CommandResult {
        let started = Instant::now();
        loop {
            self.step();
            if let Some(done) = lock(&self.core).answers.remove(&turn) {
                return done;
            }
            if started.elapsed() > PATIENCE {
                return plain_result(turn, ResultCode::Timeout, "o jogo não respondeu a tempo");
            }
            std::thread::sleep(TICK);
        }
    }

    // ---- a sala

    /// Atende os pedidos que chegaram, na ordem, e dá um passo da sala se há leitura nova. Quem a chama tanto faz: um por vez.
    pub fn step(&self) {
        let mut core = lock(&self.core);
        let now = self.now();
        let fresh = lock(&self.fresh).take();
        let due = fresh.is_some() || now - core.ticked >= STEP_MS;
        if let Some(fresh) = fresh {
            core.stage.saw(fresh);
        }
        let asked: Vec<_> = lock(&self.inbox).1.drain(..).collect();
        if !due && asked.is_empty() {
            return;
        }
        let Core {
            room,
            stage,
            ticked,
            answers,
            events,
            poses,
        } = &mut *core;
        for (turn, mut request) in asked {
            if let Some(action) = &mut request.action {
                self.unnamed(action);
                if let Err(why) = self.refuse(action) {
                    answers.insert(turn, answer(turn, Err(why)));
                    continue;
                }
            }
            stage.words.request(&mut request);
            let command = Command {
                request_id: turn,
                ..Command::default()
            };
            let all = stage.everyone();
            let mut game = stage.play(self, now);
            if let Some(mut done) = room.answer(&mut game, &command, &request, &all, now) {
                stage.words.result(&mut done);
                answers.insert(turn, done);
            }
        }
        if due {
            *ticked = now;
            let all = stage.everyone();
            let place = if all.is_empty() { "" } else { WORLD };
            let mut game = stage.play(self, now);
            let out = room.tick(&mut game, &all, place, now);
            game.finish();
            for mut done in out.results {
                stage.words.result(&mut done);
                answers.insert(done.request_id, done);
            }
            for mut event in out.events {
                stage.words.event(&mut event);
                events.push(event);
            }
            if let Some(mut frame) = out.poses {
                mb_coop::translate::swap_frame(&mut frame);
                poses.push(frame);
            }
        }
        let followed = |id: &u32| room.is_puppet(*id);
        *lock(&self.puppets) = stage.people(followed);
    }

    fn tick(&self, link: &Link, every: &mut Timers) {
        let now = self.now();
        {
            let mut core = lock(&self.core);
            while let Some(mut frame) = link.poll_coop_poses() {
                mb_coop::translate::swap_frame(&mut frame);
                core.room.incoming(&frame, now);
            }
        }
        self.step();
        let (events, poses, names, open) = {
            let mut core = lock(&self.core);
            let names = core.stage.due_names(now);
            (
                std::mem::take(&mut core.events),
                std::mem::take(&mut core.poses),
                names,
                core.room.is_open(),
            )
        };
        for (id, name) in names {
            note("o nome do amigo", self.engine.mark(id, Some(&name)));
        }
        self.show(every);
        if link.state() != STATE_CONNECTED {
            return;
        }
        for event in events {
            link.emit_event(event);
        }
        for frame in poses {
            link.send_coop_poses(frame);
        }
        // Também sem o combate dividido: é o que mantém o corpo do amigo fora das brigas.
        if open && now - every.look >= LOOK_MS {
            every.look = now;
            match self.engine.look(self.near()) {
                Ok(seen) => *lock(&self.traits) = seen,
                Err(e) => every.complain("olhar em volta", Err(e)),
            }
        }
    }

    /// Quem está à vista, sem os bonecos.
    fn near(&self) -> Vec<u64> {
        let Some((_, me)) = *lock(&self.player) else {
            return Vec::new();
        };
        let puppets = lock(&self.puppets).clone();
        lock(&self.core).stage.near(me, LOOK_M, &puppets)
    }

    fn world(&self) -> Result<Payload, Refusal> {
        const DAY: i64 = 24 * 3600;
        self.engine.turn_on()?;
        let seconds = self.engine.seconds()?;
        // Sem `day_length_ms` a sala não acerta a hora: mudá-la pode avançar uma missão deste save.
        Ok(Payload::World(WorldState {
            world: WORLD.into(),
            time_of_day_ms: seconds.rem_euclid(DAY) * 1000,
            game_time_ms: seconds * 1000,
            ..WorldState::default()
        }))
    }

    fn objects(&self, r: &GetObjectsRequest) -> Result<Payload, Refusal> {
        self.engine.turn_on()?;
        let radius = if r.radius_m > 0.0 {
            r.radius_m.min(OBJECTS_MAX_M)
        } else {
            OBJECTS_M
        };
        let center = r.center.as_ref().map(|c| [c.x, c.y, c.z]);
        let from = center.or_else(|| lock(&self.player).map(|(_, at)| at));
        let away = |at| from.map_or(0.0, |from| distance(from, at));
        let kind = |t: &Thing| if t.item { "item" } else { "container" };
        let asked = |t: &Thing| r.kinds.is_empty() || r.kinds.iter().any(|k| k == kind(t));
        let mut all = self.engine.things(center, radius)?;
        all.retain(|t| asked(t) && away(t.at) <= radius);
        all.sort_by(|a, b| away(a.at).total_cmp(&away(b.at)));
        let limit = if r.limit > 0 { r.limit as usize } else { 64 };
        let truncated = all.len() > limit;
        all.truncate(limit);
        let mut core = lock(&self.core);
        let Core { room, stage, .. } = &mut *core;
        let one = |t: Thing| {
            room.thing(stage.words.short(t.id), stage::here(t.at));
            let [x, y, z] = t.at;
            let extra = [
                ("owned", t.owned),
                ("storage", false),
                ("dynamic", t.dynamic),
                ("quest", t.quest),
            ];
            WorldObject {
                id: entity_id(t.id),
                kind: kind(&t).into(),
                position: Some(Vec3 { x, y, z }),
                state: if t.empty { "empty" } else { "" }.into(),
                locked: t.locked,
                distance_m: away(t.at),
                extra: extra.map(|(k, v)| (k.into(), flag(v))).into(),
                name: t.name,
                ..WorldObject::default()
            }
        };
        Ok(Payload::Objects(ObjectsResponse {
            world: WORLD.into(),
            objects: all.into_iter().map(one).collect(),
            truncated,
        }))
    }

    // ---- avisos

    /// Um aviso na tela do jogo, na fila.
    fn tell(&self, text: &str) {
        let text = text.trim();
        let mut all = lock(&self.notices);
        if text.is_empty() || all.back().is_some_and(|last| last == text) {
            return;
        }
        all.push_back(text.chars().take(NOTICE_CHARS).collect());
        while all.len() > NOTICES {
            all.pop_front();
        }
    }

    /// Mostra um aviso de cada vez.
    fn show(&self, every: &mut Timers) {
        let now = self.now();
        if now < every.notice {
            return;
        }
        let next = lock(&self.notices).pop_front();
        if next.is_none() && every.notice == 0 {
            return;
        }
        let shown = self.engine.notice(next.as_deref());
        every.notice = match &next {
            Some(text) if shown.is_ok() => {
                now + NOTICE_MS + NOTICE_CHAR_MS * text.chars().count() as i64
            }
            _ => 0,
        };
        every.complain("mostrar um aviso", shown);
    }
}

#[derive(Default)]
struct Timers {
    look: i64,
    /// Até quando fica o aviso de agora; 0 = nenhum.
    notice: i64,
    last: String,
}

impl Timers {
    /// O mesmo erro a cada quadro encheria o log.
    fn complain(&mut self, what: &str, done: Result<(), Refusal>) {
        if let Err((_, why)) = done
            && why != self.last
        {
            tracing::info!("co-op: {what}: {why}");
            self.last = why;
        }
    }
}

impl<E: Engine> ActionSource for Coop<E> {
    fn capabilities(&self) -> Vec<Capability> {
        let mut all = self.crews.projects.capabilities();
        if !self.config.enabled {
            return all;
        }
        let mut add = |name: &str, params: Vec<(&str, Value)>| {
            all.push(Capability {
                name: name.into(),
                version: 1,
                params: params.into_iter().map(|(k, v)| (k.into(), v)).collect(),
            });
        };
        add("world.query", vec![]);
        add("world.objects", vec![]);
        add("player.chat", vec![]);
        add("coop.pose", vec![("max_speed_mps", number(MAX_SPEED))]);
        add("coop.puppet", vec![]);
        if self.config.combat {
            let params = [
                ("loot_remove", true),
                ("experience", false),
                ("guest_quest_items", false),
            ];
            let params = params.map(|(k, v)| (k, flag(v)));
            add("coop.combat", params.into());
        }
        all
    }

    fn execute(&self, command: &Command) -> Option<CommandResult> {
        self.run(command, self.arrive(command))
    }

    fn arrive(&self, command: &Command) -> u64 {
        match &command.op {
            Some(Op::Coop(r)) if self.config.enabled => self.ask(r.action.clone()),
            _ => 0,
        }
    }

    fn run(&self, command: &Command, turn: u64) -> Option<CommandResult> {
        let done = match command.op.as_ref()? {
            Op::Coop(_) if self.config.enabled => {
                return Some(CommandResult {
                    request_id: command.request_id,
                    ..self.wait(turn)
                });
            }
            Op::GetWorld(_) if self.config.enabled => self.world(),
            Op::GetObjects(r) if self.config.enabled => self.objects(r),
            // O jogo não tem conversa: o texto vira um aviso na tela.
            Op::Chat(c) if self.config.enabled => {
                self.tell(&c.message);
                Ok(Payload::Reply(CommandReply {
                    code: ResultCode::Ok as i32,
                    ..CommandReply::default()
                }))
            }
            _ => return self.crews.projects.execute(command),
        };
        Some(answer(command.request_id, done))
    }

    fn describe(&self, entity: &mut EntityState) {
        self.crews.projects.describe(entity);
        if !self.config.enabled {
            return;
        }
        self.crews.friends.describe(entity);
        self.crews.copies.describe(entity);
        entity.world = WORLD.into();
        let id = entity.r#ref.as_ref().and_then(|r| parse(&r.id));
        let (Some(id), Some(at)) = (id, &entity.position) else {
            return;
        };
        let traits = lock(&self.traits);
        let known = traits.1.get(&id).copied();
        if let Some((now, max)) = known
            .and_then(|t| t.health)
            .filter(|_| entity.max_health <= 0.0)
        {
            (entity.health, entity.max_health) = (now, max);
            entity.extra.remove("health_known");
        }
        let turn = entity.rotation.unwrap_or_default();
        let player = entity.tags.iter().any(|t| t == "player");
        let eyes = match entity.extra.get("camera").and_then(|c| c.kind.as_ref()) {
            Some(V::MapValue(c)) => match c.fields.get("position").and_then(|p| p.kind.as_ref()) {
                Some(V::Vec3Value(p)) => (p.z - at.z).clamp(0.3, 2.5) as f32,
                _ => 1.7,
            },
            _ => 1.7,
        };
        let vr = self.vr.as_ref().filter(|_| player);
        let seen = Seen {
            id,
            player,
            at: [at.x, at.y, at.z],
            yaw: turn.yaw,
            pitch: turn.pitch,
            health: entity.health,
            max: entity.max_health,
            alive: entity.alive,
            armed: entity.extra.contains_key("weapon"),
            hostile: known.is_some_and(|t| t.hostile),
            body: vr.and_then(|vr| motion::body(&vr.frame(), eyes)),
        };
        if player {
            *lock(&self.player) = Some((id, seen.at));
        }
        lock(&self.reading).push(seen);
        if !self.config.combat {
            return;
        }
        if player {
            entity.extra.insert("in_combat".into(), flag(traits.0));
        } else if let Some(t) = known.filter(|_| !lock(&self.puppets).contains(&id)) {
            // Nos valores também, porque só eles contam como mudança.
            entity.extra.insert("hostile".into(), flag(t.hostile));
            entity.extra.insert("dynamic".into(), flag(t.dynamic));
            if t.hostile {
                entity.tags.push("hostile".into());
            }
        }
    }

    fn seen(&self) {
        let all = std::mem::take(&mut *lock(&self.reading));
        *lock(&self.fresh) = Some(all);
    }

    fn release(&self) {
        self.clean(self.leave());
    }

    fn leave(&self) -> u64 {
        if !self.config.enabled {
            return 0;
        }
        self.ask(Some(Action::Reset(mb_shim::v1::CoopReset::default())))
    }

    fn clean(&self, turn: u64) {
        if self.config.enabled {
            self.wait(turn);
        }
        lock(&self.notices).clear();
        self.crews.projects.release();
        self.crews.friends.release();
        self.crews.copies.release();
    }

    fn live(&self, link: &Link, stop: &AtomicBool) {
        if !self.config.enabled {
            return self.crews.projects.live(link, stop);
        }
        let mut every = Timers::default();
        while !stop.load(Ordering::SeqCst) {
            self.tick(link, &mut every);
            std::thread::sleep(TICK);
        }
    }
}

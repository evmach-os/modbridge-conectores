//! Recebe os pedidos, leva-os à thread do jogo e cuida dos personagens criados.

use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Once, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_call::Inside;
use mb_cyberpunk_rtti::session::ActionSource;
use mb_cyberpunk_rtti::state::{self, entity_id};
use mb_shim::link::{plain_result, string_value};
use mb_shim::v1::command::Op;
use mb_shim::v1::command_result::Payload;
use mb_shim::v1::{Capability, Command, CommandReply, CommandResult, EntityState, ResultCode};

use crate::CAPABILITIES;
use crate::crew::{Claimed, Crew, Member};
use crate::order::{self, Order, Refusal, Spawn, Who, invalid, missing};
use crate::world::{Done, Scene, done, text, unavailable};

/// Uma ordem comum cabe em poucos quadros; mais que isto é o jogo carregando.
pub(crate) const LIMIT: Duration = Duration::from_secs(3);
/// Quanto esperar um personagem aparecer em cada lugar; no jogo ele leva menos de 1 s.
const APPEAR: Duration = Duration::from_millis(1500);
/// E em todos eles. O prazo do pedido, no bridge, é 8 s.
const TRY: Duration = Duration::from_secs(5);
/// Quanto esperar ele chegar ao ponto, sumir, sacar a arma e entrar em combate.
const SETTLE: Duration = Duration::from_secs(2);
const GONE: Duration = Duration::from_millis(1500);
const DRAW: Duration = Duration::from_millis(1400);
const AGAIN: Duration = Duration::from_secs(2);
const FIGHT: Duration = Duration::from_millis(1200);
const LOOK_EVERY: Duration = Duration::from_millis(200);
/// Entre um nascimento e o próximo, de todos os conjuntos: vários de uma vez travam o jogo.
const BIRTH_GAP: Duration = Duration::from_millis(150);
/// O chão pode empurrá-lo um pouco do ponto pedido.
const NEAR_M: f64 = 3.0;
/// Até onde procurar o recém-criado.
const SEEN_M: f64 = 30.0;

/// As ações, para a sessão do jogo.
#[derive(Default)]
pub struct Actions {
    pub(crate) crew: Arc<Mutex<Crew>>,
}

pub(crate) fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Roda na thread do jogo, com a partida aberta.
pub(crate) fn inside<T: Send + 'static>(
    limit: Duration,
    job: impl FnOnce(&Scene) -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    mb_cyberpunk_call::run(limit, move |g: &Inside| job(&Scene::open(g)?))
        .unwrap_or_else(|why| Err(unavailable(&why)))
}

/// O mesmo, se a partida ainda for `world`: os ids de uma não valem em outra.
pub(crate) fn inside_of<T: Send + 'static>(
    world: u64,
    job: impl FnOnce(&Scene) -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    inside(LIMIT, move |s| {
        if s.world == world {
            job(s)
        } else {
            Err(unavailable("outra partida foi carregada"))
        }
    })
}

static CLAIMED: LazyLock<Mutex<Claimed>> = LazyLock::new(Mutex::default);

/// As falas na legenda e quando cada uma sai.
static LINES: Mutex<Vec<(Instant, u64)>> = Mutex::new(Vec::new());

fn hush_later(line: u64, seconds: f64) {
    static ONCE: Once = Once::new();
    let until = Instant::now() + Duration::from_secs_f64(seconds);
    lock(&LINES).push((until, line));
    ONCE.call_once(|| {
        mb_cyberpunk_call::every_frame(|g| {
            let mut lines = lock(&LINES);
            if lines.is_empty() {
                return;
            }
            let now = Instant::now();
            for (_, line) in lines.extract_if(.., |(until, _)| *until <= now) {
                // Sem partida, a legenda já se foi com ela.
                let _ = Scene::open(g).and_then(|s| s.hush(line));
            }
        });
    });
}

impl Actions {
    /// Outro conjunto de personagens, com o próprio limite: um não tira o lugar do outro nem manda nos do outro. `whose` diz de
    /// quem são, nas mensagens ("corpos de amigos").
    pub fn with_limit(limit: usize, whose: &'static str) -> Self {
        Actions {
            crew: Arc::new(Mutex::new(Crew::new(limit, whose))),
        }
    }

    pub(crate) fn order(&self, op: &Op) -> Result<Payload, Refusal> {
        mb_cyberpunk_call::turn_on().map_err(|e| unavailable(&e))?;
        let op = op.clone();
        let crew = self.crew.clone();
        let (order, world) = inside(LIMIT, move |s| {
            let me = s.id_of(s.player)?;
            let order = order::read(&op, me).ok_or_else(|| invalid("não é uma ação"))??;
            match order {
                // Sair de cena é justo o que se pede quando ela começa.
                Order::Despawn(_) => s.running()?,
                _ => s.free()?,
            }
            check(s, &crew, &order)?;
            Ok((order, s.world))
        })?;
        let (message, data) = match order {
            Order::Spawn(s) => return self.spawn(s, world).map(Payload::Entity),
            Order::Inventory => {
                let all = inside_of(world, |s| s.inventory())?;
                return Ok(Payload::Inventory(all));
            }
            Order::Despawn(id) => self.despawn(id, world)?,
            Order::Attack { npc, target } => self.attack(npc, target, world)?,
            Order::SelectSlot(slot) => self.select(slot, world)?,
            Order::Say { npc, text, radius } => {
                let name = lock(&self.crew).get(npc).map(|m| m.name.clone());
                let name = name.unwrap_or_default();
                let (done, line) = inside_of(world, move |s| s.say(npc, &name, &text, radius))?;
                if let Some((line, seconds)) = line {
                    hush_later(line, seconds);
                }
                done
            }
            order => inside_of(world, move |s| obey(s, order))?,
        };
        Ok(Payload::Reply(CommandReply {
            code: ResultCode::Ok as i32,
            message,
            data: data.into_iter().map(|(k, v)| (k.into(), v)).collect(),
            ..CommandReply::default()
        }))
    }

    fn despawn(&self, id: u64, world: u64) -> Result<Done, Refusal> {
        if !dismiss(&[id], world).is_empty() {
            return Err(unavailable(
                "o jogo ainda não apagou o personagem; tente de novo",
            ));
        }
        lock(&self.crew).remove(id);
        let data = vec![("entity_id", text(&entity_id(id)))];
        Ok(("entidade removida".into(), data))
    }

    /// Pede a arma e confere se ela veio: o jogo tem outros motivos para não deixar, como carregar um corpo.
    fn select(&self, slot: u8, world: u64) -> Result<Done, Refusal> {
        let (done, item) = inside_of(world, move |s| {
            s.on_foot()?;
            s.armed_zone()?;
            s.select(slot)
        })?;
        let started = Instant::now();
        while started.elapsed() < DRAW {
            std::thread::sleep(LOOK_EVERY);
            let item = item.clone();
            if inside_of(world, move |s| Ok(s.in_hand()? == Some(item)))? {
                return Ok(done);
            }
        }
        Err(unavailable("o jogo não deixou sacar a arma agora"))
    }

    fn attack(&self, npc: u64, target: Option<Who>, world: u64) -> Result<Done, Refusal> {
        let done = inside_of(world, move |s| s.attack(npc, target))?;
        let started = Instant::now();
        while target.is_some() && !inside_of(world, move |s| s.is_fighting(npc))? {
            if started.elapsed() > FIGHT {
                inside_of(world, move |s| s.attack(npc, None))?;
                return Err(unavailable(
                    "esse personagem não entrou em combate: muitos dos personagens da história não sabem lutar",
                ));
            }
            std::thread::sleep(LOOK_EVERY);
        }
        Ok(done)
    }

    fn spawn(&self, spawn: Spawn, world: u64) -> Result<EntityState, Refusal> {
        lock(&self.crew)
            .reserve()
            .map_err(|why| (ResultCode::Unavailable, why))?;
        let made = appear(&spawn, world);
        let member = made.as_ref().ok().map(|(id, _)| Member {
            id: *id,
            name: spawn.name.clone(),
            kind: spawn.kind.clone(),
        });
        lock(&self.crew).settle(world, member);
        let (_, mut entity) = made?;
        self.describe(&mut entity);
        Ok(entity)
    }
}

/// Quando o próximo personagem pode nascer.
static NEXT_BIRTH: Mutex<Option<Instant>> = Mutex::new(None);

/// Guarda a vez de nascer e diz quando ela é.
fn birth_turn(next: &mut Option<Instant>, now: Instant) -> Instant {
    let turn = next.map_or(now, |n| n.max(now));
    *next = Some(turn + BIRTH_GAP);
    turn
}

/// Pede o personagem e espera até ele existir, no lugar certo.
fn appear(spawn: &Spawn, world: u64) -> Result<(u64, EntityState), Refusal> {
    let turn = birth_turn(&mut lock(&NEXT_BIRTH), Instant::now());
    std::thread::sleep(turn.saturating_duration_since(Instant::now()));
    let (asked, record) = (spawn.clone(), spawn.record);
    let (at, yaw, births, before) = inside_of(world, move |s| {
        let at = s.spot(&asked)?;
        let before: Vec<u64> = s.around(at, SEEN_M).iter().map(|e| e.id).collect();
        Ok((at, s.facing(&asked, at)?, s.births(at)?, before))
    })?;
    let begun = Instant::now();
    for birth in births {
        if begun.elapsed() > TRY {
            break;
        }
        let ticket = inside_of(world, move |s| s.request(record, birth, yaw))?;
        let started = Instant::now();
        while started.elapsed() < APPEAR {
            std::thread::sleep(LOOK_EVERY);
            let known = before.clone();
            let found = inside_of(world, move |s| {
                for e in s.around(birth, SEEN_M) {
                    if e.record == record
                        && !known.contains(&e.id)
                        && s.is_ours(e.id)?
                        && lock(&CLAIMED).claim(world, e.id)
                    {
                        return Ok(Some(e.id));
                    }
                }
                Ok(None)
            })?;
            if let Some(id) = found {
                return settle(id, at, yaw, world).inspect_err(|_| drop(dismiss(&[id], world)));
            }
        }
        inside_of(world, move |s| s.cancel_request(ticket))?;
    }
    Err(unavailable(
        "o jogo não criou o personagem: o registro não existe, ou não há lugar em volta do jogador",
    ))
}

/// Leva o recém-criado ao ponto pedido e lê como ele ficou.
fn settle(id: u64, at: [f64; 3], yaw: f64, world: u64) -> Result<(u64, EntityState), Refusal> {
    let started = Instant::now();
    let mut sent = false;
    loop {
        let ordered = sent;
        // Nos primeiros quadros a mente dele ainda não aceita ordens.
        let now = inside_of(world, move |s| {
            let sent = ordered || s.teleport(Who::Entity(id), at, Some(yaw)).is_ok();
            let me = s.around(at, NEAR_M).into_iter().find(|e| e.id == id);
            Ok((sent, me.map(|e| state::npc(&e))))
        })?;
        sent = now.0;
        if let Some(entity) = now.1.filter(|_| sent) {
            return Ok((id, entity));
        }
        if started.elapsed() > SETTLE {
            return Err(unavailable("o personagem não chegou ao ponto pedido"));
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

fn forget(crew: &Mutex<Crew>, ids: &[u64], left: &[u64]) {
    let mut crew = lock(crew);
    for id in ids.iter().filter(|id| !left.contains(id)) {
        crew.remove(*id);
    }
}

/// Com o jogo pausado ninguém obedece: insiste até todos saírem, ou até a partida ser outra.
fn keep_dismissing(crew: &Mutex<Crew>, mut left: Vec<u64>, world: u64) {
    while !left.is_empty() {
        std::thread::sleep(AGAIN);
        match inside(LIMIT, |s| Ok(s.world)) {
            Ok(now) if now != world => return,
            Ok(_) => {
                let still = dismiss(&left, world);
                forget(crew, &left, &still);
                left = still;
            }
            // Carregando, ou no menu principal.
            Err(_) => {}
        }
    }
    tracing::info!("os personagens de scripts que faltavam foram removidos");
}

/// Apaga personagens: primeiro para longe da vista, depois o pedido, até sumirem. Os que sobrarem voltam na resposta.
fn dismiss(ids: &[u64], world: u64) -> Vec<u64> {
    let all = ids.to_vec();
    let _ = inside_of(world, move |s| {
        all.iter().for_each(|id| drop(s.send_away(*id)));
        Ok(())
    });
    let mut left = ids.to_vec();
    let started = Instant::now();
    while !left.is_empty() && started.elapsed() < GONE {
        std::thread::sleep(LOOK_EVERY);
        let now = left.clone();
        let still = inside_of(world, move |s| {
            let mut still = Vec::new();
            for id in now {
                // Longe, ele sai da memória antes de ser apagado; sem o pedido, o jogo o traria de volta depois.
                s.despawn(id)?;
                if s.find(id)?.is_some() || s.is_ours(id)? {
                    still.push(id);
                }
            }
            Ok(still)
        });
        match still {
            Ok(still) => left = still,
            // A partida acabou, e eles com ela.
            Err(_) => break,
        }
    }
    let mut claimed = lock(&CLAIMED);
    let gone = ids.iter().filter(|id| !left.contains(id));
    gone.for_each(|id| claimed.release(*id));
    drop(claimed);
    left
}

/// Só quem um script criou obedece: dar ordens a um personagem de missão pode estragar a missão, e o save guarda isso.
/// Antes, esquece os criados que já se foram (mortos e apagados, ou de um save anterior).
fn check(s: &Scene, crew: &Mutex<Crew>, order: &Order) -> Result<(), Refusal> {
    let mut crew = lock(crew);
    crew.enter(s.world);
    for id in crew.ids() {
        if s.find(id)?.is_none() {
            crew.remove(id);
        }
    }
    let Some(id) = order.servant().filter(|id| crew.get(*id).is_none()) else {
        return Ok(());
    };
    match s.find(id)? {
        None => Err(missing("essa entidade")),
        Some(_) => Err(invalid(
            "só personagens criados por script recebem ordens, para não estragar as missões",
        )),
    }
}

fn obey(s: &Scene, order: Order) -> Result<Done, Refusal> {
    match order {
        Order::MoveTo {
            npc,
            to,
            gait,
            stop,
        } => s.move_to(npc, to, gait, stop),
        Order::Follow {
            npc,
            target,
            distance,
            gait,
        } => s.follow(npc, target, distance, gait),
        Order::StopFollow(npc) => {
            s.stop_moving(npc)?;
            Ok(done("parou de seguir"))
        }
        Order::LookAt { npc, spot } => s.look_at(npc, spot),
        Order::Teleport { who, to, yaw } => {
            if who == Who::Player {
                s.on_foot()?;
            }
            s.teleport(who, to, yaw)
        }
        // Os outros têm caminho próprio, em `Actions::order`.
        Order::Spawn(_)
        | Order::Despawn(_)
        | Order::Attack { .. }
        | Order::SelectSlot(_)
        | Order::Say { .. }
        | Order::Inventory => Err(invalid("não é uma ordem simples")),
    }
}

impl ActionSource for Actions {
    fn capabilities(&self) -> Vec<Capability> {
        let all = CAPABILITIES.iter().map(|name| Capability {
            name: (*name).into(),
            version: 1,
            ..Capability::default()
        });
        all.collect()
    }

    fn execute(&self, command: &Command) -> Option<CommandResult> {
        // Conferido antes de ligar qualquer coisa no jogo.
        let op = command.op.as_ref()?;
        let _ = order::read(op, 0)?;
        Some(match self.order(op) {
            Ok(payload) => CommandResult {
                payload: Some(payload),
                ..plain_result(command.request_id, ResultCode::Ok, "")
            },
            Err((code, why)) => {
                tracing::info!("ação recusada: {why}");
                plain_result(command.request_id, code, &why)
            }
        })
    }

    fn describe(&self, entity: &mut EntityState) {
        let Some(id) = entity.r#ref.as_ref().map(|r| r.id.as_str()) else {
            return;
        };
        let id = id.strip_prefix("0x").map(|h| u64::from_str_radix(h, 16));
        let crew = lock(&self.crew);
        let Some(member) = id.and_then(Result::ok).and_then(|id| crew.get(id)) else {
            return;
        };
        if !member.name.is_empty() {
            entity.name.clone_from(&member.name);
        }
        for (k, v) in [("spawned_by", "modbridge"), ("spawned_as", &member.kind)] {
            entity.extra.insert(k.into(), string_value(v));
        }
    }

    fn release(&self) {
        // As falas também saem.
        lock(&LINES).iter_mut().for_each(|l| l.0 = Instant::now());
        let crew = self.crew.clone();
        let now = lock(&self.crew).ids();
        if now.is_empty() {
            return;
        }
        let ids = inside(LIMIT, move |s| {
            let mut crew = lock(&crew);
            crew.enter(s.world);
            Ok((s.world, crew.ids()))
        });
        // Sem partida aberta eles já se foram com ela; a próxima ordem confere.
        let Ok((world, ids)) = ids else { return };
        let left = dismiss(&ids, world);
        forget(&self.crew, &ids, &left);
        tracing::info!(
            "personagens de scripts: {} removidos, {} ainda em cena",
            ids.len() - left.len(),
            left.len()
        );
        if !left.is_empty() {
            let crew = self.crew.clone();
            let late = move || keep_dismissing(&crew, left, world);
            let _ = std::thread::Builder::new()
                .name("modbridge-limpar".into())
                .spawn(late);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nascem_poucos_por_vez() {
        let now = Instant::now();
        let mut next = None;
        for i in 0..4 {
            assert_eq!(birth_turn(&mut next, now), now + BIRTH_GAP * i);
        }
        let later = now + Duration::from_secs(9);
        assert_eq!(
            birth_turn(&mut next, later),
            later,
            "a vez que passou não atrasa"
        );
    }
}

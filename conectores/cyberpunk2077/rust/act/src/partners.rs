//! Os parceiros dentro do jogo: aliados do jogador, com um olho na cena, na distância e em quem está lutando.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mb_cyberpunk_rtti::session::ActionSource;
use mb_cyberpunk_rtti::space::distance;
use mb_cyberpunk_rtti::state::{self, entity_id};
use mb_shim::link::{plain_result, string_value};
use mb_shim::v1::command::Op;
use mb_shim::v1::command_result::Payload;
use mb_shim::v1::{
    Capability, Command, CommandReply, CommandResult, ControlCompanionRequest, EntityState,
    ListCompanionsResponse, ResultCode, SpawnCompanionRequest, Value, value::Kind,
};

use crate::actions::{Actions, LIMIT, inside, inside_of, lock};
use crate::companion::{self, Plan};
use crate::order::{Order, Refusal, Who, missing, read};

const LOOK: Duration = Duration::from_millis(500);
/// Até onde procurar quem luta com o jogador.
const FIGHT_M: f64 = 45.0;
/// Mais longe que isto, quem segue reaparece atrás do jogador.
const LOST_M: f64 = 40.0;
/// Um caminho sem saída a esta distância também conta, se durar.
const STUCK_M: f64 = 14.0;
const STUCK_LOOKS: u32 = 16;
const BEHIND_M: f64 = 4.0;

/// O pedido de seguir, para repetir depois de um reaparecimento.
#[derive(Debug, Clone)]
struct Following {
    op: Op,
    /// Só quem segue o jogador é trazido de volta.
    player: bool,
    far: f64,
    stuck: u32,
}

#[derive(Debug, Default)]
struct Partner {
    owner: String,
    following: Option<Following>,
}

/// O que se sabe do jogo agora.
#[derive(Debug, Default, Clone, PartialEq)]
struct Moment {
    /// Uma cena da história controla o jogador.
    scene: bool,
    vehicle: bool,
    combat: bool,
    hostile: HashSet<u64>,
}

#[derive(Default)]
struct Shared {
    moment: Mutex<Moment>,
    partners: Mutex<HashMap<u64, Partner>>,
    watching: AtomicBool,
}

/// As ações dos scripts, com os parceiros.
pub struct Scripts {
    common: Actions,
    partners: Arc<Actions>,
    shared: Arc<Shared>,
}

impl Default for Scripts {
    fn default() -> Self {
        Scripts {
            common: Actions::default(),
            partners: Arc::new(Actions::with_limit(companion::LIMIT, "parceiros")),
            shared: Arc::default(),
        }
    }
}

fn flag(v: bool) -> Value {
    Value {
        kind: Some(Kind::BoolValue(v)),
    }
}

fn number_of(id: &str) -> Option<u64> {
    u64::from_str_radix(id.trim().strip_prefix("0x")?, 16).ok()
}

fn reply(message: &str) -> Payload {
    Payload::Reply(CommandReply {
        code: ResultCode::Ok as i32,
        message: message.into(),
        ..CommandReply::default()
    })
}

impl Scripts {
    fn partner(&self, id: &str) -> Result<u64, Refusal> {
        number_of(id)
            .filter(|id| lock(&self.partners.crew).get(*id).is_some())
            .ok_or_else(|| missing("esse parceiro"))
    }

    fn spawn(&self, r: &SpawnCompanionRequest) -> Result<Payload, Refusal> {
        let op = companion::spawn(r)?;
        let Payload::Entity(mut entity) = self.partners.order(&op)? else {
            return Err((ResultCode::Error, "o parceiro não veio".into()));
        };
        let id = entity.r#ref.as_ref().and_then(|r| number_of(&r.id));
        let id = id.ok_or_else(|| missing("o parceiro"))?;
        let look = companion::appearance(&r.variant, companion::packed);
        let ready = inside(LIMIT, move |s| {
            s.befriend(id)?;
            if let Some(look) = look {
                s.dress(id, look)?;
            }
            s.id_of(s.player)
        });
        let player = match ready {
            Ok(player) => player,
            Err(why) => {
                // Sem ser aliado ele poderia atacar o jogador: não fica.
                let gone = companion::despawn(&entity_id(id));
                let _ = self.partners.order(&gone);
                return Err(why);
            }
        };
        let owner = Some(r.owner_id.trim()).filter(|o| !o.is_empty());
        let partner = Partner {
            owner: owner.map_or_else(|| entity_id(player), Into::into),
            following: None,
        };
        lock(&self.shared.partners).insert(id, partner);
        self.describe(&mut entity);
        Ok(Payload::Entity(entity))
    }

    fn list(&self) -> Result<Payload, Refusal> {
        let ids = lock(&self.partners.crew).ids();
        if ids.is_empty() {
            return Ok(Payload::Companions(ListCompanionsResponse::default()));
        }
        let mut companions = inside(LIMIT, move |s| {
            let mut all = Vec::new();
            for id in ids {
                // Um de cada vez, em volta dele: numa rua cheia, a lista em volta do jogador poderia deixá-lo de fora.
                if let Some(held) = s.find(id)?
                    && let Some(body) = held.object()
                {
                    let near = s.around(s.at(body)?, 2.0);
                    all.extend(near.iter().find(|e| e.id == id).map(state::npc));
                }
            }
            Ok(all)
        })?;
        companions.iter_mut().for_each(|e| self.describe(e));
        Ok(Payload::Companions(ListCompanionsResponse { companions }))
    }

    fn control(&self, r: &ControlCompanionRequest) -> Result<Payload, Refusal> {
        let id = self.partner(&r.companion_id)?;
        let player = inside(LIMIT, |s| s.id_of(s.player))?;
        let op = match companion::control(r, player)? {
            Plan::Rename(name) => {
                lock(&self.partners.crew).rename(id, name);
                return Ok(reply("nome trocado"));
            }
            Plan::Halt => {
                self.follows(id, None);
                inside(LIMIT, move |s| {
                    if s.is_fighting(id)? {
                        s.attack(id, None)?;
                    }
                    s.stop_moving(id)
                })?;
                return Ok(reply("parado"));
            }
            Plan::Do(op) => op,
        };
        let done = self.partners.order(&op)?;
        match read(&op, player) {
            Some(Ok(Order::Follow {
                target, distance, ..
            })) => {
                let following = Following {
                    op,
                    player: target == Who::Player,
                    far: LOST_M.max(distance * 2.0),
                    stuck: 0,
                };
                self.follows(id, Some(following));
            }
            // Falar não muda o caminho.
            Some(Ok(Order::Say { .. })) => {}
            _ => self.follows(id, None),
        }
        Ok(done)
    }

    fn follows(&self, id: u64, following: Option<Following>) {
        if let Some(p) = lock(&self.shared.partners).get_mut(&id) {
            p.following = following;
        }
    }

    fn dismiss(&self, id: &str) -> Result<Payload, Refusal> {
        let number = self.partner(id)?;
        // Indo embora ele fica longe: não é para trazê-lo de volta.
        self.follows(number, None);
        let done = self.partners.order(&companion::despawn(id))?;
        lock(&self.shared.partners).remove(&number);
        Ok(done)
    }

    /// Começa a olhar o jogo no primeiro pedido de parceiro, e só para quando os scripts vão embora: com o parceiro fora de
    /// cena, ainda é preciso saber quando ela acaba.
    fn watch(&self) {
        if self.shared.watching.swap(true, SeqCst) {
            return;
        }
        let (shared, partners) = (self.shared.clone(), self.partners.clone());
        let look = move || {
            while shared.watching.load(SeqCst) {
                look_around(&shared, &partners);
                std::thread::sleep(LOOK);
            }
        };
        let made = std::thread::Builder::new().name("modbridge-parceiro".into());
        if made.spawn(look).is_err() {
            self.shared.watching.store(false, SeqCst);
        }
    }
}

/// Uma olhada: a cena, quem luta com o jogador, e quem segue e ficou para trás.
fn look_around(shared: &Shared, partners: &Actions) {
    let ids = lock(&partners.crew).ids();
    let mine = ids.clone();
    let seen = inside(LIMIT, move |s| {
        let at = s.at(s.player)?;
        let moment = Moment {
            scene: s.in_scene()?,
            vehicle: s.on_foot().is_err(),
            combat: s.yes(s.player, "IsInCombat")?,
            hostile: HashSet::new(),
        };
        let hostile = if moment.combat {
            s.fighters(at, FIGHT_M, &mine)?
        } else {
            HashSet::new()
        };
        let mut far = Vec::new();
        for id in mine {
            if let Some(held) = s.find(id)?
                && let Some(body) = held.object()
            {
                far.push((id, distance(at, s.at(body)?)));
            }
        }
        Ok((Moment { hostile, ..moment }, far, s.world))
    });
    // Carregando, ou no menu principal: vale o que se sabia.
    let Ok((moment, far, world)) = seen else {
        return;
    };
    let free = !moment.scene && !moment.vehicle;
    *lock(&shared.moment) = moment;
    let mut lost = Vec::new();
    {
        let mut all = lock(&shared.partners);
        all.retain(|id, _| ids.contains(id));
        for (id, metres) in far {
            let following = all.get_mut(&id).and_then(|p| p.following.as_mut());
            if let Some(f) = following.filter(|f| f.player && free)
                && is_lost(f, metres)
            {
                lost.push((id, f.op.clone()));
            }
        }
    }
    for (id, op) in lost {
        let back = inside_of(world, move |s| {
            s.free()?;
            let place = s.behind(BEHIND_M)?;
            s.teleport(Who::Entity(id), place, None)
        });
        if back.is_ok() {
            // O teleporte cancela o caminho.
            std::thread::sleep(LOOK);
            let _ = partners.order(&op);
        }
    }
}

/// Ficou longe demais, ou perto mas sem conseguir chegar por uns segundos.
fn is_lost(f: &mut Following, metres: f64) -> bool {
    f.stuck = if metres > STUCK_M { f.stuck + 1 } else { 0 };
    let lost = metres > f.far || f.stuck > STUCK_LOOKS;
    if lost {
        f.stuck = 0;
    }
    lost
}

impl ActionSource for Scripts {
    fn capabilities(&self) -> Vec<Capability> {
        self.common.capabilities()
    }

    fn execute(&self, command: &Command) -> Option<CommandResult> {
        let work: &dyn Fn() -> Result<Payload, Refusal> = match command.op.as_ref()? {
            Op::SpawnCompanion(r) => &|| self.spawn(r),
            Op::ListCompanions(_) => &|| self.list(),
            Op::ControlCompanion(r) => &|| self.control(r),
            Op::DespawnCompanion(r) => &|| self.dismiss(&r.companion_id),
            _ => return self.common.execute(command),
        };
        let done = mb_cyberpunk_call::turn_on()
            .map_err(|e| (ResultCode::Unavailable, e))
            .and_then(|()| {
                self.watch();
                work()
            });
        Some(match done {
            Ok(payload) => CommandResult {
                payload: Some(payload),
                ..plain_result(command.request_id, ResultCode::Ok, "")
            },
            Err((code, why)) => {
                tracing::info!("parceiro: {why}");
                plain_result(command.request_id, code, &why)
            }
        })
    }

    fn describe(&self, entity: &mut EntityState) {
        self.common.describe(entity);
        self.partners.describe(entity);
        if !self.shared.watching.load(SeqCst) {
            return;
        }
        let Some(id) = entity.r#ref.as_ref().and_then(|r| number_of(&r.id)) else {
            return;
        };
        let moment = lock(&self.shared.moment);
        if entity.tags.iter().any(|t| t == "player") {
            for (name, value) in [
                ("in_scene", moment.scene),
                ("in_vehicle", moment.vehicle),
                ("in_combat", moment.combat),
            ] {
                entity.extra.insert(name.into(), flag(value));
            }
        } else if let Some(p) = lock(&self.shared.partners).get(&id) {
            entity.tags.push("companion".into());
            let mut set = |k: &str, v| entity.extra.insert(k.into(), v);
            set("owner", string_value(&p.owner));
            set("invulnerable", flag(true));
            let control = if moment.scene { "game" } else { "host" };
            set("control", string_value(control));
            if moment.scene {
                set("control_cause", string_value("scene"));
            }
        } else if moment.hostile.contains(&id) {
            entity.tags.push("hostile".into());
            // Nos valores também, porque só eles contam como mudança.
            entity.extra.insert("hostile".into(), flag(true));
        }
    }

    fn release(&self) {
        self.shared.watching.store(false, SeqCst);
        lock(&self.shared.partners).clear();
        self.partners.release();
        self.common.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volta_quem_ficou_para_tras() {
        let mut f = Following {
            op: companion::follow("0x5", "", 1, 2.0, 1.0),
            player: true,
            far: LOST_M,
            stuck: 0,
        };
        assert!(is_lost(&mut f, LOST_M + 1.0));
        // Perto, mas sem caminho: só depois de uns segundos, e chegar recomeça a conta.
        let looks = |f: &mut Following, n| (0..n).any(|_| is_lost(f, STUCK_M + 1.0));
        assert!(!looks(&mut f, STUCK_LOOKS));
        assert!(!is_lost(&mut f, 3.0));
        assert!(!looks(&mut f, STUCK_LOOKS));
        assert!(looks(&mut f, 1));
    }
}

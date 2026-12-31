//! As ordens dentro do jogo. Tudo aqui roda na thread dele, e cada objeto é procurado de novo a cada ordem.

use std::collections::HashSet;

use mb_cyberpunk_call::{Arg, Held, Inside};
use mb_cyberpunk_rtti::game::Entity;
use mb_cyberpunk_rtti::names::cname;
use mb_cyberpunk_rtti::space::distance;
use mb_shim::link::string_value;
use mb_shim::v1::{ResultCode, Value, value::Kind};

use crate::order::{Gait, Refusal, Spawn, Spot, Who, invalid, missing};

/// Mensagem e dados da resposta.
pub type Done = (String, Vec<(&'static str, Value)>);

const PREVENTION: &str = "gamePreventionSpawnSystem";
/// Em um ponto do chão, para o personagem não nascer dentro dele.
const FOOT_M: f64 = 0.05;
/// Mais longe que isto o jogo não mantém ninguém carregado.
const SPAWN_M: f64 = 100.0;
/// Longe de tudo, e embaixo do mapa.
const NOWHERE: [f64; 3] = [0.0, 0.0, -200.0];
/// Uma fala fica na tela 2 s, mais o tempo de ler.
const SAY_S: f64 = 2.0;
const SAY_PER_CHAR_S: f64 = 0.06;

pub fn done(message: &str) -> Done {
    (message.into(), Vec::new())
}

pub fn text(v: &str) -> Value {
    string_value(v)
}

pub fn number(v: f64) -> Value {
    Value {
        kind: Some(Kind::DoubleValue(v)),
    }
}

pub fn integer(v: i64) -> Value {
    Value {
        kind: Some(Kind::IntValue(v)),
    }
}

pub fn unavailable(why: &str) -> Refusal {
    (ResultCode::Unavailable, why.into())
}

/// O que o jogo recusou sem dizer por quê, ou que mudou de forma.
pub fn broken(why: String) -> Refusal {
    (ResultCode::Error, why)
}

/// A pé, na partida, e quem é o jogador.
pub struct Scene<'a> {
    pub g: &'a Inside,
    pub player: u64,
    /// Muda a cada partida carregada.
    pub world: u64,
}

impl<'a> Scene<'a> {
    /// A partida em andamento. No menu e nas telas de carregamento, a recusa diz isso.
    pub fn open(g: &'a Inside) -> Result<Scene<'a>, Refusal> {
        let none = || unavailable("nenhuma partida em andamento: carregue um save");
        let world = g.game().instance().ok_or_else(none)?;
        let player = g.player().ok_or_else(none)?;
        let scene = Scene { g, player, world };
        if !scene.yes(player, "IsAttached")? {
            return Err(none());
        }
        Ok(scene)
    }

    pub fn yes(&self, object: u64, question: &str) -> Result<bool, Refusal> {
        let reply = self.g.call(object, question, &[]).map_err(broken)?;
        Ok(reply.value.is_some_and(|v| v.is_true()))
    }

    /// Um objeto devolvido por uma função; `None` = nenhum.
    pub fn object(&self, object: u64, name: &str, args: &[Arg]) -> Result<Option<Held>, Refusal> {
        let reply = self.g.call(object, name, args).map_err(broken)?;
        Ok(reply.value.filter(|v| v.object().is_some()))
    }

    /// Um campo de um quadro do jogo (`UI_System.IsInMenu`). `owner` = o quadro de uma entidade.
    fn board(&self, definition: &str, owner: Option<u64>) -> Result<(Held, Held), Refusal> {
        let system = self.g.system("gameBlackboardSystem").map_err(broken)?;
        let all = self.g.call_global("GetAllBlackboardDefs", &[]);
        let all = all.and_then(|r| r.value()).map_err(broken)?;
        let gone = || broken(format!("o jogo não tem o quadro {definition}"));
        let all = all.object().ok_or_else(gone)?;
        let definition_held = self.g.get(all, definition).map_err(broken)?;
        let held = match owner {
            None => self.object(system, "Get", &[Arg::Held(&definition_held)])?,
            Some(id) => {
                let args = [Arg::Id(id), Arg::Held(&definition_held)];
                self.object(system, "GetLocalInstanced", &args)?
            }
        };
        Ok((held.ok_or_else(gone)?, definition_held))
    }

    fn board_value(
        &self,
        (board, definition): &(Held, Held),
        read: &str,
        field: &str,
    ) -> Result<Held, Refusal> {
        let gone = || broken(format!("o quadro {field} sumiu"));
        let (board, definition) = (
            board.object().ok_or_else(gone)?,
            definition.object().ok_or_else(gone)?,
        );
        let id = self.g.get(definition, field).map_err(broken)?;
        let reply = self.g.call(board, read, &[Arg::Held(&id)]);
        reply.and_then(|r| r.value()).map_err(broken)
    }

    /// Recusa quando o jogo não está sendo jogado: com o menu aberto o mundo para, e numa cena ele é da cena.
    pub fn free(&self) -> Result<(), Refusal> {
        self.running()?;
        if self.in_scene()? {
            return Err(unavailable("o jogo está numa cena"));
        }
        Ok(())
    }

    /// Recusa com o menu aberto.
    pub fn running(&self) -> Result<(), Refusal> {
        let ui = self.board("UI_System", None)?;
        if self.board_value(&ui, "GetBool", "IsInMenu")?.is_true() {
            return Err(unavailable("o menu do jogo está aberto"));
        }
        // Enquanto o mundo carrega, o jogador já existe, mas parado na origem: quem nascesse ali sumiria com a carga.
        if distance(self.at(self.player)?, [0.0; 3]) < 0.5 {
            return Err(unavailable("o mundo ainda está carregando"));
        }
        Ok(())
    }

    /// Uma cena da história controla o jogador?
    pub fn in_scene(&self) -> Result<bool, Refusal> {
        let state = self.board("PlayerStateMachine", Some(self.id_of(self.player)?))?;
        // 1 = jogo livre, 2 = andando numa cena; de 3 em diante a cena controla o jogador.
        let tier = self.board_value(&state, "GetInt", "SceneTier")?.int();
        Ok(tier >= 3)
    }

    /// Recusa onde o jogo não deixa sacar arma: em casa, nas lojas e nos bares.
    pub fn armed_zone(&self) -> Result<(), Refusal> {
        const SAFE: i64 = 2;
        let state = self.board("PlayerStateMachine", Some(self.id_of(self.player)?))?;
        if self.board_value(&state, "GetInt", "Zones")?.int() == SAFE {
            return Err(unavailable("o jogo não deixa sacar arma nesta zona segura"));
        }
        Ok(())
    }

    /// Recusa dentro de um veículo.
    pub fn on_foot(&self) -> Result<(), Refusal> {
        match self.object(self.player, "GetMountedVehicle", &[])? {
            Some(_) => Err(unavailable("o jogador está num veículo")),
            None => Ok(()),
        }
    }

    pub fn id_of(&self, object: u64) -> Result<u64, Refusal> {
        let reply = self.g.call(object, "GetEntityID", &[]);
        let id = reply.and_then(|r| r.value()).map_err(broken)?;
        Ok(id.id())
    }

    pub fn at(&self, object: u64) -> Result<[f64; 3], Refusal> {
        let reply = self.g.call(object, "GetWorldPosition", &[]);
        let v = reply.and_then(|r| r.value()).map_err(broken)?.floats();
        match v[..] {
            [x, y, z, ..] => Ok([x, y, z].map(f64::from)),
            _ => Err(broken("posição em formato desconhecido".into())),
        }
    }

    /// A entidade viva com este id; segura enquanto a resposta existir.
    pub fn find(&self, id: u64) -> Result<Option<Held>, Refusal> {
        let find = self
            .g
            .call_static("ScriptGameInstance", "FindEntityByID", &[Arg::Id(id)]);
        let held = find.and_then(|r| r.value()).map_err(broken)?;
        match held.object() {
            Some(o) if self.yes(o, "IsAttached")? => Ok(Some(held)),
            _ => Ok(None),
        }
    }

    fn who(&self, who: Who) -> Result<Held, Refusal> {
        match who {
            Who::Player => self.g.hold(self.player).map_err(broken),
            Who::Entity(id) => self.find(id)?.ok_or_else(|| missing("essa entidade")),
        }
    }

    /// Um NPC vivo e a mente dele.
    fn npc(&self, id: u64) -> Result<(Held, Held), Refusal> {
        let gone = || missing("esse NPC");
        let held = self.find(id)?.ok_or_else(gone)?;
        let object = held.object().ok_or_else(gone)?;
        let puppet = self
            .g
            .call(object, "IsA", &[Arg::Id(cname("ScriptedPuppet"))]);
        if !puppet.and_then(|r| r.value()).map_err(broken)?.is_true() {
            return Err(invalid("isto não é um NPC"));
        }
        if self.yes(object, "IsDead")? {
            return Err(unavailable("esse NPC está morto"));
        }
        let mind = self.object(object, "GetAIControllerComponent", &[])?;
        Ok((
            held,
            mind.ok_or_else(|| unavailable("esse NPC não recebe ordens"))?,
        ))
    }

    /// Entrega um comando à mente do NPC. Um novo comando de movimento substitui o anterior.
    fn send(&self, mind: &Held, class: &str, fields: &[(&str, Arg)]) -> Result<(), Refusal> {
        let command = self.g.create(class).map_err(broken)?;
        let at = command
            .object()
            .ok_or_else(|| broken(format!("{class} não foi criado")))?;
        for (name, value) in fields {
            self.g.set(at, name, value).map_err(broken)?;
        }
        let mind = mind.object().ok_or_else(|| missing("esse NPC"))?;
        let reply = self.g.call(mind, "SendCommand", &[Arg::Held(&command)]);
        if reply.and_then(|r| r.value()).map_err(broken)?.is_true() {
            Ok(())
        } else {
            Err(unavailable("o NPC não aceitou a ordem agora"))
        }
    }

    /// Cancela as ordens de uma espécie, na fila ou em andamento.
    fn cancel(&self, mind: &Held, class: &str) -> Result<(), Refusal> {
        let mind = mind.object().ok_or_else(|| missing("esse NPC"))?;
        // (classe, também as filhas, como sucesso)
        let args = [Arg::Id(cname(class)), Arg::Bool(true), Arg::Bool(false)];
        let reply = self.g.call(mind, "CancelOrInterruptCommand", &args);
        reply.map(|_| ()).map_err(broken)
    }

    fn fixed(&self, at: [f64; 3]) -> Result<Held, Refusal> {
        let point = |v: f64| {
            let bits = (v * 131_072.0).round() as i64;
            self.g.structure("FixedPoint", &[("Bits", Arg::Int(bits))])
        };
        let [x, y, z] = at.map(point);
        let (x, y, z) = (x.map_err(broken)?, y.map_err(broken)?, z.map_err(broken)?);
        let fields = [
            ("x", Arg::Held(&x)),
            ("y", Arg::Held(&y)),
            ("z", Arg::Held(&z)),
        ];
        self.g.structure("WorldPosition", &fields).map_err(broken)
    }

    fn vector(&self, [x, y, z]: [f64; 3]) -> Result<Held, Refusal> {
        let fields = [
            ("X", Arg::Float(x)),
            ("Y", Arg::Float(y)),
            ("Z", Arg::Float(z)),
            ("W", Arg::Float(1.0)),
        ];
        self.g.structure("Vector4", &fields).map_err(broken)
    }

    /// Um lugar para onde um comando aponta. Só a função do jogo marca que ele é um ponto do mapa: preenchido à mão, o
    /// personagem ia para o zero do mapa.
    fn place(&self, at: [f64; 3]) -> Result<Held, Refusal> {
        const CLASS: &str = "AIPositionSpec";
        let at = self.fixed(at)?;
        let empty = self.g.structure(CLASS, &[]).map_err(broken)?;
        let args = [Arg::Held(&empty), Arg::Held(&at)];
        let set = self.g.call_static(CLASS, "SetWorldPosition", &args);
        let place = set.map_err(broken)?.references.pop();
        let place = place.ok_or_else(|| broken("o destino não foi criado".into()))?;
        let sure = self
            .g
            .call_static(CLASS, "IsWorldPosition", &[Arg::Held(&place)]);
        if sure.and_then(|r| r.value()).map_err(broken)?.is_true() {
            Ok(place)
        } else {
            Err(broken("o jogo não aceitou o destino".into()))
        }
    }

    // ---- criar e remover

    /// Diz onde o personagem deve ficar.
    pub fn spot(&self, s: &Spawn) -> Result<[f64; 3], Refusal> {
        let from = self.at(self.player)?;
        let at = match s.at {
            Some(at) => at,
            None => {
                let reply = self.g.call(self.player, "GetWorldForward", &[]);
                let f = reply.and_then(|r| r.value()).map_err(broken)?.floats();
                let [x, y] = [f[0], f[1]].map(f64::from);
                [from[0] + 2.0 * x, from[1] + 2.0 * y, from[2]]
            }
        };
        if distance(from, at) > SPAWN_M {
            return Err(invalid(format!(
                "longe demais do jogador para criar um personagem (até {SPAWN_M} m)"
            )));
        }
        Ok(at)
    }

    /// Para onde ele deve olhar: o pedido, ou o jogador.
    pub fn facing(&self, s: &Spawn, at: [f64; 3]) -> Result<f64, Refusal> {
        let from = self.at(self.player)?;
        Ok(s.yaw.unwrap_or_else(|| yaw_between(at, from)))
    }

    /// Lugares para nascer. O jogo recusa, calado, o que está no campo de visão: o ponto pedido só serve fora dele, e
    /// depois vêm as costas do jogador.
    pub fn births(&self, wanted: [f64; 3]) -> Result<Vec<[f64; 3]>, Refusal> {
        let from = self.at(self.player)?;
        let reply = self.g.call(self.player, "GetWorldForward", &[]);
        let f = reply.and_then(|r| r.value()).map_err(broken)?.floats();
        Ok(birth_places(from, [f[0], f[1]].map(f64::from), wanted))
    }

    /// Chama o sistema do jogo. O personagem aparece alguns quadros depois. Devolve o número do pedido.
    pub fn request(&self, record: u64, at: [f64; 3], yaw: f64) -> Result<i64, Refusal> {
        let half = (-yaw).to_radians() / 2.0;
        let turn = [
            ("i", Arg::Float(0.0)),
            ("j", Arg::Float(0.0)),
            ("k", Arg::Float(half.sin())),
            ("r", Arg::Float(half.cos())),
        ];
        let turn = self.g.structure("Quaternion", &turn).map_err(broken)?;
        let point = self.fixed([at[0], at[1], at[2] + FOOT_M])?;
        let place = [
            ("Position", Arg::Held(&point)),
            ("Orientation", Arg::Held(&turn)),
        ];
        let place = self.g.structure("WorldTransform", &place).map_err(broken)?;
        let system = self.g.system(PREVENTION).map_err(broken)?;
        let args = [Arg::Id(record), Arg::Held(&place)];
        let ticket = self.g.call(system, "RequestUnitSpawn", &args);
        Ok(ticket.and_then(|r| r.value()).map_err(broken)?.int())
    }

    pub fn cancel_request(&self, ticket: i64) -> Result<(), Refusal> {
        let system = self.g.system(PREVENTION).map_err(broken)?;
        let reply = self
            .g
            .call(system, "CancelSpawnRequest", &[Arg::Int(ticket)]);
        reply.map(|_| ()).map_err(broken)
    }

    /// Os NPCs perto de um ponto, agora.
    pub fn around(&self, at: [f64; 3], radius: f64) -> Vec<Entity> {
        self.g.game().scan();
        self.g.game().npcs(at, 0, radius, 64)
    }

    /// Este personagem veio do sistema que usamos? Os da rua e os das missões não.
    pub fn is_ours(&self, id: u64) -> Result<bool, Refusal> {
        let system = self.g.system(PREVENTION).map_err(broken)?;
        let reply = self.g.call(system, "IsEntityRegistered", &[Arg::Id(id)]);
        Ok(reply.and_then(|r| r.value()).map_err(broken)?.is_true())
    }

    /// Tira o personagem de cena. O jogo só apaga quem está fora da vista, então antes ele vai para longe; [`despawn`]
    /// termina, uns quadros depois.
    pub fn send_away(&self, id: u64) -> Result<(), Refusal> {
        // Morto não obedece; esse o jogo apaga quando o jogador deixar de ver.
        if self.find(id)?.is_some() {
            self.teleport(Who::Entity(id), NOWHERE, Some(0.0))?;
        }
        Ok(())
    }

    pub fn despawn(&self, id: u64) -> Result<(), Refusal> {
        let system = self.g.system(PREVENTION).map_err(broken)?;
        self.g
            .call(system, "RequestDespawn", &[Arg::Id(id)])
            .map(|_| ())
            .map_err(broken)
    }

    // ---- ordens

    pub fn move_to(&self, npc: u64, to: [f64; 3], gait: Gait, stop: f64) -> Result<Done, Refusal> {
        let (body, mind) = self.npc(npc)?;
        let from = self.at(body.object().ok_or_else(|| missing("esse NPC"))?)?;
        let place = self.place(to)?;
        self.cancel(&mind, "AIMoveCommand")?;
        self.send(
            &mind,
            "AIMoveToCommand",
            &[
                ("movementTarget", Arg::Held(&place)),
                ("movementType", Arg::Text(gait.name())),
                ("desiredDistanceFromTarget", Arg::Float(stop)),
                ("finishWhenDestinationReached", Arg::Bool(true)),
                ("ignoreNavigation", Arg::Bool(false)),
                ("rotateEntityTowardsFacingTarget", Arg::Bool(false)),
            ],
        )?;
        let distance = (to[0] - from[0]).hypot(to[1] - from[1]);
        Ok((
            "indo até a posição".into(),
            vec![("distance", number(distance))],
        ))
    }

    pub fn follow(
        &self,
        npc: u64,
        target: Who,
        distance: f64,
        gait: Option<Gait>,
    ) -> Result<Done, Refusal> {
        let (_body, mind) = self.npc(npc)?;
        let target = self.who(target)?;
        let id = self.id_of(target.object().ok_or_else(|| missing("o alvo"))?)?;
        self.cancel(&mind, "AIMoveCommand")?;
        self.send(
            &mind,
            "AIFollowTargetCommand",
            &[
                ("target", Arg::Held(&target)),
                ("desiredDistance", Arg::Float(distance)),
                ("tolerance", Arg::Float(0.5)),
                ("movementType", Arg::Text(gait.unwrap_or(Gait::Run).name())),
                // Sem um passo pedido, ele anda ou corre conforme o alvo.
                ("matchSpeed", Arg::Bool(gait.is_none())),
                ("stopWhenDestinationReached", Arg::Bool(false)),
                ("teleport", Arg::Bool(false)),
            ],
        )?;
        Ok((
            "seguindo".into(),
            vec![("target", text(&mb_cyberpunk_rtti::state::entity_id(id)))],
        ))
    }

    pub fn stop_moving(&self, npc: u64) -> Result<(), Refusal> {
        let (_body, mind) = self.npc(npc)?;
        self.cancel(&mind, "AIMoveCommand")
    }

    pub fn look_at(&self, npc: u64, spot: Spot) -> Result<Done, Refusal> {
        let (_body, mind) = self.npc(npc)?;
        let at = match spot {
            Spot::At(at) => at,
            Spot::Of(who) => {
                let target = self.who(who)?;
                self.at(target.object().ok_or_else(|| missing("o alvo"))?)?
            }
        };
        let place = self.place(at)?;
        self.cancel(&mind, "AIMoveCommand")?;
        self.send(
            &mind,
            "AIRotateToCommand",
            &[
                ("target", Arg::Held(&place)),
                ("angleTolerance", Arg::Float(5.0)),
                ("speed", Arg::Float(1.0)),
            ],
        )?;
        Ok(done("olhando"))
    }

    pub fn attack(&self, npc: u64, target: Option<Who>) -> Result<Done, Refusal> {
        let (body, mind) = self.npc(npc)?;
        let gone = || missing("esse NPC");
        let object = body.object().ok_or_else(gone)?;
        let tracker = self
            .object(object, "GetTargetTrackerComponent", &[])?
            .ok_or_else(|| unavailable("esse NPC não luta"))?;
        let tracker = tracker.object().ok_or_else(gone)?;
        let Some(target) = target else {
            self.g.call(tracker, "ClearThreats", &[]).map_err(broken)?;

            return Ok(done("alvo limpo"));
        };
        let target = self.who(target)?;
        let enemy = target.object().ok_or_else(|| missing("o alvo"))?;
        if self.yes(enemy, "IsDead")? {
            return Err(unavailable("o alvo está morto"));
        }
        let agents = [object, enemy].map(|o| self.object(o, "GetAttitudeAgent", &[]));
        let [Some(own), Some(other)] = agents.map(|a| a.ok().flatten()) else {
            return Err(invalid("isto não pode ser atacado"));
        };
        let args = [Arg::Held(&other), Arg::Text("AIA_Hostile")];
        let own = own.object().ok_or_else(gone)?;
        self.g
            .call(own, "SetAttitudeTowards", &args)
            .map_err(broken)?;
        self.cancel(&mind, "AIMoveCommand")?;
        let at = self.vector(self.at(enemy)?)?;
        // (alvo, é certeza, onde, precisão, sem esfriar, não esquece)
        let args = [
            Arg::Held(&target),
            Arg::Bool(true),
            Arg::Held(&at),
            Arg::Float(1.0),
            Arg::Float(-1.0),
            Arg::Bool(false),
        ];
        self.g.call(tracker, "AddThreat", &args).map_err(broken)?;
        let id = self.id_of(enemy)?;
        Ok((
            "atacando".into(),
            vec![("target", text(&mb_cyberpunk_rtti::state::entity_id(id)))],
        ))
    }

    /// Troca a aparência dele por outra do mesmo corpo.
    pub fn dress(&self, npc: u64, look: &str) -> Result<(), Refusal> {
        let (body, _mind) = self.npc(npc)?;
        let object = body.object().ok_or_else(|| missing("esse NPC"))?;
        let args = [Arg::Id(cname(look))];
        let done = self.g.call(object, "ScheduleAppearanceChange", &args);
        done.map(|_| ()).map_err(broken)
    }

    /// Faz dele um aliado: amigo do jogador, sem susto com tiro e sem morrer. Um morador comum correria do primeiro barulho.
    pub fn befriend(&self, npc: u64) -> Result<(), Refusal> {
        let (body, _mind) = self.npc(npc)?;
        let object = body.object().ok_or_else(|| missing("esse NPC"))?;
        let agents = [object, self.player].map(|o| self.object(o, "GetAttitudeAgent", &[]));
        let [Some(own), Some(player)] = agents.map(|a| a.ok().flatten()) else {
            return Err(unavailable("esse personagem não pode ser um aliado"));
        };
        let own = own.object().ok_or_else(|| missing("esse NPC"))?;
        let args = [Arg::Held(&player), Arg::Text("AIA_Friendly")];
        self.g
            .call(own, "SetAttitudeTowards", &args)
            .map_err(broken)?;
        if let Some(fear) = self.object(object, "GetStimReactionComponent", &[])?
            && let Some(fear) = fear.object()
        {
            // Só desligar: com outro tipo de reação (`MapReactionPreset`) ele nunca mais entra em combate.
            self.g
                .call(fear, "Toggle", &[Arg::Bool(false)])
                .map_err(broken)?;
        }
        let system = self.g.system("gameGodModeSystem").map_err(broken)?;
        let args = [Arg::Id(npc), Arg::Text("Immortal"), Arg::Text("modbridge")];
        let set = self.g.call(system, "AddGodMode", &args);
        set.map(|_| ()).map_err(broken)
    }

    /// Quem está lutando contra o jogador, sem contar os `ours`.
    pub fn fighters(
        &self,
        at: [f64; 3],
        radius: f64,
        ours: &[u64],
    ) -> Result<HashSet<u64>, Refusal> {
        let mut all = HashSet::new();
        for e in self.around(at, radius) {
            if ours.contains(&e.id) {
                continue;
            }
            // Quem sumiu entre a lista e a pergunta não conta.
            let Some(held) = self.find(e.id)? else {
                continue;
            };
            let Some(body) = held.object() else { continue };
            if self.yes(body, "IsHostile")?
                && !self.yes(body, "IsDead")?
                && self.is_fighting(e.id)?
            {
                all.insert(e.id);
            }
        }
        Ok(all)
    }

    /// Um ponto atrás do jogador.
    pub fn behind(&self, metres: f64) -> Result<[f64; 3], Refusal> {
        let at = self.at(self.player)?;
        let reply = self.g.call(self.player, "GetWorldForward", &[]);
        let f = reply.and_then(|r| r.value()).map_err(broken)?.floats();
        let [x, y] = [f[0], f[1]].map(f64::from);
        Ok([at[0] - metres * x, at[1] - metres * y, at[2]])
    }

    /// Está em combate? Quem não sabe lutar nunca fica.
    pub fn is_fighting(&self, npc: u64) -> Result<bool, Refusal> {
        const COMBAT: i64 = 2; // gamedataNPCHighLevelState
        let body = self.find(npc)?.ok_or_else(|| missing("esse NPC"))?;
        let body = body.object().ok_or_else(|| missing("esse NPC"))?;
        let state = self.g.call(body, "GetHighLevelStateFromBlackboard", &[]);
        Ok(state.and_then(|r| r.value()).map_err(broken)?.int() == COMBAT)
    }

    /// Leva o jogador ou um personagem. Sem `yaw`, ele continua virado para onde estava.
    pub fn teleport(&self, who: Who, to: [f64; 3], yaw: Option<f64>) -> Result<Done, Refusal> {
        let held = self.who(who)?;
        let object = held.object().ok_or_else(|| missing("essa entidade"))?;
        let turn = match yaw {
            // O jogo conta no outro sentido.
            Some(yaw) => -yaw,
            None => {
                let now = self.g.call(object, "GetWorldYaw", &[]);
                now.and_then(|r| r.value()).map_err(broken)?.float()
            }
        };
        let at = self.vector(to)?;
        match who {
            Who::Player => {
                let turn = self
                    .g
                    .structure("EulerAngles", &[("Yaw", Arg::Float(turn))]);
                let turn = turn.map_err(broken)?;
                let system = self.g.system("gameTeleportationFacility").map_err(broken)?;
                let args = [Arg::Held(&held), Arg::Held(&at), Arg::Held(&turn)];
                self.g.call(system, "Teleport", &args).map_err(broken)?;
            }
            Who::Entity(id) => {
                let (_body, mind) = self.npc(id)?;
                self.cancel(&mind, "AIMoveCommand")?;
                let fields = [
                    ("position", Arg::Held(&at)),
                    ("rotation", Arg::Float(turn)),
                    ("doNavTest", Arg::Bool(false)),
                ];
                self.send(&mind, "AITeleportCommand", &fields)?;
            }
        }
        Ok(done("teleportado"))
    }

    /// Mostra a fala na legenda do jogo. Devolve também a fala e por quantos segundos ela deve ficar.
    // TODO(fase-11, cyberpunk): a voz. O jogo só tem as frases gravadas dele; a voz do texto é a do ModBridge.
    pub fn say(
        &self,
        npc: u64,
        name: &str,
        line: &str,
        radius: f64,
    ) -> Result<(Done, Option<(u64, f64)>), Refusal> {
        let (body, _mind) = self.npc(npc)?;
        let object = body.object().ok_or_else(|| missing("esse NPC"))?;
        let (from, to) = (self.at(object)?, self.at(self.player)?);
        let heard = distance(from, to) <= radius;
        let reply = |n: i64| ("fala emitida".to_string(), vec![("listeners", integer(n))]);
        if !heard {
            return Ok((reply(0), None));
        }
        let own = if name.is_empty() {
            let shown = self.g.call(object, "GetDisplayName", &[]);
            let shown = shown.and_then(|r| r.value()).map_err(broken)?;
            shown.text().unwrap_or_default()
        } else {
            name.to_string()
        };
        let seconds = SAY_S + SAY_PER_CHAR_S * line.chars().count() as f64;
        let id = cname(&format!("modbridge-{npc}-{line}"));
        let line = self
            .g
            .structure(
                "scnDialogLineData",
                &[
                    ("id", Arg::Id(id)),
                    ("text", Arg::Text(line)),
                    ("type", Arg::Text("Regular")),
                    ("speaker", Arg::Held(&body)),
                    ("speakerName", Arg::Text(&own)),
                    ("duration", Arg::Float(seconds)),
                    ("isPersistent", Arg::Bool(false)),
                ],
            )
            .map_err(broken)?;
        self.subtitle("ShowDialogLine", "scnDialogLineData", &Arg::Held(&line))?;
        Ok((reply(1), Some((id, seconds))))
    }

    /// Tira uma fala da tela: o jogo não tira sozinho.
    pub fn hush(&self, line: u64) -> Result<(), Refusal> {
        self.subtitle("HideDialogLine", "CRUID", &Arg::Id(line))
    }

    /// Escreve no quadro que a legenda do jogo lê.
    fn subtitle(&self, field: &str, of: &str, item: &Arg) -> Result<(), Refusal> {
        let lines = self.g.list(of, std::slice::from_ref(item));
        let lines = lines.and_then(|l| self.g.variant(&l)).map_err(broken)?;
        let (board, definition) = self.board("UIGameData", None)?;
        let gone = || broken("a legenda do jogo sumiu".into());
        let field = self.g.get(definition.object().ok_or_else(gone)?, field);
        let field = field.map_err(broken)?;
        let args = [Arg::Held(&field), Arg::Held(&lines), Arg::Bool(true)];
        let board = board.object().ok_or_else(gone)?;
        let set = self.g.call(board, "SetVariant", &args);
        set.map(|_| ()).map_err(broken)
    }
}

/// Para onde olhar de `from` para ver `to`, no contrato: 0 = +Y, 90 = +X.
pub fn yaw_between(from: [f64; 3], to: [f64; 3]) -> f64 {
    let (x, y) = (to[0] - from[0], to[1] - from[1]);
    if x.hypot(y) < 0.01 {
        0.0
    } else {
        x.atan2(y).to_degrees()
    }
}

/// Onde pedir um personagem para `wanted`, com o jogador em `from` virado para `ahead`.
fn birth_places(from: [f64; 3], ahead: [f64; 2], wanted: [f64; 3]) -> Vec<[f64; 3]> {
    /// Folga além da borda da tela (cosseno do ângulo com a frente).
    const OUT_OF_VIEW: f64 = 0.2;
    let [x, y] = ahead;
    let to = [wanted[0] - from[0], wanted[1] - from[1]];
    let far = to[0].hypot(to[1]);
    let hidden = far > 1.0 && (to[0] * x + to[1] * y) / far < OUT_OF_VIEW;
    // (para trás, para o lado)
    let behind = [(4.0, 0.0), (3.0, 2.0), (3.0, -2.0), (7.0, 0.0), (1.5, 0.0)];
    let behind = behind.map(|(b, s)| [from[0] - b * x + s * y, from[1] - b * y - s * x, from[2]]);
    hidden.then_some(wanted).into_iter().chain(behind).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nasce_fora_da_vista() {
        let me = [10.0, 20.0, 5.0];
        let north = [0.0, 1.0];
        let seen = [10.0, 25.0, 5.0];
        let places = birth_places(me, north, seen);
        assert!(!places.contains(&seen));
        assert!(places.iter().all(|p| p[1] < me[1] && p[2] == me[2]));
        for hidden in [[10.0, 15.0, 5.0], [15.0, 20.0, 5.0]] {
            assert_eq!(birth_places(me, north, hidden)[0], hidden);
        }
        // Em cima do jogador não dá.
        assert!(!birth_places(me, north, me).contains(&me));
    }

    #[test]
    fn olha_para_o_lado_certo() {
        let look = |x, y| yaw_between([0.0; 3], [x, y, 5.0]).round();
        assert_eq!(look(0.0, 1.0), 0.0);
        assert_eq!(look(1.0, 0.0), 90.0);
        assert_eq!(look(-1.0, 0.0), -90.0);
        assert_eq!(look(0.0, 0.0), 0.0);
    }
}

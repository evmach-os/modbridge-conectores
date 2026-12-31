//! Do pedido do contrato para uma ordem conferida. Não toca no jogo: o que está errado no pedido é recusado aqui.

use mb_cyberpunk_rtti::names::tweak_id;
use mb_shim::v1::command::Op;
use mb_shim::v1::{ResultCode, Rotation, Vec3, look_at_request};

/// Por que uma ação não foi feita.
pub type Refusal = (ResultCode, String);

pub(crate) fn invalid(why: impl Into<String>) -> Refusal {
    (ResultCode::InvalidArgument, why.into())
}

pub(crate) fn missing(what: &str) -> Refusal {
    (ResultCode::NotFound, format!("{what} não está por perto"))
}

/// Fora disto não é lugar do mapa.
const MAX_COORD: f64 = 16_000.0;
const MAX_TEXT: usize = 500;
/// Folga usada quando o pedido não diz (igual ao mundo simulado).
const STOP_M: f64 = 0.5;
const FOLLOW_M: f64 = 2.0;
const HEAR_M: f64 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Player,
    Entity(u64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    At([f64; 3]),
    Of(Who),
}

/// `moveMovementType` do jogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gait {
    Walk,
    Run,
    Sprint,
}

impl Gait {
    /// O jogo só tem estes três passos; `speed` 1 (ou 0, sem pedido) é o normal.
    fn of(speed: f64) -> Gait {
        match speed {
            s if s >= 2.5 => Gait::Sprint,
            s if s >= 1.5 => Gait::Run,
            _ => Gait::Walk,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Gait::Walk => "Walk",
            Gait::Run => "Run",
            Gait::Sprint => "Sprint",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Spawn {
    pub kind: String,
    /// `TweakDBID`.
    pub record: u64,
    /// Ausente = na frente do jogador.
    pub at: Option<[f64; 3]>,
    /// Do contrato, em graus.
    pub yaw: Option<f64>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    Spawn(Spawn),
    Despawn(u64),
    MoveTo {
        npc: u64,
        to: [f64; 3],
        gait: Gait,
        stop: f64,
    },
    Follow {
        npc: u64,
        target: Who,
        distance: f64,
        gait: Option<Gait>,
    },
    StopFollow(u64),
    /// Sem alvo = para de atacar.
    Attack {
        npc: u64,
        target: Option<Who>,
    },
    LookAt {
        npc: u64,
        spot: Spot,
    },
    Say {
        npc: u64,
        text: String,
        radius: f64,
    },
    Teleport {
        who: Who,
        to: [f64; 3],
        yaw: Option<f64>,
    },
    Inventory,
    SelectSlot(u8),
}

impl Order {
    /// Quem recebe a ordem, se for uma das que só um personagem criado por script obedece.
    pub fn servant(&self) -> Option<u64> {
        match *self {
            Order::Despawn(npc)
            | Order::StopFollow(npc)
            | Order::MoveTo { npc, .. }
            | Order::Follow { npc, .. }
            | Order::Attack { npc, .. }
            | Order::LookAt { npc, .. }
            | Order::Teleport {
                who: Who::Entity(npc),
                ..
            } => Some(npc),
            _ => None,
        }
    }
}

fn finite(at: Option<&Vec3>, op: &str) -> Result<[f64; 3], Refusal> {
    let v = at.ok_or_else(|| invalid(format!("{op} exige `position`")))?;
    let v = [v.x, v.y, v.z];
    if v.iter().all(|c| c.is_finite() && c.abs() < MAX_COORD) {
        Ok(v)
    } else {
        Err(invalid("posição fora do mapa"))
    }
}

fn turn(r: Option<&Rotation>) -> Result<Option<f64>, Refusal> {
    match r.map(|r| f64::from(r.yaw)) {
        Some(y) if !y.is_finite() => Err(invalid("rotação com valores não finitos")),
        y => Ok(y),
    }
}

fn id(text: &str, what: &str) -> Result<u64, Refusal> {
    let text = text.trim();
    if text.is_empty() {
        return Err(invalid(format!("ID de {what} vazio")));
    }
    // O formato que a leitura publica; outro texto é de outra entidade, que não existe aqui.
    text.strip_prefix("0x")
        .and_then(|h| u64::from_str_radix(h, 16).ok())
        .filter(|id| *id != 0)
        .ok_or_else(|| {
            (
                ResultCode::NotFound,
                format!("{what} não encontrado: {text}"),
            )
        })
}

/// O jogador, pelo id dele ou vazio.
fn only_player(text: &str, player: u64) -> Result<(), Refusal> {
    if text.trim().is_empty() || id(text, "jogador")? == player {
        Ok(())
    } else {
        Err(invalid(format!("{text} não é o jogador")))
    }
}

fn who(text: &str, player: u64) -> Result<Who, Refusal> {
    let id = id(text, "entidade")?;
    Ok(if id == player {
        Who::Player
    } else {
        Who::Entity(id)
    })
}

fn npc(text: &str, player: u64) -> Result<u64, Refusal> {
    match who(text, player)? {
        Who::Player => Err(invalid(format!("{text} não é um NPC"))),
        Who::Entity(id) => Ok(id),
    }
}

fn positive(v: f64) -> Option<f64> {
    (v.is_finite() && v > 0.0).then_some(v)
}

/// O registro de um personagem: pelo nome (`Character.Judy`) ou pelo número que `extra["record"]` publica.
fn record(kind: &str) -> Result<u64, Refusal> {
    if let Some(hex) = kind.strip_prefix("0x") {
        return u64::from_str_radix(hex, 16)
            .ok()
            .filter(|r| (1..=0xFF_FFFF_FFFF).contains(r))
            .ok_or_else(|| invalid(format!("registro inválido: {kind}")));
    }
    let name = kind.strip_prefix("Character.").unwrap_or_default();
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    if name.is_empty() || !name.chars().all(ok) || kind.len() > 255 {
        return Err(invalid(format!(
            "o Cyberpunk só cria personagens, pelo registro: \"Character.Judy\" (veio {kind:?})"
        )));
    }
    Ok(tweak_id(kind))
}

/// Lê o pedido. `player` é o id do jogador; `None` = não é uma ação deste jogo.
pub fn read(op: &Op, player: u64) -> Option<Result<Order, Refusal>> {
    Some(match op {
        Op::SpawnEntity(r) => spawn(r),
        Op::Despawn(r) => who(&r.entity_id, player).and_then(|w| match w {
            Who::Player => Err(invalid("não é possível remover o jogador")),
            Who::Entity(id) => Ok(Order::Despawn(id)),
        }),
        Op::MoveTo(r) => (|| {
            Ok(Order::MoveTo {
                npc: npc(&r.npc_id, player)?,
                to: finite(r.position.as_ref(), "MoveTo")?,
                gait: Gait::of(r.speed),
                stop: positive(r.stop_distance_m).unwrap_or(STOP_M),
            })
        })(),
        Op::Follow(r) => (|| {
            let npc = npc(&r.npc_id, player)?;
            if r.stop {
                return Ok(Order::StopFollow(npc));
            }
            let target = who(&r.target_id, player)?;
            if target == Who::Entity(npc) {
                return Err(invalid("um NPC não pode seguir a si mesmo"));
            }
            Ok(Order::Follow {
                npc,
                target,
                distance: positive(r.min_distance_m).unwrap_or(FOLLOW_M),
                // Normal ou mais devagar = no passo do alvo; seguir andando quem corre é perder o alvo.
                gait: Some(Gait::of(r.speed)).filter(|g| *g != Gait::Walk),
            })
        })(),
        Op::AttackTarget(r) => (|| {
            let npc = npc(&r.npc_id, player)?;
            if r.target_id.trim().is_empty() {
                return Ok(Order::Attack { npc, target: None });
            }
            let target = who(&r.target_id, player)?;
            if target == Who::Entity(npc) {
                return Err(invalid("um NPC não pode atacar a si mesmo"));
            }
            Ok(Order::Attack {
                npc,
                target: Some(target),
            })
        })(),
        Op::LookAt(r) => (|| {
            let npc = npc(&r.npc_id, player)?;
            let spot = match &r.target {
                None => return Err(invalid("LookAt exige `position` ou `entity_id`")),
                Some(look_at_request::Target::Position(p)) => Spot::At(finite(Some(p), "LookAt")?),
                Some(look_at_request::Target::EntityId(e)) => Spot::Of(who(e, player)?),
            };
            Ok(Order::LookAt { npc, spot })
        })(),
        Op::Say(r) => (|| {
            let npc = npc(&r.npc_id, player)?;
            let text = r.text.trim().replace('\0', "");
            if text.is_empty() {
                return Err(invalid("Say exige `text`"));
            }
            Ok(Order::Say {
                npc,
                text: text.chars().take(MAX_TEXT).collect(),
                radius: positive(r.radius_m).unwrap_or(HEAR_M),
            })
        })(),
        Op::Teleport(r) => (|| {
            let who = if r.entity_id.trim().is_empty() {
                Who::Player
            } else {
                who(&r.entity_id, player)?
            };
            if !r.world.is_empty() {
                return Err((
                    ResultCode::NotFound,
                    format!("mundo não encontrado: {} (o Cyberpunk tem um só)", r.world),
                ));
            }
            let yaw = turn(r.rotation.as_ref())?;
            Ok(Order::Teleport {
                who,
                to: finite(r.position.as_ref(), "Teleport")?,
                yaw: yaw.filter(|_| !r.keep_rotation),
            })
        })(),
        Op::GetInventory(r) => only_player(&r.player_id, player).map(|()| Order::Inventory),
        Op::SelectSlot(r) => only_player(&r.player_id, player).and_then(|()| match r.slot {
            s @ 0..=2 => Ok(Order::SelectSlot(s as u8)),
            s => Err(invalid(format!("slot fora da barra: {s} (use 0 a 2)"))),
        }),
        Op::SwapHands(r) => only_player(&r.player_id, player).and_then(|()| {
            Err((
                ResultCode::Unsupported,
                "no Cyberpunk o jogador segura uma arma só; troque com o slot 0 a 2".into(),
            ))
        }),
        _ => return None,
    })
}

fn spawn(r: &mb_shim::v1::SpawnEntityRequest) -> Result<Order, Refusal> {
    let kind = r.r#type.trim();
    if kind.is_empty() {
        return Err(invalid("SpawnEntity exige `type`"));
    }
    if !r.world.is_empty() {
        return Err((
            ResultCode::NotFound,
            format!("mundo não encontrado: {} (o Cyberpunk tem um só)", r.world),
        ));
    }
    let at = r.position.as_ref();
    Ok(Order::Spawn(Spawn {
        kind: kind.to_string(),
        record: record(kind)?,
        at: at.map(|p| finite(Some(p), "SpawnEntity")).transpose()?,
        yaw: turn(r.rotation.as_ref())?,
        name: r.name.trim().to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_shim::v1::*;

    const PLAYER: u64 = 1;
    const NPC: &str = "0x00000000000000aa";

    fn read_one(op: Op) -> Result<Order, ResultCode> {
        read(&op, PLAYER).expect("é uma ação").map_err(|(c, _)| c)
    }

    fn at(x: f64) -> Option<Vec3> {
        Some(Vec3 { x, y: 2.0, z: 3.0 })
    }

    #[test]
    fn criar_so_personagem_pelo_registro() {
        let spawn = |t: &str, p| {
            read_one(Op::SpawnEntity(SpawnEntityRequest {
                r#type: t.into(),
                position: p,
                name: " Ana ".into(),
                ..Default::default()
            }))
        };
        let Ok(Order::Spawn(s)) = spawn("Character.Judy", at(1.0)) else {
            panic!()
        };
        assert_eq!(s.record, tweak_id("Character.Judy"));
        assert_eq!((s.at, s.name.as_str()), (Some([1.0, 2.0, 3.0]), "Ana"));
        // O número que a leitura publica em extra["record"] é o mesmo.
        let hex = mb_cyberpunk_rtti::game::record_text(s.record);
        assert!(matches!(spawn(&hex, None), Ok(Order::Spawn(h)) if h.record == s.record));
        for bad in [
            "",
            "Judy",
            "Character.",
            "Items.Knife",
            "Character.a b",
            "0x0",
            "0xzz",
        ] {
            assert_eq!(spawn(bad, None), Err(ResultCode::InvalidArgument), "{bad}");
        }
        assert_eq!(
            spawn("Character.Judy", at(f64::NAN)),
            Err(ResultCode::InvalidArgument)
        );
    }

    #[test]
    fn mover_usa_os_padroes_do_contrato() {
        let go = |npc: &str, speed, stop| {
            read_one(Op::MoveTo(MoveToRequest {
                npc_id: npc.into(),
                position: at(0.0),
                speed,
                stop_distance_m: stop,
                ..Default::default()
            }))
        };
        let is = |o, g, s| matches!(o, Ok(Order::MoveTo { npc: 0xAA, gait, stop, .. }) if gait == g && stop == s);
        assert!(is(go(NPC, 0.0, 0.0), Gait::Walk, STOP_M));
        assert!(is(go(NPC, 2.0, 1.0), Gait::Run, 1.0));
        assert!(is(go(NPC, 9.0, f64::NAN), Gait::Sprint, STOP_M));
        assert_eq!(go("", 1.0, 0.0), Err(ResultCode::InvalidArgument));
        assert_eq!(go("mock-1", 1.0, 0.0), Err(ResultCode::NotFound));
        assert_eq!(go("0x1", 1.0, 0.0), Err(ResultCode::InvalidArgument));
    }

    #[test]
    fn seguir_e_atacar() {
        let follow = |target: &str, stop| {
            read_one(Op::Follow(FollowRequest {
                npc_id: NPC.into(),
                target_id: target.into(),
                stop,
                ..Default::default()
            }))
        };
        assert!(matches!(
            follow("0x0000000000000001", false),
            Ok(Order::Follow { target: Who::Player, distance, gait: None, .. }) if distance == FOLLOW_M
        ));
        assert_eq!(follow("", true), Ok(Order::StopFollow(0xAA)));
        assert_eq!(follow(NPC, false), Err(ResultCode::InvalidArgument));
        let attack = |t: &str| {
            read_one(Op::AttackTarget(AttackTargetRequest {
                npc_id: NPC.into(),
                target_id: t.into(),
                ..Default::default()
            }))
        };
        assert_eq!(
            attack(""),
            Ok(Order::Attack {
                npc: 0xAA,
                target: None
            })
        );
        assert_eq!(attack(NPC), Err(ResultCode::InvalidArgument));
    }

    #[test]
    fn remover_o_jogador_e_proibido() {
        let gone = |id: &str| {
            read_one(Op::Despawn(DespawnRequest {
                entity_id: id.into(),
                ..Default::default()
            }))
        };
        assert_eq!(gone("0x1"), Err(ResultCode::InvalidArgument));
        assert_eq!(gone(NPC), Ok(Order::Despawn(0xAA)));
    }

    #[test]
    fn armas_do_jogador() {
        let slot = |slot| {
            read_one(Op::SelectSlot(SelectSlotRequest {
                slot,
                ..Default::default()
            }))
        };
        assert_eq!(slot(2), Ok(Order::SelectSlot(2)));
        assert_eq!(slot(3), Err(ResultCode::InvalidArgument));
        assert_eq!(slot(-1), Err(ResultCode::InvalidArgument));
        let swap = Op::SwapHands(SwapHandsRequest::default());
        assert_eq!(read_one(swap), Err(ResultCode::Unsupported));
        let other = GetInventoryRequest {
            player_id: NPC.into(),
            ..Default::default()
        };
        assert_eq!(
            read_one(Op::GetInventory(other)),
            Err(ResultCode::InvalidArgument)
        );
    }

    #[test]
    fn o_resto_nao_e_daqui() {
        assert!(read(&Op::Jump(JumpRequest::default()), PLAYER).is_none());
        assert!(read(&Op::SetTime(SetTimeRequest::default()), PLAYER).is_none());
    }
}

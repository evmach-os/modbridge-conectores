//! Os parceiros: do pedido `companion.*` para as ordens que os personagens de scripts já obedecem. Não toca no jogo.

use mb_cyberpunk_rtti::state::entity_id;
use mb_shim::v1::command::Op;
use mb_shim::v1::control_companion_request::Action;
use mb_shim::v1::{
    AttackTargetRequest, ControlCompanionRequest, DespawnRequest, FollowRequest, LookAtRequest,
    MoveToRequest, ResultCode, SayRequest, SpawnCompanionRequest, SpawnEntityRequest,
    companion_look_at, look_at_request,
};

use crate::order::{Refusal, invalid};

/// Quantos parceiros cabem ao mesmo tempo.
pub const LIMIT: usize = 2;
/// Quem segue é ouvido por quem ele acompanha.
const HEAR_M: f64 = 30.0;

/// Gente da cidade: o nome, o registro e a aparência do jogo. Todas sabem lutar. Sem a aparência o jogo sorteia uma, e o
/// parceiro mudaria de rosto a cada volta.
const LOOKS: &[(&str, &str, &str)] = &[
    (
        "moradora",
        "Character.security_guard1_ranged1_nue_wa",
        "corpo__generic_wa_netrunner__lvl2_03",
    ),
    (
        "mercenario",
        "Character.security_guard1_ranged1_nue_ma",
        "corpo__generic_ma_black_masked__lvl2_01",
    ),
    // Modelos do ModBridge: a aparência existe quando o pacote deles está no jogo.
    (
        "iris",
        "Character.security_guard1_ranged1_nue_wa",
        "modbridge_iris",
    ),
    (
        "kael",
        "Character.security_guard1_ranged1_nue_ma",
        "modbridge_kael",
    ),
];

/// O pacote de um personagem nosso está no jogo? O Studio o monta ao instalar.
pub fn packed(look: &str) -> bool {
    let exe = std::env::current_exe().unwrap_or_default();
    let game = exe.ancestors().nth(3);
    game.is_some_and(|g| g.join(format!("archive/pc/mod/{look}.archive")).is_file())
}

/// A aparência fixa de um dos nomes daqui; um registro do jogo fica com a dele. Um personagem nosso sem o pacote no jogo
/// (`packed`) usa a gente da cidade com o mesmo corpo.
pub fn appearance(variant: &str, packed: impl Fn(&str) -> bool) -> Option<&'static str> {
    let variant = Some(variant.trim()).filter(|v| !v.is_empty());
    let variant = variant.unwrap_or(LOOKS[0].0);
    let (_, body, look) = LOOKS.iter().find(|(name, ..)| *name == variant)?;
    if !look.starts_with("modbridge_") || packed(look) {
        return Some(look);
    }
    let same = LOOKS.iter().find(|(_, b, _)| b == body);
    same.map(|(.., look)| *look)
}

/// O registro de uma aparência: um dos nomes daqui, ou o próprio registro.
pub fn look(variant: &str) -> Result<&str, Refusal> {
    let variant = variant.trim();
    if variant.is_empty() {
        return Ok(LOOKS[0].1);
    }
    if variant.starts_with("Character.") || variant.starts_with("0x") {
        return Ok(variant);
    }
    let found = LOOKS.iter().find(|(name, ..)| *name == variant);
    found.map(|(_, record, _)| *record).ok_or_else(|| {
        let names: Vec<_> = LOOKS.iter().map(|(n, ..)| *n).collect();
        invalid(format!(
            "aparência desconhecida: {variant} (use {}, ou um registro do jogo)",
            names.join(", ")
        ))
    })
}

/// O que fazer com um pedido.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Uma ordem de personagem.
    Do(Op),
    /// Parar tudo: a luta e o caminho.
    Halt,
    Rename(String),
}

pub fn spawn(r: &SpawnCompanionRequest) -> Result<Op, Refusal> {
    Ok(Op::SpawnEntity(SpawnEntityRequest {
        r#type: look(&r.variant)?.to_string(),
        position: r.position,
        name: r.name.clone(),
        ..SpawnEntityRequest::default()
    }))
}

pub fn despawn(id: &str) -> Op {
    Op::Despawn(DespawnRequest {
        entity_id: id.into(),
        ..DespawnRequest::default()
    })
}

/// Seguir alguém; `target` vazio = `owner`.
pub fn follow(id: &str, target: &str, owner: u64, near: f64, speed: f64) -> Op {
    let target = Some(target.trim()).filter(|t| !t.is_empty());
    Op::Follow(FollowRequest {
        npc_id: id.into(),
        target_id: target.map_or_else(|| entity_id(owner), Into::into),
        min_distance_m: near,
        speed,
        ..FollowRequest::default()
    })
}

/// Lê uma ordem para um parceiro. `owner` = o jogador.
pub fn control(r: &ControlCompanionRequest, owner: u64) -> Result<Plan, Refusal> {
    let id = r.companion_id.trim().to_string();
    if id.is_empty() {
        return Err(invalid("falta `companion_id`"));
    }
    let action = r
        .action
        .as_ref()
        .ok_or_else(|| invalid("falta a ação do parceiro"))?;
    Ok(Plan::Do(match action {
        Action::MoveTo(m) => Op::MoveTo(MoveToRequest {
            npc_id: id,
            position: m.position,
            speed: m.speed,
            ..MoveToRequest::default()
        }),
        Action::Follow(f) => follow(&id, &f.target_id, owner, f.min_distance_m, f.speed),
        Action::Attack(a) => {
            // Vazio seria "parar de atacar": para isso existe `stop`.
            if a.target_id.trim().is_empty() {
                return Err(invalid("o ataque exige `target_id`"));
            }
            Op::AttackTarget(AttackTargetRequest {
                npc_id: id,
                target_id: a.target_id.clone(),
                ..AttackTargetRequest::default()
            })
        }
        Action::Say(s) => Op::Say(SayRequest {
            npc_id: id,
            text: s.text.clone(),
            radius_m: if s.radius_m > 0.0 { s.radius_m } else { HEAR_M },
            ..SayRequest::default()
        }),
        Action::LookAt(l) => Op::LookAt(LookAtRequest {
            npc_id: id,
            target: l.target.clone().map(|t| match t {
                companion_look_at::Target::Position(p) => look_at_request::Target::Position(p),
                companion_look_at::Target::EntityId(e) => look_at_request::Target::EntityId(e),
            }),
            ..LookAtRequest::default()
        }),
        Action::Wait(w) => match w.position {
            Some(at) => Op::MoveTo(MoveToRequest {
                npc_id: id,
                position: Some(at),
                ..MoveToRequest::default()
            }),
            None => return Ok(Plan::Halt),
        },
        Action::Stop(_) => return Ok(Plan::Halt),
        Action::Rename(n) => return Ok(Plan::Rename(n.name.trim().to_string())),
        _ => {
            return Err((
                ResultCode::Unsupported,
                "no Cyberpunk o parceiro ainda não faz esta ação".into(),
            ));
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_shim::v1::*;

    const ID: &str = "0x00000000000000aa";

    fn ask(action: Action) -> Result<Plan, ResultCode> {
        let r = ControlCompanionRequest {
            companion_id: ID.into(),
            action: Some(action),
            ..Default::default()
        };
        control(&r, 1).map_err(|(code, _)| code)
    }

    #[test]
    fn a_aparencia_tem_nome_ou_registro() {
        assert_eq!(look("").unwrap(), LOOKS[0].1);
        assert!(look(" mercenario ").unwrap().ends_with("_ma"));
        let (with, without) = (|_: &str| true, |_: &str| false);
        assert_eq!(appearance("", with), appearance("moradora", with));
        assert!(appearance("mercenario", with).unwrap().contains("_ma_"));
        assert_eq!(appearance("Character.Judy", with), None);
        assert_eq!(appearance("iris", with), Some("modbridge_iris"));
        // sem o pacote no jogo, alguém da cidade com o mesmo corpo
        assert_eq!(appearance("iris", without), appearance("moradora", with));
        assert_eq!(appearance("kael", without), appearance("mercenario", with));
        assert_eq!(look("Character.Judy").unwrap(), "Character.Judy");
        assert_eq!(look("robô").unwrap_err().0, ResultCode::InvalidArgument);
    }

    #[test]
    fn sem_alvo_ele_segue_o_dono() {
        let go = |target: &str| {
            ask(Action::Follow(CompanionFollow {
                target_id: target.into(),
                min_distance_m: 3.0,
                ..Default::default()
            }))
        };
        for (target, expected) in [("", entity_id(1)), ("0x5", "0x5".into())] {
            let Ok(Plan::Do(Op::Follow(f))) = go(target) else {
                panic!()
            };
            assert_eq!((f.target_id, f.min_distance_m), (expected, 3.0));
        }
    }

    #[test]
    fn parar_atacar_e_o_que_ele_nao_faz() {
        assert_eq!(ask(Action::Stop(CompanionStop {})), Ok(Plan::Halt));
        assert_eq!(ask(Action::Wait(Default::default())), Ok(Plan::Halt));
        assert_eq!(
            ask(Action::Attack(Default::default())),
            Err(ResultCode::InvalidArgument)
        );
        assert_eq!(
            ask(Action::Craft(Default::default())),
            Err(ResultCode::Unsupported)
        );
        let name = CompanionRename {
            name: " Íris ".into(),
        };
        assert_eq!(ask(Action::Rename(name)), Ok(Plan::Rename("Íris".into())));
    }
}

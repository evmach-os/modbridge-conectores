//! Do que foi lido no jogo para o contrato (`EntityState`) e o que mudou entre duas leituras.

use std::collections::HashMap;

use mb_shim::link::string_value;
pub use mb_shim::reading::Tracker;
use mb_shim::v1::{EntityRef, EntityState, Rotation, Value, ValueMap, Vec3, value::Kind};

use crate::game::{Entity, Player, record_text};
use crate::space::{Angles, distance};

/// Id do jogo no Game Link (igual ao `GAME_ID` do adaptador).
pub const GAME_ID: &str = "cyberpunk";

/// Câmera mais longe que isto do jogador não é a visão dele (foto, vigilância, cena).
const OWN_CAMERA_M: f64 = 6.0;

/// Id de entidade no contrato.
pub fn entity_id(id: u64) -> String {
    format!("0x{id:016x}")
}

fn number(v: f64) -> Value {
    Value {
        kind: Some(Kind::DoubleValue(v)),
    }
}

fn integer(v: u32) -> Value {
    Value {
        kind: Some(Kind::IntValue(v.into())),
    }
}

fn map<const N: usize>(items: [(&str, Value); N]) -> Value {
    let values = items.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
    Value {
        kind: Some(Kind::MapValue(ValueMap { fields: values })),
    }
}

fn vec3(v: [f64; 3]) -> Vec3 {
    Vec3 {
        x: v[0],
        y: v[1],
        z: v[2],
    }
}

fn rotation(a: Angles) -> Rotation {
    Rotation {
        yaw: a.yaw as f32,
        pitch: a.pitch as f32,
        roll: a.roll as f32,
    }
}

fn base(e: &Entity, tags: &[&str]) -> EntityState {
    let mut extra = HashMap::new();
    if e.record != 0 {
        extra.insert("record".to_string(), string_value(&record_text(e.record)));
    }
    if e.health.is_none() {
        extra.insert(
            "health_known".to_string(),
            Value {
                kind: Some(Kind::BoolValue(false)),
            },
        );
    }
    EntityState {
        r#ref: Some(EntityRef {
            game: GAME_ID.into(),
            session: String::new(),
            id: entity_id(e.id),
        }),
        r#type: e.class.clone(),
        position: Some(vec3(e.position)),
        rotation: Some(rotation(e.rotation.angles())),
        health: e.health.map_or(0.0, |h| h.current),
        max_health: e.health.map_or(0.0, |h| h.max),
        alive: e.health.is_none_or(|h| h.current > 0.0),
        tags: tags.iter().map(|t| (*t).to_string()).collect(),
        extra,
        ..EntityState::default()
    }
}

pub fn npc(e: &Entity) -> EntityState {
    base(e, &["npc"])
}

pub fn player(p: &Player) -> EntityState {
    let mut s = base(&p.entity, &["player", "local"]);
    if s.name.is_empty() {
        s.name = "V".into(); // o jogo não dá nome ao próprio jogador
    }
    if let Some(c) = p.camera {
        let angles = c.rotation.angles();
        // Para onde o jogador olha é a câmera dele; o corpo só guarda o giro.
        if distance(c.position, p.entity.position) < OWN_CAMERA_M {
            s.rotation = Some(rotation(angles));
        }
        s.extra.insert(
            "camera".into(),
            map([
                (
                    "position",
                    Value {
                        kind: Some(Kind::Vec3Value(vec3(c.position))),
                    },
                ),
                ("yaw", number(angles.yaw)),
                ("pitch", number(angles.pitch)),
                ("roll", number(angles.roll)),
                ("fov", number(c.fov.into())),
            ]),
        );
    }
    if let Some(w) = &p.weapon {
        s.extra.insert(
            "weapon".into(),
            map([
                ("record", string_value(&record_text(w.record))),
                ("class", string_value(&w.class)),
            ]),
        );
    }
    if let Some(slots) = &p.equipment {
        let values = slots
            .iter()
            .map(|(n, s)| {
                (
                    n.clone(),
                    map([("total", integer(s.total)), ("used", integer(s.used))]),
                )
            })
            .collect();
        s.extra.insert(
            "equipment".into(),
            Value {
                kind: Some(Kind::MapValue(ValueMap { fields: values })),
            },
        );
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Health;
    use crate::space::Quat;

    fn entity(id: u64, x: f64) -> Entity {
        Entity {
            id,
            addr: 0x10000,
            instance: 1,
            class: "NPCPuppet".into(),
            is_npc: true,
            position: [x, 2.0, 3.0],
            rotation: Quat([0.0, 0.0, 0.0, 1.0]),
            health: Some(Health {
                current: 50.0,
                max: 100.0,
            }),
            record: 0x12_3456_789A,
        }
    }

    #[test]
    fn only_changes_are_sent() {
        let mut t = Tracker::default();
        let full = t
            .diff(vec![npc(&entity(1, 0.0)), npc(&entity(2, 0.0))], true)
            .unwrap();
        assert!(full.full && full.entities.len() == 2);
        assert!(
            t.diff(vec![npc(&entity(1, 0.001)), npc(&entity(2, 0.0))], false)
                .is_none()
        );

        let d = t.diff(vec![npc(&entity(1, 1.0))], false).unwrap();
        assert_eq!(d.entities.len(), 1);
        assert_eq!(d.removed, [entity_id(2)]);
        assert!(!d.full);
    }

    #[test]
    fn slow_movement_adds_up() {
        let mut t = Tracker::default();
        t.diff(vec![npc(&entity(1, 0.0))], true);
        let sent = (1..=10)
            .filter(|i| {
                t.diff(vec![npc(&entity(1, f64::from(*i) * 0.004))], false)
                    .is_some()
            })
            .count();
        assert_eq!(sent, 3); // compara com o último enviado, não com a leitura anterior
    }

    #[test]
    fn unknown_health_is_marked_and_not_dead() {
        let s = npc(&Entity {
            health: None,
            ..entity(1, 0.0)
        });
        assert!(s.alive);
        assert_eq!(s.extra["health_known"].kind, Some(Kind::BoolValue(false)));
        let dead = npc(&Entity {
            health: Some(Health {
                current: 0.0,
                max: 100.0,
            }),
            ..entity(1, 0.0)
        });
        assert!(!dead.alive);
        assert_eq!(dead.extra["record"], string_value("0x123456789a"));
    }
}

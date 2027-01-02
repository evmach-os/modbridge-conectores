//! # mb-darksouls3-coop
//!
//! O que o co-op tem só no Dark Souls III. O resto é do [`mb_coop`], comum a todos os jogos.

use std::collections::HashMap;

use mb_shim::v1::{Value, value::Kind};

pub use mb_coop::{
    Act, Aims, Coop, Deed, Deeds, Engine, Fighter, Fights, Gaze, Grab, Hunter, Line, Look, Make,
    Mark, Nest, Now, Out, Pose, Rival, Rules, Someone, Summoned, To, Told, Topic, View, Way,
    Weights, Write, entity_id, nearest, offered,
};

pub const GAME_ID: &str = "darksouls3";

/// O mais rápido que alguém se move: uma queda.
const MAX_SPEED: f64 = 60.0;

/// O que este jogo diz de cada capacidade do co-op (`respawn`: quem morre espera a sala). A DLL e o jogo falso dos testes usam esta mesma lista.
pub fn about(capability: &str, respawn: bool) -> HashMap<String, Value> {
    let value = |kind| Value { kind: Some(kind) };
    let all: &[(&str, Kind)] = match capability {
        // Quem entra recebe o mundo de quem hospeda.
        "coop.progress" => &[("host_base", Kind::BoolValue(true))],
        // Quem ajuda a pessoa é um só na sala: o de quem hospeda.
        "coop.puppet" => &[("allies", Kind::BoolValue(true))],
        "coop.pose" => &[("max_speed_mps", Kind::DoubleValue(MAX_SPEED))],
        // As almas são da sala, mas não há escolha: todos que lutaram recebem. O jogo já as daria a cada um, e "só quem derrotou" tiraria.
        "coop.combat" => &[
            ("loot_remove", Kind::BoolValue(false)),
            ("experience", Kind::BoolValue(false)),
            ("guest_quest_items", Kind::BoolValue(false)),
            ("respawn", Kind::BoolValue(respawn)),
            ("whole_map", Kind::BoolValue(true)),
            // A jornada (NG+) de quem hospeda. A vida com mais gente é a que o jogo já tem para cada inimigo, e por isso não há o que escolher.
            ("difficulty", Kind::BoolValue(true)),
        ],
        _ => &[],
    };
    all.iter()
        .map(|(name, kind)| ((*name).into(), value(kind.clone())))
        .collect()
}

/// As marcas da história dos personagens: quatro algarismos, a mil e poucos.
fn is_tale(id: u32) -> bool {
    (1000..2000).contains(&id)
}

/// O que um mapa guarda sem ser porta (alavancas, paredes falsas): 1, o mapa (três) e o milhar zero. Ao gravar, a DLL só mexe nas que conhece.
fn is_of_map(id: u32) -> bool {
    let area = id / 100_000 % 100;
    id / 10_000_000 == 1 && (30..90).contains(&area) && (id / 1000).is_multiple_of(10)
}

/// As portas de cada mapa têm um número de oito algarismos: 6, o mapa (três) e o milhar zero. Só elas valem sem estar na lista.
fn is_door(id: u32) -> bool {
    let area = id / 100_000 % 100;
    id / 10_000_000 == 6 && (30..90).contains(&area) && (id / 1000).is_multiple_of(10)
}

pub fn coop() -> Coop {
    Coop::new(Rules {
        game: GAME_ID,
        saves: "*.sl2",
        unlisted: |id| is_door(id) || is_tale(id) || is_of_map(id),
        guided: false,
        mirrored: true,
        // A DLL mantém acordado quem está a até 40 m do corpo de um amigo (`awake.rs`).
        around: 35.0,
        fastest: 0.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_doors_are_taken_without_being_listed() {
        assert!(is_door(63_100_251));
        assert!(!is_door(63_105_251));
        assert!(!is_door(13_000_800));
    }
}

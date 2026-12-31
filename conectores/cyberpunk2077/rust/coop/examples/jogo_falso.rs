//! Um Cyberpunk de mentira para testar o co-op sem o jogo: `jogo_falso 127.0.0.1:PORTA NOME X`.
//!
//! Pela entrada, uma ordem por linha: `anda X`, `vai X Y Z SEGUNDOS`, `vira GRAUS`, `poe ID X Y Z`, `maos` (liga ou desliga o
//! VR), `golpe ID VIDA`, `abre` (aperta interagir), `mao X Y Z` (fecha a mão do VR ali) e `ver`, que escreve o mundo numa linha de JSON. O fim da entrada fecha o jogo.

#[path = "../tests/falso/mod.rs"]
mod falso;

use std::io::BufRead;
use std::time::Duration;

use falso::{Chest, Game, Npc};
use mb_cyberpunk_coop::loot::{Item, money};

/// O inimigo comum e o de missão, iguais nos dois saves.
const THUG: u64 = 0x20;
const TARGET: u64 = 0x21;
/// Um baú comum e um de missão, também nos dois saves.
const CHEST: u64 = 0x40;
const QUEST_CHEST: u64 = 0x41;
/// Itens que existem no jogo: `Items.FirstAidWhiffV0` e `Items.Preset_Nue_Default`.
const MEDICINE: u64 = 0x15_19db_b192;
const PISTOL: u64 = 0x18_3366_929f;

fn chest(x: f64, quest: bool) -> Chest {
    Chest {
        at: [x, -1.0, 0.0],
        quest,
        loot: vec![Item {
            record: MEDICINE,
            name: "Remédio".into(),
            count: 2,
            quest: false,
        }],
        ..Chest::default()
    }
}

fn enemy(x: f64, quest: bool) -> Npc {
    let item = |record, name: &str, count, quest| Item {
        record,
        name: name.into(),
        count,
        quest,
    };
    Npc {
        at: [x, 1.0, 0.0],
        health: 100.0,
        max: 100.0,
        hostile: true,
        quest,
        // Um membro de gangue que existe no jogo.
        record: "0x2eb5d1ff27".into(),
        loot: vec![
            item(money(), "Eurodólares", 50, false),
            item(PISTOL, "Pistola", 1, false),
            item(0x05_0000_0002, "Chip da missão", 1, true),
        ],
        ..Npc::default()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, address, name, x] = &args[..] else {
        eprintln!("uso: jogo_falso 127.0.0.1:PORTA NOME X");
        std::process::exit(2);
    };
    assert!(address.starts_with("127.0.0.1:"), "só neste computador");
    let at = [x.parse().expect("X"), 0.0, 0.0];
    let npcs = vec![(THUG, enemy(3.0, false)), (TARGET, enemy(6.0, true))];
    let game = Game::open(address.clone(), name, at, npcs);
    game.fake.world().chests = [
        (CHEST, chest(20.0, false)),
        (QUEST_CHEST, chest(30.0, true)),
    ]
    .into();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |i: usize| {
            words
                .get(i)
                .and_then(|w| w.parse::<f64>().ok())
                .unwrap_or(0.0)
        };
        match words.first().copied() {
            Some("anda") => game.fake.world().me().at[0] = number(1),
            Some("vai") => {
                let from = game.fake.world().me().at;
                let steps = (number(4) * 30.0).max(1.0);
                for i in 1..=steps as u32 {
                    let t = f64::from(i) / steps;
                    let at = std::array::from_fn(|k| from[k] + (number(k + 1) - from[k]) * t);
                    game.fake.world().me().at = at;
                    std::thread::sleep(Duration::from_millis(33));
                }
            }
            Some("poe") => {
                let at = std::array::from_fn(|k| number(k + 2));
                if let Some(n) = game.fake.world().npcs.get_mut(&(number(1) as u64)) {
                    n.at = at;
                }
            }
            // `tropa QUANTOS X Y Z`: mais inimigos, em fila.
            Some("tropa") => {
                let mut world = game.fake.world();
                for i in 0..number(1) as u64 {
                    let mut one = enemy(0.0, false);
                    one.at = [number(2) + i as f64, number(3), number(4)];
                    world.npcs.insert(0x60 + i, one);
                }
            }
            Some("vira") => game.fake.world().me().yaw = number(1) as f32,
            Some("maos") => {
                let mut world = game.fake.world();
                world.hands = !world.hands;
            }
            Some("golpe") => game.fake.world().strike(number(1) as u64, number(2)),
            Some("abre") => {
                game.fake.world().pressed.button = true;
                std::thread::sleep(Duration::from_millis(80));
                game.fake.world().pressed.button = false;
            }
            Some("mao") => {
                let at = std::array::from_fn(|k| number(k + 1));
                game.fake.world().pressed.hands[1] = Some(at);
                std::thread::sleep(Duration::from_millis(80));
                game.fake.world().pressed.hands[1] = None;
            }
            Some("ver") => println!("{}", json(&game)),
            _ => {}
        }
    }
}

fn json(game: &Game) -> String {
    let world = game.fake.world();
    let npcs = world.npcs.iter().map(|(id, n)| {
        let loot = n.loot.iter().map(|i| format!("\"{}\":{}", i.name, i.count));
        format!(
            "{{\"id\":{id},\"name\":\"{}\",\"x\":{},\"health\":{},\"ours\":{},\"immortal\":{},\"closed\":{},\"mine\":{},\"loot\":{{{}}}}}",
            n.name, n.at[0], n.health, n.ours, n.immortal, n.closed, n.mine,
            loot.collect::<Vec<_>>().join(",")
        )
    });
    let chests = world.chests.iter().map(|(id, c)| {
        let left: i32 = c.loot.iter().map(|i| i.count).sum();
        format!("\"{id}\":{{\"closed\":{},\"left\":{left}}}", c.closed)
    });
    let notices = world.notices.iter().map(|n| format!("{n:?}"));
    let marks = world.marks.values().map(|n| format!("{n:?}"));
    let bag = world.bag.iter().map(|(id, n)| format!("\"{id}\":{n}"));
    format!(
        "{{\"chests\":{{{}}},\"notices\":[{}],\"marks\":[{}],\"npcs\":[{}],\"bag\":{{{}}},\"money\":{}}}",
        chests.collect::<Vec<_>>().join(","),
        notices.collect::<Vec<_>>().join(","),
        marks.collect::<Vec<_>>().join(","),
        npcs.collect::<Vec<_>>().join(","),
        bag.collect::<Vec<_>>().join(","),
        world.bag.get(&money()).copied().unwrap_or(0)
    )
}

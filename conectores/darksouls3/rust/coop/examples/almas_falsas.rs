//! Um Dark Souls III de mentira para testar o co-op sem o jogo: `almas_falsas 127.0.0.1:PORTA NOME X`.
//!
//! Pela entrada, uma ordem por linha: `anda X`, `vai X Y Z SEGUNDOS`, `poe ID X Y Z [GIRO]`, `mapa NOME`, `carrega 0|1`, `golpe ID VIDA`, `marca ID` (a pessoa fez aquilo
//! no mundo dela), `pega ID` (um item), `volta` (carregou um save anterior: nada foi feito) e `ver`, que escreve o mundo numa linha de JSON. O fim da
//! entrada fecha o jogo.
//!
//! Para ficar igual a um jogo de verdade do outro lado: `inimigo ID X Y Z VIDA FICHA [NOME]`, `conhece ID 0|1 NOME` (uma marca; 1 = chefe ou fogueira),
//! `vida ID QUANTO`, `filme ARQUIVO [DE=PARA ...]` (os inimigos repetem uma luta gravada no jogo de verdade, `falso::Shot`; com pares, só esses;
//! `-` para), `cura 0|1` (quem repete a luta se cura, para ela durar), `grava ARQUIVO` (a cada passo, `UNIX_MS ID X Y Z GIRO GOLPE VIDA` de quem está na luta e dela; `-` para), `item ID`, `elevador ID 0|1` (de que lado está), `descansa LUGAR` (ou `-`, levantou), `veste ARQUIVO` (o corpo dela) e `pede O QUE` (vazio = solta), `faz-isto NÚMERO` (agachada, mirando: o número é do jogo), e `anota ARQUIVO` (o que cada um pede ao
//! corpo, como chegou aqui) e `ouve ARQUIVO` (o que a rede trouxe de cada inimigo).

#[path = "../tests/falso/mod.rs"]
mod falso;

use mb_coop::{Ally, AllyOrder, AllyState};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use falso::{Fake, Game, Shot, start};
use mb_darksouls3_coop::{Act, Nest};

/// As mesmas da DLL.
const CAPABILITIES: [&str; 8] = [
    "player.query",
    "player.chat",
    "npc.query",
    "world.query",
    "coop.pose",
    "coop.puppet",
    "coop.combat",
    "coop.progress",
];

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, address, name, x] = &args[..] else {
        eprintln!("uso: almas_falsas 127.0.0.1:PORTA NOME X");
        std::process::exit(2);
    };
    assert!(address.starts_with("127.0.0.1:"), "só neste computador");
    let game = Game::open(
        address.clone(),
        &CAPABILITIES,
        start(name, x.parse().expect("X")),
    );
    // Um chefe a mais, para quem já derrotou o primeiro no save de teste.
    let boss = (true, "Vordt do Vale Boreal".to_string(), false);
    game.fake.world().marks.insert(13_000_800, boss);
    // E um inimigo longe de tudo, para o teste com o jogo de verdade.
    let mut far = game.fake.world().people[&falso::HOLLOW].clone();
    far.at[0] = 500.0;
    game.fake.world().people.insert(0x1004_002E, far);
    let mut taking = Arc::new(AtomicBool::new(false));
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |i: usize| words.get(i).and_then(|w| w.parse::<f32>().ok());
        let whole = |i: usize| words.get(i).and_then(|w| w.parse::<u32>().ok());
        let mut w = game.fake.world();
        match words.first().copied() {
            Some("anda") => w.me().at[0] = number(1).unwrap_or(0.0),
            Some("vai") => {
                let from = w.me().at;
                drop(w);
                let steps = (number(4).unwrap_or(1.0) * 60.0).max(1.0);
                for i in 1..=steps as u32 {
                    let t = i as f32 / steps;
                    let to = |k: usize| number(k + 1).unwrap_or(from[k]);
                    let at = std::array::from_fn(|k| from[k] + (to(k) - from[k]) * t);
                    game.fake.world().me().at = at;
                    std::thread::sleep(Duration::from_millis(16));
                }
            }
            Some("poe") => {
                let at = std::array::from_fn(|k| number(k + 2).unwrap_or(0.0));
                let who = whole(1).and_then(|id| w.people.get_mut(&id));
                if let Some(p) = who {
                    p.at = at;
                    p.yaw = number(5).unwrap_or(p.yaw);
                }
            }
            Some("mapa") => w.place = words.get(1).copied().unwrap_or_default().into(),
            Some("carrega") => w.loading = whole(1) == Some(1),
            Some("golpe") => w.strike(whole(1).unwrap_or(0), number(2).unwrap_or(0.0) as i32),
            Some("ataca") => {
                w.me().striking = true;
                drop(w);
                // `ataca 60`: um golpe curto, para uma rajada em várias linhas.
                let short = whole(1).map(u64::from);
                std::thread::sleep(Duration::from_millis(short.unwrap_or(500)));
                game.fake.world().me().striking = false;
                std::thread::sleep(Duration::from_millis(short.unwrap_or(0)));
            }
            Some("marca") => {
                let mark = whole(1).and_then(|id| w.marks.get_mut(&id));
                match mark {
                    Some(mark) => mark.2 = true,
                    None => eprintln!(
                        "não conheço a marca {:?}: mande `conhece` antes",
                        words.get(1)
                    ),
                }
            }
            // `chega CENA`: ela está numa cena que espera a sala; `tem CENA`: o jogo dela tem essa cena, e ela ainda não a viu.
            Some(how @ ("chega" | "tem")) => {
                if let Some(key) = words.get(1) {
                    w.scenes.insert((*key).into(), (false, how == "chega"));
                }
            }
            Some("pega") => {
                let item = whole(1).and_then(|id| w.items.get_mut(&id));
                if let Some(item) = item.filter(|i| !i.0) {
                    *item = (true, item.1 + 1);
                }
            }
            Some("inimigo") => {
                let id = whole(1).unwrap_or(0);
                let health = number(5).unwrap_or(1.0) as i32;
                let enemy = falso::Person {
                    at: std::array::from_fn(|k| number(k + 2).unwrap_or(0.0)),
                    health: [health; 2],
                    record: words.get(6).copied().unwrap_or_default().into(),
                    name: words.get(7).copied().unwrap_or("Vazio").into(),
                    ..w.people[&falso::HOLLOW].clone()
                };
                w.people.insert(id, enemy);
            }
            // `lugares 40502 40510 ...` e `chegando ...`: as áreas carregadas, num jogo que as conta. `some ID`: ele saiu do mundo.
            // `derrotou ID`: não nasce mais.
            Some("lugares") => w.open = words[1..].iter().map(|p| (*p).into()).collect(),
            Some("chegando") => w.coming = words[1..].iter().map(|p| (*p).into()).collect(),
            Some("some") => {
                w.people.remove(&whole(1).unwrap_or(0));
            }
            Some("derrotou") => {
                w.beaten.insert(whole(1).unwrap_or(0));
            }
            // `ficha ID X Y Z GIRO LUGAR TEXTO`: como a ficha dele estava quando o jogo o autorizou. `cena-desligada ID 0|1`: ainda não nasce.
            // `outro-save`: carregou um em que ninguém foi derrotado.
            Some("ficha") => {
                let birth = Nest {
                    at: std::array::from_fn(|k| number(k + 2).unwrap_or(0.0)),
                    yaw: number(5).unwrap_or(0.0),
                    place: words.get(6).copied().unwrap_or_default().into(),
                    sheet: words.get(7).copied().unwrap_or_default().into(),
                };
                w.births.insert(whole(1).unwrap_or(0), birth);
            }
            Some("cena-desligada") => {
                let id = whole(1).unwrap_or(0);
                _ = if whole(2) == Some(1) {
                    w.off.insert(id)
                } else {
                    w.off.remove(&id)
                };
            }
            // `aliada ID ESTADO ORDEM X Y Z VIDA [INIMIGO|-] [VEÍCULO]`: quem o jogo dela protege está assim (`following`, `waiting`, `hidden`, `carried`,
            // `down`, `dead`), com a ordem `near` ou `away`; INIMIGO o leva, ou está sentado no VEÍCULO.
            Some("aliada") => {
                let id = whole(1).unwrap_or(0);
                let state = match words.get(2).copied().unwrap_or_default() {
                    "waiting" => AllyState::Waiting,
                    "hidden" => AllyState::Hidden,
                    "carried" => AllyState::Carried,
                    "down" => AllyState::Down,
                    "dead" => AllyState::Dead,
                    _ => AllyState::Following,
                };
                let order = match words.get(3).copied() {
                    Some("near") => Some(AllyOrder::Near),
                    Some("away") => Some(AllyOrder::Away),
                    _ => None,
                };
                let health = number(7).unwrap_or(1.0) as i32;
                let who = w.people.entry(id).or_default();
                who.at = std::array::from_fn(|k| number(k + 4).unwrap_or(0.0));
                who.health = [health, health.max(who.health[1])];
                let (captor, aboard) = (whole(8), whole(9));
                w.allies.insert(
                    id,
                    Ally {
                        id,
                        state,
                        order,
                        captor,
                        aboard,
                    },
                );
            }
            Some("outro-save") => w.beaten.clear(),
            Some("vida") => {
                let who = whole(1).and_then(|id| w.people.get_mut(&id));
                if let Some(p) = who {
                    p.health[0] = number(2).unwrap_or(0.0) as i32;
                }
            }
            Some("filme") => {
                let text = words.get(1).filter(|p| **p != "-");
                let text = text.and_then(|p| std::fs::read_to_string(p).ok());
                let pair = |p: &&str| {
                    let (from, to) = p.split_once('=')?;
                    Some((from.parse().ok()?, to.parse().ok()?))
                };
                let pairs: Vec<(u32, u32)> = words.iter().skip(2).filter_map(pair).collect();
                let mut films: HashMap<u32, Vec<Shot>> = HashMap::new();
                for (id, shot) in text.iter().flat_map(|t| t.lines()).filter_map(Shot::read) {
                    films.entry(id).or_default().push(shot);
                }
                let now = Instant::now();
                match (text, pairs.is_empty()) {
                    (None, _) => w.films.clear(),
                    (_, true) => {
                        w.films = films.into_iter().map(|(id, f)| (id, (f, now))).collect();
                    }
                    (_, false) => {
                        for (from, to) in pairs {
                            let film = films.get(&from).cloned().unwrap_or_default();
                            w.films.insert(to, (film, now));
                        }
                    }
                }
            }
            Some("cura") => w.heals = whole(1) == Some(1),
            Some("grava") => {
                taking.store(false, Relaxed);
                if let Some(path) = words.get(1).filter(|p| **p != "-") {
                    taking = Arc::new(AtomicBool::new(true));
                    record(path, game.fake.clone(), taking.clone());
                }
            }
            Some("conhece") => {
                let name = words.get(3..).unwrap_or_default().join(" ");
                let mark = (whole(2) == Some(1), name, false);
                w.marks.insert(whole(1).unwrap_or(0), mark);
            }
            // faz ID parede|morte|cela|alavanca|escada|ponte|porta [lugar ou nome]: antes de `conhece`
            Some("faz") => {
                let act = match words.get(2).copied().unwrap_or_default() {
                    "parede" => Act::Wall,
                    "morte" => Act::Death,
                    "cela" => Act::Cell,
                    "alavanca" => Act::Lever,
                    "escada" => Act::Ladder,
                    "ponte" => Act::Bridge,
                    _ => Act::Door,
                };
                let detail = words.get(3..).unwrap_or_default().join(" ");
                w.acts.insert(whole(1).unwrap_or(0), (act, detail));
            }
            Some("elevador") => {
                w.lifts.insert(whole(1).unwrap_or(0), whole(2) == Some(1));
            }
            Some("item") => {
                w.items.entry(whole(1).unwrap_or(0)).or_default();
            }
            Some("descansa") => {
                let place = words.get(1).filter(|p| **p != "-");
                w.resting = place.map(|p| (*p).into());
            }
            Some("veste") => {
                let body = words.get(1).and_then(|p| std::fs::read_to_string(p).ok());
                w.worn = body.map(|b| b.trim().into());
            }
            // Veste o corpo que chegou do amigo: assim se vê no jogo de verdade o que a sala entregou aqui.
            Some("espelha") => {
                let body = w.people.values().find(|p| p.friend && !p.body.is_empty());
                w.worn = body.map(|p| p.body.clone());
            }
            Some("mao") => w.me().hand = words.get(1).copied().unwrap_or_default().into(),
            Some("faz-isto") => w.me().flags = number(1).unwrap_or(0.0) as u32,
            Some("pede") => w.me().asks = words[1..].join(" "),
            // O golpe em que esta pessoa está presa: `cena grab NÚMERO TIPO 0`; sem nada, ela se soltou.
            Some("cena") => w.me().scene = words[1..].join(" "),
            Some("volta") => w.marks.values_mut().for_each(|m| m.2 = false),
            // O que cada um pede ao corpo, como chegou aqui.
            Some("anota") => {
                let all = w.people.iter().map(|(id, p)| format!("{id} {}\n", p.asks));
                let mut all: String = all.collect();
                // `morte HORA_UNIX_MS ID true` = estava viva; `false` = aviso repetido.
                for (ms, id, fell) in &w.deaths {
                    all += &format!("morte {ms} {id} {fell}\n");
                }
                // `nasceu ID X Y Z GIRO LUGAR TEXTO`: como a ficha chegou.
                for (id, b) in &w.births {
                    let [x, y, z] = b.at;
                    all += &format!(
                        "nasceu {id} {x:.2} {y:.2} {z:.2} {:.0} {} {}\n",
                        b.yaw, b.place, b.sheet
                    );
                }
                // `aliada ID ESTADO ORDEM INIMIGO | DITO`: como está no jogo dela, e como quem hospeda diz que está.
                for (id, a) in &w.allies {
                    let told = w.attended.get(id).map_or("-", |s| s.name());
                    let order = a.order.map_or("-", AllyOrder::name);
                    all += &format!(
                        "aliada {id} {} {order} {:?} | {told}\n",
                        a.state.name(),
                        a.captor
                    );
                }
                // `esta ID X Y Z VIDA CHEIA`: cada inimigo, agora.
                for (id, p) in w.people.iter().filter(|(_, p)| p.hostile) {
                    let ([x, y, z], [life, most]) = (p.at, p.health);
                    all += &format!("esta {id} {x:.2} {y:.2} {z:.2} {life} {most}\n");
                }
                if let Some(Err(why)) = words.get(1).map(|path| std::fs::write(path, all)) {
                    eprintln!("não anotei: {why}");
                }
            }
            // O que a rede trouxe de cada inimigo, como veio.
            Some("ouve") => {
                let all: Vec<_> = w.heard.iter().map(String::as_str).collect();
                if let Some(Err(why)) = (words.get(1)).map(|p| std::fs::write(p, all.join("\n"))) {
                    eprintln!("não anotei: {why}");
                }
            }
            Some("ver") => println!("{}", json(&w)),
            _ => {}
        }
    }
}

/// Escreve, até `on` desligar, o que se passa na luta, na hora deste computador: o medidor do jogo de verdade usa a mesma.
fn record(path: &str, fake: Fake, on: Arc<AtomicBool>) {
    let Ok(file) = std::fs::File::create(path) else {
        return eprintln!("não criei {path}");
    };
    std::thread::spawn(move || {
        let mut file = std::io::BufWriter::new(file);
        while on.load(Relaxed) {
            let ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            let mut lines = String::new();
            {
                let w = fake.world();
                for (id, p) in &w.people {
                    if *id == falso::ME || w.films.contains_key(id) {
                        let ([x, y, z], blow) =
                            (p.at, if p.striking { p.blow.as_str() } else { "0" });
                        lines += &format!(
                            "{ms} {id} {x:.3} {y:.3} {z:.3} {:.1} {blow} {}\n",
                            p.yaw, p.health[0]
                        );
                    }
                }
            }
            let done = file.write_all(lines.as_bytes());
            if done.and_then(|()| file.flush()).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
}

fn json(w: &falso::World) -> String {
    let people = w.people.iter().map(|(id, p)| {
        format!(
            "{{\"id\":{id},\"name\":{:?},\"x\":{},\"health\":{},\"friend\":{},\"made\":{},\"z\":{},\"strikes\":{},\"vr\":{:?}}}",
            p.name, p.at[0], p.health[0], p.friend, p.made, p.at[2], p.strikes, p.vr
        )
    });
    let marks = w.marks.iter().filter(|(_, m)| m.2).map(|(id, _)| id);
    let far = w.far.iter().filter(|(_, on)| **on).map(|(id, _)| id);
    let marks = marks.chain(far).map(u32::to_string);
    // Um número por entrega: repetido = o jogo deu duas vezes.
    let items = w.items.iter();
    let items = items.flat_map(|(id, i)| vec![id.to_string(); i.1 as usize]);
    let up = w.lifts.iter().filter(|(_, on)| **on);
    let up = up.map(|(id, _)| id.to_string());
    let said = w.said.iter().map(|t| format!("{t:?}"));
    format!(
        "{{\"people\":[{}],\"marks\":[{}],\"said\":[{}],\"souls\":{},\"items\":[{}],\"up\":[{}],\"scenes\":{:?},\"hidden\":{:?},\"summoned\":{:?},\"births\":[{}]}}",
        people.collect::<Vec<_>>().join(","),
        marks.collect::<Vec<_>>().join(","),
        said.collect::<Vec<_>>().join(","),
        w.souls,
        items.collect::<Vec<_>>().join(","),
        up.collect::<Vec<_>>().join(","),
        w.scenes
            .iter()
            .map(|(key, s)| format!("{key} {} {}", s.0, s.1))
            .collect::<Vec<_>>(),
        w.hidden.iter().collect::<Vec<_>>(),
        w.summoned,
        w.births
            .iter()
            .map(|(id, b)| format!(
                "{:?}",
                format!("{id} {:?} {} {} {}", b.at, b.yaw, b.place, b.sheet)
            ))
            .collect::<Vec<_>>()
            .join(",")
    )
}

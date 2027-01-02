//! A conversa com o ModBridge: publica quem está no mundo, conta o que aconteceu e faz o que os scripts pedem.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mb_darksouls3_coop::{Fights, about, coop};
use mb_loader::choices;
use mb_loader::memory::ProcessMemory;
use mb_shim::link::{Identity, Link, STATE_CONNECTED, string_value};
use mb_shim::reading::{self, Tracker};
use mb_shim::v1::{Capability, Event, Side, Value, ValueList, command::Op, value::Kind};
use mb_shim::{config, log};

use crate::friends::{self, Friends};
use crate::orders::Orders;
use crate::story::{Sources, Story};
use crate::world::{self, Being, GAME_ID};
use crate::{
    beaten, draws, fallen, gifts::Gifts, objects, pad, params, parts, screen, souls, spent,
    victory, won,
};

const TICK: Duration = Duration::from_millis(50);
/// Com amigos, as poses saem a cada 30 ms, e os corpos andam lisos.
const QUICK: Duration = Duration::from_millis(12);
/// Chefes, fogueiras e lugares mudam devagar.
const SLOW: Duration = Duration::from_millis(500);
/// De quanto em quanto tempo olha se a pessoa mudou uma escolha na tela Jogar.
const CHOICES: Duration = Duration::from_secs(2);
/// Sentar numa fogueira, ficar e levantar. Só [`world::Being::shown`] mostra isto.
const RESTING: std::ops::Range<i32> = 68_000..69_000;

pub fn sits(me: &world::Being) -> bool {
    me.player && (RESTING.contains(&me.shown) || RESTING.contains(&me.doing))
}

/// O que esta DLL faz. A mesma lista do adaptador no bridge.
const NAMES: [&str; 26] = [
    "player.query",
    "player.inventory",
    "player.equip",
    "player.movement",
    "player.look",
    "player.jump",
    "player.attack",
    "player.use_item",
    "player.teleport",
    "player.chat",
    "npc.query",
    "npc.move_to",
    "npc.follow",
    "npc.attack",
    "npc.look_at",
    "npc.animation",
    "npc.say",
    "world.query",
    "entity.parameters",
    "events.entity",
    "events.quest",
    "events.location",
    "coop.pose",
    "coop.puppet",
    "coop.combat",
    "coop.progress",
];

fn capabilities() -> Vec<Capability> {
    let writable = ["health", "focus", "souls"].map(string_value).to_vec();
    let list = Value {
        kind: Some(Kind::ListValue(ValueList { values: writable })),
    };
    let params = |name: &str| match name {
        "player.query" | "npc.query" => HashMap::from([("up_axis".into(), string_value("y"))]),
        "player.look" => HashMap::from([(
            "convention".into(),
            string_value("yaw 0 = +z, 90 = -x; pitch positivo = para baixo; vira a câmera"),
        )]),
        "npc.move_to" | "npc.follow" => HashMap::from([("path".into(), string_value("straight"))]),
        "npc.animation" => HashMap::from([("names".into(), string_value("number"))]),
        "entity.parameters" => HashMap::from([("writable".into(), list.clone())]),
        _ => about(name, fallen::ready()),
    };
    NAMES
        .iter()
        .map(|name| Capability {
            name: (*name).into(),
            version: 1,
            params: params(name),
        })
        .collect()
}

fn unix_us() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_micros() as i64)
}

pub fn start(dir: &Path, version: &'static str) -> Result<(), String> {
    let settings = config::resolve(
        &config::CreateConfig {
            game: GAME_ID.into(),
            game_version: String::new(),
            shim_version: String::new(),
            instance_id: String::new(),
            side: None,
            address: None,
            config_path: Some(dir.join("modbridge.toml"))
                .filter(|p| p.is_file())
                .map(|p| p.display().to_string()),
            log_path: Some(dir.join("modbridge-darksouls3.log").display().to_string()),
            capabilities: Vec::new(),
            hello_extra: HashMap::new(),
        },
        std::env::var(config::ENV_ADDRESS).ok(),
    );
    let dir = dir.to_path_buf();
    let run = move || {
        if let Err(e) = log::configure(settings.log_path.as_deref(), settings.log_level) {
            tracing::warn!("sem arquivo de log: {e}");
        }
        settings.warnings.iter().for_each(|w| tracing::warn!("{w}"));
        let id = Identity {
            game: GAME_ID.into(),
            game_version: version.into(),
            shim_version: env!("CARGO_PKG_VERSION").into(),
            instance_id: format!("{GAME_ID}-{}-{}", std::process::id(), unix_us()),
            side: Side::Both,
            process_id: std::process::id(),
        };
        let link = Link::start(
            id,
            settings.address,
            settings.enabled,
            capabilities(),
            HashMap::new(),
        );
        // Um pânico aqui não pode derrubar o jogo.
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| publish(&link, &dir))).is_err()
        {
            pad::release();
            tracing::error!("a leitura do jogo parou por um erro interno");
        }
    };
    std::thread::Builder::new()
        .name("modbridge-leitura".into())
        .spawn(run)
        .map(drop)
        .map_err(|e| format!("não criei a thread de leitura: {e}"))
}

/// Os nomes já lidos, pelo tipo do personagem. Vazio = ainda não lemos a tabela.
static PEOPLE: Mutex<Option<HashMap<u32, String>>> = Mutex::new(None);

fn people() -> Option<HashMap<u32, String>> {
    let texts = objects::get(objects::TEXTS)?;
    let all = params::people(&ProcessMemory, objects::get(objects::PARAMS)?)?;
    let mut said: HashMap<u32, Option<String>> = HashMap::new();
    let named: HashMap<_, _> = all
        .into_iter()
        .filter_map(|(kind, name)| {
            let text = said.entry(name);
            let text = text.or_insert_with(|| params::person(&ProcessMemory, texts, name));
            Some((kind, text.clone()?))
        })
        .collect();
    (!named.is_empty()).then_some(named)
}

/// Quais mapas o jogo mantém juntos na memória: vai para o log quando muda.
fn note_maps(place: &str, near: &[String]) {
    static LAST: Mutex<String> = Mutex::new(String::new());
    let now = format!("{place} + [{}]", near.join(", "));
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if *last != now {
        tracing::info!("mapas carregados: {now}");
        *last = now;
    }
}

pub fn beings() -> Vec<Being> {
    let world = objects::get(objects::WORLD);
    let mut all = world.map_or_else(Vec::new, |w| world::read(&ProcessMemory, w));
    if !all.is_empty() {
        let mut known = PEOPLE.lock().unwrap_or_else(PoisonError::into_inner);
        if known.is_none() {
            *known = people();
        }
        for b in all.iter_mut().filter(|b| !b.player) {
            let name = known.as_ref().and_then(|k| k.get(&b.kind));
            b.name = name.cloned().unwrap_or_default();
            // Dizer quanto ele vale é deixar as almas com a sala: só se soubermos segurar as do jogo.
            if souls::ready() {
                b.worth = world::worth(&ProcessMemory, b);
            }
        }
        let place = world::place_of(&ProcessMemory, world, None).id;
        for b in all.iter_mut().filter(|b| b.player || b.place.is_empty()) {
            b.place.clone_from(&place);
        }
        let me = &mut all[0];
        me.near.retain(|w| *w != place);
        note_maps(&place, &me.near);
    }
    all
}

/// O que mudou na partida desde a última vez.
fn news(story: &mut Story, me: &Being) -> Vec<Event> {
    let m = &ProcessMemory;
    let of = |which| objects::get(which).unwrap_or_default();
    let from = Sources {
        flags: of(objects::FLAGS),
        field: of(objects::FIELD),
        params: of(objects::PARAMS),
        texts: of(objects::TEXTS),
    };
    let mut all = story.deeds(m, from);
    let who = world::state(me).r#ref;
    let resting = sits(me);
    let fire = resting.then(|| world::last_fire(m, objects::get(objects::GAME)?));
    let here = (fire.flatten())
        .and_then(|entity| story.fire(m, from.texts, entity))
        .unwrap_or_else(|| world::place_of(m, objects::get(objects::WORLD), Some(from.texts)));
    all.extend(story.moved(who.as_ref(), here));
    all
}

fn publish(link: &Link, dir: &Path) {
    let mut asked = None::<Instant>;
    let mut tracker = Tracker::default();
    let mut before = Vec::new();
    let mut orders = Orders::default();
    let mut story = Story::default();
    let (mut coop, mut friends, mut fights) = (coop(), Friends::default(), Fights::default());
    let mut aims = mb_darksouls3_coop::Aims::default();
    #[cfg(debug_assertions)]
    let mut mirror = crate::mirror::Mirror::default();
    let began = Instant::now();
    let mut looked = began;
    let (mut gifts, mut opened) = (Gifts::default(), began);
    let mut told = began;
    let (mut expected, mut fresh) = (souls::Expected::default(), true);
    let mut busy = screen::Busy::default();
    let mut ears = crate::events::Ears::default();
    let mut connected = false;
    loop {
        if spent::still() {
            std::thread::sleep(TICK);
            continue;
        }
        let time = spent::READING.start();
        let captured_us = unix_us();
        let mut beings = beings();
        friends::fight(&mut fights, &mut beings, Instant::now());
        ears.see(&mut beings, began.elapsed().as_millis() as i64);
        friends.see(&beings);
        crate::prey::see(&mut aims, &beings);
        crate::hud::see(&beings);
        crate::notice::tick(beings.first().map(|b| b.position));
        let now: Vec<_> = beings.iter().map(world::state).collect();
        let people: Vec<_> = beings.iter().map(friends::someone).collect();
        let place = beings.first().map_or("", |b| b.place.as_str());
        // Começa em 1: zero é "nunca" para quem conta o tempo da sala.
        let ms = began.elapsed().as_millis() as i64 + 1;
        let was = std::mem::replace(&mut connected, link.state() == STATE_CONNECTED);
        if was && !connected {
            orders.drop_all();
            coop.reset(&mut friends);
        }
        while let Some(frame) = link.poll_coop_poses() {
            coop.incoming(&frame, ms);
        }
        while let Some(command) = link.poll_command() {
            let result = match &command.op {
                Some(Op::Coop(r)) => coop.answer(&mut friends, &command, r, &people, ms),
                _ => orders.answer(&command, &beings, &now),
            };
            if let Some(result) = result {
                link.send_result(result);
            }
        }
        for result in orders.tick(&beings) {
            link.send_result(result);
        }
        if coop.is_sharing() && !beings.is_empty() && opened.elapsed() >= SLOW {
            opened = Instant::now();
            if let Some(all) = gifts.read() {
                let owed = coop.items(all, |id| gifts.name(id));
                gifts.give(&owed);
                gifts.open_chests();
                gifts.owed_by_bosses();
                won::complete();
            }
        }
        if !coop.is_sharing() {
            friends.alone();
        }
        if asked.is_none_or(|at| at.elapsed() >= CHOICES) {
            asked = Some(Instant::now());
            let place = choices::read(dir, "friend_life").unwrap_or_default();
            let strikes = choices::read(dir, "strikes").unwrap_or_default();
            crate::swings::only_buttons(strikes == "buttons");
            mb_d3d11::notice::place(mb_d3d11::notice::Place::named(&place));
        }
        let mates = coop.mates().into_iter();
        mb_d3d11::notice::mates(
            mates
                // No menu e enquanto a partida abre não há com quem comparar: a lista espera.
                .filter(|_| !beings.is_empty())
                .map(|m| mb_d3d11::notice::Mate {
                    name: m.name,
                    life: m.life,
                })
                .collect(),
        );
        let bodies = coop.mates_bodies().into_iter();
        mb_d3d11::notice::bodies(bodies.map(|id| id.map(u64::from)).collect());
        souls::hold(coop.is_open());
        if coop.is_open() {
            draws::start();
            parts::start();
        }
        draws::share(coop.is_open());
        if fresh
            && !beings.is_empty()
            && let Some(owed) = souls::refresh()
        {
            fresh = false;
            expected.owed(&owed);
        }
        mb_d3d11::notice::hold(busy.see(screen::is_busy(!beings.is_empty()), Instant::now()));
        let enemies = beings.iter().filter(|b| !b.player);
        let enemies = enemies.map(|b| (b.handle, b.worth, b.health[0] > 0));
        coop.earned_by_the_fallen(enemies, souls::held(), ms);
        let out = coop.tick(&mut friends, &people, place, ms);
        #[cfg(debug_assertions)]
        mirror.step(&mut coop, &mut friends, (&beings, &people), &out, ms);
        // O que só sumiu da arena daqui também foi derrotado: a vitória na tela traz as almas dele. Quem está morto só assiste, porque ela restauraria
        // a vida, e recebe só as almas, como quem estava longe.
        let gone = beaten::unpaid();
        if beings.first().is_some_and(|me| me.health[0] > 0) {
            gone.iter().for_each(|mark| victory::show(*mark));
        }
        expected.add(&out.raised, Instant::now());
        souls::give(expected.due(&gone, place, Instant::now()), out.rewards);
        out.results.into_iter().for_each(|r| link.send_result(r));
        out.events.into_iter().for_each(|e| link.emit_event(e));
        if let Some(frame) = out.poses {
            link.send_coop_poses(frame);
            spent::sent();
        }
        match beings.first() {
            None => {
                story.leave();
                gifts.leave();
                fresh = true;
            }
            Some(me) if looked.elapsed() >= SLOW => {
                looked = Instant::now();
                for event in news(&mut story, me) {
                    link.emit_event(event);
                }
            }
            Some(_) => {}
        }
        if connected && told.elapsed() >= TICK {
            told = Instant::now();
            // Entrar numa partida não é "apareceu todo mundo", nem sair é "sumiu todo mundo".
            if !before.is_empty() && !now.is_empty() {
                for event in reading::events(&before, &now) {
                    link.emit_event(event);
                }
            }
            before.clone_from(&now);
            match tracker.diff(now, link.take_resync()) {
                Some(mut s) => {
                    s.captured_us = captured_us;
                    link.send_snapshot(s);
                }
                None => link.state_unchanged(captured_us),
            }
        }
        drop(time);
        let ms = began.elapsed().as_millis() as i64 + 1;
        std::thread::sleep(if coop.is_open() {
            coop.rest(ms, QUICK)
        } else {
            TICK
        });
    }
}

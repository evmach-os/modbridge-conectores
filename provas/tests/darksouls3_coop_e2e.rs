//! O co-op do Dark Souls III com dois bridges neste computador e o jogo de mentira dos dois lados: os pedidos que o host C# faria, um a um.
//! As regras da sala são testadas com ele em `DarkSouls3CoopTests`.
//!
//! Só em 127.0.0.1.

#![cfg(windows)]

#[path = "../../conectores/darksouls3/rust/coop/tests/falso/mod.rs"]
mod falso;
mod manifesto;

use std::net::{Ipv4Addr, UdpSocket};
use std::time::{Duration, Instant};

use falso::{BOSS, DOOR, FAR_DOOR, FIRE, Game, HOLLOW, ITEM, KNIGHT, ME, OTHER_ITEM, start};
use manifesto::CAPABILITIES;
use mb_proto::v1::coop_client::CoopClient;
use mb_proto::v1::coop_request::Action;
use mb_proto::v1::coop_update::Update;
use mb_proto::v1::events_client::EventsClient;
use mb_proto::v1::session_client::SessionClient;
use mb_proto::v1::value::Kind;
use mb_proto::v1::*;
use modbridge_bridge_app::{BridgeOptions, RunningBridge, start_bridge};
use tonic::Code;
use tonic::transport::{Channel, Endpoint};

const SESSION: &str = "darksouls3-1";
const HOST: u32 = 1 << 24 | 1;
const GUEST: u32 = 2 << 24 | 1;
const ENEMY: u32 = 1 << 24 | 0x100;

struct Side {
    game: Game,
    coop: CoopClient<Channel>,
    channel: Channel,
    bridge: RunningBridge,
}

async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(10), "{what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

impl Side {
    async fn open(name: &str, x: f32) -> Side {
        let options = BridgeOptions {
            mock: false,
            ..BridgeOptions::for_tests()
        };
        let bridge = start_bridge(options).await.expect("o bridge inicia");
        let control = bridge.control_tcp_addr().expect("Control API em TCP");
        let channel = Endpoint::from_shared(format!("http://{control}"))
            .expect("URI")
            .connect()
            .await
            .expect("conecta");
        let link = bridge.gamelink_addr().to_string();
        let game = Game::open(link, &CAPABILITIES, start(name, x));
        let mut sessions = SessionClient::new(channel.clone());
        let started = Instant::now();
        let ask = || GetCapabilitiesRequest {
            session: SESSION.into(),
        };
        while sessions.get_capabilities(ask()).await.is_err() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "o jogo não conectou"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Side {
            game,
            coop: CoopClient::new(channel.clone()),
            channel,
            bridge,
        }
    }

    async fn ask(&mut self, action: Action) -> Result<CommandReply, tonic::Status> {
        let request = CoopRequest {
            session: SESSION.into(),
            action: Some(action),
        };
        self.coop.control(request).await.map(|r| r.into_inner())
    }

    async fn ok(&mut self, action: Action) -> CommandReply {
        self.ask(action.clone())
            .await
            .unwrap_or_else(|e| panic!("{action:?}: {e}"))
    }

    /// O que o host C# faz ao começar, e o corpo do outro.
    async fn begin(&mut self, me: u32, friend: u32) -> u32 {
        self.ok(Action::Reset(CoopReset {})).await;
        let stream = CoopStream {
            enabled: true,
            period_ms: 20,
            interpolation_ms: 0,
            unpaused_menus: true,
        };
        self.ok(Action::Stream(stream)).await;
        self.ok(share(me, "")).await;
        let spawn = CoopPuppetSpawn {
            key: friend,
            name: "Amigo".into(),
            position: Some(Vec3::default()),
            ..CoopPuppetSpawn::default()
        };
        let reply = self.ok(Action::PuppetSpawn(spawn)).await;
        let Some(Kind::StringValue(id)) = &reply.data["entity_id"].kind else {
            panic!("sem id: {reply:?}")
        };
        self.ok(guard(id)).await;
        u32::from_str_radix(id.trim_start_matches("0x"), 16).expect("id")
    }

    async fn events(&self) -> tonic::Streaming<Event> {
        EventsClient::new(self.channel.clone())
            .subscribe(SubscribeRequest {
                session: SESSION.into(),
                ..SubscribeRequest::default()
            })
            .await
            .expect("assina")
            .into_inner()
    }

    fn at(&self, who: u32) -> f32 {
        let world = self.game.fake.world();
        world.people.get(&who).map_or(f32::NAN, |p| p.at[0])
    }

    fn health(&self, who: u32) -> i32 {
        self.game.fake.world().people[&who].health[0]
    }

    async fn apply(&mut self, marks: &[u32]) -> Result<CommandReply, tonic::Status> {
        let marks = marks.iter().map(|id| CoopProgressMark {
            key: format!("flag:{id}"),
            state: 1,
            ..Default::default()
        });
        self.ask(Action::ProgressApply(CoopProgressApply {
            marks: marks.collect(),
        }))
        .await
    }
}

fn id(entity: u32) -> String {
    format!("0x{entity:08x}")
}

fn share(key: u32, entity: &str) -> Action {
    Action::Share(CoopShare {
        key,
        entity_id: entity.into(),
        every: 1,
        appearance: String::new(),
    })
}

fn guard(entity: &str) -> Action {
    Action::Guard(CoopGuard {
        entity_id: entity.into(),
        enabled: true,
    })
}

fn text(e: &Event, key: &str) -> String {
    match &e.data[key].kind {
        Some(Kind::StringValue(v)) => v.clone(),
        other => panic!("{key}: {other:?}"),
    }
}

fn texts(reply: &CommandReply, key: &str) -> Vec<String> {
    let Some(Kind::ListValue(list)) = &reply.data[key].kind else {
        panic!("{key}: {reply:?}")
    };
    let one = |v: &Value| match &v.kind {
        Some(Kind::StringValue(v)) => v.clone(),
        other => panic!("{other:?}"),
    };
    list.values.iter().map(one).collect()
}

async fn next(events: &mut tonic::Streaming<Event>, ty: &str) -> Event {
    let wait = async {
        loop {
            let e = events.message().await.expect("eventos").expect("aberto");
            if e.r#type == ty {
                return e;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(5), wait)
        .await
        .unwrap_or_else(|_| panic!("{ty} não chegou"))
}

/// Abre a sala do lado `a` e põe `b` nela.
async fn meet(a: &mut Side, b: &mut Side) {
    let free = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("porta livre");
    let port = u32::from(free.local_addr().expect("porta").port());
    drop(free);
    let room = a
        .coop
        .host(CoopHostRequest {
            session: SESSION.into(),
            player_name: "Host".into(),
            port,
            address: "127.0.0.1".into(),
            max_players: 2,
            ..CoopHostRequest::default()
        })
        .await
        .expect("abre a sala")
        .into_inner();
    let watch = a.coop.watch(CoopWatchRequest {}).await;
    let mut watch = watch.expect("novidades").into_inner();
    let mut host = a.coop.clone();
    let yes = tokio::spawn(async move {
        while let Ok(Some(u)) = watch.message().await {
            if let Some(Update::JoinAsked(j)) = u.update {
                let answer = CoopApproveRequest {
                    peer: j.peer,
                    accept: true,
                    reason: String::new(),
                };
                host.approve(answer).await.expect("aprova");
                return;
            }
        }
    });
    let join = CoopJoinRequest {
        session: SESSION.into(),
        player_name: "Convidado".into(),
        invite: room.invite,
        ..CoopJoinRequest::default()
    };
    let joined = b.coop.join(join).await.expect("entra");
    assert_eq!(joined.into_inner().self_peer, 2);
    yes.await.expect("aprovou");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn corpo_inimigo_golpe_e_despedida() {
    let mut a = Side::open("Ana", 0.0).await;
    let mut b = Side::open("Bia", 1.0).await;
    meet(&mut a, &mut b).await;
    let in_a = a.begin(HOST, GUEST).await;
    let in_b = b.begin(GUEST, HOST).await;
    assert!(a.game.fake.world().people[&in_a].friend);
    assert_eq!(a.game.fake.world().said, ["Amigo está com você"]);

    // Cada um anda no jogo do outro.
    for i in 0..120 {
        a.game.fake.world().me().at[0] = 0.05 * i as f32;
        b.game.fake.world().me().at[0] = -0.05 * i as f32;
        tokio::time::sleep(Duration::from_millis(16)).await;
    }
    until("a Ana não andou no jogo da Bia", || {
        (b.at(in_b) - 5.9).abs() < 0.6
    })
    .await;
    until("a Bia não andou no jogo da Ana", || {
        (a.at(in_a) + 5.9).abs() < 0.6
    })
    .await;
    assert!(b.game.fake.world().walked > 30, "andou, não só foi levada");
    // Uma fogueira leva longe.
    a.game.fake.world().me().at[0] = 40.0;
    until("teleporte", || (b.at(in_b) - 40.0).abs() < 0.6).await;

    // O golpe aparece no outro jogo, e não fere ninguém lá.
    let mut events = b.events().await;
    b.game.fake.world().me().striking = true;
    let told = next(&mut events, "coop.action").await;
    assert_eq!(text(&told, "action"), "attack");
    let action = CoopPuppetAction {
        key: GUEST,
        action: "attack".into(),
        ..CoopPuppetAction::default()
    };
    a.ok(Action::PuppetAction(action)).await;
    assert_eq!(a.game.fake.world().people[&in_a].strikes, 1);

    // O que acerta o corpo da Ana no jogo da Bia não vale.
    b.game.fake.world().strike(in_b, 100);
    until("a vida voltou", || b.health(in_b) == 326).await;

    // A área recarregou e o jogo apagou o corpo: ele volta, e a sala continua a chamá-lo pelo mesmo nome.
    b.game.fake.world().people.remove(&in_b);
    until("o corpo voltou", || {
        (b.game.fake.world().friend()).is_some_and(|(id, p)| id != in_b && p.at[0] > 39.0)
    })
    .await;
    let life = |key, health, dead| {
        Action::Life(CoopLife {
            key,
            health,
            max_health: 100.0,
            dead,
            ..CoopLife::default()
        })
    };
    b.ok(life(HOST, 50.0, false)).await;
    until("a vida da Ana", || {
        (b.game.fake.world().friend()).is_some_and(|(_, p)| p.health[0] == 163)
    })
    .await;

    // Um inimigo da Ana é o mesmo no jogo da Bia. A vida é a do jogo da Ana, que tem outro máximo.
    b.game.fake.world().me().striking = false;
    a.ok(share(ENEMY, &id(HOLLOW))).await;
    let bind = CoopPuppetBind {
        key: ENEMY,
        entity_id: id(HOLLOW),
    };
    b.ok(Action::PuppetBind(bind)).await;
    b.ok(guard(&id(HOLLOW))).await;
    b.game.fake.world().strike(HOLLOW, 40);
    let hit = next(&mut events, "coop.hit").await;
    assert_eq!(hit.data["amount"].kind, Some(Kind::DoubleValue(40.0)));
    let who = |r: &Option<EntityRef>| r.as_ref().map(|r| r.id.clone());
    assert_eq!(who(&hit.source), Some(id(HOLLOW)));
    assert_eq!(who(&hit.target), Some(id(ME)));
    let hurt = CoopLife {
        entity_id: id(HOLLOW),
        damage: 40.0,
        ..CoopLife::default()
    };
    a.ok(Action::Life(hurt)).await;
    assert_eq!(a.health(HOLLOW), 360);
    b.ok(life(ENEMY, 90.0, false)).await;
    until("a vida nova", || b.health(HOLLOW) == 360).await;
    b.ok(life(ENEMY, 0.0, true)).await;
    until("morreu nos dois", || b.health(HOLLOW) == 0).await;
    let read = CoopLootRead {
        entity_id: id(HOLLOW),
    };
    let loot = a.ok(Action::LootRead(read)).await;
    assert!(texts(&loot, "items").is_empty(), "cada um tem o seu saque");

    // As almas dele: o jogo da Bia também as quer dar, e ela recebe uma vez só, com a conta do jogo dela. No da Ana, só a sala paga.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(b.game.fake.world().souls, 0, "espera a sala");
    let pay = Action::Experience(CoopExperience {
        entity_id: id(HOLLOW),
        amount: 50.0,
    });
    b.ok(pay.clone()).await;
    b.ok(pay.clone()).await;
    a.ok(pay).await;
    until("as almas dos dois", || {
        (a.game.fake.world().souls, b.game.fake.world().souls) == (50, 60)
    })
    .await;
    // Um inimigo que não é da sala paga na hora.
    b.game.fake.world().strike(KNIGHT, 9_999);
    until("as almas do outro", || b.game.fake.world().souls == 120).await;

    // Um corpo que o jogo não consegue fazer vira o de sempre; o que ele consegue toma o lugar.
    let other = 3 << 24 | 1;
    let odd = CoopPuppetSpawn {
        key: other,
        position: Some(Vec3::default()),
        body: "impossivel".into(),
        ..CoopPuppetSpawn::default()
    };
    b.ok(Action::PuppetSpawn(odd)).await;
    let theirs = b.game.fake.clone();
    let bodies = || {
        let world = theirs.world();
        let made = world.people.values().filter(|p| p.made);
        let mut all: Vec<_> = made.map(|p| p.body.clone()).collect();
        all.sort();
        all
    };
    assert_eq!(bodies(), ["", ""]);
    let dressed = CoopPuppetEquip {
        key: HOST,
        body: "jogo-1:aa".into(),
        ..CoopPuppetEquip::default()
    };
    b.ok(Action::PuppetEquip(dressed)).await;
    until("nasceu de novo com o corpo dele", || {
        bodies() == ["", "jogo-1:aa"]
    })
    .await;
    b.ok(Action::PuppetRemove(CoopPuppetRemove { key: other }))
        .await;

    // Um inimigo que a Bia não tem nasce igual, e some no fim.
    let copy = CoopPuppetSpawn {
        key: ENEMY + 1,
        base: "c1430:143040".into(),
        position: Some(Vec3 {
            x: 3.0,
            ..Vec3::default()
        }),
        ..CoopPuppetSpawn::default()
    };
    b.ok(Action::PuppetSpawn(copy)).await;
    let made = || {
        b.game
            .fake
            .world()
            .people
            .values()
            .filter(|p| p.made)
            .count()
    };
    assert_eq!(made(), 2);
    b.coop
        .control(CoopRequest {
            session: SESSION.into(),
            action: Some(Action::Reset(CoopReset {})),
        })
        .await
        .expect("fim");
    assert_eq!(made(), 0);

    // O bridge da Ana caiu: o corpo da Bia não fica sozinho no jogo dela.
    a.bridge.shutdown("teste").await;
    until("o corpo sumiu", || a.game.fake.world().friend().is_none()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn progresso_de_um_vale_no_save_do_outro() {
    let mut a = Side::open("Ana", 0.0).await;
    let mut b = Side::open("Bia", 1.0).await;
    let watch = |enabled| Action::ProgressWatch(CoopProgressWatch { enabled });
    a.game
        .fake
        .world()
        .marks
        .get_mut(&FIRE)
        .expect("fogueira")
        .2 = true;
    let reply = a.ok(watch(true)).await;
    b.ok(watch(true)).await;
    let Some(Kind::ListValue(marks)) = &reply.data["marks"].kind else {
        panic!("{reply:?}")
    };
    assert_eq!(marks.values.len(), 3);
    assert_eq!(reply.data["open"].kind, Some(Kind::BoolValue(true)));

    let (mut told_a, mut told_b) = (a.events().await, b.events().await);
    // Dá tempo de a primeira leitura ver a porta fechada.
    tokio::time::sleep(Duration::from_millis(700)).await;
    a.game.fake.world().marks.get_mut(&BOSS).expect("chefe").2 = true;
    let news = next(&mut told_a, "coop.progress").await;
    assert_eq!(text(&news, "key"), format!("flag:{BOSS}"));
    assert_eq!(text(&news, "kind"), "milestone");
    assert_eq!(text(&news, "name"), "Iudex Gundyr");

    // No outro save: o que ele conhece, o que é de um mapa que não carregou, e o que não se divide.
    let done = b.apply(&[BOSS, FAR_DOOR, 6_001, 63_100_252]).await;
    let done = done.expect("gravou");
    let key = |id| format!("flag:{id}");
    assert_eq!(texts(&done, "applied"), [key(BOSS), key(FAR_DOOR)]);
    assert_eq!(texts(&done, "refused"), [key(6_001), key(63_100_252)]);
    assert!(b.game.fake.world().marks[&BOSS].2 && b.game.fake.world().far[&FAR_DOOR]);
    until("o jogo soube o que veio do amigo", || {
        b.game.fake.world().raised == [BOSS, FAR_DOOR]
    })
    .await;
    b.apply(&[BOSS]).await.expect("de novo");
    // O que veio do amigo não volta; o que ela faz, sim.
    b.game.fake.world().marks.get_mut(&DOOR).expect("porta").2 = true;
    let news = next(&mut told_b, "coop.progress").await;
    assert_eq!(text(&news, "key"), key(DOOR));

    // Um item que a Ana pega: a Bia recebe um também, uma vez, por mais que a sala pergunte. O que não existe no jogo dela, não.
    a.game.fake.world().items.insert(ITEM, (true, 1));
    let news = next(&mut told_a, "coop.progress").await;
    assert_eq!(text(&news, "key"), format!("item:{ITEM}"));
    assert_eq!(text(&news, "kind"), "loot");
    let give = |id| {
        Action::ProgressApply(CoopProgressApply {
            marks: vec![CoopProgressMark {
                key: format!("item:{id}"),
                state: 1,
                ..Default::default()
            }],
        })
    };
    let on_the_way = b.ok(give(ITEM)).await;
    assert!(texts(&on_the_way, "applied").is_empty() && texts(&on_the_way, "refused").is_empty());
    until("o item", || b.game.fake.world().items[&ITEM].0).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(texts(&b.ok(give(ITEM)).await, "applied").len(), 1);
    assert_eq!(texts(&b.ok(give(7)).await, "refused").len(), 1);
    assert_eq!(b.game.fake.world().items[&ITEM].1, 1);
    // O que ela mesma pega é novidade, e a dela é a próxima: a do item da Ana não voltou.
    b.game.fake.world().items.insert(OTHER_ITEM, (true, 1));
    let news = next(&mut told_b, "coop.progress").await;
    assert_eq!(text(&news, "key"), format!("item:{OTHER_ITEM}"));

    // Carregando, nada é gravado: a sala tenta de novo.
    b.game.fake.world().loading = true;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let no = b.apply(&[FIRE]).await.expect_err("carregando");
    assert_eq!(no.code(), Code::Unavailable);
    // Carregou um save anterior: o que ele não tem mais não é novidade, e o que tem também não.
    b.game
        .fake
        .world()
        .marks
        .values_mut()
        .for_each(|m| m.2 = !m.2);
    b.game.fake.world().loading = false;
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert!(b.apply(&[FIRE]).await.is_ok());
    let quiet = tokio::time::timeout(
        Duration::from_millis(800),
        next(&mut told_b, "coop.progress"),
    );
    assert!(quiet.await.is_err(), "nada disso aconteceu jogando");
    let raised = b.game.fake.world().raised.clone();
    let again = raised.iter().filter(|id| **id == BOSS).count();
    assert_eq!(again, 1, "um chefe só paga uma vez");
}

fn respawn(place: Option<&str>, fallen: &[u32]) -> Action {
    Action::Respawn(CoopRespawn {
        hold: true,
        release: place.is_some(),
        place: place.unwrap_or_default().into(),
        fallen: fallen.to_vec(),
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn quem_morre_assiste_e_volta_na_fogueira() {
    let mut a = Side::open("Ana", 0.0).await;
    let mut b = Side::open("Bia", 1.0).await;
    meet(&mut a, &mut b).await;
    let in_a = a.begin(HOST, GUEST).await;
    b.begin(GUEST, HOST).await;
    a.ok(respawn(None, &[])).await;
    b.ok(respawn(None, &[])).await;
    let (mut from_a, mut from_b) = (a.events().await, b.events().await);

    b.game.fake.world().me().health[0] = 0;
    let fell = next(&mut from_b, "coop.fell").await;
    assert_eq!(text(&fell, "place"), "4002951");
    a.ok(respawn(None, &[GUEST])).await;
    until("a Bia cai no jogo da Ana", || a.health(in_a) == 0).await;
    until("a câmera atrás da Ana", || {
        a.game.fake.world().me().at[0] += 0.02;
        let at = a.at(ME);
        let view = b.game.fake.world().view;
        view.is_some_and(|v| at > 1.0 && (v.look[0] - at).abs() < 1.0)
    })
    .await;
    assert_eq!(b.game.fake.world().back, None);

    a.game.fake.world().resting = Some("3002950".into());
    let rested = next(&mut from_a, "coop.rested").await;
    b.ok(respawn(Some(&text(&rested, "place")), &[])).await;
    {
        let world = b.game.fake.world();
        assert_eq!((world.back.as_deref(), world.view), (Some("3002950"), None));
    }
    b.game.fake.world().me().health[0] = 454;
    next(&mut from_b, "coop.returned").await;

    // Um corpo novo da Bia no jogo da Ana.
    a.ok(respawn(None, &[])).await;
    a.ok(Action::Life(CoopLife {
        key: GUEST,
        health: 100.0,
        max_health: 100.0,
        ..CoopLife::default()
    }))
    .await;
    until("a Bia de pé no jogo da Ana", || {
        (a.game.fake.world().friend()).is_some_and(|(id, p)| id != in_a && p.health[0] > 0)
    })
    .await;

    // A sala acaba com alguém morto: volta como no jogo.
    b.game.fake.world().me().health[0] = 0;
    next(&mut from_b, "coop.fell").await;
    b.ok(Action::Reset(CoopReset {})).await;
    let world = b.game.fake.world();
    assert_eq!((world.back.as_deref(), world.held), (Some(""), false));
}

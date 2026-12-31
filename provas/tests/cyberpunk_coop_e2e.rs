//! O co-op do Cyberpunk com dois bridges neste computador e o jogo de mentira dos dois lados: os pedidos que o host C# faria,
//! um a um. As regras da sala (quem pode, quanto vale) são testadas com ele em `CyberpunkCoopTests`.
//!
//! Só em 127.0.0.1.

#![cfg(windows)]

#[path = "../../conectores/cyberpunk2077/rust/coop/tests/falso/mod.rs"]
mod falso;

use std::net::{Ipv4Addr, UdpSocket};
use std::time::{Duration, Instant};

use falso::{Game, ME, Npc};
use mb_cyberpunk_coop::loot::{Item, money};
use mb_cyberpunk_rtti::game::record_text;
use mb_proto::v1::coop_client::CoopClient;
use mb_proto::v1::coop_request::Action;
use mb_proto::v1::coop_update::Update;
use mb_proto::v1::events_client::EventsClient;
use mb_proto::v1::session_client::SessionClient;
use mb_proto::v1::value::Kind;
use mb_proto::v1::world_client::WorldClient;
use mb_proto::v1::*;
use modbridge_bridge_app::{BridgeOptions, RunningBridge, start_bridge};
use tonic::Code;
use tonic::transport::{Channel, Endpoint};

const SESSION: &str = "cyberpunk-1";
const THUG: u64 = 0x20;
const BOSS: u64 = 0x21;
const HOST: u32 = 1 << 24 | 1;
const GUEST: u32 = 2 << 24 | 1;
const ENEMY: u32 = 1 << 24 | 0x100;

struct Side {
    game: Game,
    coop: CoopClient<Channel>,
    channel: Channel,
    _bridge: RunningBridge,
}

fn enemy(quest: bool) -> Npc {
    Npc {
        at: [3.0, 1.0, 0.0],
        health: 100.0,
        max: 100.0,
        hostile: true,
        quest,
        loot: vec![
            Item {
                record: money(),
                count: 50,
                ..Item::default()
            },
            Item {
                record: 0x77,
                count: 1,
                quest: true,
                ..Item::default()
            },
        ],
        ..Npc::default()
    }
}

async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(10), "{what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

impl Side {
    async fn open(name: &str, x: f64) -> Side {
        let options = BridgeOptions {
            mock: false,
            ..BridgeOptions::for_tests()
        };
        let bridge = start_bridge(options).await.expect("o bridge inicia");
        let link = bridge.gamelink_addr().to_string();
        let control = bridge.control_tcp_addr().expect("Control API em TCP");
        let channel = Endpoint::from_shared(format!("http://{control}"))
            .expect("URI")
            .connect()
            .await
            .expect("conecta");
        let npcs = vec![(THUG, enemy(false)), (BOSS, enemy(true))];
        let game = Game::open(link, name, [x, 0.0, 0.0], npcs);
        let mut sessions = SessionClient::new(channel.clone());
        let started = Instant::now();
        while sessions
            .get_capabilities(GetCapabilitiesRequest {
                session: SESSION.into(),
            })
            .await
            .is_err()
        {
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
            _bridge: bridge,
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

    /// O que o host C# faz ao começar, e o boneco do outro.
    async fn begin(&mut self, me: u32, friend: u32) -> u64 {
        self.ok(Action::Reset(CoopReset {})).await;
        self.ok(Action::Stream(CoopStream {
            enabled: true,
            period_ms: 20,
            interpolation_ms: 0,
            unpaused_menus: true,
        }))
        .await;
        self.ok(Action::Share(CoopShare {
            key: me,
            entity_id: String::new(),
            every: 1,
            appearance: String::new(),
        }))
        .await;
        let reply = self
            .ok(Action::PuppetSpawn(CoopPuppetSpawn {
                key: friend,
                name: "Amigo".into(),
                position: Some(Vec3::default()),
                ..CoopPuppetSpawn::default()
            }))
            .await;
        let Some(Kind::StringValue(id)) = &reply.data["entity_id"].kind else {
            panic!("sem id: {reply:?}")
        };
        self.ok(guard(id)).await;
        u64::from_str_radix(id.trim_start_matches("0x"), 16).expect("id")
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

    fn npc(&self, id: u64) -> Npc {
        self.game.fake.world().npcs[&id].clone()
    }
}

fn id(entity: u64) -> String {
    format!("0x{entity:016x}")
}

fn guard(entity: &str) -> Action {
    Action::Guard(CoopGuard {
        entity_id: entity.into(),
        enabled: true,
    })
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

fn amount(e: &Event) -> f64 {
    match e.data["amount"].kind {
        Some(Kind::DoubleValue(v)) => v,
        _ => panic!("{e:?}"),
    }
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
    let joined = b
        .coop
        .join(CoopJoinRequest {
            session: SESSION.into(),
            player_name: "Convidado".into(),
            invite: room.invite,
            ..CoopJoinRequest::default()
        })
        .await
        .expect("entra");
    assert_eq!(joined.into_inner().self_peer, 2);
    yes.await.expect("aprovou");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn corpo_golpe_saque_e_despedida() {
    let mut a = Side::open("a", 0.0).await;
    let mut b = Side::open("b", 1.0).await;
    let world = WorldClient::new(a.channel.clone())
        .get_world(GetWorldRequest {
            session: SESSION.into(),
            ..GetWorldRequest::default()
        })
        .await
        .expect("mundo")
        .into_inner();
    assert_eq!(
        (world.world.as_str(), world.time_of_day_ms),
        ("night_city", 6 * 3_600_000)
    );
    assert_eq!(
        world.day_length_ms, 0,
        "sem isto a sala mudaria a hora do convidado"
    );

    meet(&mut a, &mut b).await;
    let friend_in_a = a.begin(HOST, GUEST).await;
    let friend_in_b = b.begin(GUEST, HOST).await;

    // O corpo do host anda no jogo do convidado, e o contrário.
    for i in 0..60 {
        a.game.fake.world().me().at[0] = 0.1 * f64::from(i);
        b.game.fake.world().me().at[1] = -0.1 * f64::from(i);
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    until("o host não andou no jogo do convidado", || {
        (b.npc(friend_in_b).at[0] - 5.9).abs() < 0.6
    })
    .await;
    until("o convidado não andou no jogo do host", || {
        (a.npc(friend_in_a).at[1] + 5.9).abs() < 0.6
    })
    .await;
    assert!(b.game.fake.world().walks > 3, "andou, não só teleportou");
    // Longe demais para andar.
    a.game.fake.world().me().at = [40.0, 0.0, 0.0];
    until("teleporte", || {
        (b.npc(friend_in_b).at[0] - 40.0).abs() < 0.6
    })
    .await;

    // O corpo que o jogo apaga volta, com o mesmo nome para a sala.
    b.game.fake.world().npcs.remove(&friend_in_b);
    let fake = b.game.fake.clone();
    let again = || {
        fake.world()
            .npcs
            .iter()
            .find(|(_, n)| n.ours)
            .map(|(id, _)| *id)
    };
    until("o corpo não voltou", || again().is_some()).await;
    let body = again().expect("corpo");
    assert_ne!(body, friend_in_b);
    until("o corpo novo não obedece", || {
        (b.npc(body).at[0] - 40.0).abs() < 0.6
    })
    .await;

    // Golpe no corpo do amigo: não tira vida e vira aviso.
    // O tiro perdido de um inimigo daqui não conta: quem fere o amigo é a cópia, no jogo dele.
    let mut events = b.events().await;
    b.game.fake.world().striker = THUG;
    b.game.fake.world().strike(body, 7.0);
    until("a vida não voltou", || b.npc(body).health == 80.0).await;
    // A leitura precisa ver a vida de volta, ou só a diferença contaria.
    tokio::time::sleep(Duration::from_millis(300)).await;
    b.game.fake.world().striker = ME;
    b.game.fake.world().strike(body, 20.0);
    let hit = next(&mut events, "coop.hit").await;
    assert!((amount(&hit) - 20.0).abs() < 1e-6);
    assert_eq!(
        (hit.source.unwrap().id, hit.target.unwrap().id),
        (id(friend_in_b), id(ME))
    );
    until("a vida não voltou", || b.npc(body).health == 80.0).await;

    // Inimigo: ligado no convidado, com a vida na escala do host.
    a.ok(Action::Share(CoopShare {
        key: ENEMY,
        entity_id: id(THUG),
        every: 1,
        appearance: String::new(),
    }))
    .await;
    let bind = |key, entity| {
        Action::PuppetBind(CoopPuppetBind {
            key,
            entity_id: id(entity),
        })
    };
    b.ok(bind(ENEMY, THUG)).await;
    let refused = b.ask(bind(ENEMY + 1, BOSS)).await.unwrap_err();
    assert_eq!(
        refused.code(),
        Code::Unavailable,
        "personagem de missão não se liga"
    );
    b.ok(guard(&id(THUG))).await;
    let life = |health, dead| {
        Action::Life(CoopLife {
            key: ENEMY,
            health,
            max_health: 400.0,
            dead,
            ..CoopLife::default()
        })
    };
    b.ok(life(400.0, false)).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    b.game.fake.world().strike(THUG, 500.0);
    let hit = next(&mut events, "coop.hit").await;
    assert!((400.0..420.0).contains(&amount(&hit)), "{}", amount(&hit));
    assert!(b.npc(THUG).health > 0.0, "quem decide a morte é o host");

    // O golpe do convidado no jogo do host: mata o comum, nunca o de missão.
    let hurt = |entity| {
        Action::Life(CoopLife {
            entity_id: id(entity),
            damage: 396.0,
            ..CoopLife::default()
        })
    };
    a.ok(hurt(THUG)).await;
    a.ok(hurt(BOSS)).await;
    assert_eq!((a.npc(THUG).health, a.npc(BOSS).health), (0.0, 1.0));
    b.ok(life(0.0, true)).await;
    assert!(b.npc(THUG).health == 0.0 && !b.npc(THUG).mine);

    // Saque: fechado assim que morre, pedido, e entregue uma vez.
    until("o corpo ficou aberto", || {
        a.npc(THUG).closed && b.npc(THUG).closed
    })
    .await;
    b.ok(Action::LootLock(CoopLootLock {
        entity_id: id(THUG),
        enabled: true,
    }))
    .await;
    assert!(b.npc(THUG).closed);
    b.game.fake.world().me().at = [3.0, 0.0, 0.0];
    tokio::time::sleep(Duration::from_millis(150)).await;
    // Com o menu aberto o botão não saqueia; e o corpo fechou antes de a sala pedir.
    b.game.fake.world().in_menu = true;
    b.game.fake.world().pressed.button = true;
    tokio::time::sleep(Duration::from_millis(150)).await;
    b.game.fake.world().pressed.button = false;
    b.game.fake.world().in_menu = false;
    tokio::time::sleep(Duration::from_millis(50)).await;
    // Pela mão do VR, no corpo.
    b.game.fake.world().pressed.hands[0] = Some([3.2, 0.6, 0.3]);
    let asked = next(&mut events, "coop.loot_requested").await;
    assert_eq!(asked.target.unwrap().id, id(THUG));
    let item = |record, count, quest| CoopItem {
        id: record_text(record),
        count,
        quest,
        ..CoopItem::default()
    };
    b.ok(Action::LootTake(CoopLootTake {
        entity_id: id(THUG),
        items: vec![item(money(), 25, false), item(0x99, 1, true)],
        effect: CoopLootEffect::Empty as i32,
    }))
    .await;
    assert_eq!(
        b.game.fake.world().bag,
        [(money(), 25)].into(),
        "o item de missão não foi criado"
    );
    let left: Vec<u64> = b.npc(THUG).loot.iter().map(|i| i.record).collect();
    assert_eq!(left, [0x77], "o de missão fica no corpo");
    a.ok(Action::LootRemove(CoopLootRemove {
        entity_id: id(THUG),
        items: vec![item(money(), 25, false)],
    }))
    .await;
    assert_eq!(a.npc(THUG).loot[0].count, 25);
    let xp = Action::Experience(CoopExperience::default());
    assert!(b.ask(xp).await.is_err(), "não declara experiência");

    // Fim da sala: tudo volta.
    b.ok(Action::Reset(CoopReset {})).await;
    assert!(!b.npc(THUG).closed);
    until("o corpo ficou depois da sala", || again().is_none()).await;
    // O bridge do host caiu: o corpo do convidado some sozinho.
    let Side { game, _bridge, .. } = a;
    assert!(game.fake.world().npcs.contains_key(&friend_in_a));
    _bridge.shutdown("fim do teste").await;
    until("o corpo ficou depois da queda", || {
        !game.fake.world().npcs.contains_key(&friend_in_a)
    })
    .await;
}

//! Ponta a ponta do Dark Souls III com um jogo de mentira: a mesma conexão que a DLL usa, um bridge de verdade e um programa cliente.
//! Comandos nos dois sentidos, eventos, queda do bridge e reconexão sem reabrir o jogo.

#![cfg(windows)]

mod manifesto;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

use manifesto::CAPABILITIES;
use mb_proto::v1::events_client::EventsClient;
use mb_proto::v1::npc_client::NpcClient;
use mb_proto::v1::player_client::PlayerClient;
use mb_proto::v1::session_client::SessionClient;
use mb_proto::v1::{
    ChatRequest, Event, GetCapabilitiesRequest, GetPlayersRequest, ListNpcsRequest, LookRequest,
    MoveToRequest, Rotation, SelectSlotRequest, SubscribeRequest, SwapHandsRequest, Value, Vec3,
    look_request,
};
use mb_shim::link::{Identity, Link, STATE_CONNECTED, plain_result, string_value};
use mb_shim::reading::{self, Tracker};
use mb_shim::v1::{
    Capability, Command, CommandResult, EntityRef, EntityState, Event as Told, ResultCode, Side,
    command::Op,
};
use modbridge_bridge_app::{BridgeOptions, RunningBridge, start_bridge};
use tonic::Code;
use tonic::transport::{Channel, Endpoint};

const GAME_ID: &str = "darksouls3";
const SESSION: &str = "darksouls3-1";
const WAIT: Duration = Duration::from_secs(15);

fn someone(id: &str, tag: &str, name: &str, health: f64) -> EntityState {
    EntityState {
        r#ref: Some(EntityRef {
            game: GAME_ID.into(),
            session: String::new(),
            id: id.into(),
        }),
        r#type: if tag == "player" { tag } else { "c5110" }.into(),
        name: name.into(),
        health,
        max_health: 100.0,
        alive: health > 0.0,
        tags: vec![tag.into()],
        ..EntityState::default()
    }
}

fn answer(command: &Command, now: &[EntityState]) -> CommandResult {
    let id = command.request_id;
    let ok = |yes: bool| {
        let code = if yes {
            ResultCode::Ok
        } else {
            ResultCode::InvalidArgument
        };
        plain_result(id, code, "")
    };
    match &command.op {
        Some(Op::Look(l)) => ok(l.target.is_some()),
        Some(Op::SelectSlot(s)) => ok((0..6).contains(&s.slot)),
        Some(Op::Chat(c)) => ok(!c.message.is_empty()),
        Some(Op::MoveTo(m)) => ok(m.npc_id == "0x00000002" && m.position.is_some()),
        Some(Op::SwapHands(_)) => plain_result(id, ResultCode::Unsupported, "este jogo não troca"),
        _ => reading::answer(command, now),
    }
}

/// O jogo: publica duas pessoas e, quando mandam, o chefe morre.
fn game(to: SocketAddr, kill: Arc<AtomicBool>, stop: Arc<AtomicBool>) {
    let id = Identity {
        game: GAME_ID.into(),
        game_version: "1.15.2".into(),
        shim_version: "teste".into(),
        instance_id: "jogo-de-mentira".into(),
        side: Side::Both,
        process_id: std::process::id(),
    };
    let all = CAPABILITIES.iter().map(|name| Capability {
        name: (*name).into(),
        version: 1,
        params: HashMap::new(),
    });
    let link = Link::start(id, to.to_string(), true, all.collect(), HashMap::new());
    let mut tracker = Tracker::default();
    let mut before = Vec::new();
    while !stop.load(Relaxed) {
        let health = if kill.load(Relaxed) { 0.0 } else { 100.0 };
        let now = vec![
            someone("0x00000001", "player", "Teste", 100.0),
            someone("0x00000002", "npc", "Iudex Gundyr", health),
        ];
        while let Some(command) = link.poll_command() {
            link.send_result(answer(&command, &now));
        }
        if link.state() == STATE_CONNECTED {
            for event in reading::events(&before, &now) {
                let died = event.r#type == "entity.died";
                link.emit_event(event);
                if died {
                    link.emit_event(deed());
                }
            }
            before.clone_from(&now);
            if let Some(snapshot) = tracker.diff(now, link.take_resync()) {
                link.send_snapshot(snapshot);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn deed() -> Told {
    let data = [
        ("quest", "boss:14000800"),
        ("name", "Iudex Gundyr"),
        ("state", "completed"),
    ];
    Told {
        r#type: "quest.updated".into(),
        data: data.map(|(k, v)| (k.into(), string_value(v))).into(),
        ..Told::default()
    }
}

async fn bridge(gamelink: SocketAddr) -> (RunningBridge, Channel) {
    let options = || BridgeOptions {
        gamelink,
        mock: false,
        ..BridgeOptions::for_tests()
    };
    let mut started = start_bridge(options()).await;
    // A porta do bridge que acabou de fechar pode demorar a ficar livre.
    for _ in 0..50 {
        if started.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        started = start_bridge(options()).await;
    }
    let bridge = started.expect("o bridge inicia");
    let to = bridge.control_tcp_addr().expect("Control API em TCP");
    let channel = Endpoint::from_shared(format!("http://{to}"))
        .expect("URI")
        .connect()
        .await
        .expect("conecta");
    (bridge, channel)
}

async fn player_is_there(channel: &Channel) {
    let mut client = PlayerClient::new(channel.clone());
    let look = async {
        loop {
            let ask = GetPlayersRequest {
                session: SESSION.into(),
            };
            if let Ok(said) = client.get_players(ask).await
                && let [p] = &said.into_inner().players[..]
            {
                assert_eq!(p.name, "Teste");
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(WAIT, look)
        .await
        .expect("o jogo não conectou");
}

async fn next(stream: &mut tonic::Streaming<Event>, kind: &str) -> Event {
    let look = async {
        loop {
            let e = stream.message().await.expect("sem erro").expect("aberto");
            if e.r#type == kind {
                return e;
            }
        }
    };
    tokio::time::timeout(WAIT, look)
        .await
        .unwrap_or_else(|_| panic!("{kind} não chegou"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commands_events_and_a_bridge_that_falls() {
    let (first, channel) = bridge(SocketAddr::from(([127, 0, 0, 1], 0))).await;
    let door = first.gamelink_addr();
    let (kill, stop) = (Arc::<AtomicBool>::default(), Arc::<AtomicBool>::default());
    let playing = {
        let (kill, stop) = (kill.clone(), stop.clone());
        std::thread::spawn(move || game(door, kill, stop))
    };
    player_is_there(&channel).await;

    let session = || SESSION.to_string();
    let said = SessionClient::new(channel.clone())
        .get_capabilities(GetCapabilitiesRequest { session: session() })
        .await
        .expect("capacidades")
        .into_inner();
    for name in CAPABILITIES.iter() {
        let there = said.capabilities.iter().any(|c| c.name == *name);
        assert!(there, "falta {name}");
    }

    let mut player = PlayerClient::new(channel.clone());
    let look = LookRequest {
        session: session(),
        target: Some(look_request::Target::Rotation(Rotation {
            yaw: 90.0,
            ..Rotation::default()
        })),
        ..LookRequest::default()
    };
    player.look(look).await.expect("olhar");
    let slot = |slot| SelectSlotRequest {
        session: session(),
        slot,
        ..SelectSlotRequest::default()
    };
    player.select_slot(slot(2)).await.expect("trocar de arma");
    let refused = player.select_slot(slot(9)).await.unwrap_err();
    assert_eq!(refused.code(), Code::InvalidArgument);
    let swap = SwapHandsRequest {
        session: session(),
        ..SwapHandsRequest::default()
    };
    let refused = player.swap_hands(swap).await.unwrap_err();
    assert_eq!(refused.code(), Code::Unimplemented);
    let chat = ChatRequest {
        session: session(),
        message: "olá".into(),
        ..ChatRequest::default()
    };
    player.chat(chat).await.expect("aviso");
    let mut npc = NpcClient::new(channel.clone());
    let all = npc
        .list_npcs(ListNpcsRequest {
            session: session(),
            ..ListNpcsRequest::default()
        })
        .await
        .expect("personagens")
        .into_inner()
        .npcs;
    assert_eq!(all[0].name, "Iudex Gundyr");
    let walk = MoveToRequest {
        session: session(),
        npc_id: "0x00000002".into(),
        position: Some(Vec3::default()),
        ..MoveToRequest::default()
    };
    npc.move_to(walk).await.expect("andar");

    // O bridge cai e volta na mesma porta: o jogo conecta de novo sozinho.
    drop((player, npc, channel));
    first.shutdown("teste").await;
    let (second, channel) = bridge(door).await;
    player_is_there(&channel).await;

    let mut stream = EventsClient::new(channel)
        .subscribe(SubscribeRequest {
            session: session(),
            ..SubscribeRequest::default()
        })
        .await
        .expect("assinatura")
        .into_inner();
    kill.store(true, Relaxed);
    let died = next(&mut stream, "entity.died").await;
    assert_eq!(died.source.expect("quem").id, "0x00000002");
    let deed = next(&mut stream, "quest.updated").await;
    let quest = deed.data.get("quest").and_then(Value::as_str);
    assert_eq!(quest, Some("boss:14000800"));

    stop.store(true, Relaxed);
    playing.join().expect("o jogo de mentira terminou bem");
    second.shutdown("fim").await;
}

//! Com o Dark Souls III de verdade, offline e com uma partida de teste aberta: olha, troca de arma, avisa na tela, manda num personagem,
//! e derruba e levanta o bridge. O jogador fica onde está; o personagem mais perto anda e ataca. Não use a partida de ninguém.
//!
//! ```text
//! MODBRIDGE_AO_VIVO=darksouls3 cargo test -p provas --test darksouls3_ao_vivo -- --nocapture
//! ```
//!
//! `MODBRIDGE_AO_VIVO=darksouls3-eventos` só escuta, por 40 segundos, o que muda na partida: chefes, fogueiras e lugares.
//!
//! A porta é a de `MODBRIDGE_GAMELINK` (`127.0.0.1:59999` sem ela), a mesma do jogo.

use std::future::Future;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use mb_proto::v1::events_client::EventsClient;
use mb_proto::v1::npc_client::NpcClient;
use mb_proto::v1::player_client::PlayerClient;
use mb_proto::v1::world_client::WorldClient;
use mb_proto::v1::{
    AttackTargetRequest, ChatRequest, EntityState, FollowRequest, GetInventoryRequest,
    GetNpcRequest, GetPlayersRequest, GetWorldRequest, ListNpcsRequest, LookAtRequest, LookRequest,
    MoveToRequest, PlayAnimationRequest, Rotation, SayRequest, SelectSlotRequest,
    SetEntityParametersRequest, SubscribeRequest, TeleportRequest, Value, Vec3, look_at_request,
    look_request,
};
use modbridge_bridge_app::{BridgeOptions, RunningBridge, start_bridge};
use tonic::transport::{Channel, Endpoint};
use tonic::{Response, Status};

const SESSION: &str = "darksouls3-1";

fn session() -> String {
    SESSION.into()
}

async fn bridge() -> (RunningBridge, Channel) {
    let door = std::env::var("MODBRIDGE_GAMELINK").unwrap_or_else(|_| "127.0.0.1:59999".into());
    let gamelink: SocketAddr = door.parse().expect("MODBRIDGE_GAMELINK");
    let options = BridgeOptions {
        gamelink,
        mock: false,
        ..BridgeOptions::for_tests()
    };
    let bridge = start_bridge(options).await.expect("a porta está livre?");
    let to = bridge.control_tcp_addr().expect("Control API em TCP");
    let channel = Endpoint::from_shared(format!("http://{to}"))
        .expect("URI")
        .connect()
        .await
        .expect("conecta");
    (bridge, channel)
}

async fn player(channel: &Channel) -> EntityState {
    let mut client = PlayerClient::new(channel.clone());
    let look = async {
        loop {
            let ask = GetPlayersRequest { session: session() };
            let said = client.get_players(ask).await.map(Response::into_inner);
            if let Some(p) = said.ok().and_then(|s| s.players.into_iter().next()) {
                return p;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    };
    let wait = Duration::from_secs(60);
    tokio::time::timeout(wait, look)
        .await
        .expect("sem jogo ou sem partida")
}

fn at(e: &EntityState) -> [f64; 3] {
    let p = e.position.expect("posição");
    [p.x, p.y, p.z]
}

fn far(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

/// O que deu certo e o que não, contado no fim.
#[derive(Default)]
struct Report(Vec<String>);

impl Report {
    async fn ask<T>(
        &mut self,
        what: &str,
        call: impl Future<Output = Result<Response<T>, Status>>,
    ) -> Option<T> {
        let began = Instant::now();
        let said = call.await;
        let ms = began.elapsed().as_millis();
        match said {
            Ok(r) => {
                println!("ok    {what} ({ms} ms)");
                Some(r.into_inner())
            }
            Err(e) => {
                println!("ERRO  {what} ({ms} ms): {}", e.message());
                self.0.push(what.into());
                None
            }
        }
    }

    fn check(&mut self, what: &str, yes: bool) {
        println!("{} {what}", if yes { "ok   " } else { "ERRO " });
        if !yes {
            self.0.push(what.into());
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn eventos_da_partida() {
    if std::env::var("MODBRIDGE_AO_VIVO").as_deref() != Ok("darksouls3-eventos") {
        eprintln!("pulado: precisa do jogo aberto (MODBRIDGE_AO_VIVO=darksouls3-eventos)");
        return;
    }
    let (bridge, channel) = bridge().await;
    let types = ["quest.*", "location.*", "entity.died"];
    let mut stream = EventsClient::new(channel)
        .subscribe(SubscribeRequest {
            session: session(),
            types: types.map(String::from).to_vec(),
            ..SubscribeRequest::default()
        })
        .await
        .expect("assinatura")
        .into_inner();
    let mut heard = 0;
    let listen = async {
        while let Ok(Some(e)) = stream.message().await {
            heard += 1;
            println!("evento {} {:?}", e.r#type, e.data);
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(40), listen).await;
    bridge.shutdown("fim").await;
    assert!(heard > 0, "nada mudou na partida");
}

async fn pause(seconds: f32) {
    tokio::time::sleep(Duration::from_secs_f32(seconds)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tudo_o_que_a_dll_declara() {
    if std::env::var("MODBRIDGE_AO_VIVO").as_deref() != Ok("darksouls3") {
        eprintln!("pulado: precisa do jogo aberto (MODBRIDGE_AO_VIVO=darksouls3)");
        return;
    }
    let (first, channel) = bridge().await;
    let me = player(&channel).await;
    println!("{} em {:.1?}", me.name, at(&me));
    let mut report = Report::default();
    let mut stream = EventsClient::new(channel.clone())
        .subscribe(SubscribeRequest {
            session: session(),
            ..SubscribeRequest::default()
        })
        .await
        .expect("assinatura")
        .into_inner();
    tokio::spawn(async move {
        while let Ok(Some(e)) = stream.message().await {
            let who = e.source.map(|s| s.id).unwrap_or_default();
            println!("      evento {} {who} {:?}", e.r#type, e.data);
        }
    });

    let world = WorldClient::new(channel.clone())
        .get_world(GetWorldRequest {
            session: session(),
            ..GetWorldRequest::default()
        })
        .await
        .map(|w| w.into_inner().world);
    println!("mundo: {world:?}");

    look(&mut report, &channel).await;
    weapons(&mut report, &channel).await;
    let chat = ChatRequest {
        session: session(),
        message: "Aviso de teste do ModBridge: ação, coração, à noite.".into(),
        ..ChatRequest::default()
    };
    let mut client = PlayerClient::new(channel.clone());
    report.ask("aviso na tela", client.chat(chat)).await;
    someone(&mut report, &channel, &me).await;

    drop((client, channel));
    first.shutdown("queda de propósito").await;
    pause(2.0).await;
    let (second, channel) = bridge().await;
    let back = player(&channel).await;
    report.check("o jogo voltou depois da queda", back.name == me.name);
    second.shutdown("fim").await;
    assert!(report.0.is_empty(), "falhou: {:?}", report.0);
}

/// A vida cheia, para a pessoa não morrer no meio.
async fn heal(channel: &Channel) {
    let full = Value::int(100_000);
    let ask = SetEntityParametersRequest {
        session: session(),
        parameters: [("health".to_string(), full)].into(),
        ..SetEntityParametersRequest::default()
    };
    let _ = WorldClient::new(channel.clone())
        .set_entity_parameters(ask)
        .await;
}

/// Leva a pessoa para perto de `e`. `None` = ele está parado numa pose e não recebe ordens.
async fn beside(channel: &Channel, e: &EntityState) -> Option<EntityState> {
    let [x, y, z] = at(e);
    let ask = TeleportRequest {
        session: session(),
        position: Some(Vec3 {
            x,
            y: y + 0.4,
            z: z - 3.0,
        }),
        ..TeleportRequest::default()
    };
    let moved = PlayerClient::new(channel.clone()).teleport(ask).await;
    moved.ok()?;
    pause(1.5).await;
    let npc_id = e.r#ref.as_ref()?.id.clone();
    let ask = MoveToRequest {
        session: session(),
        npc_id: npc_id.clone(),
        position: e.position,
        ..MoveToRequest::default()
    };
    let mut client = NpcClient::new(channel.clone());
    // Quem estava longe demora um pouco para acordar.
    let mut answer = client.move_to(ask.clone()).await;
    if answer.is_err() {
        pause(1.5).await;
        answer = client.move_to(ask).await;
    }
    if let Err(why) = answer {
        println!("      {npc_id} recusou: {}", why.message());
        return None;
    }
    let ask = FollowRequest {
        session: session(),
        npc_id: npc_id.clone(),
        stop: true,
        ..FollowRequest::default()
    };
    client.follow(ask).await.ok()?;
    let ask = GetNpcRequest {
        session: session(),
        npc_id,
    };
    client.get_npc(ask).await.map(Response::into_inner).ok()
}

async fn look(report: &mut Report, channel: &Channel) {
    let mut client = PlayerClient::new(channel.clone());
    let turn = |yaw, pitch| Rotation {
        yaw,
        pitch,
        ..Rotation::default()
    };
    let all = [
        (
            "olhar para -x",
            look_request::Target::Rotation(turn(90.0, 0.0)),
        ),
        (
            "olhar para +z",
            look_request::Target::Rotation(turn(0.0, 10.0)),
        ),
        (
            "virar mais 45 graus",
            look_request::Target::Delta(turn(45.0, 0.0)),
        ),
    ];
    for (what, target) in all {
        let ask = LookRequest {
            session: session(),
            target: Some(target),
            ..LookRequest::default()
        };
        report.ask(what, client.look(ask)).await;
    }
}

async fn weapons(report: &mut Report, channel: &Channel) {
    let mut client = PlayerClient::new(channel.clone());
    for slot in [2, 0, 4, 3] {
        let ask = SelectSlotRequest {
            session: session(),
            slot,
            ..SelectSlotRequest::default()
        };
        let what = format!("arma do lugar {slot}");
        report.ask(&what, client.select_slot(ask)).await;
        let ask = GetInventoryRequest {
            session: session(),
            ..GetInventoryRequest::default()
        };
        if let Some(bag) = report.ask("inventário", client.get_inventory(ask)).await {
            let name = |i: Option<mb_proto::v1::InventoryItem>| i.map(|i| i.name);
            println!(
                "      direita {:?}, esquerda {:?}",
                name(bag.main_hand),
                name(bag.off_hand)
            );
        }
    }
}

async fn someone(report: &mut Report, channel: &Channel, me: &EntityState) {
    let mut client = NpcClient::new(channel.clone());
    let ask = ListNpcsRequest {
        session: session(),
        ..ListNpcsRequest::default()
    };
    let all = report.ask("personagens", client.list_npcs(ask)).await;
    let all = all.map(|a| a.npcs).unwrap_or_default();
    for e in all.iter().take(12) {
        println!("      {} {:?} {:.1?}", e.r#type, e.name, at(e));
    }
    // Corpos do cenário e fogueiras também são personagens para o jogo.
    let active = |e: &EntityState| {
        e.alive
            && e.r#type != "c1000"
            && e.extra.get("active").and_then(Value::as_bool) == Some(true)
    };
    let mut found = None;
    for e in all.iter().filter(|e| active(e)).take(6) {
        if let Some(e) = beside(channel, e).await {
            found = Some(e);
            break;
        }
    }
    let Some(who) = &found else {
        return report.check("alguém ativo por perto", false);
    };
    let npc_id = who.r#ref.as_ref().map(|r| r.id.clone()).unwrap_or_default();
    let my_id = me.r#ref.as_ref().map(|r| r.id.clone()).unwrap_or_default();
    println!("personagem de teste: {npc_id} {}", who.r#type);
    let mut place = client.clone();
    let mut now = async || {
        let ask = GetNpcRequest {
            session: session(),
            npc_id: npc_id.clone(),
        };
        place.get_npc(ask).await.map(Response::into_inner).ok()
    };

    // Primeiro de costas para a pessoa: a inteligência do jogo, sozinha, quer o contrário.
    for (what, away) in [
        ("de costas para a pessoa", true),
        ("de frente para a pessoa", false),
    ] {
        heal(channel).await;
        let (Some(e), mine) = (now().await, at(&player(channel).await)) else {
            break;
        };
        let from = at(&e);
        let target = if away {
            look_at_request::Target::Position(Vec3 {
                x: from[0] + (from[0] - mine[0]) * 200.0,
                y: from[1],
                z: from[2] + (from[2] - mine[2]) * 200.0,
            })
        } else {
            look_at_request::Target::EntityId(my_id.clone())
        };
        let ask = LookAtRequest {
            session: session(),
            npc_id: npc_id.clone(),
            target: Some(target),
        };
        report.ask(what, client.look_at(ask)).await;
        let mut seen = Vec::new();
        for _ in 0..9 {
            pause(0.2).await;
            let Some(e) = now().await else { break };
            let (from, to) = (at(&e), at(&player(channel).await));
            let want = (from[0] - to[0]).atan2(to[2] - from[2]).to_degrees();
            let is = f64::from(e.rotation.map_or(0.0, |r| r.yaw));
            let off = (is - want + 540.0).rem_euclid(360.0) - 180.0;
            seen.push(off.abs());
        }
        println!("      graus até a pessoa: {seen:.0?}");
        // Quem acaba de acordar demora a virar, e o olhar dura 3 segundos: vale o final deles.
        let good = |off: &f64| if away { *off > 135.0 } else { *off < 45.0 };
        let last = &seen[seen.len().saturating_sub(3)..];
        report.check(
            &format!("ficou {what}"),
            !last.is_empty() && last.iter().all(good),
        );
    }
    let ask = SayRequest {
        session: session(),
        npc_id: npc_id.clone(),
        text: "Uma fala de teste.".into(),
        ..SayRequest::default()
    };
    report.ask("falar", client.say(ask)).await;
    let ask = PlayAnimationRequest {
        session: session(),
        npc_id: npc_id.clone(),
        animation: "3000".into(),
        ..PlayAnimationRequest::default()
    };
    report.ask("animação", client.play_animation(ask)).await;
    pause(3.0).await;

    // Primeiro para longe da pessoa, o contrário do que a inteligência do jogo quer. A linha é reta: com algo no caminho, outro lado.
    let mut arrived = false;
    for turn in [0.0_f64, 60.0, -60.0, 100.0, -100.0] {
        heal(channel).await;
        let (Some(e), mine) = (now().await, at(&player(channel).await)) else {
            break;
        };
        let from = at(&e);
        let angle = (from[2] - mine[2]).atan2(from[0] - mine[0]) + turn.to_radians();
        let to = [
            from[0] + angle.cos() * 5.0,
            from[1],
            from[2] + angle.sin() * 5.0,
        ];
        let ask = MoveToRequest {
            session: session(),
            npc_id: npc_id.clone(),
            position: Some(Vec3 {
                x: to[0],
                y: to[1],
                z: to[2],
            }),
            ..MoveToRequest::default()
        };
        report.ask("ir a um lugar", client.move_to(ask)).await;
        let mut left = f64::MAX;
        for _ in 0..6 {
            pause(0.7).await;
            let Some(e) = now().await else { break };
            left = left.min(far(at(&e), to));
        }
        println!(
            "      {turn}°: de {from:.1?} para {to:.1?}, faltaram {left:.1} m; pessoa em {mine:.1?}"
        );
        arrived = left < 1.6;
        if arrived {
            break;
        }
    }
    report.check("chegou", arrived);

    heal(channel).await;
    let ask = FollowRequest {
        session: session(),
        npc_id: npc_id.clone(),
        target_id: my_id.clone(),
        min_distance_m: 3.0,
        max_distance_m: 4.0,
        ..FollowRequest::default()
    };
    report.ask("seguir a pessoa", client.follow(ask)).await;
    let mut near = f64::MAX;
    for _ in 0..8 {
        pause(1.0).await;
        let Some(e) = now().await else { break };
        near = far(at(&e), at(&player(channel).await));
        println!("      a {near:.1} m da pessoa");
    }
    report.check("ficou perto", near < 5.0);

    heal(channel).await;
    pause(0.3).await;
    let before = player(channel).await.health;
    let ask = AttackTargetRequest {
        session: session(),
        npc_id: npc_id.clone(),
        target_id: my_id,
    };
    report
        .ask("atacar a pessoa", client.attack_target(ask))
        .await;
    pause(6.0).await;
    let after = player(channel).await.health;
    println!("      vida da pessoa: {before} para {after}");
    report.check("o golpe acertou", after < before);
    let ask = AttackTargetRequest {
        session: session(),
        npc_id,
        ..AttackTargetRequest::default()
    };
    report
        .ask("parar de atacar", client.attack_target(ask))
        .await;
    // Longe dos inimigos, para a próxima rodada.
    let ask = TeleportRequest {
        session: session(),
        position: me.position,
        ..TeleportRequest::default()
    };
    let mut client = PlayerClient::new(channel.clone());
    report.ask("voltar ao começo", client.teleport(ask)).await;
    // Dentro da pedra: o jogo devolve, e a resposta tem de dizer.
    let ask = TeleportRequest {
        session: session(),
        position: Some(Vec3 {
            x: 111.9,
            y: -57.6,
            z: 522.6,
        }),
        ..TeleportRequest::default()
    };
    report.check(
        "recusa ficar dentro da pedra",
        client.teleport(ask).await.is_err(),
    );
    heal(channel).await;
}

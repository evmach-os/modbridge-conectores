//! Teste de fumaça com o Cyberpunk 2077 de verdade: abre o bridge na porta padrão, espera o jogo e lista o jogador.
//!
//! Com o Studio e outros bridges fechados, a DLL instalada e um save carregado:
//!
//! ```text
//! MODBRIDGE_AO_VIVO=cyberpunk cargo test -p provas --test cyberpunk_ao_vivo -- --nocapture
//! ```
//!
//! `MODBRIDGE_AO_VIVO=cyberpunk-vr` exige também o VR ligado (F8 + V) e a cabeça visível, e vibra os controles.
//!
//! `MODBRIDGE_AO_VIVO=cyberpunk-npc` cria, move, faz falar, seguir e lutar, e remove personagens, a pé e num lugar aberto,
//! conferindo a posição lida. O jogador anda uns metros e volta. Não salve o jogo depois dele.
//!
//! `MODBRIDGE_AO_VIVO=cyberpunk-recusa`, com o menu do jogo aberto, confere que as ações são recusadas; numa cena, também.
//! `MODBRIDGE_AO_VIVO=cyberpunk-veiculo`, dentro de um, confere o mesmo para teleportar e sacar arma.
//! `MODBRIDGE_AO_VIVO=cyberpunk-limite` cria 8, confere que o 9º é recusado e remove todos de uma vez.
//! `MODBRIDGE_AO_VIVO=cyberpunk-seguir` mede a distância em que ela para, com o jogador parado e depois de ele andar.
//! `MODBRIDGE_AO_VIVO=cyberpunk-carregar` cria um personagem e dá 3 minutos para carregar outro save à mão: ele tem de sumir.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use mb_proto::v1::npc_client::NpcClient;
use mb_proto::v1::player_client::PlayerClient;
use mb_proto::v1::vr_client::VrClient;
use mb_proto::v1::world_client::WorldClient;
use mb_proto::v1::{
    AttackTargetRequest, DespawnRequest, EntityState, FollowRequest, GetInventoryRequest,
    GetNpcRequest, GetPlayersRequest, ListNpcsRequest, LookAtRequest, MoveToRequest, SayRequest,
    SelectSlotRequest, SpawnEntityRequest, TeleportRequest, Vec3, VrHand, VrHapticsRequest,
    VrStatusRequest, VrWatchRequest, look_at_request,
};
use modbridge_bridge_app::{BridgeOptions, start_bridge};
use tonic::Code;
use tonic::transport::{Channel, Endpoint};

const SESSION: &str = "cyberpunk-1";

async fn player(client: &mut PlayerClient<Channel>) -> Option<EntityState> {
    let request = GetPlayersRequest {
        session: SESSION.into(),
    };
    let reply = client.get_players(request).await.ok()?.into_inner();
    reply.players.into_iter().next()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn conecta_e_lista_o_jogador() {
    let wanted = std::env::var("MODBRIDGE_AO_VIVO").unwrap_or_default();
    if !wanted.starts_with("cyberpunk") {
        eprintln!("pulado: precisa do jogo aberto (MODBRIDGE_AO_VIVO=cyberpunk)");
        return;
    }
    let bridge = start_bridge(BridgeOptions {
        gamelink: SocketAddr::from((Ipv4Addr::LOCALHOST, 47800)),
        mock: false,
        ..BridgeOptions::for_tests()
    })
    .await
    .expect("a porta 47800 está livre?");
    let addr = bridge.control_tcp_addr().expect("Control API em TCP");
    let channel = Endpoint::from_shared(format!("http://{addr}"))
        .expect("URI")
        .connect()
        .await
        .expect("conecta");

    let mut players = PlayerClient::new(channel.clone());
    let found = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let Some(p) = player(&mut players).await {
                return p;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .await
    .expect("o jogo não conectou, ou não há save carregado");
    let at = found.position.expect("posição");
    println!(
        "jogador em {:.1} {:.1} {:.1}, vida {}",
        at.x, at.y, at.z, found.health
    );
    assert!(at.x.abs() + at.y.abs() + at.z.abs() > 0.0);
    assert!(found.health > 0.0);

    if wanted == "cyberpunk-vr" {
        vr(channel).await;
    } else if wanted == "cyberpunk-npc" {
        characters(channel, &found).await;
    } else if wanted == "cyberpunk-recusa" {
        refused(channel, &found, false).await;
    } else if wanted == "cyberpunk-veiculo" {
        refused(channel, &found, true).await;
    } else if wanted == "cyberpunk-limite" {
        crowd(channel, &at).await;
    } else if wanted == "cyberpunk-seguir" {
        keeps_distance(channel, &found).await;
    } else if wanted == "cyberpunk-carregar" {
        reload(channel, &at).await;
    }
    bridge.shutdown("fim do teste").await;
}

async fn vr(channel: Channel) {
    let mut vr = VrClient::new(channel);
    let request = VrStatusRequest {
        session: SESSION.into(),
    };
    let status = vr.get_status(request).await.expect("estado").into_inner();
    println!("{status:?}");
    assert!(status.active, "{}", status.failure);
    assert!(status.refresh_hz > 0.0 && !status.headset.is_empty());

    let request = VrWatchRequest {
        session: SESSION.into(),
        max_hz: 30,
    };
    let mut frames = vr.watch(request).await.expect("watch").into_inner();
    let mut last = 0;
    for _ in 0..30 {
        let f = tokio::time::timeout(Duration::from_secs(2), frames.message())
            .await
            .expect("quadros param de chegar")
            .expect("sem erro")
            .expect("aberto");
        assert!(f.captured_us >= last, "fora de ordem");
        last = f.captured_us;
        let head = f.head.expect("cabeça");
        assert!(head.tracked);
        let q = head.rotation.expect("giro");
        let norm = q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w;
        assert!((norm - 1.0).abs() < 0.01, "{norm}");
    }
    let buzz = VrHapticsRequest {
        session: SESSION.into(),
        hand: VrHand::Both as i32,
        strength: 0.5,
        duration_ms: 200,
    };
    vr.haptics(buzz).await.expect("vibra");
    println!("30 quadros e vibração: certo");
}

fn id(e: &EntityState) -> String {
    e.r#ref.as_ref().expect("id").id.clone()
}

fn far(a: &Vec3, b: &Vec3) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// As chamadas do teste, com a sessão já posta.
struct Live {
    world: WorldClient<Channel>,
    npc: NpcClient<Channel>,
    player: PlayerClient<Channel>,
}

impl Live {
    async fn spawn(&mut self, kind: &str, at: &Vec3) -> Result<EntityState, tonic::Status> {
        let request = SpawnEntityRequest {
            session: SESSION.into(),
            r#type: kind.into(),
            position: Some(*at),
            name: format!("Teste {kind}"),
            ..Default::default()
        };
        let started = std::time::Instant::now();
        let made = self.world.spawn_entity(request).await?.into_inner();
        println!(
            "{kind} em {:.1} s: {}",
            started.elapsed().as_secs_f64(),
            id(&made)
        );
        Ok(made)
    }

    async fn despawn(&mut self, npc: &str) {
        let request = DespawnRequest {
            session: SESSION.into(),
            entity_id: npc.into(),
        };
        self.world.despawn(request).await.expect("remove");
    }

    async fn npc(&mut self, npc: &str) -> Option<EntityState> {
        let request = GetNpcRequest {
            session: SESSION.into(),
            npc_id: npc.into(),
        };
        Some(self.npc.get_npc(request).await.ok()?.into_inner())
    }

    /// Espera o personagem ficar a até `near` metros de `at`.
    async fn arrives(&mut self, npc: &str, at: &Vec3, near: f64, what: &str) {
        let mut last = f64::MAX;
        for _ in 0..80 {
            let now = self
                .npc(npc)
                .await
                .expect("sumiu")
                .position
                .expect("posição");
            last = far(&now, at);
            if last <= near {
                println!("{what}: a {last:.1} m");
                return;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        panic!("{what}: parou a {last:.1} m");
    }

    async fn teleport(&mut self, who: &str, at: &Vec3) {
        let request = TeleportRequest {
            session: SESSION.into(),
            entity_id: who.into(),
            position: Some(*at),
            keep_rotation: true,
            ..Default::default()
        };
        self.player.teleport(request).await.expect("teleporta");
    }

    async fn follow(&mut self, npc: &str, target: &str, stop: bool) {
        let request = FollowRequest {
            session: SESSION.into(),
            npc_id: npc.into(),
            target_id: target.into(),
            stop,
            ..Default::default()
        };
        self.npc.follow(request).await.expect("segue");
    }

    async fn attack(&mut self, npc: &str, target: &str) -> Result<(), tonic::Status> {
        let request = AttackTargetRequest {
            session: SESSION.into(),
            npc_id: npc.into(),
            target_id: target.into(),
        };
        self.npc.attack_target(request).await.map(|_| ())
    }
}

/// Com o menu aberto ou numa cena, nada; num veículo, o que mexe no corpo do jogador.
async fn refused(channel: Channel, player: &EntityState, in_vehicle: bool) {
    let mut live = Live::new(channel);
    let at = player.position.expect("posição");
    let teleport = TeleportRequest {
        session: SESSION.into(),
        entity_id: id(player),
        position: Some(at),
        ..Default::default()
    };
    let teleport = live.player.teleport(teleport).await.expect_err("teleporta");
    let slot = SelectSlotRequest {
        session: SESSION.into(),
        slot: 0,
        ..Default::default()
    };
    let slot = live.player.select_slot(slot).await.expect_err("saca");
    let mut all = vec![teleport, slot];
    if !in_vehicle {
        all.push(live.spawn("Character.Judy", &at).await.expect_err("cria"));
    }
    for refusal in all {
        println!("recusa: {:?} {}", refusal.code(), refusal.message());
        assert_eq!(refusal.code(), Code::Unavailable);
    }
}

impl Live {
    fn new(channel: Channel) -> Self {
        Live {
            world: WorldClient::new(channel.clone()),
            npc: NpcClient::new(channel.clone()),
            player: PlayerClient::new(channel),
        }
    }
}

async fn crowd(channel: Channel, at: &Vec3) {
    let mut live = Live::new(channel);
    let mut made = Vec::new();
    for i in 0..8 {
        let angle = f64::from(i) * std::f64::consts::FRAC_PI_4;
        let place = Vec3 {
            x: at.x + 3.0 * angle.cos(),
            y: at.y + 3.0 * angle.sin(),
            z: at.z,
        };
        made.push(id(&live
            .spawn("Character.Judy", &place)
            .await
            .expect("cria")));
    }
    let extra = live.spawn("Character.Judy", at).await.expect_err("nono");
    println!("nono: {:?} {}", extra.code(), extra.message());
    assert_eq!(extra.code(), Code::Unavailable);

    // Como o host faz quando o projeto para.
    let started = std::time::Instant::now();
    let calls = made.iter().map(|npc| {
        let mut world = live.world.clone();
        let request = DespawnRequest {
            session: SESSION.into(),
            entity_id: npc.clone(),
        };
        tokio::spawn(async move { world.despawn(request).await.map(|_| ()) })
    });
    let calls: Vec<_> = calls.collect();
    for call in calls {
        let reply = call.await.expect("tarefa");
        let took = started.elapsed().as_secs_f64();
        println!("removida em {took:.1} s: {reply:?}");
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    for npc in &made {
        assert!(live.npc(npc).await.is_none(), "ainda está lá");
    }
    let again = live.spawn("Character.Judy", at).await.expect("há vaga");
    live.despawn(&id(&again)).await;
}

async fn keeps_distance(channel: Channel, player: &EntityState) {
    let mut live = Live::new(channel);
    let (me, home) = (id(player), player.position.expect("posição"));
    let yaw = f64::from(player.rotation.expect("giro").yaw).to_radians();
    let spot = |ahead: f64| Vec3 {
        x: home.x + ahead * yaw.sin(),
        y: home.y + ahead * yaw.cos(),
        z: home.z,
    };
    let judy = live
        .spawn("Character.Judy", &spot(3.0))
        .await
        .expect("cria");
    let judy = id(&judy);
    for (from, wanted) in [(4.5, 2.0), (6.0, 2.0), (8.0, 2.0), (8.0, 4.0), (1.0, 3.0)] {
        live.teleport(&judy, &spot(from)).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let request = FollowRequest {
            session: SESSION.into(),
            npc_id: judy.clone(),
            target_id: me.clone(),
            min_distance_m: wanted,
            ..Default::default()
        };
        live.npc.follow(request).await.expect("segue");
        tokio::time::sleep(Duration::from_secs(5)).await;
        let now = live.npc(&judy).await.expect("viva").position.unwrap();
        println!(
            "parado, de {from} m, pedindo {wanted} m: ficou a {:.1} m",
            far(&now, &home)
        );
    }
    let away = spot(6.0);
    live.teleport("", &away).await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let now = live.npc(&judy).await.expect("viva").position.unwrap();
    println!(
        "o jogador andou, pedindo 3 m: ficou a {:.1} m",
        far(&now, &away)
    );
    live.teleport("", &home).await;
    live.despawn(&judy).await;
}

async fn reload(channel: Channel, at: &Vec3) {
    let mut live = Live::new(channel);
    let old = id(&live.spawn("Character.Judy", at).await.expect("cria"));
    println!("carregue um save agora");
    let mut gone = false;
    for _ in 0..360 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let playing = player(&mut live.player).await;
        gone |= playing.is_none();
        let Some(now) = playing.filter(|_| gone).and_then(|p| p.position) else {
            continue;
        };
        tokio::time::sleep(Duration::from_secs(8)).await;
        assert!(live.npc(&old).await.is_none(), "sobrou do save anterior");
        println!("o personagem sumiu com o save anterior");
        let new = id(&live
            .spawn("Character.Judy", &now)
            .await
            .expect("cria de novo"));
        live.despawn(&new).await;
        println!("criou e removeu outro no save novo");
        return;
    }
    panic!("nenhum save foi carregado");
}

async fn characters(channel: Channel, player: &EntityState) {
    let mut live = Live::new(channel);
    let me = id(player);
    let home = player.position.expect("posição");
    let yaw = f64::from(player.rotation.expect("giro").yaw).to_radians();
    // `ahead` metros à frente do jogador e `side` à direita.
    let spot = |ahead: f64, side: f64| Vec3 {
        x: home.x + ahead * yaw.sin() + side * yaw.cos(),
        y: home.y + ahead * yaw.cos() - side * yaw.sin(),
        z: home.z,
    };

    let near = spot(2.5, 0.0);
    let judy = live.spawn("Character.Judy", &near).await.expect("cria");
    assert_eq!(judy.name, "Teste Character.Judy");
    assert!(judy.extra.contains_key("spawned_by"));
    assert!(far(&judy.position.expect("posição"), &near) < 1.0);
    let judy = id(&judy);

    let say = SayRequest {
        session: SESSION.into(),
        npc_id: judy.clone(),
        text: "Oi! Eu sou um teste do ModBridge.".into(),
        ..Default::default()
    };
    let said = live.npc.say(say).await.expect("fala").into_inner();
    println!("{}: {:?}", said.message, said.data);
    tokio::time::sleep(Duration::from_secs(2)).await;

    let to = spot(-3.0, 1.0);
    let go = MoveToRequest {
        session: SESSION.into(),
        npc_id: judy.clone(),
        position: Some(to),
        ..Default::default()
    };
    live.npc.move_to(go).await.expect("move");
    live.arrives(&judy, &to, 1.5, "andou até o ponto").await;

    let look = LookAtRequest {
        session: SESSION.into(),
        npc_id: judy.clone(),
        target: Some(look_at_request::Target::EntityId(me.clone())),
    };
    live.npc.look_at(look).await.expect("olha");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let now = live.npc(&judy).await.expect("viva");
    let (at, turned) = (now.position.unwrap(), f64::from(now.rotation.unwrap().yaw));
    let wanted = (home.x - at.x).atan2(home.y - at.y).to_degrees();
    let off = (turned - wanted + 540.0).rem_euclid(360.0) - 180.0;
    println!("olha para o jogador com erro de {off:.0} graus");
    assert!(off.abs() < 30.0);

    live.follow(&judy, &me, false).await;
    let away = spot(-7.5, -2.0);
    live.teleport("", &away).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let at = self::player(&mut live.player).await.expect("jogador");
    assert!(far(&at.position.expect("posição"), &away) < 2.0);
    live.arrives(&judy, &away, 4.0, "seguiu o jogador").await;
    live.follow(&judy, &me, true).await;
    live.teleport("", &home).await;
    tokio::time::sleep(Duration::from_secs(1)).await;

    // O que não pode.
    let unknown = live.spawn("Character.NaoExisteNoJogo", &near).await;
    println!(
        "registro que não existe: {}",
        unknown.expect_err("recusa").message()
    );
    let list = ListNpcsRequest {
        session: SESSION.into(),
        ..Default::default()
    };
    let all = live.npc.list_npcs(list).await.expect("lista").into_inner();
    if let Some(other) = all
        .npcs
        .iter()
        .find(|n| !n.extra.contains_key("spawned_by"))
    {
        let refused = live.attack(&id(other), &me).await.expect_err("recusa");
        assert_eq!(refused.code(), Code::InvalidArgument);
        println!("de outro: {}", refused.message());
    }

    // Um não luta, o outro luta.
    let gang = "Character.tyger_claws_gangster1_ranged1_nue_wa";
    let gang = live.spawn(gang, &spot(-6.0, -1.0)).await.expect("cria");
    println!(
        "Judy ataca: {:?}",
        live.attack(&judy, &id(&gang))
            .await
            .map_err(|e| e.message().to_string())
    );
    live.attack(&id(&gang), &judy).await.expect("ataca");
    tokio::time::sleep(Duration::from_secs(6)).await;
    let hurt = live.npc(&judy).await.map(|n| (n.health, n.max_health));
    println!("vida da Judy depois do ataque: {hurt:?}");
    live.attack(&id(&gang), "").await.expect("para");

    let slot = SelectSlotRequest {
        session: SESSION.into(),
        slot: 0,
        ..Default::default()
    };
    let drawn = live.player.select_slot(slot).await;
    println!("arma: {:?}", drawn.as_ref().map_err(|e| e.message()));
    tokio::time::sleep(Duration::from_secs(2)).await;
    let bag = GetInventoryRequest {
        session: SESSION.into(),
        ..Default::default()
    };
    let started = std::time::Instant::now();
    let bag = live
        .player
        .get_inventory(bag)
        .await
        .expect("itens")
        .into_inner();
    println!(
        "inventário em {} ms: {} itens, mão {:?}, barra {:?}, um da mochila {:?}",
        started.elapsed().as_millis(),
        bag.backpack.len(),
        bag.main_hand,
        bag.hotbar
            .iter()
            .map(|i| (&i.name, &i.kinds))
            .collect::<Vec<_>>(),
        bag.backpack.first()
    );
    // Em casa e nas lojas o jogo não deixa sacar; aí a recusa tem de ser verdade.
    let expected = if drawn.is_ok() { 0 } else { -1 };
    assert_eq!(bag.selected_slot, expected);
    assert!(!bag.backpack.is_empty());

    live.despawn(&judy).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(live.npc(&judy).await.is_none(), "ainda está lá");
    println!("removida; a outra fica para o fim da sessão remover");
}

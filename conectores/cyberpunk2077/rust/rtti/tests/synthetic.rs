//! Um jogo de mentira na memória, com os mesmos formatos do executável 2.51: tipos, instância, jogador, NPCs. Confere
//! a leitura inteira e que memória estragada nunca derruba nem trava.

use std::cell::RefCell;
use std::collections::HashMap;

#[cfg(debug_assertions)]
use mb_cyberpunk_rtti::dump;
use mb_cyberpunk_rtti::game::{Check, Game, Slots};
use mb_cyberpunk_rtti::memory::Memory;
use mb_cyberpunk_rtti::names::{cname, fnv32, fold, stat_pool, tweak_id};
use mb_cyberpunk_rtti::rtti::Rtti;
use mb_cyberpunk_rtti::session::{Collector, check_loaded};
use mb_cyberpunk_rtti::space;
use mb_cyberpunk_rtti::state::entity_id;
use mb_cyberpunk_rtti::version::{GameVersion, VERSIONS};
use mb_shim::reading::answer;
use mb_shim::v1::{
    Command, GetNpcRequest, GetPlayersRequest, JumpRequest, ListNpcsRequest, ResultCode,
};
use mb_shim::v1::{command::Op, command_result::Payload, value::Kind};

const BASE: u64 = 0x1_4000_0000;
const HEAP: u64 = 0x2_0000_0000;
const PAGE: u64 = 4096;
const PLAYER: u64 = 1;
const NPC_NEAR: u64 = 0xAA00_0000_0010;
const NPC_FAR: u64 = 0xAA00_0000_0020;

fn v() -> &'static GameVersion {
    &VERSIONS[0]
}

/// Memória esparsa: página que não existe não pode ser lida.
#[derive(Default, Clone)]
struct Fake {
    pages: HashMap<u64, Vec<u8>>,
    next: u64,
    /// Classe → endereço do descritor.
    types: HashMap<String, u64>,
}

impl Memory for &Fake {
    fn read(&self, addr: u64, buf: &mut [u8]) -> bool {
        for (i, b) in buf.iter_mut().enumerate() {
            let Some(at) = addr.checked_add(i as u64) else {
                return false;
            };
            let Some(page) = self.pages.get(&(at / PAGE)) else {
                return false;
            };
            *b = page[(at % PAGE) as usize];
        }
        true
    }
}

struct Prop<'a>(&'a str, &'a str, u32, bool);

impl Fake {
    fn write(&mut self, addr: u64, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            let at = addr + i as u64;
            self.pages
                .entry(at / PAGE)
                .or_insert_with(|| vec![0; PAGE as usize])[(at % PAGE) as usize] = *b;
        }
    }

    fn u32(&mut self, addr: u64, v: u32) {
        self.write(addr, &v.to_le_bytes());
    }

    fn u64(&mut self, addr: u64, v: u64) {
        self.write(addr, &v.to_le_bytes());
    }

    fn f32s(&mut self, addr: u64, v: &[f32]) {
        for (i, x) in v.iter().enumerate() {
            self.write(addr + i as u64 * 4, &x.to_le_bytes());
        }
    }

    fn alloc(&mut self, size: u64) -> u64 {
        let at = HEAP + self.next;
        self.next += size.next_multiple_of(16) + 16;
        for page in at / PAGE..=(at + size) / PAGE {
            self.pages
                .entry(page)
                .or_insert_with(|| vec![0; PAGE as usize]);
        }
        at
    }

    fn name(&mut self, text: &str) -> u64 {
        let hash = cname(text);
        let bucket = BASE + u64::from(v().name_pool) + 0x18 + (hash & 0x7_FFFF) * 8;
        let old = (&*self).u64(bucket).unwrap_or(0);
        // No jogo os nós de nome não são alinhados a 8.
        let node = self.alloc(4 + 0x14 + 256) + 4;
        self.u64(node, hash);
        self.u64(node + 8, old);
        self.u32(node + 0x10, text.len() as u32);
        self.write(node + 0x14, text.as_bytes());
        self.u64(bucket, node);
        hash
    }

    /// Mapa do motor com `(hash, chave, resto do nó a partir de +0x10)`.
    fn map(&mut self, at: u64, stride: u32, items: &[(u32, u64, Vec<u8>)]) {
        let capacity = 7u32;
        let buckets = self.alloc(u64::from(capacity) * 4);
        let nodes = self.alloc(items.len() as u64 * u64::from(stride));
        for b in 0..capacity {
            self.u32(buckets + u64::from(b) * 4, u32::MAX);
        }
        for (i, (hash, key, rest)) in items.iter().enumerate() {
            let node = nodes + i as u64 * u64::from(stride);
            let bucket = buckets + u64::from(hash % capacity) * 4;
            let head = (&*self).u32(bucket).unwrap();
            self.u32(node, head);
            self.u32(node + 4, *hash);
            self.u64(node + 8, *key);
            self.write(node + 0x10, rest);
            self.u32(bucket, i as u32);
        }
        self.u64(at, buckets);
        self.u32(at + 8, items.len() as u32);
        self.u32(at + 0xC, capacity);
        self.u64(at + 0x10, nodes);
        self.u32(at + 0x18, items.len() as u32);
        self.u32(at + 0x1C, stride);
    }

    fn array(&mut self, at: u64, data: u64, count: u32) {
        self.u64(at, data);
        self.u32(at + 8, count);
        self.u32(at + 12, count);
    }

    /// Tabela virtual cujo `GetType` devolve a constante `kind`.
    fn kind_vtable(&mut self, kind: u8) -> u64 {
        let code = self.alloc(16);
        self.write(code, &[0xB0, kind, 0xC3]);
        let table = self.alloc(0x100);
        self.u64(table + 0x20, code);
        table
    }

    fn plain(&mut self, name: &str, kind: u8) -> u64 {
        let table = self.kind_vtable(kind);
        let t = self.alloc(0x40);
        self.u64(t, table);
        self.name(name);
        self.types.insert(name.into(), t);
        t
    }

    fn class(&mut self, name: &str, parent: &str, size: u32, props: &[Prop]) -> u64 {
        let table = self.kind_vtable(2);
        let c = self.alloc(0x120);
        self.u64(c, table);
        let hash = self.name(name);
        self.u64(c + 0x10, self.types.get(parent).copied().unwrap_or(0));
        self.u64(c + 0x18, hash);
        self.u32(c + 0x68, size);
        let list = self.alloc(props.len() as u64 * 8 + 8);
        for (i, Prop(name, ty, offset, script)) in props.iter().enumerate() {
            let p = self.alloc(0x30);
            let hash = self.name(name);
            self.u64(p, self.types.get(*ty).copied().unwrap_or(0));
            self.u64(p + 8, hash);
            self.u32(p + 0x20, *offset);
            self.u64(p + 0x28, if *script { 1 << 21 } else { 0 });
            self.u64(list + i as u64 * 8, p);
        }
        self.array(c + 0x28, list, props.len() as u32);
        self.types.insert(name.into(), c);
        c
    }

    fn enumeration(&mut self, name: &str, items: &[(&str, u64)]) {
        let e = self.plain(name, 5);
        self.write(e + 0x20, &[4]);
        let names = self.alloc(items.len() as u64 * 8);
        let values = self.alloc(items.len() as u64 * 8);
        for (i, (n, value)) in items.iter().enumerate() {
            let hash = self.name(n);
            self.u64(names + i as u64 * 8, hash);
            self.u64(values + i as u64 * 8, *value);
        }
        self.array(e + 0x28, names, items.len() as u32);
        self.array(e + 0x38, values, items.len() as u32);
    }

    fn handle(&mut self, at: u64, object: u64) {
        let counter = self.alloc(8);
        self.u32(counter, 1);
        self.u32(counter + 4, 1);
        self.u64(at, object);
        self.u64(at + 8, counter);
    }

    fn object(&mut self, class: &str, size: u64) -> u64 {
        let o = self.alloc(size);
        self.u64(o + 0x30, self.types[class]);
        o
    }

    fn place(&mut self, at: u64, position: [f64; 3], quat: [f32; 4]) {
        for (i, p) in position.iter().enumerate() {
            self.u32(at + i as u64 * 4, ((p * 131_072.0) as i32) as u32);
        }
        self.f32s(at + 0x10, &quat);
    }

    fn entity(&mut self, class: &str, id: u64, position: [f64; 3], quat: [f32; 4]) -> u64 {
        let e = self.object(class, 0x700);
        self.u64(e + 0x28, id + 0x1000);
        self.u64(e + 0x48, id);
        self.write(e + 0x156, &[4]);
        let t = self.alloc(0x120);
        self.u64(e + 0xB0, t);
        self.place(t + 0xE0, position, quat);
        self.u64(e + 0x260, tweak_id("Character.Teste"));
        e
    }
}

fn pool_node(entity: u64, max: f32, percent: f32) -> (u32, u64, Vec<u8>) {
    let mut rest = vec![0u8; 0x1C8 - 0x10];
    rest[0x8..0xC].copy_from_slice(&27u32.to_le_bytes());
    rest[0x1A8..0x1AC].copy_from_slice(&max.to_le_bytes());
    rest[0x1B0..0x1B4].copy_from_slice(&percent.to_le_bytes());
    (stat_pool(entity, 27), entity, rest)
}

/// Giro de -90 graus em Z: o jogador olha para leste.
const EAST: [f32; 4] = [
    0.0,
    0.0,
    -std::f32::consts::FRAC_1_SQRT_2,
    std::f32::consts::FRAC_1_SQRT_2,
];
const NORTH: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn build() -> Fake {
    let mut f = Fake::default();
    let at = |rva: u32| BASE + u64::from(rva);
    // Cabeçalho PE, só a data.
    f.u32(BASE + 0x3C, 0x100);
    f.u32(BASE + 0x108, v().timestamp);
    // Tipos.
    f.plain("Float", 1);
    f.enumeration("gamedataStatPoolType", &[("Armor", 3), ("Health", 27)]);
    f.enumeration("gamedataEquipmentArea", &[("ArmsCW", 4), ("Weapon", 30)]);
    f.class("entEntity", "", 0x160, &[]);
    f.class("gameObject", "entEntity", 0x240, &[]);
    f.class("gamePuppet", "gameObject", 0x618, &[]);
    f.class("gameItemObject", "gameObject", 0x2D0, &[]);
    f.class("ScriptedPuppet", "gamePuppet", 0x700, &[]);
    f.class("PlayerPuppet", "ScriptedPuppet", 0x700, &[]);
    f.class("NPCPuppet", "ScriptedPuppet", 0x700, &[]);
    f.class("WeaponObject", "gameItemObject", 0x300, &[]);
    f.class("Lamp", "gameObject", 0x240, &[]);
    let systems = [
        ("cpPlayerSystem", 0x605C0, v().vt_player_system),
        ("gameCameraSystem", 0x780, v().vt_camera_system),
        ("gameStatPoolsSystem", 0x1A8, v().vt_stat_pools),
        ("gameTransactionSystem", 0x180, v().vt_transactions),
        ("gameScriptableSystemsContainer", 0xA0, 0x100),
    ];
    for (name, size, _) in systems {
        f.class(name, "", size, &[]);
    }
    f.class("gameSEquipSlot", "", 0x30, &[Prop("itemID", "", 8, false)]);
    f.class(
        "gameSEquipArea",
        "",
        0x20,
        &[
            Prop("areaType", "gamedataEquipmentArea", 0, false),
            Prop("equipSlots", "", 8, false),
        ],
    );
    f.class(
        "gameSLoadout",
        "",
        0x10,
        &[Prop("equipAreas", "", 0, false)],
    );
    f.class(
        "EquipmentSystemPlayerData",
        "",
        0x40,
        &[
            Prop("ownerID", "", 0, true),
            Prop("equipment", "gameSLoadout", 0x10, true),
        ],
    );
    f.class(
        "EquipmentSystem",
        "",
        0x40,
        &[Prop("m_ownerData", "", 0, true)],
    );
    let types: Vec<_> = f
        .types
        .iter()
        .map(|(n, a)| (fold(cname(n)), cname(n), a.to_le_bytes().to_vec()))
        .collect();
    f.write(at(v().type_system_ready), &[1]);
    f.u64(at(v().type_system), at(v().type_system_vtable));
    f.map(at(v().type_system) + 0x10, 0x18, &types);

    // Motor → sessão → instância → sistemas.
    let (engine, session, instance) = (f.alloc(0x400), f.alloc(0x40), f.alloc(0x140));
    f.u64(at(v().engine), engine);
    f.u64(engine, at(v().vt_engine));
    f.u64(engine + 0x348, session);
    f.u64(session + 0x10, instance);
    f.u64(instance, at(v().vt_game_instance));
    let mut addr = HashMap::new();
    let mut nodes = Vec::new();
    for (name, size, table) in systems {
        let s = f.alloc(size.into());
        f.u64(s, at(table));
        addr.insert(name, s);
        let class = f.types[name];
        nodes.push((fnv32(&class.to_le_bytes()), class, s.to_le_bytes().to_vec()));
    }
    f.map(instance + 8, 0x18, &nodes);

    // Entidades.
    let player = f.entity("PlayerPuppet", PLAYER, [100.0, -20.5, 7.0], NORTH);
    let near = f.entity("NPCPuppet", NPC_NEAR, [103.0, -16.5, 7.0], NORTH);
    let far = f.entity("NPCPuppet", NPC_FAR, [900.0, 0.0, 7.0], NORTH);
    let lamp = f.entity("Lamp", 0x30, [101.0, -20.5, 9.0], NORTH);
    f.handle(addr["cpPlayerSystem"] + 0x60580, player);
    let registry = f.alloc(0x100);
    f.u64(registry, at(v().vt_entity_registry));
    let world = f.alloc(0x100);
    f.u64(instance + 0x78, world);
    f.u64(world + 0xD0, registry);
    let mut nodes = Vec::new();
    for (id, object) in [
        (PLAYER, player),
        (NPC_NEAR, near),
        (NPC_FAR, far),
        (0x30, lamp),
    ] {
        let h = f.alloc(16);
        f.handle(h, object);
        nodes.push((id as u32, id, (&f).array::<16>(h).unwrap().to_vec()));
    }
    f.map(registry + 0x50, 0x20, &nodes);

    // Vida, câmera e arma.
    f.map(
        addr["gameStatPoolsSystem"] + 0xA8,
        0x1C8,
        &[
            pool_node(PLAYER, 250.0, 40.0),
            pool_node(NPC_NEAR, 80.0, 0.0),
        ],
    );
    let camera = addr["gameCameraSystem"] + 0x500;
    f.place(camera, [100.0, -20.5, 8.7], EAST);
    f.f32s(camera + 0x20, &[80.0]);
    let weapon = f.object("WeaponObject", 0x300);
    f.u64(weapon + 0x288, tweak_id("Items.Preset_Lexington_Default"));
    let holder = f.alloc(0x120);
    let slots = f.alloc(0x120);
    f.u64(slots, tweak_id("AttachmentSlots.WeaponLeft"));
    f.u64(slots + 0x90, tweak_id("AttachmentSlots.WeaponRight"));
    f.handle(slots + 0x98, weapon);
    f.array(holder + 0xB0, slots, 2);
    let h = f.alloc(16);
    f.handle(h, holder);
    let rest = (&f).array::<16>(h).unwrap().to_vec();
    f.map(
        addr["gameTransactionSystem"] + 0x80,
        0x20,
        &[((PLAYER + 0x1000) as u32, PLAYER + 0x1000, rest)],
    );

    // Espaços: 6 de arma (2 usados), 1 de braço vazio.
    let system = f.object("EquipmentSystem", 0x40);
    let owners = f.alloc(16);
    f.u64(system + 0x38, owners);
    let data = f.object("EquipmentSystemPlayerData", 0x40);
    let list = f.alloc(16);
    f.handle(list, data);
    f.array(owners, list, 1);
    let values = f.alloc(0x40);
    f.u64(data + 0x38, values);
    f.u64(values, PLAYER);
    let areas = f.alloc(0x40);
    f.array(values + 0x10, areas, 2);
    for (i, (kind, total, used)) in [(30, 6, 2), (4, 1, 0)].into_iter().enumerate() {
        let area = areas + i as u64 * 0x20;
        f.u32(area, kind);
        let slots = f.alloc(0x30 * u64::from(total));
        for s in 0..used {
            f.u64(slots + s * 0x30 + 8, 0x12_3456_789A);
        }
        f.array(area + 8, slots, total);
    }
    let list = f.alloc(16);
    f.handle(list, system);
    f.array(addr["gameScriptableSystemsContainer"] + 0x58, list, 1);
    f
}

fn ready(f: &Fake) -> Game<&Fake> {
    let mut g = Game::new(Rtti::open(f, BASE, v()).unwrap().unwrap(), v());
    assert_eq!(g.check(), Check::Ready);
    g
}

#[test]
fn reads_the_player() {
    let f = build();
    let p = ready(&f).player(true).unwrap();
    assert_eq!(
        (p.entity.id, p.entity.class.as_str(), p.entity.is_npc),
        (PLAYER, "PlayerPuppet", false)
    );
    assert_eq!(p.entity.position, [100.0, -20.5, 7.0]);
    let health = p.entity.health.unwrap();
    assert_eq!((health.current, health.max), (100.0, 250.0));
    let camera = p.camera.unwrap();
    assert!((camera.rotation.angles().yaw - 90.0).abs() < 0.01 && camera.fov == 80.0);
    let weapon = p.weapon.unwrap();
    assert_eq!(
        (weapon.record, weapon.class.as_str()),
        (tweak_id("Items.Preset_Lexington_Default"), "WeaponObject")
    );
    let equipment = p.equipment.unwrap();
    assert_eq!(equipment["Weapon"], Slots { total: 6, used: 2 });
    assert_eq!(equipment["ArmsCW"], Slots { total: 1, used: 0 });
}

#[test]
fn lists_only_npcs_in_range() {
    let f = build();
    let g = ready(&f);
    assert_eq!(g.scan(), Some(3)); // os dois NPCs e o jogador; a luminária não
    let near = g.npcs([100.0, -20.5, 7.0], PLAYER, 100.0, 10);
    assert_eq!(near.len(), 1);
    assert_eq!(
        (near[0].id, near[0].class.as_str()),
        (NPC_NEAR, "NPCPuppet")
    );
    assert_eq!(near[0].health.unwrap().current, 0.0);
    let all = g.npcs([100.0, -20.5, 7.0], PLAYER, 5000.0, 10);
    assert_eq!(
        all.iter().map(|e| e.id).collect::<Vec<_>>(),
        [NPC_NEAR, NPC_FAR]
    );
    assert_eq!(all[1].health, None);
    assert_eq!(g.npcs([100.0, -20.5, 7.0], PLAYER, 5000.0, 1).len(), 1);
    assert!((space::distance(near[0].position, [100.0, -20.5, 7.0]) - 5.0).abs() < 1e-9);
}

#[test]
fn state_and_commands_follow_the_contract() {
    let f = build();
    let g = ready(&f);
    let now = Collector::default().collect(&g);
    assert_eq!(now.len(), 2);
    let player = &now[0];
    assert_eq!(player.r#ref.as_ref().unwrap().id, entity_id(PLAYER));
    assert_eq!(player.tags, ["player", "local"]);
    // A câmera está na cabeça do jogador, então a orientação é a dela.
    assert!((player.rotation.unwrap().yaw - 90.0).abs() < 0.01);
    assert!(matches!(
        player.extra["equipment"].kind,
        Some(Kind::MapValue(_))
    ));
    assert!(!now[1].alive);

    let ask = |op| {
        answer(
            &Command {
                request_id: 7,
                timeout_ms: 0,
                op: Some(op),
            },
            &now,
        )
    };
    let r = ask(Op::GetPlayers(GetPlayersRequest::default()));
    assert!(
        matches!(r.payload, Some(Payload::Players(p)) if p.players.len() == 1) && r.request_id == 7
    );
    let list = |r: ListNpcsRequest| match ask(Op::ListNpcs(r)).payload {
        Some(Payload::Npcs(n)) => n.npcs.len(),
        other => panic!("{other:?}"),
    };
    assert_eq!(list(ListNpcsRequest::default()), 1);
    let near = now[0].position;
    assert_eq!(
        list(ListNpcsRequest {
            near,
            radius_m: 4.0,
            ..Default::default()
        }),
        0
    );
    assert_eq!(
        list(ListNpcsRequest {
            r#type: "Outro".into(),
            ..Default::default()
        }),
        0
    );
    let get = |id: String| {
        ask(Op::GetNpc(GetNpcRequest {
            session: String::new(),
            npc_id: id,
        }))
        .code
    };
    assert_eq!(get(entity_id(NPC_NEAR)), ResultCode::Ok as i32);
    assert_eq!(get("0x1".into()), ResultCode::NotFound as i32);
    assert_eq!(
        ask(Op::Jump(JumpRequest::default())).code,
        ResultCode::Unsupported as i32
    );
}

#[test]
fn refuses_what_it_does_not_know() {
    // Outro executável carregado.
    let mut f = build();
    assert!(check_loaded(&&f, BASE, v()).is_ok());
    f.u32(BASE + 0x108, 1);
    assert!(check_loaded(&&f, BASE, v()).is_err());

    // Ainda abrindo: espera, não é erro.
    let mut f = build();
    f.write(BASE + u64::from(v().type_system_ready), &[0]);
    assert!(Rtti::open(&f, BASE, v()).unwrap().is_none());

    // Outra coisa no lugar do sistema de tipos.
    let mut f = build();
    f.u64(BASE + u64::from(v().type_system), 0x1234);
    assert!(Rtti::open(&f, BASE, v()).is_err());

    // Uma classe conhecida mudou de tamanho.
    let mut f = build();
    let class = f.types["gameObject"];
    f.u32(class + 0x68, 0x248);
    let mut g = Game::new(Rtti::open(&f, BASE, v()).unwrap().unwrap(), v());
    assert!(matches!(g.check(), Check::Mismatch(why) if why.contains("gameObject")));
}

#[test]
fn main_menu_is_not_an_error() {
    let mut f = build();
    let engine = (&f).u64(BASE + u64::from(v().engine)).unwrap();
    f.u64(engine + 0x348, 0);
    let g = ready(&f);
    assert!(g.player(true).is_none() && g.scan().is_none());
    assert!(Collector::default().collect(&g).is_empty());
    assert!(g.diagnose().contains("menu"));
}

#[test]
fn freed_objects_are_skipped() {
    let mut f = build();
    // Zera o contador do NPC: o objeto foi solto pelo jogo.
    let engine = (&f).u64(BASE + u64::from(v().engine)).unwrap();
    let instance = (&f).u64((&f).u64(engine + 0x348).unwrap() + 0x10).unwrap();
    let world = (&f).u64(instance + 0x78).unwrap();
    let registry = (&f).u64(world + 0xD0).unwrap();
    let nodes = (&f).u64(registry + 0x60).unwrap();
    let counter = (&f).u64(nodes + 0x20 + 0x18).unwrap();
    f.u32(counter, 0);
    let g = ready(&f);
    g.scan();
    assert!(g.npcs([100.0, -20.5, 7.0], PLAYER, 100.0, 10).is_empty());
}

#[cfg(debug_assertions)]
#[test]
fn dump_lists_types() {
    let f = build();
    let g = ready(&f);
    let text = dump::text(&g.rtti).unwrap();
    assert!(text.contains(
        "Class gameSEquipArea tamanho=0x20 flags=0x0\n  +0x0 areaType : gamedataEquipmentArea"
    ));
    assert!(text.contains("Class NPCPuppet : ScriptedPuppet"));
    assert!(text.contains("Enum gamedataStatPoolType\n  Armor = 3\n  Health = 27"));
}

/// Leitura que estraga bytes ao acaso, como se o jogo mudasse a memória no meio.
struct Noisy<'a> {
    inner: &'a Fake,
    state: RefCell<u64>,
    rate: u64,
}

impl Memory for Noisy<'_> {
    fn read(&self, addr: u64, buf: &mut [u8]) -> bool {
        let ok = (&self.inner).read(addr, buf);
        let mut s = self.state.borrow_mut();
        for b in buf.iter_mut() {
            *s ^= *s << 13;
            *s ^= *s >> 7;
            *s ^= *s << 17;
            if s.is_multiple_of(self.rate) {
                *b = (*s >> 32) as u8;
            }
        }
        ok && !s.is_multiple_of(self.rate)
    }
}

#[test]
fn corrupted_memory_never_panics() {
    let f = build();
    let mut reads = 0;
    for seed in 1..=400u64 {
        let rate = [200, 2_000, 20_000, 100_000][seed as usize % 4];
        let mem = Noisy {
            inner: &f,
            state: RefCell::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
            rate,
        };
        let Ok(Some(rtti)) = Rtti::open(mem, BASE, v()) else {
            continue;
        };
        let mut g = Game::new(rtti, v());
        if g.check() != Check::Ready {
            continue;
        }
        for _ in 0..5 {
            reads += Collector::default().collect(&g).len();
            g.diagnose();
        }
        #[cfg(debug_assertions)]
        dump::text(&g.rtti);
    }
    assert!(reads > 0, "o teste precisa chegar à leitura");
}

/// Um VR que começa desligado.
#[derive(Default)]
struct FakeVr {
    on: std::sync::atomic::AtomicBool,
    pulses: std::sync::Mutex<Vec<(i32, u32)>>,
    slot: std::sync::Mutex<Option<std::sync::Arc<mb_vr_rules::Slot>>>,
    /// A primeira regra da tabela sai uma vez.
    fire: std::sync::atomic::AtomicBool,
}

impl mb_cyberpunk_rtti::session::VrSource for FakeVr {
    fn frame(&self) -> mb_shim::v1::VrFrame {
        let active = self.on.load(std::sync::atomic::Ordering::SeqCst);
        mb_shim::v1::VrFrame {
            status: Some(mb_shim::v1::VrStatus {
                active,
                failure: if active { "" } else { "desligado" }.into(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn haptics(&self, r: &mb_shim::v1::VrHapticsRequest) -> Result<(), String> {
        self.pulses.lock().unwrap().push((r.hand, r.duration_ms));
        Ok(())
    }

    fn rules(&self) -> Option<mb_shim::v1::Capability> {
        let gestures = [("draw", "weapon.draw")];
        Some(mb_shim::vr_rules::capability(&["weapon.draw"], &gestures))
    }

    fn follow_rules(&self, slot: Option<std::sync::Arc<mb_vr_rules::Slot>>) {
        *self.slot.lock().unwrap() = slot;
    }

    fn take_fired(&self, each: &mut dyn FnMut(&mb_vr_rules::Rules, mb_vr_rules::Fired)) {
        if !self.fire.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let mut follow = mb_vr_rules::Follow::default();
        let rules = follow.get(self.slot.lock().unwrap().as_ref().unwrap());
        let hand = mb_vr_rules::Hand::Right;
        each(rules, mb_vr_rules::Fired { rule: 0, hand });
    }
}

/// O VR aparece no estado, no quadro e na vibração.
#[test]
fn session_publishes_vr() {
    use mb_cyberpunk_rtti::session::{Options, spawn};
    use mb_shim::link::{FrameReader, write_frame};
    use mb_shim::v1::{
        BridgeMessage, HelloAck, ProtocolVersion, ShimMessage, VrHapticsRequest, VrOwnedRule,
        VrRule, VrRulesTable, bridge_message, shim_message,
    };
    use std::sync::Arc;
    use std::sync::atomic::Ordering::SeqCst;
    use std::time::Duration;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let game: &'static Fake = Box::leak(Box::new(build()));
    let vr = Arc::new(FakeVr::default());
    let options = Options {
        instance_id: format!("teste-vr-{}", std::process::id()),
        address: Some(listener.local_addr().unwrap().to_string()),
        vr: Some(vr.clone()),
        ..Options::default()
    };
    let mut session = spawn(game, BASE, v(), options).unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    let wait = Some(Duration::from_secs(5));
    stream.set_read_timeout(wait).unwrap();
    let mut reader = FrameReader::new(stream.try_clone().unwrap());
    let mut next = || loop {
        if let Some(m) = reader.read::<ShimMessage>().unwrap().expect("fechou").msg {
            return m;
        }
    };
    let shim_message::Msg::Hello(hello) = next() else {
        panic!("esperava Hello")
    };
    let has = |n: &str| hello.capabilities.iter().any(|c| c.name == n);
    assert!(has("vr.pose") && has("vr.haptics") && has("vr.gesture"));
    assert!(has("vr.rules"));
    let mut send = |m| write_frame(&mut stream, &BridgeMessage { msg: Some(m) }).unwrap();
    send(bridge_message::Msg::HelloAck(HelloAck {
        accepted: true,
        session_id: "cyberpunk-1".into(),
        protocol_version: Some(ProtocolVersion {
            major: 1,
            minor: 15,
        }),
        heartbeat_interval_ms: 1000,
        link_timeout_ms: 5000,
        ..HelloAck::default()
    }));
    let mut vr_status = |active: bool| loop {
        if let shim_message::Msg::VrFrame(f) = next() {
            let s = f.status.unwrap();
            if s.active == active {
                return (s.failure, f.captured_us);
            }
        }
    };
    assert_eq!(vr_status(false).0, "desligado");
    vr.on.store(true, SeqCst);
    let (first, second) = (vr_status(true).1, vr_status(true).1);
    assert!(second > first, "com o VR ligado os quadros continuam");
    vr.on.store(false, SeqCst);
    assert_eq!(vr_status(false).0, "desligado");

    send(bridge_message::Msg::Command(Command {
        request_id: 7,
        timeout_ms: 2000,
        op: Some(Op::VrHaptics(VrHapticsRequest {
            hand: 2,
            strength: 0.5,
            duration_ms: 80,
            ..Default::default()
        })),
    }));
    let code = loop {
        if let shim_message::Msg::Result(r) = next() {
            break r.code;
        }
    };
    assert_eq!(code, ResultCode::Ok as i32);
    assert_eq!(*vr.pulses.lock().unwrap(), [(2, 80)]);

    // A tabela chega a quem lê o controle, e a regra do projeto volta como evento do jogador.
    let rule = VrRule {
        name: "costas".into(),
        place: "back".into(),
        ..Default::default()
    };
    let table = VrRulesTable {
        rules: vec![VrOwnedRule {
            owner_id: 5,
            rule: Some(rule),
        }],
    };
    send(bridge_message::Msg::Command(Command {
        request_id: 8,
        timeout_ms: 2000,
        op: Some(Op::VrRules(table)),
    }));
    let mut fired = false;
    let event = loop {
        match next() {
            shim_message::Msg::Result(r) => {
                assert_eq!(r.code, ResultCode::Ok as i32, "{}", r.message);
                fired = true;
            }
            shim_message::Msg::Snapshot(s) => {
                if let Some(e) = s.events.into_iter().find(|e| e.r#type == "vr.rule") {
                    break e;
                }
            }
            _ => {}
        }
        // Só depois de o jogador ter sido visto: antes, o evento não teria dono.
        vr.fire.store(fired, SeqCst);
    };
    let text = |k: &str| event.data[k].kind.clone().unwrap();
    use mb_shim::v1::value::Kind;
    assert_eq!(text("rule"), Kind::StringValue("costas".into()));
    assert_eq!(text("hand"), Kind::StringValue("right".into()));
    assert_eq!(text("owner"), Kind::IntValue(5));
    assert!(!event.source.unwrap().id.is_empty());
    session.stop();
    assert!(
        vr.slot.lock().unwrap().is_none(),
        "acabou: os gestos padrão"
    );
}

/// A sessão inteira: thread de leitura, `mb-shim` real e um servidor Game Link.
#[test]
fn session_publishes_through_the_shim() {
    use mb_cyberpunk_rtti::session::{Options, spawn};
    use mb_shim::link::{FrameReader, write_frame};
    use mb_shim::v1::{
        BridgeMessage, HelloAck, ProtocolVersion, ShimMessage, bridge_message, shim_message,
    };
    use std::time::Duration;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let game: &'static Fake = Box::leak(Box::new(build()));
    let mut session = spawn(
        game,
        BASE,
        v(),
        Options {
            instance_id: format!("teste-l2-{}", std::process::id()),
            shim_version: "teste".into(),
            address: Some(listener.local_addr().unwrap().to_string()),
            ..Options::default()
        },
    )
    .unwrap();

    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = FrameReader::new(stream.try_clone().unwrap());
    let mut next = || loop {
        match reader
            .read::<ShimMessage>()
            .unwrap()
            .expect("conexão fechou")
            .msg
        {
            Some(shim_message::Msg::Ping(_) | shim_message::Msg::Pong(_)) | None => {}
            Some(m) => return m,
        }
    };
    let shim_message::Msg::Hello(hello) = next() else {
        panic!("esperava Hello")
    };
    assert_eq!(
        (hello.game.as_str(), hello.game_version.as_str()),
        ("cyberpunk", "2.51")
    );
    let names: Vec<_> = hello.capabilities.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["player.query", "npc.query"]);

    let mut send = |m| write_frame(&mut stream, &BridgeMessage { msg: Some(m) }).unwrap();
    send(bridge_message::Msg::HelloAck(HelloAck {
        accepted: true,
        session_id: "cyberpunk-1".into(),
        protocol_version: Some(ProtocolVersion {
            major: 1,
            minor: 12,
        }),
        heartbeat_interval_ms: 1000,
        link_timeout_ms: 5000,
        ..HelloAck::default()
    }));
    let shim_message::Msg::Snapshot(s) = next() else {
        panic!("esperava o estado")
    };
    assert!(s.full && s.captured_us > 0);
    assert_eq!(s.entities.len(), 2);
    assert_eq!(s.entities[0].health, 100.0);

    // Nada muda, então a próxima mensagem é a resposta ao comando.
    send(bridge_message::Msg::Command(Command {
        request_id: 9,
        timeout_ms: 2000,
        op: Some(Op::GetPlayers(GetPlayersRequest::default())),
    }));
    let shim_message::Msg::Result(r) = next() else {
        panic!("esperava a resposta")
    };
    assert_eq!((r.request_id, r.code), (9, ResultCode::Ok as i32));

    session.stop();
    assert!(matches!(next(), shim_message::Msg::Goodbye(_)));
}

/// Criar demora: cada resposta leva o id do seu pedido, as outras ordens passam na frente e a limpeza vem depois de quem
/// ainda esperava para nascer.
#[test]
fn cada_criacao_responde_ao_seu_pedido() {
    use mb_cyberpunk_rtti::session::{ActionSource, Options, spawn};
    use mb_shim::link::{FrameReader, plain_result, write_frame};
    use mb_shim::v1::{
        BridgeMessage, Capability, CommandReply, CommandResult, HelloAck, ProtocolVersion,
        ShimMessage, SpawnEntityRequest, bridge_message, shim_message,
    };
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct Slow(Mutex<Vec<String>>, std::sync::atomic::AtomicU64);
    impl ActionSource for Slow {
        fn capabilities(&self) -> Vec<Capability> {
            Vec::new()
        }
        fn execute(&self, command: &Command) -> Option<CommandResult> {
            let Some(Op::SpawnEntity(r)) = &command.op else {
                return Some(plain_result(command.request_id, ResultCode::Ok, "ordem"));
            };
            std::thread::sleep(Duration::from_millis(150));
            self.0.lock().unwrap().push(r.name.clone());
            Some(CommandResult {
                payload: Some(Payload::Reply(CommandReply {
                    message: r.name.clone(),
                    ..CommandReply::default()
                })),
                // O número certo é o da fila, não o que a ação devolve.
                ..plain_result(0, ResultCode::Ok, "")
            })
        }
        fn arrive(&self, _: &Command) -> u64 {
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
        }
        fn run(&self, command: &Command, turn: u64) -> Option<CommandResult> {
            // A ordem de chegada, não a de execução.
            let turns = [(31, 1), (7, 2), (19, 3), (50, 4), (1, 5), (2, 6)];
            assert!(turns.contains(&(command.request_id, turn)), "{turn}");
            self.execute(command)
        }
        fn leave(&self) -> u64 {
            99
        }
        fn clean(&self, turn: u64) {
            assert_eq!(turn, 99);
            self.0.lock().unwrap().push("limpeza".into());
        }
    }

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let game: &'static Fake = Box::leak(Box::new(build()));
    let slow = Arc::new(Slow::default());
    let mut session = spawn(
        game,
        BASE,
        v(),
        Options {
            instance_id: format!("teste-criar-{}", std::process::id()),
            shim_version: "teste".into(),
            address: Some(listener.local_addr().unwrap().to_string()),
            actions: Some(slow.clone()),
            ..Options::default()
        },
    )
    .unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = FrameReader::new(stream.try_clone().unwrap());
    let mut send = |m| write_frame(&mut stream, &BridgeMessage { msg: Some(m) }).unwrap();
    send(bridge_message::Msg::HelloAck(HelloAck {
        accepted: true,
        session_id: "cyberpunk-1".into(),
        protocol_version: Some(ProtocolVersion {
            major: 1,
            minor: 12,
        }),
        heartbeat_interval_ms: 1000,
        link_timeout_ms: 5000,
        ..HelloAck::default()
    }));
    let mut ask = |request_id, op| {
        send(bridge_message::Msg::Command(Command {
            request_id,
            timeout_ms: 5000,
            op: Some(op),
        }));
    };
    let birth = |n: u64| {
        Op::SpawnEntity(SpawnEntityRequest {
            name: format!("p{n}"),
            ..SpawnEntityRequest::default()
        })
    };
    for n in [31, 7, 19] {
        ask(n, birth(n));
    }
    ask(50, Op::Jump(JumpRequest::default()));
    let mut seen = Vec::new();
    while seen.len() < 4 {
        let message = reader.read::<ShimMessage>().unwrap().expect("conexão");
        if let Some(shim_message::Msg::Result(r)) = message.msg {
            let name = match r.payload {
                Some(Payload::Reply(p)) => p.message,
                _ => "ordem".into(),
            };
            seen.push((r.request_id, name));
        }
    }
    let of = |n: u64| (n, format!("p{n}"));
    assert_eq!(seen, [(50, "ordem".into()), of(31), of(7), of(19)]);

    // A conexão cai com dois na espera: nascem e saem na limpeza, que é a última da fila.
    ask(1, birth(1));
    ask(2, birth(2));
    std::thread::sleep(Duration::from_millis(60));
    stream.shutdown(std::net::Shutdown::Both).unwrap();
    let limit = Instant::now() + Duration::from_secs(5);
    while !slow.0.lock().unwrap().iter().any(|e| e == "limpeza") {
        assert!(Instant::now() < limit, "a limpeza não veio");
        std::thread::sleep(Duration::from_millis(10));
    }
    let log = slow.0.lock().unwrap()[..6].to_vec();
    assert_eq!(log, ["p31", "p7", "p19", "p1", "p2", "limpeza"]);
    session.stop();
}

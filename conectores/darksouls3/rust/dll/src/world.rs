//! Quem está no mundo, lido da memória do jogo. As posições dos campos são da versão 1.15.2.

use std::collections::HashMap;

use mb_loader::memory::{Memory, f32_at, i32_at, is_object_address, u32_at, u64_at};
use mb_shim::link::string_value;
use mb_shim::v1::{
    EntityRef, EntityState, InventoryItem, InventoryState, Rotation, Value, Vec3, WorldState,
    value::Kind,
};

use crate::grab::{self, Held};
use crate::story::Place;
use crate::texts;

pub const GAME_ID: &str = "darksouls3";

/// Entidades além disto não são publicadas.
const RADIUS_M: f32 = 100.0;
const LIMIT: usize = 200;
/// Mais do que isto numa lista é memória estragada.
const MANY: u32 = 1000;

// O mundo (`WorldChrManImp`).
const WORLD_BLOCKS: u64 = 0x20;
pub const WORLD_PLAYER: u64 = 0x80;
/// Quem manda no mapa mostrado no lugar da pessoa; 0 = ela mesma. O jogo o zera quando esse personagem sai do mundo.
pub const WORLD_FOLLOWED: u64 = 0x150;
/// Os personagens criados a pedido.
const WORLD_MADE: u64 = 0x68;
/// A área onde a pessoa está, e o código do mapa nela.
const WORLD_HERE: u64 = 0xC8;
const BLOCK_INFO: u64 = 0x08;
const INFO_MAP: u64 = 0x08;
const BLOCK_SIZE: u64 = 0x138;
/// Dentro de cada área, a quantidade de lugares e a lista deles.
const BLOCK_ROOM: u64 = 0x80;
const SEAT_SIZE: usize = 0x38;
// Um personagem (`ChrIns`).
pub const CHR_HANDLE: u64 = 0x08;
/// Quem decide o movimento dele, e que tipo de personagem ele é.
const CHR_MOVER: u64 = 0x58;
/// O pedaço de chão em que ele pisa; -1 = ainda nenhum. É dele que o jogo tira se o personagem aparece na tela.
const CHR_FLOOR: u64 = 0x38;
const MOVER_MIND: u64 = 0x320;
/// Quem a inteligência procura, e em que ponto está: 0 = não viu ninguém, 3 = em combate.
const MIND_TARGETS: u64 = 0x7AB8;
const TARGETS_STATE: u64 = 0xCC;
const IN_BATTLE: u32 = 3;
const CHR_KIND: u64 = 0x68;
/// O lugar do personagem no mapa: desligado por um evento, e se já está pronto.
const CHR_SEAT: u64 = 0x18;
const SEAT_STATE: u64 = 0x10;
const SEAT_READY: u32 = 4;
const SEAT_OFF: u64 = 0x20;
/// De um inimigo: a linha dele nas tabelas do jogo, e nela quantas almas ele vale.
const CHR_LINE: u64 = 0x1FB0;
const LINE_ROW: u64 = 0x08;
const ROW_SOULS: u64 = 0x28;
const CHR_TEAM: u64 = 0x74;
pub const CHR_MODULES: u64 = 0x1F90;
/// Os times que lutam contra a pessoa: inimigos, chefes, personagens que se zangaram e invasores (16, e Hodrick de 30 a 32). Lidos nas tabelas do
/// jogo: `dados/inimigos.csv`.
const HOSTILE: [u32; 10] = [6, 7, 9, 16, 27, 29, 30, 31, 32, 33];
/// Os que lutam ao lado da pessoa: quem veio por um sinal branco, e o Siegward nas lutas dele (`dados/aliados.csv`).
const HELPING: [u32; 2] = [2, 28];
const PLAYER_PROGRESS: u64 = 0x1FA0;
/// O que o corpo está fazendo, e a animação que uma cena pediu. Antes do que ele faz agora há um rodízio com as dez últimas animações, que
/// mistura as camadas do corpo: lido ali, um golpe some quando outra camada toca junto.
const MODULE_ACTION: u64 = 0x10;
const ACTION_NOW: u64 = 0xD0;
/// Esse rodízio: a animação, de onde a onde neste quadro e quanto ela dura; e a posição da última. É o único lugar que mostra o que não é golpe nem
/// andar: rolar, pegar um item, os gestos.
const ACTION_LAST: u64 = 0x20;
const ACTION_EACH: usize = 0x10;
const ACTIONS: usize = 10;
const MODULE_EVENT: u64 = 0x58;
const MODULE_ASKS: u64 = 0x80;
const EVENT_ANIMATION: u64 = 0x20;
const MODULE_DATA: u64 = 0x18;
const MODULE_PHYSICS: u64 = 0x68;
// Os números dele (`SprjChrDataModule`).
const DATA_MODEL: usize = 0x130;
const DATA_HEALTH: usize = 0xD8;
const DATA_FOCUS: usize = 0xE4;
const DATA_STAMINA: usize = 0xF0;
const DATA_SIZE: usize = 0x144;
/// O primeiro bit: golpe nenhum tira o último ponto de vida.
const DATA_SPARED: u64 = 0x1C0;
// O corpo (`SprjChrPhysicsModule`).
const BODY_YAW: usize = 0x74;
const BODY_POSITION: usize = 0x80;
const BODY_SIZE: usize = 0x90;
// O progresso da pessoa (`PlayerGameData`).
const PROGRESS_LEVEL: usize = 0x70;
const PROGRESS_SOULS: usize = 0x74;
const PROGRESS_NAME: usize = 0x88;
/// A classe com que a pessoa começou.
const PROGRESS_CLASS: usize = 0xAE;
const PROGRESS_SIZE: usize = 0x100;
/// Quantos lugares cada parte do inventário tem e onde ela está: itens comuns e itens-chave.
const BAGS: [(u64, u64); 2] = [(0x3E4, 0x3E8), (0x3F4, 0x3F8)];
const BAG_ITEM: usize = 16;
/// O código de cada peça equipada: armas da mão esquerda e da direita, alternadas, e a armadura.
const WORN: u64 = 0x32C;
const WORN_ARMOR: u64 = 0x35C;
/// Qual das armas de cada mão está nela: a esquerda e a direita.
const WORN_NOW: u64 = 0x2BC;
/// Os dez itens rápidos (o punho de cada um, com o código nos bits de baixo, e o lugar na mochila), e qual está escolhido.
const QUICK_ITEMS: u64 = 0x490;
const QUICK_COUNT: usize = 10;
const QUICK_NOW: u64 = 0x4E0;
/// O Frasco de Estus, em cada melhoria, vazio e com goles.
const ESTUS: std::ops::RangeInclusive<u32> = 150..=171;
/// Como ele segura as armas: uma em cada mão, ou a esquerda ou a direita com as duas.
const GRASP: u64 = 0x2B8;
pub const BOTH_ON_LEFT: u32 = 2;
pub const BOTH_ON_RIGHT: u32 = 3;
/// Armas por mão.
pub const PER_HAND: usize = 3;
const ATTRIBUTES: [(&str, usize); 9] = [
    ("vigor", 0x44),
    ("attunement", 0x48),
    ("endurance", 0x4C),
    ("vitality", 0x6C),
    ("strength", 0x50),
    ("dexterity", 0x54),
    ("intelligence", 0x58),
    ("faith", 0x5C),
    ("luck", 0x60),
];
/// A última fogueira usada, no `GameMan`: o lugar de sentar, que é o número da fogueira mais mil.
const GAME_FIRE: u64 = 0xACC;
const SEAT: u32 = 1000;
/// Tempo de jogo em milissegundos, no `GameDataMan`.
const GAME_TIME: u64 = 0xA4;

/// A ficha da pessoa que joga: rosto, corpo e o que veste.
pub fn sheet(player: &Being) -> Option<u64> {
    Some(player.progress.as_ref()?.at)
}

/// Um personagem lido, com os endereços do que se pode mudar.
#[derive(Clone, Debug, PartialEq)]
pub struct Being {
    pub handle: u32,
    pub model: String,
    pub player: bool,
    pub position: [f32; 3],
    /// Radianos; 0 olha para -Z.
    pub yaw: f32,
    pub health: [i32; 2],
    pub focus: [i32; 2],
    pub stamina: [i32; 2],
    /// O nome que o jogo dá a ele, posto por quem lê os textos.
    pub name: String,
    /// O tipo dele nas tabelas do jogo.
    pub kind: u32,
    /// A animação em curso.
    pub doing: i32,
    /// Só da pessoa: a animação que se vê, inclusive as que `doing` não mostra. Uma cena ([`is_scene`]) vale sobre as outras camadas.
    pub shown: i32,
    /// Preso no golpe de alguém, ou com alguém preso no dele; e o tipo do outro, se ele está por perto.
    pub held: Option<Held>,
    pub held_with: Option<u32>,
    /// Quem decide o movimento dele.
    pub mover: Option<u64>,
    /// A inteligência do jogo está ligada nele. Os corpos do cenário também são personagens, sem ela.
    pub thinks: bool,
    /// Já viu alguém e luta; `None` = não tem inteligência.
    pub alert: Option<bool>,
    /// Quem a inteligência procura.
    pub targets: Option<u64>,
    pub team: u32,
    /// Criado a pedido: não vem do mapa.
    pub made: bool,
    /// Já pisou em algum chão. Quem nasce parado não pisa até dar um passo, e até lá o jogo não o desenha.
    pub landed: bool,
    /// As almas que ele vale.
    pub worth: i32,
    /// Deu ou levou um golpe há pouco, posto por quem compara as leituras.
    pub fighting: bool,
    /// O mapa dele; o de quem foi criado a pedido é o da pessoa.
    pub place: String,
    /// Só da pessoa: os outros mapas que o jogo tem carregados agora, com os personagens deles. Todos ficam no mesmo chão e na mesma origem.
    pub near: Vec<String>,
    /// Só da pessoa: os últimos movimentos que o jogo mandou o corpo dela fazer, posto por quem os escuta (`events`).
    pub deeds: String,
    pub chr: u64,
    event: Option<u64>,
    /// Só de um inimigo que é uma pessoa: o golpe dele agora, pelo número do movimento, posto por quem os escuta (`events`).
    pub act: Option<i32>,
    /// Onde o jogo guarda o que ele pede ao corpo.
    pub asks: Option<u64>,
    data: u64,
    body: u64,
    progress: Option<Progress>,
}

#[derive(Clone, Debug, PartialEq)]
struct Progress {
    at: u64,
    name: String,
    class: u8,
    level: i32,
    souls: i32,
    attributes: [i32; ATTRIBUTES.len()],
}

/// Texto de duas em duas letras, até o zero.
fn text(block: &[u8]) -> String {
    let letters: Vec<u16> = block
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .take_while(|c| *c != 0)
        .collect();
    String::from_utf16_lossy(&letters)
}

fn pair(block: &[u8], at: usize) -> Option<[i32; 2]> {
    Some([i32_at(block, at)?, i32_at(block, at + 4)?])
}

impl Being {
    /// Quem criamos aqui não tem a inteligência do jogo, e um inimigo de quem hospeda é inimigo mesmo assim: sem isto, ele não repetiria os
    /// golpes de lá.
    pub fn hostile(&self) -> bool {
        (self.thinks || self.made) && HOSTILE.contains(&self.team)
    }

    /// Alguém do jogo que luta ao lado da pessoa. Na sala há um só: o de quem hospeda.
    pub fn helps(&self) -> bool {
        self.is_folk() && self.thinks && HELPING.contains(&self.team)
    }

    /// Do jogo, com o corpo de quem joga.
    fn is_folk(&self) -> bool {
        self.model == "c0000" && !self.player && !self.made
    }

    /// Quem luta com os movimentos de uma pessoa: um invasor, alguém da história que se zangou, ou quem ajuda.
    pub fn is_human(&self) -> bool {
        self.is_folk() && self.hostile() || self.helps()
    }
}

/// Um roteiro o tirou do mundo?
#[cfg(debug_assertions)]
pub fn is_off<M: Memory>(m: &M, chr: u64) -> Option<bool> {
    let [off] = m.array::<1>(m.ptr(chr + CHR_SEAT)? + SEAT_OFF)?;
    Some(off & 1 != 0)
}

/// Tira um personagem do mapa do mundo, como um roteiro: a marca é a que [`present`] olha.
pub fn switch_off(m: &mb_loader::memory::ProcessMemory, chr: u64) -> bool {
    let seat = m.ptr(chr + CHR_SEAT).map(|seat| seat + SEAT_OFF);
    let now = seat.and_then(|at| Some((at, m.array::<1>(at)?)));
    now.is_some_and(|(at, [off])| m.write(at, &[off | 1]))
}

pub fn being<M: Memory>(m: &M, chr: u64) -> Option<Being> {
    let handle = m.u32(chr + CHR_HANDLE)?;
    let modules = m.ptr(chr + CHR_MODULES)?;
    let (data, body) = (
        m.ptr(modules + MODULE_DATA)?,
        m.ptr(modules + MODULE_PHYSICS)?,
    );
    let (d, b) = (m.block(data, DATA_SIZE)?, m.block(body, BODY_SIZE)?);
    let at = |i: usize| f32_at(&b, BODY_POSITION + i * 4);
    let position = [at(0)?, at(1)?, at(2)?];
    let yaw = f32_at(&b, BODY_YAW)?;
    let health = pair(&d, DATA_HEALTH)?;
    let sane = position.iter().all(|v| v.is_finite()) && yaw.is_finite() && health[1] > 0;
    let targets = (m.ptr(chr + CHR_MOVER))
        .and_then(|at| m.ptr(at + MOVER_MIND))
        .and_then(|mind| m.ptr(mind + MIND_TARGETS));
    sane.then(|| Being {
        handle,
        model: text(&d[DATA_MODEL..])
            .split('_')
            .next()
            .unwrap_or_default()
            .into(),
        player: false,
        position,
        yaw,
        health,
        focus: pair(&d, DATA_FOCUS).unwrap_or_default(),
        stamina: pair(&d, DATA_STAMINA).unwrap_or_default(),
        name: String::new(),
        kind: m.u32(chr + CHR_KIND).unwrap_or(0),
        doing: (m.ptr(modules + MODULE_ACTION))
            .and_then(|a| m.u32(a + ACTION_NOW))
            .map_or(-1, |a| a as i32),
        shown: -1,
        held: grab::read(m, chr),
        held_with: None,
        mover: m.ptr(chr + CHR_MOVER),
        thinks: (m.ptr(chr + CHR_MOVER)).is_some_and(|at| m.ptr(at + MOVER_MIND).is_some()),
        targets,
        alert: targets
            .and_then(|t| m.u32(t + TARGETS_STATE))
            .map(|state| state == IN_BATTLE),
        team: m.u32(chr + CHR_TEAM).unwrap_or(0),
        made: false,
        landed: m.u32(chr + CHR_FLOOR) != Some(u32::MAX),
        worth: 0,
        fighting: false,
        place: String::new(),
        near: Vec::new(),
        deeds: String::new(),
        chr,
        event: m.ptr(modules + MODULE_EVENT),
        act: None,
        asks: m.ptr(modules + MODULE_ASKS),
        data,
        body,
        progress: None,
    })
}

/// O que se vê este personagem fazer ([`Being::shown`]).
pub fn shown<M: Memory>(m: &M, chr: u64) -> Option<i32> {
    let action = m.ptr(m.ptr(chr + CHR_MODULES)? + MODULE_ACTION)?;
    let all = m.block(action + ACTION_LAST, ACTIONS * ACTION_EACH + 8)?;
    let one = |i: usize| i32_at(&all, i * ACTION_EACH);
    let scene = (0..ACTIONS).filter_map(one).find(|a| is_scene(*a));
    let last = usize::try_from(i32_at(&all, ACTIONS * ACTION_EACH + 4)?).ok()?;
    scene.or_else(|| one(last).filter(|_| last < ACTIONS))
}

/// Quantas almas este inimigo vale nas tabelas do jogo.
pub fn worth<M: Memory>(m: &M, b: &Being) -> i32 {
    let row = (m.ptr(b.chr + CHR_LINE)).and_then(|line| m.ptr(line + LINE_ROW));
    row.and_then(|row| m.u32(row + ROW_SOULS))
        .and_then(|souls| i32::try_from(souls).ok())
        .filter(|souls| *souls < 10_000_000)
        .unwrap_or(0)
}

fn progress<M: Memory>(m: &M, chr: u64) -> Option<Progress> {
    let at = m.ptr(chr + PLAYER_PROGRESS)?;
    let p = m.block(at, PROGRESS_SIZE)?;
    Some(Progress {
        at,
        name: text(&p[PROGRESS_NAME..PROGRESS_NAME + 32]),
        class: p[PROGRESS_CLASS],
        level: i32_at(&p, PROGRESS_LEVEL)?,
        souls: i32_at(&p, PROGRESS_SOULS)?,
        attributes: ATTRIBUTES.map(|(_, at)| i32_at(&p, at).unwrap_or(0)),
    })
}

pub fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f32>()
        .sqrt()
}

/// Os personagens de uma lista de lugares.
fn seated<M: Memory>(m: &M, list: u64) -> Vec<u64> {
    let room = m.u32(list).filter(|n| (1..=MANY).contains(n));
    let seats = room.and_then(|n| m.block(m.ptr(list + 8)?, n as usize * SEAT_SIZE));
    let seats = seats.unwrap_or_default();
    let who = |s: &[u8; SEAT_SIZE]| u64_at(s, 0).filter(|p| is_object_address(*p));
    seats
        .as_chunks::<SEAT_SIZE>()
        .0
        .iter()
        .filter_map(who)
        .collect()
}

/// Onde está um personagem criado a pedido.
pub fn made<M: Memory>(m: &M, world: u64, handle: u32) -> Option<u64> {
    let all = seated(m, world + WORLD_MADE);
    all.into_iter()
        .find(|chr| m.u32(chr + CHR_HANDLE) == Some(handle))
}

/// O número de um personagem criado a pedido, que aqui é sempre um amigo.
pub fn is_made(handle: u32) -> bool {
    handle >> 16 == 0x1007
}

/// Os corpos que nós criamos: os amigos.
pub fn friends<M: Memory>(m: &M, world: u64) -> Vec<u64> {
    seated(m, world + WORLD_MADE)
}

/// Os vivos do mapa que o jogo tem prontos agora, que `near` aceita: os desligados por um evento ficam de fora.
pub fn present<M: Memory>(m: &M, world: u64, mut near: impl FnMut(u64) -> bool) -> Vec<u64> {
    let blocks = m.u32(world + WORLD_BLOCKS).filter(|n| *n <= MANY);
    let Some(first) = m.ptr(world + WORLD_BLOCKS + 8) else {
        return Vec::new();
    };
    let rooms = (0..u64::from(blocks.unwrap_or(0))).map(|i| first + i * BLOCK_SIZE + BLOCK_ROOM);
    let ready = |chr: &u64| {
        let seat = m.ptr(chr + CHR_SEAT)?;
        let [off] = m.array::<1>(seat + SEAT_OFF)?;
        let data = m.ptr(m.ptr(chr + CHR_MODULES)? + MODULE_DATA)?;
        let alive = m.u32(data + DATA_HEALTH as u64)? > 0;
        Some(off & 1 == 0 && m.u32(seat + SEAT_STATE)? == SEAT_READY && alive)
    };
    rooms
        .flat_map(|room| seated(m, room))
        // O lugar primeiro: quase todos estão longe.
        .filter(|chr| near(*chr) && ready(chr) == Some(true))
        .collect()
}

pub fn where_is<M: Memory>(m: &M, chr: u64) -> Option<[f32; 3]> {
    let body = m.ptr(m.ptr(chr + CHR_MODULES)? + MODULE_PHYSICS)?;
    let at = m.array::<12>(body + BODY_POSITION as u64)?;
    let n = |i: usize| f32::from_le_bytes([at[i], at[i + 1], at[i + 2], at[i + 3]]);
    Some([n(0), n(4), n(8)])
}

/// Quem joga vem primeiro, depois os outros, do mais perto ao mais longe. Vazio = no menu ou carregando.
pub fn read<M: Memory>(m: &M, world: u64) -> Vec<Being> {
    let me = m.ptr(world + WORLD_PLAYER);
    let Some((chr, mut player)) = me.and_then(|chr| Some((chr, being(m, chr)?))) else {
        return Vec::new();
    };
    player.player = true;
    player.shown = shown(m, chr).unwrap_or(-1);
    player.progress = progress(m, chr);
    let mut others = Vec::new();
    let blocks = m.u32(world + WORLD_BLOCKS).filter(|n| *n <= MANY);
    let first = m.ptr(world + WORLD_BLOCKS + 8);
    for i in 0..u64::from(blocks.unwrap_or(0)) {
        let Some(block) = first.map(|f| f + i * BLOCK_SIZE) else {
            break;
        };
        let seated = seated(m, block + BLOCK_ROOM);
        if seated.is_empty() {
            continue;
        }
        let place = map_of(m, block).map(map_name).unwrap_or_default();
        others.extend(seated.into_iter().filter(|p| *p != chr).filter_map(|p| {
            Some(Being {
                place: place.clone(),
                ..being(m, p)?
            })
        }));
        if !place.is_empty() && !player.near.contains(&place) {
            player.near.push(place);
        }
    }
    let made = seated(m, world + WORLD_MADE).into_iter();
    others.extend(made.filter_map(|p| {
        Some(Being {
            made: true,
            ..being(m, p)?
        })
    }));
    let far = |b: &Being| distance(b.position, player.position);
    // Em volta de um amigo também: é lá que ele luta.
    let friends: Vec<_> = others
        .iter()
        .filter(|b| b.made)
        .map(|b| b.position)
        .collect();
    let by_a_friend = |b: &Being| (friends.iter()).any(|f| distance(*f, b.position) <= RADIUS_M);
    others.retain(|b| b.made || far(b) <= RADIUS_M || by_a_friend(b));
    others.sort_by(|a, b| far(a).total_cmp(&far(b)));
    others.dedup_by_key(|b| b.handle);
    others.truncate(LIMIT);
    let other = player.held.map(|h| h.other);
    let other = others.iter().find(|b| Some(b.handle) == other);
    player.held_with = other.filter(|b| b.hostile()).map(|b| b.kind);
    others.insert(0, player);
    others
}

fn integer(v: i32) -> Value {
    Value {
        kind: Some(Kind::IntValue(v.into())),
    }
}

pub fn entity_id(handle: u32) -> String {
    format!("0x{handle:08x}")
}

/// O giro do contrato (0 = +z, 90 = -x) para o do jogo, e de volta: é a mesma conta.
pub fn turned(degrees: f32) -> f32 {
    (180.0 - degrees + 180.0).rem_euclid(360.0) - 180.0
}

pub fn state(b: &Being) -> EntityState {
    let tags: &[&str] = match b.player {
        true => &["player", "local"],
        false if b.hostile() => &["npc", "hostile"],
        false if b.helps() => &["npc", "ally"],
        false => &["npc"],
    };
    let yes = |on| Value {
        kind: Some(Kind::BoolValue(on)),
    };
    let mut parameters = HashMap::from([("health".to_string(), integer(b.health[0]))]);
    let mut extra = HashMap::new();
    let mut name = b.name.clone();
    if let Some(p) = &b.progress {
        name.clone_from(&p.name);
        parameters.insert("focus".into(), integer(b.focus[0]));
        parameters.insert("souls".into(), integer(p.souls));
        extra.insert("stamina".into(), integer(b.stamina[0]));
        extra.insert("max_stamina".into(), integer(b.stamina[1]));
        extra.insert("max_focus".into(), integer(b.focus[1]));
        extra.insert("level".into(), integer(p.level));
        for ((name, _), v) in ATTRIBUTES.iter().zip(p.attributes) {
            extra.insert((*name).into(), integer(v));
        }
    }
    if b.player && !b.near.is_empty() {
        extra.insert("worlds".into(), string_value(&b.near.join(",")));
    }
    if !b.player {
        extra.insert("active".into(), yes(b.thinks));
        extra.insert("dynamic".into(), yes(b.made));
        let record = format!("{}:{}", b.model, b.kind);
        extra.insert("record".into(), string_value(&record));
        if b.hostile() && b.worth > 0 {
            extra.insert("experience".into(), integer(b.worth));
        }
    }
    extra.insert("in_combat".into(), yes(b.fighting));
    let [x, y, z] = b.position.map(f64::from);
    EntityState {
        r#ref: Some(EntityRef {
            game: GAME_ID.into(),
            session: String::new(),
            id: entity_id(b.handle),
        }),
        r#type: if b.player {
            "player".into()
        } else {
            b.model.clone()
        },
        name,
        position: Some(Vec3 { x, y, z }),
        rotation: Some(Rotation {
            yaw: turned(b.yaw.to_degrees()),
            ..Rotation::default()
        }),
        health: b.health[0].into(),
        max_health: b.health[1].into(),
        alive: b.health[0] > 0,
        world: b.place.clone(),
        tags: tags.iter().map(|t| (*t).to_string()).collect(),
        parameters,
        extra,
        ..EntityState::default()
    }
}

/// O tipo de um item vai nos 4 bits de cima do código.
const ARMOR: u32 = 1 << 28;
/// A mão vazia também é uma arma.
const BARE_HAND: u32 = 110_000;

/// Um item, com o nome do jogo. Armas guardam a melhoria nos dois últimos algarismos.
fn item<M: Memory>(m: &M, texts: Option<u64>, code: u32, count: u32) -> Option<InventoryItem> {
    let number = code & 0x0FFF_FFFF;
    let (kind, names, base) = match code >> 28 {
        0 if code == BARE_HAND => return None,
        0 => ("weapon", texts::WEAPONS, number - number % 100),
        1 => ("armor", texts::ARMOR, number),
        2 => ("ring", texts::RINGS, number),
        4 => ("goods", texts::GOODS, number),
        _ => return None,
    };
    let mut name = texts
        .and_then(|t| texts::find(m, t, names, base))
        .unwrap_or_default();
    if base != number && !name.is_empty() {
        name += &format!(" +{}", number - base);
    }
    Some(InventoryItem {
        id: format!("{kind}:{number}"),
        name,
        count: i32::try_from(count).ok()?,
        kinds: vec![kind.into()],
        ..InventoryItem::default()
    })
}

pub fn inventory<M: Memory>(m: &M, texts: Option<u64>, player: &Being) -> Option<InventoryState> {
    let at = player.progress.as_ref()?.at;
    let mut backpack = Vec::new();
    for (room, list) in BAGS {
        let room = m.u32(at + room).filter(|n| *n <= 0x2000)? as usize;
        let bag = m.block(m.ptr(at + list)?, room * BAG_ITEM)?;
        backpack.extend(bag.as_chunks::<BAG_ITEM>().0.iter().filter_map(|i| {
            let (handle, code, count) = (u32_at(i, 0)?, u32_at(i, 4)?, u32_at(i, 8)?);
            item(m, texts, code, count).filter(|_| handle != 0 && count > 0)
        }));
    }
    let worn = |at: u64, kind: u32| {
        let code = m.u32(at).filter(|c| *c != u32::MAX)?;
        item(m, texts, code | kind, 1)
    };
    let [left, right] = hands(m, player)?.now;
    let weapon = |hand: usize, n: usize| worn(at + WORN + ((n * 2 + hand) * 4) as u64, 0);
    let slot = |i: usize| InventoryItem {
        slot: i as i32,
        // Primeiro as da mão direita, a que os scripts chamam de principal.
        ..weapon(usize::from(i < PER_HAND), i % PER_HAND).unwrap_or_default()
    };
    Some(InventoryState {
        player: state(player).r#ref,
        hotbar: (0..2 * PER_HAND).map(slot).collect(),
        selected_slot: right as i32,
        main_hand: weapon(1, right),
        off_hand: weapon(0, left),
        armor: (0..4)
            .filter_map(|i| worn(at + WORN_ARMOR + i * 4, ARMOR))
            .collect(),
        backpack,
        ..InventoryState::default()
    })
}

/// As armas de cada mão, a esquerda e a direita.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hands {
    pub now: [usize; 2],
    codes: [[u32; PER_HAND]; 2],
}

impl Hands {
    /// O código da arma que está em cada mão agora, a esquerda e a direita.
    pub fn held(&self) -> [u32; 2] {
        [0, 1].map(|hand| self.codes[hand][self.now[hand]])
    }

    /// Os códigos das três de cada mão.
    pub fn all(&self) -> [[u32; PER_HAND]; 2] {
        self.codes
    }

    /// A mão já está com a arma do lugar `n`? Todos os lugares vazios são o mesmo: a mão nua.
    pub fn holds(&self, hand: usize, n: usize) -> bool {
        let at = |n: usize| self.codes[hand].get(n).copied().unwrap_or(BARE_HAND);
        self.now[hand] == n || (at(n) == BARE_HAND && at(self.now[hand]) == BARE_HAND)
    }
}

/// O lugar do Frasco de Estus entre os itens rápidos, e o do item escolhido agora. `None` = a pessoa não o leva ali.
pub fn flask<M: Memory>(m: &M, chr: u64) -> Option<(usize, usize)> {
    let at = progress(m, chr)?.at;
    let all = m.block(at + QUICK_ITEMS, QUICK_COUNT * 8)?;
    let is_estus = |i: &usize| {
        let handle = u32_at(&all, i * 8).unwrap_or(0);
        // O começo do punho diz que é um item, e não uma arma.
        handle >> 28 == 0xB && ESTUS.contains(&(handle & 0x00FF_FFFF))
    };
    let now = m.u32(at + QUICK_NOW)? as usize;
    Some(((0..QUICK_COUNT).find(is_estus)?, now))
}

/// O que a pessoa tem à mão, para o HUD.
pub struct Carried {
    pub sheet: Option<u64>,
    pub hands: [u32; 2],
    /// O item rápido escolhido: o código, e quantos há na mochila.
    pub item: Option<(u32, u32)>,
    pub souls: i32,
}

pub fn carried<M: Memory>(m: &M, player: &Being) -> Option<Carried> {
    let (progress, hands) = (player.progress.as_ref()?, hands(m, player)?);
    Some(Carried {
        sheet: Some(progress.at),
        hands: [0, 1].map(|h| hands.codes[h][hands.now[h]]),
        item: quick_item(m, progress.at),
        souls: progress.souls,
    })
}

fn quick_item<M: Memory>(m: &M, at: u64) -> Option<(u32, u32)> {
    let now = m.u32(at + QUICK_NOW).filter(|n| *n < QUICK_COUNT as u32)?;
    let handle = m.u32(at + QUICK_ITEMS + u64::from(now) * 8)?;
    if handle >> 28 != 0xB {
        return None;
    }
    let count = BAGS.iter().find_map(|(room, list)| {
        let room = m.u32(at + room).filter(|n| *n <= 0x2000)? as usize;
        let bag = m.block(m.ptr(at + list)?, room * BAG_ITEM)?;
        let mut all = bag.as_chunks::<BAG_ITEM>().0.iter();
        all.find(|i| u32_at(&i[..], 0) == Some(handle))
            .and_then(|i| u32_at(&i[..], 8))
    });
    Some((handle & 0x0FFF_FFFF, count.unwrap_or(0)))
}

pub fn is_bare(code: u32) -> bool {
    code == BARE_HAND || code == u32::MAX
}

pub fn hands<M: Memory>(m: &M, player: &Being) -> Option<Hands> {
    hands_at(m, player.progress.as_ref()?.at)
}

/// As armas do personagem da pessoa, e como ele as segura, direto do endereço dele.
pub fn hands_of<M: Memory>(m: &M, chr: u64) -> Option<(Hands, u32)> {
    let at = progress(m, chr)?.at;
    Some((hands_at(m, at)?, m.u32(at + GRASP)?))
}

fn hands_at<M: Memory>(m: &M, at: u64) -> Option<Hands> {
    let now = m.block(at + WORN_NOW, 8)?;
    let codes = m.block(at + WORN, 2 * PER_HAND * 4)?;
    let code = |hand: usize, n: usize| u32_at(&codes, (n * 2 + hand) * 4).unwrap_or(BARE_HAND);
    let index = |hand: usize| u32_at(&now, hand * 4).filter(|n| *n < PER_HAND as u32);
    Some(Hands {
        now: [index(0)? as usize, index(1)? as usize],
        codes: [0, 1].map(|hand| [0, 1, 2].map(|n| code(hand, n))),
    })
}

/// O mapa onde a pessoa está: área e parte, como em `m30_01`.
fn map<M: Memory>(m: &M, world: u64) -> Option<(u32, u32)> {
    map_of(m, m.ptr(world + WORLD_HERE)?)
}

fn map_name((area, part): (u32, u32)) -> String {
    format!("m{area:02}_{part:02}")
}

fn map_of<M: Memory>(m: &M, block: u64) -> Option<(u32, u32)> {
    let info = m.ptr(block + BLOCK_INFO)?;
    let [_, _, part, area] = m.u32(info + INFO_MAP)?.to_le_bytes();
    Some((area.into(), part.into()))
}

pub fn place_name<M: Memory>(m: &M, texts: u64, area: u32, part: u32) -> Option<String> {
    let named = |id| texts::find(m, texts, texts::PLACES, id);
    named(area * 100 + part * 10).or_else(|| named(area * 100))
}

/// O lugar onde a pessoa está, com o nome que o jogo mostra.
pub fn place_of<M: Memory>(m: &M, world: Option<u64>, texts: Option<u64>) -> Place {
    let here = world.and_then(|w| map(m, w));
    let name = (here.zip(texts)).and_then(|((area, part), t)| place_name(m, t, area, part));
    Place {
        id: here.map(map_name).unwrap_or_default(),
        name: name.unwrap_or_default().trim().into(),
    }
}

/// O personagem da pessoa: o nome e a classe com que ele começou.
pub fn save_of(player: &Being) -> Option<String> {
    (player.progress.as_ref()).map(|p| format!("{}#{}", p.name, p.class))
}

/// O jogo não tem relógio de dia e noite: só o tempo jogado.
pub fn about<M: Memory>(
    m: &M,
    world: Option<u64>,
    game: Option<u64>,
    texts: Option<u64>,
    player: &Being,
) -> WorldState {
    let place = place_of(m, world, texts);
    let time = game.and_then(|g| m.block(g + GAME_TIME, 4));
    let name = player.progress.as_ref().map(|p| p.name.clone());
    // O nome e a classe não mudam na vida do personagem: carregar um save anterior dele dá o mesmo.
    let save = save_of(player);
    WorldState {
        world: place.id,
        save_id: save.unwrap_or_default(),
        game_time_ms: time.and_then(|t| u32_at(&t, 0)).unwrap_or(0).into(),
        save_name: name.unwrap_or_default(),
        extra: HashMap::from([
            ("up_axis".to_string(), string_value("y")),
            ("place".to_string(), string_value(&place.name)),
        ]),
        ..WorldState::default()
    }
}

/// O que um comando pode mudar num personagem: endereço e bytes.
pub type Write = (u64, Vec<u8>);

/// Muda um número. O máximo é o do próprio personagem.
pub fn set(b: &Being, name: &str, value: f64) -> Result<Write, String> {
    let put = |at: u64, max: i32| {
        let v = value.clamp(0.0, max.into()) as i32;
        Ok((at, v.to_le_bytes().to_vec()))
    };
    match (name, &b.progress) {
        _ if !value.is_finite() => Err(format!("{name}: número inválido")),
        ("health", _) => put(b.data + DATA_HEALTH as u64, b.health[1]),
        ("focus", Some(_)) => put(b.data + DATA_FOCUS as u64, b.focus[1]),
        ("souls", Some(p)) => put(p.at + PROGRESS_SOULS as u64, 999_999_999),
        _ => Err(format!("{name} não pode ser mudado")),
    }
}

pub fn health(b: &Being, value: i32) -> Write {
    let value = value.clamp(0, b.health[1]);
    (b.data + DATA_HEALTH as u64, value.to_le_bytes().to_vec())
}

pub fn health_now<M: Memory>(m: &M, b: &Being) -> Option<i32> {
    m.u32(b.data + DATA_HEALTH as u64).map(|v| v as i32)
}

/// Passa para este time, e golpe nenhum o mata.
pub fn ally<M: Memory>(m: &M, b: &Being, team: i32) -> Vec<Write> {
    let spared = b.data + DATA_SPARED;
    let bits = m.array::<1>(spared).map(|[bits]| (spared, vec![bits | 1]));
    let team = (b.chr + CHR_TEAM, team.to_le_bytes().to_vec());
    bits.into_iter().chain([team]).collect()
}

/// Pode morrer de novo: desfaz o que [`ally`] ligou. O corpo de quem morreu cai pelo caminho do jogo, com a queda.
pub fn mortal<M: Memory>(m: &M, b: &Being) -> Option<Write> {
    let spared = b.data + DATA_SPARED;
    let [bits] = m.array::<1>(spared)?;
    Some((spared, vec![bits & !1]))
}

/// A pessoa está golpeando? Dois algarismos de cima são a arma; o resto, o golpe.
pub fn is_strike(doing: i32) -> bool {
    doing >= 20_000_000 && (30_000..40_000).contains(&(doing % 1_000_000))
}

/// Um corpo de pessoa fazendo algo que não é ficar parado nem andar.
pub fn is_act(doing: i32) -> bool {
    plain(doing) >= 22_000
}

pub fn last_fire<M: Memory>(m: &M, game: u64) -> Option<u32> {
    m.u32(game + GAME_FIRE)?.checked_sub(SEAT)
}

/// O giro do corpo, em radianos do jogo, para olhar de `from` para `to`; a frente dele é -Z.
pub fn facing(from: [f32; 3], to: [f32; 3]) -> f32 {
    (from[0] - to[0]).atan2(from[2] - to[2])
}

/// Vira o corpo, em radianos do jogo.
pub fn face(b: &Being, yaw: f32) -> Write {
    (b.body + BODY_YAW as u64, yaw.to_le_bytes().to_vec())
}

/// O giro do corpo neste instante, em radianos do jogo.
pub fn yaw_now<M: Memory>(m: &M, chr: u64) -> Option<f32> {
    let body = m.ptr(m.ptr(chr + CHR_MODULES)? + MODULE_PHYSICS)?;
    let yaw = f32::from_le_bytes(m.array(body + BODY_YAW as u64)?);
    yaw.is_finite().then_some(yaw)
}

/// Um inimigo dando um golpe: os `W_Attack` do jogo vão de 3000 a 4700, e um corpo com variações põe milhões na frente.
pub fn is_enemy_strike(doing: i32) -> bool {
    (3_000..5_000).contains(&plain(doing))
}

/// Um inimigo se esquivando: os `W_Step` do jogo vão de 6000 a 6200.
pub fn is_enemy_step(doing: i32) -> bool {
    (6_000..6_300).contains(&plain(doing))
}

/// O golpe ou a esquiva de um inimigo, pelo nome com que a inteligência do jogo o pede. Os nomes são os mesmos em toda criatura. Pelo número, o jogo
/// não faz esquiva nenhuma, e 46 dos golpes não têm número.
pub fn enemy_move(doing: i32) -> Option<String> {
    let n = plain(doing);
    if is_enemy_strike(doing) {
        Some(format!("W_Attack{n}"))
    } else {
        is_enemy_step(doing).then(|| format!("W_Step{n}"))
    }
}

/// Um inimigo mudando de forma ou se levantando, ou um chefe numa cena da luta dele. A inteligência da cópia está contida e não faria isto sozinha; e os golpes da segunda forma
/// não acertam ninguém num corpo que ficou na primeira.
pub fn is_change(doing: i32) -> bool {
    let doing = if doing > 0 { doing % 1_000_000 } else { 0 };
    (7_000..7_600).contains(&doing) || (20_000..20_030).contains(&doing)
}

/// O que o jogo faz com o corpo da pessoa sem ser luta: usar portas e alavancas, pegar um item, tirar a espada, sentar na fogueira, os gestos. As de
/// 63000 ficam de fora: são as de sumir numa viagem.
pub fn is_scene(doing: i32) -> bool {
    (60_000..63_000).contains(&doing)
        || (64_000..70_000).contains(&doing)
        || (80_000..86_000).contains(&doing)
}

/// Numa escada, da hora de segurar à de soltar.
pub fn is_ladder(doing: i32) -> bool {
    (28_000..29_000).contains(&doing)
}

/// O número de uma animação de criatura sem os milhões da variação do corpo.
pub fn plain(animation: i32) -> i32 {
    if animation > 0 {
        animation % 1_000_000
    } else {
        animation
    }
}

/// Faz o corpo tocar uma animação dele, pelo número. Numa criatura, o jogo põe sozinho os milhões da variação dela: pedido já com eles, nada toca.
pub fn animate(b: &Being, animation: i32) -> Option<Write> {
    let at = b.event? + EVENT_ANIMATION;
    let animation = if b.hostile() {
        plain(animation)
    } else {
        animation
    };
    Some((at, animation.to_le_bytes().to_vec()))
}

/// O lugar dele agora, mais isto. Lido na hora: a última leitura já tem uns quadros.
pub fn shifted<M: Memory>(m: &M, b: &Being, by: [f32; 3]) -> Option<Write> {
    let at = b.body + BODY_POSITION as u64;
    let now = m.array::<12>(at)?;
    let now = now.as_chunks::<4>().0;
    let to = (0..3).flat_map(|i| (f32::from_le_bytes(now[i]) + by[i]).to_le_bytes());
    Some((at, to.collect()))
}

/// Leva o personagem a outro lugar. `yaw` em graus do contrato.
pub fn place(b: &Being, to: [f64; 3], yaw: Option<f32>) -> Result<Vec<Write>, String> {
    if !to.iter().all(|v| v.is_finite()) {
        return Err("posição inválida".into());
    }
    let bytes = to.iter().flat_map(|v| (*v as f32).to_le_bytes()).collect();
    let mut all = vec![(b.body + BODY_POSITION as u64, bytes)];
    if let Some(yaw) = yaw.filter(|y| y.is_finite()) {
        let radians = turned(yaw).to_radians().to_le_bytes().to_vec();
        all.push((b.body + BODY_YAW as u64, radians));
    }
    Ok(all)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    fn put(m: &Fake, (at, bytes): Write) {
        m.put(at, &bytes);
    }

    fn someone(m: &Fake, at: u64, handle: i32, x: f32) {
        m.number(at + CHR_HANDLE, handle);
        let (modules, data, body) = (at + 0x3000, at + 0x4000, at + 0x5000);
        m.pointer(at + CHR_MODULES, modules);
        m.pointer(modules + MODULE_DATA, data);
        m.pointer(modules + MODULE_PHYSICS, body);
        m.number(data + DATA_HEALTH as u64, 50);
        m.number(data + DATA_HEALTH as u64 + 4, 100);
        let model: Vec<u8> = "c1100_0001"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        m.put(data + DATA_MODEL as u64, &model[..18]);
        m.put(body + BODY_POSITION as u64, &x.to_le_bytes());
    }

    pub fn someone_at(position: [f32; 3]) -> Being {
        let mut b = read(&game(), WORLD).remove(1);
        b.position = position;
        b
    }

    const WORLD: u64 = BASE + 0x100;
    const PLAYER: u64 = BASE + 0x1_0000;

    fn game() -> Fake {
        let m = Fake::new(0x6_0000);
        someone(&m, PLAYER, 1, 0.0);
        m.pointer(WORLD + WORLD_PLAYER, PLAYER);
        m.pointer(PLAYER + PLAYER_PROGRESS, PLAYER + 0x6000);
        m.number(PLAYER + 0x6000 + PROGRESS_SOULS as u64, 7);
        let (blocks, seats) = (BASE + 0x1000, BASE + 0x2000);
        m.number(WORLD + WORLD_BLOCKS, 2);
        m.pointer(WORLD + WORLD_BLOCKS + 8, blocks);
        // A primeira área está vazia, como as que o jogo não carregou.
        let block = blocks + BLOCK_SIZE;
        m.number(block + BLOCK_ROOM, 4);
        m.pointer(block + BLOCK_ROOM + 8, seats);
        m.pointer(block + BLOCK_INFO, BASE + 0x1800);
        m.number(BASE + 0x1800 + INFO_MAP, 0x1E01_0000);
        for (i, x) in [30.0, 5.0, 500.0].into_iter().enumerate() {
            let at = BASE + 0x2_0000 + i as u64 * 0x1_0000;
            someone(&m, at, 10 + i as i32, x);
            m.pointer(seats + (i * SEAT_SIZE) as u64, at);
        }
        m
    }

    #[test]
    fn the_player_comes_first_and_then_who_is_near() {
        let all = read(&game(), WORLD);
        let who: Vec<_> = all.iter().map(|b| b.handle).collect();
        assert_eq!(who, [1, 11, 10]); // o terceiro está longe demais
        let me = state(&all[0]);
        assert_eq!(me.parameters["souls"], integer(7));
        assert!(me.tags.contains(&"player".to_string()));
        assert_eq!(state(&all[1]).r#type, "c1100");
        // O mapa sem ninguém não está carregado.
        assert_eq!(
            (&*all[1].place, &*all[0].near),
            ("m30_01", &["m30_01".to_string()][..])
        );
        assert_eq!(me.extra["worlds"], string_value("m30_01"));
        assert!(read(&Fake::new(0x1000), WORLD).is_empty());
    }

    #[test]
    fn who_never_stepped_on_the_floor_is_known() {
        let m = game();
        assert!(being(&m, PLAYER).unwrap().landed);
        m.number(PLAYER + CHR_FLOOR, -1);
        assert!(!being(&m, PLAYER).unwrap().landed);
    }

    #[test]
    fn changes_land_where_they_are_read() {
        let m = game();
        let me = read(&m, WORLD).remove(0);
        put(&m, set(&me, "health", 9999.0).unwrap());
        put(&m, set(&me, "souls", 1234.0).unwrap());
        for w in place(&me, [1.0, 2.0, 3.0], Some(90.0)).unwrap() {
            put(&m, w);
        }
        let now = read(&m, WORLD).remove(0);
        assert_eq!(now.health, [100, 100]);
        assert_eq!(state(&now).parameters["souls"], integer(1234));
        assert_eq!(now.position, [1.0, 2.0, 3.0]);
        assert!((state(&now).rotation.unwrap().yaw - 90.0).abs() < 0.01);
        assert!(set(&me, "level", 1.0).is_err());
        assert!(set(&me, "health", f64::NAN).is_err());
        assert!(place(&me, [f64::NAN, 0.0, 0.0], None).is_err());
    }

    #[test]
    fn who_was_made_here_is_known_and_can_be_an_ally() {
        let m = game();
        let (seats, chr) = (BASE + 0x3000, BASE + 0x5_0000);
        m.number(WORLD + WORLD_MADE, 2);
        m.pointer(WORLD + WORLD_MADE + 8, seats);
        m.pointer(seats + SEAT_SIZE as u64, chr);
        someone(&m, chr, 0x77, 2.0);
        m.number(chr + CHR_TEAM, 6);
        assert_eq!(made(&m, WORLD, 0x77), Some(chr));
        assert_eq!(made(&m, WORLD, 10), None);
        let find = |m: &Fake| read(m, WORLD).into_iter().find(|b| b.handle == 0x77);
        let b = find(&m).unwrap();
        assert!(b.made && b.hostile(), "inimigo até virar amigo");
        assert_eq!(state(&b).extra["record"], string_value("c1100:0"));
        assert!(
            Being {
                thinks: true,
                ..b.clone()
            }
            .hostile()
        );
        ally(&m, &b, 2).into_iter().for_each(|w| put(&m, w));
        assert_eq!(find(&m).unwrap().team, 2);
        put(&m, health(&b, 999));
        assert_eq!(health_now(&m, &b), Some(100));
        let named = |n| enemy_move(n);
        assert_eq!(named(1_003_005).as_deref(), Some("W_Attack3005"));
        assert_eq!(named(3_050).as_deref(), Some("W_Attack3050"));
        assert_eq!(named(6_001).as_deref(), Some("W_Step6001"));
        assert!(named(7_000).is_none() && named(5_000).is_none() && named(-1).is_none());
        assert!(is_enemy_strike(3_005) && !is_enemy_strike(0) && !is_enemy_strike(8_000));
        assert!(is_change(20_010) && is_change(1_007_001) && !is_change(3_000) && !is_change(-1));
        assert!(is_scene(68_010) && is_scene(80_100) && is_scene(60_070));
        assert!(!is_scene(63_010) && !is_scene(22_100) && !is_scene(23_030_000));
        assert!(is_strike(23_030_000) && !is_strike(23_000_000) && !is_strike(-1));
    }

    #[test]
    fn a_varied_enemy_is_asked_for_the_plain_number() {
        let mut b = someone_at([0.0; 3]);
        (b.team, b.thinks, b.event) = (6, true, Some(0x100));
        let asked = |b: &Being, n| animate(b, n).map(|(_, bytes)| bytes);
        let bytes = |n: i32| Some(n.to_le_bytes().to_vec());
        assert!(b.hostile());
        assert_eq!(asked(&b, 1_003_005), bytes(3_005), "a zarabatana");
        assert_eq!(asked(&b, 3_005), bytes(3_005));
        (b.player, b.team) = (true, 1);
        assert!(!b.hostile());
        assert_eq!(asked(&b, 23_030_000), bytes(23_030_000), "a arma da pessoa");
    }

    #[test]
    fn an_enemy_made_here_is_one_even_without_a_mind() {
        let mut b = someone_at([0.0; 3]);
        (b.team, b.thinks) = (6, false);
        assert!(!b.hostile(), "um corpo do cenário");
        b.made = true;
        assert!(b.hostile(), "o inimigo de quem hospeda, criado aqui");
        b.team = 2;
        assert!(!b.hostile(), "o corpo de um amigo");
    }

    #[test]
    fn a_gesture_shows_even_among_other_layers() {
        let m = game();
        let chr = read(&m, WORLD).remove(0).chr;
        let modules = m.ptr(chr + CHR_MODULES).unwrap();
        let action = BASE + 0x4200;
        m.pointer(modules + MODULE_ACTION, action);
        let put = |i: u64, a| m.number(action + ACTION_LAST + i * ACTION_EACH as u64, a);
        let last = action + ACTION_LAST + (ACTIONS * ACTION_EACH) as u64 + 4;
        put(2, 27_117);
        m.number(last, 2);
        assert_eq!(shown(&m, chr), Some(27_117), "a última");
        put(1, 80_100);
        assert_eq!(
            read(&m, WORLD)[0].shown,
            80_100,
            "o gesto, com outra camada por cima"
        );
        put(1, 0);
        m.number(last, 99);
        assert_eq!(shown(&m, chr), None);
    }

    #[test]
    fn an_enemy_says_what_it_is_worth() {
        let m = game();
        let mut b = read(&m, WORLD).remove(1);
        assert_eq!(worth(&m, &b), 0);
        let (line, row) = (BASE + 0x4000, BASE + 0x4100);
        m.pointer(b.chr + CHR_LINE, line);
        m.pointer(line + LINE_ROW, row);
        m.number(row + ROW_SOULS, 400);
        b.worth = worth(&m, &b);
        (b.thinks, b.team) = (true, 6);
        assert_eq!(state(&b).extra["experience"], integer(400));
        b.team = 2;
        assert!(!state(&b).extra.contains_key("experience"));
    }

    #[test]
    fn empty_hands_are_all_the_same() {
        let m = game();
        let at = PLAYER + 0x6000;
        for (i, code) in [21_040_000, 2_010_000, 110_000, 110_000, 110_000, 110_000]
            .into_iter()
            .enumerate()
        {
            m.number(at + WORN + i as u64 * 4, code);
        }
        m.number(at + WORN_NOW + 4, 2);
        let me = read(&m, WORLD).remove(0);
        let hands = hands(&m, &me).unwrap();
        assert_eq!(hands.now, [0, 2]);
        assert!(hands.holds(1, 2) && hands.holds(1, 1) && !hands.holds(1, 0));
        assert!(hands.holds(0, 0) && !hands.holds(0, 1));
    }

    #[test]
    fn a_body_faces_who_it_looks_at() {
        assert!(facing([0.0; 3], [0.0, 0.0, -1.0]).abs() < 1e-6);
        let side = facing([0.0; 3], [-1.0, 0.0, 0.0]).to_degrees();
        // No contrato, -x é 90.
        assert!((turned(side) - 90.0).abs() < 1e-3, "{side}");
    }
}

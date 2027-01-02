//! O jogo para os mods: quem está por perto, a maleta e a campanha, e o que os scripts pedem para mudar.
//!
//! Tudo roda numa etapa do quadro, na thread do próprio motor ([`mb_shim::session`]).

#[cfg(debug_assertions)]
mod asks;
mod born;
mod chainsaw;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mb_coop::entity_id;
use mb_loader::filelog::FileLog;
use mb_loader::laps;
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::{Engine, Object};
use mb_re_types::object::{Four, Guid, Maybe, list, some};
use mb_re_types::stages::{self, Around};
use mb_re_types::virtuals;
use mb_shim::link::string_value;
use mb_shim::session::{
    self, Fault, Game, Reply, Session, Whereabouts, Who, capability, int, missing, point, texts,
    unavailable, wrong, yes,
};
use mb_shim::v1::{
    Capability, Command, CoopPoseFrame, EntityRef, EntityState, Event, InventoryItem,
    InventoryState, Rotation, Vec3, WorldState, command::Op, command_result::Payload,
};

use crate::coop::{self, Club};
use chainsaw::{Calls, Hand, four};

pub const GAME: &str = "re4";
/// Antes de os personagens decidirem o quadro. A câmera refaz só etapas do desenho: esta roda uma vez.
const STAGE: &str = "UpdateBehavior";
const PATIENCE: Duration = Duration::from_secs(90);

/// `chainsaw.EquipType.Main`.
const MAIN: i32 = 0;
const KNIFE: i32 = 1;
/// Tipos de item: arma de fogo e de corte.
const GUN: i32 = 5;
const MELEE: i32 = 6;
/// `chainsaw.AddItemType.Add`.
const ADD: i32 = 0;
/// `chainsaw.HateTargetInfo.FindSourceType.FsmControl`, o do próprio jogo quando ele manda alguém notar.
const TOLD: i32 = 7;
/// O começo do nome dos animais em `chainsaw.CharacterKindID`: a vaca é `ch8_g3z0`.
const ANIMAL: &str = "ch8_";
/// As origens de quem sabe sem ter visto nem ouvido: nasceu sabendo, a cena mandou, ou entraram no lugar que ele guarda.
const BY_DESIGN: [i32; 3] = [1, TOLD, 8];
/// `chainsaw.HateTargetInfo.FindStateType.Finding`: daqui em diante ele viu alguém.
const FOUND: i32 = 2;
/// `chainsaw.ForceMoveInfo.EndType.TimeOut`: anda até chegar ou até o tempo acabar.
const TIME_OUT: i32 = 4;
/// Nenhuma munição.
const NONE: i32 = -1;

const GIVE: &str = "give:";
const WALK: Duration = Duration::from_secs(20);
/// Em quanto tempo o jogo leva alguém a um lugar.
const ARRIVES: Duration = Duration::from_millis(1500);
const LOADS: Duration = Duration::from_millis(mb_coop::LOAD_MS as u64);
/// Quanto esperar a arma chegar à mão.
const DRAWS: Duration = Duration::from_millis(1700);

fn capabilities(births: bool) -> Vec<Capability> {
    let y = ("up_axis", string_value("y"));
    let mut all = vec![
        capability("player.query", std::slice::from_ref(&y)),
        capability("player.inventory", &[]),
        capability("player.equip", &[]),
        capability("player.teleport", &[]),
        capability("npc.query", &[y]),
        capability("npc.move_to", &[("path", string_value("game"))]),
        capability("npc.attack", &[]),
        capability("world.query", &[]),
        capability(
            "entity.parameters",
            &[(
                "writable",
                texts(&["health", "ptas", "ammo", "give:<item>"]),
            )],
        ),
        capability("events.entity", &[]),
        // Os de missão e de lugar já saem, mas só entram aqui quando forem vistos no jogo.
    ];
    if births {
        all.push(capability("world.spawn", &[]));
        all.push(capability("world.despawn", &[]));
        all.extend(coop::capabilities());
    }
    all
}

/// Tirar um aldeão da história já derrubou o jogo: algo dele ainda rodava e leu o que não existia mais.
const NOT_YET: &str = "tirar inimigos do Resident Evil 4 está desligado: pode derrubar o jogo. Use a vida em zero para derrotá-lo";

/// A cena continua mexendo no corpo dele até acabar.
const ACTING: &str = "este inimigo está numa cena da história: espere ela acabar";

/// Só para repetir a queda no teste: tira até quem está numa cena.
fn may_break() -> bool {
    cfg!(debug_assertions)
        && std::env::var("MODBRIDGE_PROVA_REMOVER").is_ok_and(|how| how == "cena")
}

/// Só o teste que procura a causa liga.
fn may_remove() -> bool {
    cfg!(debug_assertions) && std::env::var_os("MODBRIDGE_PROVA_REMOVER").is_some()
}

struct Shared {
    engine: Engine,
    talk: Mutex<(Session, Remake)>,
    #[cfg(debug_assertions)]
    asks: Option<asks::Asks>,
}

static SHARED: OnceLock<Shared> = OnceLock::new();

/// Espera o jogo montar o quadro, sem segurar quem chama.
pub fn start(dir: PathBuf, version: &'static str, log: &FileLog) -> Result<(), String> {
    coop::log(log);
    let log = log.clone();
    let work = move || {
        let said = std::panic::catch_unwind(|| join(&dir, version));
        log.line(match said {
            Ok(Ok(None)) => "mods: ligados".to_string(),
            Ok(Ok(Some(e))) => format!("mods: ligados, sem criar inimigos: {e}"),
            Ok(Err(e)) => format!("mods: {e}"),
            Err(_) => "mods: erro interno".to_string(),
        });
    };
    let thread = std::thread::Builder::new().name("mb-mods".into());
    thread.spawn(work).map(drop).map_err(|e| e.to_string())
}

fn join(dir: &std::path::Path, version: &str) -> Result<Option<String>, String> {
    let begun = Instant::now();
    let engine = loop {
        // O jogo desembrulha partes de si ao abrir: no começo pode faltar algo.
        match Engine::find() {
            Ok(engine) if stages::names(&engine).iter().any(|n| n == STAGE) => break engine,
            Err(e) if begun.elapsed() > PATIENCE => return Err(e),
            _ if begun.elapsed() > PATIENCE => return Err("o quadro não foi montado".into()),
            _ => std::thread::sleep(Duration::from_secs(1)),
        }
    };
    let game = Remake::find(&engine.types()?)?;
    let who = Who {
        game: GAME,
        game_version: version,
        shim_version: env!("CARGO_PKG_VERSION"),
        dir,
    };
    let missing = game.calls.births.as_ref().err().cloned();
    let session = Session::start(&who, capabilities(game.calls.births.is_ok()));
    crate::pace::report(&session);
    let talk = Mutex::new((session, game));
    let shared = Shared {
        engine,
        talk,
        #[cfg(debug_assertions)]
        asks: asks::Asks::new(&engine),
    };
    if SHARED.set(shared).is_err() {
        return Err("a ligação já existe".into());
    }
    let around = Around {
        before: frame,
        after: || (),
    };
    // SAFETY: é onde o motor roda os scripts do jogo, e é isso que `frame` faz; a DLL nunca é descarregada.
    unsafe { stages::surround(&engine, STAGE, around) }?;
    Ok(missing)
}

fn frame() {
    let _time = crate::pace::MODS.start();
    let Some(shared) = SHARED.get() else { return };
    // SAFETY: `frame` só é chamada dentro de uma etapa do motor.
    let Some(context) = (unsafe { shared.engine.context() }) else {
        return;
    };
    // SAFETY: o ambiente é o desta thread, e nada do que é criado aqui passa deste quadro sem ficar preso.
    let _inside = unsafe { shared.engine.inside(context) };
    let mut talk = shared.talk.lock().unwrap_or_else(PoisonError::into_inner);
    let (session, game) = &mut *talk;
    game.context = Some(Context(context));
    game.read.forget();
    #[cfg(debug_assertions)]
    if let Some(asks) = &shared.asks {
        asks.answer(context, game);
    }
    laps::begin();
    session.frame(game);
    for told in laps::end() {
        coop::tell(&told);
    }
}

/// O ambiente da thread, que só vale durante a etapa.
struct Context(Object);
// SAFETY: é trocado no começo de cada etapa e usado só nela, pela thread que a roda.
unsafe impl Send for Context {}

/// Quem está no mundo nesta etapa. Vários perguntam no mesmo quadro, e o jogo só é lido uma vez.
#[derive(Default)]
struct Read(RefCell<Option<Vec<Being>>>);
// SAFETY: idem: some no começo de cada etapa.
unsafe impl Send for Read {}

impl Read {
    fn get(&self, read: impl FnOnce() -> Vec<Being>) -> Vec<Being> {
        self.0.borrow_mut().get_or_insert_with(read).clone()
    }

    fn forget(&self) {
        self.0.take();
    }
}

/// Alguém no mundo, durante a etapa.
#[derive(Clone, Copy)]
pub struct Being {
    pub code: u32,
    pub who: Object,
    pub is: Is,
}

impl Being {
    fn id(&self) -> String {
        entity_id(self.code)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Is {
    Player,
    Partner,
    Foe,
    Person,
}

/// Um pedido que o jogo ainda está cumprindo.
struct Wait {
    ask: u64,
    who: String,
    goal: Goal,
    until: Instant,
}

enum Goal {
    /// Ir a um lugar, assim que o jogo o carregar.
    Load([f32; 3], Option<f32>),
    /// Chegar a um lugar.
    Place([f32; 3]),
    /// Ter esta arma na mão.
    Arm(Guid),
    /// Aparecer na cena. Quem nasce surge no zero do mapa, e só então vai para o lugar dele.
    Born([f32; 3], f32),
    /// O mesmo, já a caminho do lugar. O jogo aceita o lugar de primeira, mas ainda não o ângulo: esse vai de novo na chegada.
    Settled([f32; 3], Option<f32>),
    /// Esperar a vez de sair: um por quadro, como quando o jogo os tira aos poucos.
    Leaving,
    /// Sair dela.
    Gone,
}

pub struct Remake {
    calls: Calls,
    context: Option<Context>,
    read: Read,
    /// Número → nome dos itens, dos tipos de personagem e dos capítulos.
    items: HashMap<i32, String>,
    kinds: HashMap<i32, String>,
    chapters: HashMap<i32, String>,
    /// O nome de cada item na língua do jogo, já perguntado.
    names: HashMap<i32, String>,
    waits: Vec<Wait>,
    place: Whereabouts,
    chapter: Option<i32>,
    /// Emprestado enquanto trabalha: aí é `None`.
    club: Option<Club>,
    areas: coop::area::Calls,
    /// Sem isto, o convidado vê também os inimigos que só o jogo dele tem.
    pub veil: Result<coop::veil::Calls, String>,
    pub nests: Result<coop::nests::Nests, String>,
    /// Onde estão os amigos da sala, e em que área.
    pub friends: Vec<([f32; 3], Option<i32>)>,
    /// Quem joga aqui hospeda a sala: os inimigos em volta dos amigos são deste jogo.
    pub hosts: bool,
    /// O lugar que a sala espera carregar.
    pub wanted: Option<[f32; 3]>,
    /// O da cena a que um amigo a chama.
    pub drawn: Option<[f32; 3]>,
    /// Onde está o amigo que quem caiu assiste: o mundo em volta dele carrega como se a pessoa estivesse lá.
    pub beside: Option<[f32; 3]>,
}

fn constants(types: &Db, of: &str) -> Result<HashMap<i32, String>, String> {
    let all = types.constants(of).into_iter();
    let all: HashMap<_, _> = all.map(|(name, value)| (value as i32, name)).collect();
    (!all.is_empty())
        .then_some(all)
        .ok_or_else(|| format!("{of}: sem os nomes"))
}

/// A área de alguém. Quem nada ou voa pode não estar em nenhuma, como o chefe do lago: ele está onde está quem joga aqui.
fn area_of(own: i32, player: impl FnOnce() -> i32) -> i32 {
    if own > 0 { own } else { player() }
}

/// O número de uma área começa pelo da região dela: 40510 fica na vila. O da fuga, embaixo da ilha, é a única exceção: conferido nas 413
/// áreas com a conta do próprio jogo (`EnvSceneStructureDB.getPrefectureID`).
fn region(stage: i32) -> String {
    match stage / 10_000 {
        ..=0 => String::new(),
        5 if stage / 1_000 == 59 => "ilha".into(),
        4 => "vila".into(),
        5 => "castelo".into(),
        6 => "ilha".into(),
        other => format!("regiao-{other}"),
    }
}

/// Para onde alguém olha, em graus: 0 = +z, 90 = -x.
pub fn yaw([x, y, z, w]: [f32; 4]) -> f32 {
    let ahead = [2.0 * (x * z + w * y), 1.0 - 2.0 * (x * x + y * y)];
    -ahead[0].atan2(ahead[1]).to_degrees()
}

pub fn turn(yaw: f32) -> Four {
    let half = -yaw.to_radians() / 2.0;
    Four([0.0, half.sin(), 0.0, half.cos()])
}

fn vector([x, y, z]: [f32; 3]) -> Vec3 {
    let [x, y, z] = [x, y, z].map(f64::from);
    Vec3 { x, y, z }
}

/// As categorias comuns a todos os jogos, a partir de `chainsaw.ItemType`.
fn categories(kind: i32) -> &'static [&'static str] {
    match kind {
        1 => &["ammo"],
        2 => &["potion"],
        GUN => &["weapon", "ranged"],
        MELEE => &["weapon", "melee"],
        7 => &["weapon", "throwable"],
        _ => &[],
    }
}

/// Quem é, dos que têm nome. Os outros são só do tipo deles.
fn known(kind: &str) -> &'static str {
    match kind {
        "ch0_a0z0" => "Leon",
        "ch0_a1z0" => "Ashley",
        _ => "",
    }
}

const GONE: &str = "não há partida aberta";

impl Remake {
    fn find(types: &Db) -> Result<Self, String> {
        Ok(Self {
            calls: Calls::find(types)?,
            context: None,
            read: Read::default(),
            items: constants(types, "chainsaw.ItemID")?,
            kinds: constants(types, "chainsaw.CharacterKindID")?,
            chapters: constants(types, "chainsaw.ChapterID")?,
            names: HashMap::new(),
            waits: Vec::new(),
            place: Whereabouts::default(),
            chapter: None,
            club: Some(Club::find(types)?),
            areas: coop::area::Calls::find(types)?,
            veil: coop::veil::Calls::find(types),
            nests: coop::nests::Nests::find(types),
            friends: Vec::new(),
            hosts: false,
            wanted: None,
            drawn: None,
            beside: None,
        })
    }

    /// Só existe durante uma etapa: quem chama está nela.
    pub fn context(&self) -> Object {
        (self.context.as_ref()).map_or(std::ptr::null_mut(), |c| c.0)
    }

    pub fn everyone(&self) -> Vec<Being> {
        self.read.get(|| self.look())
    }

    fn look(&self) -> Vec<Being> {
        let (c, at) = (self.context(), &self.calls);
        let Some(all) = some((at.characters)(c)) else {
            return Vec::new();
        };
        let Some(me) = some((at.player)(c, all)) else {
            return Vec::new();
        };
        let mut found = vec![(me, Is::Player)];
        found.extend(some((at.partner)(c, all)).map(|p| (p, Is::Partner)));
        found.extend(list((at.foes)(c, all)).into_iter().map(|f| (f, Is::Foe)));
        found.extend(
            list((at.people)(c, all))
                .into_iter()
                .map(|p| (p, Is::Person)),
        );
        let being = |(who, is): (Object, Is)| {
            // Sem corpo, ele ainda não está no mundo, ou já saiu.
            some((at.body)(c, who))?;
            let code = (at.code)(c, some((at.id)(c, who))?);
            let code = code as u32;
            Some(Being { code, who, is })
        };
        found.into_iter().filter_map(being).collect()
    }

    fn state(&self, b: &Being) -> Option<EntityState> {
        let (c, at) = (self.context(), &self.calls);
        let kind = (at.kind)(c, b.who);
        let kind = self.kinds.get(&kind).cloned().unwrap_or_default();
        let [x, y, z, _] = four(at.position, c, b.who);
        let points = some((at.hit_points)(c, b.who));
        let life = points.map_or(0, |p| (at.life)(c, p));
        let tags: &[&str] = match b.is {
            Is::Player => &["player", "local"],
            Is::Partner => &["npc", "friendly", "ally"],
            Is::Foe => &["npc", "hostile"],
            Is::Person => &["npc"],
        };
        let mut state = EntityState {
            r#ref: Some(EntityRef {
                id: b.id(),
                ..EntityRef::default()
            }),
            name: known(&kind).into(),
            r#type: kind,
            position: Some(vector([x, y, z])),
            rotation: Some(Rotation {
                yaw: yaw(four(at.rotation, c, b.who)),
                ..Rotation::default()
            }),
            health: life.into(),
            max_health: points.map_or(0, |p| (at.whole_life)(c, p)).into(),
            alive: life > 0 && !(at.eliminated)(c, b.who),
            tags: tags.iter().map(|t| (*t).into()).collect(),
            world: self.world(b.who),
            ..EntityState::default()
        };
        let mut set = |name: &str, value| _ = state.parameters.insert(name.into(), value);
        set("health", int(life));
        if b.is == Is::Foe && is_made(b.code) {
            // Mesmo número, mesmo tipo e por perto: é o mesmo nos dois jogos, e não ganha cópia ao lado.
            let kind = string_value(&state.r#type);
            state.extra.insert("record".into(), kind);
            state.extra.insert("dynamic".into(), yes(true));
        } else if b.is == Is::Foe
            && self.hosts
            && let Some(birth) = self.nests.as_ref().ok().and_then(|n| n.birth(c, b.code))
        {
            state.extra.insert("birth".into(), birth.value());
        }
        match b.is {
            Is::Player => {
                if let Some(purse) = some((at.purse)(c)) {
                    set("ptas", int((at.money)(c, purse)));
                }
                if let Some(gun) = self.gun(b.who) {
                    set("ammo", int((at.ammo)(c, gun)));
                }
            }
            Is::Foe if at.enemies.has(b.who) => {
                if let Some(head) = some((at.head)(c, b.who)) {
                    let aware = (at.awareness)(c, head);
                    let aware = ["lost", "attention", "found", "searching"].get(aware as usize);
                    let aware = string_value(aware.unwrap_or(&""));
                    state.extra.insert("awareness".into(), aware);
                }
            }
            _ => {}
        }
        Some(state)
    }

    /// A região do mapa: a vila, o castelo ou a ilha. As áreas de uma região são um mapa só, sem corte entre elas.
    /// Vazio enquanto não há partida rodando: a sala espera por ele para pôr alguém no mundo.
    fn world(&self, who: Object) -> String {
        if self.is_playing() {
            region(area_of((self.calls.stage)(self.context(), who), || {
                self.stage()
            }))
        } else {
            String::new()
        }
    }

    /// A partida está rodando. Falso nos menus e enquanto o lugar carrega, quando as pessoas já existem mas não estão prontas.
    pub fn is_playing(&self) -> bool {
        let (c, at) = (self.context(), &self.calls);
        some((at.flow)(c)).is_some_and(|flow| (at.in_game)(c, flow))
    }

    /// O jogo já carregou este lugar?
    fn has(&self, place: [f32; 3]) -> bool {
        (self.club.as_ref()).is_none_or(|club| club.has(self, place))
    }

    /// Pede ao jogo o lugar que alguém espera, e solta o de antes.
    fn fetch(&mut self) {
        let asked = self.waits.iter().find_map(|w| match w.goal {
            Goal::Load(to, _) => Some(to),
            _ => None,
        });
        let area = asked.or(self.wanted).or(self.drawn);
        let area = area.and_then(|to| coop::area::of(to, &self.friends));
        let mut all: Vec<_> = area.into_iter().collect();
        let (mut own, mut beside) = (None, None);
        if (self.hosts || self.beside.is_some()) && self.is_playing() {
            let everyone = self.everyone();
            let me = everyone.iter().find(|b| b.is == Is::Player);
            own = me.map(|b| (self.area(b), self.place(b).0));
            beside = coop::area::beside(self.beside, &self.friends);
            #[cfg(debug_assertions)]
            if coop::without("vizinhas") {
                beside = None;
            }
        }
        if self.hosts && self.is_playing() {
            all.extend(coop::area::theirs(&self.friends, own.map(|o| o.0)));
            all.sort_unstable();
            all.dedup();
        }
        self.areas.load(self.context(), &all, beside, own);
    }

    pub fn area(&self, who: &Being) -> i32 {
        (self.calls.stage)(self.context(), who.who)
    }

    /// A região de quem joga.
    pub fn region(&self) -> String {
        let all = self.everyone();
        let me = all.iter().find(|b| b.is == Is::Player);
        me.map_or(String::new(), |b| self.world(b.who))
    }

    fn bag(&self, me: Object) -> Option<Object> {
        let (c, at) = (self.context(), &self.calls);
        some((at.bag)(c, some((at.head)(c, me))?))
    }

    /// A arma de fogo na mão.
    fn gun(&self, me: Object) -> Option<Object> {
        let (c, at) = (self.context(), &self.calls);
        self.held(me).filter(|gun| (at.item_kind)(c, *gun) == GUN)
    }

    /// O que está na mão. No começo da campanha as armas ficam guardadas.
    fn held(&self, me: Object) -> Option<Object> {
        let (c, at) = (self.context(), &self.calls);
        let head = some((at.head)(c, me))?;
        ((at.weapon)(c, head) >= 0)
            .then(|| some((at.held)(c, head)))
            .flatten()
    }

    pub fn name_of(&mut self, item: i32) -> String {
        if let Some(name) = self.names.get(&item) {
            return name.clone();
        }
        let name = self.calls.item_name(self.context(), item);
        let name = name.unwrap_or_default();
        self.names.insert(item, name.clone());
        name
    }

    fn describe(&mut self, item: Object, slot: usize) -> InventoryItem {
        let c = self.context();
        let id = (self.calls.item_id)(c, item);
        let name = self.name_of(id);
        let at = &self.calls;
        let mut said = InventoryItem {
            slot: slot as i32,
            id: self.items.get(&id).cloned().unwrap_or_default(),
            name,
            count: (at.item_count)(c, item),
            max_count: (at.item_most)(c, item),
            kinds: (categories((at.item_kind)(c, item)).iter())
                .map(|k| (*k).into())
                .collect(),
            durability: (at.item_wear)(c, item).max(0),
            max_durability: (at.item_whole)(c, item).max(0),
            ..InventoryItem::default()
        };
        if (at.item_kind)(c, item) == GUN {
            let mut set = |name: &str, value| _ = said.extra.insert(name.into(), value);
            set("ammo", int((at.ammo)(c, item)));
            set("max_ammo", int((at.ammo_most)(c, item)));
            if let Some(kind) = self.items.get(&(at.ammo_kind)(c, item)) {
                set("ammo_type", string_value(kind));
            }
        }
        said
    }

    /// As armas, na ordem da maleta: é a barra que [`Op::SelectSlot`] escolhe.
    fn arms(&self, bag: Object) -> (Vec<Object>, Vec<Object>) {
        let (c, at) = (self.context(), &self.calls);
        list((at.items)(c, bag))
            .into_iter()
            .partition(|i| at.weapons.has(*i))
    }

    fn inventory(&mut self, me: &Being) -> Result<InventoryState, Fault> {
        let c = self.context();
        let bag = self.bag(me.who).ok_or_else(|| unavailable(GONE))?;
        let (arms, rest) = self.arms(bag);
        let hand = self.held(me.who).map(|w| self.calls.guid(c, w));
        let held = arms
            .iter()
            .position(|a| Some(self.calls.guid(c, *a)) == hand);
        let mut all = InventoryState {
            player: Some(EntityRef {
                id: me.id(),
                ..EntityRef::default()
            }),
            selected_slot: held.map_or(-1, |i| i as i32),
            ..InventoryState::default()
        };
        for (i, item) in arms.iter().enumerate() {
            let said = self.describe(*item, i);
            if held == Some(i) {
                all.main_hand = Some(said.clone());
            }
            all.hotbar.push(said);
        }
        for (i, item) in rest.iter().enumerate() {
            let said = self.describe(*item, arms.len() + i);
            all.backpack.push(said);
        }
        if let Some(purse) = some((self.calls.purse)(c)) {
            let money = int((self.calls.money)(c, purse));
            all.extra.insert("ptas".into(), money);
        }
        Ok(all)
    }

    /// O número de um item, pelo nome dele no jogo.
    fn item(&self, name: &str) -> Result<i32, Fault> {
        let found = self.items.iter().find(|(id, n)| **id > 0 && *n == name);
        found
            .map(|(id, _)| *id)
            .ok_or_else(|| missing(format!("{name}: o jogo não tem este item")))
    }

    /// Põe na maleta, como quem pega do chão. Negativo tira.
    fn give(&self, me: &Being, item: i32, count: i32) -> Result<(), Fault> {
        let (c, at) = (self.context(), &self.calls);
        let bag = self.bag(me.who).ok_or_else(|| unavailable(GONE))?;
        if count < 0 {
            if (at.count)(c, bag, item) < -count {
                return Err(unavailable("não há tantos na maleta"));
            }
            (at.reduce)(c, bag, item, -count);
            return Ok(());
        }
        let made = some((at.make)(c, item, count, NONE, NONE, 0, false));
        let made = made.ok_or_else(|| unavailable("o jogo não criou este item"))?;
        if !(at.fits)(c, bag, made, ADD) || !(at.pick_up)(c, bag, made) {
            return Err(unavailable("não cabe na maleta"));
        }
        Ok(())
    }

    /// Sem um golpe do jogo, a vida chega a zero e ele continua de pé. Isto o derruba como o próprio jogo faz com quem morre sem golpe
    /// (`EnemyHeadUpdater.onIntoKillZone` e `externalDead`): vida em zero e `onDead` sem golpe nenhum. É também o que registra a baixa,
    /// uma vez por inimigo, e o que decide se um chefe de duas fases já conta.
    fn fall(&self, who: &Being) {
        let (c, at) = (self.context(), &self.calls);
        let Ok(head) = self.foe(who) else {
            return;
        };
        #[cfg(debug_assertions)]
        if coop::without("baixa") {
            coop::tell("queda pelo caminho antigo, sem baixa");
            return (at.old_fall)(c, head);
        }
        if self.goes_on(who) {
            return;
        }
        // Parte do que o jogo faz ali se repete a cada chamada: se ele já cuidou desta morte, não há o que pedir.
        if (at.seen_dead)(c, who.who) {
            return;
        }
        // Sem golpe, o jogo dá a baixa a quem deu o último: na sala ela é de quem joga, mate quem matar.
        let me = some((at.player)(c, (at.characters)(c))).and_then(|me| some((at.body)(c, me)));
        if let Some((blow, me)) = some((at.last_blow)(c, who.who)).zip(me) {
            (at.set_striker)(c, blow, me);
        }
        if let Some((_, dead)) = virtuals::entry(head, at.dead) {
            // SAFETY: é a função que o banco diz ter este número, na classe de que todas estas descendem; o vazio é "sem golpe".
            let dead = unsafe { std::mem::transmute::<usize, Hand>(dead as usize) };
            dead(c, head, std::ptr::null_mut());
        }
    }

    /// Com a vida em zero, a luta com ele ainda continua: o jogo não o contaria agora, e marcá-lo tiraria a baixa do fim.
    fn goes_on(&self, who: &Being) -> bool {
        let (kind, half) = &self.calls.halves;
        let half = || half.at(who.who).and_then(|at| ProcessMemory.u32(at));
        kind.has(who.who) && half() == Some(0)
    }

    /// O jogo protege alguns inimigos da morte por um trecho, e cada jogo está no seu trecho. Quem já morreu no de quem hospeda tem de poder
    /// morrer aqui: com uma destas travas, a ordem da sala não fazia nada. Fora ficam o chefe de duas metades e quem está numa cena.
    pub fn mortal(&self, who: &Being) -> bool {
        let (c, at) = (self.context(), &self.calls);
        if self.foe(who).is_err() || self.goes_on(who) || self.in_scene() {
            return false;
        }
        let Some(points) = some((at.hit_points)(c, who.who)) else {
            return false;
        };
        for lock in [at.no_damage, at.no_death, at.immortal] {
            lock(c, points, false);
        }
        true
    }

    /// Esta morte o jogo daqui já contou, ou não é dele: ele cai sem entrar de novo na conta.
    pub fn uncounted(&self, who: &Being) {
        if self.foe(who).is_ok() && !self.goes_on(who) {
            (self.calls.set_counted)(self.context(), who.who, true);
        }
    }

    pub fn change(&self, who: &Being, name: &str, value: f64) -> Result<(), Fault> {
        let (c, at) = (self.context(), &self.calls);
        let value = value.round().clamp(-1e9, 1e9) as i32;
        let mine = || {
            let mine = who.is == Is::Player;
            mine.then_some(())
                .ok_or_else(|| wrong(format!("{name}: só de quem joga")))
        };
        match name {
            "health" => {
                let points = some((at.hit_points)(c, who.who)).ok_or_else(|| unavailable(GONE))?;
                let (now, most) = ((at.life)(c, points), (at.whole_life)(c, points));
                if now <= 0 {
                    return Err(unavailable("já está morto"));
                }
                match value.clamp(0, most) - now {
                    more @ 1.. => (at.heal)(c, points, more),
                    less @ ..0 => {
                        (at.hurt)(c, points, -less);
                        if (at.life)(c, points) <= 0 {
                            self.fall(who);
                        }
                    }
                    0 => {}
                }
            }
            "ptas" => {
                mine()?;
                let purse = some((at.purse)(c)).ok_or_else(|| unavailable(GONE))?;
                (at.set_money)(c, purse, value.max(0));
            }
            "ammo" => {
                mine()?;
                let gun = self.gun(who.who);
                let gun = gun.ok_or_else(|| unavailable("não há arma de fogo na mão"))?;
                // O jogo entrega cópias dos itens: a de verdade fica dentro da maleta.
                let real = self.bag(who.who).and_then(|bag| {
                    let case = some((at.case)(c, bag))?;
                    let (guid, [items, item]) = (at.guid(c, gun), at.stored);
                    let mut all = list(items.get(case)?).into_iter();
                    all.find_map(|i| item.get(i).filter(|i| at.guid(c, *i) == guid))
                });
                let real = real.ok_or_else(|| unavailable("a arma não está na maleta"))?;
                (at.set_ammo)(c, real, value.clamp(0, (at.ammo_most)(c, gun)));
            }
            _ => {
                mine()?;
                let item = self.item(name.trim_start_matches(GIVE))?;
                if value == 0 {
                    return Err(wrong(format!("{name}: diga quantos")));
                }
                self.give(who, item, value)?;
            }
        }
        Ok(())
    }

    /// Outra vida, `[a de agora, a cheia]`, sem golpe nem cura.
    pub fn resize(&self, who: &Being, [now, most]: [i32; 2]) -> bool {
        let (c, at) = (self.context(), &self.calls);
        let Some(points) = some((at.hit_points)(c, who.who)) else {
            return false;
        };
        (at.set_whole_life)(c, points, most);
        (at.set_life)(c, points, now);
        true
    }

    pub fn warp(&self, who: &Being, to: [f32; 3], yaw: Option<f32>) {
        self.warp_into(who, None, to, yaw);
    }

    /// `area`: a do lugar, de quem já a sabe; senão, a do amigo que está nele.
    pub fn warp_into(&self, who: &Being, area: Option<i32>, to: [f32; 3], yaw: Option<f32>) {
        let (c, at) = (self.context(), &self.calls);
        // Sem a área, o jogo põe a pessoa lá e não carrega o lugar.
        let area = (area.or_else(|| coop::area::of(to, &self.friends)))
            .filter(|a| who.is == Is::Player && *a != self.area(who));
        let area = area.and_then(|a| self.areas.name(c, a));
        let [x, y, z] = to;
        let to = Maybe::from(Some(Four([x, y, z, 0.0])));
        let yaw = Maybe::from(yaw.map(turn));
        let (all, id) = ((at.characters)(c), (at.id)(c, who.who));
        (at.warp)(c, all, id, &to, &yaw, area.unwrap_or(std::ptr::null_mut()));
    }

    fn campaign(&self) -> Option<(i32, i32)> {
        let (c, at) = (self.context(), &self.calls);
        let all = some((at.campaign)(c))?;
        Some(((at.chapter)(c, all), (at.difficulty)(c, all)))
    }

    /// A partida, a mesma em todos os saves dela.
    fn campaign_id(&self) -> Option<String> {
        let (c, at) = (self.context(), &self.calls);
        let mut id = Guid::default();
        (at.campaign_guid)(&mut id, c, some((at.campaign)(c))?);
        (id != Guid::default()).then(|| {
            let all = id.0.iter().map(|b| format!("{b:02x}"));
            all.collect()
        })
    }

    fn describe_world(&self, me: &Being) -> WorldState {
        let (c, at) = (self.context(), &self.calls);
        let mut world = WorldState {
            world: self.world(me.who),
            save_id: self.campaign_id().unwrap_or_default(),
            ..WorldState::default()
        };
        let mut set = |name: &str, value| _ = world.extra.insert(name.into(), value);
        let stage = (at.stage)(c, me.who);
        set("stage", string_value(&stage.to_string()));
        if let Some((chapter, difficulty)) = self.campaign() {
            let chapter = self.chapters.get(&chapter);
            set("chapter", string_value(chapter.map_or("", |c| c)));
            set(
                "difficulty",
                string_value(coop::terms::level_name(difficulty)),
            );
        }
        if let Some(screens) = some((at.screens)(c)) {
            set("in_scene", yes((at.in_scene)(c, screens)));
        }
        if self.hosts
            && self.is_playing()
            && let Some(places) = self.veil.as_ref().ok().and_then(|v| v.places())
        {
            let [open, coming] = places.map(|all| {
                let all: Vec<_> = all.iter().map(String::as_str).collect();
                texts(&all)
            });
            set("places", open);
            set("coming", coming);
        }
        world
    }

    fn births(&self) -> Result<&born::Births, Fault> {
        let births = self.calls.births.as_ref();
        births.map_err(|why| unavailable(why.as_str()))
    }

    pub fn stage(&self) -> i32 {
        let all = self.everyone();
        let me = all.iter().find(|b| b.is == Is::Player);
        me.map_or(0, |b| (self.calls.stage)(self.context(), b.who))
    }

    /// O lugar e o giro.
    pub fn place(&self, b: &Being) -> ([f32; 3], [f32; 4]) {
        let (c, at) = (self.context(), &self.calls);
        let [x, y, z, _] = four(at.position, c, b.who);
        ([x, y, z], four(at.rotation, c, b.who))
    }

    /// A vida agora e a inteira.
    pub fn life(&self, b: &Being) -> Option<[i32; 2]> {
        let (c, at) = (self.context(), &self.calls);
        let points = some((at.hit_points)(c, b.who))?;
        let gone = (at.eliminated)(c, b.who);
        let now = if gone { 0 } else { (at.life)(c, points) };
        Some([now, (at.whole_life)(c, points)])
    }

    /// A arma na mão, no nome que o jogo usa (`wp4000`); vazio = nenhuma.
    pub fn weapon(&self, me: &Being) -> String {
        let (c, at) = (self.context(), &self.calls);
        let id = some((at.head)(c, me.who)).map(|head| (at.weapon)(c, head));
        id.filter(|id| *id >= 0)
            .map(|id| format!("wp{id}"))
            .unwrap_or_default()
    }

    /// As balas na arma que está na mão. `None` = não é de fogo.
    pub fn rounds(&self, me: &Being) -> Option<i32> {
        let (c, at) = (self.context(), &self.calls);
        let gun = self.gun(me.who)?;
        ((at.ammo_most)(c, gun) > 0).then(|| (at.ammo)(c, gun))
    }

    /// O jogo está com o controle: uma cena.
    pub fn in_scene(&self) -> bool {
        let (c, at) = (self.context(), &self.calls);
        some((at.screens)(c)).is_some_and(|s| (at.in_scene)(c, s))
    }

    /// Um inimigo: já viu alguém? `None` = ele não diz.
    pub fn aware(&self, b: &Being) -> Option<bool> {
        let head = self.foe(b).ok()?;
        Some((self.calls.awareness)(self.context(), head) >= FOUND)
    }

    /// O inimigo esquece alguém.
    pub fn forget(&self, foe: &Being, target: &Being) {
        let (c, at) = (self.context(), &self.calls);
        let hate = self.foe(foe).ok().and_then(|h| some((at.hate)(c, h)));
        if let (Some(hate), Some(body)) = (hate, some((at.body)(c, target.who))) {
            (at.lose)(c, hate, body);
        }
    }

    /// O inimigo passa a saber de alguém.
    pub fn point_out(&self, foe: &Being, target: &Being) {
        let (c, at) = (self.context(), &self.calls);
        if let (Ok(head), Some(body)) = (self.foe(foe), some((at.body)(c, target.who))) {
            (at.notice)(c, head, body, TOLD);
            // O aviso do jogo só aceita quem ele tem como alvo: um policial tem de entrar direto na lista de quem o inimigo persegue.
            if target.is != Is::Player
                && let Some(hate) = some((at.hate)(c, head))
            {
                (at.chase)(c, hate, body, TOLD);
            }
        }
    }

    /// O inimigo que já persegue alguém passa a perseguir `target`. Falso = ele ainda não persegue ninguém.
    pub fn redirect(&self, foe: &Being, target: &Being) -> bool {
        let (c, at) = (self.context(), &self.calls);
        let hate = self.foe(foe).ok().and_then(|h| some((at.hate)(c, h)));
        let prey = hate.and_then(|h| some((at.prey)(c, h)));
        let Some(prey) = prey else { return false };
        if let Some(body) = some((at.body)(c, target.who)) {
            (at.set_prey)(c, prey, body);
        }
        true
    }

    /// Uma vaca ou outro animal: o jogo o conta entre os inimigos, e ele não ataca ninguém. Notando alguém, ele avisaria os aldeões.
    pub fn is_animal(&self, b: &Being) -> bool {
        let kind = (self.calls.kind)(self.context(), b.who);
        self.kinds.get(&kind).is_some_and(|k| k.starts_with(ANIMAL))
    }

    /// Ele sabe do alvo porque o jogo quis, como num cerco, e não por ter visto ou ouvido.
    pub fn told(&self, foe: &Being) -> bool {
        let (c, at) = (self.context(), &self.calls);
        let hate = self.foe(foe).ok().and_then(|h| some((at.hate)(c, h)));
        let prey = hate.and_then(|h| some((at.prey)(c, h)));
        prey.is_some_and(|p| BY_DESIGN.contains(&(at.source)(c, p)))
    }

    /// O corpo que o jogo escolheu para este inimigo perseguir.
    fn quarry(&self, foe: &Being) -> Option<Object> {
        let (c, at) = (self.context(), &self.calls);
        let hate = some((at.hate)(c, self.foe(foe).ok()?))?;
        some((at.prey_body)(c, some((at.prey)(c, hate))?))
    }

    /// Entre estes, quem o jogo escolheu para este inimigo perseguir.
    pub fn hunted<'a>(&self, foe: &Being, all: &'a [Being]) -> Option<&'a Being> {
        let (c, at, body) = (self.context(), &self.calls, self.quarry(foe)?);
        all.iter().find(|b| some((at.body)(c, b.who)) == Some(body))
    }

    /// Cria alguém pela classe da ficha dele. O jogo ainda vai carregar o corpo.
    pub fn warm(&self, sheet: &str) {
        if let Ok(births) = self.births() {
            births.warm(self.context(), sheet);
        }
    }

    pub fn took(&self) -> [Duration; 3] {
        self.births().map(|b| b.took.get()).unwrap_or_default()
    }

    pub fn create(&self, sheet: &str, to: [f32; 3], yaw: f32) -> Result<u32, Fault> {
        let (c, at) = (self.context(), &self.calls);
        let all = self.everyone();
        let me = one(&all, "")?;
        let stage = (at.stage)(c, me.who);
        let made = (self.births()?).of(c, me.who, sheet, to, &turn(yaw), stage);
        self.read.forget();
        made.ok_or_else(|| unavailable("o jogo não criou ninguém"))
    }

    /// Uma cena da história está com ele?
    pub fn acting(&self, who: &Being) -> bool {
        self.births()
            .is_ok_and(|b| b.acting(self.context(), who.who))
    }

    pub fn dismiss(&self, who: &Being) {
        if let Ok(births) = self.births() {
            births.end(self.context(), who.who);
        }
        self.read.forget();
    }

    /// Uma ordem para um inimigo: a cabeça dele, que decide o que ele faz.
    fn foe(&self, who: &Being) -> Result<Object, Fault> {
        let at = &self.calls;
        if who.is != Is::Foe || !at.enemies.has(who.who) {
            return Err(wrong("só os inimigos recebem ordens"));
        }
        some((at.head)(self.context(), who.who)).ok_or_else(|| unavailable("ele ainda não acordou"))
    }
}

/// Criado na partida: o jogo põe 5 nos três bits de cima do número, e cada computador conta os seus. Os do mapa são iguais em todos.
fn is_made(code: u32) -> bool {
    code >> 29 == 5
}

fn one<'a>(all: &'a [Being], id: &str) -> Result<&'a Being, Fault> {
    let found = all.iter().find(|b| {
        if id.is_empty() {
            b.is == Is::Player
        } else {
            b.id() == id
        }
    });
    found.ok_or_else(|| missing("essa entidade não está por perto"))
}

impl Game for Remake {
    fn beings(&mut self) -> Vec<EntityState> {
        let all = self.everyone();
        let told = all.iter().filter_map(|b| self.state(b)).collect();
        laps::lap("contar quem está");
        told
    }

    fn act(&mut self, command: &Command, _: &[EntityState]) -> Result<Reply, Fault> {
        let all = self.everyone();
        let (c, me) = (self.context(), || one(&all, ""));
        Ok(match command.op.as_ref() {
            Some(Op::GetInventory(_)) => {
                Reply::Done(Some(Payload::Inventory(self.inventory(me()?)?)))
            }
            Some(Op::GetWorld(_)) => Reply::Done(Some(Payload::World(self.describe_world(me()?)))),
            Some(Op::SelectSlot(s)) => {
                let bag = self.bag(me()?.who).ok_or_else(|| unavailable(GONE))?;
                let (arms, _) = self.arms(bag);
                let arm = usize::try_from(s.slot).ok().and_then(|i| arms.get(i));
                let arm = arm.ok_or_else(|| wrong("não há arma nesse lugar"))?;
                let (who, guid) = (me()?, self.calls.guid(c, *arm));
                let head = some((self.calls.head)(c, who.who)).ok_or_else(|| unavailable(GONE))?;
                // A faca tem um lugar só dela; o resto divide o outro.
                let knife = (self.calls.item_kind)(c, *arm) == MELEE;
                let place = if knife { KNIFE } else { MAIN };
                let ready = some((self.calls.in_hand)(c, bag, place));
                if ready.is_none_or(|w| self.calls.guid(c, w) != guid) {
                    (self.calls.equip)(c, bag, &guid);
                }
                (self.calls.draw)(c, head, place);
                self.waits.push(Wait {
                    ask: command.request_id,
                    who: who.id(),
                    goal: Goal::Arm(guid),
                    until: Instant::now() + DRAWS,
                });
                Reply::Later
            }
            Some(Op::SetEntityParameters(p)) => {
                let who = one(&all, &p.entity_id)?;
                let known = |n: &str| {
                    matches!(n, "health" | "ptas" | "ammo")
                        || (n.strip_prefix(GIVE)).is_some_and(|i| self.item(i).is_ok())
                };
                for (name, value) in session::numbers(p, known)? {
                    self.change(who, name, value)?;
                }
                Reply::Done(None)
            }
            Some(Op::Teleport(t)) => {
                let who = one(&all, &t.entity_id)?;
                let to = point(t.position.as_ref())?;
                let yaw = t.rotation.as_ref().filter(|_| !t.keep_rotation);
                let yaw = yaw.map(|r| r.yaw);
                // Para junto de um amigo, só quando o lugar tiver chão. Nos outros, quem pede sabe o que faz.
                let theirs = who.is == Is::Player && coop::area::is_theirs(to, &self.friends);
                let (goal, wait) = if theirs && !self.has(to) {
                    (Goal::Load(to, yaw), LOADS)
                } else {
                    self.warp(who, to, yaw);
                    (Goal::Place(to), ARRIVES)
                };
                self.waits.push(Wait {
                    ask: command.request_id,
                    who: who.id(),
                    goal,
                    until: Instant::now() + wait,
                });
                Reply::Later
            }
            Some(Op::MoveTo(m)) => {
                let head = self.foe(one(&all, &m.npc_id)?)?;
                let [x, y, z] = point(m.position.as_ref())?;
                let nothing = std::ptr::null_mut();
                let to = Four([x, y, z, 0.0]);
                let time = WALK.as_secs_f32();
                (self.calls.walk)(c, head, &to, TIME_OUT, time, nothing, nothing);
                Reply::Done(None)
            }
            Some(Op::SpawnEntity(s)) => {
                let me = me()?;
                let to = point(s.position.as_ref())?;
                let kind = |b: &&Being| {
                    let kind = self.kinds.get(&(self.calls.kind)(c, b.who));
                    b.is == Is::Foe && kind.is_some_and(|k| *k == s.r#type)
                };
                let like = all.iter().find(kind).ok_or_else(|| {
                    unavailable("não há ninguém desse tipo por perto: o jogo não carregou o modelo")
                })?;
                let yaw = s.rotation.as_ref().map_or(0.0, |r| r.yaw);
                let stage = (self.calls.stage)(c, me.who);
                let births = self.births()?;
                let made = births.like(c, like.who, to, &turn(yaw), stage);
                self.read.forget();
                let made = made.ok_or_else(|| unavailable("o jogo não criou ninguém"))?;
                self.waits.push(Wait {
                    ask: command.request_id,
                    who: entity_id(made),
                    goal: Goal::Born(to, yaw),
                    until: Instant::now() + DRAWS,
                });
                Reply::Later
            }
            Some(Op::Despawn(d)) => {
                let who = one(&all, &d.entity_id)?;
                if who.is != Is::Foe {
                    return Err(wrong("só os inimigos podem sumir"));
                }
                if !may_remove() {
                    return Err(unavailable(NOT_YET));
                }
                let births = self.births()?;
                if births.acting(c, who.who) && !may_break() {
                    return Err(unavailable(ACTING));
                }
                self.waits.push(Wait {
                    ask: command.request_id,
                    who: who.id(),
                    goal: Goal::Leaving,
                    until: Instant::now() + DRAWS,
                });
                Reply::Later
            }
            Some(Op::AttackTarget(a)) => {
                let head = self.foe(one(&all, &a.npc_id)?)?;
                let target = one(&all, &a.target_id)?;
                if !matches!(target.is, Is::Player | Is::Partner) {
                    return Err(wrong("os inimigos só atacam quem joga e quem anda junto"));
                }
                let body = some((self.calls.body)(c, target.who));
                let body = body.ok_or_else(|| unavailable("o alvo não está no mundo"))?;
                (self.calls.notice)(c, head, body, TOLD);
                Reply::Done(None)
            }
            Some(Op::Coop(request)) => {
                let Some(mut club) = self.club.take() else {
                    return Err(unavailable(GONE));
                };
                laps::lap("antes do pedido");
                let said = club.answer(self, command, request);
                laps::lap("pedidos da sala");
                self.club = Some(club);
                match said {
                    Some(done) => Reply::Done(done?),
                    None => Reply::Later,
                }
            }
            _ => Reply::Read,
        })
    }

    fn quick(&self) -> bool {
        // O amigo de mentira das provas não abre sala, e tem de ser posto em todo quadro como um de verdade.
        #[cfg(debug_assertions)]
        if coop::mirror::on() || coop::mirror::foes_on() {
            return true;
        }
        self.club.as_ref().is_some_and(Club::is_open)
    }

    fn poses(&mut self, arrived: Vec<CoopPoseFrame>) -> Option<CoopPoseFrame> {
        laps::lap("avisos");
        let poses = self.club.as_mut()?.poses(&arrived);
        laps::lap("poses");
        poses
    }

    fn late(&mut self) -> Vec<(u64, Result<Option<Payload>, Fault>)> {
        let mut done = Vec::new();
        if let Some(mut club) = self.club.take() {
            done = club.step(self);
            self.club = Some(club);
        }
        laps::lap("sala: o fim");
        self.fetch();
        if let Ok(births) = &self.calls.births {
            births.step(self.context());
        }
        if self.waits.is_empty() {
            return done;
        }
        // A sala e os nascimentos podem ter posto ou tirado alguém agora.
        self.read.forget();
        let all = self.everyone();
        let (c, now) = (self.context(), Instant::now());
        let mut left = false;
        for mut wait in std::mem::take(&mut self.waits) {
            let who = all.iter().find(|b| b.id() == wait.who);
            if let (Goal::Leaving, Some(b), Ok(births)) = (&wait.goal, who, &self.calls.births) {
                // Enquanto esperava, uma cena pode ter chamado este.
                if !left && births.acting(c, b.who) && !may_break() {
                    done.push((wait.ask, Err(unavailable(ACTING))));
                    continue;
                }
                if !left {
                    births.end(c, b.who);
                    self.read.forget();
                    wait.goal = Goal::Gone;
                    wait.until = now + DRAWS;
                    left = true;
                }
                self.waits.push(wait);
                continue;
            }
            if let (Goal::Leaving | Goal::Gone, None) = (&wait.goal, who) {
                done.push((wait.ask, Ok(None)));
                continue;
            }
            if let (Goal::Born(to, yaw), Some(b)) = (&wait.goal, who) {
                self.warp(b, *to, Some(*yaw));
                wait.goal = Goal::Settled(*to, Some(*yaw));
                self.waits.push(wait);
                continue;
            }
            if let (Goal::Load(to, yaw), Some(b)) = (&wait.goal, who)
                && self.has(*to)
            {
                self.warp(b, *to, *yaw);
                (wait.goal, wait.until) = (Goal::Place(*to), now + ARRIVES);
                self.waits.push(wait);
                continue;
            }
            let reached = who.is_some_and(|b| match &wait.goal {
                Goal::Load(..) | Goal::Born(..) | Goal::Leaving | Goal::Gone => false,
                // Na altura não: quem chega no ar cai.
                Goal::Place(to) | Goal::Settled(to, _) => {
                    let at = four(self.calls.position, c, b.who);
                    (at[0] - to[0]).hypot(at[2] - to[2]) < 1.0
                }
                Goal::Arm(arm) => (self.held(b.who)).is_some_and(|w| self.calls.guid(c, w) == *arm),
            });
            if let (true, Goal::Settled(to, yaw @ Some(_)), Some(b)) =
                (reached, &mut wait.goal, who)
            {
                self.warp(b, *to, yaw.take());
                self.waits.push(wait);
                continue;
            }
            if reached {
                let born = who.filter(|_| matches!(wait.goal, Goal::Settled(..)));
                let told = born.and_then(|b| self.state(b)).map(Payload::Entity);
                done.push((wait.ask, Ok(told)));
            } else if now >= wait.until || who.is_none() && !matches!(wait.goal, Goal::Born(..)) {
                if let Goal::Load(to, _) = wait.goal {
                    mb_vr_d3d12::notice::say(mb_coop::NOT_THERE);
                    // Se nem onde a pessoa pisa há chão, o defeito é da pergunta, e não do lugar.
                    let here = who.map(|b| self.place(b).0);
                    coop::tell(&format!(
                        "o lugar {to:.1?} não carregou: área {:?}, chão lá {}, chão em {here:.1?} {}",
                        coop::area::of(to, &self.friends),
                        self.has(to),
                        here.is_some_and(|at| self.has(at)),
                    ));
                }
                let why = match wait.goal {
                    Goal::Load(..) => "o lugar não carregou",
                    Goal::Place(_) => "o jogo não levou ninguém até lá",
                    Goal::Arm(_) => "agora não dá para trocar de arma",
                    Goal::Born(..) | Goal::Settled(..) => "o jogo ainda não pôs ninguém lá",
                    Goal::Leaving | Goal::Gone => "o jogo não tirou ninguém da cena",
                };
                done.push((wait.ask, Err(unavailable(why))));
            } else {
                self.waits.push(wait);
            }
        }
        done
    }

    fn news(&mut self, now: &[EntityState]) -> Vec<Event> {
        let mut all = self.club.as_mut().map(Club::news).unwrap_or_default();
        let Some(me) = now.first() else {
            self.place.leave();
            self.chapter = None;
            return all;
        };
        all.extend(self.place.at(me.r#ref.as_ref(), &me.world, ""));
        let chapter = self.campaign().map(|(chapter, _)| chapter);
        let before = std::mem::replace(&mut self.chapter, chapter);
        if let (Some(before), Some(chapter)) = (before, chapter)
            && before != chapter
            && let Some(name) = self.chapters.get(&chapter)
        {
            let data = [
                ("quest", name.as_str()),
                ("state", "started"),
                ("kind", "chapter"),
            ];
            all.push(Event {
                r#type: "quest.updated".into(),
                data: (data.iter())
                    .map(|(k, v)| ((*k).into(), string_value(v)))
                    .collect(),
                ..Event::default()
            });
        }
        all
    }

    fn alone(&mut self) {
        self.waits.clear();
        if let Some(mut club) = self.club.take() {
            club.close(self);
            self.club = Some(club);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_is_read_once_in_each_stage() {
        let one = Being {
            code: 7,
            who: std::ptr::null_mut(),
            is: Is::Player,
        };
        let (read, times) = (Read::default(), std::cell::Cell::new(0));
        let look = || {
            times.set(times.get() + 1);
            vec![one]
        };
        assert_eq!(read.get(look)[0].id(), entity_id(7));
        read.get(look);
        assert_eq!(times.get(), 1);
        // Outra etapa, ou alguém entrou ou saiu no meio dela.
        read.forget();
        read.get(look);
        assert_eq!(times.get(), 2);
    }

    #[test]
    fn a_whole_region_is_one_map() {
        assert_eq!(region(40_510), region(43_300));
        assert_ne!(region(40_510), region(50_100));
        assert_eq!(region(0), "", "no menu não há mapa");
    }

    #[test]
    fn angles_follow_the_other_games() {
        for angle in [0.0, 90.0, -45.0, 170.0] {
            assert!((yaw(turn(angle).0) - angle).abs() < 1e-3, "{angle}");
        }
        // Virado para -x.
        let half = (-90f32).to_radians() / 2.0;
        assert!((yaw([0.0, half.sin(), 0.0, half.cos()]) - 90.0).abs() < 1e-3);
    }

    #[test]
    fn who_swims_outside_every_area_is_where_the_player_is() {
        // Lidos na luta do lago: o chefe e quem joga.
        assert_eq!(region(area_of(-1, || 46_900)), "vila");
        assert_eq!(region(area_of(59_103, || 46_900)), "ilha");
        // Enquanto o lugar carrega, ninguém está em nenhuma.
        assert_eq!(region(area_of(-1, || -1)), "");
    }

    #[test]
    fn the_escape_under_the_island_is_part_of_it() {
        assert_eq!(region(59_103), "ilha");
        assert_eq!(
            (region(69_100), region(55_900)),
            ("ilha".into(), "castelo".into())
        );
    }
}

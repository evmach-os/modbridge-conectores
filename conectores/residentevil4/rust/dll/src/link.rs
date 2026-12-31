//! O jogo para os mods: quem está na cena, a maleta e a campanha, e o que os scripts pedem para mudar.
//!
//! Tudo roda no começo do quadro, na thread do próprio jogo ([`mb_shim::session`]). O jogo conta em milímetros; para os scripts, metros.

mod items;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mb_coop::entity_id;
use mb_loader::filelog::FileLog;
use mb_loader::hooks::InlineHook;
use mb_loader::memory::{Memory, ProcessMemory, module_base};
use mb_shim::link::string_value;
use mb_shim::session::{
    self, Fault, Game, Reply, Session, Whereabouts, Who, capability, int, missing, point, texts,
    unavailable, wrong,
};
use mb_shim::v1::{
    Capability, Command, CoopPoseFrame, EntityRef, EntityState, Event, InventoryItem,
    InventoryState, Rotation, Value, Vec3, WorldState, command::Op, command_result::Payload, value,
};

use crate::coop::{self, Club, GAME};
use crate::game;
use crate::places::{self, body, foe, function, items as bag};
use crate::video::crowd;
use items::ITEMS;

pub const METRE: f32 = 1000.0;
const GIVE: &str = "give:";

/// O salto por onde o jogo chama as tarefas do quadro ([`function::FRAME`]), que a troca de arma também acompanha.
const DOOR: u64 = 0x0000_F14B;

/// No personagem, além de [`body`]: onde ele estava no quadro anterior, a vida e a maior que ele teve.
const WAS: u64 = 0x110;
const LIFE: u64 = 0x324;
const WHOLE_LIFE: u64 = 0x326;
/// O lugar dele na lista da sala ([`state::LIST`]); 0xFF, se foi criado depois.
const ORDER: u64 = 0x3A0;
/// Onde a colisão o viu neste quadro e no anterior: é daí que ela o segura numa parede.
const SOLID: [u64; 2] = [0x2E4, 0x2F0];
/// Em que ele bate, e os sinais do cenário e dos outros personagens.
const BUMPS: u64 = 0x2CE;
const WALLS: u16 = 0x300;
/// Quanto ele fica sem bater em nada ao mudar de lugar: alguns quadros.
const THROUGH: Duration = Duration::from_millis(120);

/// No estado geral, além de [`places::state`].
mod state {
    pub const SCENE: u64 = 0x5024;
    /// O que está parado na sala; tudo ligado = saindo dela.
    pub const STOP: u64 = 0x170;
    pub const CHAPTER: u64 = 0x4F9A;
    pub const MONEY: u64 = 0x4FA8;
    pub const ROOM: u64 = 0x4FAC;
    /// A vida de quem joga e a de quem anda junto, cada uma seguida da maior.
    pub const LIFE: u64 = 0x4FB4;
    pub const OTHER_LIFE: u64 = 0x4FB8;
    /// Os personagens da sala: 256 fichas de 32 bytes.
    pub const LIST: u64 = 0x5410;
    pub const MOST_MONEY: i32 = 99_999_999;
}

/// O tamanho da maleta, na tela dela.
const CASE: u64 = 0x0087_ACD8 + 0x2AA;

/// Funções do jogo, com o começo de cada uma.
mod call {
    /// Põe um item guardado fora da maleta (`thiscall`: maleta, número, quantos).
    pub const GET: (u64, &[u8]) = (0x0030_7A80, &[0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x10, 0x53]);
    /// Tira um item (`thiscall`: maleta, item).
    pub const ERASE: (u64, &[u8]) = (0x0030_8760, &[0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x10, 0x53]);
    /// Põe na maleta onde couber (`cdecl`: número, quantos, o tamanho dela).
    pub const FIT: (u64, &[u8]) = (0x0028_C4D0, &[0x55, 0x8B, 0xEC, 0x83, 0xEC, 0x38, 0xA1]);
    /// O que é um item (`cdecl`: número, onde escrever 6 bytes).
    pub const ABOUT: (u64, &[u8]) = (0x0030_57D0, &[0x55, 0x8B, 0xEC, 0x0F, 0xB7, 0x45, 0x08]);
    /// Quanto cabe numa arma (`cdecl`: número, nível).
    pub const CHARGE: (u64, &[u8]) = (0x0030_6590, &[0x55, 0x8B, 0xEC, 0x8B, 0x15]);
    /// Cria um personagem (`cdecl`: a ficha dele, de 32 bytes).
    pub const CREATE: (u64, &[u8]) = (0x001B_2A60, &[0x55, 0x8B, 0xEC, 0x56, 0x57, 0x8B, 0x7D]);
    /// O que [`CREATE`] devolve quando não há lugar: um ponteiro para o personagem de reserva.
    pub const NOBODY: u64 = 0x0085_70A0;
}

fn capabilities() -> Vec<Capability> {
    let y = ("up_axis", string_value("y"));
    let mut all = vec![
        capability("player.query", std::slice::from_ref(&y)),
        capability("player.inventory", &[]),
        capability("player.equip", &[]),
        capability("player.teleport", &[]),
        capability("npc.query", &[y]),
        capability("world.query", &[]),
        capability("world.spawn", &[]),
        capability("world.despawn", &[]),
        capability(
            "entity.parameters",
            &[(
                "writable",
                texts(&["health", "pesetas", "ammo", "give:<item>"]),
            )],
        ),
        capability("events.entity", &[]),
        capability("events.quest", &[]),
        capability("events.location", &[]),
    ];
    all.extend(coop::capabilities());
    all
}

static TALK: OnceLock<Mutex<(Session, Classic)>> = OnceLock::new();
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static HOOK: OnceLock<InlineHook> = OnceLock::new();

pub fn start(dir: &Path, version: &str, log: &FileLog) -> Result<(), String> {
    for (place, what) in [
        (function::FRAME, "o começo do quadro"),
        (call::GET, "guardar um item"),
        (call::ERASE, "tirar um item"),
        (call::FIT, "pôr na maleta"),
        (call::ABOUT, "o que é um item"),
        (call::CHARGE, "quanto cabe na arma"),
        (call::CREATE, "criar um personagem"),
        (bag::EQUIP, "pôr a arma na mão"),
        (bag::SHOW, "mostrar a arma"),
        (bag::MAY_OPEN, "a maleta"),
    ] {
        known(place, what)?;
    }
    coop::check(log)?;
    let door = module_base() + DOOR;
    let jump = ProcessMemory.array::<5>(door).unwrap_or_default();
    let far = u32::from_le_bytes([jump[1], jump[2], jump[3], jump[4]]);
    let to = (door as u32).wrapping_add(5).wrapping_add(far);
    if jump[0] != 0xE9 || u64::from(to) != module_base() + function::FRAME.0 {
        return Err("a chamada do quadro não é a esperada".into());
    }
    let who = Who {
        game: GAME,
        game_version: version,
        shim_version: env!("CARGO_PKG_VERSION"),
        dir,
    };
    let session = Session::start(&who, capabilities());
    _ = TALK.set(Mutex::new((session, Classic::default())));
    let detour = frame as unsafe extern "thiscall" fn(u32) as usize;
    // SAFETY: o salto conferido acima leva a uma função com a assinatura do desvio; o original é guardado antes da troca.
    unsafe {
        let mut hook = InlineHook::new(door as usize, detour).map_err(|e| e.to_string())?;
        ORIGINAL.store(hook.trampoline(), Release);
        hook.install().map_err(|e| e.to_string())?;
        _ = HOOK.set(hook);
    }
    log.line("mods: ligados");
    Ok(())
}

/// A função está onde a conhecemos?
pub fn known((at, begin): (u64, &[u8]), what: &str) -> Result<(), String> {
    let now = ProcessMemory.block(module_base() + at, begin.len());
    // A troca de arma já pode ter posto o desvio dela no começo do quadro.
    let hooked = |b: &Vec<u8>| at == function::FRAME.0 && b.first() == Some(&0xE9);
    now.filter(|b| b == begin || hooked(b))
        .map(drop)
        .ok_or_else(|| format!("{what}: o código do jogo não é o esperado"))
}

unsafe extern "thiscall" fn frame(this: u32) {
    // Um erro nosso não pode atravessar o jogo.
    let _ = std::panic::catch_unwind(|| {
        let Some(talk) = TALK.get() else { return };
        let mut talk = talk.lock().unwrap_or_else(PoisonError::into_inner);
        let (session, game) = &mut *talk;
        session.frame(game);
    });
    // SAFETY: o original tem esta assinatura.
    unsafe {
        std::mem::transmute::<usize, unsafe extern "thiscall" fn(u32)>(ORIGINAL.load(Acquire))(
            this,
        );
    }
}

#[derive(Default)]
pub struct Classic {
    /// Quem ocupa cada lugar do estoque do jogo, que é reaproveitado: o tipo e o número que demos. Só de quem não veio na lista da sala.
    seats: HashMap<u64, (u8, u32)>,
    /// A sala de `seats`, e quantos de cada tipo já apareceram nela.
    seen: (u16, HashMap<u8, u32>),
    club: Club,
    moving: Vec<Moving>,
    place: Whereabouts,
    chapter: Option<u8>,
}

/// Alguém que está mudando de lugar, ainda sem bater em nada.
struct Moving {
    /// O pedido a responder.
    ask: Option<u64>,
    who: u64,
    to: [f32; 3],
    walls: u16,
    since: Instant,
}

/// Alguém na cena, neste quadro.
pub struct Being {
    pub id: u32,
    pub at: u64,
    pub kind: u8,
    pub player: bool,
    /// Não veio na lista da sala: o jogo o criou depois.
    late: bool,
}

/// O número de quem joga; o de quem está na lista da sala, que é o mesmo em todos os computadores; e o de quem apareceu depois.
const ME: u32 = 1;
const LISTED: u32 = 0x0100_0000;
const LATER: u32 = 0x0200_0000;

#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Friend,
    Foe,
    Neither,
}

/// Quem é cada tipo de personagem. `None` = não é um personagem: porta, barril, veículo.
pub fn who(kind: u8) -> Option<(&'static str, Side)> {
    use Side::*;
    Some(match kind {
        0x03 | 0x05 | 0x0C => ("Ashley", Friend),
        0x04 => ("Luis", Friend),
        0x18 => ("Merchant", Neither),
        0x06..=0x0B | 0x0D | 0x10 | 0x12 | 0x13 | 0x15..=0x17 | 0x42 | 0x44 => ("Ganado", Foe),
        0x11 | 0x14 | 0x19 | 0x1A => ("Zealot", Foe),
        0x1B | 0x1C => ("Garrador", Foe),
        0x1D..=0x20 | 0x43 => ("Soldier", Foe),
        0x21 => ("Dog", Neither),
        0x22 => ("Colmillo", Foe),
        0x23 => ("Crow", Neither),
        0x24 => ("Snake", Foe),
        0x25 => ("Parasite", Foe),
        0x26 => ("Cow", Neither),
        0x27 => ("Bass", Neither),
        0x28 => ("Chicken", Neither),
        0x29 => ("Bat", Neither),
        0x2B => ("El Gigante", Foe),
        0x2C => ("Verdugo", Foe),
        0x2D => ("Novistador", Foe),
        0x2E => ("Spider", Foe),
        0x2F => ("Del Lago", Foe),
        0x31 | 0x3F => ("Saddler", Foe),
        0x32 => ("U-3", Foe),
        0x35 => ("Mendez", Foe),
        0x36 => ("Regenerator", Foe),
        0x38 => ("Salazar", Foe),
        0x39 => ("Krauser", Foe),
        0x3A => ("Robot", Foe),
        0x3C => ("Knight", Foe),
        _ => return None,
    })
}

const GONE: &str = "não há partida aberta";

fn short(at: u64) -> i32 {
    (ProcessMemory.array(at)).map_or(0, |b| i16::from_le_bytes(b).into())
}

fn word(at: u64) -> u16 {
    short(at) as u16
}

fn set_word(at: u64, value: u16) {
    ProcessMemory.write(at, &value.to_le_bytes());
}

fn write_short(at: u64, value: i32) {
    let value = value.clamp(0, i16::MAX.into()) as i16;
    ProcessMemory.write(at, &value.to_le_bytes());
}

/// Uma cena está passando, ou a sala está saindo: o jogo é quem manda no corpo da pessoa.
pub fn busy() -> bool {
    let word = |g: u64, at| ProcessMemory.u32(g + at).unwrap_or_default();
    general().is_some_and(|g| word(g, state::SCENE) & 0x9_0000 != 0 || word(g, state::STOP) == !0)
}

/// O estado geral da partida.
fn general() -> Option<u64> {
    let at = ProcessMemory.u32(module_base() + places::GAME)?;
    (at >= 0x1_0000).then_some(at.into())
}

/// Um item na maleta.
#[derive(Clone, Copy)]
struct Item {
    at: u32,
    id: u16,
    count: u16,
    /// Os níveis da arma e a munição dentro dela.
    levels: u16,
    load: u16,
}

/// O que o jogo diz de um item: o tipo dele e quantos cabem juntos.
fn about(id: u16) -> (u8, i32) {
    let mut out = [0u8; 8];
    let at = (module_base() + call::ABOUT.0) as usize;
    // SAFETY: conferida em `start`; escreve 6 bytes.
    unsafe {
        std::mem::transmute::<usize, unsafe extern "C" fn(u32, *mut u8)>(at)(
            id.into(),
            out.as_mut_ptr(),
        );
    }
    (out[2], u16::from_le_bytes([out[4], out[5]]).into())
}

/// O tipo de item, nas categorias comuns a todos os jogos. O jogo não separa as facas.
fn categories(kind: u8, id: u16) -> &'static [&'static str] {
    match (kind, id) {
        (1, 13 | 56) => &["weapon", "melee"],
        (1, _) => &["weapon", "ranged"],
        (2, _) => &["ammo"],
        (3, _) => &["weapon", "throwable"],
        (6, _) => &["potion"],
        _ => &[],
    }
}

/// Os que ficam na maleta; os outros vão para as telas de tesouros e de chaves.
fn in_case(kind: u8) -> bool {
    matches!(kind, 1 | 2 | 3 | 6 | 9 | 14)
}

impl Item {
    fn room(&self) -> i32 {
        let level = u32::from(self.levels >> 12) + 1;
        let at = (module_base() + call::CHARGE.0) as usize;
        // SAFETY: conferida em `start`.
        let most = unsafe {
            std::mem::transmute::<usize, unsafe extern "C" fn(u32, u32) -> u16>(at)(
                self.id.into(),
                level,
            )
        };
        // Arma que não se recarrega.
        if most == 0x8000 { 1 } else { most.into() }
    }

    fn gun(&self) -> bool {
        about(self.id).0 == 1 && !matches!(self.id, 13 | 56)
    }

    fn describe(&self, slot: usize) -> InventoryItem {
        let (kind, most) = about(self.id);
        let (id, name) = ITEMS.get(usize::from(self.id)).copied().unwrap_or_default();
        let mut said = InventoryItem {
            slot: slot as i32,
            id: id.into(),
            name: name.into(),
            count: self.count.into(),
            max_count: most,
            kinds: (categories(kind, self.id).iter())
                .map(|k| (*k).into())
                .collect(),
            ..InventoryItem::default()
        };
        if self.gun() {
            said.extra.insert("ammo".into(), int(self.load >> 3));
            said.extra.insert("max_ammo".into(), int(self.room()));
        }
        said
    }
}

fn the_bag() -> u64 {
    module_base() + bag::BAG
}

/// O que é de quem se controla.
fn carried() -> Vec<Item> {
    let word = |at| ProcessMemory.u32(the_bag() + at).unwrap_or_default();
    let (first, count) = (word(bag::FIRST), word(bag::COUNT).min(1024));
    let who = ProcessMemory.u8(the_bag() + bag::WHO);
    let one = |i| {
        let at = first + i * bag::SIZE;
        let b = ProcessMemory.array::<14>(u64::from(at))?;
        let two = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        let mine = b[4] & 1 != 0 && Some(b[5]) == who;
        mine.then_some(Item {
            at,
            id: two(0),
            count: two(2),
            levels: two(6),
            load: two(8),
        })
    };
    (0..count).filter_map(one).collect()
}

/// O que está na mão, se for algo da maleta.
fn held() -> Option<u32> {
    let at = ProcessMemory.u32(the_bag() + bag::EQUIPPED)?;
    (at >= 0x1_0000).then_some(at)
}

/// As armas e granadas, na ordem da maleta: é a barra que [`Op::SelectSlot`] escolhe.
fn arms() -> (Vec<Item>, Vec<Item>) {
    carried()
        .into_iter()
        .partition(|i| matches!(about(i.id).0, 1 | 3))
}

fn equip(player: u64, item: &Item) -> Result<(), Fault> {
    let base = module_base();
    // SAFETY: conferidas em `start`; são as que o jogo usa para a mesma coisa, na thread dele.
    unsafe {
        let open: unsafe extern "thiscall" fn(u32) -> bool =
            std::mem::transmute((base + bag::MAY_OPEN.0) as usize);
        let equip: unsafe extern "thiscall" fn(u32, u32) -> bool =
            std::mem::transmute((base + bag::EQUIP.0) as usize);
        let show: unsafe extern "C" fn() = std::mem::transmute((base + bag::SHOW.0) as usize);
        // Num salto, numa escada ou numa cena, a maleta não abre, e a arma também não troca.
        if !open(player as u32) || !equip(the_bag() as u32, item.at) {
            return Err(unavailable("agora não dá para trocar de arma"));
        }
        show();
    }
    Ok(())
}

/// Põe na maleta. Negativo tira.
fn give(id: u16, count: i32) -> Result<(), Fault> {
    let base = module_base();
    if count < 0 {
        let mut left = -count;
        let same: Vec<Item> = carried().into_iter().filter(|i| i.id == id).collect();
        if same.iter().map(|i| i32::from(i.count)).sum::<i32>() < left {
            return Err(unavailable("não há tantos na maleta"));
        }
        for item in same {
            let taken = left.min(item.count.into());
            left -= taken;
            if taken < item.count.into() {
                let rest = item.count - taken as u16;
                ProcessMemory.write(u64::from(item.at) + 2, &rest.to_le_bytes());
            } else if taken > 0 {
                let at = (base + call::ERASE.0) as usize;
                // SAFETY: conferida em `start`; o item acabou de ser lido da maleta.
                unsafe {
                    std::mem::transmute::<usize, unsafe extern "thiscall" fn(u32, u32)>(at)(
                        the_bag() as u32,
                        item.at,
                    );
                }
            }
        }
        return Ok(());
    }
    let (kind, most) = about(id);
    // O jogo põe um monte por vez.
    let whole = if in_case(kind) {
        most.max(1)
    } else {
        i16::MAX.into()
    };
    let mut left = count;
    while left > 0 {
        let some = left.min(whole);
        if !add(id, kind, some as u32) {
            let put = count - left;
            return Err(unavailable(format!("só couberam {put} na maleta")));
        }
        left -= some;
    }
    Ok(())
}

/// Um monte de itens iguais. Falso = não coube.
fn add(id: u16, kind: u8, count: u32) -> bool {
    let base = module_base();
    // SAFETY: conferidas em `start`; são as que o jogo usa para guardar o que a pessoa pega.
    unsafe {
        if in_case(kind) {
            let size = ProcessMemory.u8(base + CASE).unwrap_or(0);
            let at = (base + call::FIT.0) as usize;
            std::mem::transmute::<usize, unsafe extern "C" fn(u32, u32, u32) -> bool>(at)(
                id.into(),
                count,
                size.into(),
            )
        } else {
            let at = (base + call::GET.0) as usize;
            std::mem::transmute::<usize, unsafe extern "thiscall" fn(u32, u32, u32) -> bool>(at)(
                the_bag() as u32,
                id.into(),
                count,
            )
        }
    }
}

/// O número de um item, pelo nome.
fn item(name: &str) -> Result<u16, Fault> {
    let found = ITEMS.iter().position(|(id, _)| *id == name);
    found
        .map(|i| i as u16)
        .ok_or_else(|| missing(format!("{name}: o jogo não tem este item")))
}

/// Como o jogo escreve um tipo de personagem para os scripts, e de volta.
fn written(kind: u8) -> String {
    format!("em{kind:02x}")
}

pub fn read_kind(text: &str) -> Option<u8> {
    let kind = u8::from_str_radix(text.strip_prefix("em")?, 16).ok()?;
    who(kind).map(|_| kind)
}

/// Põe alguém num lugar, sem a colisão achar que ele atravessou uma parede.
pub fn put(who: u64, to: [f32; 3], yaw: Option<f32>) -> Option<()> {
    let from = game::three(who + body::POSITION)?;
    for solid in SOLID {
        let [x, y, z] = game::three(who + solid)?;
        let moved = [
            x - from[0] + to[0],
            y - from[1] + to[1],
            z - from[2] + to[2],
        ];
        game::write(who + solid, &moved);
    }
    if let Some(yaw) = yaw {
        game::write(who + body::YAW, &[-yaw.to_radians()]);
    }
    (game::write(who + WAS, &to) && game::write(who + body::POSITION, &to)).then_some(())
}

/// O próprio jogo desmonta, no fim do quadro, quem tem este sinal.
pub fn leave(at: u64) {
    let flags = ProcessMemory.u32(at + foe::FLAGS).unwrap_or_default();
    game::number(at + foe::FLAGS, flags | 0x400);
}

fn vector(at: [f32; 3]) -> Vec3 {
    let [x, y, z] = at.map(|v| f64::from(v / METRE));
    Vec3 { x, y, z }
}

impl Classic {
    pub fn everyone(&mut self) -> Vec<Being> {
        let Some(me) = game::player().filter(|_| general().is_some()) else {
            self.seats.clear();
            return Vec::new();
        };
        // Sem vida e sem lugar: é a tela de título, com o personagem de antes ainda na memória.
        let me_life = general().map_or(0, |g| short(g + state::LIFE + 2));
        if me_life <= 0 {
            self.seats.clear();
            return Vec::new();
        }
        let kind = ProcessMemory.u8(me + foe::KIND).unwrap_or_default();
        let mut all = vec![Being {
            id: ME,
            at: me,
            kind,
            player: true,
            late: false,
        }];
        let room = general().map_or(0, |g| short(g + state::ROOM) as u16);
        if self.seen.0 != room {
            self.seen = (room, HashMap::new());
            self.seats.clear();
        }
        let mut seats = HashMap::new();
        for at in crowd::pool().filter(|at| *at != me) {
            let flags = ProcessMemory.u32(at + foe::FLAGS).unwrap_or_default();
            let kind = ProcessMemory.u8(at + foe::KIND).unwrap_or_default();
            if flags & foe::ALIVE == 0 || who(kind).is_none() {
                continue;
            }
            let order = ProcessMemory.u8(at + ORDER).unwrap_or(0xFF);
            let late = order == 0xFF;
            let id = if late {
                let same = self.seats.get(&at).filter(|(k, _)| *k == kind);
                let id = same.map_or_else(
                    || {
                        let count = self.seen.1.entry(kind).or_default();
                        *count += 1;
                        LATER | u32::from(kind) << 16 | *count & 0xFFFF
                    },
                    |(_, id)| *id,
                );
                seats.insert(at, (kind, id));
                id
            } else {
                LISTED | u32::from(room) << 8 | u32::from(order)
            };
            all.push(Being {
                id,
                at,
                kind,
                player: false,
                late,
            });
        }
        self.seats = seats;
        all
    }

    pub fn room() -> String {
        let room = general().map(|g| short(g + state::ROOM) as u16);
        room.map_or_else(String::new, |r| format!("r{r:03x}"))
    }

    /// Onde fica a vida de alguém; a maior vem logo depois.
    fn life_at(b: &Being) -> Option<u64> {
        let general = general()?;
        let friend = who(b.kind).is_some_and(|(_, s)| s == Side::Friend);
        Some(match b.player {
            true => general + state::LIFE,
            false if friend => general + state::OTHER_LIFE,
            false => b.at + LIFE,
        })
    }

    /// A vida e a maior.
    pub fn life(b: &Being) -> Option<[i32; 2]> {
        let at = Self::life_at(b)?;
        let (life, most) = (short(at).max(0), short(at + 2));
        Some([life, most.max(life)])
    }

    /// Sem um golpe, o jogo não mata ninguém: sobra um ponto.
    pub fn live(b: &Being, life: i32) -> Result<(), Fault> {
        let at = Self::life_at(b).ok_or_else(|| unavailable(GONE))?;
        if short(at) <= 0 {
            return Err(unavailable("já está morto"));
        }
        write_short(at, life.clamp(1, short(at + 2).max(1)));
        Ok(())
    }

    /// O nome do que está na mão.
    pub fn hand() -> String {
        let hand = held().and_then(|at| carried().into_iter().find(|i| i.at == at));
        let item = hand.and_then(|i| ITEMS.get(usize::from(i.id)));
        item.map_or_else(String::new, |(id, _)| (*id).into())
    }

    fn state(b: &Being) -> Option<EntityState> {
        let general = general()?;
        let place = game::three(b.at + body::POSITION)?;
        let [yaw] = game::floats::<1>(b.at + body::YAW)?;
        let (name, side) = who(b.kind).unwrap_or(("", Side::Neither));
        let [life, most] = Self::life(b)?;
        let tags: &[&str] = match (b.player, side) {
            (true, _) => &["player", "local"],
            (_, Side::Friend) => &["npc", "friendly"],
            (_, Side::Foe) => &["npc", "hostile"],
            (_, Side::Neither) => &["npc"],
        };
        let mut said = EntityState {
            r#ref: Some(EntityRef {
                id: entity_id(b.id),
                ..EntityRef::default()
            }),
            r#type: if b.player {
                "player".into()
            } else {
                written(b.kind)
            },
            name: if b.player { "Leon" } else { name }.into(),
            position: Some(vector(place)),
            rotation: Some(Rotation {
                yaw: -yaw.to_degrees(),
                ..Rotation::default()
            }),
            health: life.into(),
            max_health: most.into(),
            alive: life > 0,
            tags: tags.iter().map(|t| (*t).into()).collect(),
            world: Self::room(),
            ..EntityState::default()
        };
        let mut set = |name: &str, value| _ = said.parameters.insert(name.into(), value);
        set("health", int(life));
        if b.player {
            let money = ProcessMemory.u32(general + state::MONEY).unwrap_or(0);
            set("pesetas", int(money));
            if let Some(gun) = Self::gun() {
                set("ammo", int(gun.load >> 3));
            }
        }
        if b.late {
            let record = string_value(&written(b.kind));
            said.extra.insert("record".into(), record);
            let yes = Value {
                kind: Some(value::Kind::BoolValue(true)),
            };
            said.extra.insert("dynamic".into(), yes);
        }
        Some(said)
    }

    /// A arma de fogo na mão.
    fn gun() -> Option<Item> {
        let at = held()?;
        carried().into_iter().find(|i| i.at == at && i.gun())
    }

    fn inventory() -> InventoryState {
        let (arms, rest) = arms();
        let hand = held();
        let mut all = InventoryState {
            player: Some(EntityRef {
                id: entity_id(ME),
                ..EntityRef::default()
            }),
            selected_slot: (arms.iter().position(|i| Some(i.at) == hand)).map_or(-1, |i| i as i32),
            ..InventoryState::default()
        };
        all.hotbar = (arms.iter().enumerate())
            .map(|(i, item)| item.describe(i))
            .collect();
        let held = usize::try_from(all.selected_slot).ok();
        all.main_hand = held.and_then(|i| all.hotbar.get(i).cloned());
        all.backpack = (rest.iter().zip(arms.len()..))
            .map(|(item, i)| item.describe(i))
            .collect();
        all
    }

    fn change(who: &Being, name: &str, value: f64) -> Result<(), Fault> {
        let general = general().ok_or_else(|| unavailable(GONE))?;
        let value = value.round().clamp(-1e9, 1e9) as i32;
        if name != "health" && !who.player {
            return Err(wrong(format!("{name}: só de quem joga")));
        }
        match name {
            "health" => Self::live(who, value)?,
            "pesetas" => {
                let value = value.clamp(0, state::MOST_MONEY);
                ProcessMemory.write(general + state::MONEY, &value.to_le_bytes());
            }
            "ammo" => {
                let gun = Self::gun();
                let gun = gun.ok_or_else(|| unavailable("não há arma de fogo na mão"))?;
                let load = (value.clamp(0, gun.room()) as u16) << 3 | gun.load & 7;
                ProcessMemory.write(u64::from(gun.at) + 8, &load.to_le_bytes());
            }
            _ => {
                if value == 0 {
                    return Err(wrong(format!("{name}: diga quantos")));
                }
                give(item(name.trim_start_matches(GIVE))?, value)?;
            }
        }
        Ok(())
    }

    fn describe_world() -> Option<WorldState> {
        let general = general()?;
        let mut world = WorldState {
            world: Self::room(),
            ..WorldState::default()
        };
        let mut set = |name: &str, value| _ = world.extra.insert(name.into(), value);
        set("chapter", int(ProcessMemory.u8(general + state::CHAPTER)?));
        let hard = ProcessMemory.u32(general + places::state::HARDNESS)?;
        set("adaptive_difficulty", int(hard));
        Some(world)
    }

    /// Só tipos que a sala já carregou: os outros não têm modelo. Copia o jeito de alguém igual que esteja nela.
    pub fn create(&mut self, kind: u8, to: [f32; 3], yaw: f32) -> Result<u32, Fault> {
        let like = (self.everyone().into_iter()).find(|b| !b.player && b.kind == kind);
        let like = like.ok_or_else(|| {
            unavailable("esta sala não tem ninguém desse tipo: o jogo não carregou o modelo")
        })?;
        let centi = to.map(|v| (v * 100.0).round());
        if centi.iter().any(|v| v.abs() > f32::from(i16::MAX)) {
            return Err(wrong("longe demais"));
        }
        let byte = |at| ProcessMemory.u8(like.at + at).unwrap_or_default();
        // A ficha com que o jogo criou o outro, se ele veio da lista da sala; senão, o que ele tem agora.
        let place = Some(byte(ORDER)).filter(|i| *i != 0xFF);
        let listed = general()
            .zip(place)
            .and_then(|(g, i)| ProcessMemory.array::<0x20>(g + state::LIST + 0x20 * u64::from(i)));
        let mut sheet = listed.filter(|s| s[1] == kind).unwrap_or_else(|| {
            let mut sheet = [0u8; 0x20];
            sheet[2] = byte(0x101);
            sheet[3] = byte(0x395);
            let flags = ProcessMemory.u32(like.at + 0x3D0).unwrap_or_default();
            sheet[4..8].copy_from_slice(&flags.to_le_bytes());
            let life = short(like.at + WHOLE_LIFE).max(1) as i16;
            sheet[8..10].copy_from_slice(&life.to_le_bytes());
            sheet[0xB] = byte(0x3D8);
            sheet
        });
        sheet[0] = 3;
        sheet[1] = kind;
        for (i, v) in centi.iter().enumerate() {
            sheet[0xC + i * 2..][..2].copy_from_slice(&(*v as i16).to_le_bytes());
        }
        let turn = (-yaw.to_radians()).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
        // Uma volta são 32768.
        let turn = (turn * 32767.0) as i16;
        sheet[0x14..0x16].copy_from_slice(&turn.to_le_bytes());
        let at = (module_base() + call::CREATE.0) as usize;
        // SAFETY: conferida em `start`; a ficha tem o tamanho e o formato que ela lê, e a sala já tem o modelo deste tipo.
        let made = unsafe {
            std::mem::transmute::<usize, unsafe extern "C" fn(*mut u8) -> u32>(at)(
                sheet.as_mut_ptr(),
            )
        };
        let nobody = ProcessMemory.u32(module_base() + call::NOBODY);
        if made == 0 || Some(made) == nobody {
            return Err(unavailable("não cabe mais ninguém nesta sala"));
        }
        // O começo de alguns tipos zera o giro.
        game::write(u64::from(made) + body::YAW, &[-yaw.to_radians()]);
        let all = self.everyone();
        let new = all.into_iter().find(|b| b.at == u64::from(made));
        new.map(|b| b.id)
            .ok_or_else(|| unavailable("o jogo não pôs o personagem na sala"))
    }
}

impl Classic {
    /// Quem já chegou volta a bater nas coisas.
    fn landed(&mut self, after: Duration) -> Vec<(u64, Result<Option<Payload>, Fault>)> {
        let ready = |m: &mut Moving| m.since.elapsed() >= after;
        let ready: Vec<_> = self.moving.extract_if(.., ready).collect();
        let answer = |m: Moving| -> Option<(u64, Result<Option<Payload>, Fault>)> {
            let kind = ProcessMemory.u8(m.who + foe::KIND).unwrap_or_default();
            let at = game::three(m.who + body::POSITION).filter(|_| m.who != 0 && kind < 0x50);
            if at.is_some() {
                set_word(m.who + BUMPS, word(m.who + BUMPS) | m.walls);
            }
            // Um obstáculo no lugar pedido o empurra um pouco.
            let near = at.is_some_and(|at| (at[0] - m.to[0]).hypot(at[2] - m.to[2]) < 2.0 * METRE);
            let done = near.then_some(None);
            let done = done.ok_or_else(|| unavailable("o jogo não levou ninguém até lá"));
            Some((m.ask?, done))
        };
        ready.into_iter().filter_map(answer).collect()
    }

    /// Leva alguém para um lugar, em unidades do jogo. Por alguns quadros ele não bate em nada: uma parede no caminho o seguraria.
    pub fn carry(&mut self, who: u64, to: [f32; 3], yaw: Option<f32>, ask: Option<u64>) -> bool {
        if put(who, to, yaw).is_none() {
            return false;
        }
        let bumps = word(who + BUMPS);
        let before = self.moving.iter().find(|m| m.who == who);
        let walls = before.map_or(bumps & WALLS, |m| m.walls);
        set_word(who + BUMPS, bumps & !WALLS);
        self.moving.push(Moving {
            ask,
            who,
            to,
            walls,
            since: Instant::now(),
        });
        true
    }
}

fn one<'a>(all: &'a [Being], id: &str) -> Result<&'a Being, Fault> {
    all.iter()
        .find(|b| entity_id(b.id) == id || id.is_empty() && b.player)
        .ok_or_else(|| missing("essa entidade não está por perto"))
}

impl Game for Classic {
    fn beings(&mut self) -> Vec<EntityState> {
        let all = self.everyone();
        all.iter().filter_map(Self::state).collect()
    }

    fn act(&mut self, command: &Command, _: &[EntityState]) -> Result<Reply, Fault> {
        let all = self.everyone();
        let me = || one(&all, "").map_err(|_| unavailable(GONE));
        Ok(match command.op.as_ref() {
            Some(Op::GetInventory(_)) => {
                me()?;
                Reply::Done(Some(Payload::Inventory(Self::inventory())))
            }
            Some(Op::GetWorld(_)) => {
                me()?;
                let world = Self::describe_world().ok_or_else(|| unavailable(GONE))?;
                Reply::Done(Some(Payload::World(world)))
            }
            Some(Op::SelectSlot(s)) => {
                let me = me()?;
                let (arms, _) = arms();
                let arm = usize::try_from(s.slot).ok().and_then(|i| arms.get(i));
                let arm = arm.ok_or_else(|| wrong("não há arma nesse lugar"))?;
                equip(me.at, arm)?;
                Reply::Done(None)
            }
            Some(Op::SetEntityParameters(p)) => {
                let who = one(&all, &p.entity_id)?;
                let known = |n: &str| {
                    matches!(n, "health" | "pesetas" | "ammo")
                        || n.strip_prefix(GIVE).is_some_and(|i| item(i).is_ok())
                };
                for (name, value) in session::numbers(p, known)? {
                    Self::change(who, name, value)?;
                }
                Reply::Done(None)
            }
            Some(Op::Teleport(t)) => {
                let who = one(&all, &t.entity_id)?;
                let to = point(t.position.as_ref())?.map(|v| v * METRE);
                let turn = t.rotation.as_ref().filter(|_| !t.keep_rotation);
                if !t.world.is_empty() && t.world != Self::room() {
                    let why = "é em outra área: chegue até ela pela porta do jogo";
                    return Err(unavailable(why));
                }
                let ask = Some(command.request_id);
                if !self.carry(who.at, to, turn.map(|r| r.yaw), ask) {
                    return Err(unavailable("o jogo não aceitou a mudança"));
                }
                Reply::Later
            }
            Some(Op::SpawnEntity(s)) => {
                me()?;
                let kind = read_kind(&s.r#type);
                let kind = kind.ok_or_else(|| wrong("o tipo é como em15: veja npc.query"))?;
                let yaw = s.rotation.as_ref().map_or(0.0, |r| r.yaw);
                let id = self.create(kind, point(s.position.as_ref())?, yaw)?;
                let all = self.everyone();
                let made = one(&all, &entity_id(id))?;
                Reply::Done(Self::state(made).map(Payload::Entity))
            }
            Some(Op::Despawn(d)) => {
                let who = one(&all, &d.entity_id)?;
                if who.player || self::who(who.kind).is_some_and(|(_, s)| s != Side::Foe) {
                    return Err(wrong("só os inimigos podem sumir"));
                }
                leave(who.at);
                Reply::Done(None)
            }
            Some(Op::Coop(request)) => {
                let mut club = std::mem::take(&mut self.club);
                let said = club.answer(self, command, request);
                self.club = club;
                match said {
                    Some(done) => Reply::Done(done?),
                    None => Reply::Later,
                }
            }
            _ => Reply::Read,
        })
    }

    fn late(&mut self) -> Vec<(u64, Result<Option<Payload>, Fault>)> {
        let mut club = std::mem::take(&mut self.club);
        let mut late = club.step(self);
        self.club = club;
        late.extend(self.landed(THROUGH));
        late
    }

    fn quick(&self) -> bool {
        self.club.is_open()
    }

    fn poses(&mut self, arrived: Vec<CoopPoseFrame>) -> Option<CoopPoseFrame> {
        self.club.poses(&arrived)
    }

    fn alone(&mut self) {
        let mut club = std::mem::take(&mut self.club);
        club.close(self);
        self.club = club;
        self.landed(Duration::ZERO);
    }

    fn news(&mut self, now: &[EntityState]) -> Vec<Event> {
        let mut all = self.club.news();
        let Some(me) = now.first() else {
            self.place.leave();
            self.chapter = None;
            return all;
        };
        all.extend(self.place.at(me.r#ref.as_ref(), &me.world, ""));
        let chapter = general().and_then(|g| ProcessMemory.u8(g + state::CHAPTER));
        let before = std::mem::replace(&mut self.chapter, chapter);
        if let (Some(before), Some(chapter)) = (before, chapter)
            && before != chapter
        {
            let chapter = chapter.to_string();
            let data = [
                ("quest", chapter.as_str()),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_go_and_come_back() {
        assert_eq!(read_kind(&written(0x15)), Some(0x15));
        // Uma porta não é um personagem.
        assert_eq!(read_kind("em51"), None);
        assert_eq!(read_kind("ganado"), None);
    }

    #[test]
    fn every_item_has_its_own_name() {
        let names: std::collections::HashSet<_> = ITEMS.iter().map(|(id, _)| id).collect();
        assert_eq!(names.len(), ITEMS.len());
        assert_eq!(item("first_aid_spray"), Ok(5));
        assert_eq!(
            item("nada").unwrap_err().0,
            mb_shim::v1::ResultCode::NotFound
        );
    }
}

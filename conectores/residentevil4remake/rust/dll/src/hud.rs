//! O HUD na mão: vida, munição, faca e troca de arma, com os números do jogo. Quem desenha e põe na mão é o `mb_vr_d3d12::wrist`.
//! Em VR some da imagem só o que ele substitui. Os avisos de portas, itens e botões continuam onde o jogo os põe.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_loader::filelog::FileLog;
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{self, some};
use mb_vr_d3d12::Log;
use mb_vr_d3d12::stereo::Overlay;
use mb_vr_d3d12::wrist::{Layout, Look, SLOTS, STATUS, Slate, Slot, Status};
use mb_vr_hands::pad::button;

use crate::bag;
use crate::pad;
use crate::places;
use crate::player::Player;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type GetOf = extern "system-unwind" fn(Object, Object, i32) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type IsOf = extern "system-unwind" fn(Object, Object, i32) -> bool;
type IsOpen = extern "system-unwind" fn(Object, Object, i32, i32) -> bool;
type SetIs = extern "system-unwind" fn(Object, Object, bool);
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type NumberOf = extern "system-unwind" fn(Object, Object, i32) -> i32;
type Real = extern "system-unwind" fn(Object, Object) -> f32;
type Shortcut = extern "system-unwind" fn(Object, Object, i32, i32, i32) -> Object;
/// O jogo escreve a resposta no primeiro.
type NameOf = extern "system-unwind" fn(*mut Guid, Object, Object, i32);
/// Um `via.GameObjectRef` é um valor de 16 bytes: vem como o nome, e quem o lê recebe onde ele está.
type RefOf = extern "system-unwind" fn(*mut Guid, Object, Object);
type TextOf = extern "system-unwind" fn(Object, *const Guid) -> Object;

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq)]
struct Guid([u8; 16]);

/// `chainsaw.GuiType`: colete, munição, cruz do meio, dicas de botão, vida e faca. O laser da arma faz as vezes da cruz; as dicas falam do
/// controle comum e boiam na frente da mão. As armas do direcional ficam: só aparecem quando a pessoa o aperta, e mostram o que ele faz.
const REPLACED: [i32; 6] = [25, 77, 80, 92, 93, 103];
/// Vida, munição e faca são desenhadas numa folha, e esta tela mostra a folha. Escondidas, elas deixariam ali o último desenho.
const SHARED: i32 = 104;
/// As outras que usam a mesma folha: ações, veículos e quem acompanha a pessoa. Com uma delas aberta, a folha aparece.
const SHARING: [i32; 7] = [94, 95, 96, 100, 118, 121, 122];
/// `chainsaw.EquipType`.
const MAIN: i32 = 0;
/// `chainsaw.RenderOutputType.Player_01`.
const PLAYER: i32 = 0;
const KNIFE: i32 = 1;
/// De quantos em quantos quadros ler os números.
const EVERY: u32 = 6;

/// Onde o jogo guarda a arma de cada lugar do mostrador: `chainsaw.ShortcutType` e `chainsaw.ShortcutDirection`. Primeiro os quatro
/// lados do direcional, e depois os quatro de fora.
const PLACES: [[i32; 2]; SLOTS] = [
    [0, 0],
    [0, 3],
    [0, 2],
    [0, 1],
    [0, 5],
    [0, 8],
    [0, 7],
    [0, 6],
];
const SLOT_NAMES: [&str; SLOTS] = [
    "slot.0", "slot.1", "slot.2", "slot.3", "slot.4", "slot.5", "slot.6", "slot.7",
];

static SLATE: Slate = Slate::new();
static SHOWN: AtomicBool = AtomicBool::new(false);
static TAPPED: Mutex<VecDeque<usize>> = Mutex::new(VecDeque::new());
static LAYOUT: Layout = Layout {
    patches: &STATUS,
    look: Look::Hologram,
    tapped,
    strip: None,
    hidden: || None,
};

/// Na thread de VR: a troca é feita pelo jogo, no quadro seguinte.
fn tapped(what: &'static str) {
    match what {
        "button.0" => pad::press(button::Y),
        "button.1" => pad::press(button::BACK),
        _ => {
            if let Some(i) = SLOT_NAMES.iter().position(|name| *name == what) {
                let mut all = TAPPED.lock().unwrap_or_else(PoisonError::into_inner);
                all.push_back(i);
            }
        }
    }
}

pub fn start(log: &FileLog) {
    let to = log.clone();
    let say = Log::new(move |line| to.line(line));
    if let Err(e) = SLATE.start(say) {
        log.line(format!("HUD: não criei a thread: {e}"));
    }
}

/// A camada desta imagem. Dentro do `Present`.
pub fn overlay() -> Option<Overlay> {
    SHOWN
        .load(Relaxed)
        .then(|| SLATE.overlay(&LAYOUT))
        .flatten()
}

pub struct Hud {
    head_updater: Get,
    equipment: Get,
    inventory: Get,
    armored: Is,
    armor: Real,
    in_hand: Get,
    equipped: GetOf,
    shortcut: Shortcut,
    count_of: NumberOf,
    item: Number,
    durability: Real,
    loaded: Number,
    ammo: Number,
    ammo_max: Number,
    shortcut_item: Number,
    shortcut_count: Number,
    is_grenade: Is,
    health: Get,
    health_part: Real,
    items: GetStatic,
    messages: Get,
    name_of: NameOf,
    text_of: TextOf,
    screens: GetStatic,
    is_open: IsOpen,
    /// Onde o jogo guarda quem cuida de cada tela, contado do começo do objeto.
    table: u64,
    /// Onde cada um deles guarda as que já fez.
    made: u64,
    object: RefOf,
    target: TextOf,
    drawn: Is,
    set_drawn: SetIs,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    age: u32,
    /// Há telas do jogo escondidas por nós.
    hidden: bool,
    names: HashMap<i32, String>,
    lookup: Option<(IsOf, GetOf)>,
}

impl Hud {
    pub fn find(types: &Db) -> Result<Self, String> {
        macro_rules! function {
            ($of:expr, $name:literal, [$($param:literal),*], $kind:ty) => {{
                let at = types.address($of, $name, &[$($param),*])? as usize;
                // SAFETY: o banco diz que ali está esta função; a assinatura é a do motor para ela.
                unsafe { std::mem::transmute::<usize, $kind>(at) }
            }};
        }
        const EQUIP: &str = "chainsaw.PlayerEquipment";
        const CASE: &str = "chainsaw.CsInventoryController";
        const WEAPON: &str = "chainsaw.WeaponItem";
        const SHORTCUT: &str = "chainsaw.InventoryShortcutInfo";
        const SCREENS: &str = "chainsaw.GuiManager";
        const SCREEN: &str = "chainsaw.GuiControllerBehavior";
        const MADE: &str = "chainsaw.GuiControllerBehavior.PoolObjectInfo";
        let field = |of: &str, name: &str| -> Result<u64, String> {
            let t = types.find(of).ok_or_else(|| format!("não achei {of}"))?;
            let start = types
                .fields_at(t)
                .ok_or_else(|| format!("{of}: não sei onde começa"))?;
            Ok(start + u64::from(types.field(of, name)?.offset))
        };
        Ok(Self {
            head_updater: function!("chainsaw.CharacterContext", "get_HeadUpdater", [], Get),
            equipment: function!("chainsaw.PlayerHeadUpdater", "get_Equipment", [], Get),
            inventory: function!(EQUIP, "get_InventoryController", [], Get),
            armored: function!(EQUIP, "existsArmor", [], Is),
            armor: function!(EQUIP, "getArmorDurabilityProportion", [], Real),
            in_hand: function!(EQUIP, "getEquipWeaponItem", [], Get),
            equipped: function!(CASE, "getEquippedWeapon", ["chainsaw.EquipType"], GetOf),
            shortcut: function!(
                CASE,
                "getShortcutInfo",
                [
                    "chainsaw.EquipType",
                    "chainsaw.ShortcutType",
                    "chainsaw.ShortcutDirection"
                ],
                Shortcut
            ),
            count_of: function!(CASE, "getItemCountSum", ["chainsaw.ItemID"], NumberOf),
            item: function!("chainsaw.Item", "get_ItemId", [], Number),
            durability: function!("chainsaw.Item", "get_CurrentDurabilityProportion", [], Real),
            loaded: function!(WEAPON, "get_CurrentDispAmmoCount", [], Number),
            ammo: function!(WEAPON, "get_CurrentAmmo", [], Number),
            ammo_max: function!(WEAPON, "get_CurrentAmmoMax", [], Number),
            shortcut_item: function!(SHORTCUT, "get_ItemId", [], Number),
            shortcut_count: function!(SHORTCUT, "get_ItemCount", [], Number),
            is_grenade: function!(SHORTCUT, "get_IsGrenade", [], Is),
            health: function!("chainsaw.CharacterContext", "get_HitPoint", [], Get),
            health_part: function!("chainsaw.HitPoint", "get_HitPointRatio", [], Real),
            items: function!("chainsaw.ItemManager", "get_Instance", [], GetStatic),
            messages: function!("chainsaw.ItemManager", "get_ItemMessageManager", [], Get),
            name_of: function!(
                "chainsaw.ItemMessageManager",
                "getItemNameMsgId",
                ["chainsaw.ItemID"],
                NameOf
            ),
            text_of: function!("via.gui.message", "get", ["System.Guid"], TextOf),
            screens: function!(SCREENS, "get_Instance", [], GetStatic),
            is_open: function!(
                SCREENS,
                "isAnyOpen",
                ["chainsaw.GuiType", "chainsaw.RenderOutputType"],
                IsOpen
            ),
            table: field(SCREENS, "_GuiControllerTableList")?,
            made: field(SCREEN, "_ObjectPool")?,
            object: function!(MADE, "get_PoolObjectRef", [], RefOf),
            target: function!("via.GameObjectRef", "get_Target", [], TextOf),
            drawn: function!("via.GameObject", "get_DrawSelf", [], Is),
            set_drawn: function!("via.GameObject", "set_DrawSelf", ["System.Boolean"], SetIs),
            state: Mutex::new(State::default()),
        })
    }

    /// Uma vez por quadro, dentro de uma etapa do motor, com o ambiente da thread. `shown`: a pessoa está em primeira pessoa no VR.
    pub fn step(&self, types: &Db, context: Object, player: Option<&Player>, shown: bool) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let player = player.filter(|_| shown);
        SHOWN.store(player.is_some(), Relaxed);
        if player.is_some() || state.hidden {
            self.show_screens(types, context, &mut state, player.is_none());
            state.hidden = player.is_some();
        }
        let tapped = std::mem::take(&mut *TAPPED.lock().unwrap_or_else(PoisonError::into_inner));
        let Some(player) = player else { return };
        let Some((equipment, case)) = self.belongings(player) else {
            return;
        };
        for i in tapped {
            let [kind, side] = PLACES[i];
            // A arma vai para o lugar dela no corpo, e a pessoa a pega de lá: a mão e os atalhos do jogo não mudam.
            let there = some((self.shortcut)(context, case, MAIN, kind, side));
            if let Some(gun) = there.and_then(|i| bag::weapon((self.shortcut_item)(context, i))) {
                places::tapped(gun);
            }
            state.age = 0;
        }
        if state.age == 0 {
            SLATE.write(self.read(context, player, [equipment, case], &mut state.names));
        }
        state.age = (state.age + 1) % EVERY;
    }

    fn belongings(&self, player: &Player) -> Option<(Object, Object)> {
        let context = player.context;
        let head = some((self.head_updater)(context, player.who))?;
        let equipment = some((self.equipment)(context, head))?;
        Some((equipment, some((self.inventory)(context, equipment))?))
    }

    fn read(
        &self,
        context: Object,
        player: &Player,
        [equipment, case]: [Object; 2],
        names: &mut HashMap<i32, String>,
    ) -> Status {
        let mut status = Status {
            buttons: ["Maleta", "Mapa"],
            ..Status::default()
        };
        // Um passo por ponto da barra: a folha só é refeita quando algo muda de verdade.
        let part = |v: f32| (v.clamp(0.0, 1.0) * 200.0).round() / 200.0;
        if let Some(health) = some((self.health)(context, player.who)) {
            status.life = part((self.health_part)(context, health));
        }
        if (self.armored)(context, equipment) {
            status.armor = Some(part((self.armor)(context, equipment) / 100.0));
        }
        let mut held = None;
        if let Some(weapon) = some((self.in_hand)(context, equipment)) {
            let id = (self.item)(context, weapon);
            held = Some(id);
            status.weapon = self.name(context, id, names);
            if (self.ammo_max)(context, weapon) > 0 {
                let spare = (self.count_of)(context, case, (self.ammo)(context, weapon));
                let loaded = (self.loaded)(context, weapon);
                status.ammo = Some([loaded, spare].map(|n| n.max(0) as u32));
            }
        }
        if let Some(knife) = some((self.equipped)(context, case, KNIFE)) {
            let name = self.name(context, (self.item)(context, knife), names);
            let edge = part((self.durability)(context, knife) / 100.0);
            status.knife = Some((name, edge));
        }
        for (slot, [kind, side]) in status.slots.iter_mut().zip(PLACES) {
            let Some(info) = some((self.shortcut)(context, case, MAIN, kind, side)) else {
                continue;
            };
            let id = (self.shortcut_item)(context, info);
            if id <= 0 {
                continue;
            }
            let grenade = (self.is_grenade)(context, info);
            *slot = Some(Slot {
                name: self.name(context, id, names),
                count: grenade.then(|| (self.shortcut_count)(context, info).max(0) as u32),
                on: held == Some(id),
                mark: bag::weapon(id)
                    .map_or("", |gun| places::label(gun, crate::acts::left_handed())),
            });
        }
        status
    }

    /// No idioma do jogo.
    fn name(&self, context: Object, item: i32, names: &mut HashMap<i32, String>) -> String {
        if let Some(name) = names.get(&item) {
            return name.clone();
        }
        let find = || {
            let items = some((self.items)(context))?;
            let messages = some((self.messages)(context, items))?;
            let mut id = Guid([0; 16]);
            (self.name_of)(&mut id, context, messages, item);
            let text = some((self.text_of)(context, &id)).filter(|_| id != Guid([0; 16]))?;
            object::text(text).filter(|t| !t.is_empty())
        };
        let Some(name) = find() else {
            return String::new();
        };
        names.insert(item, name.clone());
        name
    }

    /// Mostra ou esconde as telas de [`REPLACED`]. O jogo as liga de novo sempre que as abre: por isso a cada quadro. Na volta só
    /// aparecem as que ele tem abertas agora.
    fn show_screens(&self, types: &Db, context: Object, state: &mut State, on: bool) -> Option<()> {
        let screens = some((self.screens)(context))?;
        let table = ProcessMemory
            .ptr(screens.addr() as u64 + self.table)
            .filter(|p| *p != 0)?;
        if state.lookup.is_none() {
            state.lookup = lookup(types, table);
        }
        let (has, get) = state.lookup?;
        let table = std::ptr::with_exposed_provenance_mut(table as usize);
        let open = |kind| (self.is_open)(context, screens, kind, PLAYER);
        let shared = on || SHARING.into_iter().any(open);
        let own = REPLACED.into_iter().map(|kind| (kind, on));
        for (kind, on) in own.chain([(SHARED, shared)]) {
            if !has(context, table, kind) || (on && kind != SHARED && !open(kind)) {
                continue;
            }
            for object in some(get(context, table, kind))
                .map_or(Vec::new(), |keeper| self.made(context, keeper))
            {
                if (self.drawn)(context, object) != on {
                    (self.set_drawn)(context, object, on);
                }
            }
        }
        Some(())
    }

    /// As telas que `keeper` já fez.
    /// A tela está aberta?
    pub fn open(&self, context: Object, kind: i32) -> bool {
        some((self.screens)(context)).is_some_and(|s| (self.is_open)(context, s, kind, PLAYER))
    }

    /// Os objetos que o jogo já fez para esta tela.
    pub fn of_kind(&self, types: &Db, context: Object, kind: i32) -> Vec<Object> {
        let find = || {
            let screens = some((self.screens)(context))?;
            let table = ProcessMemory
                .ptr(screens.addr() as u64 + self.table)
                .filter(|p| *p != 0)?;
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.lookup.is_none() {
                state.lookup = lookup(types, table);
            }
            let (has, get) = state.lookup?;
            let table = std::ptr::with_exposed_provenance_mut(table as usize);
            has(context, table, kind).then(|| some(get(context, table, kind)))?
        };
        find().map_or(Vec::new(), |keeper| self.made(context, keeper))
    }

    fn made(&self, context: Object, keeper: Object) -> Vec<Object> {
        let pool = ProcessMemory.ptr(keeper.addr() as u64 + self.made);
        let Some(pool) = pool.filter(|p| *p != 0) else {
            return Vec::new();
        };
        let pool = std::ptr::with_exposed_provenance_mut(pool as usize);
        let object = |made| {
            let mut id = Guid([0; 16]);
            (self.object)(&mut id, context, made);
            some((self.target)(context, &id)).filter(|_| id != Guid([0; 16]))
        };
        object::list(pool).into_iter().filter_map(object).collect()
    }
}

/// As funções da lista das telas, pela classe que ela mesma diz ter.
fn lookup(types: &Db, table: u64) -> Option<(IsOf, GetOf)> {
    let class = types.at_record(ProcessMemory.ptr(ProcessMemory.ptr(table)?)?)?;
    let all = types.methods(class);
    let at = |name: &str| {
        let m = all.iter().find(|m| m.name == name && m.params.len() == 1)?;
        m.address.map(|a| a as usize)
    };
    let (has, get) = (at("ContainsKey")?, at("get_Item")?);
    // SAFETY: o banco diz que ali estão estas funções; a chave é um número de 32 bits, e o valor, um objeto.
    unsafe {
        Some((
            std::mem::transmute::<usize, IsOf>(has),
            std::mem::transmute::<usize, GetOf>(get),
        ))
    }
}

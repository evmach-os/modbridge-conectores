//! As funções do jogo que a ligação usa, com a assinatura de cada uma. Só dentro de uma etapa do motor.

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Family, Four, Guid, Maybe, Slot, function, some};

use super::born::Births;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type By = extern "system-unwind" fn(Object, Object, i32) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type NumberBy = extern "system-unwind" fn(Object, Object, i32) -> i32;
pub type Hand = extern "system-unwind" fn(Object, Object, Object);
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Turn = extern "system-unwind" fn(Object, Object, bool);
type Set = extern "system-unwind" fn(Object, Object, i32);
type SetTwo = extern "system-unwind" fn(Object, Object, i32, i32);
type GetFour = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;
type GetGuid = extern "system-unwind" fn(*mut Guid, Object, Object) -> *mut Guid;
type GuidBy = extern "system-unwind" fn(*mut Guid, Object, Object, i32) -> *mut Guid;
type Text = extern "system-unwind" fn(Object, *const Guid) -> Object;
type SetGuid = extern "system-unwind" fn(Object, Object, *const Guid);
type Make = extern "system-unwind" fn(Object, i32, i32, i32, i32, i32, bool) -> Object;
type Take = extern "system-unwind" fn(Object, Object, Object) -> bool;
type Room = extern "system-unwind" fn(Object, Object, Object, i32) -> bool;
type Warp = extern "system-unwind" fn(Object, Object, Object, *const Maybe, *const Maybe, Object);
type Walk = extern "system-unwind" fn(Object, Object, *const Four, i32, f32, Object, Object);
type Notice = extern "system-unwind" fn(Object, Object, Object, i32);

macro_rules! table {
    ($($(#[$doc:meta])* $name:ident: $kind:ty = $of:literal, $function:literal, $params:expr;)*) => {
        pub struct Calls {
            $($(#[$doc])* pub $name: $kind,)*
            pub weapons: Family,
            pub enemies: Family,
            /// Criar inimigos usa muito do jogo por dentro: se falta algo, só isto fica de fora.
            pub births: Result<Births, String>,
            /// O número de `onDead` na tabela da classe: cada inimigo morre do seu jeito.
            pub dead: i16,
            /// Só para as provas: a queda sem baixa que o mod pedia antes.
            #[cfg(debug_assertions)]
            pub old_fall: extern "system-unwind" fn(Object, Object),
            /// O chefe que o jogo só conta na segunda metade da luta, e em que metade ele está (0 = a primeira).
            pub halves: (Family, Slot),
            /// Os itens de verdade: a lista da maleta e o item em cada lugar dela.
            pub stored: [Slot; 2],
        }

        impl Calls {
            pub fn find(types: &Db) -> Result<Self, String> {
                Ok(Self {
                    // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
                    $($name: unsafe { function::<$kind>(types, $of, $function, &$params) }?,)*
                    weapons: Family::of(types, "chainsaw.WeaponItem")?,
                    enemies: Family::of(types, "chainsaw.EnemyBaseContext")?,
                    births: Births::find(types),
                    dead: types
                        .slot("chainsaw.CharacterHeadUpdater", "onDead")
                        .ok_or("não achei a morte dos inimigos")?,
                    #[cfg(debug_assertions)]
                    // SAFETY: como as de cima.
                    old_fall: unsafe {
                        function(types, "chainsaw.CharacterHeadUpdater", "entryDeadAction", &[])
                    }?,
                    halves: (
                        Family::of(types, "chainsaw.Ch1f7z0Context")?,
                        Slot::of(types, "chainsaw.Ch1f7z0Context", "ThinkType")?,
                    ),
                    stored: [
                        Slot::of(types, "chainsaw.gui.inventory.CsInventory", "_InventoryItems")?,
                        Slot::of(types, "chainsaw.InventoryItemBase", "<Item>k__BackingField")?,
                    ],
                })
            }
        }
    };
}

table! {
    flow: GetStatic = "share.MainModeManager", "get_Instance", [];
    in_game: Is = "share.MainModeManager", "get_IsInGame", [];
    characters: GetStatic = "chainsaw.CharacterManager", "get_Instance", [];
    player: Get = "chainsaw.CharacterManager", "getPlayerContextRef", [];
    partner: Get = "chainsaw.CharacterManager", "getPartnerContextRef", [];
    foes: Get = "chainsaw.CharacterManager", "get_EnemyContextList", [];
    people: Get = "chainsaw.CharacterManager", "get_DollNpcContextList", [];
    warp: Warp = "chainsaw.CharacterManager", "requestWarp", [];

    id: Get = "chainsaw.Context", "get_ID", [];
    code: Number = "chainsaw.ContextID", "get_Code", [];
    kind: Number = "chainsaw.CharacterContext", "get_KindID", [];
    position: GetFour = "chainsaw.CharacterContext", "get_Position", [];
    rotation: GetFour = "chainsaw.CharacterContext", "get_Rotation", [];
    hit_points: Get = "chainsaw.CharacterContext", "get_HitPoint", [];
    body: Get = "chainsaw.CharacterContext", "get_BodyGameObject", [];
    head: Get = "chainsaw.CharacterContext", "get_HeadUpdater", [];
    stage: Number = "chainsaw.CharacterContext", "get_CurrentStageID", [];
    eliminated: Is = "chainsaw.CharacterContext", "get_IsEliminated", [];

    life: Number = "chainsaw.HitPoint", "get_CurrentHitPoint", [];
    whole_life: Number = "chainsaw.HitPoint", "get_DefaultHitPoint", [];
    set_life: Set = "chainsaw.HitPoint", "set_CurrentHitPoint", [];
    set_whole_life: Set = "chainsaw.HitPoint", "set_DefaultHitPoint", [];
    heal: Set = "chainsaw.HitPoint", "recovery", [];
    hurt: Set = "chainsaw.HitPoint", "addDamage", [];
    /// As três travas que `addDamage` respeita: ignora o golpe, para em 1, ou volta a encher.
    no_damage: Turn = "chainsaw.HitPoint", "set_NoDamage", [];
    no_death: Turn = "chainsaw.HitPoint", "set_NoDeath", [];
    immortal: Turn = "chainsaw.HitPoint", "set_Immortal", [];
    /// O jogo já registrou esta morte: a baixa, os desafios e a marca que a história espera.
    set_counted: Turn = "chainsaw.CharacterContext", "set_IsProcessedCharacterOnDead", [];
    /// `EnemyHeadUpdater.onDead` já passou inteiro por ele.
    seen_dead: Is = "chainsaw.EnemyBaseContext", "get_IsAutopsied", [];
    /// O último golpe que ele levou neste jogo, e de quem foi: é a quem o jogo dá a baixa.
    last_blow: Get = "chainsaw.CharacterContext", "get_LastDamageInfo", [];
    set_striker: Hand = "chainsaw.CharacterDamageInfo", "set_AttackOwnerGameObject", [];

    /// O que ele sabe do alvo (`HateTargetInfo.FindStateType`).
    awareness: Number = "chainsaw.EnemyHeadUpdater", "get_TargetFindState", [];
    notice: Notice = "chainsaw.EnemyHeadUpdater", "find", [];
    hate: Get = "chainsaw.EnemyHeadUpdater", "get_HateController", [];
    lose: Hand = "chainsaw.HateController", "lose", [];
    chase: Notice = "chainsaw.HateController", "find", [];
    prey: Get = "chainsaw.HateController", "get_CurrentTarget", [];
    prey_body: Get = "chainsaw.HateTargetInfo", "get_TargetGameObject", [];
    /// Como ele soube do alvo (`HateTargetInfo.FindSourceType`).
    source: Number = "chainsaw.HateTargetInfo", "get_FindSource", [];
    set_prey: Hand = "chainsaw.HateTargetInfo", "set_TargetGameObject", [];
    walk: Walk = "chainsaw.EnemyHeadUpdater", "requestForceMove",
        ["via.vec3", "chainsaw.ForceMoveInfo.EndType", "System.Single", "System.Action`1", "System.Func`1"];

    bag: Get = "chainsaw.PlayerHeadUpdater", "get_InventoryController", [];
    items: Get = "chainsaw.CsInventoryController", "getItems", [];
    in_hand: By = "chainsaw.CsInventoryController", "getEquippedWeapon", [];
    /// A maleta de verdade; as outras funções entregam cópias dos itens.
    case: Get = "chainsaw.CsInventoryController", "get__CsInventory", [];
    weapon: Number = "chainsaw.PlayerHeadUpdater", "get_EquipWeaponID", [];
    held: Get = "chainsaw.PlayerHeadUpdater", "getEquipWeaponItem", [];
    draw: Set = "chainsaw.PlayerHeadUpdater", "requestWeaponEquip", [];
    equip: SetGuid = "chainsaw.CsInventoryController", "equip", [];
    fits: Room = "chainsaw.CsInventoryController", "enableAddItem",
        ["chainsaw.Item", "chainsaw.AddItemType"];
    pick_up: Take = "chainsaw.CsInventoryController", "pickupItem", ["chainsaw.Item"];
    count: NumberBy = "chainsaw.CsInventoryController", "getItemCountSum", ["chainsaw.ItemID"];
    reduce: SetTwo = "chainsaw.CsInventoryController", "reduce", ["chainsaw.ItemID", "System.Int32"];
    make: Make = "chainsaw.ChainsawGuiUtil", "generateItem", [];

    item_guid: GetGuid = "chainsaw.Item", "get_ID", [];
    item_id: Number = "chainsaw.Item", "get_ItemId", [];
    item_kind: Number = "chainsaw.Item", "get_ItemType", [];
    item_count: Number = "chainsaw.Item", "get_CurrentItemCount", [];
    item_most: Number = "chainsaw.Item", "get_StackMax", [];
    item_wear: Number = "chainsaw.Item", "get_CurrentDurability", [];
    item_whole: Number = "chainsaw.Item", "get_CurrentDurabilityMax", [];
    ammo: Number = "chainsaw.WeaponItem", "get_CurrentAmmoCount", [];
    ammo_most: Number = "chainsaw.WeaponItem", "get_CurrentAmmoMax", [];
    ammo_kind: Number = "chainsaw.WeaponItem", "get_CurrentAmmo", [];
    set_ammo: Set = "chainsaw.WeaponItem", "setAmmoCount", [];

    purse: GetStatic = "chainsaw.InventoryManager", "get_Instance", [];
    money: Number = "chainsaw.InventoryManager", "get_CurrPTAS", [];
    set_money: Set = "chainsaw.InventoryManager", "setPTAS", [];

    catalog: GetStatic = "chainsaw.ItemManager", "get_Instance", [];
    messages: Get = "chainsaw.ItemManager", "get_ItemMessageManager", [];
    name_of: GuidBy = "chainsaw.ItemMessageManager", "getItemNameMsgId", [];
    text: Text = "via.gui.message", "get", ["System.Guid"];

    campaign: GetStatic = "chainsaw.CampaignManager", "get_Instance", [];
    campaign_guid: GetGuid = "chainsaw.CampaignManager", "get_CampaignUniqueGuid", [];
    chapter: Number = "chainsaw.CampaignManager", "get_CurrentChapter", [];
    difficulty: Number = "chainsaw.CampaignManager", "get_CurrentDifficulty", [];
    screens: GetStatic = "chainsaw.GuiManager", "get_Instance", [];
    in_scene: Is = "chainsaw.GuiManager", "get_IsPlayingEvent", [];
}

/// As respostas grandes, no lugar que a função pede.
pub fn four(ask: GetFour, context: Object, of: Object) -> [f32; 4] {
    let mut out = Four::default();
    ask(&mut out, context, of);
    out.0
}

impl Calls {
    pub fn guid(&self, context: Object, item: Object) -> Guid {
        let mut out = Guid::default();
        (self.item_guid)(&mut out, context, item);
        out
    }

    /// O nome de um item, na língua do jogo.
    pub fn item_name(&self, context: Object, id: i32) -> Option<String> {
        let catalog = some((self.catalog)(context))?;
        let messages = some((self.messages)(context, catalog))?;
        let mut key = Guid::default();
        (self.name_of)(&mut key, context, messages, id);
        if key == Guid::default() {
            return None;
        }
        mb_re_types::object::text((self.text)(context, &key)).filter(|t| !t.is_empty())
    }
}

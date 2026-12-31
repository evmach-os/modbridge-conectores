//! O inventário da pessoa, pelas funções que as telas do jogo usam: sacar uma arma certa, recarregar e curar. Nada é criado nem perdido
//! aqui: quem conta as balas e os itens é o jogo.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list;

use crate::player::Player;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type ById = extern "system-unwind" fn(Object, Object, i32) -> Object;
type Count = extern "system-unwind" fn(Object, Object, i32) -> i32;
type GetId = extern "system-unwind" fn(&mut Guid, Object, Object) -> *mut Guid;
type EquipOne = extern "system-unwind" fn(Object, Object, &Guid);
type Draw = extern "system-unwind" fn(Object, Object, i32);
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Reduce = extern "system-unwind" fn(Object, Object, i32, i32);
type Apply = extern "system-unwind" fn(Object, Object, i32, Object) -> i32;
type Reload = extern "system-unwind" fn(Object, Object, i32, i32, bool) -> bool;

/// `System.Guid`: o número único de um item.
#[repr(C, align(8))]
#[derive(Debug, Clone, Copy, Default)]
struct Guid([u8; 16]);

/// `chainsaw.EquipType.Main`.
const MAIN: i32 = 0;
/// `chainsaw.ItemUseResultType.HealHitPoint`.
const HEALS: i32 = 1;
/// Os itens das armas (`chainsaw.ItemID`) seguem os números delas (`chainsaw.WeaponID`), de 1600 em 1600.
const FIRST_WEAPON: i32 = 274_835_456;
const EACH_WEAPON: i32 = 1600;

/// O item de uma arma.
const fn item(weapon: i32) -> i32 {
    FIRST_WEAPON + (weapon - 4000) * EACH_WEAPON
}

/// A arma deste item. `None` = não é uma.
pub fn weapon(of: i32) -> Option<i32> {
    let gun = 4000 + (of - FIRST_WEAPON).div_euclid(EACH_WEAPON);
    ((4000..5000).contains(&gun) && item(gun) == of).then_some(gun)
}

/// A arma principal, para a recarga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Loaded {
    pub id: i32,
    pub rounds: i32,
    /// Balas dela fora da arma.
    pub spare: i32,
    /// Quantas cabem. `None` = o jogo não diz.
    pub room: Option<i32>,
}

pub struct Bag {
    head_updater: Get,
    inventory: Get,
    equipped: ById,
    weapon_id: Number,
    rounds: Number,
    room: Option<Number>,
    ammo: Number,
    count: Count,
    draw: Draw,
    items: Get,
    item_id: Number,
    unique: GetId,
    equip_one: EquipOne,
    reload: Reload,
    effects: Get,
    effect_kind: Number,
    effect_info: Get,
    heals_all: Is,
    heals: Number,
    reduce: Reduce,
    apply: Apply,
    health: Get,
    health_now: Number,
    health_most: Number,
    /// Uma cura não gastou o item: não se cura mais por gesto nesta sessão.
    free: AtomicBool,
}

/// A vida subiu?
fn healed(before: Option<i32>, after: Option<i32>) -> bool {
    before.zip(after).is_some_and(|(b, a)| a > b)
}

fn some(o: Object) -> Option<Object> {
    (!o.is_null()).then_some(o)
}

impl Bag {
    pub fn find(types: &Db) -> Result<Self, String> {
        const BAG: &str = "chainsaw.CsInventoryController";
        macro_rules! function {
            ($of:expr, $name:literal, $params:expr, $kind:ty) => {{
                let at = types.address($of, $name, &$params)? as usize;
                // SAFETY: o banco diz que ali está esta função; a assinatura é a do motor para ela.
                unsafe { std::mem::transmute::<usize, $kind>(at) }
            }};
        }
        Ok(Self {
            head_updater: function!("chainsaw.CharacterContext", "get_HeadUpdater", [], Get),
            inventory: function!(
                "chainsaw.PlayerHeadUpdater",
                "get_InventoryController",
                [],
                Get
            ),
            equipped: function!(BAG, "getEquippedWeapon", ["chainsaw.EquipType"], ById),
            weapon_id: function!("chainsaw.WeaponItem", "get_WeaponId", [], Number),
            rounds: function!("chainsaw.WeaponItem", "get_CurrentAmmoCount", [], Number),
            // Sem isto, só as armas de carregador se recarregam por partes.
            room: types
                .address("chainsaw.WeaponItem", "get_CurrentAmmoMax", &[])
                .ok()
                // SAFETY: idem.
                .map(|at| unsafe { std::mem::transmute::<usize, Number>(at as usize) }),
            ammo: function!("chainsaw.WeaponItem", "get_CurrentAmmo", [], Number),
            count: function!(BAG, "getItemCountSum", ["chainsaw.ItemID"], Count),
            draw: function!(
                "chainsaw.PlayerHeadUpdater",
                "requestWeaponEquip",
                ["chainsaw.EquipType"],
                Draw
            ),
            items: function!(BAG, "getItems", [], Get),
            item_id: function!("chainsaw.Item", "get_ItemId", [], Number),
            unique: function!("chainsaw.Item", "get_ID", [], GetId),
            equip_one: function!(BAG, "equip", ["System.Guid"], EquipOne),
            reload: function!(
                BAG,
                "reload",
                ["chainsaw.EquipType", "System.Int32", "System.Boolean"],
                Reload
            ),
            effects: function!("chainsaw.Item", "get_UseResults", [], Get),
            effect_kind: function!("chainsaw.ItemUseResult", "get_ResultType", [], Number),
            effect_info: function!("chainsaw.ItemUseResult", "get_ResultInfo", [], Get),
            heals_all: function!(
                "chainsaw.ItemUseResult_HealHitPoint",
                "get_FullHealHitPoint",
                [],
                Is
            ),
            heals: function!(
                "chainsaw.ItemUseResult_HealHitPoint",
                "get_HealHitPoint",
                [],
                Number
            ),
            reduce: function!(BAG, "reduce", ["chainsaw.ItemID", "System.Int32"], Reduce),
            apply: function!(
                BAG,
                "applyUseResult",
                ["chainsaw.ItemID", "chainsaw.ItemUseResult"],
                Apply
            ),
            health: function!("chainsaw.CharacterContext", "get_HitPoint", [], Get),
            health_now: function!("chainsaw.HitPoint", "get_CurrentHitPoint", [], Number),
            health_most: function!("chainsaw.HitPoint", "get_DefaultHitPoint", [], Number),
            free: AtomicBool::new(false),
        })
    }

    fn of(&self, player: &Player) -> Option<Object> {
        let head = some((self.head_updater)(player.context, player.who))?;
        some((self.inventory)(player.context, head))
    }

    pub fn loaded(&self, player: &Player) -> Option<Loaded> {
        let context = player.context;
        let bag = self.of(player)?;
        let gun = some((self.equipped)(context, bag, MAIN))?;
        let ammo = (self.ammo)(context, gun);
        Some(Loaded {
            id: (self.weapon_id)(context, gun),
            rounds: (self.rounds)(context, gun),
            spare: (self.count)(context, bag, ammo),
            room: self.room.map(|room| room(context, gun)),
        })
    }

    /// Quantas destas a pessoa tem.
    pub fn has(&self, player: &Player, weapon: i32) -> i32 {
        let bag = self.of(player);
        bag.map_or(0, |bag| (self.count)(player.context, bag, item(weapon)))
    }

    /// Faz desta a arma principal e manda sacá-la. `false` = a pessoa não a tem.
    pub fn equip(&self, player: &Player, weapon: i32) -> bool {
        let context = player.context;
        let head = some((self.head_updater)(context, player.who));
        let Some((head, bag)) = head.zip(self.of(player)) else {
            return false;
        };
        let now = some((self.equipped)(context, bag, MAIN));
        if now.is_none_or(|gun| (self.weapon_id)(context, gun) != weapon) {
            // Pelo número único do item: `equipItem` recusa as que nunca foram equipadas.
            let all = list::objects((self.items)(context, bag));
            let found = (all.into_iter()).find(|i| (self.item_id)(context, *i) == item(weapon));
            let Some(found) = found else {
                return false;
            };
            let mut id = Guid::default();
            (self.unique)(&mut id, context, found);
            (self.equip_one)(context, bag, &id);
        }
        (self.draw)(context, head, MAIN);
        true
    }

    /// Passa para a arma as balas que cabem.
    pub fn reload(&self, player: &Player) -> bool {
        self.reload_some(player, -1)
    }

    /// Passa para a arma estas balas da reserva. −1 = as que cabem.
    pub fn reload_some(&self, player: &Player, rounds: i32) -> bool {
        let bag = self.of(player);
        let did = bag.is_some_and(|bag| (self.reload)(player.context, bag, MAIN, rounds, false));
        #[cfg(debug_assertions)]
        crate::carry::note(format!(
            "recarga de {rounds}: {did}, agora {:?}",
            self.loaded(player)
        ));
        did
    }

    /// Usa o que cura, do mais fraco ao que cura tudo, pelos mesmos passos da maleta: `useItem` recusa, mesmo com a pessoa ferida.
    /// `false` = não há nada, ou a vida está cheia.
    pub fn heal(&self, player: &Player) -> bool {
        let context = player.context;
        let hurt = some((self.health)(context, player.who))
            .is_some_and(|h| (self.health_now)(context, h) < (self.health_most)(context, h));
        let can = hurt && !self.free.load(Relaxed);
        let Some(bag) = self.of(player).filter(|_| can) else {
            return false;
        };
        let all = list::objects((self.items)(context, bag));
        let healing = all.into_iter().filter_map(|item| {
            let effects = list::array(some((self.effects)(context, item))?);
            let heals = effects.into_iter().find_map(|e| {
                // As duas perguntas de baixo só existem neste tipo de efeito.
                ((self.effect_kind)(context, e) == HEALS).then_some(())?;
                let info = some((self.effect_info)(context, e))?;
                Some((
                    e,
                    (self.heals_all)(context, info),
                    (self.heals)(context, info),
                ))
            });
            let (effect, all, points) = heals?;
            Some(((all, points), (self.item_id)(context, item), effect))
        });
        // O que cura tudo fica por último.
        let Some((_, id, effect)) = healing.min_by_key(|h| h.0) else {
            return false;
        };
        let life =
            || some((self.health)(context, player.who)).map(|h| (self.health_now)(context, h));
        let count = || (self.count)(context, bag, id);
        let before = (life(), count());
        // Primeiro cura e só depois gasta: se o jogo recusar a cura, o item continua na maleta.
        let _said = (self.apply)(context, bag, id, effect);
        let healed = healed(before.0, life());
        if healed && count() == before.1 {
            (self.reduce)(context, bag, id, 1);
        }
        if healed && count() >= before.1 {
            // Não saiu da maleta: curar de graça mudaria o jogo. Fica pela maleta.
            self.free.store(true, Relaxed);
        }
        #[cfg(debug_assertions)]
        crate::carry::note(format!(
            "curar com {id}: {_said}, vida e itens {before:?} -> {:?}",
            (life(), count())
        ));
        healed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_is_only_spent_when_life_went_up() {
        assert!(healed(Some(560), Some(900)));
        assert!(
            !healed(Some(560), Some(560)) && !healed(Some(560), None) && !healed(None, Some(1))
        );
    }

    #[test]
    fn the_item_of_each_weapon() {
        // A espingarda, a faca e a granada de mão.
        assert_eq!(
            [4100, 5000, 5400].map(item),
            [274_995_456, 276_435_456, 277_075_456]
        );
    }
}

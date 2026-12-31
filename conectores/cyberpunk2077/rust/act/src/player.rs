//! As coisas do jogador: o que ele tem e a arma na mão.

use mb_cyberpunk_call::{Arg, Held};
use mb_cyberpunk_rtti::game::record_text;
use mb_cyberpunk_rtti::names::cname;
use mb_shim::v1::{InventoryItem, InventoryState};

use crate::items::kinds;
use crate::order::Refusal;
use crate::world::{Done, Scene, broken, integer, text, unavailable};

/// Os espaços de arma, na ordem das teclas do jogo.
const WEAPONS: i64 = 3;
const MAX_ITEMS: usize = 2000;

/// `gameItemID`: registro, sorteio e contador. Dois itens iguais em tudo são o mesmo.
pub type Key = Vec<u8>;

struct Bag {
    system: u64,
    slots: Held,
}

impl Scene<'_> {
    fn bag(&self) -> Result<Bag, Refusal> {
        let none = || unavailable("o inventário ainda não está pronto");
        let all = self
            .g
            .system("gameScriptableSystemsContainer")
            .map_err(broken)?;
        let name = [Arg::Id(cname("EquipmentSystem"))];
        let equipment = self.object(all, "Get", &name)?.ok_or_else(none)?;
        let system = equipment.object().ok_or_else(none)?;
        let slots = self.object(system, "GetPlayerData", &[Arg::Object(self.player)])?;
        Ok(Bag {
            system,
            slots: slots.ok_or_else(none)?,
        })
    }

    fn weapon_in(&self, bag: &Bag, slot: i64) -> Result<Held, Refusal> {
        let data = bag.slots.object();
        let data = data.ok_or_else(|| unavailable("o inventário mudou"))?;
        let args = [Arg::Text("Weapon"), Arg::Int(slot)];
        let reply = self.g.call(data, "GetItemInEquipSlot", &args);
        reply.and_then(|r| r.value()).map_err(broken)
    }

    /// O item na mão direita; vazio = nada.
    pub fn in_hand(&self) -> Result<Option<Key>, Refusal> {
        let system = self.g.system("gameTransactionSystem").map_err(broken)?;
        let hand = mb_cyberpunk_rtti::names::tweak_id("AttachmentSlots.WeaponRight");
        let args = [Arg::Object(self.player), Arg::Id(hand)];
        let Some(item) = self.object(system, "GetItemInSlot", &args)? else {
            return Ok(None);
        };
        let item = item.object().ok_or_else(|| unavailable("a arma mudou"))?;
        let id = self.g.call(item, "GetItemID", &[]);
        Ok(Some(key(&id.and_then(|r| r.value()).map_err(broken)?)))
    }

    /// Pede ao jogo a arma do espaço, como a tecla dela faz. Devolve também qual deve aparecer na mão.
    pub fn select(&self, slot: u8) -> Result<(Done, Key), Refusal> {
        let bag = self.bag()?;
        let item = self.weapon_in(&bag, i64::from(slot))?;
        let record = record(&item);
        if record == 0 {
            return Err(unavailable("não há arma nesse slot"));
        }
        const CLASS: &str = "EquipmentSystemWeaponManipulationRequest";
        let request = self.g.create(CLASS).map_err(broken)?;
        let gone = || broken(format!("{CLASS} não foi criado"));
        let at = request.object().ok_or_else(gone)?;
        let action = [
            "RequestWeaponSlot1",
            "RequestWeaponSlot2",
            "RequestWeaponSlot3",
        ];
        let action = action[usize::from(slot).min(2)];
        self.g
            .set(at, "requestType", &Arg::Text(action))
            .and_then(|()| self.g.set(at, "owner", &Arg::Object(self.player)))
            .and_then(|()| {
                self.g
                    .call(bag.system, "QueueRequest", &[Arg::Held(&request)])
            })
            .map_err(broken)?;
        let data = vec![
            ("slot", integer(slot.into())),
            ("item", text(&record_text(record))),
        ];
        Ok((("slot selecionado".into(), data), key(&item)))
    }

    pub fn inventory(&self) -> Result<InventoryState, Refusal> {
        let bag = self.bag()?;
        let hand = self.in_hand()?;
        let slots: Vec<Key> = (0..WEAPONS)
            .map(|i| self.weapon_in(&bag, i).map(|h| key(&h)))
            .collect::<Result<_, _>>()?;
        let system = self.g.system("gameTransactionSystem").map_err(broken)?;
        let args = [Arg::Object(self.player)];
        let all = self.g.call(system, "GetItemList", &args).map_err(broken)?;
        let all = all.outs.first().map(Held::items).unwrap_or_default();

        let empty = |slot| InventoryItem {
            slot,
            ..InventoryItem::default()
        };
        let mut state = InventoryState {
            hotbar: (0..WEAPONS as i32).map(empty).collect(),
            selected_slot: -1,
            ..InventoryState::default()
        };
        for data in all.iter().take(MAX_ITEMS) {
            let Some(data) = data.object() else { continue };
            let ask = |name| self.g.call(data, name, &[]).and_then(|r| r.value());
            let id = ask("GetID").map_err(broken)?;
            let kind = self.g.enum_name(&ask("GetItemType").map_err(broken)?);
            let mut item = InventoryItem {
                id: record_text(record(&id)),
                name: ask("GetNameAsString")
                    .map_err(broken)?
                    .text()
                    .unwrap_or_default(),
                count: ask("GetQuantity").map_err(broken)?.int() as i32,
                kinds: kinds(kind.as_deref().unwrap_or_default())
                    .iter()
                    .map(|k| (*k).into())
                    .collect(),
                ..InventoryItem::default()
            };
            let id = key(&id);
            let slot = slots.iter().position(|s| *s == id);
            if hand.as_ref() == Some(&id) {
                let slot = slot.map_or(-1, |s| s as i32);
                state.selected_slot = slot;
                state.main_hand = Some(InventoryItem {
                    slot,
                    ..item.clone()
                });
            }
            if let Some(slot) = slot {
                item.slot = slot as i32;
                state.hotbar[slot] = item;
            } else {
                item.slot = WEAPONS as i32 + state.backpack.len() as i32;
                state.backpack.push(item);
            }
        }
        Ok(state)
    }
}

fn key(id: &Held) -> Key {
    // Os dois últimos bytes são folga e marcas, que mudam.
    id.bytes().iter().take(14).copied().collect()
}

fn record(id: &Held) -> u64 {
    let first = id.bytes().first_chunk::<8>();
    first.map_or(0, |b| u64::from_le_bytes(*b) & 0xFF_FFFF_FFFF)
}

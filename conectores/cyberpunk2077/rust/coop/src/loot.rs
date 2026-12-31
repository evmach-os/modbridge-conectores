//! O que é saque neste jogo, e como cada item se chama na sala. As contas de quem recebe o quê são do `mb-coop`.

use mb_cyberpunk_rtti::game::record_text;
use mb_cyberpunk_rtti::names::tweak_id;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Item {
    /// `TweakDBID`.
    pub record: u64,
    pub name: String,
    pub count: i32,
    pub quest: bool,
}

pub fn money() -> u64 {
    tweak_id("Items.money")
}

/// Isto é saque? O corpo de um NPC guarda também os implantes, os punhos e as roupas dele, que o jogo não mostra.
pub fn is_loot(item_type: &str, hidden: bool) -> bool {
    let part_of_him = ["Cyb_", "Clo_", "Prt_"]
        .iter()
        .any(|p| item_type.starts_with(p))
        || matches!(item_type, "Wea_Fists" | "Cyberware" | "Cyb");
    !hidden && !part_of_him
}

/// Como a sala o conhece.
pub fn told(item: &Item) -> mb_coop::Item {
    mb_coop::Item {
        id: record_text(item.record),
        name: item.name.clone(),
        count: item.count,
        quest: item.quest,
        money: item.record == money(),
    }
}

/// Os itens que a sala dá ou tira. O que não é um item deste jogo recusa todos.
pub fn heard(items: &[mb_coop::Item]) -> Result<Vec<Item>, String> {
    let one = |i: &mb_coop::Item| {
        let hex = i.id.strip_prefix("0x");
        let record = hex.and_then(|h| u64::from_str_radix(h, 16).ok());
        let record = record.filter(|r| (1..=0xFF_FFFF_FFFF).contains(r));
        let record = record.ok_or_else(|| format!("item inválido: {}", i.id))?;
        Ok(Item {
            record,
            name: i.name.clone(),
            count: i.count,
            quest: i.quest,
        })
    };
    items.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_que_e_saque() {
        assert!(is_loot("Wea_Handgun", false) && is_loot("Gen_Junk", false));
        assert!(!is_loot("Wea_Handgun", true));
        assert!(!is_loot("Wea_Fists", false) && !is_loot("Cyb_Launcher", false));
    }

    #[test]
    fn o_item_vai_e_volta() {
        let cash = Item {
            record: money(),
            count: 50,
            ..Item::default()
        };
        assert!(told(&cash).money);
        assert_eq!(heard(&[told(&cash)]).unwrap(), std::slice::from_ref(&cash));
        for bad in ["Skyrim.esm|0x0F", "0x0", ""] {
            let bad = mb_coop::Item {
                id: bad.into(),
                ..told(&cash)
            };
            assert!(heard(&[told(&cash), bad]).is_err());
        }
    }
}

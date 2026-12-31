//! O que os scripts sabem de um item: as categorias comuns a todos os jogos, a partir do tipo do Cyberpunk.

/// `gamedataItemType` → as categorias de `InventoryItem.kinds`. Vazio = nenhuma serve.
pub fn kinds(item_type: &str) -> &'static [&'static str] {
    const MELEE: &[&str] = &["weapon", "melee"];
    const RANGED: &[&str] = &["weapon", "ranged"];
    let (family, name) = item_type.split_once('_').unwrap_or((item_type, ""));
    match (family, name) {
        ("Wea", "Axe") => &["weapon", "melee", "axe"],
        ("Wea", "Katana" | "Sword" | "LongBlade") => &["weapon", "melee", "sword"],
        (
            "Wea",
            "Chainsword" | "Fists" | "Hammer" | "Knife" | "Machete" | "Melee" | "OneHandedClub"
            | "ShortBlade" | "TwoHandedClub",
        ) => MELEE,
        ("Wea", _) => RANGED,
        ("Con", "Ammo") => &["ammo"],
        ("Con", "Edible") => &["food"],
        ("Con", "Inhaler" | "Injector" | "LongLasting") => &["potion"],
        ("Gad", "Grenade") => &["throwable"],
        ("Clo", _) => &["armor"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categorias() {
        assert_eq!(kinds("Wea_Katana"), ["weapon", "melee", "sword"]);
        assert_eq!(kinds("Wea_Fists"), ["weapon", "melee"]);
        assert_eq!(kinds("Wea_SniperRifle"), ["weapon", "ranged"]);
        assert_eq!(kinds("Con_Inhaler"), ["potion"]);
        assert_eq!(kinds("Clo_Head"), ["armor"]);
        assert!(kinds("Gen_Junk").is_empty() && kinds("Cyberware").is_empty());
    }
}

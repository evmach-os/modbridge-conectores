//! O inimigo que um amigo acertou sente o golpe também aqui: o jogo só faz isso com os tiros da pessoa daqui. A vida quem muda é a sala;
//! aqui só vem o susto, que os outros jogos copiam como qualquer movimento dele.

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::name::number;
use mb_re_types::object::{Family, Slot, function, some};
use mb_re_types::virtuals;

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Hash = extern "system-unwind" fn(Object, Object) -> u32;
type Apply = extern "system-unwind" fn(Object, Object, u32, bool) -> bool;

const HEAD: &str = "chainsaw.EnemyHeadUpdater";
const DRIVER: &str = "chainsaw.EnemyHeadActionDriver";

/// Ele já sabe o que está fazendo? Logo que nasce, ainda não, e perguntar derruba o jogo (visto com o Brutamontes).
pub struct Acting {
    foe: Slot,
    foes: Family,
    state: Slot,
}

impl Acting {
    pub fn find(types: &Db) -> Result<Self, String> {
        const FOE: &str = "chainsaw.EnemyBaseContext";
        Ok(Self {
            foe: Slot::of(
                types,
                "chainsaw.CharacterDriver",
                "<Context>k__BackingField",
            )?,
            foes: Family::of(types, FOE)?,
            state: Slot::of(types, FOE, "<ActionState>k__BackingField")?,
        })
    }

    pub fn is(&self, driver: Object) -> bool {
        let foe = self.foe.get(driver).filter(|foe| self.foes.has(*foe));
        foe.and_then(|foe| self.state.get(foe)).is_some()
    }
}

/// O cambaleio que todo inimigo tem. Visto no jogo: solta quem ele segura.
const STAGGER: u32 = number("StunSmall");

pub struct Calls {
    head: Get,
    heads: Family,
    driver: Get,
    drivers: Family,
    acting: Acting,
    doing: Number,
    /// Agarrando alguém, já ferido ou caindo: o jogo termina isso primeiro.
    busy: Vec<i32>,
    attack: Option<i32>,
    /// O número de `getWinceActionHash` na tabela da classe: cada inimigo tem o seu susto.
    wince: i16,
    apply: Apply,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        let kinds = types.constants("chainsaw.character.ActionCategory");
        let attack = kinds.iter().find(|(name, _)| name == "Attack");
        let attack = attack.map(|(_, n)| *n as i32);
        let busy = kinds.into_iter().filter(|(name, _)| stays(name));
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                head: function(types, "chainsaw.CharacterContext", "get_HeadUpdater", &[])?,
                heads: Family::of(types, HEAD)?,
                driver: function(types, HEAD, "get_ActionDriver", &[])?,
                drivers: Family::of(types, DRIVER)?,
                acting: Acting::find(types)?,
                doing: function(types, DRIVER, "get_CurrentActionCategory", &[])?,
                attack,
                busy: busy.map(|(_, n)| n as i32).collect(),
                wince: types
                    .slot(HEAD, "getWinceActionHash")
                    .ok_or("não achei o susto")?,
                apply: function(
                    types,
                    DRIVER,
                    "forceApplyAction",
                    &["System.UInt32", "System.Boolean"],
                )?,
            })
        }
    }

    /// Ele está no meio de um golpe?
    pub fn attacks(&self, c: Object, who: Object) -> bool {
        let head = some((self.head)(c, who)).filter(|h| self.heads.has(*h));
        let driver = head.and_then(|h| some((self.driver)(c, h)));
        let driver = driver.filter(|d| self.drivers.has(*d) && self.acting.is(*d));
        driver.is_some_and(|d| Some((self.doing)(c, d)) == self.attack)
    }

    /// `None` = ele não pode se assustar agora. `frees` = ele segura a pessoa que um amigo ajudou: o golpe o faz soltar, como faria no jogo.
    pub fn wince(&self, c: Object, who: Object, frees: bool) -> Option<()> {
        let head = some((self.head)(c, who)).filter(|h| self.heads.has(*h))?;
        let driver = some((self.driver)(c, head));
        let driver = driver.filter(|d| self.drivers.has(*d) && self.acting.is(*d))?;
        if !frees && self.busy.contains(&(self.doing)(c, driver)) {
            return None;
        }
        // O susto de quem segura alguém é aceito e não o faz soltar (visto no jogo): só o cambaleio solta.
        let hash = if frees {
            STAGGER
        } else {
            let (_, at) = virtuals::entry(head, self.wince)?;
            // SAFETY: é a função que o banco diz ter este número, na classe de que todas estas descendem.
            let wince = unsafe { std::mem::transmute::<usize, Hash>(at as usize) };
            Some(wince(c, head)).filter(|h| *h != 0)?
        };
        (self.apply)(c, driver, hash, true).then_some(())
    }
}

fn stays(category: &str) -> bool {
    matches!(category, "Grapple" | "Damage" | "Die")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stagger_is_the_one_seen_in_the_game() {
        assert_eq!(STAGGER, 3_678_863_348);
    }

    #[test]
    fn who_grabs_or_falls_finishes_first() {
        assert!(["Grapple", "Damage", "Die"].iter().all(|n| stays(n)));
        assert!(!["General", "Attack", "Extra"].iter().any(|n| stays(n)));
    }
}

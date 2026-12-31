//! A lanterna de cada um, vista pelos outros. O jogo a cria na mão de um personagem com uma função que serve a qualquer um: a do amigo
//! nasce assim, quando a dele está acesa no jogo dele.

use std::time::{Duration, Instant};

use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{function, some};

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type By = extern "system-unwind" fn(Object, Object, i32) -> Object;
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Create = extern "system-unwind" fn(Object, Object, i32, bool, bool);
type Destroy = extern "system-unwind" fn(Object, Object, i32);

/// O número dela entre os acessórios (`chainsaw.AccessoryID`).
const LAMP: i32 = 1;
/// O jogo leva um instante para criá-la ou tirá-la: não pedir a cada quadro.
const EVERY: Duration = Duration::from_millis(700);
const LIT: &str = "lanterna";

/// Vai junto do que o corpo faz.
pub fn word() -> &'static str {
    LIT
}

pub fn read(what: &str) -> bool {
    what.split(' ').any(|p| p == LIT)
}

pub struct Calls {
    head: Get,
    light: Get,
    lit: Is,
    driver: Get,
    held: By,
    create: Create,
    destroy: Destroy,
    #[cfg(debug_assertions)]
    force: [extern "system-unwind" fn(Object, Object, bool); 2],
}

/// A de um amigo.
#[derive(Default)]
pub struct Lamp {
    pub lit: bool,
    asked: Option<Instant>,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const DRIVER: &str = "chainsaw.CharacterHeadAccessoryDriver";
        const HEAD: &str = "chainsaw.CharacterHeadUpdater";
        const ID: &str = "chainsaw.AccessoryID";
        const BOOL: &str = "System.Boolean";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                head: function(types, "chainsaw.CharacterContext", "get_HeadUpdater", &[])?,
                light: function(types, "chainsaw.PlayerHeadUpdater", "get_IESLight", &[])?,
                lit: function(types, "via.render.Light", "get_Enabled", &[])?,
                driver: function(types, HEAD, "get_AccessoryDriver", &[])?,
                held: function(types, DRIVER, "getObject", &[ID])?,
                create: function(types, DRIVER, "requestCreate", &[ID, BOOL, BOOL])?,
                destroy: function(types, DRIVER, "requestDestroy", &[ID])?,
                #[cfg(debug_assertions)]
                force: [
                    function(
                        types,
                        "chainsaw.PlayerBaseContext",
                        "setLightAreaState",
                        &[],
                    )?,
                    function(
                        types,
                        "chainsaw.PlayerBaseContext",
                        "requestHandLightForceSwitch",
                        &[],
                    )?,
                ],
            })
        }
    }

    /// Só para as provas: quem joga aqui pega a dele, como num lugar escuro.
    #[cfg(debug_assertions)]
    pub fn force(&self, c: Object, me: Object, lit: bool) {
        self.force.iter().for_each(|f| f(c, me, lit));
    }

    /// A de quem joga aqui ilumina agora? Vale no monitor e em VR, em que ela pode estar guardada e apagada.
    pub fn is_lit(&self, c: Object, me: Object) -> bool {
        let Some(head) = some((self.head)(c, me)) else {
            return false;
        };
        self.has(c, head) && some((self.light)(c, head)).is_some_and(|l| (self.lit)(c, l))
    }

    fn has(&self, c: Object, head: Object) -> bool {
        let driver = some((self.driver)(c, head));
        driver.is_some_and(|d| some((self.held)(c, d, LAMP)).is_some())
    }

    /// Um quadro do amigo `who`: a dele aparece ou some. `shown` = o corpo dele está à vista.
    pub fn follow(&self, c: Object, who: Object, lamp: &mut Lamp, shown: bool) -> Option<()> {
        let wanted = lamp.lit && shown;
        let head = some((self.head)(c, who))?;
        if self.has(c, head) == wanted || lamp.asked.is_some_and(|at| at.elapsed() < EVERY) {
            return None;
        }
        lamp.asked = Some(Instant::now());
        let driver = some((self.driver)(c, head))?;
        if wanted {
            (self.create)(c, driver, LAMP, true, true);
        } else {
            (self.destroy)(c, driver, LAMP);
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lamp_is_told_among_the_moves() {
        assert!(read(&format!("0:1.2.0.0.0 canhoto {}", word())));
        assert!(!read("0:1.2.0.0.0 lanternas a:5"));
    }
}

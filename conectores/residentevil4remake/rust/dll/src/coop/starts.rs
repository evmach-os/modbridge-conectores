//! Acionar a cena que um amigo acionou, pelo mesmo caminho: o gatilho do jogo (o lugar pisado, a porta, o botão) que a tem presa. Assim vão
//! junto a porta que se abre, as marcas da história e tudo o mais que o gatilho faz, e não só a imagem.

use std::sync::{Mutex, PoisonError};

use mb_coop::{SceneId as Which, scene_key as key};
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list::array;
use mb_re_types::object::{Family, Slot, function, some, text};
use mb_re_types::words::Words;

use super::tell;

const SETTINGS: [(&str, &str); 2] = [
    ("chainsaw.ClapperboardSettings", "DemoData"),
    ("chainsaw.ClapperboardSequenceSettings", "DemoDatas"),
];
const TRIGGER: &str = "chainsaw.InteractTrigger";
const MANAGER: &str = "chainsaw.InteractManager";
/// O pedido de acionar um gatilho, e a classe de cima dele.
const FORCE: &str = "chainsaw.InteractTriggerActivated.ForceAct";
const ACT: &str = "chainsaw.InteractTriggerActivated.WorkAct";
const OBJECT: &str = "via.GameObject";

type Scene = extern "system-unwind" fn(Object) -> Object;
type All = extern "system-unwind" fn(Object, Object, Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Enable = extern "system-unwind" fn(Object, Object, Object, Object, bool) -> bool;
type Done = extern "system-unwind" fn(Object, Object) -> bool;
type Create = extern "system-unwind" fn(Object, Object) -> Object;
type Setup = extern "system-unwind" fn(Object, Object, Object, i32, i32);
type Target = extern "system-unwind" fn(Object, Object, Object, Object);
type Exec = extern "system-unwind" fn(Object, Object, Object);

/// Um componente que liga cenas a gatilhos.
struct Kind {
    class: String,
    /// Dentro do componente, a lista; dentro dela, os itens.
    list: Slot,
    items: Slot,
    /// Num item, a cena ou as cenas, e o gatilho.
    demo: Slot,
    trigger: Slot,
    several: bool,
}

pub struct Starts {
    kinds: Vec<Kind>,
    data: Slot,
    /// De cada tipo de cena: o número do tipo, a classe do pedido e onde está o número da cena.
    cameras: [(i32, Family, Slot); 2],
    /// Só um lugar pisado ou um botão se aciona daqui. O que pede um item continua com a pessoa, e o que a história dispara vem com ela.
    pressed: Family,
    uses: Family,
    /// A última coisa dita, para não repetir a cada tentativa.
    said: Mutex<String>,
    scene: Scene,
    all: All,
    owner: Get,
    name: Get,
    body: Get,
    enable: Enable,
    done: Done,
    create: Create,
    setup: Setup,
    target: Target,
    manager: Scene,
    exec: Exec,
    words: Words,
}

impl Starts {
    pub fn find(types: &Db) -> Result<Self, String> {
        let kind = |(class, demo): (&str, &str)| {
            let param = format!("{class}.Param");
            Ok::<_, String>(Kind {
                class: class.into(),
                list: Slot::of(types, class, "_Params")?,
                items: Slot::of(types, "chainsaw.OptionSettings`1", "_Params")?,
                demo: Slot::of(types, &param, demo)?,
                trigger: Slot::of(types, &param, "<BindTriggerRef>k__BackingField")?,
                several: demo.ends_with('s'),
            })
        };
        let camera = |number: i32, name: &str, id: &str| {
            let class = format!("chainsaw.ClapperboardMediator.{name}");
            Ok::<_, String>((
                number,
                Family::of(types, &class)?,
                Slot::of(types, &class, id)?,
            ))
        };
        const DATA: &str = "chainsaw.ClapperboardMediator.CameraDataContainer";
        const USER: &str = "chainsaw.collision.GimmickSensorUserData";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                kinds: SETTINGS.into_iter().map(kind).collect::<Result<_, _>>()?,
                data: Slot::of(types, DATA, "_Data")?,
                cameras: [
                    camera(1, "CameraTimeline", "ID")?,
                    camera(2, "CameraMovie", "MovieID")?,
                ],
                pressed: Family::of(types, "chainsaw.InteractTriggerActivated")?,
                uses: Family::of(types, "chainsaw.InteractTriggerUseItem")?,
                said: Mutex::default(),
                scene: function(types, "via.SceneManager", "get_CurrentScene", &[])?,
                all: function(types, "via.Scene", "findComponents", &["System.Type"])?,
                owner: function(types, TRIGGER, "get_Owner", &[])?,
                name: function(types, OBJECT, "get_Name", &[])?,
                body: function(
                    types,
                    "chainsaw.CharacterContext",
                    "get_BodyGameObject",
                    &[],
                )?,
                enable: function(
                    types,
                    TRIGGER,
                    "checkEnable",
                    &[OBJECT, USER, "System.Boolean"],
                )?,
                done: function(types, TRIGGER, "hasDone", &[])?,
                create: function(
                    types,
                    "System.Activator",
                    "CreateInstance",
                    &["System.Type"],
                )?,
                setup: function(
                    types,
                    ACT,
                    "setup",
                    &[
                        TRIGGER,
                        "chainsaw.InteractTrigger.TargetType",
                        "chainsaw.InteractManager.WorkIndex",
                    ],
                )?,
                target: function(types, ACT, "applyTarget", &[OBJECT, USER])?,
                manager: function(types, MANAGER, "get_Instance", &[])?,
                exec: function(types, MANAGER, "requestExecForce", &[FORCE])?,
                words: Words::find(types)?,
            })
        }
    }

    fn say(&self, what: String) {
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        if *said != what {
            tell(&what);
            *said = what;
        }
    }

    fn which(&self, demo: Object) -> Option<Which> {
        let camera = self.data.get(demo)?;
        let (number, _, id) = self.cameras.iter().find(|(_, is, _)| is.has(camera))?;
        Some((*number, ProcessMemory.u32(id.at(camera)?)?.cast_signed()))
    }

    /// Os gatilhos carregados que têm esta cena. Procura na cena inteira: só quando ela vai ser acionada.
    fn triggers(&self, c: Object, which: Which) -> Vec<Object> {
        let Some(scene) = some((self.scene)(c)) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for kind in &self.kinds {
            let all = (self.words.class(c, &kind.class))
                .and_then(|class| some((self.all)(c, scene, class)))
                .map(array)
                .unwrap_or_default();
            let items = (all.into_iter().filter_map(some))
                .filter_map(|one| kind.items.get_generic(kind.list.get(one)?))
                .flat_map(array)
                .filter_map(some);
            for item in items {
                let Some(demo) = kind.demo.get(item) else {
                    continue;
                };
                let demos = if kind.several {
                    array(demo)
                } else {
                    vec![demo]
                };
                let mut demos = demos.into_iter().filter_map(some);
                if demos.any(|demo| self.which(demo).is_some_and(|has| shows(has, which)))
                    && let Some(trigger) = kind.trigger.get(item)
                    && self.pressed.has(trigger)
                    && !self.uses.has(trigger)
                    && !found.contains(&trigger)
                {
                    found.push(trigger);
                }
            }
        }
        found
    }

    /// O mesmo que `InteractUtility.requestExecTrigger`, que só acha o gatilho pelo nome, e muitos não têm.
    fn press(&self, c: Object, trigger: Object, me: Object) -> Option<()> {
        let manager = some((self.manager)(c))?;
        let act = some((self.create)(c, self.words.class(c, FORCE)?))?;
        (self.setup)(c, act, trigger, 0, 0);
        (self.target)(c, act, me, std::ptr::null_mut());
        (self.exec)(c, manager, act);
        Some(())
    }

    /// Pede ao jogo que `who` acione a cena `which`. O jogo confere as condições dele antes; se não deixar, nada acontece.
    pub fn fire(&self, c: Object, who: Object, which: Which) {
        let Some(me) = some((self.body)(c, who)) else {
            return;
        };
        let none = std::ptr::null_mut();
        let found = self.triggers(c, which);
        if found.is_empty() {
            self.say(format!("{}: não achei o gatilho dela", key(which)));
        }
        for trigger in found {
            let owner = some((self.owner)(c, trigger));
            let called = owner.and_then(|owner| text((self.name)(c, owner)));
            let called = called.unwrap_or_default();
            if !(self.done)(c, trigger)
                && (self.enable)(c, trigger, me, none, false)
                && self.press(c, trigger, me).is_some()
            {
                self.say(format!(
                    "{}: acionada junto com o amigo ({called})",
                    key(which)
                ));
                return;
            }
            self.say(format!(
                "{}: o jogo não deixou acionar ({called})",
                key(which)
            ));
        }
    }
}

/// A cena que o gatilho guarda é a que o amigo espera? Muitos a guardam como filme, e o jogo a mostra como a linha do tempo de mesmo número
/// (`mva153` e `csa153` são a 10153).
fn shows(has: Which, wanted: Which) -> bool {
    has == wanted || (has.0 == 2 && wanted == (1, has.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_film_is_the_scene_of_the_same_number() {
        assert!(shows((2, 10_153), (1, 10_153)));
        assert!(shows((2, 10_153), (2, 10_153)) && shows((1, 10_008), (1, 10_008)));
        assert!(!shows((2, 10_154), (1, 10_153)) && !shows((1, 10_153), (2, 10_153)));
    }
}

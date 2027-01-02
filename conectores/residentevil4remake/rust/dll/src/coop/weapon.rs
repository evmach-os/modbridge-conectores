//! A arma na mão do amigo: só a aparência dela, um objeto nosso com o modelo do jogo, preso na mão como a de quem joga. E os movimentos que
//! vêm com ela: cada arma traz os seus bancos, e os do amigo são os da arma dele, tenha quem joga aqui a mesma ou não.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::layers::Banks;
use mb_re_types::list::{array, by_number};
use mb_re_types::name::number as number_of;
use mb_re_types::object::{self, Family, Four, Slot, function, list, some, text};
use mb_re_types::words::Words;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type By = extern "system-unwind" fn(Object, Object, i32) -> Object;
type ByTwo = extern "system-unwind" fn(Object, Object, i32, i32) -> Object;
type Create = extern "system-unwind" fn(Object, Object, Object) -> Object;
type Hand = extern "system-unwind" fn(Object, Object, Object);
type End = extern "system-unwind" fn(Object, Object);
type Place = extern "system-unwind" fn(Object, Object, *const Four);
type Where = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;
type Switch = extern "system-unwind" fn(Object, Object, bool);
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Make = extern "system-unwind" fn(Object, Object, *const Four, Object) -> Object;
type Do = extern "system-unwind" fn(Object, Object);
/// O som, o lugar, de quem é, e o que não usamos: a espera, o tipo de aviso e os quatro avisos.
type Sound = extern "system-unwind" fn(
    Object,
    Object,
    u32,
    *const Four,
    Object,
    u32,
    i32,
    Object,
    Object,
    Object,
    Object,
);

const NAME: &str = "ModBridgeArma";
/// O clarão de uma arma, e o som dela.
const FLASH: &str = "chainsaw.EPVExpertMuzzleFlashCustom";
const GUN_SOUND: &str = "chainsaw.SoundGunContainer";
/// O personagem de quem se copia o lugar da arma na mão: Leon (`ch0_a0z0`).
const HERO: &str = "ch0_a0z0";
/// Quando quem joga aqui não tem a mesma: a pistola e a faca com que todos começam.
const PISTOL: i32 = 4000;
const KNIFE: i32 = 5000;
/// Filhos de um corpo que se olham.
const CHILDREN: usize = 64;
/// O molde de uma arma que quem joga aqui não tem: a do jogo, sem desenho e parada, presa ao corpo do amigo. Vai embora com ele.
const MOLD: &str = "ModBridgeMolde";
const ATTACHER: &str = "chainsaw.CharacterDynamicMotionBankAttacher";

/// `wp4000` → 4000. Vazio ou outra coisa = de mãos vazias.
pub fn number(hand: &str) -> Option<i32> {
    let n: i32 = hand.strip_prefix("wp")?.parse().ok()?;
    (1000..10_000).contains(&n).then_some(n)
}

/// É de fogo: tem para onde apontar.
pub fn is_gun(id: i32) -> bool {
    (PISTOL..KNIFE).contains(&id)
}

/// As que servem no lugar desta, da melhor para a pior.
fn instead(id: i32) -> [i32; 2] {
    // As de cinco mil são as de corte e de arremesso.
    [id, if id >= KNIFE { KNIFE } else { PISTOL }]
}

/// De onde vem a aparência da arma do amigo.
enum Lent {
    /// `chainsaw.Arms`, uma das de quem joga aqui.
    Mine(Object),
    /// O molde (`via.GameObject`).
    Mold(Object),
}

/// O que foi parar na mão do corpo.
pub struct Given {
    /// `via.Transform`.
    pub spot: Object,
    /// É mesmo a arma do amigo, e não a que fica no lugar dela.
    pub exact: bool,
}

/// O que diz que movimentos vêm com cada arma, e o que o jogo usa para criar uma.
struct Kit {
    attacher: Get,
    held: Get,
    lists: [Slot; 2],
    whose: Number,
    bank: Get,
    catalog: Get,
    all: Slot,
    /// O jogo guarda cada arma num `PrefabController`, que conta quem a usa e só a deixa carregada enquanto alguém usa.
    hold: Do,
    release: Do,
    ready: Is,
    prefab: Get,
    /// O que o catálogo guarda de cada arma, e o que há dentro disso.
    counters: Family,
    holders: Family,
    /// As que pedimos e ainda não vieram.
    asked: Mutex<HashSet<usize>>,
    make: Make,
    set_name: Hand,
    draw: Switch,
    update: Switch,
    /// O número da arma e o do nome dela: quem os põe é o `Equipment` de quem a tem, e o molde não é de ninguém.
    number: [Slot; 2],
    names: Vec<(String, i64)>,
}

impl Kit {
    fn find(types: &Db) -> Result<Self, String> {
        const PREFAB: &str = "via.Prefab";
        const HOLDER: &str = "share.PrefabController";
        const DATA: &str = "chainsaw.CharacterDynamicMotionBankAttacher.Data";
        const OBJECT: &str = "via.GameObject";
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                attacher: function(types, "chainsaw.Arms", "get_DynamicMotionBankAttacher", &[])?,
                held: function(types, "chainsaw.Equipment", "getEquipWeapon", &[])?,
                lists: [
                    Slot::of(types, ATTACHER, "_DataList")?,
                    Slot::of(types, ATTACHER, "_Datas")?,
                ],
                whose: function(types, DATA, "get_ID", &[])?,
                bank: function(types, DATA, "get_DynamicMotionBank", &[])?,
                catalog: function(types, "chainsaw.EquipmentManager", "get_WeaponCatalog", &[])?,
                all: Slot::of(types, "share.DictionaryCatalog`2", "_MergedCatalog")?,
                hold: function(types, HOLDER, "addRef", &[])?,
                release: function(types, HOLDER, "release", &[])?,
                ready: function(types, HOLDER, "get_Ready", &[])?,
                prefab: function(types, HOLDER, "get_Item", &[])?,
                counters: Family::of(types, "share.RefCounter`1")?,
                holders: Family::of(types, HOLDER)?,
                asked: Mutex::default(),
                make: function(types, PREFAB, "instantiate", &["via.vec3", "via.Folder"])?,
                set_name: function(types, OBJECT, "set_Name", &[])?,
                draw: function(types, OBJECT, "set_DrawSelf", &[])?,
                update: function(types, OBJECT, "set_UpdateSelf", &[])?,
                number: [
                    Slot::of(types, "chainsaw.Arms", "<WeaponID>k__BackingField")?,
                    Slot::of(types, "chainsaw.Arms", "<KeyHashWeaponID>k__BackingField")?,
                ],
                names: types.constants("chainsaw.WeaponID"),
            })
        }
    }
}

pub struct Calls {
    kit: Kit,
    head: Get,
    equipment: Get,
    arms: By,
    mesh_of: Get,
    mesh: Get,
    set_mesh: Hand,
    material: Get,
    set_material: Hand,
    manager: GetStatic,
    held: ByTwo,
    joint: Slot,
    spot: [Slot; 2],
    hero: i32,
    create: Create,
    add: Create,
    end: End,
    folder: Get,
    name: Get,
    owner: Get,
    transform: Get,
    child: Get,
    next: Get,
    parent: Hand,
    parent_joint: Hand,
    place: Place,
    turn: Place,
    at: Where,
    words: Words,
    shot: Shot,
    fit: Result<Fit, String>,
}

/// O que prende a mão esquerda de quem joga na arma. O corpo de um amigo é de um policial, e não tem isto.
struct Fit {
    updater: Get,
    people: Family,
    driver: Slot,
    kind: Slot,
    rate: Slot,
}

impl Fit {
    /// `PlayerBodyWeaponArmFitDriver.CorrectionType.Weapon`; os outros levam a mão a um gesto, às costas ou a nada.
    const TO_WEAPON: u32 = 0;

    fn find(types: &Db) -> Result<Self, String> {
        const BODY: &str = "chainsaw.PlayerBodyUpdater";
        const DRIVER: &str = "chainsaw.PlayerBodyWeaponArmFitDriver";
        Ok(Self {
            // SAFETY: a assinatura é a que o banco diz, no formato do motor.
            updater: unsafe {
                function(types, "chainsaw.CharacterContext", "get_BodyUpdater", &[])?
            },
            people: Family::of(types, BODY)?,
            driver: Slot::of(types, BODY, "<WeaponArmFitDriver>k__BackingField")?,
            kind: Slot::of(types, DRIVER, "correctionType")?,
            rate: Slot::of(types, DRIVER, "<correctionRate>k__BackingField")?,
        })
    }

    fn read(&self, c: Object, me: Object) -> Option<f32> {
        let body = some((self.updater)(c, me)).filter(|u| self.people.has(*u))?;
        let driver = self.driver.get(body)?;
        let rate = f32::from_bits(ProcessMemory.u32(self.rate.at(driver)?)?);
        let holds = ProcessMemory.u32(self.kind.at(driver)?)? == Self::TO_WEAPON;
        (holds && rate.is_finite()).then(|| rate.clamp(0.0, 1.0))
    }
}

/// O tiro, visto e ouvido.
struct Shot {
    guns: Family,
    sound: Get,
    sounds: Family,
    /// O número do som do tiro desta arma.
    which: Slot,
    trigger: Sound,
    part: Create,
    ready: Slot,
    setup: Do,
    /// De quem é o clarão: é na arma dele que ele sai.
    owner: Slot,
    play: Do,
}

impl Shot {
    fn find(types: &Db) -> Result<Self, String> {
        const SOUND: [&str; 9] = [
            "System.UInt32",
            "via.vec3",
            "via.GameObject",
            "System.UInt32",
            "via.simplewwise.CallbackType",
            "System.Action`1",
            "System.Action`1",
            "System.Action`1",
            "System.Action`1",
        ];
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                guns: Family::of(types, "chainsaw.Gun")?,
                sound: function(types, "chainsaw.Gun", "get_WwiseContainer", &[])?,
                sounds: Family::of(types, GUN_SOUND)?,
                which: Slot::of(types, GUN_SOUND, "_TriggerShot")?,
                trigger: function(types, "soundlib.SoundContainer", "trigger", &SOUND)?,
                part: function(types, "via.GameObject", "getComponent", &["System.Type"])?,
                ready: Slot::of(types, FLASH, "_Setuped")?,
                setup: function(types, FLASH, "setup", &[])?,
                owner: Slot::of(types, FLASH, "Owner")?,
                play: function(types, FLASH, "play", &[])?,
            })
        }
    }
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const OBJECT: &str = "via.GameObject";
        const SPOT: &str = "via.Transform";
        const MESH: &str = "via.render.Mesh";
        const GUNS: &str = "chainsaw.EquipmentManager";
        const PARAM: &str = "chainsaw.WeaponEquipParam";
        let kinds = types.constants("chainsaw.CharacterKindID").into_iter();
        let hero = kinds.into_iter().find(|(name, _)| name == HERO);
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                kit: Kit::find(types)?,
                head: function(types, "chainsaw.CharacterContext", "get_HeadUpdater", &[])?,
                equipment: function(types, "chainsaw.PlayerHeadUpdater", "get_Equipment", &[])?,
                arms: function(types, "chainsaw.Equipment", "getWeapon", &[])?,
                mesh_of: function(types, "chainsaw.Arms", "get_Mesh", &[])?,
                mesh: function(types, MESH, "getMesh", &[])?,
                set_mesh: function(types, MESH, "setMesh", &[])?,
                material: function(types, MESH, "get_Material", &[])?,
                set_material: function(types, MESH, "set_Material", &[])?,
                manager: function(types, GUNS, "get_Instance", &[])?,
                held: function(types, GUNS, "getWeaponEquipParam", &[])?,
                joint: Slot::of(types, PARAM, "ParentJointName")?,
                spot: [
                    Slot::of(types, PARAM, "LocalPosition")?,
                    Slot::of(types, PARAM, "LocalRotation")?,
                ],
                hero: hero.ok_or("sem o tipo do Leon")?.1 as i32,
                create: function(types, OBJECT, "create", &["System.String", "via.Folder"])?,
                add: function(types, OBJECT, "createComponent", &["System.Type"])?,
                end: function(types, OBJECT, "destroy", &[])?,
                folder: function(types, OBJECT, "get_Folder", &[])?,
                name: function(types, OBJECT, "get_Name", &[])?,
                owner: function(types, "via.Component", "get_GameObject", &[])?,
                transform: function(types, OBJECT, "get_Transform", &[])?,
                child: function(types, SPOT, "get_Child", &[])?,
                next: function(types, SPOT, "get_Next", &[])?,
                parent: function(types, SPOT, "set_Parent", &[])?,
                parent_joint: function(types, SPOT, "set_ParentJoint", &[])?,
                place: function(types, SPOT, "set_LocalPosition", &[])?,
                turn: function(types, SPOT, "set_LocalRotation", &[])?,
                at: function(types, SPOT, "get_Position", &[])?,
                shot: Shot::find(types)?,
                words: Words::find(types)?,
                fit: Fit::find(types).inspect_err(|why| {
                    super::tell(&format!("a mão esquerda do amigo fica solta: {why}"));
                }),
            })
        }
    }

    /// O nosso objeto, achado de novo a cada vez: o jogo pode tê-lo levado embora com o corpo.
    fn ours(&self, c: Object, body: Object, called: &str) -> Option<Object> {
        let spot = some((self.transform)(c, body))?;
        let first = some((self.child)(c, spot));
        let mut all = std::iter::successors(first, |s| some((self.next)(c, *s))).take(CHILDREN);
        all.find_map(|s| {
            let object = some((self.owner)(c, s))?;
            let name = text((self.name)(c, object))?;
            (name == called).then_some(object)
        })
    }

    pub fn drop(&self, c: Object, body: Object) {
        if let Some(old) = self.ours(c, body, NAME) {
            (self.end)(c, old);
        }
    }

    /// A arma na mão de quem joga aqui (`via.Transform`).
    pub fn in_hand(&self, c: Object, me: Object) -> Option<Object> {
        let kept = some((self.equipment)(c, some((self.head)(c, me))?))?;
        let arms = some((self.kit.held)(c, kept))?;
        some((self.transform)(c, some((self.owner)(c, arms))?))
    }

    /// Com que força o jogo prende a mão esquerda de quem joga na arma, por cima da animação: 0 = solta, como na recarga e na troca.
    pub fn grip(&self, c: Object, me: Object) -> f32 {
        self.fit
            .as_ref()
            .map_or(0.0, |f| f.read(c, me).unwrap_or(0.0))
    }

    /// Prova: a arma na mão de quem joga (`via.Transform`) e a na mão do corpo de um amigo.
    #[cfg(debug_assertions)]
    pub fn both(&self, c: Object, me: Object, body: Object) -> [Option<Object>; 2] {
        let theirs = || some((self.transform)(c, self.ours(c, body, NAME)?));
        [self.in_hand(c, me), theirs()]
    }

    /// Uma arma de quem joga aqui (`chainsaw.Arms`).
    fn mine(&self, c: Object, me: Object, id: i32) -> Option<Object> {
        let mine = some((self.equipment)(c, some((self.head)(c, me))?))?;
        some((self.arms)(c, mine, id))
    }

    /// A arma que empresta a aparência da `id`: a mesma, de quem joga aqui ou do próprio jogo, ou a que fica no lugar dela.
    fn lent(&self, c: Object, me: Object, body: Object, id: i32) -> Option<(i32, Lent)> {
        let mine = |id| self.mine(c, me, id).map(|arms| (id, Lent::Mine(arms)));
        mine(id)
            .or_else(|| Some((id, Lent::Mold(self.mold(c, body, id)?))))
            .or_else(|| instead(id).into_iter().find_map(mine))
    }

    /// O molde desta arma. O jogo o carrega sem parar nada: até lá, `None`.
    fn mold(&self, c: Object, body: Object, id: i32) -> Option<Object> {
        let (kit, called) = (&self.kit, format!("{MOLD}{id}"));
        if let Some(old) = self.ours(c, body, &called) {
            return Some(old);
        }
        let all = some((kit.catalog)(c, some((self.manager)(c))?))?;
        let all = kit.all.get_generic(all)?;
        let all = by_number(all).into_iter();
        let (_, entry) = all.into_iter().find(|(n, _)| *n == id as u32)?;
        // O catálogo conta quem registrou cada uma; dentro disso está quem a carrega. Outro tipo de objeto, num ou noutro, derrubaria o jogo.
        let inside = object::inside(c, entry, &kit.counters, kit.prefab, &kit.holders);
        let Some(holder) = inside else {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                super::tell(&format!(
                    "o catálogo de armas mudou: {id} não é o que eu esperava"
                ))
            });
            return None;
        };
        let mut asked = kit.asked.lock().unwrap_or_else(PoisonError::into_inner);
        if asked.insert(holder.addr()) {
            (kit.hold)(c, holder);
        }
        if !(kit.ready)(c, holder) {
            return None;
        }
        let prefab = some((kit.prefab)(c, holder))?;
        let name = self.words.text(c, &called)?;
        let spot = some((self.transform)(c, body))?;
        let mut at = Four([0.0; 4]);
        (self.at)(&mut at, c, spot);
        // Num arquivo à parte: se o jogo cair, a última linha diz em que passo.
        #[cfg(debug_assertions)]
        let step = |what: &str| crate::carry::note(format!("molde {id}: {what}"));
        #[cfg(not(debug_assertions))]
        let step = |_: &str| ();
        step("criar");
        let made = some((kit.make)(c, prefab, &at, (self.folder)(c, body)))?;
        // A cópia já não depende dela.
        (kit.release)(c, holder);
        asked.remove(&holder.addr());
        step("esconder");
        // Antes de tudo: nem se vê, nem faz nada.
        (kit.draw)(c, made, false);
        step("parar");
        (kit.update)(c, made, false);
        step("nomear");
        (kit.set_name)(c, made, name);
        step("numerar");
        // Como em `setWeaponParent`. Sem isto, o que sai dela (a granada) não acha o seu ataque.
        let called = kit.names.iter().find(|(_, n)| *n == i64::from(id));
        if let (Some(arms), Some((called, _))) = (self.part(c, made, "chainsaw.Arms"), called) {
            for (slot, n) in kit.number.iter().zip([id as u32, number_of(called)]) {
                let at = slot.at(arms);
                _ = at.is_some_and(|at| ProcessMemory.write(at, &n.to_le_bytes()));
            }
        }
        step("prender");
        (self.parent)(c, some((self.transform)(c, made))?, spot);
        step("pronto");
        super::tell(&format!("molde da arma {id} criado"));
        Some(made)
    }

    fn part(&self, c: Object, object: Object, class: &str) -> Option<Object> {
        some((self.shot.part)(c, object, self.words.class(c, class)?))
    }

    /// Os bancos que esta arma põe no Leon.
    fn moves_of(&self, c: Object, arms: &Lent) -> Vec<Object> {
        let kit = &self.kit;
        let from = match arms {
            Lent::Mine(arms) => some((kit.attacher)(c, *arms)),
            Lent::Mold(object) => self.part(c, *object, ATTACHER),
        };
        let Some(from) = from else { return Vec::new() };
        // A lista só é montada quando a arma acorda; o conjunto é o que veio do arquivo.
        let [made, saved] = kit.lists.each_ref().map(|slot| slot.get(from));
        let mut all = made.map(list).unwrap_or_default();
        if all.is_empty() {
            all = saved.map(array).unwrap_or_default();
        }
        let ours = all.into_iter().filter_map(some);
        let ours = ours.filter(|d| (kit.whose)(c, *d) == self.hero);
        ours.filter_map(|d| some((kit.bank)(c, d))).collect()
    }

    /// Os movimentos do corpo de um amigo com a arma `id` na mão. Os da arma de quem joga aqui não valem para ele.
    pub fn banks(&self, c: Object, me: Object, body: Object, id: Option<i32>) -> Banks {
        let held = || {
            let mine = some((self.equipment)(c, some((self.head)(c, me))?))?;
            some((self.kit.held)(c, mine))
        };
        let lent = id.and_then(|id| self.lent(c, me, body, id));
        Banks {
            weapon: lent.map_or_else(Vec::new, |(_, arms)| self.moves_of(c, &arms)),
            not: held().map_or_else(Vec::new, |arms| self.moves_of(c, &Lent::Mine(arms))),
            ..Banks::default()
        }
    }

    /// A arma na mão de `body` dispara: o som e o clarão, sem bala. Diz qual dos dois saiu.
    pub fn fire(&self, c: Object, me: Object, body: Object, id: i32) -> Option<[bool; 2]> {
        let ours = self.ours(c, body, NAME)?;
        let gun = |arms: Object| Some(arms).filter(|a| self.shot.guns.has(*a));
        let mine = |id| self.mine(c, me, id).and_then(gun);
        // A que quem joga aqui não tem soa e brilha pelo molde dela; só o que o molde não der sai da que fica no lugar.
        let mold = || {
            let object = self.ours(c, body, &format!("{MOLD}{id}"))?;
            self.part(c, object, "chainsaw.Gun").and_then(gun)
        };
        let own = mine(id).or_else(mold);
        let other = || instead(id).into_iter().find_map(mine);
        let does = |what: &dyn Fn(Object) -> Option<()>| {
            let exact = own.and_then(what);
            exact.or_else(|| other().and_then(what)).is_some()
        };
        own.or_else(other)?;
        Some([
            does(&|arms| self.sound(c, arms, ours)),
            does(&|arms| self.flash(c, arms, ours)),
        ])
    }

    fn sound(&self, c: Object, arms: Object, ours: Object) -> Option<()> {
        let shot = &self.shot;
        let from = some((shot.sound)(c, arms)).filter(|s| shot.sounds.has(*s))?;
        let which = ProcessMemory
            .u32(shot.which.at(from)?)
            .filter(|n| *n != 0)?;
        let mut at = Four([0.0; 4]);
        (self.at)(&mut at, c, some((self.transform)(c, ours))?);
        let none = std::ptr::null_mut();
        (shot.trigger)(c, from, which, &at, ours, 0, 0, none, none, none, none);
        Some(())
    }

    /// O clarão é da arma de quem joga aqui: por um instante, o dono dela é a do amigo.
    fn flash(&self, c: Object, arms: Object, ours: Object) -> Option<()> {
        let shot = &self.shot;
        let flash = self.part(c, some((self.owner)(c, arms))?, FLASH)?;
        if ProcessMemory.u8(shot.ready.at(flash)?)? == 0 {
            (shot.setup)(c, flash);
        }
        let at = shot.owner.at(flash).filter(|at| at.is_multiple_of(8))?;
        let mine = ProcessMemory.ptr(at)?;
        let owner: *mut u64 = std::ptr::with_exposed_provenance_mut(at as usize);
        // SAFETY: é o campo do dono, que acabou de ser lido. Ele volta ao que era antes de o jogo seguir, e assim ninguém ganha nem perde
        // um dono.
        unsafe { owner.write(ours.expose_provenance() as u64) };
        (shot.play)(c, flash);
        // SAFETY: o mesmo campo, com o que estava nele.
        unsafe { owner.write(mine) };
        Some(())
    }

    /// Põe na mão de `body` a arma `id`, com o modelo do jogo. `None` = ele ainda não a tem carregada.
    pub fn give(&self, c: Object, me: Object, body: Object, id: i32) -> Option<Given> {
        self.drop(c, body);
        let (lent, arms) = self.lent(c, me, body, id)?;
        let (exact, id) = (lent == id, lent);
        let from = match arms {
            Lent::Mine(arms) => some((self.mesh_of)(c, arms))?,
            Lent::Mold(object) => self.part(c, object, "via.render.Mesh")?,
        };
        let (mesh, material) = (some((self.mesh)(c, from))?, some((self.material)(c, from))?);
        let param = some((self.held)(c, some((self.manager)(c))?, id, self.hero))?;
        let joint = self.joint.get(param)?;
        let four = |slot: &Slot| {
            let bytes = ProcessMemory.array::<16>(slot.at(param)?)?;
            let part = |i: usize| f32::from_le_bytes([0, 1, 2, 3].map(|n| bytes[i * 4 + n]));
            Some(Four([0, 1, 2, 3].map(part)))
        };
        let [at, turn] = [four(&self.spot[0])?, four(&self.spot[1])?];

        let name = self.words.text(c, NAME)?;
        let class = self.words.class(c, "via.render.Mesh")?;
        let made = some((self.create)(c, name, (self.folder)(c, body)))?;
        let look = some((self.add)(c, made, class))?;
        (self.set_mesh)(c, look, mesh);
        (self.set_material)(c, look, material);
        let spot = some((self.transform)(c, made))?;
        (self.parent)(c, spot, some((self.transform)(c, body))?);
        (self.parent_joint)(c, spot, joint);
        (self.place)(c, spot, &at);
        (self.turn)(c, spot, &turn);
        Some(Given { spot, exact })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_names_its_weapon() {
        assert_eq!(number("wp4000"), Some(4000));
        for empty in ["", "wp-1", "wp", "sm1_100", "wp99999"] {
            assert_eq!(number(empty), None, "{empty}");
        }
    }

    #[test]
    fn a_weapon_i_do_not_have_becomes_the_common_one() {
        assert_eq!(instead(4400), [4400, PISTOL]);
        assert_eq!(instead(5001), [5001, KNIFE]);
    }
}

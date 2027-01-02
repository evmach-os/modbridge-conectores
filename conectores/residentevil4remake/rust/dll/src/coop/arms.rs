//! O que os inimigos têm nas mãos: a dinamite e a garrafa acesas, e a mão vazia de quem arremessou ou perdeu a arma. O jogo que move o
//! inimigo conta; nos outros a inteligência dele está parada, e a arma é posta, acesa, apagada e tirada pelas funções do próprio jogo.
//!
//! O tiro na dinamite: o jogo de quem atirou a estoura e avisa. Quem move o inimigo a estoura também, pela mesma função que o tiro chama,
//! e essa explosão só fere quem joga ali: nos inimigos, o dano já foi contado por quem atirou ([`shells`]).
//!
//! Vale para a família `Ch1c0` (os aldeões, os fanáticos e os soldados), a única em que o jogo acende armas na mão.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mb_coop::Held;
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Family, Slot, function, some};
use mb_re_types::virtuals;
use mb_re_types::words::Words;

use super::{shells, tell};
use crate::link::{Being, Is, Remake};

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type With = extern "system-unwind" fn(Object, Object, Object) -> Object;
type Do = extern "system-unwind" fn(Object, Object);
type DoTo = extern "system-unwind" fn(Object, Object, bool);
type IsIt = extern "system-unwind" fn(Object, Object, bool) -> bool;
type Burst = extern "system-unwind" fn(Object, Object, u32);
type Equip = extern "system-unwind" fn(Object, Object, u32, u32, bool, bool);

const HEAD: &str = "chainsaw.Ch1c0HeadUpdaterCommon";
const BODY: &str = "chainsaw.Ch1c0BodyUpdaterCommon";
const WHO: &str = "chainsaw.Ch1c0ContextCommon";
const EQUIPMENT: &str = "chainsaw.Equipment";
const DYNAMITE: &str = "chainsaw.Wp5806Updater";

/// `WeaponID` das que um tiro estoura: a dinamite e as duas garrafas. É o que `notifyWeaponDamage` aceita.
const BURSTS: [u32; 3] = [5806, 5814, 5831];
/// `EquipType.Main`.
const MAIN: u32 = 0;

const LOOK: Duration = Duration::from_millis(100);
/// O que sumiu da mão aqui pode ser um golpe daqui que a sala ainda vai contar: só se devolve a arma depois disto.
const SETTLES: Duration = Duration::from_secs(1);
/// A arma leva uns quadros para carregar.
const AGAIN: Duration = Duration::from_secs(3);
const TRIES: u8 = 3;
/// Sem notícia por este tempo, vale o daqui.
const OLD: Duration = Duration::from_secs(10);
/// O pavio da cópia não acaba sozinho: quem diz quando ela estoura é o jogo que move o inimigo. Solto, ele volta a ter um pavio curto.
const NEVER_S: f32 = 1e9;
const SOON_S: f32 = 3.0;

/// Só isto é preciso para dizer e acertar o que há na mão. O resto falta sozinho: sem o fogo, a mão vazia ainda aparece, e o contrário.
pub struct Calls {
    heads: Family,
    get_head: Get,
    get_equipment: Get,
    main: Slot,
    /// O número de `equipWeapon`: cria a arma que faltar.
    equip: i16,
    drop: Do,
    off: Result<Off, String>,
    fire: Result<Fire, String>,
    burst: Result<Shot, String>,
}

/// A outra mão.
struct Off {
    contexts: Family,
    arm: Slot,
    drop: Do,
}

/// O `bool` destas: verdadeiro = a arma principal; falso = a da outra mão.
struct Fire {
    lit: IsIt,
    light: DoTo,
    put_out: DoTo,
    weapon: extern "system-unwind" fn(Object, Object, bool) -> Object,
    part: With,
    fuse: Slot,
    words: Words,
}

/// O que o tiro na arma chama.
struct Shot {
    bodies: Family,
    get_body: Get,
    burst: Burst,
}

const PERSON: &str = "chainsaw.CharacterContext";

impl Off {
    fn find(types: &Db) -> Result<Self, String> {
        Ok(Self {
            contexts: Family::of(types, WHO)?,
            arm: Slot::of(types, WHO, "<subEquipWeaponID>k__BackingField")?,
            // SAFETY: a assinatura é a que o banco diz, no formato do motor.
            drop: unsafe { function(types, HEAD, "unequipmentSubWeapon", &[])? },
        })
    }
}

impl Fire {
    fn find(types: &Db) -> Result<Self, String> {
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                lit: function(types, HEAD, "isIgnitedWeapon", &[])?,
                light: function(types, HEAD, "weaponIgnite", &[])?,
                put_out: function(types, HEAD, "weaponExtinguishing", &[])?,
                weapon: function(types, HEAD, "getWeaponObj", &[])?,
                part: function(types, "via.GameObject", "getComponent", &["System.Type"])?,
                fuse: Slot::of(types, DYNAMITE, "explosionTimer")?,
                words: Words::find(types)?,
            })
        }
    }

    /// O pavio da dinamite na mão. `None` = não é dinamite.
    fn fuse(&self, c: Object, head: Object) -> Option<u64> {
        let weapon = some((self.weapon)(c, head, true))?;
        let part = some((self.part)(c, weapon, self.words.class(c, DYNAMITE)?))?;
        self.fuse.at(part)
    }
}

impl Shot {
    fn find(types: &Db) -> Result<Self, String> {
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                bodies: Family::of(types, BODY)?,
                get_body: function(types, PERSON, "get_BodyUpdater", &[])?,
                burst: function(types, BODY, "notifyWeaponDamage", &[])?,
            })
        }
    }
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        let equip = types.slot(EQUIPMENT, "equipWeapon");
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                heads: Family::of(types, HEAD)?,
                get_head: function(types, PERSON, "get_HeadUpdater", &[])?,
                get_equipment: function(types, HEAD, "get_Equipment", &[])?,
                main: Slot::of(types, EQUIPMENT, "_EquipWeaponID")?,
                equip: equip.ok_or("não achei equipWeapon")?,
                drop: function(types, HEAD, "unequipmentMainWeapon", &[])?,
                off: Off::find(types),
                fire: Fire::find(types),
                burst: Shot::find(types),
            })
        }
    }

    pub fn lacks(&self) -> Vec<String> {
        let none = |what: &str, why: Option<&String>| why.map(|why| format!("{what}: {why}"));
        let all = [
            none("a outra mão dos inimigos não vai", self.off.as_ref().err()),
            none(
                "a arma acesa dos inimigos não vai",
                self.fire.as_ref().err(),
            ),
            none(
                "o tiro na dinamite não chega ao outro jogo",
                self.burst.as_ref().err(),
            ),
        ];
        all.into_iter().flatten().collect()
    }

    fn head(&self, c: Object, who: Object) -> Option<Object> {
        some((self.get_head)(c, who)).filter(|h| self.heads.has(*h))
    }

    fn equipment(&self, c: Object, head: Object) -> Option<Object> {
        some((self.get_equipment)(c, head))
    }

    fn read(&self, c: Object, b: &Being) -> Option<Held> {
        let head = self.head(c, b.who)?;
        let number = |slot: &Slot, of: Object| ProcessMemory.u32(slot.at(of)?);
        let arm = |id: Option<u32>| id.filter(|id| *id as i32 > 0);
        let main = arm(number(&self.main, self.equipment(c, head)?));
        let off = self.off.as_ref().ok().filter(|o| o.contexts.has(b.who));
        let arms = [main, arm(off.and_then(|o| number(&o.arm, b.who)))];
        let fire = self.fire.as_ref().ok();
        let is_lit = |n: usize| fire.is_some_and(|f| (f.lit)(c, head, n == 0));
        let lit = [0, 1].map(|n| arms[n].is_some() && is_lit(n));
        Some(Held {
            foe: b.code,
            arms,
            lit,
        })
    }

    fn equip(&self, c: Object, head: Object, id: u32) -> Option<()> {
        let equipment = self.equipment(c, head)?;
        let (_, at) = virtuals::entry(equipment, self.equip)?;
        // SAFETY: o banco diz que é a função deste número, com esta assinatura.
        let equip = unsafe { std::mem::transmute::<usize, Equip>(at as usize) };
        // Como o próprio jogo rearma um inimigo (`reloadWeapon`).
        equip(c, equipment, MAIN, id, true, true);
        Some(())
    }

    /// O que um tiro na arma faz. Falso = não há na mão nada que estoure.
    fn burst(&self, c: Object, b: &Being, held: &Held) -> bool {
        let Ok(shot) = &self.burst else { return false };
        let body = some((shot.get_body)(c, b.who)).filter(|o| shot.bodies.has(*o));
        let mut arms = held.arms.into_iter().flatten();
        let arm = arms.find(|id| BURSTS.contains(id));
        let Some((body, arm)) = body.zip(arm) else {
            return false;
        };
        (shot.burst)(c, body, arm);
        true
    }
}

/// O que um amigo disse de um inimigo.
struct Want {
    held: Held,
    told: Instant,
    /// Desde quando falta a arma aqui, e quando e quantas vezes ela foi pedida.
    lacks: Option<Instant>,
    asked: Option<Instant>,
    tries: u8,
    /// Nas provas: vale mesmo que nenhum outro jogo o mova.
    forced: bool,
}

#[derive(Default)]
pub struct Arms {
    wants: HashMap<u32, Want>,
    looked: Option<Instant>,
    here: Vec<Held>,
    #[cfg(debug_assertions)]
    last: String,
}

impl Arms {
    /// O que um amigo disse que este inimigo tem nas mãos. Fica guardado até ele aparecer aqui.
    pub fn told(&mut self, held: &Held) {
        let now = Instant::now();
        let want = self.wants.entry(held.foe).or_insert(Want {
            held: *held,
            told: now,
            lacks: None,
            asked: None,
            tries: 0,
            forced: false,
        });
        if want.held != *held {
            (want.lacks, want.asked, want.tries) = (None, None, 0);
        }
        (want.held, want.told) = (*held, now);
    }

    /// As mãos dos inimigos daqui, na última leitura. `leads` = é este jogo que o move e o conta.
    pub fn held(&self, leads: impl Fn(u32) -> bool) -> Vec<Held> {
        let all = self.here.iter().filter(|h| leads(h.foe));
        all.copied().collect()
    }

    pub fn end(&mut self) {
        *self = Self::default();
    }

    /// Um quadro. `follows` = outro jogo move este inimigo.
    pub fn step(
        &mut self,
        game: &Remake,
        calls: &Calls,
        all: &[Being],
        follows: impl Fn(u32) -> bool,
    ) {
        let (c, now) = (game.context(), Instant::now());
        let foe = |id: u32| all.iter().find(|b| b.code == id && b.is == Is::Foe);
        for id in shells::bursts_asked() {
            let found = foe(id).filter(|_| !follows(id));
            let held = found.and_then(|b| Some((b, calls.read(c, b)?)));
            let done = held.is_some_and(|(b, held)| {
                shells::soften(id);
                calls.burst(c, b, &held)
            });
            tell(&format!(
                "arma: o amigo acertou a de {id:#x}; estourou aqui: {done}"
            ));
        }
        #[cfg(debug_assertions)]
        self.prove(game, calls, all);
        if self.looked.is_some_and(|at| now - at < LOOK) {
            return;
        }
        self.looked = Some(now);
        self.here.clear();
        self.wants.retain(|_, want| now - want.told < OLD);
        for b in all.iter().filter(|b| b.is == Is::Foe) {
            let alive = || game.life(b).is_some_and(|l| l[0] > 0);
            let Some(held) = calls.read(c, b).filter(|_| alive()) else {
                continue;
            };
            self.here.push(held);
            let Some(head) = calls.head(c, b.who) else {
                continue;
            };
            let want = self.wants.get_mut(&b.code);
            let want = want.filter(|want| want.forced || follows(b.code));
            if held.lit[0]
                && let Ok(fire) = &calls.fire
                && let Some(at) = fire.fuse(c, head)
            {
                let left = ProcessMemory.u32(at).map_or(0.0, f32::from_bits);
                let new = match want.is_some() {
                    true => NEVER_S,
                    false if left > NEVER_S / 10.0 => SOON_S,
                    false => left,
                };
                if new != left {
                    ProcessMemory.write(at, &new.to_le_bytes());
                }
            }
            if let Some(want) = want {
                want.apply(c, calls, head, &held, now);
            }
        }
    }
}

impl Want {
    /// Uma mudança de cada vez: a mão primeiro, e o fogo quando a arma já for a mesma.
    fn apply(&mut self, c: Object, calls: &Calls, head: Object, here: &Held, now: Instant) {
        let (id, want) = (here.foe, self.held);
        // A que estourou com um tiro daqui: quem move o inimigo ainda não soube.
        if shells::burst_here(id) {
            return;
        }
        let drops = [Some(calls.drop), calls.off.as_ref().ok().map(|o| o.drop)];
        for (n, drop) in drops.into_iter().enumerate() {
            let Some(drop) = drop else { continue };
            // O gerador da cópia pode estar nesta arma: ela sai da mão logo depois de o pedido ser feito, como no jogo.
            if want.arms[n].is_none() && here.arms[n].is_some() && !shells::awaits(id) {
                drop(c, head);
                tell(&format!(
                    "arma: {id:#x} ficou sem {:?} na mão {n}",
                    here.arms[n]
                ));
            }
        }
        if let Some(arm) = want.arms[0].filter(|arm| here.arms[0] != Some(*arm)) {
            let lacks = *self.lacks.get_or_insert(now);
            let waits = self.asked.is_some_and(|at| now - at < AGAIN);
            if now - lacks >= SETTLES && !waits && self.tries < TRIES {
                (self.asked, self.tries) = (Some(now), self.tries + 1);
                calls.equip(c, head, arm);
                tell(&format!(
                    "arma: {id:#x} recebe a {arm}, no lugar de {:?} (vez {})",
                    here.arms[0], self.tries
                ));
            }
            return;
        }
        (self.lacks, self.tries) = (None, 0);
        let Ok(fire) = &calls.fire else { return };
        for n in 0..2 {
            if want.arms[n].is_none() || want.arms[n] != here.arms[n] || want.lit[n] == here.lit[n]
            {
                continue;
            }
            match want.lit[n] {
                true => (fire.light)(c, head, n == 0),
                false => (fire.put_out)(c, head, n == 0),
            }
            tell(&format!(
                "arma: {id:#x} {} a {:?}, como no outro jogo",
                if want.lit[n] { "acendeu" } else { "apagou" },
                want.arms[n]
            ));
        }
    }
}

#[cfg(debug_assertions)]
impl Arms {
    /// As provas, por `arma-dele.txt`, ao lado do arquivo de `MODBRIDGE_PERGUNTA`. Vale para o inimigo mais perto que tem mãos destas, e uma vez
    /// cada vez que o texto muda (um número no fim o repete):
    /// - `armar 5806`: recebe a dinamite (5814 e 5831, as garrafas);
    /// - `acender` e `apagar`;
    /// - `estourar daqui`: como um tiro de quem joga; `estourar amigo`: como se a sala dissesse que foi o amigo;
    /// - `receber 5806 1`: como se outro jogo o movesse e dissesse que ele tem esta, acesa (1) ou não (0); `receber - 0` = mão vazia;
    /// - `mostrar`.
    fn prove(&mut self, game: &Remake, calls: &Calls, all: &[Being]) {
        let text = if super::has_beside("arma-dele.txt") {
            crate::carry::written("arma-dele.txt")
        } else {
            String::new()
        };
        if text == self.last {
            return;
        }
        self.last.clone_from(&text);
        let c = game.context();
        let Some(me) = all.iter().find(|b| b.is == Is::Player) else {
            return;
        };
        let mine = game.place(me).0;
        let gap = |b: &Being| {
            let at = game.place(b).0;
            (0..3).map(|i| (at[i] - mine[i]).powi(2)).sum::<f32>()
        };
        let foes = all.iter().filter(|b| b.is == Is::Foe);
        let foes = foes.filter(|b| game.life(b).is_some_and(|l| l[0] > 0));
        let foes = foes.filter_map(|b| Some((gap(b), b, calls.read(c, b)?)));
        let Some((gap, b, held)) = foes.min_by(|a, b| a.0.total_cmp(&b.0)) else {
            return tell("arma-dele: nenhum inimigo destes por perto");
        };
        let Some(head) = calls.head(c, b.who) else {
            return;
        };
        let words: Vec<_> = text.split_whitespace().collect();
        let n = usize::from(held.arms[0].is_none());
        match words.as_slice() {
            ["armar", id, ..] => {
                let id = id.parse().ok();
                id.and_then(|id| calls.equip(c, head, id));
            }
            ["acender", ..] => {
                if let Ok(fire) = &calls.fire {
                    (fire.light)(c, head, n == 0);
                }
            }
            ["apagar", ..] => {
                if let Ok(fire) = &calls.fire {
                    (fire.put_out)(c, head, n == 0);
                }
            }
            ["estourar", "daqui", ..] => _ = calls.burst(c, b, &held),
            ["estourar", "amigo", ..] => shells::ask_burst(b.code),
            ["receber", id, lit, ..] => {
                let arms = [id.parse().ok(), held.arms[1]];
                let lit = [*lit == "1", held.lit[1]];
                let foe = b.code;
                self.told(&Held { foe, arms, lit });
                if let Some(want) = self.wants.get_mut(&foe) {
                    want.forced = true;
                }
            }
            _ => {}
        }
        tell(&format!(
            "arma-dele: «{}» em {:#x}, a {:.1} m; tinha {held:?}",
            text.trim(),
            b.code,
            gap.sqrt()
        ));
    }
}

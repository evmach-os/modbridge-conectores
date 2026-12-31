//! Quem está preso em quem. No jogo, todo golpe que prende dois (o agarrão, a facada fatal, a mordida) é uma ação do inimigo, que leva o corpo do
//! outro junto. Por isso basta ler o que o inimigo que segura a pessoa daqui faz, e pedir a mesma ação ao mesmo inimigo, com o corpo do amigo,
//! no outro jogo: a regra é uma só para todos, e o que o jogo não aceitar vai para o registro.

use mb_coop::Grab;
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Family, function, some};

use crate::link::{Being, Is};

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Asks = extern "system-unwind" fn(Object, Object) -> bool;
type Fits = extern "system-unwind" fn(Object, Object, Object) -> bool;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Hash = extern "system-unwind" fn(Object, Object) -> u32;
type Grapple = extern "system-unwind" fn(Object, Object, Object, u32);

const HEAD: &str = "chainsaw.EnemyHeadUpdater";
const DRIVER: &str = "chainsaw.EnemyHeadActionDriver";
const WHO: &str = "chainsaw.CharacterContext";

/// Até onde se procura o inimigo que agarrou o amigo, a partir do corpo dele.
pub const REACH_M: f32 = 4.0;

pub struct Calls {
    head: Get,
    heads: Family,
    driver: Get,
    drivers: Family,
    body: Get,
    kind: Number,
    doing: Hash,
    category: Number,
    /// A ação é do inimigo: foi ele quem agarrou. As outras que prendem são golpes da pessoa nele.
    grapple: i32,
    /// Apanhando: a pessoa o aparou, ou o acertou.
    hurt: i32,
    holds: Asks,
    target: Get,
    fits: Fits,
    ask: Grapple,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        let kinds = types.constants("chainsaw.character.ActionCategory");
        let number = |name: &str| {
            let found = kinds.iter().find(|(n, _)| n == name);
            found.map(|(_, n)| *n as i32).ok_or("não achei as ações")
        };
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                head: function(types, WHO, "get_HeadUpdater", &[])?,
                heads: Family::of(types, HEAD)?,
                driver: function(types, HEAD, "get_ActionDriver", &[])?,
                drivers: Family::of(types, DRIVER)?,
                body: function(types, WHO, "get_BodyGameObject", &[])?,
                kind: function(types, WHO, "get_KindID", &[])?,
                doing: function(types, DRIVER, "get_CurrentAction", &[])?,
                category: function(types, DRIVER, "get_CurrentActionCategory", &[])?,
                grapple: number("Grapple")?,
                hurt: number("Damage")?,
                holds: function(types, WHO, "get_TargetJacked", &[])?,
                target: function(types, WHO, "get_GrappleTarget", &[])?,
                fits: function(types, HEAD, "checkGrappleEnableGroundCondition", &[])?,
                ask: function(types, HEAD, "requestGrapple", &[])?,
            })
        }
    }

    fn head(&self, c: Object, foe: Object) -> Option<Object> {
        some((self.head)(c, foe)).filter(|h| self.heads.has(*h))
    }

    fn driver(&self, c: Object, foe: Object) -> Option<Object> {
        some((self.driver)(c, self.head(c, foe)?)).filter(|d| self.drivers.has(*d))
    }

    /// Este inimigo está preso ao corpo de `who`?
    pub fn holds(&self, c: Object, foe: Object, who: Object) -> bool {
        // O alvo continua anotado depois de soltar: sozinho, não prova nada.
        (self.holds)(c, foe)
            && some((self.target)(c, foe))
                .is_some_and(|to| some((self.body)(c, who)).is_some_and(|b| b == to))
    }

    /// Quem está preso à pessoa daqui, e em quê.
    pub fn of(&self, c: Object, all: &[Being], me: Object) -> Option<Grab> {
        let mut foes = all.iter().filter(|b| b.is == Is::Foe);
        let of = foes.find(|b| self.holds(c, b.who, me))?;
        let foe = of.who;
        let driver = self.driver(c, foe)?;
        Some(Grab {
            number: (self.doing)(c, driver),
            kind: self.kind(c, foe),
            holds: (self.category)(c, driver) != self.grapple,
            who: Some(of.code),
        })
    }

    /// Ele agarrou `who`? Um golpe da pessoa nele não conta.
    pub fn grabs(&self, c: Object, foe: Object, who: Object) -> bool {
        let grapple = |d| (self.category)(c, d) == self.grapple;
        self.holds(c, foe, who) && self.driver(c, foe).is_some_and(grapple)
    }

    pub fn kind(&self, c: Object, foe: Object) -> u32 {
        (self.kind)(c, foe).unsigned_abs()
    }

    /// Ele cambaleia, ou apanha?
    pub fn is_hurt(&self, c: Object, foe: Object) -> bool {
        (self.driver(c, foe)).is_some_and(|d| (self.category)(c, d) == self.hurt)
    }

    /// Pede ao jogo que prenda os dois. `None` = o chão não serve, ou ele não aceitou.
    pub fn start(&self, c: Object, foe: Object, friend: Object, grab: Grab) -> Option<()> {
        // O golpe da pessoa num inimigo não se pede assim: o jogo cai.
        let head = self.head(c, foe).filter(|_| !grab.holds)?;
        let body = some((self.body)(c, friend))?;
        (self.fits)(c, head, body).then(|| (self.ask)(c, head, body, grab.number))
    }
}

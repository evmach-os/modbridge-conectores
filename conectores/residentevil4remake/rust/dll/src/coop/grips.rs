//! Quem está preso em quem. No jogo, todo golpe que prende dois (o agarrão, a facada fatal, a mordida) é uma ação do inimigo, que leva o corpo do
//! outro junto. Por isso basta ler o que o inimigo que segura a pessoa daqui faz, e pedir a mesma ação ao mesmo inimigo, com o corpo do amigo,
//! no outro jogo: a regra é uma só para todos, e o que o jogo não aceitar vai para o registro.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};

use mb_coop::Grab;
use mb_loader::hooks::InlineHook;
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::name::number;
use mb_re_types::object::{Family, function, some};

use super::hurt::Acting;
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
const PLAYER: &str = "chainsaw.PlayerBaseContext";

type Hide = extern "system-unwind" fn(Object, Object, i32);

static HIDE: AtomicUsize = AtomicUsize::new(0);
static HOOK: Mutex<Option<InlineHook>> = Mutex::new(None);
static TOLD: AtomicBool = AtomicBool::new(false);

/// O jogo esconde a arma das costas de quem foi agarrado. O movimento procura o jogador preso e não confere se achou: o corpo do amigo não é
/// um jogador, e o jogo caía (visto em 31/12/2026). Sem jogador, não há arma dele para esconder.
extern "system-unwind" fn hide(c: Object, player: Object, what: i32) {
    if some(player).is_none() {
        if !TOLD.swap(true, Relaxed) {
            super::tell("o agarrado é o amigo, e não há arma do jogador para esconder");
        }
        return;
    }
    // SAFETY: a original foi guardada antes do gancho, com esta assinatura.
    let real = unsafe { std::mem::transmute::<usize, Hide>(HIDE.load(Acquire)) };
    real(c, player, what);
}

/// Sem isto, nenhum amigo é preso a um inimigo: melhor não aparecer preso do que derrubar o jogo.
fn hook(types: &Db) -> Result<(), String> {
    let mut hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    if hook.is_some() {
        return Ok(());
    }
    let target = types.address(PLAYER, "requestMountWeaponDispOff", &[])? as usize;
    // SAFETY: a assinatura é a que o banco diz; o jogo e esta DLL não são descarregados.
    unsafe {
        let mut ours = InlineHook::new(target, hide as Hide as usize).map_err(|e| e.to_string())?;
        HIDE.store(ours.trampoline(), Release);
        ours.install().map_err(|e| e.to_string())?;
        *hook = Some(ours);
    }
    Ok(())
}

/// Os golpes da pessoa num inimigo. O jogo põe a facada em quem está caído na mesma categoria dos agarrões do inimigo: só o nome a separa.
const BLOWS: [u32; 21] = [
    number("KnifeKill"),
    number("KnifeKill_Down"),
    number("KnifeKill_FaceDown"),
    number("KnifeKill_FaceUp"),
    number("KnifeKill_KneelDown"),
    number("KnifeKill_KneelDownBack"),
    number("KnifeKill_KneelDownFront"),
    number("KnifeKill_Stand"),
    number("StandKnifeKill"),
    number("DownKnifeKill"),
    number("StealthKnifeKill"),
    number("StealthKill"),
    number("StealthKill_A"),
    number("StealthKill_X"),
    number("BackStab"),
    number("BackStabDEBUWallHit"),
    number("BackStabDEBUWallHitBack"),
    number("MultiBackStab"),
    number("B2B"),
    number("KnifeFatal"),
    number("GrappleKnifeFatal"),
];

/// É golpe da pessoa, e não um agarrão do inimigo? Vale também para o que um amigo com uma versão antiga conta.
pub fn is_blow(grab: Grab) -> bool {
    grab.holds || BLOWS.contains(&grab.number)
}

/// Até onde se procura o inimigo que agarrou o amigo, a partir do corpo dele.
pub const REACH_M: f32 = 4.0;

pub struct Calls {
    head: Get,
    heads: Family,
    driver: Get,
    drivers: Family,
    acting: Acting,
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
        hook(types)?;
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
                acting: Acting::find(types)?,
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

    pub(super) fn head(&self, c: Object, foe: Object) -> Option<Object> {
        some((self.head)(c, foe)).filter(|h| self.heads.has(*h))
    }

    fn driver(&self, c: Object, foe: Object) -> Option<Object> {
        let driver = some((self.driver)(c, self.head(c, foe)?));
        driver.filter(|d| self.drivers.has(*d) && self.acting.is(*d))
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
        let grab = Grab {
            number: (self.doing)(c, driver),
            kind: self.kind(c, foe),
            holds: (self.category)(c, driver) != self.grapple,
            who: Some(of.code),
        };
        Some(Grab {
            holds: is_blow(grab),
            ..grab
        })
    }

    /// Ele agarrou `who`? Um golpe da pessoa nele não conta.
    pub fn grabs(&self, c: Object, foe: Object, who: Object) -> bool {
        let grapple =
            |d| (self.category)(c, d) == self.grapple && !BLOWS.contains(&(self.doing)(c, d));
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
        let head = self.head(c, foe).filter(|_| !is_blow(grab))?;
        let body = some((self.body)(c, friend))?;
        (self.fits)(c, head, body).then(|| (self.ask)(c, head, body, grab.number))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_the_gun_of_nobody_never_reaches_the_game() {
        // Sem o gancho posto, chamar a original seria saltar para o endereço 0.
        hide(std::ptr::null_mut(), std::ptr::null_mut(), 0);
        assert!(TOLD.load(Relaxed));
    }

    fn told(number: u32, holds: bool) -> Grab {
        Grab {
            number,
            kind: 200_000,
            holds,
            who: None,
        }
    }

    /// Visto em 31/12/2026: o amigo cravou a faca num inimigo caído de costas, o aviso veio como agarrão, e o jogo daqui parou.
    #[test]
    fn the_knife_on_the_fallen_is_never_a_grab() {
        assert!(is_blow(told(2_592_508_678, false)));
        // De bruços, de joelhos, por trás e pelas costas.
        for blow in [
            1_008_994_943,
            2_803_666_031,
            3_557_577_490,
            2_100_914_952,
            345_139_573,
            92_592_155,
        ] {
            assert!(is_blow(told(blow, false)), "{blow}");
        }
    }

    /// `Hold`, `HoldBack`, `HoldPlagaA` e `HoldPlagaB`: o inimigo é quem agarra.
    #[test]
    fn what_a_foe_does_is_still_a_grab() {
        for grab in [1_385_585_625, 2_810_108_931, 1_339_033_214, 2_573_262_179] {
            assert!(!is_blow(told(grab, false)), "{grab}");
        }
        assert!(is_blow(told(1, true)));
    }
}

//! A Ashley, no co-op ([`mb_coop::Ally`]): como ela está e a ordem de perto ou longe. O lugar e os movimentos dela seguem o caminho dos
//! inimigos ([`super::foes`]).

use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

use mb_coop::{Ally, AllyOrder, AllyState, captor};
use mb_loader::hooks::InlineHook;
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Family, function, some};

use crate::link::{Being, Is, Remake};

type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Ask = extern "system-unwind" fn(Object, Object) -> bool;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Order = extern "system-unwind" fn(Object, Object, i32);
type Check = extern "system-unwind" fn(Object, Object, u64) -> bool;
type Switch = extern "system-unwind" fn(Object, Object, bool);

const WHO: &str = "chainsaw.PartnerBaseContext";
const HEAD: &str = "chainsaw.PartnerHeadUpdater";
const PLACES: &str = "chainsaw.Npc.PositioningType";
const STATES: &str = "chainsaw.Npc.State";
/// Quem a põe no chão e a levanta.
const FALLS: &str = "chainsaw.PartnerNpcCautionWaitDriver";
const START: &str = "chainsaw.PartnerNpcCautionWaitDriver.StartAction";
const OPTION: &str = "chainsaw.PartnerNpcCautionWaitDriver.Option";
/// Quem decide, a cada quadro, se um inimigo pode levá-la.
const UNIT: &str = "chainsaw.PartnerNpcActionUpdaterUnit";

type Fall = extern "system-unwind" fn(Object, Object, i32, i32);
type Update = extern "system-unwind" fn(Object, Object);

/// A função do jogo, quem não pode ser levada aqui e por quantos quadros isso ainda vale: se a sala parar de dizer, o jogo volta a decidir.
static REAL: AtomicUsize = AtomicUsize::new(0);
static KEPT: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
static FRAMES: AtomicU32 = AtomicU32::new(0);
const KEPT_FRAMES: u32 = 30;
static AFTER: OnceLock<(Family, Switch)> = OnceLock::new();
static HOOK: Mutex<Option<InlineHook>> = Mutex::new(None);

/// O jogo refaz a permissão a cada quadro: o nosso não vem logo depois da conta dele.
extern "system-unwind" fn decided(c: Object, unit: Object) {
    // SAFETY: a original foi guardada antes do gancho, com esta assinatura.
    let real = unsafe { std::mem::transmute::<usize, Update>(REAL.load(Relaxed)) };
    real(c, unit);
    let left = FRAMES.try_update(Relaxed, Relaxed, |n| n.checked_sub(1));
    let who = KEPT.load(Relaxed);
    if let (Ok(_), Some((whos, let_carry))) = (left, AFTER.get())
        && whos.has(who)
    {
        let_carry(c, who, false);
    }
}

fn hook(types: &Db) -> Result<(), String> {
    let mut hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    if hook.is_some() {
        return Ok(());
    }
    // SAFETY: as assinaturas são as que o banco diz; o jogo e esta DLL não são descarregados.
    unsafe {
        let whos = Family::of(types, WHO)?;
        let let_carry = function(types, WHO, "set_IsPermitKidnapped", &[])?;
        _ = AFTER.set((whos, let_carry));
        let target = types.address(UNIT, "updateKidnapped", &[])? as usize;
        let mut ours =
            InlineHook::new(target, decided as Update as usize).map_err(|e| e.to_string())?;
        REAL.store(ours.trampoline(), Relaxed);
        ours.install().map_err(|e| e.to_string())?;
        *hook = Some(ours);
    }
    Ok(())
}

pub struct Calls {
    whos: Family,
    carried: Ask,
    hidden: Ask,
    follows: Ask,
    is: Check,
    /// `chainsaw.Npc.State.Down`.
    down: u64,
    /// O jogo deixa que a levem agora?
    may_carry: Ask,
    let_carry: Switch,
    place: Number,
    /// O lugar em que ela está manda na distância, e não quem joga: o jogo recusa a ordem e muda a dela sozinho.
    ruled: Ask,
    head: Get,
    heads: Family,
    order: Order,
    /// Quem a põe no chão, à espera de ajuda, e a levanta.
    falls: Get,
    fallers: Family,
    fallen: Ask,
    fall: Fall,
    rise: Update,
    to_ground: i32,
    no_option: i32,
    close: i32,
    open: i32,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        let value = |of: &str, name: &str| {
            let all = types.constants(of).into_iter();
            let found = all.into_iter().find(|(n, _)| n == name);
            let found = found.map(|(_, v)| v);
            found.ok_or_else(|| format!("não achei {of}.{name}"))
        };
        let down = value(STATES, "Down")?;
        if down <= 0 {
            return Err(format!("{STATES}.Down não é o que se esperava: {down}"));
        }
        hook(types)?;
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        unsafe {
            Ok(Self {
                whos: Family::of(types, WHO)?,
                carried: function(types, WHO, "get_IsKidnapped", &[])?,
                hidden: function(types, WHO, "get_IsUseHidingGimmick", &[])?,
                follows: function(types, WHO, "get_IsFollow", &[])?,
                is: function(types, WHO, "checkPartnerState", &[STATES])?,
                down: down as u64,
                may_carry: function(types, WHO, "get_IsPermitKidnapped", &[])?,
                let_carry: function(types, WHO, "set_IsPermitKidnapped", &[])?,
                place: function(types, WHO, "get_CurrentPositioningType", &[])?,
                ruled: function(types, WHO, "get_HasLevelPositioningType", &[])?,
                head: function(types, "chainsaw.CharacterContext", "get_HeadUpdater", &[])?,
                heads: Family::of(types, HEAD)?,
                order: function(types, HEAD, "setPositioningType", &[PLACES])?,
                falls: function(types, HEAD, "get_CautionWaitDriver", &[])?,
                fallers: Family::of(types, FALLS)?,
                fallen: function(types, FALLS, "get_IsInCautionState", &[])?,
                fall: function(types, FALLS, "requestCautionWait", &[START, OPTION])?,
                rise: function(types, FALLS, "finishCautionWaitRecovery", &[])?,
                to_ground: value(START, "Down")? as i32,
                no_option: value(OPTION, "None")? as i32,
                close: value(PLACES, "Close")? as i32,
                open: value(PLACES, "Open")? as i32,
            })
        }
    }

    pub fn state(&self, c: Object, who: Object) -> AllyState {
        if !self.whos.has(who) {
            return AllyState::Following;
        }
        // O pior primeiro: levada, ela também não segue ninguém.
        if (self.carried)(c, who) {
            AllyState::Carried
        } else if (self.is)(c, who, self.down)
            || self.faller(c, who).is_some_and(|d| (self.fallen)(c, d))
        {
            AllyState::Down
        } else if (self.hidden)(c, who) {
            AllyState::Hidden
        } else if (self.follows)(c, who) {
            AllyState::Following
        } else {
            AllyState::Waiting
        }
    }

    /// Quem acompanha a pessoa agora. O jogo tem um de cada vez.
    pub fn read(&self, game: &Remake, all: &[Being]) -> Option<Ally> {
        let c = game.context();
        let b = all.iter().find(|b| b.is == Is::Partner)?;
        if !self.whos.has(b.who) {
            return None;
        }
        let state = self.state(c, b.who);
        let place = (self.place)(c, b.who);
        let order = [(self.close, AllyOrder::Near), (self.open, AllyOrder::Away)];
        let captor = (state == AllyState::Carried).then(|| {
            let foes = all.iter().filter(|f| f.is == Is::Foe);
            let foes = foes.filter(|f| game.life(f).is_some_and(|l| l[0] > 0));
            let foes: Vec<_> = foes.map(|f| (f.code, game.place(f).0)).collect();
            captor(game.place(b).0, &foes)
        });
        Some(Ally {
            id: b.code,
            state,
            order: (order.iter().find(|(n, _)| *n == place).map(|(_, o)| *o))
                .filter(|_| !(self.ruled)(c, b.who)),
            captor: captor.flatten(),
            aboard: None,
        })
    }

    /// No jogo de um convidado ninguém a leva: isso só acontece no de quem hospeda. Verdadeiro = o jogo deixava, e é preciso devolver.
    pub fn keep(&self, c: Object, who: Object) -> bool {
        let is = self.whos.has(who);
        if is {
            KEPT.store(who, Relaxed);
            FRAMES.store(KEPT_FRAMES, Relaxed);
        }
        let may = is && (self.may_carry)(c, who);
        if may {
            (self.let_carry)(c, who, false);
        }
        may
    }

    pub fn give_back(&self, c: Object, who: Object) {
        FRAMES.store(0, Relaxed);
        if self.whos.has(who) {
            (self.let_carry)(c, who, true);
        }
    }

    fn faller(&self, c: Object, who: Object) -> Option<Object> {
        let head = some((self.head)(c, who)).filter(|h| self.heads.has(*h))?;
        some((self.falls)(c, head)).filter(|d| self.fallers.has(*d))
    }

    /// No chão, à espera de ajuda, ou de pé: os pedidos do próprio jogo, com o movimento e o botão de socorrer dele.
    pub fn lay(&self, c: Object, who: Object, down: bool) -> Option<()> {
        let driver = self.faller(c, who)?;
        if down {
            (self.fall)(c, driver, self.to_ground, self.no_option);
        } else {
            (self.rise)(c, driver);
        }
        Some(())
    }

    /// A ordem, do jeito que o jogo a guarda: sem botão, vale com controle, teclado ou headset.
    pub fn order(&self, c: Object, who: Object, order: AllyOrder) -> Option<()> {
        let head = some((self.head)(c, who)).filter(|h| self.heads.has(*h))?;
        let place = match order {
            AllyOrder::Near => self.close,
            AllyOrder::Away => self.open,
        };
        (self.order)(c, head, place);
        Some(())
    }
}

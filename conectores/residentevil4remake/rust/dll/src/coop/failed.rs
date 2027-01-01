//! O fim de jogo que o próprio jogo pede: o vagonete no trilho errado, o barco afundado pelo Del Lago, o tempo do jet ski, a Ashley morta ou
//! levada. Todos passam por `CharacterManager.requestGameOver(tipo, causa)`. O que é da missão vale para a sala ([`mb_coop::ends`]); o golpe ou a
//! armadilha que mata uma pessoa é só dela.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::hooks::InlineHook;
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{function, some};

const PEOPLE: &str = "chainsaw.CharacterManager";
const KIND: &str = "chainsaw.gui.GameOverGuiKind";
/// A causa que vale em qualquer trecho.
const COMMON: &str = "Player_Normal";
const CAUSE: &str = "chainsaw.gui.GameOverDefinition.GameOverCauseType";

type Ask = extern "system-unwind" fn(Object, Object, i32, u32);
type Is = extern "system-unwind" fn(Object, Object) -> bool;
type GetStatic = extern "system-unwind" fn(Object) -> Object;

static REAL: AtomicUsize = AtomicUsize::new(0);
static HOOK: Mutex<Option<InlineHook>> = Mutex::new(None);
/// Um pedido mais velho do que isto é de antes da sala: não se conta.
const FRESH: Duration = Duration::from_secs(2);
/// O último fim que o jogo pediu sozinho, e quando.
static ASKED: Mutex<Option<(i32, u32, Instant)>> = Mutex::new(None);
/// Este pedido é nosso, a mando de um amigo.
static OURS: AtomicBool = AtomicBool::new(false);

extern "system-unwind" fn ask(c: Object, people: Object, kind: i32, cause: u32) {
    if !OURS.load(Acquire) {
        *ASKED.lock().unwrap_or_else(PoisonError::into_inner) = Some((kind, cause, Instant::now()));
    }
    // SAFETY: a original foi guardada antes do gancho, com esta assinatura.
    let real = unsafe { std::mem::transmute::<usize, Ask>(REAL.load(Acquire)) };
    real(c, people, kind, cause);
}

pub struct Calls {
    people: GetStatic,
    over: Is,
    ask: Ask,
    /// Como se pede aqui o fim que veio de um amigo.
    common: (i32, u32),
    kinds: Vec<(String, i64)>,
    causes: Vec<(String, i64)>,
}

/// É da missão, e não de uma pessoa? O barco sem vida e o tempo do jet ski chegam como a morte comum: `aboard` = a pessoa está num veículo.
/// `Chf1` é o Del Lago.
fn is_mission(kind: &str, cause: &str, aboard: bool) -> bool {
    const WHOLE: [&str; 4] = ["NPC_", "GM_RailCar_", "EM_Chf1_", "Other_"];
    kind.starts_with("MissionFailed")
        || aboard && cause == COMMON
        || WHOLE.iter().any(|w| cause.starts_with(w))
}

fn number(all: &[(String, i64)], name: &str) -> Option<i64> {
    all.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
}

impl Calls {
    /// Põe o gancho, uma vez.
    pub fn find(types: &Db) -> Result<Self, String> {
        let (kinds, causes) = (types.constants(KIND), types.constants(CAUSE));
        let common = number(&kinds, "MissionFailed").zip(number(&causes, COMMON));
        let (kind, cause) = common.ok_or("não achei os motivos do fim de jogo")?;
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        let calls = unsafe {
            Self {
                people: function(types, PEOPLE, "get_Instance", &[])?,
                over: function(types, PEOPLE, "get_RequestedGameOver", &[])?,
                ask: function(types, PEOPLE, "requestGameOver", &[])?,
                common: (kind as i32, cause as u32),
                kinds,
                causes,
            }
        };
        let mut kept = HOOK.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.is_none() {
            // SAFETY: a assinatura é a que o banco diz; o jogo e esta DLL não são descarregados.
            unsafe {
                let mut hook = InlineHook::new(calls.ask as usize, ask as Ask as usize)
                    .map_err(|e| e.to_string())?;
                REAL.store(hook.trampoline(), Release);
                hook.install().map_err(|e| e.to_string())?;
                *kept = Some(hook);
            }
        }
        Ok(calls)
    }

    /// Os nomes. `None`: o jogo não tem um destes.
    fn named(&self, kind: i32, cause: u32) -> Option<[String; 2]> {
        let name = |all: &[(String, i64)], n: i64| {
            let found = all.iter().find(|(_, v)| *v == n);
            found.map(|(name, _)| name.clone())
        };
        Some([
            name(&self.kinds, kind.into())?,
            name(&self.causes, cause.into())?,
        ])
    }

    /// O fracasso da missão que o jogo daqui pediu desde a última vez.
    pub fn taken(&self, aboard: bool) -> Option<u64> {
        let (kind, cause, at) = ASKED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        (at.elapsed() < FRESH).then_some(())?;
        let [how, why] = self.named(kind, cause)?;
        if !is_mission(&how, &why, aboard) {
            super::tell(&format!("fim de jogo só daqui ({how}, {why})"));
            return None;
        }
        super::tell(&format!(
            "a missão fracassou aqui ({how}, {why}): os amigos recomeçam"
        ));
        Some(u64::from(kind as u32) << 32 | u64::from(cause))
    }

    pub fn is_over(&self, c: Object) -> bool {
        some((self.people)(c)).is_some_and(|people| (self.over)(c, people))
    }

    /// O fim, aqui, a mando de um amigo. O motivo dele só vai para o registro: o jogo escolhe a dica da tela pelo motivo e por quem está no
    /// capítulo, e cai quando os dois não combinam (visto em 01/01/2027: a morte da Ashley num trecho sem ela). A morte comum vale em todos.
    pub fn repeat(&self, c: Object, what: u64) {
        let (theirs, people) = (
            self.named((what >> 32) as i32, what as u32),
            some((self.people)(c)),
        );
        let (Some(theirs), Some(people)) = (theirs, people) else {
            return;
        };
        let (kind, cause) = self.common;
        OURS.store(true, Release);
        (self.ask)(c, people, kind, cause);
        OURS.store(false, Release);
        if (self.over)(c, people) {
            super::tell(&format!(
                "a missão fracassou no jogo de um amigo ({}): aqui também",
                theirs.join(", ")
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mission_is_of_all_and_a_death_is_of_one() {
        for (kind, cause) in [
            ("YouAreDead", "GM_RailCar_Derailment"),
            ("YouAreDead", "EM_Chf1_BoatHP0"),
            ("YouAreDead", "Other_Chp13Chf1EatPL"),
            ("MissionFailed", "NPC_Die"),
            ("MissionFailed_KidnapEV", "NPC_Kidnap"),
        ] {
            assert!(is_mission(kind, cause, false), "{cause}");
        }
        assert!(is_mission("YouAreDead", COMMON, true), "o barco afundou");
        for cause in [
            "Player_Normal",
            "Player_Beheaded",
            "EM_Chd4_GrappleBite",
            "GM_RollingStone",
        ] {
            assert!(!is_mission("YouAreDead", cause, false), "{cause}");
        }
    }
}

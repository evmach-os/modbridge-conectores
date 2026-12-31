//! As almas de quem é derrotado, com a sala do co-op aberta. O jogo as dá a quem está jogando quando o inimigo cai; aqui elas ficam
//! guardadas até a sala dizer de quem são (`mb-coop`), e são entregues pela função do próprio jogo, que mostra o ganho na tela.
//!
//! As de um chefe são pagas uma vez só, por quem chegar primeiro: o jogo, quando ele cai aqui, ou a sala, quando foi um amigo que o derrotou. Os
//! dois ligam o mesmo registro daquele chefe, uma marca nossa guardada no save, e o segundo é recusado a qualquer tempo ([`settle`]). O item já vem
//! com a marca da derrota (`docs/MARCAS.md`).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::hooks::InlineHook;
use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::flags::{self, Flags};
use crate::world::WORLD_PLAYER;
use crate::{frame, objects, victory};

/// O jogo entrega almas a um personagem: (quem recebe, quantas, sem uso, conta os bônus de quem recebe).
/// Ele não diz qual inimigo caiu: o terceiro lugar vem com qualquer coisa. Só o que um inimigo rende conta os bônus.
const AWARD: u64 = 0x8B_7860;
const AWARD_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x08, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0xFA, 0x48, 0x8B, 0xD9, 0x45,
];
/// O fim dela: soma na ficha da pessoa e mostra na tela. (quem recebe, quantas).
const ADD: u64 = 0x8C_2B80;
const ADD_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x10, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x83, 0xB9, 0xA0, 0x1F, 0x00,
];
/// Um chefe caiu: o jogo calcula as almas dele, já com o ajuste do Novo Jogo +, e as deixa separadas até a mensagem de vitória sair da tela. (sem
/// uso, a entidade).
const COUNT: u64 = 0x48_5740;
const COUNT_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x10, 0x57, 0x48, 0x83, 0xEC, 0x50, 0x48, 0x8D, 0x4C, 0x24, 0x70, 0x8B,
];
/// Onde elas ficam separadas, a partir do progresso da pessoa.
const HERO: u64 = 0x10;
const APART: u64 = 0xD8;
/// O máximo que alguém pode ter.
const MOST: i64 = 999_999_999;

/// As almas de cada chefe, pela marca da derrota (`GAME_AREA_PARAM_ST` da 1.15.2).
const BOSSES: [(u32, i32); 25] = [
    (14_000_800, 3_000),
    (13_000_800, 3_000),
    (13_100_800, 7_000),
    (13_300_850, 8_000),
    (13_300_800, 18_000),
    (13_500_800, 13_000),
    (13_800_800, 22_000),
    (13_800_830, 25_000),
    (13_700_850, 28_000),
    (13_900_800, 36_000),
    (13_700_800, 50_000),
    (13_000_890, 60_000),
    (13_010_800, 64_000),
    (13_000_830, 58_000),
    (14_000_830, 60_000),
    (13_410_830, 85_000),
    (13_200_800, 70_000),
    (13_200_850, 80_000),
    (14_100_800, 100_000),
    (14_500_800, 72_000),
    (14_500_860, 60_000),
    (15_000_800, 100_000),
    (15_100_800, 80_000),
    (15_100_850, 150_000),
    (15_110_800, 120_000),
];

type Award = unsafe extern "system" fn(usize, i32, usize, u8);

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// A sala está aberta.
static HOLD: AtomicBool = AtomicBool::new(false);
/// O que o jogo quis dar por alguém que caiu.
static HELD: Mutex<Vec<i32>> = Mutex::new(Vec::new());
/// O chefe daqui some ou cai em poucos segundos.
const PATIENCE: Duration = Duration::from_secs(90);
/// O que os inimigos renderam e falta entregar: o jogo pode estar carregando.
static OWED: Mutex<i64> = Mutex::new(0);

type Count = unsafe extern "system" fn(usize, u32) -> usize;
static COUNTED: AtomicUsize = AtomicUsize::new(0);
/// Os chefes que a sala deve pagar no próximo quadro.
static DUE: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// O registro de "as almas deste chefe já foram pagas": uma marca que nenhum roteiro usa, no mesmo grupo da marca da derrota. Fica no save com ela.
fn record(boss: u32) -> u32 {
    boss / 1000 * 1000 + 900 + boss % 1000 / 10
}

/// "A sala deve as almas deste chefe": liga junto com a derrota que veio de um amigo. Se o jogo salvar e fechar antes de elas saírem, a próxima
/// abertura paga. Também livre nos roteiros.
pub fn debt(boss: u32) -> Option<u32> {
    worth(boss).map(|_| record(boss) - 10)
}

/// O chefe com esta entidade.
fn boss_of(entity: u32) -> Option<u32> {
    let mut all = BOSSES.iter().map(|b| b.0);
    all.find(|mark| victory::entity(*mark) == entity)
}

/// Pode pagar este chefe agora? Só a primeira vez, que liga o registro. `None` = não dá para saber: carregando.
fn settle(
    boss: u32,
    is_on: impl Fn(u32) -> Option<bool>,
    turn_on: impl FnOnce(u32) -> bool,
) -> Option<bool> {
    if is_on(record(boss))? {
        return Some(false);
    }
    turn_on(record(boss)).then_some(true)
}

/// As nossas marcas de um chefe que está de pé: são da jornada anterior.
fn stale(is_on: impl Fn(u32) -> Option<bool>) -> Vec<u32> {
    let up = BOSSES.iter().filter(|b| is_on(b.0) == Some(false));
    let ours = up.flat_map(|b| [Some(record(b.0)), debt(b.0)]).flatten();
    ours.filter(|id| is_on(*id) == Some(true)).collect()
}

/// Os que um amigo derrotou, e a partida fechou antes de a pessoa receber.
fn unpaid(is_on: impl Fn(u32) -> Option<bool>) -> Vec<u32> {
    let on = |id| is_on(id) == Some(true);
    let owed = |b: &u32| on(*b) && debt(*b).is_some_and(on) && is_on(record(*b)) == Some(false);
    BOSSES.iter().map(|b| b.0).filter(owed).collect()
}

fn opened() -> Option<Flags<'static, ProcessMemory>> {
    let (flags, field) = (objects::get(objects::FLAGS)?, objects::get(objects::FIELD)?);
    Flags::open(&ProcessMemory, flags, field)
}

fn write(id: u32, on: bool) -> bool {
    let spot = opened().and_then(|f| f.find(id));
    if let Some(spot) = spot {
        // SAFETY: achada agora, neste processo, na linha de execução do jogo e com a partida aberta.
        unsafe { flags::set(spot, on) };
    }
    spot.is_some()
}

fn settled(boss: u32) -> Option<bool> {
    let all = opened()?;
    settle(boss, |id| all.get(id), |id| write(id, true))
}

/// Uma partida acabou de abrir: o que sobrou da jornada anterior sai. Volta os chefes que ficaram sem pagar; `None` = ainda não deu.
pub fn refresh() -> Option<Vec<u32>> {
    let table = objects::creator()?;
    let done = frame::run(table, || {
        let all = opened()?;
        let old = stale(|id| all.get(id));
        old.into_iter().for_each(|id| _ = write(id, false));
        Some(unpaid(|id| all.get(id)))
    });
    done.ok().flatten()
}

/// As almas do chefe que caiu agora saem daqui, na hora e uma vez só.
fn won(boss: u32) {
    let m = &ProcessMemory;
    let hero = objects::get(objects::GAME_DATA).and_then(|d| m.ptr(d + HERO));
    let Some((apart, who)) = hero.map(|h| h + APART).zip(player()) else {
        return;
    };
    let amount = m.u32(apart).map_or(0.0, f32::from_bits) as i32;
    if amount <= 0 {
        return;
    }
    match settled(boss) {
        // Com a sala fechada o jogo segue como sempre foi, e paga quando a mensagem sair.
        Some(true) if !HOLD.load(Acquire) => {}
        Some(first) => {
            if !m.write(apart, &0f32.to_le_bytes()) {
                return;
            }
            tracing::info!("chefe {boss}: {amount} almas, primeira vez: {first}");
            if first {
                // SAFETY: função conferida em `start`, na linha de execução do jogo, com a pessoa que ele tem agora.
                unsafe { pay(who, amount, true) };
            }
        }
        None => {}
    }
}

unsafe extern "system" fn count(unused: usize, entity: u32) -> usize {
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    let said =
        unsafe { std::mem::transmute::<usize, Count>(COUNTED.load(Acquire))(unused, entity) };
    if let Some(boss) = boss_of(entity) {
        won(boss);
    }
    said
}

/// # Safety
/// Na linha de execução do jogo, depois de `start`, com a pessoa que ele tem agora.
unsafe fn pay(who: u64, amount: i32, bonus: bool) {
    // SAFETY: por contrato.
    unsafe {
        let pay = std::mem::transmute::<usize, Award>(ORIGINAL.load(Acquire));
        pay(who as usize, amount, 0, bonus.into());
    }
}

/// Os chefes que um amigo derrotou e que ainda não foram pagos aqui.
#[derive(Default)]
pub struct Expected(Vec<(u32, Instant, bool)>);

impl Expected {
    pub fn add(&mut self, marks: &[u32], now: Instant) {
        let bosses = marks.iter().filter(|m| worth(**m).is_some());
        self.0.extend(bosses.map(|m| (*m, now, false)));
    }

    /// Ficaram de antes de fechar: já podem sair.
    pub fn owed(&mut self, bosses: &[u32]) {
        let new = bosses.iter().filter(|b| self.0.iter().all(|e| e.0 != **b));
        let new: Vec<_> = new.map(|b| (*b, Instant::now(), true)).collect();
        self.0.extend(new);
    }

    /// Quais a sala paga já. Com o mapa do chefe aberto (`place`), esperamos ele sumir (`gone`) ou cair; se isso não vier, porque o mapa recarregou
    /// ou demorou demais, a sala paga assim mesmo. O registro impede que saia em dobro.
    pub fn due(&mut self, gone: &[u32], place: &str, now: Instant) -> Vec<u32> {
        if place.is_empty() {
            self.0.iter_mut().for_each(|e| e.2 = true);
            return Vec::new();
        }
        let ready = |e: &mut (u32, Instant, bool)| {
            gone.contains(&e.0) || e.2 || !is_there(e.0, place) || now - e.1 >= PATIENCE
        };
        self.0.extract_if(.., ready).map(|e| e.0).collect()
    }
}

fn player() -> Option<u64> {
    ProcessMemory.ptr(objects::get(objects::WORLD)? + WORLD_PLAYER)
}

/// Só as almas de um inimigo, para a pessoa daqui; as de um item ou de um chefe seguem como sempre.
unsafe extern "system" fn award(who: usize, amount: i32, from: usize, bonus: u8) {
    if bonus != 0 && amount > 0 && HOLD.load(Acquire) && player() == Some(who as u64) {
        tracing::info!("o jogo quer pagar {amount} almas: esperam a sala");
        #[cfg(debug_assertions)]
        tracing::info!("teste: almas: {}", mb_loader::who::told());
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        held.push(amount);
        return;
    }
    // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
    unsafe {
        std::mem::transmute::<usize, Award>(ORIGINAL.load(Acquire))(who, amount, from, bonus);
    }
}

fn start() -> Result<(), String> {
    let at = |f: u64| module_base() + f;
    if ProcessMemory.array(at(AWARD)) != Some(AWARD_CODE)
        || ProcessMemory.array(at(ADD)) != Some(ADD_CODE)
        || ProcessMemory.array(at(COUNT)) != Some(COUNT_CODE)
    {
        return Err("esta versão do jogo é outra".into());
    }
    // SAFETY: função conferida pelo começo; o desvio tem a mesma assinatura e passa adiante o que não é da sala.
    unsafe {
        InlineHook::new(at(AWARD) as usize, award as Award as usize).and_then(|mut hook| {
            ORIGINAL.store(hook.trampoline(), Release);
            hook.install().inspect_err(|_| ORIGINAL.store(0, Release))?;
            std::mem::forget(hook);
            let mut hook = InlineHook::new(at(COUNT) as usize, count as Count as usize)?;
            COUNTED.store(hook.trampoline(), Release);
            hook.install()?;
            std::mem::forget(hook);
            Ok(())
        })
    }
    .map_err(|e| e.to_string())
}

/// A sala divide as almas neste jogo? Liga o gancho na primeira vez.
pub fn ready() -> bool {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if let Err(e) = start() {
            tracing::warn!("cada um fica com as almas que o próprio jogo der: {e}");
        }
    });
    ORIGINAL.load(Acquire) != 0
}

/// Com a sala aberta, o jogo espera por ela.
pub fn hold(open: bool) {
    HOLD.store(open && ready(), Release);
}

pub fn held() -> Vec<i32> {
    std::mem::take(&mut *HELD.lock().unwrap_or_else(PoisonError::into_inner))
}

/// O chefe desta marca é do mapa `place`?
pub fn is_there(mark: u32, place: &str) -> bool {
    place == format!("m{:02}_{:02}", mark / 100_000 % 100, mark / 10_000 % 10)
}

/// O que o chefe desta marca vale.
fn worth(mark: u32) -> Option<i32> {
    BOSSES.iter().find(|(id, _)| *id == mark).map(|b| b.1)
}

fn owed() -> MutexGuard<'static, i64> {
    OWED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Entrega à pessoa, num quadro do jogo: os chefes ainda não pagos; do resto, o que os inimigos renderam conta os bônus dela (anéis, escudos), o resto não. Com ele parado, fica
/// para a próxima vez.
pub fn give(bosses: Vec<u32>, enemies: impl IntoIterator<Item = i32>) {
    let any = {
        let mut due = DUE.lock().unwrap_or_else(PoisonError::into_inner);
        due.extend(bosses);
        !due.is_empty()
    };
    let now = {
        let mut owed = owed();
        *owed += enemies.into_iter().map(i64::from).sum::<i64>();
        (*owed).clamp(0, MOST) as i32
    };
    let Some(table) = objects::creator().filter(|_| (any || now > 0) && ready()) else {
        return;
    };
    // A conta baixa junto com a entrega: se a resposta se perder, nada sai em dobro.
    let _ = frame::run(table, move || {
        let Some(who) = player() else { return };
        let mut due = DUE.lock().unwrap_or_else(PoisonError::into_inner);
        due.retain(|boss| {
            let first = settled(*boss);
            if let Some(amount) = worth(*boss).filter(|_| first == Some(true)) {
                tracing::info!("a sala paga {amount} almas do chefe {boss}");
                // SAFETY: função conferida em `start`, na linha de execução do jogo, com a pessoa que ele tem agora.
                unsafe { pay(who, amount, false) };
            }
            first.is_none()
        });
        if now > 0 {
            *owed() -= i64::from(now);
            tracing::info!("a sala paga {now} almas");
            // SAFETY: como acima.
            unsafe { pay(who, now, true) };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As marcas de uma partida, de mentira.
    #[derive(Default)]
    struct Save(std::cell::RefCell<std::collections::HashSet<u32>>);

    impl Save {
        fn on(&self, id: u32) -> Option<bool> {
            Some(self.0.borrow().contains(&id))
        }
        fn pays(&self, boss: u32) -> Option<bool> {
            let turn = |id| self.0.borrow_mut().insert(id);
            settle(boss, |id| self.on(id), turn)
        }
        fn load(&self) {
            for id in stale(|id| self.on(id)) {
                self.0.borrow_mut().remove(&id);
            }
        }
    }

    /// Quem luta recebe do jogo, quem estava longe recebe da sala, e o segundo pagamento é recusado, nas duas ordens e depois de reabrir.
    #[test]
    fn each_boss_pays_once_whoever_comes_first() {
        for (boss, _) in BOSSES {
            // O jogo diz a entidade, e a sala, a marca.
            let by_game = boss_of(victory::entity(boss)).expect("sem entidade");
            assert_eq!(by_game, boss);
            for order in [[by_game, boss], [boss, by_game]] {
                let save = Save::default();
                assert_eq!(save.pays(order[0]), Some(true), "{boss}: ninguém fica sem");
                save.0.borrow_mut().insert(boss);
                assert_eq!(save.pays(order[1]), Some(false));
                save.load();
                assert_eq!(save.pays(order[1]), Some(false), "reaberta");
                assert_eq!(save.pays(order[0]), Some(false));
                // Novo Jogo +: o jogo apaga a derrota, e o chefe volta a valer.
                save.0.borrow_mut().remove(&boss);
                save.load();
                assert_eq!(save.pays(order[1]), Some(true), "jornada nova");
            }
        }
        assert_eq!(settle(BOSSES[0].0, |_| None, |_| true), None, "carregando");
        assert_eq!(settle(BOSSES[0].0, |_| Some(false), |_| false), None);
        assert_eq!(boss_of(4_000_100), None);
    }

    /// O jogo salvou com a derrota e fechou antes de as almas saírem (visto num teste).
    #[test]
    fn what_was_not_paid_before_closing_is_paid_later() {
        for (boss, _) in BOSSES {
            let save = Save::default();
            let owed = || unpaid(|id| save.on(id));
            save.0.borrow_mut().insert(boss);
            assert!(owed().is_empty(), "{boss}: vitória antiga, já resolvida");
            save.0.borrow_mut().extend(debt(boss));
            save.load();
            assert_eq!(owed(), [boss]);
            assert_eq!(save.pays(boss), Some(true));
            save.load();
            assert!(owed().is_empty() && save.pays(boss) == Some(false));
            save.0.borrow_mut().remove(&boss);
            save.load();
            assert!(save.0.borrow().is_empty(), "jornada nova");
        }
    }

    #[test]
    fn every_record_is_its_own() {
        let mut all: Vec<_> = (BOSSES.iter())
            .flat_map(|b| [b.0, record(b.0), debt(b.0).unwrap()])
            .collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), BOSSES.len() * 3);
        assert!(BOSSES.iter().all(|b| record(b.0) / 1000 == b.0 / 1000));
    }

    #[test]
    fn the_room_waits_for_the_boss_of_an_open_map() {
        const VORDT: u32 = 13_000_800;
        let now = Instant::now();
        let due = |gone: &[u32], places: &[&str], after| {
            let mut all = Expected::default();
            all.add(&[VORDT, 64_000_260], now);
            let last = places.iter().map(|p| all.due(gone, p, now + after)).last();
            last.unwrap_or_default()
        };
        let soon = Duration::from_secs(5);
        assert_eq!(due(&[], &["m40_00"], soon), [VORDT], "estava longe");
        assert!(due(&[], &["m30_00"], soon).is_empty(), "ele ainda cai aqui");
        assert_eq!(due(&[VORDT], &["m30_00"], soon), [VORDT], "sumiu");
        assert!(due(&[], &[""], soon).is_empty(), "carregando");
        assert_eq!(due(&[], &["", "m30_00"], soon), [VORDT], "recarregou");
        assert_eq!(due(&[], &["m30_00"], PATIENCE), [VORDT]);
        assert!(is_there(13_010_800, "m30_01") && !is_there(13_010_800, "m30_00"));
    }

    #[test]
    fn every_boss_of_the_list_has_its_souls() {
        let known = crate::flags::BOSSES.map(|b| b.0);
        assert_eq!(BOSSES.map(|b| b.0), known);
    }
}

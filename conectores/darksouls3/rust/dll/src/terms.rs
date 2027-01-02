//! O equilíbrio do próprio jogo para mais de uma pessoa, e a jornada (NG+) de quem hospeda.
//!
//! O jogo tem, para cada tipo de inimigo, um efeito para dois, três e quatro jogadores, e só o põe com a rede dele ligada. Aqui ele é posto
//! direto, pela mesma função, em todo inimigo vivo. A jornada é um multiplicador que o jogo consulta na hora: ele passa a receber a de
//! quem hospeda, e o número da pessoa, que é o que vai para o save, nunca é tocado.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering::*};

use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::awake::hook;
use crate::gentle::{self, EFFECTS, NODE_LINE};
use crate::world::{self, Being};
use crate::{objects, params};

/// Prende um efeito num personagem: quem recebe, o efeito, quem dá.
const GIVE: u64 = 0x88_F710;
const GIVE_CODE: [u8; 16] = [
    0x48, 0x8B, 0xC4, 0x48, 0x81, 0xEC, 0x88, 0x00, 0x00, 0x00, 0xF3, 0x0F, 0x10, 0x05, 0xEE, 0xF6,
];
/// Acaba com os efeitos de um tipo: a lista do personagem, o tipo.
const TAKE: u64 = 0x9F_E270;
const TAKE_CODE: [u8; 16] = [
    0x45, 0x33, 0xDB, 0x85, 0xD2, 0x44, 0x8B, 0xCA, 0x45, 0x8B, 0xC3, 0x41, 0x0F, 0x95, 0xC0, 0x4C,
];
/// Refaz a vida cheia com os efeitos de agora: os dados do personagem, manter a proporção.
const RENEW: u64 = 0x9E_4AE0;
const RENEW_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x08, 0x57, 0x48, 0x83, 0xEC, 0x20, 0x0F, 0xB6, 0xFA, 0x48, 0x8B, 0xD9,
];
/// Na linha de um efeito, o tipo dele; e o tipo dos de mais de um jogador.
const LINE_SORT: u64 = 0x156;
const SHARED: u16 = 0x11A;
/// Na linha de um tipo de inimigo, a linha do equilíbrio dele. Nela, o efeito para dois, três e quatro jogadores.
const KIND_SHARE: u64 = 0x1D0;
const MODULES: u64 = 0x1F90;
const MODULE_DATA: u64 = 0x18;

/// "Quanto a jornada multiplica?": enche a resposta (o número e a linha) e a devolve. E quem a enche para um número qualquer.
const RATE: u64 = 0xE2_7CD0;
const RATE_CODE: [u8; 16] = [
    0x40, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0xD9, 0x48, 0x8B, 0x0D, 0xD8, 0xF5, 0x92, 0x03,
];
const RATE_OF: u64 = 0xE2_7B70;
const RATE_OF_CODE: [u8; 16] = [
    0x40, 0x57, 0x48, 0x83, 0xEC, 0x40, 0x48, 0xC7, 0x44, 0x24, 0x20, 0xFE, 0xFF, 0xFF, 0xFF, 0x48,
];
/// "Está nesta jornada?", dos roteiros dos mapas: é o que põe no mundo quem só existe a partir da segunda.
const ASKED: u64 = 0x7A_1C83;
const ASKED_CODE: [u8; 16] = [
    0x48, 0x8B, 0x0D, 0x2E, 0x56, 0xFB, 0x03, 0x41, 0xB0, 0x01, 0x44, 0x8B, 0x49, 0x78, 0x48, 0x83,
];
const ASKED_ANSWER: u64 = 0x10;
const ASKED_HOW: u64 = 0x20;
const ASKED_NUMBER: u64 = 0x21;
/// Em que jornada a pessoa está, no `GameDataMan`; o jogo conta até 9999 e não fica mais difícil depois da sétima.
const JOURNEY: u64 = 0x78;
const JOURNEYS: std::ops::RangeInclusive<i32> = 0..=9999;
const HARDEST: i32 = 7;
const NAME: &str = "NG+";

/// Quantas vezes se tenta com o mesmo inimigo.
const TRIES: u8 = 3;

type Give = unsafe extern "system" fn(usize, i32, usize) -> bool;
type Take = unsafe extern "system" fn(usize, u32);
type Renew = unsafe extern "system" fn(usize, bool);
type Rate = unsafe extern "system" fn(usize) -> usize;
type RateOf = unsafe extern "system" fn(usize, i32) -> usize;
type Asked = unsafe extern "system" fn(usize, usize);

static RATE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static ASKED_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// A de quem hospeda; negativa = vale a da pessoa.
static HOSTS: AtomicI32 = AtomicI32::new(-1);

fn hosts() -> Option<i32> {
    Some(HOSTS.load(Acquire)).filter(|n| *n >= 0)
}

unsafe extern "system" fn rate(out: usize) -> usize {
    // SAFETY: as duas foram conferidas antes de o gancho existir; a resposta é de quem chamou.
    unsafe {
        match hosts() {
            Some(n) => {
                let of = module_base() + RATE_OF;
                std::mem::transmute::<usize, RateOf>(of as usize)(out, n.min(HARDEST));
                out
            }
            None => std::mem::transmute::<usize, Rate>(RATE_ORIGINAL.load(Acquire))(out),
        }
    }
}

/// As seis comparações dos roteiros. Outra qualquer vale sempre, como no jogo.
fn compare(how: u8, now: i32, with: u8) -> bool {
    let with = i32::from(with);
    match how {
        0 => now == with,
        1 => now != with,
        2 => now > with,
        3 => now < with,
        4 => now >= with,
        5 => now <= with,
        _ => true,
    }
}

unsafe extern "system" fn asked(who: usize, what: usize) {
    let m = &ProcessMemory;
    let at = what as u64;
    let read = hosts().and_then(|now| {
        let [how, with] = [m.u8(at + ASKED_HOW)?, m.u8(at + ASKED_NUMBER)?];
        Some((
            m.u8(at + ASKED_ANSWER)?,
            compare(how, now.min(HARDEST), with),
        ))
    });
    match read {
        Some((old, yes)) => {
            m.write(at + ASKED_ANSWER, &[old & !1 | u8::from(yes)]);
        }
        // SAFETY: gravado antes de o gancho existir; os argumentos são os do jogo.
        None => unsafe {
            std::mem::transmute::<usize, Asked>(ASKED_ORIGINAL.load(Acquire))(who, what);
        },
    }
}

/// "NG+2" é a terceira vez; "NG+0", a primeira.
fn named(journey: i32) -> Option<String> {
    JOURNEYS
        .contains(&journey)
        .then(|| format!("{NAME}{journey}"))
}

fn journey_of(name: &str) -> Option<i32> {
    let n = name.strip_prefix(NAME)?.parse().ok()?;
    JOURNEYS.contains(&n).then_some(n)
}

/// A da pessoa, que nunca muda por causa da sala.
fn own() -> Option<i32> {
    let at = objects::get(objects::GAME_DATA)? + JOURNEY;
    ProcessMemory.u32(at).map(u32::cast_signed)
}

pub fn difficulty() -> Option<String> {
    named(own()?)
}

pub fn play_at(name: Option<&str>) {
    let wanted = name.and_then(journey_of);
    if wanted.is_some() && !hooked() {
        return;
    }
    let new = wanted.unwrap_or(-1);
    if HOSTS.swap(new, AcqRel) != new {
        match wanted {
            Some(n) => tracing::info!("vale a jornada de quem hospeda: {NAME}{n}"),
            None => tracing::info!("vale a jornada da pessoa"),
        }
    }
}

/// Os dois ganchos, na primeira vez em que há uma jornada de fora. Um só não vale: a força seria de uma, e o mundo de outra.
fn hooked() -> bool {
    static DONE: OnceLock<bool> = OnceLock::new();
    *DONE.get_or_init(|| {
        let base = module_base();
        let same = |at, code| ProcessMemory.array::<16>(base + at) == Some(code);
        if !same(RATE, RATE_CODE) || !same(RATE_OF, RATE_OF_CODE) || !same(ASKED, ASKED_CODE) {
            tracing::warn!("cada um joga na sua jornada: esta versão do jogo é outra");
            return false;
        }
        hook(
            base + RATE,
            RATE_CODE,
            rate as Rate as usize,
            &RATE_ORIGINAL,
        ) && hook(
            base + ASKED,
            ASKED_CODE,
            asked as Asked as usize,
            &ASKED_ORIGINAL,
        )
    })
}

/// As três funções do equilíbrio são as que conhecemos?
fn known() -> bool {
    static SAME: OnceLock<bool> = OnceLock::new();
    *SAME.get_or_init(|| {
        let same = |at, code| ProcessMemory.array::<16>(module_base() + at) == Some(code);
        let all = same(GIVE, GIVE_CODE) && same(TAKE, TAKE_CODE) && same(RENEW, RENEW_CODE);
        if !all {
            tracing::warn!("os inimigos ficam como com uma pessoa: esta versão do jogo é outra");
        }
        all
    })
}

/// Prende um efeito do jogo num personagem.
///
/// # Safety
/// Num quadro do jogo, com o personagem nele agora.
pub unsafe fn give(chr: u64, effect: u32) {
    if known() {
        let (at, chr) = ((module_base() + GIVE) as usize, chr as usize);
        // SAFETY: a função foi conferida pelo começo; o resto, por contrato de quem chama.
        unsafe { std::mem::transmute::<usize, Give>(at)(chr, effect.cast_signed(), chr) };
    }
}

/// O efeito do jogo para este tipo de inimigo com `players` pessoas; o jogo só conhece até quatro.
fn effect<M: Memory>(m: &M, tables: u64, kind: u32, players: u32) -> Option<i32> {
    let which = u64::from(players.min(4).checked_sub(2)?);
    let kind = params::line(m, tables, params::PEOPLE, kind)?;
    let share = params::line(m, tables, params::SHARES, m.u32(kind + KIND_SHARE)?)?;
    let id = m.u32(share + which * 4)?.cast_signed();
    (id > 0).then_some(id)
}

/// O efeito de mais de um jogador está preso nele?
fn is_shared<M: Memory>(m: &M, chr: u64) -> bool {
    let sort = |node| {
        m.ptr(node + NODE_LINE)
            .and_then(|l| m.array::<2>(l + LINE_SORT))
    };
    gentle::nodes(m, chr).any(|node| sort(node) == Some(SHARED.to_le_bytes()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    Give,
    Take,
    Renew,
}

/// O que já se fez com um inimigo.
struct Given {
    chr: u64,
    /// Para quantos ele está, e em que jornada a vida cheia dele foi feita.
    players: u32,
    journey: i32,
    /// Quantos se pediram por último, e quantas vezes se tentou.
    asked: u32,
    tries: u8,
    stale: bool,
}

impl Given {
    fn new(chr: u64, journey: i32) -> Self {
        Self {
            chr,
            players: 1,
            journey,
            asked: 1,
            tries: 0,
            stale: false,
        }
    }

    /// O próximo passo para ele ficar como a sala pede.
    fn next(&mut self, shared: bool, players: u32, journey: i32) -> Option<Do> {
        if self.asked != players {
            (self.asked, self.tries) = (players, 0);
        }
        if self.tries < TRIES {
            if shared && self.players != players {
                // O jogo tira no quadro seguinte; a vida só se refaz depois.
                self.tries += 1;
                self.stale = true;
                return Some(Do::Take);
            }
            if !shared && players > 1 {
                // Também quem renasceu: o jogo o devolveu sem o efeito.
                self.tries += 1;
                (self.players, self.journey, self.stale) = (players, journey, true);
                return Some(Do::Give);
            }
        }
        if shared && self.players == players {
            self.tries = 0;
        }
        if !shared {
            self.players = 1;
        }
        // O efeito novo só conta no quadro seguinte: refeita no mesmo, a vida sai igual (visto em 355 vezes, em 02/01/2027).
        let settled = shared == (self.players > 1);
        let old = self.stale && settled || self.journey != journey;
        old.then(|| {
            (self.stale, self.journey) = (false, journey);
            Do::Renew
        })
    }
}

#[derive(Default)]
pub struct Balance(HashMap<u32, Given>);

impl Balance {
    /// A cada passo. Falso = o equilíbrio do jogo não vale aqui.
    pub fn keep(&mut self, all: &[Being], players: u32) -> bool {
        if !known() {
            return false;
        }
        let (m, journey) = (&ProcessMemory, HOSTS.load(Acquire));
        self.0
            .retain(|id, g| all.iter().any(|b| b.handle == *id && b.chr == g.chr));
        let mut todo = Vec::new();
        for b in all.iter().filter(|b| b.hostile() && b.health[0] > 0) {
            let given = self.0.entry(b.handle);
            let given = given.or_insert_with(|| Given::new(b.chr, journey));
            if let Some(what) = given.next(is_shared(m, b.chr), players.min(4), journey) {
                todo.push((b.handle, what));
            }
        }
        if !todo.is_empty() {
            let done = crate::friends::in_frame(move || apply(&todo, players));
            match done {
                Ok(Some(text)) if !text.is_empty() => tracing::info!("{text}"),
                Ok(_) => {}
                Err(e) => tracing::debug!("equilíbrio adiado: {e}"),
            }
        }
        true
    }
}

/// Num quadro do jogo: cada inimigo é achado de novo.
fn apply(todo: &[(u32, Do)], players: u32) -> Option<String> {
    let m = &ProcessMemory;
    let (world, tables) = (
        objects::get(objects::WORLD)?,
        objects::get(objects::PARAMS)?,
    );
    let all = world::read(m, world);
    let at = |off| (module_base() + off) as usize;
    let mut said = Vec::new();
    for (id, what) in todo {
        let Some(b) = all.iter().find(|b| b.handle == *id && b.health[0] > 0) else {
            continue;
        };
        let data = m.ptr(b.chr + MODULES).and_then(|p| m.ptr(p + MODULE_DATA));
        let (Some(data), Some(effects)) = (data, m.ptr(b.chr + EFFECTS)) else {
            continue;
        };
        // SAFETY: as funções foram conferidas pelo começo, isto é um quadro do jogo e o personagem está nele agora.
        unsafe {
            if *what == Do::Take {
                std::mem::transmute::<usize, Take>(at(TAKE))(effects as usize, SHARED.into());
                continue;
            }
            if *what == Do::Give {
                let Some(effect) = effect(m, tables, b.kind, players) else {
                    continue;
                };
                let chr = b.chr as usize;
                std::mem::transmute::<usize, Give>(at(GIVE))(chr, effect, chr);
                continue;
            }
            std::mem::transmute::<usize, Renew>(at(RENEW))(data as usize, true);
        }
        let now = world::being(m, b.chr).map(|b| b.health[1]);
        said.push(format!("{}: {} -> {}", b.kind, b.health[1], now?));
    }
    Some(match said.len() {
        0 => String::new(),
        _ => format!(
            "vida cheia do jogo para {players} pessoa(s): {}",
            said.join(", ")
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    /// Alguns passos com o jogo obedecendo; devolve o que se fez.
    fn run(g: &mut Given, shared: &mut bool, players: u32, journey: i32) -> Vec<Do> {
        let mut all = Vec::new();
        for _ in 0..6 {
            let what = g.next(*shared, players, journey);
            match what {
                Some(Do::Give) => *shared = true,
                Some(Do::Take) => *shared = false,
                _ => {}
            }
            all.extend(what);
        }
        all
    }

    #[test]
    fn each_enemy_follows_the_number_of_people_and_goes_back() {
        let (mut g, mut shared) = (Given::new(1, -1), false);
        assert_eq!(run(&mut g, &mut shared, 1, -1), [], "sozinho, nada muda");
        // A vida se refaz um passo depois, com o efeito já valendo.
        assert_eq!(
            run(&mut g, &mut shared, 2, -1),
            [Do::Give, Do::Renew],
            "uma vez só"
        );
        assert_eq!(
            run(&mut g, &mut shared, 3, -1),
            [Do::Take, Do::Give, Do::Renew]
        );
        // Renasceu: o jogo o devolveu sem o efeito.
        shared = false;
        assert_eq!(run(&mut g, &mut shared, 3, -1), [Do::Give, Do::Renew]);
        assert_eq!(run(&mut g, &mut shared, 1, -1), [Do::Take, Do::Renew]);
        assert_eq!(run(&mut g, &mut shared, 1, -1), []);
    }

    #[test]
    fn the_hosts_journey_remakes_the_life_once_each_way() {
        let (mut g, mut shared) = (Given::new(1, -1), false);
        assert_eq!(run(&mut g, &mut shared, 1, 2), [Do::Renew]);
        assert_eq!(run(&mut g, &mut shared, 1, -1), [Do::Renew]);
        assert_eq!(
            run(&mut g, &mut shared, 2, 2),
            [Do::Give, Do::Renew],
            "as duas juntas"
        );
    }

    #[test]
    fn who_does_not_take_the_effect_is_left_alone() {
        let mut g = Given::new(1, -1);
        let all = (0..20).filter_map(|_| g.next(false, 2, -1));
        let tried = all.filter(|what| *what == Do::Give).count();
        assert_eq!(tried, usize::from(TRIES));
        assert_eq!(
            g.next(false, 3, -1),
            Some(Do::Give),
            "outro número, de novo"
        );
    }

    #[test]
    fn the_effect_of_a_kind_is_the_one_the_game_has() {
        let m = Fake::new(0x8000);
        let tables = BASE;
        let table = |which, room, rows| params::tests::table(&m, tables + which, room, rows);
        table(
            params::PEOPLE,
            BASE + 0x3000,
            &[(10, &[(KIND_SHARE, 7)]), (11, &[(KIND_SHARE, 99)])],
        );
        table(
            params::SHARES,
            BASE + 0x5000,
            &[(7, &[(0, 700), (4, 701), (8, -1)])],
        );
        let of = |kind, players| effect(&m, tables, kind, players);
        assert_eq!([of(10, 2), of(10, 3)], [Some(700), Some(701)]);
        assert_eq!(
            [of(10, 1), of(10, 4), of(10, 6)],
            [None; 3],
            "sozinho, ou sem efeito"
        );
        assert_eq!([of(11, 2), of(12, 2)], [None; 2]);
    }

    #[test]
    fn a_journey_has_a_name_and_the_scripts_compare_with_it() {
        for n in [0, 3, 9999] {
            assert_eq!(journey_of(&named(n).unwrap()), Some(n));
        }
        for bad in ["", "NG", "NG+-1", "NG+10000", "dificil"] {
            assert_eq!(journey_of(bad), None, "{bad}");
        }
        let all = |now| (0..=6).map(|how| compare(how, now, 1)).collect::<Vec<_>>();
        assert_eq!(all(1), [true, false, false, false, true, true, true]);
        assert_eq!(all(0), [false, true, false, true, false, true, true]);
        assert_eq!(all(2), [false, true, true, false, true, false, true]);
    }
}

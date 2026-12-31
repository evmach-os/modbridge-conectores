//! A vida dos inimigos com mais gente, e a dificuldade de quem hospeda. Nenhuma das duas pode ir para o save da pessoa: as funções do jogo
//! que gravam, carregam ou anotam recordes são trocadas na tabela da classe, e em volta delas tudo é como ela deixou.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use mb_coop::Swap;
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::list;
use mb_re_types::object::{Slot, function, some};
use mb_re_types::virtuals;

use super::tell;

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type Number = extern "system-unwind" fn(Object, Object) -> i32;
type Set = extern "system-unwind" fn(Object, Object, i32);
type Do = extern "system-unwind" fn(Object, Object);
/// O ambiente, o objeto e até dois argumentos: nenhuma das funções trocadas tem mais, nem números quebrados.
type Any = extern "system-unwind" fn(Object, Object, usize, usize) -> usize;

/// O que fazer em volta de cada função.
#[derive(Clone, Copy, PartialEq)]
enum Around {
    /// Vale a dificuldade da pessoa.
    Own,
    /// E continua valendo depois: o jogo está no fim, com os recordes.
    Ending,
    /// Começa outra parte: a de quem hospeda pode voltar.
    Playing,
    /// Os inimigos vão para o save com a vida que o jogo lhes deu.
    Lives,
}

const CAMPAIGN: &str = "chainsaw.CampaignManager";
const BACKUP: &str = "chainsaw.CharacterBackup";

/// Quem grava, carrega ou anota: a classe, a função e o que fazer em volta.
const PLACES: [(&str, &str, Around); PLACE_COUNT] = [
    (CAMPAIGN, "saveGameSaveData", Around::Own),
    (CAMPAIGN, "loadGameSaveData", Around::Own),
    // Aqui dentro o jogo escreve o cartão do save, e o save.
    ("share.SaveDataManagerBehavior", "lateUpdate", Around::Own),
    (
        "chainsaw.CharacterManager",
        "saveGameSaveData",
        Around::Lives,
    ),
    // Os números do capítulo.
    (
        "chainsaw.GameStateInGameChapterChange",
        "setup",
        Around::Own,
    ),
    ("chainsaw.GameStateEndingSetup", "enter", Around::Ending),
    (
        "chainsaw.GameStateEndingSetup_CP11",
        "enter",
        Around::Ending,
    ),
    ("chainsaw.GameStateIngameSetup", "setup", Around::Playing),
    // Partida nova: é aqui que a dificuldade escolhida entra nela.
    ("chainsaw.GameStateIngameSetup", "update", Around::Own),
];
const PLACE_COUNT: usize = 9;

struct Place {
    record: u64,
    slot: i16,
}

struct Game {
    campaign: GetStatic,
    difficulty: Number,
    set_difficulty: Set,
    ranks: GetStatic,
    recalc: Do,
    saves: Slot,
    whose: Get,
    code: Number,
    most: Number,
    set_most: Set,
    now: Number,
    set_now: Set,
}

static GAME: OnceLock<Game> = OnceLock::new();
static REAL: [AtomicUsize; PLACE_COUNT] = [const { AtomicUsize::new(0) }; PLACE_COUNT];
static LEVEL: Mutex<Swap<i32>> = Mutex::new(Swap::new());
/// O jogo já passou por quem escreve o cartão do save com a nossa função no lugar.
static SEEN: AtomicBool = AtomicBool::new(false);
/// A dificuldade mudou, e o jogo ainda não refez a conta do nível dele.
static STALE: AtomicBool = AtomicBool::new(false);
/// A vida cheia que o jogo deu a cada inimigo, e a que ele tem agora.
static LIVES: Mutex<Option<HashMap<u32, [i32; 2]>>> = Mutex::new(None);

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Game {
    fn level(&self, c: Object) -> Option<(Object, i32)> {
        let campaign = some((self.campaign)(c))?;
        Some((campaign, (self.difficulty)(c, campaign)))
    }

    fn put(&self, c: Object, campaign: Object, new: Option<i32>) {
        if let Some(new) = new {
            (self.set_difficulty)(c, campaign, new);
        }
    }

    /// As cópias que vão para o save voltam à vida de antes, na mesma proporção.
    fn restore(&self, c: Object, saved: Object) {
        let lives = lock(&LIVES);
        let Some(lives) = lives.as_ref().filter(|l| !l.is_empty()) else {
            return;
        };
        let all = self.saves.get(saved).map(list::array).unwrap_or_default();
        let mut count = 0;
        for one in all.into_iter().filter_map(some) {
            let Some(id) = some((self.whose)(c, one)) else {
                continue;
            };
            let known = lives.get(&((self.code)(c, id) as u32));
            let Some([own, now]) = known.filter(|l| l[1] == (self.most)(c, one)) else {
                continue;
            };
            let left = (self.now)(c, one);
            (self.set_most)(c, one, *own);
            (self.set_now)(c, one, back(left, *own, *now));
            count += 1;
        }
        if count > 0 {
            tell(&format!("save: {count} inimigos com a vida do jogo"));
        }
    }
}

/// `left` de `now`, na proporção, em `own`. O vivo continua vivo.
fn back(left: i32, own: i32, now: i32) -> i32 {
    if left <= 0 || now <= 0 {
        return left;
    }
    let part = f64::from(left) * f64::from(own) / f64::from(now);
    (part.round() as i32).clamp(1, own.max(1))
}

/// Desfaz o empréstimo mesmo que a função do jogo saia por um erro dele.
struct Inside(Object);

impl Inside {
    fn new(c: Object, how: Around) -> Self {
        let mut level = lock(&LEVEL);
        let new = level.enter();
        match how {
            Around::Ending => level.rest(true),
            Around::Playing => level.rest(false),
            Around::Own | Around::Lives => {}
        }
        if let Some((game, (campaign, _))) = GAME.get().and_then(|g| Some((g, g.level(c)?))) {
            game.put(c, campaign, new);
        }
        drop(level);
        Self(c)
    }
}

impl Drop for Inside {
    fn drop(&mut self) {
        let Some(game) = GAME.get() else { return };
        let mut level = lock(&LEVEL);
        let found = game.level(self.0);
        let new = level.leave(found.map(|f| f.1));
        if let Some((campaign, _)) = found {
            game.put(self.0, campaign, new);
        }
    }
}

extern "system-unwind" fn around<const N: usize>(
    c: Object,
    of: Object,
    a: usize,
    b: usize,
) -> usize {
    // SAFETY: gravado antes de esta função entrar na tabela, com o que estava nela.
    let real = unsafe { std::mem::transmute::<usize, Any>(REAL[N].load(Acquire)) };
    let how = PLACES[N].2;
    if how == Around::Lives {
        super::nests::before_save(c);
        let saved = real(c, of, a, b);
        if let (Some(game), Some(made)) = (
            GAME.get(),
            some(std::ptr::with_exposed_provenance_mut(saved)),
        ) {
            game.restore(c, made);
        }
        return saved;
    }
    if PLACES[N].1 == "lateUpdate" {
        SEEN.store(true, Relaxed);
    } else {
        // Uma partida que entra refaz a conta com a dificuldade dela.
        STALE.store(true, Relaxed);
    }
    let _inside = Inside::new(c, how);
    real(c, of, a, b)
}

const AROUND: [Any; PLACE_COUNT] = [
    around::<0>,
    around::<1>,
    around::<2>,
    around::<3>,
    around::<4>,
    around::<5>,
    around::<6>,
    around::<7>,
    around::<8>,
];

/// O nome de cada dificuldade para os outros jogos e para a sala.
const LEVELS: [(i32, &str); 4] = [
    (10, "assisted"),
    (20, "standard"),
    (30, "hardcore"),
    (40, "professional"),
];

pub fn level_name(level: i32) -> &'static str {
    let found = LEVELS.iter().find(|(n, _)| *n == level);
    found.map_or("", |(_, name)| name)
}

fn level_of(name: &str) -> Option<i32> {
    let found = LEVELS.iter().find(|(_, n)| *n == name);
    found.map(|(n, _)| *n)
}

pub struct Calls {
    places: Vec<Place>,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        let place = |(class, name, _): &(&str, &str, Around)| {
            let of = types.find(class);
            let of = of.ok_or_else(|| format!("não achei {class}"))?;
            let mut all = types.methods(of).into_iter();
            let found = all.find(|m| m.name == *name && m.slot >= 0);
            Ok(Place {
                record: types.record(of),
                slot: found
                    .ok_or_else(|| format!("não achei {class}.{name}"))?
                    .slot,
            })
        };
        let places: Result<Vec<_>, String> = PLACES.iter().map(place).collect();
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        let game = unsafe {
            Game {
                campaign: function(types, CAMPAIGN, "get_Instance", &[])?,
                difficulty: function(types, CAMPAIGN, "get_CurrentDifficulty", &[])?,
                set_difficulty: function(types, CAMPAIGN, "set_CurrentDifficulty", &[])?,
                ranks: function(types, "chainsaw.GameRankSystem", "get_Instance", &[])?,
                recalc: function(types, "chainsaw.GameRankSystem", "recalcRank", &[])?,
                saves: Slot::of(
                    types,
                    "chainsaw.CharacterManager.GameSaveData",
                    "_CharacterSaves",
                )?,
                whose: function(types, BACKUP, "get_ContextID", &[])?,
                code: function(types, "chainsaw.ContextID", "get_Code", &[])?,
                most: function(types, BACKUP, "get_MaxHP", &[])?,
                set_most: function(types, BACKUP, "set_MaxHP", &[])?,
                now: function(types, BACKUP, "get_HP", &[])?,
                set_now: function(types, BACKUP, "set_HP", &[])?,
            }
        };
        _ = GAME.set(game);
        Ok(Self { places: places? })
    }

    /// Põe as nossas funções no lugar. O que falta, se falta: cada classe só tem a tabela depois do primeiro uso.
    fn ready(&self) -> Result<(), String> {
        let mut lacks = None;
        for (n, place) in self.places.iter().enumerate() {
            if REAL[n].load(Relaxed) != 0 {
                continue;
            }
            let (class, name, _) = PLACES[n];
            let Some((at, real)) = virtuals::entry_of(place.record, place.slot) else {
                lacks = Some(format!("{class} ainda não foi usada"));
                continue;
            };
            REAL[n].store(real as usize, Release);
            // SAFETY: o banco diz que este é o número dela, e a nossa passa adiante os mesmos argumentos; a DLL nunca é descarregada.
            if let Err(why) = unsafe { virtuals::replace(at, AROUND[n] as usize) } {
                REAL[n].store(0, Release);
                lacks = Some(format!("{class}.{name}: {why}"));
            }
        }
        let seen = SEEN.load(Relaxed);
        lacks = lacks.or_else(|| (!seen).then(|| "o jogo ainda não passou pelo save".into()));
        lacks.map_or(Ok(()), Err)
    }
}

/// A função que grava os inimigos já é a nossa?
pub fn may_save() -> bool {
    let lives = PLACES.iter().position(|p| p.2 == Around::Lives);
    lives.is_some_and(|n| REAL[n].load(Relaxed) != 0)
}

/// O que falta para jogar na dificuldade de quem hospeda, para o registro dizer uma vez.
#[derive(Default)]
pub struct Terms {
    told: String,
}

impl Terms {
    fn say(&mut self, text: String) {
        if self.told != text {
            tell(&text);
            self.told = text;
        }
    }

    /// A cada passo da sala; `None` = a da pessoa.
    pub fn play_at(&mut self, c: Object, calls: &Calls, wanted: Option<&str>) {
        let host = wanted.and_then(level_of);
        let ready = calls.ready();
        match (wanted, host, &ready) {
            (Some(name), None, _) => self.say(format!("dificuldade {name}: este jogo não a tem")),
            (Some(_), _, Err(why)) => self.say(format!("dificuldade de quem hospeda: {why}")),
            _ => {}
        }
        let host = host.filter(|_| ready.is_ok());
        let Some((game, (campaign, now))) = GAME.get().and_then(|g| Some((g, g.level(c)?))) else {
            return;
        };
        let mut level = lock(&LEVEL);
        let new = level.want(host, now);
        game.put(c, campaign, new);
        if let Some(new) = new {
            STALE.store(true, Relaxed);
            let own = level.own().map_or("", level_name);
            self.say(format!(
                "dificuldade: {} (a da pessoa: {own})",
                level_name(new)
            ));
        }
        drop(level);
        // Os inimigos de agora e os próximos seguem o nível do jogo, que ele só refaz quando pedem.
        if STALE.swap(false, Relaxed)
            && let Some(ranks) = some((game.ranks)(c))
        {
            (game.recalc)(c, ranks);
        }
    }

    /// A que a pessoa escolheu.
    pub fn own(&self, c: Object) -> Option<String> {
        let own = lock(&LEVEL).own();
        let own = own.or_else(|| Some(GAME.get()?.level(c)?.1))?;
        Some(level_name(own).to_string()).filter(|n| !n.is_empty())
    }

    /// A vida cheia dele vai mudar para `now`: o save guarda `own`. Falso = o jogo ainda não deixa garantir isso.
    pub fn grow(&self, calls: &Calls, id: u32, own: i32, now: i32) -> bool {
        _ = calls.ready();
        if !may_save() {
            return false;
        }
        let mut lives = lock(&LIVES);
        let lives = lives.get_or_insert_default();
        if own == now {
            lives.remove(&id);
        } else {
            lives.insert(id, [own, now]);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_to_the_save_is_what_the_game_gave() {
        assert_eq!(back(1150, 1000, 1150), 1000);
        assert_eq!(back(575, 1000, 1150), 500);
        assert_eq!(back(1, 1000, 1150), 1, "o vivo continua vivo");
        assert_eq!(back(0, 1000, 1150), 0);
    }

    #[test]
    fn each_difficulty_has_one_name() {
        for (n, name) in LEVELS {
            assert_eq!((level_name(n), level_of(name)), (name, Some(n)));
        }
        assert_eq!((level_name(0), level_of("outra")), ("", None));
    }
}

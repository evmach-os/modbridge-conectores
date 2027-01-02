//! O que os inimigos arremessam no jogo de um amigo: a dinamite, o coquetel, os machados. O jogo chama cada um de casca
//! (`chainsaw.ShellBase`), e a casca nasce de um gerador que está na arma. Aqui se vê cada uma que nasce e acaba, para a sala contar, e se
//! cria a cópia das dos amigos com um gerador do mesmo tipo: o objeto, a explosão e o som são os do próprio jogo.
//!
//! A cópia só fere quem joga aqui. O que uma pessoa arremessa não passa por nada disto: a granada daqui é a do jogo, e os amigos não a veem.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};

use mb_coop::{Throw, Toss};
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::{Db, Type};
use mb_re_types::engine::Object;
use mb_re_types::list::{array, targets};
use mb_re_types::object::{Family, Four, Slot, function, keep, let_go, record_of, some};
use mb_re_types::virtuals;
use mb_re_types::words::Words;

use super::tell;
use crate::link::{Being, Is};

type GetStatic = extern "system-unwind" fn(Object) -> Object;
type Get = extern "system-unwind" fn(Object, Object) -> Object;
type With = extern "system-unwind" fn(Object, Object, Object) -> Object;
type Do = extern "system-unwind" fn(Object, Object);
type Hits = extern "system-unwind" fn(Object, Object, Object) -> bool;
type Where = extern "system-unwind" fn(*mut Four, Object, Object) -> *mut Four;
type Place = extern "system-unwind" fn(Object, Object, *const Four);
/// O lugar, o giro, o que mais a casca leva, e de quem é.
type Ask = extern "system-unwind" fn(Object, Object, *const Four, *const Four, Object, Object);

/// As famílias de cascas que os inimigos arremessam. As de quem joga aqui ficam de fora, e nenhuma função nossa entra nelas. A explosão em si
/// também não: ela vem da casca.
const THROWN: [&str; 2] = ["chainsaw.EmGrenadeShell", "chainsaw.EmShell"];
/// O que nasce de uma casca que acaba, a explosão e o fogo: deles só se decide quem ferem.
const BLASTS: [&str; 3] = ["chainsaw.BombShell", MOLOTOV_FIRE, ACID_FIRE];
const DYNAMITE: &str = "chainsaw.EmShellCh1c0z0ThrowingDynamite";
const MOLOTOV: &str = "chainsaw.EmShellCh1c0z0ThrowingMolotovCocktail";
const MOLOTOV_FIRE: &str = "chainsaw.EmShellCh1c0z0ThrowingMolotovCocktailEmber";
/// O ácido de quem tem o parasita na cabeça: é da família das granadas, mas não explode. Ele bate no chão sozinho, e de lá nasce a poça.
const ACID: &str = "chainsaw.EmShellCh1e3z0Acid";
const ACID_FIRE: &str = "chainsaw.EmShellCh1e3z0AcidEmber";
/// As cascas de que nasce um fogo ou uma poça, com o campo do gerador deles.
const FIRES: [&str; 2] = [MOLOTOV, ACID];
/// A dinamite só explode acesa; apagada, ela acaba sem barulho.
const LIT: [(&str, &str); 2] = [
    (DYNAMITE, "_Ignition"),
    ("chainsaw.EmShellCh1c8z0ThrowingDynamite", "Ignition"),
];
/// Os geradores que sabemos usar para uma cópia. O número de cada um vai pela rede: só se acrescenta no fim.
/// Um gerador só entra aqui depois de lido, no jogo, todo o caminho da cópia: ela não tem a arma de quem a jogou, e um campo vazio que o jogo leia
/// sem conferir o derruba. Os que ficaram de fora, e por quê, estão em `docs/MARCAS.md`.
const MAKERS: [&str; 19] = [
    "chainsaw.EmShellCh1c0z0ThrowingDynamiteGenerator",
    "chainsaw.EmShellCh1c0z0ThrowingMolotovCocktailGenerator",
    "chainsaw.EmShellCh1c0z0ThrowingExtraGenerator",
    "chainsaw.EmShellCh1c0z0ThrowingExtraGenerator_CP11",
    "chainsaw.EmShellCh1c0z1ThrowingExtraGenerator",
    "chainsaw.EmShellCh1c0z0CrossbowBoltGenerator",
    "chainsaw.EmShellCh1c0z0CrossbowExplosiveBoltGenerator",
    "chainsaw.EmShellCh1c0z0RocketLauncherShellGenerator",
    "chainsaw.EmShellCh1c8z0ThrowingDynamiteGenerator",
    "chainsaw.EmShellCh1c8z0CrossbowBoltGenerator",
    "chainsaw.EmGrenadeShellGeneratorCh1b7z0",
    "chainsaw.EmGrenadeBombShellGeneratorCh1b7z0",
    "chainsaw.Ch1b7z0ArrowGenerator",
    "chainsaw.EmGrenadeShellGeneratorCh1f7z0",
    "chainsaw.EmGrenadeShellGeneratorCh1f8z0",
    "chainsaw.EmGrenadeShellGeneratorCh4fa",
    "chainsaw.EmGrenadeShellGeneratorCh4fez0",
    "chainsaw.EmGrenadeShellGeneratorCh1c8z0",
    "chainsaw.EmShellCh1e3z0AcidGenerator",
];
/// Quantos destes, do começo, já foram vistos no jogo. Os outros só valem para quem testa.
const SEEN: usize = 13;
/// O único destes que solta três cascas por pedido. A cópia usa o pedido da classe de cima, que faz uma só: as outras da rajada vêm cada uma no seu
/// aviso.
const VOLLEY: &str = "chainsaw.EmGrenadeShellGeneratorCh1c8z0";
/// O número de uma casca na rede: o gerador vezes isto, mais o tipo que o jogo lhe dá (`ShellDefine.Type`).
const EACH: u32 = 1000;

/// `ShellDefine.State`.
const FLYING: u32 = 2;
const FINISH: u32 = 4;
/// O gerador carrega o objeto sem parar o jogo. Passado isto, a cópia já não teria a ver com o que o amigo vê.
const LATE: Duration = Duration::from_secs(4);
/// Nenhuma fica no ar tanto tempo.
const LONGEST: Duration = Duration::from_secs(60);
/// O que um inimigo larga ao cair nasce nos dois jogos: a daqui e a do amigo, com esta diferença no máximo, são a mesma.
const TWIN: Duration = Duration::from_millis(1500);
/// O machado e a flecha batem sozinhos na cópia, com o som deles. Os que não bateram neste tempo somem.
const LANDS: Duration = Duration::from_secs(1);
const MOST: usize = 64;

const START: u8 = 0;
const ACTIVATE: u8 = 1;
const END: u8 = 2;
const HIT: u8 = 3;
/// As funções de cada casca que passam por nós, e os lugares delas em [`REAL`].
const TURNS: [(&str, u8); 4] = [
    ("onShellStart", START),
    ("onShellActivate", ACTIVATE),
    ("onShellFinish", END),
    ("checkAttackHitEvent", HIT),
];

/// Uma casca daqui, no ar.
struct Own {
    shell: usize,
    number: u32,
    /// O tiro foi de um amigo, e o jogo dele já contou o dano: só fere quem joga aqui.
    soft: bool,
}

/// A casca de um inimigo que outro jogo move, nascida aqui: a que a sala anunciar com o mesmo dono e o mesmo tipo é esta.
struct Twin {
    foe: u32,
    kind: u32,
    until: Instant,
    /// Estourou na mão dele, por um tiro daqui.
    burst: bool,
}

/// Uma cópia que ainda não nasceu.
struct Pending {
    by: u32,
    toss: Toss,
    since: Instant,
    /// O gerador que já recebeu o pedido, e o que havia nele antes.
    asked: Option<Asked>,
    end: Option<([f32; 3], bool)>,
}

#[derive(Clone, Copy)]
struct Asked {
    maker: usize,
    which: usize,
    /// O dono e o que a casca leva: voltam ao que eram assim que a cópia nasce.
    before: [Option<usize>; 2],
    /// A cabeça de quem a jogou.
    head: usize,
}

/// De quem é uma casca que começa.
enum Born {
    Ours,
    /// A cópia que se pediu: já é seguida.
    Copy,
    /// A cópia que se pediu, mas que não dá para seguir: não pode voar, nem ser contada como daqui.
    Lost,
}

/// Uma cópia no ar. O objeto tem um dono a mais enquanto está aqui.
struct Copied {
    shell: usize,
    by: u32,
    toss: Toss,
    since: Instant,
    end: Option<([f32; 3], bool)>,
}

#[derive(Default)]
struct State {
    news: Vec<Throw>,
    own: Vec<Own>,
    pending: Vec<Pending>,
    copies: Vec<Copied>,
    /// Geradores de explosão de uma cópia: só ferem quem joga aqui.
    blasts: Vec<usize>,
    /// Geradores a devolver a quem os tinha.
    back: Vec<Asked>,
    twins: Vec<Twin>,
    /// As que já passaram por [`settle`] e ainda não acabaram.
    begun: Vec<usize>,
    /// Inimigos daqui em que um amigo acertou a arma: por fazer, e já estourando até esta hora.
    asked: Vec<u32>,
    soft: Vec<(u32, Instant)>,
    /// Quem está no mundo: o `HeadUpdater`, o número, e se é este jogo que o move. Zero = quem joga aqui.
    people: Vec<(usize, u32, bool)>,
    count: u32,
}

static STATE: Mutex<State> = Mutex::new(State {
    news: Vec::new(),
    own: Vec::new(),
    pending: Vec::new(),
    copies: Vec::new(),
    blasts: Vec::new(),
    back: Vec::new(),
    twins: Vec::new(),
    begun: Vec::new(),
    asked: Vec::new(),
    soft: Vec::new(),
    people: Vec::new(),
    count: 0,
});
/// A sala está aberta: fora dela, nada se conta.
static ON: AtomicBool = AtomicBool::new(false);
/// O corpo e a cabeça de quem joga aqui (`via.GameObject`).
static ME: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
/// A função do jogo, pela classe e pela vez ([`TURNS`]).
static REAL: RwLock<Option<HashMap<(u64, u8), usize>>> = RwLock::new(None);
static GAME: OnceLock<Game> = OnceLock::new();

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn object(at: usize) -> Object {
    std::ptr::with_exposed_provenance_mut(at)
}

fn address(of: Object) -> usize {
    of.expose_provenance()
}

/// Os campos de uma família de cascas: cada uma tem a sua classe genérica por cima, e a sua tabela.
struct Parts {
    family: Family,
    state: Slot,
    speed: Slot,
    old: Slot,
}

/// O que só a família das granadas tem.
struct Bomb {
    family: Family,
    blast: Slot,
    finished: Slot,
    ends: Slot,
    lit: Vec<(Family, Slot)>,
}

/// A garrafa: não explode, quebra, e o fogo nasce do chão.
struct Bottle {
    family: Family,
    /// `BrokenStep`: zero = inteira.
    broken: Slot,
    /// `_ImmediateBreak`: o jogo a quebra no próximo passo dela.
    breaks: Slot,
}

/// Uma casca que estourou na mão de quem a tinha.
struct Burst {
    family: Family,
    flag: Slot,
    /// O gerador já a manda acabar ao montá-la: ela nunca passa por `onShellStart`.
    at_once: bool,
}

/// Um gerador que se sabe usar.
struct Maker {
    record: u64,
    data: Slot,
    owner: Slot,
    info: Slot,
    loader: Slot,
    /// A classe de cima do que solta uma rajada ([`VOLLEY`]).
    one: Option<u64>,
    /// O número de `getGenerateInfo`: o que a casca precisa que o próprio gerador prepare.
    prepares: i16,
}

struct Game {
    parts: Vec<Parts>,
    bomb: Bomb,
    bottle: Bottle,
    /// O gerador do fogo ou da poça, em cada casca que o tem.
    fires: Vec<(Family, Slot)>,
    acid: Family,
    bursts: Vec<Burst>,
    /// Um por nome de [`MAKERS`]. Vazio = este jogo não o tem.
    makers: Vec<Option<Maker>>,
    /// O número de `requestGenerate`.
    ask: i16,
    makes: Slot,
    head: Slot,
    victim: Slot,
    kind: Slot,
    pooled: Slot,
    /// O que a casca avisa ao gerador que a fez, desde que nasce.
    tells: Slot,
    generators: Family,
    words: Words,
    bodies: Family,
    get_head: Get,
    get_body: Get,
    whole: [Get; 2],
    owner: Get,
    transform: Get,
    at: Where,
    turn: Where,
    place: Place,
    scene: GetStatic,
    all: With,
}

impl Game {
    fn parts(&self, shell: Object) -> Option<&Parts> {
        self.parts.iter().find(|p| p.family.has(shell))
    }

    /// Ainda está no mundo? A casca destruída perde o objeto.
    fn spot(&self, c: Object, of: Object) -> Option<Object> {
        some((self.transform)(c, some((self.owner)(c, of))?))
    }

    fn pose(&self, c: Object, of: Object) -> Option<([f32; 3], [f32; 4])> {
        let spot = self.spot(c, of)?;
        let (mut at, mut turn) = (Four::default(), Four::default());
        (self.at)(&mut at, c, spot);
        (self.turn)(&mut turn, c, spot);
        let [x, y, z, _] = at.0;
        Some(([x, y, z], turn.0))
    }

    /// O gerador que fez esta casca. O campo que o diz só é preenchido em `onShellStart`, com o primeiro que houver no objeto do dono: a que
    /// estoura na mão nunca passa por lá, e a cópia pode ter vindo da arma de outro inimigo.
    fn source(&self, shell: Object) -> Option<Object> {
        let told = self.tells.get(shell).map(targets).unwrap_or_default();
        let told = told.into_iter().rev().find(|t| self.generators.has(*t));
        told.or_else(|| self.makes.get(shell))
    }

    fn maker_of(&self, shell: Object) -> Option<(Object, Option<usize>)> {
        let maker = self.source(shell)?;
        let record = record_of(maker)?;
        Some((
            maker,
            self.makers
                .iter()
                .position(|m| m.as_ref().is_some_and(|m| m.record == record)),
        ))
    }

    /// A casca acaba no próximo passo dela, sem explodir.
    fn quench(&self, shell: Object) {
        if self.bomb.family.has(shell) {
            self.put(&self.bomb.ends, shell, &[1]);
        }
        if let Some(parts) = self.parts(shell) {
            self.put(&parts.state, shell, &FINISH.to_le_bytes());
        }
    }

    fn type_of(&self, maker: Object, which: &Maker) -> Option<u32> {
        ProcessMemory.u32(self.kind.at(which.data.get(maker)?)?)
    }

    /// Os geradores da explosão e do fogo desta casca.
    fn blasts_of(&self, shell: Object) -> [Option<usize>; 2] {
        let of = |family: &Family, slot: &Slot| {
            let has = family.has(shell);
            has.then(|| slot.get(shell).map(address))?
        };
        [
            of(&self.bomb.family, &self.bomb.blast),
            (self.fires.iter()).find_map(|(family, slot)| of(family, slot)),
        ]
    }

    /// Acaba onde a outra acabou, e ali explode? As que não batem no chão sozinhas.
    fn is_bomb(&self, shell: Object) -> bool {
        self.bomb.family.has(shell) && !self.acid.has(shell)
    }

    /// Estourou na mão, por um tiro ou por um golpe? Dito pelo próprio jogo.
    fn burst(&self, shell: Object) -> Option<&Burst> {
        let burst = self.bursts.iter().find(|b| b.family.has(shell))?;
        let on = ProcessMemory.u8(burst.flag.at(shell)?) == Some(1);
        on.then_some(burst)
    }

    /// Já explodiu, e agora só vai sumir?
    fn over(&self, shell: Object) -> bool {
        let on = |slot: &Slot| slot.at(shell).and_then(|at| ProcessMemory.u8(at)) == Some(1);
        on(&self.bomb.finished) || on(&self.bomb.ends)
    }

    /// A garrafa já se quebrou? `None` = não é uma garrafa.
    fn broken(&self, shell: Object) -> Option<bool> {
        if !self.bottle.family.has(shell) {
            return None;
        }
        Some(ProcessMemory.u32(self.bottle.broken.at(shell)?)? != 0)
    }

    fn put(&self, slot: &Slot, of: Object, bytes: &[u8]) -> bool {
        slot.at(of).is_some_and(|at| ProcessMemory.write(at, bytes))
    }
}

/// A função do jogo que a nossa substituiu, na classe desta casca.
fn real(shell: Object, turn: u8) -> Option<usize> {
    let record = record_of(shell)?;
    let real = REAL.read().unwrap_or_else(PoisonError::into_inner);
    real.as_ref()?.get(&(record, turn)).copied()
}

fn go_on(c: Object, shell: Object, turn: u8) {
    if let Some(at) = real(shell, turn) {
        // SAFETY: é a função que estava na tabela desta classe, com esta assinatura.
        let real = unsafe { std::mem::transmute::<usize, Do>(at) };
        real(c, shell);
    }
}

extern "system-unwind" fn started(c: Object, shell: Object) {
    let born = claim(shell);
    let flies = match &born {
        Born::Ours => true,
        // O jogo lê a cabeça de quem a jogou sem conferir.
        Born::Copy => GAME.get().is_some_and(|g| g.head.get(shell).is_some()),
        Born::Lost => false,
    };
    if flies {
        go_on(c, shell, START);
        settle(c, shell, matches!(born, Born::Copy));
    } else if let Some(game) = GAME.get() {
        game.quench(shell);
        return_all(game);
        tell("arremesso: uma cópia não pôde começar, e some");
    }
}

/// A que já estava na mão antes de voar começa aqui.
extern "system-unwind" fn activated(c: Object, shell: Object) {
    go_on(c, shell, ACTIVATE);
    settle(c, shell, false);
}

extern "system-unwind" fn finished(c: Object, shell: Object) {
    let at = GAME.get().and_then(|g| g.pose(c, shell));
    let broken = GAME.get().and_then(|g| g.broken(shell));
    let addr = address(shell);
    let known = {
        let mut state = state();
        let begun = state.begun.iter().position(|s| *s == addr);
        begun.map(|n| state.begun.swap_remove(n)).is_some()
            || state.copies.iter().any(|s| s.shell == addr)
    };
    let at_once = |g: &Game| g.burst(shell).is_some_and(|b| b.at_once) && !g.over(shell);
    if !known && GAME.get().is_some_and(at_once) {
        if matches!(claim(shell), Born::Ours) {
            settle(c, shell, false);
        }
        state().begun.retain(|s| *s != addr);
    }
    go_on(c, shell, END);
    let Some(game) = GAME.get() else { return };
    // A granada passa por aqui duas vezes: ao explodir, com isto ligado, e ao sumir. Vale a primeira. O que não é granada não explode.
    let bang = broken.unwrap_or_else(|| {
        game.bomb.family.has(shell)
            && (game.bomb.finished.at(shell)).and_then(|at| ProcessMemory.u8(at)) == Some(1)
    });
    let mut told = None;
    {
        let mut state = state();
        if let Some(n) = state.copies.iter().position(|s| s.shell == addr) {
            let copy = state.copies.swap_remove(n);
            // SAFETY: o dono a mais é o que [`claim`] deu.
            unsafe { let_go(shell) };
            told = Some(format!("cópia {} do amigo", copy.toss.number));
        } else if let Some(n) = state.own.iter().position(|s| s.shell == addr) {
            let number = state.own.swap_remove(n).number;
            if let Some((at, _)) = at {
                state.tell(Throw::End { number, at, bang });
            }
            told = Some(format!("casca {number}"));
        }
    }
    if let Some(what) = told {
        let at = at.map(|(at, _)| at);
        tell(&format!(
            "arremesso: {what} acabou em {at:.1?}, explodiu: {bang}"
        ));
    }
}

extern "system-unwind" fn hits(c: Object, shell: Object, damage: Object) -> bool {
    let only_me = {
        let (state, addr) = (state(), address(shell));
        let copy = state.copies.iter().any(|s| s.shell == addr);
        let soft = state.own.iter().any(|s| s.soft && s.shell == addr);
        copy || soft || GAME.get().is_some_and(|g| state.is_soft_blast(g, shell))
    };
    let fits = !only_me
        || GAME.get().is_some_and(|g| {
            let victim = g.victim.get(damage).map(address);
            victim.is_some_and(|v| ME.iter().any(|me| me.load(Acquire) == v))
        });
    if !fits {
        return false;
    }
    let Some(at) = real(shell, HIT) else {
        return false;
    };
    // SAFETY: é a função que estava na tabela desta classe, com esta assinatura.
    let real = unsafe { std::mem::transmute::<usize, Hits>(at) };
    real(c, shell, damage)
}

/// A casca que começa é uma cópia que se pediu? Passa então a ser seguida, antes de poder ferir alguém.
fn claim(shell: Object) -> Born {
    let Some(game) = GAME.get() else {
        return Born::Ours;
    };
    let Some(maker) = game.source(shell).map(address) else {
        return Born::Ours;
    };
    let head = game.head.get(shell).map(address);
    let blasts = game.blasts_of(shell);
    let mut state = state();
    // O mesmo gerador pode servir, na mesma hora, ao inimigo que o tem: a dele tem outra cabeça.
    let fits = |a: Asked| a.maker == maker && head.is_none_or(|head| head == a.head);
    let mut all = state.pending.iter();
    let found = all.position(|p| p.asked.is_some_and(fits));
    let Some((pending, asked)) = found.and_then(|n| {
        let pending = state.pending.remove(n);
        let asked = pending.asked?;
        Some((pending, asked))
    }) else {
        return Born::Ours;
    };
    state.back.push(asked);
    // SAFETY: o jogo acabou de passá-la. Sem um dono a mais, ela poderia sumir enquanto é seguida.
    if !unsafe { keep(shell) } {
        return Born::Lost;
    }
    state.only_me(blasts, true);
    state.copies.push(Copied {
        shell: address(shell),
        by: pending.by,
        toss: pending.toss,
        since: pending.since,
        end: pending.end,
    });
    Born::Copy
}

impl State {
    fn tell(&mut self, throw: Throw) {
        if self.news.len() < MOST {
            self.news.push(throw);
        }
    }

    /// A explosão destes só fere quem joga aqui, ou volta a ferir como no jogo: ele usa a mesma casca outra vez.
    fn only_me(&mut self, blasts: [Option<usize>; 2], on: bool) {
        for blast in blasts.into_iter().flatten() {
            self.blasts.retain(|b| *b != blast);
            if on {
                if self.blasts.len() >= MOST {
                    self.blasts.remove(0);
                }
                self.blasts.push(blast);
            }
        }
    }

    /// É a explosão ou o fogo de uma cópia? A da granada de quem joga aqui nunca é, mesmo que o gerador dela tenha nascido no endereço de um
    /// que já sumiu.
    fn is_soft_blast(&self, game: &Game, shell: Object) -> bool {
        if self.blasts.is_empty() {
            return false;
        }
        let head = game.head.get(shell).map(address);
        let mine = |(h, id, _): &(usize, u32, bool)| *id == 0 && Some(*h) == head;
        let maker = game.source(shell).map(address);
        !self.people.iter().any(mine) && maker.is_some_and(|m| self.blasts.contains(&m))
    }
}

/// Uma casca acabou de sair. A cópia segue com a velocidade que tinha no outro jogo; a daqui é contada.
fn settle(c: Object, shell: Object, copy: bool) {
    let Some(game) = GAME.get() else { return };
    let (Some(parts), addr) = (game.parts(shell), address(shell)) else {
        return;
    };
    if copy {
        let toss = state()
            .copies
            .iter()
            .find(|s| s.shell == addr)
            .map(|s| s.toss);
        if let Some(toss) = toss {
            let bytes: Vec<u8> = toss.speed.iter().flat_map(|v| v.to_le_bytes()).collect();
            game.put(&parts.speed, shell, &bytes);
            tell(&format!(
                "arremesso: cópia {} nasceu em {:.1?}",
                toss.number, toss.at
            ));
        }
        return_all(game);
        return;
    }
    {
        let mut state = state();
        // Nenhuma cópia é contada como daqui.
        if state.copies.iter().any(|s| s.shell == addr) {
            return;
        }
        state.only_me(game.blasts_of(shell), false);
        if state.begun.len() >= MOST {
            state.begun.remove(0);
        }
        state.begun.push(addr);
    }
    if !ON.load(Acquire) {
        return;
    }
    let Some(head) = game.head.get(shell).map(address) else {
        return;
    };
    let who = state().people.iter().find(|(h, ..)| *h == head).copied();
    let Some((_, id, leads)) = who.filter(|(_, id, _)| *id != 0) else {
        return;
    };
    let Some((maker, which)) = game.maker_of(shell) else {
        return tell(&format!("arremesso de {id:#x} que não vai: sem gerador"));
    };
    let Some(which) = which else {
        static ONCE: Mutex<Vec<u64>> = Mutex::new(Vec::new());
        let record = record_of(maker).unwrap_or(0);
        let mut told = ONCE.lock().unwrap_or_else(PoisonError::into_inner);
        if !told.contains(&record) {
            told.push(record);
            tell(&format!(
                "arremesso de {id:#x} que não vai: gerador {record:#x}"
            ));
        }
        return;
    };
    let kind = game.makers[which].as_ref();
    let kind = kind.and_then(|m| game.type_of(maker, m));
    let Some(kind) = kind.filter(|kind| *kind < EACH) else {
        return;
    };
    let kind = which as u32 * EACH + kind;
    let speed = parts.speed.at(shell).and_then(|at| {
        let read = |i: u64| ProcessMemory.u32(at + 4 * i).map(f32::from_bits);
        Some([read(0)?, read(1)?, read(2)?])
    });
    let Some((speed, (at, turn))) = speed.zip(game.pose(c, shell)) else {
        return;
    };
    let burst = game.burst(shell).is_some();
    // A que estoura na mão não voou: a velocidade é a de outra vez.
    let speed = if burst { [0.0; 3] } else { speed };
    let mut state = state();
    let now = Instant::now();
    if !leads {
        state.twins.retain(|t| now < t.until);
        state.twins.push(Twin {
            foe: id,
            kind,
            until: now + if burst { LATE } else { TWIN },
            burst,
        });
        // A cópia chegou antes da daqui: some sem explodir.
        let mut came = false;
        let same =
            |toss: &Toss, since: Instant| toss.foe == id && toss.kind == kind && now - since < TWIN;
        state.pending.retain_mut(|p| {
            let twin = same(&p.toss, p.since);
            came |= twin;
            if twin {
                p.end = Some((p.toss.at, false));
            }
            !twin || p.asked.is_some()
        });
        let mut all = state.copies.iter_mut();
        if let Some(twin) = all.find(|s| same(&s.toss, s.since)) {
            twin.end = Some((twin.toss.at, false));
            came = true;
        }
        // Os dois atiraram quase juntos: lá ela já estourou.
        if burst && !came {
            state.count += 1;
            let number = state.count;
            state.tell(Throw::Burst {
                number,
                kind,
                foe: id,
            });
        }
        drop(state);
        if burst {
            tell(&format!(
                "arremesso: a arma de {id:#x} estourou na mão com um tiro daqui, em {at:.1?}; avisado: {}",
                !came
            ));
        }
        return;
    }
    let soft = state.soft.iter().position(|(foe, _)| burst && *foe == id);
    let soft = soft.map(|n| state.soft.swap_remove(n).1);
    let soft = soft.is_some_and(|until| now < until);
    if soft {
        state.only_me(game.blasts_of(shell), true);
    }
    state.own.retain(|s| s.shell != addr);
    if state.own.len() >= MOST {
        state.own.remove(0);
    }
    state.count += 1;
    let number = state.count;
    state.own.push(Own {
        shell: addr,
        number,
        soft,
    });
    state.tell(Throw::Out(Toss {
        number,
        kind,
        foe: id,
        at,
        speed,
        turn,
    }));
    drop(state);
    tell(&format!(
        "arremesso: casca {number} de {id:#x}, tipo {kind}, saiu de {at:.1?} a {speed:.1?}{}",
        match (burst, soft) {
            (true, true) => "; estourou na mão, pelo tiro do amigo",
            (true, false) => "; estourou na mão",
            _ => "",
        }
    ));
}

/// Uma classe de casca, e o número das funções dela que passam por nós.
struct Class {
    record: u64,
    name: String,
    slots: Vec<(u8, i16)>,
    done: bool,
}

pub struct Calls {
    classes: Mutex<Vec<Class>>,
    /// O que ficou de fora sem impedir o resto.
    pub lacks: Vec<String>,
    /// Os tipos de casca pelo nome, para as provas.
    #[cfg(debug_assertions)]
    kinds: Vec<(String, i64)>,
}

/// As classes de cima de uma, começando por ela.
fn up(types: &Db, of: Type) -> impl Iterator<Item = Type> + '_ {
    std::iter::successors(Some(of), |of| types.parent(*of)).take(32)
}

/// O número de uma função na tabela da classe. O endereço de muitas delas o jogo só preenche depois de aberto: vale o da tabela, na hora.
fn slot_of(types: &Db, class: &str, name: &str, params: usize) -> Result<i16, String> {
    let none = || format!("não achei {class}.{name}");
    let first = types.find(class).ok_or_else(none)?;
    let mut all = up(types, first).flat_map(|t| types.methods(t));
    let found = all.find(|m| m.name == name && m.params.len() == params && m.slot >= 0);
    found.map(|m| m.slot).ok_or_else(none)
}

impl Maker {
    fn find(types: &Db, class: &str) -> Result<Self, String> {
        let none = || format!("não achei {class}");
        let own = types.find(class).ok_or_else(none)?;
        let above = types.parent(own).filter(|_| class == VOLLEY);
        Ok(Self {
            record: types.record(own),
            one: above.map(|t| types.record(t)),
            data: Slot::of(types, class, "_UserData")?,
            owner: Slot::of(types, class, "_OwnerInterface")?,
            info: Slot::of(types, class, "_GenerateInfo")?,
            loader: Slot::of(types, class, "_PrefabController")?,
            prepares: slot_of(types, class, "getGenerateInfo", 0)?,
        })
    }
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        const OBJECT: &str = "via.GameObject";
        const SPOT: &str = "via.Transform";
        const WHO: &str = "chainsaw.CharacterContext";
        const SHELL: &str = "chainsaw.ShellBase";
        const DATA: &str = "chainsaw.ShellGeneratorBaseUserData";
        let parts = THROWN.iter().map(|class| {
            Ok(Parts {
                family: Family::of(types, class)?,
                state: Slot::of(types, class, "_State")?,
                speed: Slot::of(types, class, "_CurrentMoveVec")?,
                old: Slot::of(types, class, "_OldPosition")?,
            })
        });
        let back =
            |class: &str, name: &str| Slot::of(types, class, &format!("<{name}>k__BackingField"));
        let burst = |class: &str, flag: &str, at_once: bool| {
            Ok(Burst {
                family: Family::of(types, class)?,
                flag: Slot::of(types, class, flag)?,
                at_once,
            })
        };
        // Sem isto só falta o tiro na arma: o arremesso continua.
        let (mut lacks, mut bursts) = (Vec::new(), Vec::new());
        for found in [
            burst(DYNAMITE, "_ImmediateExplosion", true),
            burst(MOLOTOV, "_ImmediateBreak", false),
        ] {
            match found {
                Ok(burst) => bursts.push(burst),
                Err(why) => {
                    let why: String = why;
                    lacks.push(format!("o que estoura na mão não vai: {why}"));
                }
            }
        }
        // O que este jogo não tem sai sozinho. O lugar dele fica: os números são os mesmos em todos os computadores.
        let makers = MAKERS.iter().enumerate().map(|(n, class)| {
            if n >= SEEN && !cfg!(debug_assertions) {
                return None;
            }
            let found = Maker::find(types, class);
            let left = |why| lacks.push(format!("este arremesso não vai: {why}"));
            found.map_err(left).ok()
        });
        let makers: Vec<_> = makers.collect();
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        let game = unsafe {
            Game {
                parts: parts.collect::<Result<_, String>>()?,
                bomb: Bomb {
                    family: Family::of(types, THROWN[0])?,
                    blast: back(THROWN[0], "BombShellGenerator")?,
                    finished: back(THROWN[0], "IsFinish")?,
                    ends: back(THROWN[0], "IsEnd")?,
                    lit: (LIT.iter())
                        .map(|(class, field)| {
                            Ok((Family::of(types, class)?, Slot::of(types, class, field)?))
                        })
                        .collect::<Result<_, String>>()?,
                },
                bottle: Bottle {
                    family: Family::of(types, MOLOTOV)?,
                    broken: Slot::of(types, MOLOTOV, "_BrokenStep")?,
                    breaks: Slot::of(types, MOLOTOV, "_ImmediateBreak")?,
                },
                fires: (FIRES.iter())
                    .map(|class| {
                        let maker = Slot::of(types, class, "EmberShellGenerator")?;
                        Ok((Family::of(types, class)?, maker))
                    })
                    .collect::<Result<_, String>>()?,
                acid: Family::of(types, ACID)?,
                bursts,
                makers,
                ask: slot_of(types, MAKERS[0], "requestGenerate", 4)?,
                makes: back(SHELL, "OwnerShellGenerator")?,
                head: back(SHELL, "AttackOwnerHead")?,
                victim: back("chainsaw.collision.ContactInfo", "DamageGameObject")?,
                kind: Slot::of(types, DATA, "_ShellType")?,
                pooled: Slot::of(types, DATA, "_ObjectPoolEnable")?,
                tells: Slot::of(types, SHELL, "AttackEnableDelegate")?,
                generators: Family::of(types, "chainsaw.ShellGeneratorBase")?,
                words: Words::find(types)?,
                bodies: Family::of(types, "chainsaw.CharacterBodyUpdater")?,
                get_head: function(types, WHO, "get_HeadUpdater", &[])?,
                get_body: function(types, WHO, "get_BodyUpdater", &[])?,
                whole: [
                    function(types, WHO, "get_BodyGameObject", &[])?,
                    function(types, WHO, "get_HeadGameObject", &[])?,
                ],
                owner: function(types, "via.Component", "get_GameObject", &[])?,
                transform: function(types, OBJECT, "get_Transform", &[])?,
                at: function(types, SPOT, "get_Position", &[])?,
                turn: function(types, SPOT, "get_Rotation", &[])?,
                place: function(types, SPOT, "set_Position", &[])?,
                scene: function(types, "via.SceneManager", "get_CurrentScene", &[])?,
                all: function(types, "via.Scene", "findComponents", &["System.Type"])?,
            }
        };
        let classes = Self::classes(types)?;
        let mut kinds = types.constants("chainsaw.ShellDefine.Type");
        // "Invalid" vale -1: não é tipo de casca nenhuma.
        kinds.retain(|(name, _)| name != "Invalid");
        let wide = kinds.iter().filter(|(_, n)| !(0..EACH.into()).contains(n));
        let wide: Vec<_> = wide.map(|(name, n)| format!("{name} = {n}")).collect();
        if kinds.is_empty() || !wide.is_empty() {
            lacks.push(format!("estes tipos de casca não vão: {wide:?}"));
        }
        _ = GAME.set(game);
        Ok(Self {
            classes: Mutex::new(classes),
            lacks,
            #[cfg(debug_assertions)]
            kinds,
        })
    }

    fn classes(types: &Db) -> Result<Vec<Class>, String> {
        let mut tops = Vec::new();
        for class in THROWN.into_iter().chain(BLASTS) {
            let top = types
                .find(class)
                .ok_or_else(|| format!("não achei {class}"))?;
            // A explosão só passa por nós para se saber quem ela fere.
            let turns = TURNS
                .iter()
                .filter(|(_, turn)| !BLASTS.contains(&class) || *turn == HIT);
            let slots = turns.map(|(name, turn)| {
                let params = usize::from(*turn == HIT);
                Ok((*turn, slot_of(types, class, name, params)?))
            });
            tops.push((top, slots.collect::<Result<Vec<_>, String>>()?));
        }
        let all = (1..types.len() as u32).map(Type).filter_map(|t| {
            let mut above = up(types, t);
            let (_, slots) = above.find_map(|t| tops.iter().find(|(top, _)| *top == t))?;
            Some(Class {
                record: types.record(t),
                name: types.name(t)?,
                slots: slots.clone(),
                done: false,
            })
        });
        Ok(all.collect())
    }

    /// Põe as nossas funções nas classes que o jogo já usou: a tabela de cada uma só existe depois da primeira. Devolve as novas.
    fn hook(&self) -> Vec<String> {
        let mut new = Vec::new();
        let mut classes = self.classes.lock().unwrap_or_else(PoisonError::into_inner);
        for class in classes.iter_mut().filter(|class| !class.done) {
            let places = class.slots.iter().map(|(turn, slot)| {
                let (at, real) = virtuals::entry_of(class.record, *slot)?;
                (real != 0).then_some((*turn, at, real))
            });
            let Some(places) = places.collect::<Option<Vec<_>>>() else {
                continue;
            };
            class.done = true;
            {
                let mut real = REAL.write().unwrap_or_else(PoisonError::into_inner);
                let real = real.get_or_insert_default();
                for (turn, _, was) in &places {
                    real.insert((class.record, *turn), *was as usize);
                }
            }
            for (turn, at, _) in &places {
                let ours = match *turn {
                    START => started as Do as usize,
                    ACTIVATE => activated as Do as usize,
                    END => finished as Do as usize,
                    _ => hits as Hits as usize,
                };
                // SAFETY: o banco diz que este é o número dela, e a nossa tem a mesma assinatura; a DLL nunca é descarregada.
                if let Err(why) = unsafe { virtuals::replace(*at, ours) } {
                    tell(&format!("arremesso: {} fica como está: {why}", class.name));
                }
            }
            if places.len() > 1 {
                new.push(class.name.clone());
            }
        }
        let bare = classes.iter().filter(|c| !c.done && c.slots.len() > 1);
        if !new.is_empty() {
            let (n, left) = (new.len(), bare.count());
            tell(&format!("arremesso: {n} classes prontas, faltam {left}"));
        }
        new
    }

    fn in_scene(&self, c: Object, game: &Game, class: &str) -> Vec<Object> {
        let all = || {
            let (scene, class) = (some((game.scene)(c))?, game.words.class(c, class)?);
            some((game.all)(c, scene, class))
        };
        let all = all().map(array).unwrap_or_default().into_iter();
        all.filter_map(some).collect()
    }

    /// Um quadro da sala: quem está no mundo, e se é este jogo que move cada inimigo.
    pub fn step(&self, c: Object, all: &[Being], follows: impl Fn(u32) -> bool) {
        let Some(game) = GAME.get() else { return };
        let mut people = Vec::new();
        for b in all.iter().filter(|b| matches!(b.is, Is::Player | Is::Foe)) {
            let me = b.is == Is::Player;
            if me {
                for (place, get) in ME.iter().zip(game.whole) {
                    place.store(some(get(c, b.who)).map_or(0, address), Release);
                }
            }
            if let Some(head) = some((game.get_head)(c, b.who)) {
                let id = if me { 0 } else { b.code };
                people.push((address(head), id, me || !follows(b.code)));
            }
        }
        state().people = people;
        ON.store(true, Release);
        // A primeira casca de uma classe começou antes de as nossas funções estarem nela.
        for class in self.hook() {
            for shell in self.in_scene(c, game, &class) {
                let flying = game.parts(shell).and_then(|p| p.state.at(shell));
                if flying.and_then(|at| ProcessMemory.u32(at)) == Some(FLYING) {
                    match claim(shell) {
                        Born::Ours => settle(c, shell, false),
                        Born::Copy => settle(c, shell, true),
                        Born::Lost => game.quench(shell),
                    }
                }
            }
        }
        return_all(game);
        self.ask(c, game, all);
        end_copies(c, game);
        #[cfg(debug_assertions)]
        self.prove(c, game, all);
    }

    /// Pede ao jogo as cópias que faltam. Um pedido de cada vez em cada gerador.
    fn ask(&self, c: Object, game: &Game, all: &[Being]) {
        let (waiting, busy) = {
            let mut state = state();
            // O que já foi pedido ao jogo ainda pode nascer: então some na hora, sem explodir. Sem dono, ele derrubaria o jogo.
            for p in state.pending.iter_mut().filter(|p| p.asked.is_some()) {
                if p.since.elapsed() > LATE {
                    p.end = Some((p.toss.at, false));
                }
            }
            let is_late = |p: &mut Pending| {
                p.since.elapsed() > if p.asked.is_some() { LONGEST } else { LATE }
            };
            let late: Vec<_> = state.pending.extract_if(.., is_late).collect();
            for p in late {
                tell(&format!(
                    "arremesso: a cópia {} não nasceu (tipo {}, pedida: {})",
                    p.toss.number,
                    p.toss.kind,
                    p.asked.is_some()
                ));
                state.back.extend(p.asked);
            }
            let busy: Vec<_> = state.pending.iter().filter_map(|p| p.asked).collect();
            let waiting = state.pending.iter().filter(|p| p.asked.is_none());
            let waiting: Vec<_> = waiting.map(|p| (p.by, p.toss)).collect();
            (waiting, busy)
        };
        let mut taken: Vec<_> = busy.iter().map(|a| a.maker).collect();
        for (by, toss) in waiting {
            let who = all.iter().find(|b| b.code == toss.foe).map(|b| b.who);
            let owner = who.and_then(|who| some((game.get_body)(c, who)));
            let head = who.and_then(|who| some((game.get_head)(c, who)));
            let owner = owner.filter(|b| game.bodies.has(*b));
            let Some((owner, head)) = owner.zip(head) else {
                continue;
            };
            let found = self.maker(c, game, toss.kind, &taken);
            let Some((maker, which)) = found else {
                continue;
            };
            let Some(m) = &game.makers[which] else {
                continue;
            };
            let asks = match m.one {
                Some(above) => virtuals::entry_of(above, game.ask).filter(|(_, real)| *real != 0),
                None => virtuals::entry(maker, game.ask),
            };
            let calls = asks.zip(virtuals::entry(maker, m.prepares));
            let Some(((_, ask), (_, prepare))) = calls else {
                continue;
            };
            // SAFETY: o banco diz que são as funções destes números, com estas assinaturas.
            let (ask, prepare) = unsafe {
                (
                    std::mem::transmute::<usize, Ask>(ask as usize),
                    std::mem::transmute::<usize, Get>(prepare as usize),
                )
            };
            let before = [&m.owner, &m.info].map(|slot| {
                // SAFETY: o gerador o guarda; com um dono a mais, ele volta inteiro.
                let old = slot.get(maker).filter(|old| unsafe { keep(*old) });
                old.map(address)
            });
            // SAFETY: está na cena. Solto quando o gerador voltar a ser de quem era.
            if !unsafe { keep(maker) } {
                continue;
            }
            let asked = Asked {
                maker: address(maker),
                which,
                before,
                head: address(head),
            };
            {
                let mut state = state();
                let mut all = state.pending.iter_mut();
                let Some(p) = all.find(|p| p.by == by && p.toss.number == toss.number) else {
                    continue;
                };
                p.asked = Some(asked);
            }
            taken.push(asked.maker);
            let info = prepare(c, maker);
            let [x, y, z] = toss.at;
            let (at, turn) = (Four([x, y, z, 0.0]), Four(toss.turn));
            ask(c, maker, &at, &turn, info, owner);
        }
    }

    /// Um gerador deste tipo que esteja na cena e livre: na arma do próprio inimigo ou na de outro.
    fn maker(&self, c: Object, game: &Game, kind: u32, taken: &[usize]) -> Option<(Object, usize)> {
        let which = (kind / EACH) as usize;
        // Um número que esta versão não conhece fica sem cópia.
        let m = game.makers.get(which)?.as_ref()?;
        let all = self.in_scene(c, game, MAKERS[which]).into_iter();
        let mut all = all
            .filter(|o| record_of(*o) == Some(m.record) && !taken.contains(&address(*o)))
            .filter(|o| game.type_of(*o, m) == Some(kind % EACH))
            .filter(|o| game.spot(c, *o).is_some());
        let ready = |o: &Object| {
            let pooled = m.data.get(*o).and_then(|d| game.pooled.at(d));
            m.loader.get(*o).is_some() || pooled.and_then(|at| ProcessMemory.u8(at)) == Some(1)
        };
        Some((all.find(ready)?, which))
    }

    /// A sala diz que um objeto saiu, ou acabou, no jogo de um amigo.
    pub fn toss(&self, by: u32, throw: &Throw) {
        let mut state = state();
        match *throw {
            Throw::Out(toss) => {
                let now = Instant::now();
                let same = |t: &Twin| toss.foe == t.foe && toss.kind == t.kind && now < t.until;
                if state.twins.iter().any(same) {
                    drop(state);
                    return tell(&format!(
                        "arremesso: a {} do amigo também nasceu aqui",
                        toss.number
                    ));
                }
                if state.pending.len() < MOST {
                    state.pending.push(Pending {
                        by,
                        toss,
                        since: now,
                        asked: None,
                        end: None,
                    });
                }
            }
            Throw::Burst { foe, .. } => {
                if state.asked.len() < MOST {
                    state.asked.push(foe);
                }
            }
            Throw::End { number, at, bang } => {
                let end = Some((at, bang));
                let mut copies = state.copies.iter_mut();
                if let Some(s) = copies.find(|s| s.by == by && s.toss.number == number) {
                    s.end = end;
                    return;
                }
                let mut pending = state.pending.iter_mut();
                if let Some(p) = pending.find(|p| p.by == by && p.toss.number == number) {
                    p.end = end;
                }
            }
        }
    }

    /// As provas, por arquivos ao lado do de `MODBRIDGE_PERGUNTA`:
    /// - `bombas-no-ar.txt`: o registro diz onde está cada uma no ar, duas vezes por segundo;
    /// - `bomba-dele.txt`: joga uma cópia quando o texto muda. Ver o aviso em [`Calls::prove`].
    #[cfg(debug_assertions)]
    fn prove(&self, c: Object, game: &Game, all: &[Being]) {
        let Some(me) = all.iter().find(|b| b.is == Is::Player) else {
            return;
        };
        let friend = all.iter().find(|b| b.is == Is::Person).unwrap_or(me).code;
        static LAST: Mutex<(String, Option<Instant>)> = Mutex::new((String::new(), None));
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if super::has_beside("bombas-no-ar.txt")
            && last
                .1
                .is_none_or(|at| at.elapsed() > Duration::from_millis(500))
        {
            last.1 = Some(Instant::now());
            let (own, copies): (Vec<_>, Vec<_>) = {
                let state = state();
                let own = state.own.iter().map(|s| (s.shell, s.number));
                let copies = state.copies.iter().map(|s| (s.shell, s.toss.number));
                (own.collect(), copies.collect())
            };
            for (what, (shell, number)) in (own.into_iter().map(|s| ("casca", s)))
                .chain(copies.into_iter().map(|s| ("cópia", s)))
            {
                let at = game.pose(c, object(shell)).map(|(at, _)| at);
                tell(&format!("no ar: {what} {number} em {at:.2?}"));
            }
        }
        let wanted = if super::has_beside("bomba-dele.txt") {
            crate::carry::written("bomba-dele.txt")
        } else {
            String::new()
        };
        if wanted == last.0 {
            return;
        }
        last.0.clone_from(&wanted);
        drop(last);
        let words: Vec<_> = wanted.split_whitespace().collect();
        let [maker, kind, numbers @ ..] = words.as_slice() else {
            return;
        };
        let maker = MAKERS.iter().position(|name| name.ends_with(maker));
        // "?" = o tipo que o gerador presente tiver.
        let there = |which: usize| {
            let m = game.makers[which].as_ref()?;
            let all = self.in_scene(c, game, MAKERS[which]).into_iter();
            all.filter(|o| record_of(*o) == Some(m.record))
                .find_map(|o| game.type_of(o, m))
        };
        let kind = match *kind {
            "?" => maker.and_then(there).map(i64::from),
            name => (self.kinds.iter()).find_map(|(n, kind)| (n == name).then_some(*kind)),
        };
        let numbers: Vec<f32> = numbers.iter().filter_map(|n| n.parse().ok()).collect();
        let here = some((game.get_body)(c, me.who)).and_then(|body| game.pose(c, body));
        let (Some(maker), Some(kind), Some((here, _))) = (maker, kind, here) else {
            return tell("bomba-dele: <gerador na cena> <tipo ou ?> [x y z] vx vy vz");
        };
        let (at, speed) = match numbers[..] {
            [a, b, c] => ([here[0], here[1] + 1.6, here[2]], [a, b, c]),
            [x, y, z, a, b, c] => ([x, y, z], [a, b, c]),
            _ => return tell("bomba-dele: faltam números"),
        };
        let Some(foe) = all.iter().find(|b| b.is == Is::Foe).map(|b| b.code) else {
            return tell("bomba-dele: não há inimigo aqui para jogá-la");
        };
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1 << 24);
        self.toss(
            friend,
            &Throw::Out(Toss {
                number: COUNT.fetch_add(1, Relaxed),
                kind: maker as u32 * EACH + kind as u32,
                foe,
                at,
                speed,
                turn: [0.0, 0.0, 0.0, 1.0],
            }),
        );
        tell(&format!("bomba-dele: pedida em {at:.1?} a {speed:.1?}"));
    }
}

fn return_all(game: &Game) {
    let back = std::mem::take(&mut state().back);
    for asked in back {
        give_back(game, asked);
    }
}

/// O gerador volta a ter o dono que tinha: a próxima é dele.
fn give_back(game: &Game, asked: Asked) {
    let maker = object(asked.maker);
    let which = game.makers[asked.which].iter();
    let slots = which.flat_map(|m| [&m.owner, &m.info]);
    for (slot, old) in slots.zip(asked.before) {
        let Some(at) = slot.at(maker) else { continue };
        let now = slot.get(maker);
        let new = old.unwrap_or(0) as u64;
        if ProcessMemory.write(at, &new.to_le_bytes())
            && let Some(now) = now
        {
            // SAFETY: era o campo que o tinha como dono, e o que estava antes já traz o seu.
            unsafe { let_go(now) };
        }
    }
    // SAFETY: o dono a mais é o que o pedido deu.
    unsafe { let_go(maker) };
}

/// Leva as cópias que acabaram no outro jogo ao lugar em que acabaram lá, e deixa o jogo explodi-las.
fn end_copies(c: Object, game: &Game) {
    let over: Vec<_> = {
        let state = state();
        let all = state.copies.iter();
        let over = all.filter(|s| s.end.is_some() || s.since.elapsed() > LONGEST);
        over.map(|s| (s.shell, s.end)).collect()
    };
    for (addr, end) in over {
        let shell = object(addr);
        let (Some(spot), Some(parts)) = (game.spot(c, shell), game.parts(shell)) else {
            state().copies.retain(|s| s.shell != addr);
            // SAFETY: o dono a mais é o que [`claim`] deu.
            unsafe { let_go(shell) };
            continue;
        };
        let bomb = game.is_bomb(shell);
        let bang = end.is_some_and(|(_, bang)| bang);
        if let Some((at, _)) = end.filter(|_| bomb) {
            let [x, y, z] = at;
            (game.place)(c, spot, &Four([x, y, z, 0.0]));
            let bytes: Vec<u8> = at.iter().flat_map(|v| v.to_le_bytes()).collect();
            game.put(&parts.old, shell, &bytes);
        }
        // Daqui em diante o jogo a acaba, e ela sai da lista em [`finished`]. Se não acabar, a próxima vez é só no prazo.
        let wait = if end.is_some() && !bomb {
            LANDS
        } else {
            LONGEST
        };
        if let Some(s) = state().copies.iter_mut().find(|s| s.shell == addr) {
            s.end = None;
            s.since = (Instant::now() + wait)
                .checked_sub(LONGEST)
                .unwrap_or(s.since);
        }
        if end.is_some() && !bomb {
            continue;
        }
        if bang && let Some(broken) = game.broken(shell) {
            if !broken {
                game.put(&game.bottle.breaks, shell, &[1]);
            }
            continue;
        }
        if bang {
            let lit = game.bomb.lit.iter().find(|(family, _)| family.has(shell));
            if let Some((_, lit)) = lit {
                game.put(lit, shell, &[1]);
            }
        } else if bomb {
            game.put(&game.bomb.ends, shell, &[1]);
        }
        // É só isto que `endShell` faz: a casca acaba no próximo passo dela.
        game.put(&parts.state, shell, &FINISH.to_le_bytes());
    }
}

/// Os inimigos daqui em que um amigo acertou a arma que estoura, desde a última pergunta.
pub fn bursts_asked() -> Vec<u32> {
    std::mem::take(&mut state().asked)
}

#[cfg(debug_assertions)]
pub fn ask_burst(foe: u32) {
    state().asked.push(foe);
}

/// A próxima que estourar na mão deste inimigo só fere quem joga aqui.
pub fn soften(foe: u32) {
    let mut state = state();
    let now = Instant::now();
    state.soft.retain(|(id, until)| *id != foe && now < *until);
    state.soft.push((foe, now + LATE));
}

/// Um tiro daqui acabou de estourar a arma dele, e o jogo que o move talvez ainda não saiba?
pub fn burst_here(foe: u32) -> bool {
    let (state, now) = (state(), Instant::now());
    let mut twins = state.twins.iter();
    twins.any(|t| t.burst && t.foe == foe && now < t.until)
}

/// Uma cópia do que ele jogou ainda vai ser pedida, talvez ao gerador que está na arma dele?
pub fn awaits(foe: u32) -> bool {
    let state = state();
    let mut all = state.pending.iter();
    all.any(|p| p.asked.is_none() && p.toss.foe == foe)
}

/// O que foi arremessado neste jogo desde a última pergunta.
pub fn throws() -> Vec<Throw> {
    std::mem::take(&mut state().news)
}

/// Fim da sala: nada mais se conta. As cópias no ar seguem até o fim delas.
pub fn end() {
    ON.store(false, Release);
    let mut state = state();
    state.pending.retain(|p| p.asked.is_some());
    state.news.clear();
    state.own.clear();
    state.twins.clear();
    state.asked.clear();
    state.soft.clear();
    let back = std::mem::take(&mut state.back);
    drop(state);
    if let Some(game) = GAME.get() {
        for asked in back {
            give_back(game, asked);
        }
    }
}

//! As cenas da história começam para a sala inteira. Toda cena do jogo, venha de um lugar pisado, de uma porta, de um chefe ou de outra
//! cena, é um pedido à mesma claquete (`ClapperboardMediator`), que cria um trabalho e o manda começar. O que o jogo só mostra uma vez é
//! história: esse começo fica para depois, com a pessoa ainda livre para andar, até os amigos por perto chegarem também.
//!
//! As de conversa e as que correm sem parar ninguém não esperam, nem os movimentos de um botão ou de um baú, que se repetem à vontade.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

use mb_coop::{
    Line, Pull, SCENE_WAITS, SceneId as Which, Scenes as State, Write, scene_key as key,
};
use mb_loader::memory::{Memory, ProcessMemory};
use mb_re_types::db::Db;
use mb_re_types::engine::Object;
use mb_re_types::object::{Slot, function, some, text};
use mb_re_types::virtuals;
use mb_re_types::words::Words;

use super::tell;

const BOARD: &str = "chainsaw.ClapperboardMediator";
const EVENTS: &str = "chainsaw.TimelineEventMediator";
/// O trabalho de cada tipo de cena, onde está o pedido dela e o número do tipo (`CameraType`).
const KINDS: [(&str, &str, i32); 2] = [
    ("PlayWorkTimeline", "CamTL", 1),
    ("PlayWorkMovie", "CamMv", 2),
];
/// `PostType.Once`: o jogo só a mostra uma vez.
const ONCE: i32 = 2;

type Begin = extern "system-unwind" fn(Object, Object) -> bool;
type Update = extern "system-unwind" fn(Object, Object);
type End = extern "system-unwind" fn(Object, Object, Object);
type GetName = extern "system-unwind" fn(Object, Object) -> Object;
type GetStatic = extern "system-unwind" fn(Object) -> Object;
type IsEvent = extern "system-unwind" fn(Object, Object, i32) -> bool;
type Cancel = extern "system-unwind" fn(Object, Object, u32);
type Occupy = extern "system-unwind" fn(Object, Object, Object);
type Create = extern "system-unwind" fn(Object, Object) -> Object;

static STATE: Mutex<Option<State>> = Mutex::new(None);

struct Guarded(MutexGuard<'static, Option<State>>);

impl std::ops::Deref for Guarded {
    type Target = State;
    fn deref(&self) -> &State {
        self.0.as_ref().expect("criado em `state`")
    }
}

impl std::ops::DerefMut for Guarded {
    fn deref_mut(&mut self) -> &mut State {
        self.0.as_mut().expect("criado em `state`")
    }
}

/// Nunca durante uma chamada ao jogo: ele pode voltar para cá.
fn state() -> Guarded {
    let mut all = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    all.get_or_insert_default();
    Guarded(all)
}

/// O que as nossas funções, chamadas pelo jogo, precisam.
struct Game {
    option: Slot,
    /// Quem do cenário a pediu, e o nome.
    source: Slot,
    name: GetName,
    post: Slot,
    play_id: Slot,
    /// De cada tipo: o pedido, e nele o número da cena.
    asks: [(Slot, Slot); KINDS.len()],
    board: GetStatic,
    cancel: Cancel,
    events: GetStatic,
    /// A cena ocupa o jogo, como faz ao começar: sem isso, abrir um baú enquanto ela espera a cancelaria.
    occupy: Occupy,
    leave: Update,
    /// Corre com a pessoa solta; não ocupa o jogo; é a de quem morreu.
    apart: [IsEvent; 3],
}

static GAME: OnceLock<Game> = OnceLock::new();
/// De cada tipo, as funções do jogo: começar, passar e acabar.
static REAL: [[AtomicUsize; 3]; KINDS.len()] =
    [const { [const { AtomicUsize::new(0) }; 3] }; KINDS.len()];
const OURS: [[fn() -> usize; 3]; KINDS.len()] = [
    [
        || begin::<0> as Begin as usize,
        || update::<0> as Update as usize,
        || end::<0> as End as usize,
    ],
    [
        || begin::<1> as Begin as usize,
        || update::<1> as Update as usize,
        || end::<1> as End as usize,
    ],
];

impl Game {
    /// O nome da peça do cenário que a pediu, para o registro.
    fn source(&self, c: Object, work: Object) -> String {
        let of = self.option.get(work).and_then(|o| self.source.get(o));
        let name = of.and_then(|of| text((self.name)(c, of)));
        name.unwrap_or_else(|| "sem dono".into())
    }

    fn number(slot: &Slot, of: Object) -> Option<i32> {
        ProcessMemory.u32(slot.at(of)?).map(u32::cast_signed)
    }

    /// Que cena da história este trabalho é. `None` = não é uma que espera.
    fn story(&self, c: Object, kind: usize, work: Object) -> Option<Which> {
        let post = Self::number(&self.post, self.option.get(work)?)?;
        let (ask, id) = &self.asks[kind];
        let id = Self::number(id, ask.get(work)?).filter(|id| *id > 0 && post == ONCE)?;
        let which = (KINDS[kind].2, id);
        if kind == 0 {
            let events = some((self.events)(c))?;
            if self.apart.iter().any(|is| is(c, events, id)) {
                return None;
            }
        }
        Some(which)
    }
}

/// O jogo manda uma cena começar. A que espera responde que sim, e começa depois ([`update`]).
extern "system-unwind" fn begin<const KIND: usize>(c: Object, work: Object) -> bool {
    let which = GAME.get().and_then(|game| game.story(c, KIND, work));
    if let Some((which, game)) = which.zip(GAME.get()) {
        // Um filme não tem como ocupar o jogo antes de começar: qualquer botão o cancelaria.
        let waits = KIND == 0 && state().ask(work.addr(), which, Instant::now());
        let how = if waits {
            "espera os amigos, ou a troca de roupa"
        } else {
            state().note(which);
            "começa"
        };
        tell(&format!(
            "cena {}: {how} ({})",
            key(which),
            game.source(c, work)
        ));
        if waits {
            (game.occupy)(c, work, std::ptr::null_mut());
            return true;
        }
    }
    start::<KIND>(c, work, which)
}

fn start<const KIND: usize>(c: Object, work: Object, which: Option<Which>) -> bool {
    // SAFETY: gravado antes de `begin` entrar na tabela, com o que estava nela.
    let real = unsafe { std::mem::transmute::<usize, Begin>(REAL[KIND][0].load(Acquire)) };
    let fine = real(c, work);
    if let Some(which) = which.filter(|_| fine) {
        state().began(which);
    }
    fine
}

extern "system-unwind" fn update<const KIND: usize>(c: Object, work: Object) {
    let turn = state().pass(work.addr(), Instant::now());
    match turn {
        Some(false) => {}
        Some(true) => {
            let game = GAME.get();
            let which = game.and_then(|game| game.story(c, KIND, work));
            let fine = start::<KIND>(c, work, which);
            tell(&format!(
                "cena {}: {}",
                which.map_or_else(String::new, key),
                if fine { "começou" } else { "o jogo a recusou" }
            ));
            // Ela não começou: quem a pediu precisa saber, como saberia na hora.
            if !fine
                && let Some(game) = game
                && let Some(id) = Game::number(&game.play_id, work)
                && let Some(board) = some((game.board)(c))
            {
                (game.cancel)(c, board, id.cast_unsigned());
            }
        }
        None => {
            // SAFETY: gravado antes de esta função entrar na tabela, com o que estava nela.
            let real = unsafe { std::mem::transmute::<usize, Update>(REAL[KIND][1].load(Acquire)) };
            real(c, work);
        }
    }
}

extern "system-unwind" fn end<const KIND: usize>(c: Object, work: Object, how: Object) {
    if state().end(work.addr(), Instant::now()) {
        // Nada começou: só a ocupação se desfaz.
        if let Some(game) = GAME.get() {
            (game.leave)(c, work);
        }
        tell("a cena que esperava foi cancelada pelo jogo");
        return;
    }
    // SAFETY: gravado antes de esta função entrar na tabela, com o que estava nela.
    let real = unsafe { std::mem::transmute::<usize, End>(REAL[KIND][2].load(Acquire)) };
    real(c, work, how);
}

pub struct Calls {
    /// De cada tipo, o registro da classe e os lugares das três funções.
    places: [(u64, [i16; 3]); KINDS.len()],
    done: Slot,
    words: Words,
    create: Create,
    /// A primeira cena do jogo, pelo número.
    first: Which,
}

impl Calls {
    pub fn find(types: &Db) -> Result<Self, String> {
        let part = |name: &str| format!("{BOARD}.{name}");
        let place = |(class, ..): (&str, &str, i32)| {
            let class = part(class);
            let of = types
                .find(&class)
                .ok_or_else(|| format!("não achei {class}"))?;
            let methods = types.methods(of);
            let slot = |name: &str| {
                let found = methods.iter().find(|m| m.name == name && m.slot >= 0);
                found
                    .map(|m| m.slot)
                    .ok_or_else(|| format!("não achei {class}.{name}"))
            };
            let slots = [slot("onRequestedPlay")?, slot("onUpdate")?, slot("end")?];
            Ok::<_, String>((types.record(of), slots))
        };
        let ask = |(class, field, _): (&str, &str, i32)| {
            let (camera, id) = if field == "CamTL" {
                ("CameraTimeline", "ID")
            } else {
                ("CameraMovie", "MovieID")
            };
            Ok::<_, String>((
                Slot::of(types, &part(class), field)?,
                Slot::of(types, &part(camera), id)?,
            ))
        };
        const ID: &str = "chainsaw.TimelineEventDefine.ID";
        let first = types
            .constants(ID)
            .into_iter()
            .filter_map(|(_, id)| i32::try_from(id).ok())
            .filter(|id| *id > 0)
            .min();
        let work = part("PlayWork");
        // SAFETY: as assinaturas são as que o banco diz, no formato do motor.
        let game = unsafe {
            Game {
                option: Slot::of(types, &work, "Option")?,
                source: Slot::of(types, &part("Option"), "_DataOwner")?,
                name: function(types, "via.GameObject", "get_Name", &[])?,
                post: Slot::of(types, &part("Option"), "Post")?,
                play_id: Slot::of(types, &work, "<PlayID>k__BackingField")?,
                asks: [ask(KINDS[0])?, ask(KINDS[1])?],
                board: function(types, BOARD, "get_Instance", &[])?,
                cancel: function(types, BOARD, "requestEnd", &["System.UInt32"])?,
                events: function(types, EVENTS, "get_Instance", &[])?,
                occupy: function(
                    types,
                    &part(KINDS[0].0),
                    "requestOccupySystem",
                    &["System.Action"],
                )?,
                leave: function(types, &part(KINDS[0].0), "clearTryRequest", &[])?,
                apart: [
                    function(types, EVENTS, "isRealTimeTimeline", &[ID])?,
                    function(types, EVENTS, "isNoOccupyEvent", &[ID])?,
                    function(types, EVENTS, "isGameOverEvent", &[ID])?,
                ],
            }
        };
        _ = GAME.set(game);
        Ok(Self {
            places: [place(KINDS[0])?, place(KINDS[1])?],
            done: Slot::of(types, BOARD, "_HasDone")?,
            words: Words::find(types)?,
            // SAFETY: a assinatura é a que o banco diz.
            create: unsafe {
                function(
                    types,
                    "System.Activator",
                    "CreateInstance",
                    &["System.Type"],
                )?
            },
            first: (KINDS[0].2, first.ok_or("não achei as cenas")?),
        })
    }

    /// Põe as nossas funções no lugar. A tabela de cada tipo só existe depois do primeiro uso dele: um trabalho em branco conta como um.
    fn ready(&self, c: Object) {
        for (kind, (record, slots)) in self.places.iter().enumerate() {
            if REAL[kind][0].load(Relaxed) != 0 {
                continue;
            }
            if virtuals::entry_of(*record, slots[0]).is_none() {
                let class = self.words.class(c, &format!("{BOARD}.{}", KINDS[kind].0));
                _ = class.map(|class| (self.create)(c, class));
            }
            let all = slots.map(|slot| virtuals::entry_of(*record, slot));
            let [Some(begin), Some(update), Some(end)] = all else {
                continue;
            };
            // Quem segura entra por último: as outras duas já têm de estar lá.
            for (n, (at, real)) in [(2, end), (1, update), (0, begin)] {
                REAL[kind][n].store(real as usize, Release);
                // SAFETY: o banco diz que este é o número dela, e a nossa tem a mesma assinatura; a DLL nunca é descarregada.
                if let Err(why) = unsafe { virtuals::replace(at, OURS[kind][n]()) } {
                    tell(&format!("as cenas não esperam ({}): {why}", KINDS[kind].0));
                    break;
                }
            }
        }
    }

    /// As cenas que o save já tem como vistas.
    fn done(&self, c: Object) -> HashSet<Which> {
        let board = GAME.get().and_then(|game| some((game.board)(c)));
        let set = board.and_then(|board| self.done.get(board));
        set.map(|set| read(&ProcessMemory, set.addr() as u64))
            .unwrap_or_default()
    }
}

/// Um conjunto do motor (`HashSet`) de pares de números. Vazio se não der para ler.
fn read(memory: &impl Memory, set: u64) -> HashSet<Which> {
    // As contas do lugar, o próximo, e o par; um lugar vago tem as contas negativas.
    const EACH: usize = 0x10;
    const MOST: u32 = 8192;
    let used = memory.u32(set + 0x2C).filter(|n| *n <= MOST);
    let Some((places, used)) = memory.ptr(set + 0x18).zip(used) else {
        return HashSet::new();
    };
    let fits = memory.u32(places + 0x1C).is_some_and(|n| used <= n);
    let all = memory.block(places + 0x20, if fits { used as usize * EACH } else { 0 });
    let all = all.unwrap_or_default();
    let numbers = |at: &[u8; EACH]| -> [i32; 4] {
        std::array::from_fn(|i| i32::from_le_bytes(std::array::from_fn(|k| at[i * 4 + k])))
    };
    (all.as_chunks::<EACH>().0.iter().map(numbers))
        .filter(|[hash, ..]| *hash >= 0)
        .map(|[_, _, kind, id]| (kind, id))
        .collect()
}

#[derive(Default)]
pub struct Scenes {
    /// Os tipos que ninguém segura, para o registro dizer cada cena uma vez.
    strange: HashSet<Which>,
}

impl Scenes {
    /// Uma vez por quadro, com a sala aberta. `company`: a pessoa daqui está de pé, e há um amigo que pode chegar. Devolve o que dizer a ela.
    pub fn step(&self, c: Object, calls: &Calls, company: bool) -> Option<&'static str> {
        calls.ready(c);
        let (say, why) = state().step(company, Instant::now());
        if let Some(why) = why {
            tell(&format!("a cena não espera mais: {why}"));
        }
        say.then_some(SCENE_WAITS)
    }

    /// Uma vez por quadro. `calls`: as cenas em que os amigos esperam, e onde. Devolve para onde levar a pessoa daqui.
    pub fn joins(&self, me: [f32; 3], calls: &[(Which, [f32; 3])]) -> Option<Pull> {
        let mut state = state();
        state.stands(me);
        state.joins(me, calls, Instant::now())
    }

    pub fn landed(&self) {
        state().landed(Instant::now());
    }

    pub fn stays(&self) {
        state().stays();
    }

    /// Uma vez por quadro, depois de [`Self::joins`]. A cena que o jogo daqui deve acionar agora.
    pub fn fires(&self, calls: &[(Which, [f32; 3])]) -> Option<Which> {
        state().fires(calls, Instant::now())
    }

    /// A cena que espera aqui, para os amigos.
    pub fn text(&self) -> Option<String> {
        state().text()
    }

    /// Uma cena espera os amigos? O que o pedido dela já mudou na história só vale quando ela começar.
    pub fn waits(&self) -> bool {
        state().waits()
    }

    /// Uma vez por quadro. `costume`: a pessoa daqui veste a roupa de outro; `on`: o jogo está em cena. Verdadeiro = é hora de vestir a dela, para a cena.
    pub fn undresses(&self, costume: bool, on: bool) -> bool {
        let mut state = state();
        let now = Instant::now();
        state.wears(costume);
        state.plays(on, now);
        state.undresses(now)
    }

    pub fn lines(&mut self, c: Object, calls: &Calls) -> Vec<Line> {
        let done = calls.done(c);
        let known = |kind: i32| KINDS.iter().any(|k| k.2 == kind);
        for which in done.iter().filter(|w| !known(w.0)) {
            if self.strange.insert(*which) {
                tell(&format!(
                    "cena de um tipo que cada um vê sozinho: {}",
                    key(*which)
                ));
            }
        }
        let done = done.into_iter().filter(|w| known(w.0)).collect();
        state().lines(&done, calls.first, Instant::now())
    }

    pub fn write(&self, writes: &[Write]) -> Vec<bool> {
        let mut state = state();
        writes.iter().for_each(|w| state.write(w));
        vec![true; writes.len()]
    }

    pub fn forget(&mut self) {
        state().forget();
    }
}

//! O que o co-op faz no jogo: o corpo do amigo é um personagem que o próprio jogo cria aqui, a pedido, e que anda para onde mandamos. Os
//! endereços são da versão 1.15.2 (`conectores/darksouls3/docs/MARCAS.md`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use mb_darksouls3_coop::{
    Act, Deed, Engine, Fighter, Fights, Gaze, Grab, Make, Mark, Someone, Told, View, Way, nearest,
};
use mb_loader::memory::{Memory, ProcessMemory};

use crate::asks;
use crate::doors::Doors;
use crate::events::LADDER;
use crate::flags::{self, BOSSES, Flags};
use crate::params::{self, Bonfire};
use crate::person::{self, Person};
use crate::terms::{self, Balance};
use crate::walk::{self, Course};
use crate::world::{self, Being};
use crate::{
    beaten, draws, events, fallen, frame, gentle, grab, invaders, levers, objects, open, parts,
    souls, tale, texts, wake,
};

// Quem cria personagens a pedido: o endereço dele no mundo, o passo em que está e o pedido.
const CREATOR: u64 = 0x3018;
const STEP: u64 = 0x48;
const STEP_NEXT: u64 = 0x4C;
const MADE: u64 = 0x1C8;
const ORDER: u64 = 0x110;
const ORDER_TURN: u64 = 0x10;
const ORDER_THINK: u64 = 0x14;
const ORDER_KIND: u64 = 0x18;
const ORDER_MODEL: u64 = 0x20;
const ORDER_MODEL_SIZE: u64 = 0x30;
const ORDER_EXTRA: u64 = 0x90;
/// O texto do modelo cabe no próprio pedido: sete letras e o zero.
const LETTERS: usize = 7;

/// O corpo de um amigo: um Cavaleiro de Lothric, que o jogo sabe criar em qualquer mapa.
const FRIEND: (&str, u32) = ("c1280", 128_000);
/// O corpo de quem joga, e o tipo de personagem que ele ganha aqui: só vale com um rosto (`person`).
const PERSON: (&str, u32) = ("c0000", 0);
/// Um corpo com rosto que está no mundo há isto não derruba o jogo.
const SETTLED: Duration = Duration::from_secs(5);
/// A força do passinho de quem ainda não pisou no chão: a menor com que se anda.
const FIRST_STEP: f32 = 0.4;
/// O time de quem ajuda.
const ALLY: i32 = 2;
/// O primeiro golpe de quase todo personagem do jogo.
const STRIKE: i32 = 3000;
/// Parado, de pé.
const STAND: i32 = 0;
/// Quantas animações diferentes vão para o log.
const NOTED: usize = 60;
/// Até onde do corpo do amigo está o inimigo que ele agarrou, ou que o agarrou: a cópia de lá pode estar atrasada.
const GRAB_M: f32 = 5.0;
/// Nenhum golpe prende alguém por mais que isto.
const GRAB_LASTS: Duration = Duration::from_secs(12);
/// O demônio de fogo do Assentamento dos Mortos-Vivos, o da luta com o Siegward.
const DEMON: u32 = 306_000;
/// Um chefe mais longe que isto não está lutando com a pessoa.
const ARENA_M: f32 = 60.0;

/// `c1430:143040`: o modelo e o tipo, o bastante para criar outro igual.
fn record(text: &str) -> Option<(&str, u32)> {
    if text.is_empty() {
        return Some(FRIEND);
    }
    let (model, kind) = text.split_once(':')?;
    let digits = model.strip_prefix('c')?;
    let fine = digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_digit());
    // O modelo zero é o de quem joga: sem um rosto escolhido, ele não aparece.
    fine.then_some(())?;
    (digits != "0000").then_some(())?;
    Some((model, kind.parse().ok()?))
}

/// O pedido, na memória do jogo.
fn order(model: &str, kind: u32, think: u32, at: [f32; 3], turn: f32) -> Vec<(u64, Vec<u8>)> {
    let place = [at[0], at[1], at[2], 1.0];
    let mut letters: Vec<u8> = model.encode_utf16().flat_map(u16::to_le_bytes).collect();
    letters.resize((LETTERS + 1) * 2, 0);
    let size = [model.len() as u64, LETTERS as u64];
    vec![
        (ORDER, place.iter().flat_map(|v| v.to_le_bytes()).collect()),
        (ORDER + ORDER_TURN, turn.to_le_bytes().to_vec()),
        (ORDER + ORDER_THINK, think.to_le_bytes().to_vec()),
        (ORDER + ORDER_KIND, kind.to_le_bytes().to_vec()),
        (ORDER + ORDER_MODEL, letters),
        (
            ORDER + ORDER_MODEL_SIZE,
            size.iter().flat_map(|v| v.to_le_bytes()).collect(),
        ),
        (ORDER + ORDER_EXTRA, vec![0; 8]),
        (MADE, vec![0; 8]),
        (STEP_NEXT, 1i32.to_le_bytes().to_vec()),
        (STEP, 1i32.to_le_bytes().to_vec()),
    ]
}

/// A viagem provisória para a Muralha Alta, que o jogo dá a quem chega lá pela espada, e a da fogueira de verdade, com o mesmo nome. Acesa a
/// segunda, um roteiro desliga a primeira, uma vez; ligada depois disso, as duas apareceriam na lista. É o único caso nos roteiros dos mapas.
const STOPGAP: u32 = 13_000_000;
const SETTLED_FIRE: u32 = 13_000_009;

/// Esta viagem já deu lugar à da fogueira de verdade.
fn is_replaced(id: u32, on: impl Fn(u32) -> bool) -> bool {
    id == STOPGAP && on(SETTLED_FIRE)
}

/// Para onde ele anda agora. Um amigo que nasce com a pessoa parada fica sem chão, e o jogo não o desenha: ele dá um passo para a frente, até
/// pisar, e a sala o traz de volta.
fn first_step(b: &Being, way: Way) -> [f32; 2] {
    if b.made && !b.landed && way.ahead == [0.0; 2] {
        let (sin, cos) = way.yaw.to_radians().sin_cos();
        return [-sin * FIRST_STEP, cos * FIRST_STEP];
    }
    way.ahead
}

fn write(all: impl IntoIterator<Item = world::Write>) -> bool {
    all.into_iter()
        .fold(true, |fine, (at, b)| ProcessMemory.write(at, &b) && fine)
}

fn creator() -> Option<u64> {
    ProcessMemory.ptr(objects::get(objects::WORLD)? + CREATOR)
}

/// Roda dentro de um quadro do jogo.
pub fn in_frame<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let table = objects::creator().ok_or("não achei quem cria personagens nesta versão do jogo")?;
    frame::run(table, work)
}

/// O invasor que o jogo de um amigo chamou vem aqui também, ou vai embora.
pub fn bring(entity: u32, comes: bool) -> Result<(), String> {
    in_frame(move || {
        let open = objects::get(objects::FLAGS).zip(objects::get(objects::FIELD));
        let flags = open.and_then(|(man, field)| Flags::open(&ProcessMemory, man, field));
        let flags = flags.ok_or("o jogo está carregando")?;
        // SAFETY: isto é um quadro do jogo, com a partida aberta.
        unsafe { invaders::told(&flags, entity, comes) };
        Ok::<_, &str>(())
    })?
    .map_err(String::from)
}

/// Tira do mundo um personagem que criamos, pelo caminho do jogo.
fn remove(id: u32) {
    type Remove = unsafe extern "system" fn(usize, usize);
    let work = move || {
        let world = objects::get(objects::WORLD)?;
        let chr = world::made(&ProcessMemory, world, id)?;
        let at = objects::remover()?;
        gentle::undo(chr);
        // SAFETY: a função foi achada pelo próprio código dela; o personagem está agora na lista dos criados, e isto é um quadro do jogo.
        unsafe {
            let f = std::mem::transmute::<usize, Remove>(at as usize);
            f(world as usize, chr as usize);
        }
        Some(())
    };
    if let Err(e) = in_frame(work) {
        // Carregando, o jogo já apagou o corpo.
        tracing::debug!("corpo {id:x} não removido: {e}");
    }
}

/// O que ficou para depois: o chefe que um amigo acordou, quando a pessoa (em `me`) entra na arena, e a fogueira de um mapa que não está aqui.
fn settle(who: String, me: [f32; 3]) {
    if !wake::any() && !open::any() {
        return;
    }
    let work = move || {
        let m = &ProcessMemory;
        let flags = Flags::open(
            m,
            objects::get(objects::FLAGS)?,
            objects::get(objects::FIELD)?,
        )?;
        // SAFETY: isto é um quadro do jogo, com a partida aberta.
        unsafe { open::finish() };
        for woken in wake::ready(&who, me, |id| flags.get(id) == Some(true)) {
            // SAFETY: achado agora, neste processo e neste quadro, com a partida aberta.
            unsafe { flags::set(flags.find(woken.flag)?, true) };
            tracing::info!("marca {}: vale agora", woken.flag);
        }
        // Quem o levantaria é o gesto da pessoa. Sem a animação, o roteiro o espera de joelhos para sempre.
        if let Some(rise) = wake::to_raise() {
            let all = world::read(m, objects::get(objects::WORLD)?);
            let boss = all.iter().find(|b| b.kind == rise.kind && b.health[0] > 0);
            let boss = boss.filter(|b| b.doing != rise.animation);
            write(boss.and_then(|b| world::animate(b, rise.animation)));
        }
        Some(())
    };
    if let Err(e) = in_frame(work) {
        tracing::debug!("fica para a próxima: {e}");
    }
}

/// O que o progresso divide, com o nome de cada coisa.
#[derive(Default)]
struct Deeds {
    fires: Vec<Bonfire>,
    doors: Doors,
    names: HashMap<u32, String>,
    acts: HashMap<u32, (Act, String)>,
    /// O que os mapas e a história têm de feito: centenas de marcas, e só as que ligam com a sala aberta interessam.
    told: Told,
}

/// O nome do mapa a que esta marca pertence.
fn map_of(m: &impl Memory, text: u64, id: u32) -> String {
    let place = world::place_name(m, text, id / 100_000 % 100, id / 10_000 % 10);
    place.unwrap_or_default().trim().into()
}

/// `Porta (Muralha Alta de Lothric)`.
fn at_place(what: &str, place: &str) -> String {
    match place {
        "" => what.into(),
        place => format!("{what} ({place})"),
    }
}

impl Deeds {
    fn read(&mut self) -> Option<Vec<Mark>> {
        let m = &ProcessMemory;
        let text = objects::get(objects::TEXTS)?;
        if self.fires.is_empty() {
            self.fires = params::bonfires(m, objects::get(objects::PARAMS)?)?;
        }
        if let Some(maps) = objects::get(objects::MAPS) {
            self.doors.look(m, maps);
        }
        let flags = Flags::open(
            m,
            objects::get(objects::FLAGS)?,
            objects::get(objects::FIELD)?,
        )?;
        let named = |tables, id| texts::find(m, text, tables, id).unwrap_or_default();
        let mut all = BTreeMap::new();
        for (id, name) in BOSSES {
            all.insert(id, (true, texts::PEOPLE, name));
        }
        for w in &wake::WAKES {
            all.insert(w.flag, (true, texts::PEOPLE, w.name));
        }
        for f in &self.fires {
            all.insert(f.flag, (true, texts::BONFIRES, f.name));
        }
        for id in &self.doors.all {
            all.insert(*id, (false, texts::PLACES, *id));
        }
        // Sem o mapa (uma expansão que a pessoa não tem), a marca não existe.
        let known = all
            .into_iter()
            .filter_map(|(id, about)| Some((id, about, flags.get(id)?)));
        let marks = known.map(|(id, (milestone, tables, name), on)| {
            let name = self.names.entry(id).or_insert_with(|| {
                if milestone {
                    let name = named(tables, name).trim().to_string();
                    let (act, what) = match tables {
                        texts::BONFIRES => (Act::Rest, ""),
                        _ if wake::WAKES.iter().any(|w| w.flag == id) => (Act::Woke, " despertou"),
                        _ => (Act::Boss, ""),
                    };
                    let shown = format!("{name}{what}");
                    self.acts.insert(id, (act, name));
                    return shown;
                }
                let place = map_of(m, text, id);
                let shown = at_place("Porta", &place);
                self.acts.insert(id, (Act::Door, place));
                shown
            });
            Mark {
                id,
                milestone,
                name: name.clone(),
                // A que deu lugar a outra conta como feita: ninguém a liga de novo.
                on: on || wake::is_waiting(id) || is_replaced(id, |id| flags.get(id) == Some(true)),
            }
        });
        let mut marks: Vec<Mark> = marks.collect();
        let quiet = levers::once()
            .map(|(id, _)| id)
            .chain([levers::SHRINE, levers::DRAGON]);
        let quiet = quiet.chain(tale::all());
        let on = quiet.filter(|id| flags.get(*id) == Some(true));
        for (id, on) in self.told.read(on) {
            // Sem palavras: acontece tanto que não se avisa.
            let told = match levers::kind_of(id) {
                // Só tira o aviso de botão da porta. Quem a abre é a marca dela mesma, em `doors`, e o aviso é desta.
                Some(levers::Kind::Door) => None,
                Some(kind) => {
                    let place = map_of(m, text, id);
                    Some((at_place(kind.name(), &place), kind.act(), place))
                }
                None if tale::is_death(id) => {
                    let who = tale::name_of(id).and_then(|n| params::person(m, text, n));
                    let who = who.unwrap_or_default();
                    let shown = match who.as_str() {
                        "" => "Um personagem da história morreu".into(),
                        who => format!("{who} morreu"),
                    };
                    Some((shown, Act::Death, who))
                }
                None => None,
            };
            let name = told.map(|(name, act, detail)| {
                self.acts.insert(id, (act, detail));
                name
            });
            marks.push(Mark {
                id,
                milestone: false,
                name: name.unwrap_or_default(),
                on,
            });
        }
        Some(marks)
    }
}

/// Quem está lutando, na ordem em que o mundo foi lido.
pub fn fight(fights: &mut Fights, all: &mut [Being], now: Instant) {
    let one = |b: &Being| Fighter {
        id: b.handle,
        at: b.position,
        health: b.health[0],
        counts: b.player || b.hostile(),
    };
    let told: Vec<_> = all.iter().map(one).collect();
    for (b, fighting) in all.iter_mut().zip(fights.see(&told, now)) {
        b.fighting = fighting;
    }
}

#[derive(Default)]
pub struct Friends {
    beings: Vec<Being>,
    deeds: Deeds,
    /// Quem nasceu com o rosto que a pessoa criou.
    people: HashMap<u32, Person>,
    next: Option<Person>,
    /// Quando nasceu o último deles.
    born: Option<Instant>,
    /// As animações da pessoa e dos inimigos que já foram para o log: com elas se acha o que ainda não é repetido.
    noted: HashSet<(u32, i32)>,
    /// O demônio do Assentamento está lutando.
    demon: bool,
    /// Desde quando cada um está preso num golpe.
    held: HashMap<u32, Instant>,
    balance: Balance,
    /// Os amigos parados a quem se pediu um golpe ou a defesa, e que ainda não se mexeram: desde quando, e o pedido.
    owes: HashMap<u32, (Instant, String)>,
    still: u32,
}

/// Parado assim tanto tempo depois do pedido, ele não o atendeu.
const ANSWERS: Duration = Duration::from_millis(700);
/// Quantas vezes isso vai para o log.
const STILL: u32 = 40;

/// Sem golpe, defesa nem outro movimento, com uma ou com as duas mãos na arma.
fn at_rest(b: &Being) -> bool {
    b.doing.rem_euclid(1_000_000) == 0
}

/// O que a cópia de um inimigo repete: os golpes, as esquivas e as mudanças de forma, de qualquer um. O chefe que se levanta com o gesto de alguém é de `wake`.
fn repeats(b: &Being, doing: i32) -> bool {
    let rise = wake::WAKES.iter().map(|w| &w.rise);
    let rises = rise
        .into_iter()
        .any(|r| r.kind == b.kind && r.animation == doing);
    world::enemy_move(doing).is_some() || world::is_change(doing) && !rises
}

/// Falta esta cópia fazer isto? Um roteiro do mapa pode já ter levantado ou transformado quem está aqui, e a mudança tocaria de novo.
fn lacks(b: &Being, doing: i32) -> bool {
    !world::is_change(doing) || world::plain(b.doing) != world::plain(doing)
}

/// A pessoa agarrou um inimigo, ou foi agarrada por um.
fn grabbed(b: &Being) -> Option<Grab> {
    let (held, kind) = b.held.filter(|_| b.player).zip(b.held_with)?;
    Some(Grab {
        number: held.number,
        kind,
        holds: held.holds,
        who: None,
    })
}

pub fn someone(b: &Being) -> Someone {
    let asks = (b.asks.filter(|_| b.player)).map_or_else(String::new, asks::mine);
    Someone {
        id: b.handle,
        player: b.player,
        at: b.position,
        yaw: world::turned(b.yaw.to_degrees()),
        health: b.health,
        striking: if b.player {
            world::is_strike(b.doing)
        } else if b.is_human() {
            b.act.is_some()
        } else {
            b.hostile() && repeats(b, b.doing)
        },
        attacking: asks::attacks(&asks),
        asks,
        blow: if let Some(act) = b.act {
            act.to_string()
        } else if b.player || b.hostile() || b.helps() {
            b.doing.to_string()
        } else {
            String::new()
        },
        scene: match grabbed(b) {
            Some(grab) => grab.text(),
            None if b.player && world::is_scene(b.shown) => b.shown.to_string(),
            None => b.deeds.clone(),
        },
        // O nome vem antes de a animação aparecer.
        fixed: b.player
            && grabbed(b).is_none()
            && (world::is_scene(b.shown) || world::is_ladder(b.shown) || b.deeds.contains(LADDER)),
        alert: b.alert.filter(|_| b.hostile()),
        ..Someone::default()
    }
}

/// O que o amigo fez, no corpo dele; e o que um inimigo fez perto dele, no mesmo inimigo daqui. Num quadro do jogo.
fn repeat(friend: u32, all: &[Deed]) -> Option<()> {
    let (m, world) = (&ProcessMemory, objects::get(objects::WORLD)?);
    let body = world::made(m, world, friend)?;
    for deed in all {
        // SAFETY: isto é um quadro do jogo, e todos foram achados agora.
        unsafe {
            let Some(kind) = deed.kind else {
                events::repeat(body, &deed.name);
                continue;
            };
            let foes = world::read(m, world);
            let foes = (foes.iter()).filter(|b| b.hostile() && b.health[0] > 0);
            let foes = foes.map(|b| (b.chr, b.kind, b.position));
            let foe = nearest(kind, world::where_is(m, body)?, GRAB_M, foes);
            if foe.is_some_and(|chr| events::startle(chr, &deed.name)) {
                tracing::info!("{} em {kind}: um amigo aparou", deed.name);
            }
        }
    }
    Some(())
}

impl Friends {
    /// A sala fechou: o que ligar daqui em diante é só da pessoa.
    pub fn alone(&mut self) {
        self.deeds.told.forget();
    }

    /// Quem está no mundo agora. Uma vez por passo, antes do resto.
    pub fn see(&mut self, beings: &[Being]) {
        self.beings.clear();
        self.beings.extend_from_slice(beings);
        let now = Instant::now();
        let old = std::mem::take(&mut self.held);
        let held = (self.beings.iter()).filter(|b| b.held.is_some());
        self.held = held
            .map(|b| (b.handle, old.get(&b.handle).copied().unwrap_or(now)))
            .collect();
        self.note_unknown();
        self.note_demon();
        self.note_still();
        if beings.is_empty() {
            beaten::forget();
            parts::forget();
            draws::forget();
            levers::forget();
        }
        if self.born.is_some_and(|at| at.elapsed() > SETTLED) {
            self.born = None;
            person::fine();
        }
    }

    /// O amigo golpeou ou defendeu no jogo dele, e o corpo daqui ficou parado: com isto se acha a causa.
    fn note_still(&mut self) {
        let (beings, people) = (&self.beings, &self.people);
        let mut still = Vec::new();
        self.owes.retain(|id, (since, what)| {
            let Some(b) = beings.iter().find(|b| b.handle == *id) else {
                return false;
            };
            let waits = since.elapsed() < ANSWERS;
            if at_rest(b) && !waits {
                let body = people.get(id).map(Person::arms);
                still.push(format!(
                    "{id:x} não atendeu ao pedido {what:?}: {body:?}, faz {}, vida {:?}, vigor {:?}",
                    b.doing, b.health, b.stamina
                ));
            }
            at_rest(b) && waits
        });
        for what in still {
            if self.still < STILL {
                self.still += 1;
                tracing::info!("o corpo do amigo {what}");
            }
        }
    }

    /// Uma vez cada, só com um amigo no mundo: o que a pessoa ou um inimigo faz e a sala não repete.
    fn note_unknown(&mut self) {
        if self.people.is_empty() {
            return;
        }
        for b in &self.beings {
            // Andar, cair, defender e rolar são de quem anda ou dos pedidos.
            let hers = b.player && b.shown >= 28_000 && !world::is_strike(b.shown);
            let hers = hers && !world::is_scene(b.shown) && b.held.is_none();
            // De 8000 a 13999 é apanhar e cair.
            let plain = b.doing.rem_euclid(1_000_000);
            let his = b.hostile()
                && b.held.is_none()
                && plain >= 6_000
                && !(8_000..14_000).contains(&plain);
            let odd = hers || his && !repeats(b, b.doing);
            let what = if b.player { b.shown } else { b.doing };
            if odd && self.noted.len() < NOTED && self.noted.insert((b.kind, what)) {
                tracing::info!("animação {what} de {} não é repetida", b.kind);
            }
        }
    }

    /// A luta do Siegward com o demônio começa quando ele nota alguém, e já começou com todos longe. Aqui fica quem estava onde.
    fn note_demon(&mut self) {
        let demon = self.beings.iter().find(|b| b.kind == DEMON);
        let fights = demon.is_some_and(|b| b.alert == Some(true) && b.health[0] > 0);
        if fights == std::mem::replace(&mut self.demon, fights) || !fights {
            return;
        }
        let Some(demon) = demon else { return };
        let people = (self.beings.iter()).filter(|b| b.player || b.made);
        let far: Vec<_> = people
            .map(|b| {
                let who = if b.player { "a pessoa" } else { "um amigo" };
                let (at, apart) = (b.position, world::distance(b.position, demon.position));
                format!("{who} a {apart:.0} m, em {at:.0?}")
            })
            .collect();
        tracing::info!("o demônio do Siegward notou alguém: {}", far.join("; "));
    }

    fn find(&self, id: u32) -> Option<&Being> {
        self.beings.iter().find(|b| b.handle == id)
    }

    /// O corpo é do jogo daqui: um chefe que está se levantando, ou alguém preso num golpe. Movê-lo agora soltaria os dois.
    fn is_taken(&self, id: u32) -> bool {
        let held = (self.held.get(&id)).is_some_and(|since| since.elapsed() < GRAB_LASTS);
        held || self.find(id).is_some_and(|b| wake::is_rising(b.kind))
    }

    /// A vida dele acabou. Se foi preso num golpe, fica no chão: o jogo só sabe disso quando é ele quem dá o golpe.
    fn finish(&self, id: u32) {
        let Some((chr, handle)) = self.find(id).map(|b| (b.chr, b.handle)) else {
            return;
        };
        if grab::read(&ProcessMemory, chr).is_none_or(|h| h.holds) {
            return;
        }
        let done = in_frame(move || {
            let same = ProcessMemory.u32(chr + world::CHR_HANDLE) == Some(handle);
            // SAFETY: isto é um quadro do jogo, e o personagem ainda é o mesmo.
            same && unsafe { grab::dies(chr) }
        });
        tracing::info!("morreu preso no golpe: {done:?}");
    }

    /// O amigo agarrou um inimigo no jogo dele, ou foi agarrado: aqui, os mesmos dois.
    fn grab(&mut self, id: u32, grab: Grab) {
        let Some(friend) = self.find(id).cloned() else {
            return;
        };
        let done = in_frame(move || {
            let (m, world) = (&ProcessMemory, objects::get(objects::WORLD)?);
            // Lidos de novo neste quadro: qualquer um dos dois pode ter saído do mundo.
            let body = world::made(m, world, friend.handle)?;
            let all = world::read(m, world);
            let alive = (all.iter()).filter(|b| b.hostile() && b.health[0] > 0);
            let all = alive.map(|b| (b.chr, b.kind, b.position));
            let other = grab.other(world::where_is(m, body)?, GRAB_M, all)?;
            let (holder, taken) = match grab.holds {
                true => (body, other),
                false => (other, body),
            };
            // SAFETY: isto é um quadro do jogo, e os dois foram achados agora.
            Some(unsafe { grab::start(holder, taken, grab.number) })
        });
        match done {
            Ok(Some(true)) => {
                self.held.insert(id, Instant::now());
                tracing::info!("agarrão {} com {} repetido aqui", grab.number, grab.kind);
            }
            other => tracing::info!("agarrão {grab:?} não repetido: {other:?}"),
        }
    }
}

impl Engine for Friends {
    fn make(&mut self, make: &Make) -> Result<(), String> {
        let (mut model, mut kind) = record(&make.record).ok_or("não sei criar esse personagem")?;
        crate::awake::start();
        crate::prey::start();
        crate::ambush::start();
        self.next = (make.record.is_empty() && person::ready())
            .then(|| person::received(&make.body))
            .flatten();
        if self.next.is_some() {
            (model, kind) = PERSON;
        }
        let next = self.next.clone().map(|p| (p, kind));
        if next.is_some() {
            // Se ele nunca nascer, o jogo que continua aberto também prova que tentar não o derrubou.
            self.born = Some(Instant::now());
        }
        let params = objects::get(objects::PARAMS).ok_or("o jogo ainda está abrindo")?;
        let think = params::mind(&ProcessMemory, params, kind).ok_or("o jogo não tem esse tipo")?;
        let turn = world::turned(make.yaw).to_radians();
        let order = order(model, kind, think, make.at, turn);
        let hers = next.is_some();
        let made = in_frame(move || {
            let at = creator().ok_or("sem partida aberta")?;
            let step = ProcessMemory.u32(at + STEP).unwrap_or(1);
            if step != 0 {
                return Err("o jogo ainda está criando outro personagem");
            }
            let person = next.is_some();
            person::expect(next);
            if person {
                person::trying();
            }
            let fine = write(order.into_iter().map(|(off, b)| (at + off, b)));
            fine.then_some(()).ok_or("o jogo não aceitou o pedido")
        })?;
        if made.is_ok() && make.record.is_empty() {
            let how = if hers { "dele" } else { "do costume" };
            tracing::info!("o amigo nasce com o corpo {how}");
        }
        made.map_err(String::from)
    }

    fn made(&mut self) -> Option<u32> {
        let m = &ProcessMemory;
        let chr = m.ptr(creator()? + MADE)?;
        let id = m.u32(chr + world::CHR_HANDLE)?;
        // Só vale depois de entrar na lista do mundo.
        world::made(m, objects::get(objects::WORLD)?, id).filter(|at| *at == chr)?;
        let mut being = world::being(m, chr)?;
        being.made = true;
        self.beings.push(being);
        if let Some(p) = self.next.take() {
            self.born = Some(Instant::now());
            self.people.insert(id, p);
        }
        Some(id)
    }

    fn befriend(&mut self, id: u32) {
        if let Some(b) = self.find(id) {
            write(world::ally(&ProcessMemory, b, ALLY));
            gentle::add(id);
        }
    }

    fn remove(&mut self, id: u32) {
        self.people.remove(&id);
        gentle::forget(id);
        remove(id);
    }

    fn steer(&mut self, id: u32, way: Way) {
        if self.is_taken(id) {
            return;
        }
        // Na escada quem anda são os degraus que o amigo sobe.
        let climbs =
            |b: &&Being| !world::shown(&ProcessMemory, b.chr).is_some_and(world::is_ladder);
        let who = self.find(id).filter(climbs);
        let Some((mover, ahead)) = who.and_then(|b| Some((b.mover?, first_step(b, way)))) else {
            return;
        };
        let Some(Ok(())) = objects::mover().map(walk::start) else {
            return;
        };
        if let Some(at) = who.filter(|b| b.is_human()).and_then(|b| b.asks) {
            asks::hush(at);
        }
        if let Some(b) = who.filter(|b| b.helps()) {
            gentle::copy(b.chr, id);
        }
        let yaw = world::turned(way.yaw).to_radians();
        walk::steer(
            mover,
            Course {
                ahead: ahead.map(|v| v * if way.sprint { walk::sprint() } else { 1.0 }),
                yaw,
                calm: true,
            },
        );
    }

    fn place(&mut self, id: u32, at: [f32; 3], yaw: f32) {
        if self.is_taken(id) {
            return;
        }
        let to = self
            .find(id)
            .map(|b| world::place(b, at.map(f64::from), Some(yaw)));
        if let Some(Ok(all)) = to {
            write(all);
        }
    }

    fn nudge(&mut self, id: u32, by: [f32; 3], _at: [f32; 3], _yaw: f32) {
        if self.is_taken(id) {
            return;
        }
        let all = self
            .find(id)
            .and_then(|b| world::shifted(&ProcessMemory, b, by));
        if let Some(all) = all {
            write([all]);
        }
    }

    fn body(&mut self) -> Option<String> {
        let sheet = world::sheet(self.beings.first().filter(|b| b.player)?)?;
        Some(Person::read(&ProcessMemory, sheet)?.text())
    }

    fn dress(&mut self, id: u32, body: &str) -> bool {
        // Sem poder criar gente, ele continua como está.
        let Some(new) = person::received(body).filter(|_| person::ready()) else {
            return true;
        };
        let live = (self.people.get(&id)).is_some_and(|old| old.same_body(&new));
        let put = new.clone();
        if live && in_frame(move || person::change(id, &put)) == Ok(true) {
            self.people.insert(id, new);
            return true;
        }
        false
    }

    fn provoke(&mut self, id: u32, by: u32) {
        let Some(enemy) = self.find(id).filter(|b| b.hostile()).map(|b| b.handle) else {
            return;
        };
        let done = in_frame(move || {
            let (m, world) = (&ProcessMemory, objects::get(objects::WORLD)?);
            let friend = world::made(m, world, by)?;
            // Lido de novo neste quadro: o inimigo pode ter saído do mapa.
            let all = world::read(m, world);
            let targets = all.iter().find(|b| b.handle == enemy)?.targets?;
            person::notice(targets, friend).then_some(())
        });
        if done != Ok(Some(())) {
            tracing::debug!("{id:x} não viu o amigo: {done:?}");
        }
    }

    fn blow(&mut self, id: u32, which: &str) {
        if self.is_taken(id) {
            return;
        }
        if let Some(human) = self.find(id).filter(|b| b.is_human()) {
            let (chr, handle, Ok(act)) = (human.chr, human.handle, which.parse()) else {
                return;
            };
            let done = in_frame(move || {
                let same = ProcessMemory.u32(chr + world::CHR_HANDLE) == Some(handle);
                // SAFETY: isto é um quadro do jogo, e o personagem ainda é o mesmo.
                same && unsafe { crate::acts::repeat(chr, handle, act) }
            });
            if done != Ok(true) {
                tracing::info!("golpe {act} de {} não repetido: {done:?}", human.kind);
            }
            return;
        }
        if let Some(enemy) = self.find(id).filter(|b| b.hostile()) {
            let blow = which.parse().ok().filter(|n| repeats(enemy, *n));
            let Some(n) = blow.filter(|n| lacks(enemy, *n)) else {
                return;
            };
            let (chr, handle) = (enemy.chr, enemy.handle);
            let named = world::enemy_move(n).is_some_and(|name| {
                let done = in_frame(move || {
                    let same = ProcessMemory.u32(chr + world::CHR_HANDLE) == Some(handle);
                    // SAFETY: isto é um quadro do jogo, e o personagem ainda é o mesmo.
                    same && unsafe { events::fire(chr, &name) }
                });
                done == Ok(true)
            });
            if !named {
                write(world::animate(enemy, n));
            }
            return;
        }
        if !self.people.contains_key(&id) {
            return self.strike(id);
        }
        // Este corpo golpeia pelos pedidos de quem o comanda ([`Engine::ask`]).
        let _ = which;
    }

    /// Só o mesmo corpo entende os mesmos pedidos: o cavaleiro do costume só golpeia.
    fn ask(&mut self, id: u32, what: &str) {
        if self.people.contains_key(&id)
            && let Some((at, rests)) = self.find(id).and_then(|b| Some((b.asks?, at_rest(b))))
        {
            asks::give(at, what);
            if rests && asks::shows(what) {
                let new = || (Instant::now(), what.into());
                self.owes.entry(id).or_insert_with(new);
            }
        } else if asks::shows(what) && self.still < STILL {
            self.still += 1;
            let known = self.people.contains_key(&id);
            tracing::info!(
                "o pedido {what:?} não chegou ao amigo {id:x}: com o corpo dele = {known}"
            );
        }
    }

    fn perform(&mut self, id: u32, what: &str) {
        if let Some(grab) = Grab::parse(what) {
            if self.people.contains_key(&id) {
                self.grab(id, grab);
            }
            return;
        }
        let Some(b) = self.find(id).filter(|_| self.people.contains_key(&id)) else {
            return;
        };
        if let Some(all) = Deed::read(what) {
            let handle = b.handle;
            let done = in_frame(move || repeat(handle, &all));
            if !matches!(done, Ok(Some(()))) {
                tracing::info!("movimento {what:?} não repetido: {done:?}");
            }
            return;
        }
        // Ele já saiu da escada, e o corpo daqui não viu o fim dela.
        if what.is_empty() && world::shown(&ProcessMemory, b.chr).is_some_and(world::is_ladder) {
            let handle = b.handle;
            let _ = in_frame(move || {
                let chr = world::made(&ProcessMemory, objects::get(objects::WORLD)?, handle)?;
                // SAFETY: isto é um quadro do jogo, e o corpo foi achado agora.
                Some(unsafe { events::stand(chr) })
            });
            return;
        }
        let next = match what.parse().ok().filter(|n| world::is_scene(*n)) {
            Some(n) => n,
            // Ele parou antes do fim, ou estava num gesto que não acaba sozinho. Se o corpo já faz outra coisa, não se corta o que ele faz.
            None if world::shown(&ProcessMemory, b.chr).is_some_and(world::is_scene) => STAND,
            None => return,
        };
        write(world::animate(b, next));
    }

    fn strike(&mut self, id: u32) {
        write(self.find(id).and_then(|b| world::animate(b, STRIKE)));
    }

    fn set_health(&mut self, id: u32, health: i32) {
        write(self.find(id).map(|b| world::health(b, health)));
        if health <= 0 {
            self.finish(id);
        }
    }

    fn add_health(&mut self, id: u32, by: i32) {
        // A vida deste instante, e não a da última leitura.
        let now = self.find(id).and_then(|b| {
            let now = world::health_now(&ProcessMemory, b)?;
            let left = (now + by).clamp(0, b.health[1]);
            (now > 0).then(|| (world::health(b, left), left))
        });
        let Some((all, left)) = now else {
            return;
        };
        write(Some(all));
        if left == 0 {
            self.finish(id);
        }
    }

    fn act(&mut self, id: u32) -> Option<(Act, String)> {
        self.deeds.acts.get(&id).cloned()
    }

    fn marks(&mut self) -> Option<Vec<Mark>> {
        let me = self.beings.first()?;
        for flag in beaten::tick(me.fighting) {
            let near = |b: &&Being| world::distance(b.position, me.position) < ARENA_M;
            let boss = self.beings.iter().filter(near);
            let boss = boss.filter(|b| flags::is_boss(flag, b.kind));
            let boss = boss.filter(|b| beaten::falls(flag, me.fighting, b.position, b.health[0]));
            write(boss.map(|b| world::health(b, 0)).next());
        }
        settle(world::save_of(me).unwrap_or_default(), me.position);
        self.deeds.read()
    }

    fn raise(&mut self, ids: &[u32]) -> Result<Vec<(u32, bool)>, String> {
        let ids = ids.to_vec();
        let who = self.beings.first().and_then(world::save_of);
        let who = who.unwrap_or_default();
        let place = self.beings.first().map(|b| b.place.clone());
        let place = place.unwrap_or_default();
        ids.iter().for_each(|id| self.deeds.told.given(*id));
        // É na avaliação dos roteiros que um chefe derrotado some.
        crate::ambush::start();
        in_frame(move || {
            let m = &ProcessMemory;
            let open = objects::get(objects::FLAGS).zip(objects::get(objects::FIELD));
            let flags = open.and_then(|(man, field)| Flags::open(m, man, field));
            let flags = flags.ok_or("o jogo está carregando")?;
            let one = |id: u32| {
                let (spot, off) = (flags.find(id), flags.get(id) == Some(false));
                if off && wake::ask(id, &who) {
                    return (id, true);
                }
                if is_replaced(id, |id| flags.get(id) == Some(true)) {
                    return (id, true);
                }
                if id == SETTLED_FIRE
                    && let Some(old) = flags.find(STOPGAP)
                {
                    // SAFETY: como abaixo.
                    unsafe { flags::set(old, false) };
                }
                // Só um ponto da história de cada personagem vale por vez.
                let others = tale::group(id).filter(|_| off).into_iter().flatten();
                for old in others.filter_map(|other| flags.find(other)) {
                    // SAFETY: como abaixo.
                    unsafe { flags::set(old, false) };
                }
                // As almas ficam devidas no mesmo instante da derrota: se o jogo salvar entre uma coisa e outra, elas não se perdem.
                let debt = souls::debt(id).filter(|_| off);
                let debt = debt.and_then(|id| flags.find(id));
                for spot in debt.into_iter().chain(spot) {
                    // SAFETY: achado agora, neste processo e neste quadro, com a partida aberta.
                    unsafe { flags::set(spot, true) };
                }
                if off && levers::restarts(id) && levers::map_of(id) == place {
                    beaten::again(id);
                }
                if off {
                    // SAFETY: isto é um quadro do jogo, com a partida aberta.
                    unsafe { open::show(id) };
                    if BOSSES.iter().any(|(boss, _)| *boss == id) && souls::is_there(id, &place) {
                        beaten::ask(id);
                    }
                }
                (id, spot.is_some())
            };
            Ok::<_, &str>(ids.into_iter().map(one).collect())
        })?
        .map_err(String::from)
    }

    /// Quem morreu no mundo do amigo só some daqui quando o mapa carrega de novo.
    fn waits(&self, id: u32) -> bool {
        wake::is_waiting(id) || tale::is_death(id)
    }

    fn switches(&mut self) -> Vec<(u32, bool)> {
        let flags = objects::get(objects::FLAGS).zip(objects::get(objects::FIELD));
        let flags = flags.and_then(|(man, field)| Flags::open(&ProcessMemory, man, field));
        let Some(flags) = flags else {
            return vec![];
        };
        if parts::due() {
            _ = in_frame(parts::settle);
        }
        let mut all = levers::sides(|id| flags.get(id));
        all.extend(parts::now());
        all
    }

    fn comers(&mut self) -> Vec<(u32, bool)> {
        let flags = objects::get(objects::FLAGS).zip(objects::get(objects::FIELD));
        let flags = flags.and_then(|(man, field)| Flags::open(&ProcessMemory, man, field));
        let Some(flags) = flags else {
            return vec![];
        };
        let m = &ProcessMemory;
        let dead = self.beings.iter().filter(|b| b.helps() && b.health[0] <= 0);
        let dead: Vec<_> = dead.filter_map(|b| invaders::entity_of(m, b.chr)).collect();
        for id in invaders::fallen(&dead, |id| flags.get(id)) {
            let done = in_frame(move || {
                let open = objects::get(objects::FLAGS).zip(objects::get(objects::FIELD));
                let flags = open.and_then(|(man, field)| Flags::open(&ProcessMemory, man, field));
                // SAFETY: achado agora, neste processo e neste quadro, com a partida aberta.
                flags
                    .and_then(|f| f.find(id))
                    .map(|spot| unsafe { flags::set(spot, true) })
            });
            tracing::info!("um ajudante caiu aqui ({id}): {done:?}");
        }
        invaders::now(|id| flags.get(id))
    }

    fn switch(&mut self, id: u32, on: bool) -> Result<bool, String> {
        if invaders::is_one(id) {
            return bring(id, on).map(|()| true);
        }
        if parts::is_one(id) {
            parts::told(id, on);
            return in_frame(parts::settle).map(|()| true);
        }
        if !levers::is_switch(id) {
            return Ok(false);
        }
        in_frame(move || {
            let open = objects::get(objects::FLAGS).zip(objects::get(objects::FIELD));
            let flags = open.and_then(|(man, field)| Flags::open(&ProcessMemory, man, field));
            let spot = flags.and_then(|f| f.find(id));
            let spot = spot.ok_or("o jogo está carregando")?;
            // SAFETY: achado agora, neste processo e neste quadro, com a partida aberta.
            unsafe { flags::set(spot, on) };
            tracing::info!("marca {id}: um amigo a levou para {on}");
            Ok::<_, &str>(true)
        })?
        .map_err(String::from)
    }

    fn saves(&self) -> Option<String> {
        crate::saves::folder().map(|dir| dir.display().to_string())
    }

    fn worlds(&mut self) -> Vec<String> {
        (self.beings.first()).map_or_else(Vec::new, |me| me.near.clone())
    }

    fn balance(&mut self, players: u32) -> bool {
        self.balance.keep(&self.beings, players)
    }

    fn difficulty(&self) -> Option<String> {
        terms::difficulty()
    }

    fn play_at(&mut self, difficulty: Option<&str>) {
        terms::play_at(difficulty);
    }

    fn say(&mut self, text: &str) {
        mb_d3d11::notice::say(text);
    }

    /// O cavaleiro do costume deixaria cair um item: ele só some até o amigo voltar.
    fn fell(&mut self, id: u32) {
        if self.people.contains_key(&id) {
            write(self.find(id).and_then(|b| world::mortal(&ProcessMemory, b)));
            self.set_health(id, 0);
        } else {
            self.remove(id);
        }
    }

    fn hold(&mut self, on: bool) {
        fallen::hold(on);
    }

    fn release(&mut self, place: &str) {
        fallen::release(place);
    }

    fn home(&self) -> Option<String> {
        fallen::home()
    }

    fn resting(&self) -> Option<String> {
        let me = self.beings.first().filter(|b| b.player)?;
        crate::session::sits(me).then(fallen::resting).flatten()
    }

    fn watch(&mut self, view: Option<View>) {
        fallen::watch(view);
    }

    fn gaze(&mut self) -> Gaze {
        fallen::gaze()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::someone_at;

    #[test]
    fn the_stopgap_travel_gives_way_to_the_real_bonfire() {
        assert!(
            !is_replaced(STOPGAP, |_| false),
            "ainda não acendeu a de lá"
        );
        assert!(is_replaced(STOPGAP, |id| id == SETTLED_FIRE));
        assert!(!is_replaced(SETTLED_FIRE, |_| true));
    }

    #[test]
    fn a_record_makes_another_like_it() {
        assert_eq!(record(""), Some(FRIEND));
        assert_eq!(record("c1430:143040"), Some(("c1430", 143_040)));
        for bad in ["c0000:100", "c14300:1", "143040", "c1430:x", "../x:1"] {
            assert_eq!(record(bad), None, "{bad}");
        }
        let all = order("c1280", 128_000, 7, [1.0, 2.0, 3.0], 0.5);
        let at = |off| &all.iter().find(|(o, _)| *o == off).unwrap().1;
        assert_eq!(at(ORDER)[4..8], 2.0f32.to_le_bytes());
        assert_eq!(at(ORDER + ORDER_MODEL).len(), 16);
        assert_eq!(at(ORDER + ORDER_MODEL_SIZE)[..8], 5u64.to_le_bytes());
        // Primeiro o pedido inteiro, depois a ordem de começar.
        assert_eq!(all.last().unwrap().0, STEP);
    }

    #[test]
    fn a_friend_born_standing_takes_a_step_until_it_lands() {
        let mut b = someone_at([0.0; 3]);
        let still = Way {
            ahead: [0.0; 2],
            yaw: 90.0,
            sprint: false,
        };
        (b.made, b.landed) = (true, false);
        let [x, z] = first_step(&b, still);
        // 90 graus olha para -x.
        assert!((x + FIRST_STEP).abs() < 1e-5 && z.abs() < 1e-5);
        let walking = Way {
            ahead: [0.0, 1.0],
            ..still
        };
        assert_eq!(first_step(&b, walking), [0.0, 1.0]);
        b.landed = true;
        assert_eq!(first_step(&b, still), [0.0; 2]);
        // As criaturas do mapa são do jogo.
        (b.made, b.landed) = (false, false);
        assert_eq!(first_step(&b, still), [0.0; 2]);
    }

    #[test]
    fn whoever_changes_shape_is_repeated_and_the_boss_rising_is_not() {
        let mut b = someone_at([0.0; 3]);
        (b.team, b.thinks, b.kind) = (6, true, 511_000);
        b.doing = 20_010;
        assert!(someone(&b).striking && someone(&b).blow == "20010");
        b.doing = 20_002;
        assert!(!someone(&b).striking, "quem o levanta é `wake`");
        (b.kind, b.doing) = (110_010, 20_001);
        assert!(someone(&b).striking, "os comuns também");
        assert!(!lacks(&b, 20_001), "esta cópia já está nisso");
        assert!(lacks(&b, 7_000) && lacks(&b, 3_000));
        b.doing = 3_000;
        assert!(someone(&b).striking);
    }

    #[test]
    fn only_the_persons_gestures_travel() {
        let mut me = someone_at([0.0; 3]);
        (me.player, me.shown) = (true, 80_100);
        assert_eq!(someone(&me).scene, "80100");
        me.shown = 68_000;
        assert!(
            crate::session::sits(&me),
            "é assim que a sala sabe do descanso"
        );
        me.shown = 27_117;
        assert!(!crate::session::sits(&me));
        assert_eq!(someone(&me).scene, "");
        (me.player, me.shown) = (false, 68_010);
        assert_eq!(someone(&me).scene, "");
    }

    #[test]
    fn holding_an_enemy_travels_and_nobody_moves_who_is_held() {
        let held = |holds| crate::grab::Held {
            number: 110_080,
            holds,
            other: 9,
        };
        let mut me = someone_at([0.0; 3]);
        (me.player, me.handle, me.shown) = (true, 1, 20_030_400);
        (me.held, me.held_with) = (Some(held(true)), Some(7));
        assert_eq!(someone(&me).scene, "grab 110080 7 1");
        me.held = Some(held(false));
        assert_eq!(someone(&me).scene, "grab 110080 7 0");
        // Preso com alguém que não é inimigo, ou longe demais para saber quem é.
        me.held_with = None;
        assert_eq!(someone(&me).scene, "");

        let mut friends = Friends::default();
        let mut enemy = someone_at([1.0, 0.0, 0.0]);
        (enemy.handle, enemy.held) = (9, Some(held(false)));
        friends.see(&[me.clone(), enemy.clone()]);
        assert!(friends.is_taken(9));
        let since = friends.held[&9];
        friends.see(&[me.clone(), enemy.clone()]);
        assert_eq!(friends.held[&9], since, "conta desde o começo");
        enemy.held = None;
        friends.see(&[me, enemy]);
        assert!(!friends.is_taken(9));
    }

    #[test]
    fn who_goes_out_to_the_room() {
        let mut b = someone_at([1.0, 2.0, 3.0]);
        b.yaw = 0.0;
        let s = someone(&b);
        assert_eq!((s.id, s.at, s.player), (b.handle, [1.0, 2.0, 3.0], false));
        assert!((s.yaw.abs() - 180.0).abs() < 1e-3);
    }
}

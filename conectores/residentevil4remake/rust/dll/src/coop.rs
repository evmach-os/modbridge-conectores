//! O co-op neste jogo ([`mb_coop`]): o corpo de cada amigo é um personagem do próprio jogo que não decide nada, com a aparência dele, que
//! segue as poses e os movimentos dele. Os inimigos são os de quem hospeda: o mesmo tem o mesmo número nos dois computadores, e o daqui
//! faz o que o de lá faz. O saque é o de cada jogo.

pub mod ally;
pub mod area;
pub mod arms;
pub mod boats;
mod body;
#[cfg(debug_assertions)]
mod catalog;
mod dress;
mod failed;
mod fallen;
mod finds;
pub mod foes;
mod gates;
mod grips;
mod ground;
mod hurt;
mod ladders;
pub mod lairs;
mod lamp;
pub mod lifts;
pub mod limbs;
#[cfg(debug_assertions)]
pub mod mirror;
mod moves;
pub mod nests;
mod pieces;
mod press;
mod pull;
mod quests;
mod rescue;
mod roles;
mod scenes;
mod seats;
mod senses;
pub mod shells;
pub mod stand;
mod starts;
mod story;
pub mod terms;
mod things;
pub mod veil;
mod weapon;

#[cfg(test)]
pub use things::lacks;

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::Instant;

use mb_coop::{
    Act, Ally, AllyOrder, AllyState, Engine, Gaze, Grab, Ground, Held, Hold, Led, Line, Make, Mark,
    Nest, Pose, Rules, Someone, Summoned, Tempo, Throw, View, Write, offered,
};
use mb_loader::filelog::FileLog;
use mb_loader::laps;
use mb_re_types::db::Db;
use mb_shim::session::{Fault, capability};
use mb_shim::v1::{
    Capability, Command, CoopPoseFrame, CoopRequest, Event, Value, command_result::Payload,
    value::Kind,
};
use mb_vr_d3d12::notice;
use mb_vr_hands::pad::button;

use crate::link::{Being, GAME, Is, Remake, yaw};
use body::Body;
pub use fallen::watching;
use moves::{Teller, Tracker};

/// `CoopPoseFlag`: mirando e agachado.
const AIMING: u32 = 32;
const CROUCHED: u32 = 4;
/// O corpo de um amigo não perde vida aqui: quem o fere são os inimigos do jogo dele.
const WHOLE: i32 = 1000;
/// O mais rápido que alguém anda aqui, em m/s: no carrinho da mina, no barco e na moto de água.
const FASTEST: f64 = 25.0;
/// H, a tecla de voltar para o lado de quem hospeda.
const CALL_KEY: u16 = b'H' as u16;
/// No barco, com um amigo a bordo: trocar quem dirige. É a tecla e o botão de recarregar, que lá não têm uso.
const SWAP_KEY: u16 = b'R' as u16;
static TIE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

/// Um número à sorte, nunca zero.
fn draw() -> u32 {
    use std::hash::{BuildHasher, Hasher};
    let lots = std::collections::hash_map::RandomState::new();
    (lots.build_hasher().finish() as u32) >> 1 | 1
}

/// Numa cena, um amigo mais perto do que isto está dentro da pessoa daqui.
const INSIDE_M: f32 = 1.0;
/// De quanto em quanto tempo se olham as escadas.
const CLIMB: std::time::Duration = std::time::Duration::from_millis(500);
/// Até quando um inimigo que acabou de chegar pode ser de uma peça que ainda não se leu.
const UNSURE: std::time::Duration = std::time::Duration::from_secs(5);
/// Nenhum agarrão dura tanto: o fim dele se perdeu, e a pessoa está presa.
const LONGEST_GRIP: std::time::Duration = std::time::Duration::from_secs(20);
/// Quem caiu não fica nas mãos de ninguém: voltaria ainda preso, sem poder pegar nem abrir nada.
const DOWN_GRIP: std::time::Duration = std::time::Duration::from_millis(300);

const RULES: Rules = Rules {
    game: GAME,
    saves: "*.bin",
    unlisted: |id| things::is_from_elsewhere(id) || story::is_story(id),
    guided: true,
    mirrored: true,
    // O jogo move os inimigos de toda área carregada, a qualquer distância de quem joga.
    around: f32::INFINITY,
    fastest: 0.0,
};

pub fn capabilities() -> Vec<Capability> {
    let number = |n| Value {
        kind: Some(Kind::DoubleValue(n)),
    };
    let is = |on| Value {
        kind: Some(Kind::BoolValue(on)),
    };
    // O saque é o de cada jogo, e as áreas se ligam: a sala vale no mapa inteiro.
    let combat = [
        ("loot_remove", is(false)),
        ("experience", is(false)),
        ("guest_quest_items", is(false)),
        ("respawn", is(true)),
        ("whole_map", is(true)),
        ("foe_health", is(true)),
        ("difficulty", is(true)),
        ("confirmed", is(true)),
    ];
    vec![
        capability("coop.pose", &[("max_speed_mps", number(FASTEST))]),
        capability(
            "coop.puppet",
            &[("looks", offered(&body::looks())), ("allies", is(true))],
        ),
        capability("coop.combat", &combat),
        // Quem entra recebe o que quem hospeda já abriu.
        capability("coop.progress", &[("host_base", is(true))]),
    ]
}

static LOG: OnceLock<FileLog> = OnceLock::new();

pub fn log(to: &FileLog) {
    _ = LOG.set(to.clone());
}

pub fn tell(text: &str) {
    if let Some(log) = LOG.get() {
        log.line(format!("co-op: {text}"));
    }
}

/// Só para as provas: `sem-<parte>.txt`, ao lado do arquivo de `MODBRIDGE_PERGUNTA`, desliga essa parte, para se ver a diferença.
#[cfg(debug_assertions)]
pub fn without(part: &str) -> bool {
    has_beside(&format!("sem-{part}.txt"))
}

/// Só para as provas: `do-amigo.txt` faz os arremessos tratarem todo inimigo como movido por outro jogo.
fn theirs() -> bool {
    #[cfg(debug_assertions)]
    return has_beside("do-amigo.txt");
    #[cfg(not(debug_assertions))]
    false
}

/// Só para as provas: há um arquivo com este nome ao lado do de `MODBRIDGE_PERGUNTA`? Quem olha a pasta é outra thread: perguntar ao disco
/// dentro do quadro já o parou por 29 ms.
#[cfg(debug_assertions)]
pub fn has_beside(name: &str) -> bool {
    use std::sync::{Mutex, PoisonError};
    static HERE: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    let look = || -> Option<Vec<String>> {
        let file = std::path::PathBuf::from(std::env::var_os("MODBRIDGE_PERGUNTA")?);
        let all = std::fs::read_dir(file.parent()?).ok()?.flatten();
        let names = all.map(|f| f.file_name().to_string_lossy().into_owned());
        Some(names.filter(|n| n.ends_with(".txt")).collect())
    };
    let here = HERE.get_or_init(|| {
        std::thread::spawn(move || {
            while let Some(names) = look() {
                if let Some(here) = HERE.get() {
                    *here.lock().unwrap_or_else(PoisonError::into_inner) = names;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
        Mutex::default()
    });
    let here = here.lock().unwrap_or_else(PoisonError::into_inner);
    here.iter().any(|n| n == name)
}

/// Só para as provas: a fita da partida, ao lado do arquivo de `MODBRIDGE_PERGUNTA`. Numa medida de desempenho, `MODBRIDGE_SEM_FITA` a desliga.
#[cfg(debug_assertions)]
fn recorded(mut room: mb_coop::Club) -> mb_coop::Club {
    let beside = std::env::var_os("MODBRIDGE_PERGUNTA");
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    if let (Some(beside), Ok(at), None) = (beside, at, std::env::var_os("MODBRIDGE_SEM_FITA")) {
        let name = format!("fita-{}.jsonl", at.as_millis());
        let file = std::path::PathBuf::from(beside).with_file_name(name);
        room.record(mb_coop::tape::Tape::new(move |line| {
            mb_loader::filelog::append_later(file.clone(), line);
        }));
    }
    room
}

/// As funções do jogo que o co-op usa.
pub struct Tools {
    body: body::Calls,
    moves: moves::Calls,
    weapon: weapon::Calls,
    things: things::Calls,
    story: story::Calls,
    fallen: fallen::Calls,
    hurt: hurt::Calls,
    grips: Result<grips::Calls, String>,
    /// Sem isto, quem segura um amigo só o solta com tiros e facadas.
    press: Result<press::Calls, String>,
    rescue: Result<rescue::Calls, String>,
    /// Sem isto, o fracasso da missão é só de quem o causou.
    failed: Result<failed::Calls, String>,
    /// Sem isto, o inimigo que espera com um papel só age para quem hospeda.
    roles: Result<(), String>,
    /// Sem isto, o item novo para a pessoa na tela dele.
    finds: Result<(), String>,
    pieces: Result<pieces::Calls, String>,
    /// Sem isto, cada amigo aparece com o corpo que o jogo lhe deu.
    dress: Result<dress::Calls, String>,
    rays: ground::Rays,
    /// Sem uma destas, só ela falta: o resto do co-op segue, e o registro diz qual.
    ally: Result<ally::Calls, String>,
    clock: Result<foes::Clock, String>,
    lamp: Result<lamp::Calls, String>,
    terms: Result<terms::Calls, String>,
    /// Sem isto, cada um vê as cenas da história na hora em que chega a elas.
    scenes: Result<scenes::Calls, String>,
    starts: Result<starts::Starts, String>,
    pull: Result<pull::Calls, String>,
    /// Sem isto, cada um tem o seu barco no lago.
    boats: Result<boats::Calls, String>,
    /// Sem isto, a granada do amigo e o que os inimigos jogam nele não aparecem.
    shells: Result<shells::Calls, String>,
    /// Sem isto, a dinamite acesa na mão de um inimigo só se vê no jogo que o move.
    arms: Result<arms::Calls, String>,
}

impl Tools {
    fn foes(&self) -> foes::Tools<'_> {
        foes::Tools {
            moves: &self.moves,
            clock: self.clock.as_ref().ok(),
            hurt: &self.hurt,
        }
    }

    fn lacks(&self) {
        if let Err(why) = &self.ally {
            tell(&format!("a Ashley fica a de cada jogo: {why}"));
        }
        if let Err(why) = &self.terms {
            tell(&format!(
                "a vida dos inimigos e a dificuldade ficam as de cada jogo: {why}"
            ));
        }
        if let Err(why) = &self.lamp {
            tell(&format!("a lanterna do amigo não aparece: {why}"));
        }
        if let Err(why) = &self.pieces {
            tell(&format!("sem os movimentos das peças do cenário: {why}"));
        }
        if let Err(why) = &self.grips {
            tell(&format!("o amigo agarrado não aparece preso: {why}"));
        }
        if let Err(why) = &self.press {
            tell(&format!(
                "quem segura um amigo não deixa chegar perto: {why}"
            ));
        }
        if let Err(why) = &self.rescue {
            tell(&format!("sem o chute em quem segura um amigo: {why}"));
        }
        if let Err(why) = &self.starts {
            tell(&format!(
                "a cena do amigo ainda precisa ser acionada à mão: {why}"
            ));
        }
        if let Err(why) = &self.pull {
            tell(&format!("o salto até a cena do amigo é às claras: {why}"));
        }
        if let Err(why) = &self.failed {
            tell(&format!(
                "o fracasso da missão é só de quem o causou: {why}"
            ));
        }
        if let Err(why) = &self.things.ladders {
            tell(&format!(
                "a escada que um inimigo largou pode ficar fechada: {why}"
            ));
        }
        if let Err(why) = &self.roles {
            tell(&format!(
                "quem espera num lugar só age para quem hospeda: {why}"
            ));
        }
        if let Err(why) = &self.finds {
            tell(&format!("o item novo ainda para o jogo: {why}"));
        }
        if let Err(why) = &self.dress {
            tell(&format!("cada um fica com a aparência que tem: {why}"));
        }
        if let Err(why) = &self.clock {
            tell(&format!("os golpes não se acertam no tempo: {why}"));
        }
        if let Err(why) = &self.scenes {
            tell(&format!(
                "as cenas da história não esperam os amigos: {why}"
            ));
        }
        if let Err(why) = &self.story.quests {
            tell(&format!(
                "os pedidos do mercador ficam os de cada um: {why}"
            ));
        }
        if let Err(why) = &self.things.seats {
            tell(&format!("dois podem usar o mesmo canhão: {why}"));
        }
        if let Err(why) = &self.things.lifts {
            tell(&format!("cada um tem o seu elevador: {why}"));
        }
        if let Err(why) = &self.boats {
            tell(&format!("cada um tem o seu barco: {why}"));
        }
        if let Err(why) = &self.shells {
            tell(&format!("o que se arremessa não aparece: {why}"));
        }
        for why in self.shells.iter().flat_map(|s| &s.lacks) {
            tell(why);
        }
        match &self.arms {
            Ok(arms) => arms.lacks().iter().for_each(|why| tell(why)),
            Err(why) => tell(&format!(
                "as mãos dos inimigos ficam as de cada jogo: {why}"
            )),
        }
        for why in self.boats.iter().flat_map(boats::Calls::lacks) {
            tell(&why);
        }
    }
}

/// O que a sala mudou neste jogo: os corpos dos amigos, pelo número que o jogo deu a cada um, os inimigos divididos, o mundo e a queda.
#[derive(Default)]
struct Friends {
    all: HashMap<u32, Body>,
    /// Pedido ao jogo, ainda sem corpo.
    making: Option<(u32, [f32; 3], f32, Instant)>,
    foes: foes::Foes,
    arms: arms::Arms,
    /// Que inimigo daqui persegue que amigo.
    prey: HashMap<u32, u32>,
    things: things::Things,
    story: story::Story,
    fallen: fallen::Fallen,
    /// A roupa de quem joga aqui.
    clothes: dress::Wardrobe,
    hurt: mb_coop::Hurt,
    terms: terms::Terms,
    veils: veil::Veils,
    scenes: scenes::Scenes,
    pull: pull::Pull,
    /// Os que seguram um amigo, e por isso deixam chegar perto.
    eased: press::Eased,
    /// A pessoa leu que uma cena espera os amigos.
    told_to_wait: bool,
    boats: boats::Boats,
    seats: seats::Seats,
    /// Quem hospeda: na dúvida, o leme é dele. E se o botão de trocar já estava apertado.
    hosts: bool,
    swaps: bool,
    /// Os agarrões que o jogo daqui não aceitou, para o registro dizer cada um uma vez.
    refused: HashSet<u32>,
    /// Os inimigos de outro jogo que já estavam apanhando na última olhada.
    reeling: HashSet<u32>,
    /// Quem agarra a pessoa daqui, e desde quando.
    grip: Option<(u32, Instant)>,
    ends: mb_coop::ends::Ends,
    ladders: ladders::Ladders,
    climbed: Option<Instant>,
    /// Quem golpeou desde a última escolha dos alvos.
    struck: HashSet<u32>,
    aims: mb_coop::Aims,
    senses: senses::Senses,
    /// Quando cada inimigo apareceu, e se já se sabe se uma peça o segura. Só em quem hospeda.
    met: HashMap<u32, (Instant, bool)>,
    begun: Option<Instant>,
    /// Como a Ashley está no jogo de quem hospeda.
    ally: Option<AllyState>,
    /// O veículo em que ela, ou o Luis, está sentada lá, neste passo.
    seated: Option<u32>,
    /// O jogo daqui deixava que a levassem: devolver, quando ela voltar a ser dele.
    kept: bool,
}

/// De quem é a roupa que a pessoa daqui veste; zero = a dela.
static WORN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// A parte da malha do corpo que é o chapéu da roupa vestida agora.
pub fn hat() -> Option<u64> {
    body::hat(WORN.load(std::sync::atomic::Ordering::Relaxed))
}

/// A sala e tudo o que é dela.
pub struct Club {
    room: mb_coop::Club,
    tools: Tools,
    friends: Friends,
    /// Os movimentos de quem joga e dos inimigos, para notar os que recomeçam.
    mine: Teller,
    gun: mb_coop::Gun,
    theirs: HashMap<u32, Tracker>,
    warm: bool,
    #[cfg(debug_assertions)]
    mirror: mirror::Mirror,
    #[cfg(debug_assertions)]
    villagers: mirror::Villagers,
}

type Said = Result<Option<Payload>, Fault>;

impl Club {
    pub fn find(types: &Db) -> Result<Self, String> {
        limbs::find(types)?;
        #[cfg(debug_assertions)]
        mirror::find(types)?;
        #[cfg(debug_assertions)]
        catalog::find(types);
        Ok(Self {
            #[cfg(debug_assertions)]
            room: recorded(mb_coop::Club::new(RULES)),
            #[cfg(not(debug_assertions))]
            room: mb_coop::Club::new(RULES),
            tools: Tools {
                body: body::Calls::find(types)?,
                moves: moves::Calls::find(types)?,
                weapon: weapon::Calls::find(types)?,
                things: things::Calls::find(types)?,
                story: story::Calls::find(types)?,
                fallen: fallen::Calls::find(types)?,
                hurt: hurt::Calls::find(types)?,
                grips: grips::Calls::find(types),
                press: press::Calls::find(types),
                rescue: rescue::Calls::find(types),
                failed: failed::Calls::find(types),
                roles: roles::hook(types),
                finds: finds::hook(types),
                pieces: pieces::Calls::find(types),
                dress: dress::Calls::find(types),
                rays: ground::Rays::find(types)?,
                ally: ally::Calls::find(types),
                clock: foes::Clock::find(types),
                lamp: lamp::Calls::find(types),
                terms: terms::Calls::find(types),
                scenes: scenes::Calls::find(types),
                starts: starts::Starts::find(types),
                pull: pull::Calls::find(types),
                boats: boats::Calls::find(types),
                shells: shells::Calls::find(types),
                arms: arms::Calls::find(types),
            },
            friends: Friends::default(),
            mine: moves::teller(),
            gun: mb_coop::Gun::default(),
            theirs: HashMap::new(),
            warm: false,
            #[cfg(debug_assertions)]
            mirror: mirror::Mirror::default(),
            #[cfg(debug_assertions)]
            villagers: mirror::Villagers::default(),
        })
    }

    pub fn is_open(&self) -> bool {
        self.room.is_open()
    }

    pub fn answer(
        &mut self,
        game: &mut Remake,
        command: &Command,
        request: &CoopRequest,
    ) -> Option<Said> {
        let all = self.people(game);
        laps::lap("pedidos: ler");
        let mut hands = Hands::new(game, &self.tools, &mut self.friends);
        self.room.answer(&mut hands, command, request, &all)
    }

    pub fn step(&mut self, game: &mut Remake) -> Vec<(u64, Said)> {
        if !self.warm && game.is_playing() {
            self.warm = true;
            let begun = Instant::now();
            game.warm(body::sheet(""));
            tell(&format!("corpo preparado em {:?}", begun.elapsed()));
            self.tools.lacks();
        }
        if self.friends.pull.lights(Instant::now())
            && let Ok(calls) = &self.tools.pull
        {
            pull::Pull::lighten(calls, game.context());
        }
        // Uma cena é do jogo: a lista dos amigos sai da frente, e os avisos novos esperam ela acabar.
        if self.friends.told_to_wait && !self.friends.scenes.waits() {
            self.friends.told_to_wait = false;
            notice::unsay(mb_coop::SCENE_WAITS);
        }
        notice::hold(game.in_scene());
        let free = self.is_open() && game.is_playing() && !game.in_scene();
        notice::mates(if free { self.seen() } else { Vec::new() });
        let waiting = self.friends.making.is_some();
        limbs::want(self.tells());
        #[cfg(debug_assertions)]
        self.reflect(game);
        #[cfg(debug_assertions)]
        if mirror::foes_on() && game.is_playing() {
            self.villagers.step(game, &game.everyone(), &self.tools);
        }
        let story =
            (self.friends.scenes).undresses(self.friends.clothes.worn().is_some(), game.in_scene());
        self.friends.clothes.in_story = story;
        // Também depois do fim da sala: a roupa da pessoa volta a ser a dela.
        if let Ok(calls) = &self.tools.dress
            && !self.friends.clothes.is_idle()
            && game.is_playing()
            && (story || !game.in_scene())
            && let Some(me) = game.everyone().iter().find(|b| b.is == Is::Player)
        {
            self.friends.clothes.in_headset = crate::image::is_in_vr();
            self.friends.clothes.follow(game.context(), calls, me.who);
        }
        let worn = self.friends.clothes.worn();
        WORN.store(worn.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
        if !self.is_open() {
            self.friends.unveil(game);
        }
        if !self.is_open() && self.friends.all.is_empty() && !waiting {
            if self.room.owes() {
                let all = self.people(game);
                let mut hands = Hands::new(game, &self.tools, &mut self.friends);
                self.room.settle(&mut hands, &all);
            }
            return Vec::new();
        }
        let all = self.people(game);
        // As áreas se ligam, e quem está noutra continua sendo visto.
        let place = game.region();
        game.friends = self.friends.areas(&self.room);
        game.hosts = self.room.is_host();
        game.beside = self.room.beside();
        self.friends.hosts = game.hosts;
        laps::lap("sala: ler");
        let mut hands = Hands::new(game, &self.tools, &mut self.friends);
        let late = self.room.step(&mut hands, &all, &place);
        laps::lap("sala: regras");
        if let Some(calls) = game.veil.as_ref().ok().filter(|_| game.is_playing()) {
            calls.look(game.context());
        }
        laps::lap("áreas");
        if let Some(nests) = game.nests.as_ref().ok().filter(|_| game.is_playing()) {
            nests.look(game.context());
        }
        laps::lap("fichas");
        self.friends.unveil(game);
        laps::lap("esconder");
        self.friends.step(game, &self.tools, &self.room);
        game.drawn = self.friends.pull.wants();
        late
    }

    /// Há quem ouça o que o corpo de quem joga faz?
    fn tells(&self) -> bool {
        #[cfg(debug_assertions)]
        if mirror::on() || mirror::foes_on() {
            return true;
        }
        self.is_open()
    }

    /// Só para as provas: o amigo de mentira ao lado, com o que o Leon faz agora ([`mirror`]).
    #[cfg(debug_assertions)]
    fn reflect(&mut self, game: &Remake) {
        if !mirror::on() || !game.is_playing() {
            return;
        }
        let all = game.everyone();
        let Some(me) = all.iter().find(|b| b.is == Is::Player) else {
            return;
        };
        let Some(one) = self.someone(game, me) else {
            return;
        };
        // O corpo pedido leva alguns quadros para nascer: só outro o substitui.
        let old = self.mirror.code();
        if let Some((code, body)) = self.mirror.step(game, &all, &one) {
            if let Some(old) = old {
                self.friends.all.remove(&old);
            }
            self.friends.all.insert(code, body);
        }
        let other = self.mirror.code();
        let other = other.and_then(|code| Some((code, all.iter().find(|b| b.code == code)?)));
        if let (true, Ok(lamps)) = (crate::carry::asked("lanterna-minha.txt"), &self.tools.lamp) {
            lamps.force(game.context(), me.who, true);
        }
        let papers = crate::carry::written("papeis.txt");
        let mut looks = papers.split_whitespace().map(body::clothes);
        self.friends.clothes.wants = looks.next().flatten();
        if let Some((code, b)) = other
            && let Some(body) = self.friends.all.get_mut(&code)
        {
            body.clothes.wants = looks.next().flatten();
            self.mirror.send(&one, body);
            let c = game.context();
            self.mirror.compare(c, &self.tools, me.who, b.who, &one);
            catalog::step(
                c,
                [me.who, b.who].map(|who| self.tools.moves.motion_of(c, who)),
            );
        }
    }

    /// Os amigos, como aparecem na tela.
    fn seen(&self) -> Vec<notice::Mate> {
        let all = self.room.mates().into_iter();
        all.map(|m| notice::Mate {
            name: m.name,
            life: m.life,
        })
        .collect()
    }

    /// O jogo já carregou este lugar?
    pub fn has(&self, game: &Remake, place: [f32; 3]) -> bool {
        let ground = ground::Here {
            rays: &self.tools.rays,
            context: game.context(),
        };
        mb_coop::loaded(&ground, place)
    }

    pub fn news(&mut self) -> Vec<Event> {
        self.room.news()
    }

    pub fn poses(&mut self, arrived: &[CoopPoseFrame]) -> Option<CoopPoseFrame> {
        self.room.poses(arrived)
    }

    pub fn close(&mut self, game: &mut Remake) {
        notice::close();
        let mut hands = Hands::new(game, &self.tools, &mut self.friends);
        self.room.close(&mut hands);
        (game.hosts, game.beside) = (false, None);
        self.friends.end(game, &self.tools);
    }

    fn people(&mut self, game: &Remake) -> Vec<Someone> {
        if !game.is_playing() {
            return Vec::new();
        }
        let all = game.everyone();
        self.theirs
            .retain(|code, _| all.iter().any(|b| b.code == *code));
        let mut people = Vec::new();
        for b in &all {
            people.extend(self.someone(game, b));
        }
        if self.is_open() {
            self.friends.feel(game, &all, &self.tools);
            let things = &mut self.friends.things;
            let waiting = things.waiting(game.context(), &self.tools.things);
            let unsure = things.is_unsure();
            let here = |id: &u32| people.iter().any(|p| p.id == *id);
            self.friends.met.retain(|id, _| here(id));
            for one in people.iter_mut().filter(|p| p.foe) {
                one.waits = waiting.iter().any(|(id, _)| *id == one.id);
                // Anunciado antes de se ler o armário dele, ele sairia no jogo do amigo com a porta fechada aqui.
                one.waits |= self.room.is_host() && !self.friends.knows(one.id, unsure);
            }
            if let Some(one) = people.iter_mut().find(|p| p.player) {
                one.scene = held(game, &all, &self.tools);
            }
        }
        people
    }

    fn someone(&mut self, game: &Remake, b: &Being) -> Option<Someone> {
        let (c, (at, turn)) = (game.context(), game.place(b));
        let mut one = Someone {
            id: b.code,
            at,
            yaw: yaw(turn),
            health: [WHOLE; 2],
            ..Someone::default()
        };
        if self.friends.all.contains_key(&b.code) {
            return Some(one);
        }
        one.health = game.life(b)?;
        match b.is {
            Is::Player => {
                let doing = self.tools.body.doing(c, b.who);
                one.player = true;
                one.attacking = doing.attacking;
                let flag = |on, bit| if on { bit } else { 0 };
                one.flags = flag(doing.aiming, AIMING) | flag(doing.crouched, CROUCHED);
                one.hand = game.weapon(b);
                let rounds = game.rounds(b);
                one.striking = self.gun.fired(&one.hand, rounds, doing.shooting);
                if one.striking {
                    self.friends.senses.shot(b.code, at);
                }
                if one.striking || one.attacking {
                    self.friends.struck.insert(b.code);
                }
                one.busy = game.in_scene();
                one.rides = self.friends.boats.is_aboard();
                if self.friends.fallen.down {
                    one.health[0] = 0;
                }
                if self.tells() {
                    let moves = &self.tools.moves;
                    let (seen, kind) = (moves.seen(c, b.who, u32::MAX), moves.kind(c, b.who));
                    one.asks = (self.mine)
                        .tell(seen, kind, moves.values(c, b.who), Instant::now())
                        .into();
                    one.pitch = if crate::camera::in_world() {
                        let q = crate::camera::looking();
                        body::up([q.x, q.y, q.z, q.w])
                    } else {
                        self.tools.body.pitch(c, b.who)
                    }
                    .unwrap_or_default();
                    if let Some(shown) = limbs::shown() {
                        (one.yaw, one.body) = (shown.yaw, Some(shown.body));
                        // Em VR as mãos dele já dizem onde a arma está.
                        one.blend = limbs::Points::default().write();
                        if shown.left_handed {
                            one.asks = format!("{} {}", one.asks, body::left_handed());
                        }
                    } else {
                        let guns = &self.tools.weapon;
                        let gun = guns.in_hand(c, b.who);
                        let force = Some(guns.grip(c, b.who)).filter(|f| *f > 0.0);
                        // Com as duas mãos na arma, ela aponta para onde o jogo quer também sem mirar.
                        let holds = force.is_some_and(|f| f > 0.5);
                        let aims = gun.filter(|_| doing.aiming || !doing.running && holds);
                        let ahead = aims.and_then(|gun| limbs::ahead(c, gun));
                        let grip = force.zip(gun.and_then(|gun| limbs::grip_at(c, gun)));
                        one.blend = limbs::Points::of(ahead, [one.yaw, one.pitch], grip).write();
                    }
                    if let Some(doors) = self.friends.things.doors_text() {
                        one.asks = format!("{} {doors}", one.asks);
                    }
                    if self.tools.lamp.as_ref().is_ok_and(|l| l.is_lit(c, b.who)) {
                        one.asks = format!("{} {}", one.asks, lamp::word());
                    }
                    for more in [
                        self.friends.things.scares_text(),
                        self.friends.scenes.text(),
                        self.friends.ends.text(Instant::now()),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        one.asks = format!("{} {more}", one.asks);
                    }
                    if let Some(rides) = self.friends.boats.text() {
                        one.asks = format!("{} {rides}", one.asks);
                    }
                    if let Some(uses) = self.friends.seats.text(game.hosts) {
                        one.asks = format!("{} {uses}", one.asks);
                    }
                    let foes = game.everyone().into_iter();
                    let foes = foes.filter(|o| o.is == Is::Foe).map(|o| o.who);
                    if let Some(file) = moves.lent(c, b.who, foes) {
                        one.asks = format!("{} {}", one.asks, mb_re_types::layers::lent(file));
                    }
                    one.asks = format!("{} {}", one.asks, area::write(game.area(b)));
                }
            }
            Is::Partner if self.tools.ally.is_err() => {}
            Is::Foe | Is::Partner => {
                if b.is == Is::Foe {
                    one.foe = true;
                    one.alert = game.aware(b);
                    // Quem outro jogo move não dá golpes daqui.
                    one.attacking = self.room.is_open()
                        && !self.friends.foes.follows(b.code)
                        && self.tools.hurt.attacks(c, b.who);
                } else if let Ok(calls) = &self.tools.ally
                    && calls.state(c, b.who) == AllyState::Down
                {
                    // No chão ela ainda pode ser salva.
                    one.health[0] = one.health[0].max(1);
                }
                if self.room.is_open() {
                    let seen = self.tools.moves.seen(c, b.who, 1);
                    one.phase = seen.first().map(|s| s.frame);
                    one.blend = self.tools.moves.foe_values(c, b.who);
                    let now = self.theirs.entry(b.code).or_default().follow(seen);
                    // Todo movimento dele conta: o do outro jogo o repete.
                    let which = now.first().and_then(moves::number);
                    one.striking = which.is_some();
                    one.blow = which.unwrap_or_default().to_string();
                }
            }
            Is::Person => {}
        }
        Some(one)
    }
}

impl Friends {
    /// Já se sabe se uma peça segura este inimigo? `unsure`: falta ler alguma.
    fn knows(&mut self, id: u32, unsure: bool) -> bool {
        let (since, known) = self.met.entry(id).or_insert((Instant::now(), false));
        *known |= !unsure || since.elapsed() >= UNSURE;
        *known
    }

    /// Um amigo acionou uma cena: a pessoa daqui é levada para junto dele, e a cena é acionada por ela.
    fn gather(&mut self, game: &Remake, tools: &Tools, all: &[Being], me: &Being, here: [f32; 3]) {
        let busy = game.in_scene() || self.boats.is_aboard() || !held(game, all, tools).is_empty();
        let own = game.area(me);
        let up = self.all.values().filter(|b| !b.is_down() && !busy);
        let calls = up.filter_map(|b| {
            let (which, at) = b.calls?;
            let area = b.area.unwrap_or(own);
            mb_coop::in_reach(here, at, area::same(own, area)).then_some((which, at, area))
        });
        let calls: Vec<_> = calls.collect();
        let scenes: Vec<_> = calls.iter().map(|(which, at, _)| (*which, *at)).collect();
        let now = Instant::now();
        if let Some(way) = self.scenes.joins(here, &scenes) {
            let area = calls.iter().find(|(which, ..)| *which == way.which);
            self.pull.go(way, area.map_or(own, |(.., area)| *area), now);
        }
        let ground = ground::Here {
            rays: &tools.rays,
            context: game.context(),
        };
        match self.pull.step(|at| mb_coop::loaded(&ground, at), now) {
            pull::Do::Wait => return,
            pull::Do::Idle => {}
            pull::Do::Darken => {
                if let Ok(calls) = &tools.pull {
                    pull::Pull::darken(calls, game.context());
                }
                return;
            }
            pull::Do::Warp(way, area) => {
                game.warp_into(me, Some(area), way.at, None);
                self.scenes.landed();
                tell(&format!("levado à cena que um amigo acionou: {way:?}"));
            }
            pull::Do::Stay => {
                self.scenes.stays();
                tell("a cena de um amigo: o lugar não carregou, e a pessoa ficou onde estava");
            }
        }
        if let Some(which) = self.scenes.fires(&scenes)
            && let Ok(starts) = &tools.starts
        {
            starts.fire(game.context(), me.who, which);
        }
    }

    /// Esconde e devolve quem a sala mandou.
    fn unveil(&mut self, game: &Remake) {
        #[cfg(debug_assertions)]
        if let Some(nests) = game.nests.as_ref().ok().filter(|_| game.is_playing()) {
            nests.list(game.context());
        }
        if let Some(nests) = game.nests.as_ref().ok().filter(|_| game.is_playing()) {
            nests.settle(game.context());
        }
        if self.veils.is_idle() || !game.is_playing() {
            return;
        }
        if let Ok(calls) = &game.veil {
            let foes = game.everyone().into_iter().filter(|b| b.is == Is::Foe);
            let foes: Vec<_> = foes.map(|b| (b.code, b.who)).collect();
            self.veils.step(game.context(), calls, &foes);
        }
    }

    /// Só para as provas: a cada dois segundos, onde a sala diz que cada amigo está e onde o corpo dele está.
    #[cfg(debug_assertions)]
    fn trace(&self, game: &Remake, all: &[Being], room: &mb_coop::Club) {
        static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
        if std::env::var_os("MODBRIDGE_PROVA_TRECHOS").is_none() {
            return;
        }
        let mut last = LAST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if last.is_some_and(|at| at.elapsed().as_secs() < 2) {
            return;
        }
        *last = Some(Instant::now());
        for (id, body) in &self.all {
            let here = all.iter().find(|b| b.code == *id);
            tell(&format!(
                "amigo {id:#x}: a sala diz {:.1?}, a pose {:.1?}, o corpo {:.1?}, área {:?}, preso {}, {}",
                room.whereabouts(*id),
                body.pose.at,
                here.map(|b| game.place(b).0),
                body.area,
                body.is_taken(),
                body.about()
            ));
        }
    }

    /// Onde está cada amigo no jogo dele, e a área, se ele já a disse. O corpo daqui pode ter ficado para trás.
    fn areas(&self, room: &mb_coop::Club) -> Vec<([f32; 3], Option<i32>)> {
        let at = |id: &u32, b: &Body| room.whereabouts(*id).unwrap_or(b.pose.at);
        self.all.iter().map(|(id, b)| (at(id, b), b.area)).collect()
    }

    /// Um quadro.
    fn step(&mut self, game: &Remake, tools: &Tools, room: &mb_coop::Club) {
        // Antes do resto: com o fim de jogo na tela, a partida já não conta como rodando.
        self.fail(game, tools);
        if !game.is_playing() {
            return;
        }
        let (all, c) = (game.everyone(), game.context());
        let Some(me) = all.iter().find(|b| b.is == Is::Player) else {
            return;
        };
        #[cfg(debug_assertions)]
        self.trace(game, &all, room);
        self.grabbed(game, &all, tools, me);
        self.hold(game, &all, tools);
        laps::lap("agarrões");
        self.ride(game, tools, me);
        self.escort(game, tools, &all);
        self.sit(game, tools);
        laps::lap("barcos");
        let mut jobs = Vec::new();
        let others = all.iter().filter(|b| matches!(b.is, Is::Foe | Is::Partner));
        let others: Vec<_> = others.map(|b| b.who).collect();
        let (scene, mine) = (game.in_scene(), game.place(me).0);
        for (code, body) in &mut self.all {
            let at = body.pose.at;
            let gap = (0..3).map(|i| (at[i] - mine[i]).powi(2)).sum::<f32>();
            body.aside = scene && (body.aside || gap < INSIDE_M * INSIDE_M);
            if let Some(b) = all.iter().find(|b| b.code == *code && !body.is_taken()) {
                let job = body.follow(c, tools, me.who, b.who, &others);
                jobs.extend(job.map(|job| limbs::Job { code: *code, ..job }));
            }
        }
        limbs::ask(jobs);
        laps::lap("corpo do amigo");
        let up = self.all.values().filter(|b| !b.is_down());
        let friends: Vec<_> = up.map(|b| b.pose.at).collect();
        let standing = (!self.fallen.down).then_some(me);
        (self.foes).step(game, &all, standing, &friends, &tools.foes(), |b, pose| {
            _ = tools.body.put_who(c, b.who, pose);
        });
        laps::lap("inimigos");
        if let Ok(shells) = &tools.shells {
            shells.step(c, &all, |id| self.foes.follows(id) || theirs());
        }
        // Depois dos arremessos: a cópia é pedida antes de a arma sair da mão.
        if let Ok(arms) = &tools.arms {
            (self.arms).step(game, arms, &all, |id| self.foes.follows(id) || theirs());
        }
        laps::lap("arremessos");
        let opened: Vec<_> = (self.all.values().filter(|b| !b.is_down()))
            .flat_map(|b| b.doors.iter().copied())
            .collect();
        let here = standing.map(|me| game.place(me).0);
        self.things.step(c, &tools.things, here, &opened);
        let up = self.all.values().filter(|b| !b.is_down());
        let scared = up.flat_map(|b| b.scares.iter().map(|id| (*id, b.pose.at)));
        let scared: Vec<_> = scared.collect();
        self.things.scare(c, &tools.things, &scared);
        laps::lap("peças: o fim");
        // Onde cada amigo está no jogo dele: o corpo daqui para quando ele vai longe, e a cena o esperaria à toa.
        let up = self.all.iter().filter(|(_, b)| !b.is_down());
        let own = game.area(me);
        let truly: Vec<_> = up
            .map(|(id, b)| (room.whereabouts(*id).unwrap_or(b.pose.at), b.area))
            .collect();
        let company = here.is_some_and(|here| {
            let mut all = truly.iter();
            all.any(|(at, area)| {
                mb_coop::in_reach(here, *at, area.is_some_and(|a| area::same(own, a)))
            })
        });
        let truly: Vec<_> = truly.into_iter().map(|(at, _)| at).collect();
        roles::friends(&truly);
        finds::together(!self.all.is_empty());
        if let Some(here) = here {
            self.gather(game, tools, &all, me, here);
        }
        if let Ok(calls) = &tools.scenes
            && let Some(what) = self.scenes.step(c, calls, company)
        {
            tell(what);
            notice::say(what);
            self.told_to_wait = true;
        }
        laps::lap("cenas");
        let free = !self.fallen.down && !game.in_scene() && !self.scenes.waits();
        if let Some(what) = self.story.step(c, &tools.story, free) {
            tell(&what);
            notice::say(&what);
        }
        laps::lap("história");
        let rides = self.boats.is_aboard();
        (self.fallen).step(game, &tools.fallen, &tools.moves, me, rides);
        self.share_out(game, tools, &all, me);
        self.climb(game, tools, &all, standing);
    }

    /// O fracasso da missão num jogo recomeça a sala inteira.
    fn fail(&mut self, game: &Remake, tools: &Tools) {
        let Ok(calls) = &tools.failed else { return };
        let (c, now) = (game.context(), Instant::now());
        if let Some(what) = calls.taken(self.boats.is_aboard()) {
            self.ends.began(what, now);
        }
        let told = self.all.iter().filter_map(|(id, b)| Some((*id, b.fails?)));
        let told: Vec<_> = told.collect();
        if let Some(what) = self.ends.step(&told, calls.is_over(c), now)
            && game.is_playing()
        {
            calls.repeat(c, what);
        }
    }

    /// As escadas que um inimigo largou sem o jogo daqui saber.
    fn climb(&mut self, game: &Remake, tools: &Tools, all: &[Being], me: Option<&Being>) {
        let Ok(calls) = &tools.things.ladders else {
            return;
        };
        let now = Instant::now();
        if self.climbed.is_some_and(|at| now - at < CLIMB) {
            return;
        }
        self.climbed = Some(now);
        let c = game.context();
        let ladders = self.things.ladders(c, &tools.things);
        let foes = &self.foes;
        let me = me.map(|me| game.place(me).0);
        self.ladders.step(c, calls, &ladders, me, |id| {
            let b = all.iter().find(|b| b.code == id)?;
            Some((game.place(b).0, foes.follows(id)))
        });
    }

    /// O inimigo de outro jogo que começou a apanhar aqui sem perder vida foi aparado pela pessoa daqui: a luta é dela.
    fn feel(&mut self, game: &Remake, all: &[Being], tools: &Tools) {
        let Ok(grips) = &tools.grips else { return };
        let old = std::mem::take(&mut self.reeling);
        for b in all.iter().filter(|b| self.foes.follows(b.code)) {
            if grips.is_hurt(game.context(), b.who) {
                self.reeling.insert(b.code);
            }
        }
        for new in self.reeling.difference(&old) {
            self.foes.staggers(*new);
        }
    }

    /// Quem agarrou a pessoa daqui é movido pelo jogo daqui até soltar, seja de quem for a luta. Um amigo que o acerta logo antes do agarrão
    /// fica com ele, e parado a copiar o jogo do amigo ele nunca terminava o golpe: a pessoa ficava presa sem poder se mexer (sessão de
    /// 01/01/2027).
    fn grabbed(&mut self, game: &Remake, all: &[Being], tools: &Tools, me: &Being) {
        let Ok(grips) = &tools.grips else { return };
        let (c, now) = (game.context(), Instant::now());
        let mut foes = all.iter().filter(|b| b.is == Is::Foe);
        let new = foes.find(|b| grips.grabs(c, b.who, me.who));
        // Interrompido no meio, o golpe muda de nome, e os dois continuam presos.
        let old = self
            .grip
            .and_then(|(id, _)| all.iter().find(|b| b.code == id));
        let Some(foe) = new.or_else(|| old.filter(|b| grips.holds(c, b.who, me.who))) else {
            self.grip = None;
            return;
        };
        let since = self.grip.filter(|(id, _)| *id == foe.code);
        let since = since.map_or(now, |(_, since)| since);
        self.grip = Some((foe.code, since));
        if !self.foes.leads(foe.code) {
            self.foes.taken(game, foe, &tools.foes());
        }
        let down = self.fallen.down;
        if now - since > if down { DOWN_GRIP } else { LONGEST_GRIP } {
            self.grip = Some((foe.code, now));
            let freed = tools.hurt.wince(c, foe.who, true).is_some();
            tell(&format!(
                "agarrado {}: o inimigo solta ({freed})",
                if down { "e caído" } else { "há tempo demais" }
            ));
        }
    }

    /// Quem está agarrado no jogo dele fica agarrado aqui, pelo mesmo inimigo. O jogo daqui move os dois até o de lá dizer que acabou.
    fn hold(&mut self, game: &Remake, all: &[Being], tools: &Tools) {
        let Ok(grips) = &tools.grips else { return };
        let (c, now) = (game.context(), self.now());
        let (mut holding, mut firm) = (Vec::new(), HashSet::new());
        for (code, body) in &mut self.all {
            let Some(b) = all.iter().find(|b| b.code == *code) else {
                continue;
            };
            let foe = |id: u32| all.iter().find(|b| b.code == id && b.is == Is::Foe);
            let with = body.holding.with().and_then(foe);
            let together = with.is_some_and(|foe| grips.holds(c, foe.who, b.who));
            match body.holding.step(together, now) {
                Hold::Free => {}
                // O golpe do amigo num inimigo vai pelo movimento copiado dos dois. Pedido ao jogo com o corpo dele, a facada nas costas
                // derruba o jogo (visto em 30/12/2026).
                Hold::Try(grab) if grips::is_blow(grab) => {
                    if self.refused.insert(grab.number) {
                        let Grab { number, kind, .. } = grab;
                        tell(&format!(
                            "golpe {number} do amigo em {kind}: pelo movimento"
                        ));
                    }
                }
                Hold::Try(grab) => {
                    let foes = all.iter().filter(|b| b.is == Is::Foe);
                    // Um morto ao lado não agarra ninguém.
                    let foes = foes.filter(|b| game.life(b).is_some_and(|l| l[0] > 0));
                    let foes = foes.map(|b| (b, b.code, grips.kind(c, b.who), game.place(b).0));
                    let other = grab.very(body.pose.at, grips::REACH_M, foes);
                    let done = other.filter(|foe| {
                        self.foes.taken(game, foe, &tools.foes());
                        body.taken(c, tools, b.who);
                        grips.start(c, foe.who, b.who, grab).is_some()
                    });
                    if let Some(foe) = done {
                        body.holding.started(foe.code, now);
                        tell(&format!(
                            "agarrão {} de {} no amigo",
                            grab.number, grab.kind
                        ));
                    } else {
                        body.freed(game.place(b).0);
                        if self.refused.insert(grab.number) {
                            let why = other.map_or("ninguém perto", |_| "o jogo recusou");
                            tell(&format!("agarrão {} de {}: {why}", grab.number, grab.kind));
                        }
                    }
                }
                Hold::Kept(_) => {
                    if let Some(foe) = with {
                        self.foes.taken(game, foe, &tools.foes());
                        body.taken(c, tools, b.who);
                        if let Some(head) = grips.head(c, foe.who).filter(|_| together) {
                            holding.push(head);
                            firm.insert((foe.code, head.addr()));
                        }
                    }
                }
                Hold::LetGo(_) => {
                    if let Some(foe) = with.filter(|_| together) {
                        _ = tools.hurt.wince(c, foe.who, true);
                    }
                    body.freed(game.place(b).0);
                    tell("o amigo se soltou");
                }
            }
        }
        if let Ok(rescue) = &tools.rescue {
            // Um gigante não solta ninguém com um chute, e continua sem deixar chegar perto.
            let loose = rescue.set(&holding);
            firm.retain(|(_, head)| loose.contains(head));
            let firm = firm.iter().map(|(code, _)| *code).collect();
            if let Ok(press) = &tools.press {
                let all = all.iter().map(|b| (b.code, b.who));
                self.eased.step(c, press, &firm, all);
            }
        }
    }

    /// Com um amigo no mesmo barco, os dois jogos têm um barco só.
    fn ride(&mut self, game: &Remake, tools: &Tools, me: &Being) {
        let Ok(calls) = &tools.boats else { return };
        let (c, now) = (game.context(), self.now());
        let others: Vec<_> = self.all.values().filter_map(|b| b.rides).collect();
        let (at, turn) = game.place(me);
        // Um número que quem hospeda não tem, e que dois amigos não têm igual.
        let tie = if self.hosts {
            0
        } else {
            *TIE.get_or_init(draw)
        };
        let (things, all) = (&mut self.things, &tools.things);
        let loaded = || things.boats(c, all);
        self.boats
            .step(c, calls, loaded, (at, -yaw(turn)), tie, &others, now);
        let asks = crate::pad::now().buttons & button::X != 0 || mb_loader::keys::pressed(SWAP_KEY);
        if asks && !std::mem::replace(&mut self.swaps, asks) {
            self.boats.swap(&others);
        }
        self.swaps = asks;
        let mut bodies: Vec<_> = self.all.iter_mut().collect();
        bodies.sort_unstable_by_key(|(code, _)| **code);
        let mut n = 0;
        for (_, body) in bodies {
            let pose = body.pose;
            body.seat = body.rides.and_then(|(r, _)| self.boats.seat(&r, n, &pose));
            n += usize::from(body.seat.is_some());
        }
    }

    /// Quem acompanha a pessoa senta no vagonete quando se senta no jogo de quem hospeda: sem ele no lugar, o jogo não deixa subir.
    fn escort(&mut self, game: &Remake, tools: &Tools, all: &[Being]) {
        let vehicle = self.seated.take();
        let Ok(calls) = &tools.boats else { return };
        let Some(mate) = all.iter().find(|b| b.is == Is::Partner) else {
            return;
        };
        let c = game.context();
        let at = game.place(mate).0;
        let how = vehicle.map_or(boats::Escort::Leave, |v| self.boats.escort(c, calls, v, at));
        // Sentado, ou a caminho, é o jogo que o move. Antes do pedido também: a pose da sala não o deixaria sentar.
        if how != boats::Escort::Leave || self.boats.has_both(calls) {
            self.foes.taken(game, mate, &tools.foes());
        }
        if let (boats::Escort::Bring(to), Some(vehicle)) = (how, vehicle) {
            if to != at {
                let pose = mb_coop::Pose {
                    at: to,
                    ..mb_coop::Pose::default()
                };
                _ = tools.body.put_who(c, mate.who, &pose);
            }
            if let Some(body) = tools.body.body_of(c, mate.who).filter(|_| !game.in_scene()) {
                self.boats.sit(c, calls, vehicle, body);
            }
        }
    }

    /// A peça em que um amigo está não é de mais ninguém.
    fn sit(&mut self, game: &Remake, tools: &Tools) {
        let Ok(calls) = &tools.things.seats else {
            return;
        };
        let up = self.all.values().filter(|b| !b.is_down());
        let friends: Vec<_> = up.flat_map(|b| b.uses.clone()).collect();
        let (things, all) = (&mut self.things, &tools.things);
        let loaded = || things.seats(game.context(), all);
        self.seats.step(game.context(), calls, loaded, friends);
    }

    fn now(&mut self) -> i64 {
        let begun = *self.begun.get_or_insert_with(Instant::now);
        i64::try_from(begun.elapsed().as_millis()).unwrap_or(i64::MAX)
    }

    /// De quem cada inimigo deste jogo vai atrás: a regra da sala (`mb_coop::Aims`), com os pesos de um inimigo comum ou de um chefe, entre
    /// as pessoas que ele percebeu.
    fn choose(
        &mut self,
        game: &Remake,
        tools: &Tools,
        all: &[Being],
        me: &Being,
    ) -> HashMap<u64, u32> {
        let (c, now) = (game.context(), Instant::now());
        let struck = std::mem::take(&mut self.struck);
        let rival = |b: &Being| mb_coop::Rival {
            id: b.code,
            at: game.place(b).0,
            health: game.life(b).map_or(0, |l| l[0]),
            striking: struck.contains(&b.code),
        };
        let up = self.all.iter().filter(|(_, b)| !b.is_down());
        let up = up.filter_map(|(code, f)| Some((all.iter().find(|b| b.code == *code)?, f)));
        let ducks = |f: &Body| f.pose.flags & CROUCHED != 0;
        let mut rivals: Vec<_> = up.map(|(b, f)| (rival(b), ducks(f))).collect();
        if !self.fallen.down {
            rivals.push((rival(me), tools.body.doing(c, me.who).crouched));
        }
        let walker = |(r, crouched): &(mb_coop::Rival, bool)| mb_coop::Walker {
            id: r.id,
            at: r.at,
            crouched: *crouched,
        };
        let people: Vec<_> = rivals.iter().map(walker).collect();
        let rivals: Vec<_> = rivals.into_iter().map(|(r, _)| r).collect();
        let mine = all.iter().filter(|b| b.is == Is::Foe);
        let mine: Vec<_> = mine
            .filter(|b| !self.foes.knows(b.code) && !game.is_animal(b))
            .collect();
        let sensed = |b: &&Being| {
            let (at, turn) = game.place(b);
            let found = game.aware(b) == Some(true);
            senses::Foe {
                id: b.code,
                at,
                yaw: yaw(turn),
                boss: (game.veil.as_ref()).is_ok_and(|v| v.is_boss(c, b.who)),
                found: found.then(|| game.hunted(b, all)).flatten().map(|b| b.code),
                told: game.told(b),
            }
        };
        let foes: Vec<_> = mine.iter().map(sensed).collect();
        let wall = |from, to| tools.rays.hit(c, from, to).is_some();
        self.senses.step(&foes, &people, me.code, wall, now);
        let hunters: Vec<_> = (foes.iter().zip(&mine))
            .map(|(f, b)| mb_coop::Hunter {
                id: f.id.into(),
                at: f.at,
                yaw: f.yaw,
                health: game.life(b).map_or(0, |l| l[0]),
                weights: if f.boss {
                    mb_coop::Weights::BOSS
                } else {
                    mb_coop::Weights::COMMON
                },
            })
            .collect();
        let noticed = |foe: u64, person: u32| {
            let foe = foes.iter().find(|f| u64::from(f.id) == foe)?;
            self.senses.notice(foe, person, now)
        };
        self.aims
            .choose_noticed(&hunters, &rivals, noticed, |_| 0.0, now)
    }

    /// O jogo só manda os inimigos atrás de quem joga aqui: os que escolheram um amigo são mandados atrás dele.
    fn share_out(&mut self, game: &Remake, tools: &Tools, all: &[Being], me: &Being) {
        let aims = self.choose(game, tools, all, me);
        let old = std::mem::take(&mut self.prey);
        for foe in all.iter().filter(|b| b.is == Is::Foe) {
            let before = old.get(&foe.code).copied();
            let friend = aims.get(&foe.code.into()).filter(|id| **id != me.code);
            if let Some(b) = friend.and_then(|f| all.iter().find(|b| b.code == *f)) {
                // Quem estava distraído e viu o amigo ainda não persegue ninguém.
                if !game.redirect(foe, b) && game.life(foe).is_some_and(|l| l[0] > 0) {
                    game.point_out(foe, b);
                }
                if before != Some(b.code) {
                    let hunted = game.hunted(foe, all).map(|b| b.code);
                    tell(&format!(
                        "alvo: o inimigo {} vai atrás do amigo {} (no jogo, até aqui: {hunted:?})",
                        foe.code, b.code
                    ));
                }
                self.prey.insert(foe.code, b.code);
            } else if self.fallen.down {
                // Quem caiu não é mais alvo: a luta segue com os outros.
                game.forget(foe, me);
            } else if let Some(before) = before {
                let hunted = game.hunted(foe, all).map(|b| b.code);
                tell(&format!(
                    "alvo: o inimigo {} larga o amigo {before} (no jogo, até aqui: {hunted:?})",
                    foe.code
                ));
                game.redirect(foe, me);
                // Perdeu o amigo de vista, e não viu quem joga aqui: não sabe de ninguém.
                if !aims.contains_key(&foe.code.into()) {
                    game.forget(foe, me);
                }
            }
        }
    }

    /// A Ashley volta a ser só do jogo daqui.
    fn free_ally(&mut self, game: &Remake, tools: &Tools, who: Option<&Being>) {
        self.ally = None;
        let kept = std::mem::take(&mut self.kept);
        if let (true, Some(b), Ok(calls)) = (kept, who, &tools.ally) {
            calls.give_back(game.context(), b.who);
        }
    }

    /// Fim da sala: o jogo volta a ser só de quem joga aqui.
    fn end(&mut self, game: &Remake, tools: &Tools) {
        let all = game.everyone();
        self.veils.end();
        shells::end();
        self.arms.end();
        self.met.clear();
        roles::friends(&[]);
        finds::together(false);
        rescue::end();
        if let Ok(press) = &tools.press {
            let all = all.iter().map(|b| (b.code, b.who));
            (self.eased).step(game.context(), press, &HashSet::new(), all);
        }
        self.ends = mb_coop::ends::Ends::default();
        self.aims = mb_coop::Aims::default();
        self.senses = senses::Senses::default();
        self.ladders = ladders::Ladders::default();
        self.unveil(game);
        if let Ok(nests) = &game.nests {
            nests.end();
            if game.is_playing() {
                nests.close_all(game.context());
            }
        }
        self.foes.end(game, &all, &tools.foes());
        let ashley = all.iter().find(|b| b.is == Is::Partner);
        self.free_ally(game, tools, ashley);
        self.things.let_go();
        self.things.forget();
        self.story.forget();
        self.scenes.forget();
        self.pull.forget();
        if let Ok(calls) = &tools.boats {
            self.boats.end(game.context(), calls);
        }
        if let Ok(calls) = &tools.things.seats {
            self.seats.end(game.context(), calls);
        }
        if let Some(me) = all.iter().find(|b| b.is == Is::Player) {
            self.fallen.end(game, &tools.fallen, &tools.moves, me);
            for (foe, _) in self.prey.drain() {
                if let Some(foe) = all.iter().find(|b| b.code == foe) {
                    game.redirect(foe, me);
                }
            }
        }
    }
}

/// O golpe em que a pessoa daqui está presa, para os amigos.
fn held(game: &Remake, all: &[Being], tools: &Tools) -> String {
    let me = all.iter().find(|b| b.is == Is::Player);
    let grab = (me.zip(tools.grips.as_ref().ok()))
        .and_then(|(me, grips)| grips.of(game.context(), all, me.who));
    grab.map_or_else(String::new, mb_coop::Grab::text)
}

struct Hands<'a> {
    game: &'a mut Remake,
    tools: &'a Tools,
    friends: &'a mut Friends,
    ground: ground::Here<'a>,
}

impl<'a> Hands<'a> {
    fn new(game: &'a mut Remake, tools: &'a Tools, friends: &'a mut Friends) -> Self {
        let ground = ground::Here {
            rays: &tools.rays,
            context: game.context(),
        };
        Self {
            game,
            tools,
            friends,
            ground,
        }
    }

    /// Um amigo acertou este inimigo. Se ele segurava a pessoa daqui, solta.
    fn wince(&mut self, foe: &Being) {
        let (c, all) = (self.game.context(), self.game.everyone());
        let me = all.iter().find(|b| b.is == Is::Player);
        let frees = (self.tools.grips.as_ref().ok().zip(me))
            .is_some_and(|(grips, me)| grips.grabs(c, foe.who, me.who));
        if self.friends.hurt.may(foe.code, frees, Instant::now()) {
            _ = self.tools.hurt.wince(c, foe.who, frees);
        }
    }

    fn being(&self, id: u32) -> Option<Being> {
        self.game.everyone().into_iter().find(|b| b.code == id)
    }

    /// `order` = é a sala que diz a vida dele, e não um golpe: só ela passa por cima das travas do jogo.
    fn put_health(&mut self, id: u32, health: i32, order: bool) {
        if let Some(b) = self.being(id) {
            self.friends.foes.told(id, health);
            // Emprestado ao jogo daqui, é aqui que ele sente o golpe de um amigo.
            let before = self.game.life(&b).map_or(0, |l| l[0]);
            let hurt = (1..before).contains(&health) && b.is == Is::Foe;
            if hurt && self.friends.foes.leads(id) {
                self.wince(&b);
            }
            if health <= 0 && b.is == Is::Foe {
                // Para cair, ele precisa das próprias ações de volta.
                (self.tools.moves).think(self.game.context(), b.who, true);
            }
            _ = self.game.change(&b, "health", health.into());
            let stands = |game: &Remake| game.life(&b).is_some_and(|l| l[0] > 0);
            if order && health <= 0 && b.is == Is::Foe && stands(self.game) && self.game.mortal(&b)
            {
                _ = self.game.change(&b, "health", 0.0);
                if !stands(self.game) {
                    tell(&format!("0x{id:08x} caiu depois de solta a trava do jogo"));
                }
            }
            // O jogo pode não aceitar (há quem não possa morrer numa cena): a sala pede de novo, e o registro diz quem foi.
            let left = self.game.life(&b).map_or(0, |l| l[0]);
            if order && health <= 0 && left <= 0 && before > 0 && b.is == Is::Foe {
                tell(&format!(
                    "0x{id:08x} caiu por ordem da sala: tinha {before}"
                ));
            }
            if health <= 0 && left > 0 && b.is == Is::Foe && self.friends.foes.stood(id) {
                tell(&format!(
                    "0x{id:08x} não caiu com a ordem da sala: vida {left}"
                ));
            }
        }
    }
}

impl Engine for Hands<'_> {
    fn make(&mut self, make: &Make) -> Result<(), String> {
        let sheet = if make.record.is_empty() {
            body::sheet(&make.look).to_string()
        } else {
            body::sheet_of(&make.record).ok_or("não sei criar esse personagem")?
        };
        let made = self.game.create(&sheet, make.at, make.yaw);
        let made = made.map_err(|(_, why)| why)?;
        tell(&format!("pedido do corpo: {:?}", self.game.took()));
        self.friends.making = Some((made, make.at, make.yaw, Instant::now()));
        if make.record.is_empty() {
            let pose = Pose {
                at: make.at,
                yaw: make.yaw,
                ..Pose::default()
            };
            let mut body = Body::new(pose);
            body.clothes.wants = body::clothes(&make.look);
            self.friends.all.insert(made, body);
        }
        Ok(())
    }

    fn made(&mut self) -> Option<u32> {
        let (id, at, yaw, since) = self.friends.making?;
        // O jogo o faz nascer no centro do mapa.
        self.game.warp(&self.being(id)?, at, Some(yaw));
        self.friends.making = None;
        tell(&format!(
            "criou {id:#010x} em {} ms",
            since.elapsed().as_millis()
        ));
        Some(id)
    }

    fn befriend(&mut self, _: u32) {}

    fn wear(&mut self, look: &str) {
        self.friends.clothes.wants = body::clothes(look);
    }

    fn remove(&mut self, id: u32) {
        let ours = self.friends.all.remove(&id).is_some();
        if let Some(b) = self.being(id).filter(|b| b.is != Is::Player) {
            let c = self.game.context();
            if let Some(body) = self.tools.body.body_of(c, b.who).filter(|_| ours) {
                self.tools.weapon.drop(c, body);
            }
            self.game.dismiss(&b);
        }
    }

    fn guide(&mut self, id: u32, pose: &Pose) {
        if let Some(f) = self.friends.all.get_mut(&id) {
            f.guide(*pose);
        } else {
            self.friends.foes.guide(id, pose);
        }
    }

    fn fetch(&mut self, place: Option<[f32; 3]>) {
        self.game.wanted = place;
    }

    fn place(&mut self, id: u32, at: [f32; 3], yaw: f32) {
        if let Some(b) = self.being(id) {
            self.game.warp(&b, at, Some(yaw));
        }
    }

    /// O tiro do amigo já vem com os movimentos dele; faltam o clarão e o som.
    fn strike(&mut self, id: u32) {
        if let Some(f) = self.friends.all.get_mut(&id) {
            self.friends.senses.shot(id, f.pose.at);
            self.friends.struck.insert(id);
            f.shoot();
        }
    }

    fn throws(&mut self) -> Vec<Throw> {
        shells::throws()
    }

    fn toss(&mut self, by: u32, throw: &Throw) {
        if let Ok(shells) = &self.tools.shells {
            shells.toss(by, throw);
        }
    }

    fn held(&mut self) -> Vec<Held> {
        // Um convidado só conta os que lhe foram emprestados: dos outros, quem sabe é quem hospeda.
        let (foes, hosts) = (&self.friends.foes, self.game.hosts);
        let leads = |id| match hosts {
            true => !foes.follows(id),
            false => foes.leads(id),
        };
        self.friends.arms.held(leads)
    }

    fn arm(&mut self, held: &Held) {
        self.friends.arms.told(held);
    }

    fn blow(&mut self, id: u32, which: &str) {
        if self.friends.all.contains_key(&id) {
            self.strike(id);
        } else if let Ok(which) = which.parse() {
            self.friends.foes.play(id, which);
        }
    }

    fn tempo(&mut self, id: u32, tempo: Tempo) {
        self.friends.foes.tempo(id, tempo);
    }

    fn places(&mut self) -> Vec<String> {
        let calls = self.game.veil.as_ref().ok();
        let [open, _] = calls.and_then(|v| v.places()).unwrap_or_default();
        open
    }

    fn place_of(&self, id: u32) -> Option<String> {
        let (b, calls) = (self.being(id)?, self.game.veil.as_ref().ok()?);
        Some(calls.home(self.game.context(), b.who))
    }

    fn spares(&self, id: u32) -> bool {
        let (Some(b), Ok(calls)) = (self.being(id), &self.game.veil) else {
            return true;
        };
        let c = self.game.context();
        calls.is_boss(c, b.who)
            || calls.is_held(c, b.who)
            || self.friends.veils.acts(id, || self.game.acting(&b))
    }

    fn lap(&self, part: &'static str) {
        laps::lap(part);
    }

    fn sees(&self, id: u32) -> bool {
        let all = self.game.everyone();
        let me = all.iter().find(|b| b.is == Is::Player);
        let (Some(me), Some(b), Ok(calls)) = (me, self.being(id), &self.game.veil) else {
            return true;
        };
        let looks = if crate::camera::in_world() {
            let q = crate::camera::looking();
            Some([q.x, q.y, q.z, q.w])
        } else {
            calls.looking(self.game.context(), me.who)
        };
        let (eye, at) = (self.game.place(me).0, self.game.place(&b).0);
        looks.is_none_or(|looks| veil::in_view(eye, looks, at))
    }

    fn veil(&mut self, id: u32, on: bool) {
        if on {
            tell(&format!("escondido até quem hospeda o ter: {id:#010x}"));
        }
        self.friends.veils.set(id, on);
        if let Some(nests) = self.game.nests.as_ref().ok().filter(|_| !on) {
            nests.admit(id);
        }
        // Quem volta por ordem da sala recebe outra logo a seguir: já tem de estar inteiro.
        self.friends.unveil(self.game);
    }

    fn retire(&mut self, id: u32) -> bool {
        // As peças são lidas aos poucos: até lá, quem está dentro de um armário parece sobrar, e tirado do mundo nunca mais sairia dele.
        let (c, calls) = (self.game.context(), &self.tools.things);
        let things = &mut self.friends.things;
        if things.is_unsure() || things.waiting(c, calls).iter().any(|(who, _)| *who == id) {
            tell(&format!(
                "{id:#010x} pode estar numa peça que o guarda: continua no mundo"
            ));
            return false;
        }
        let nests = self.game.nests.as_ref();
        nests.is_ok_and(|n| self.game.is_playing() && n.retire(self.game.context(), id))
    }

    fn birth(&self, id: u32) -> Option<Nest> {
        let nests = self.game.nests.as_ref().ok()?;
        nests.birth(self.game.context(), id)
    }

    fn stands(&self, id: u32) -> Option<[f32; 3]> {
        let nests = self.game.nests.as_ref().ok()?;
        nests.nest(self.game.context(), id)
    }

    fn rouse(&mut self, id: u32) {
        let (c, calls) = (self.game.context(), &self.tools.things);
        let out = self.friends.things.release(c, calls, id);
        let how = if out {
            "sai aqui também"
        } else {
            "a peça ainda não deixa"
        };
        tell(&format!(
            "{id:#010x}, à espera, já saiu no jogo de um amigo: {how}"
        ));
    }

    fn summon(&mut self, id: u32, birth: Option<&Nest>) -> Result<Summoned, String> {
        let done = (self.game.nests.as_ref())
            .map_err(Clone::clone)
            .and_then(|n| n.summon(self.game.context(), id, birth));
        // O motivo de ainda não dar já foi dito, uma vez ([`nests`]).
        if !matches!(done, Ok(Summoned::Later)) {
            tell(&format!(
                "um amigo fez nascer {id:#010x}: {done:?} {birth:?}"
            ));
        }
        done
    }

    fn blend(&mut self, id: u32, values: &[f32]) {
        // Os de uma pessoa têm outra ordem ([`limbs::Points`]): nunca vão para a tabela dos inimigos.
        if let Some(f) = self.friends.all.get_mut(&id) {
            f.point(values);
            return;
        }
        self.friends.foes.blend(id, values);
    }

    fn lead(&mut self, id: u32, led: Led) {
        self.friends.foes.lead(id, led);
        if led == Led::Back
            && let Some(b) = self.being(id).filter(|b| b.is == Is::Partner)
        {
            self.friends.free_ally(self.game, self.tools, Some(&b));
        }
    }

    fn fights(&self, id: u32) -> Option<bool> {
        Some(self.friends.foes.fights(id))
    }

    fn allies(&mut self) -> Vec<Ally> {
        let Ok(calls) = &self.tools.ally else {
            return Vec::new();
        };
        let all = self.game.everyone();
        let aboard = (self.tools.boats.as_ref().ok())
            .and_then(|boats| self.friends.boats.mate(self.game.context(), boats));
        let one = calls.read(self.game, &all);
        one.map(|a| Ally { aboard, ..a }).into_iter().collect()
    }

    fn order(&mut self, id: u32, order: AllyOrder) {
        let who = self.being(id).filter(|b| b.is == Is::Partner);
        if let (Some(b), Ok(calls)) = (who, &self.tools.ally)
            && !self.game.in_scene()
        {
            let done = calls.order(self.game.context(), b.who, order);
            let how = if done.is_some() {
                "dada"
            } else {
                "sem quem ouça"
            };
            tell(&format!("ordem {}: {how}", order.name()));
        }
    }

    fn lay(&mut self, id: u32, down: bool) {
        let who = self.being(id).filter(|b| b.is == Is::Partner);
        if let (Some(b), Ok(calls)) = (who, &self.tools.ally)
            && !self.game.in_scene()
        {
            let done = calls.lay(self.game.context(), b.who, down).is_some();
            let how = if down { "cai" } else { "se levanta" };
            tell(&format!("a Ashley {how} com a sala: {done}"));
        }
    }

    fn attend(&mut self, id: u32, state: AllyState) {
        if let (Ok(calls), Some(b)) = (&self.tools.ally, self.being(id)) {
            self.friends.kept |= calls.keep(self.game.context(), b.who);
        }
        if self.friends.ally.replace(state) != Some(state) {
            tell(&format!("a Ashley de quem hospeda: {}", state.name()));
        }
    }

    fn board(&mut self, _id: u32, vehicle: u32) {
        self.friends.seated = Some(vehicle);
    }

    fn ask(&mut self, id: u32, what: &str) {
        if let Some(f) = self.friends.all.get_mut(&id) {
            f.ask(what);
        }
    }

    /// O amigo ficou preso num golpe, ou se soltou.
    fn perform(&mut self, id: u32, what: &str) {
        let now = self.friends.now();
        if let Some(f) = self.friends.all.get_mut(&id) {
            f.holding.hear(what, now);
        }
    }

    fn equip(&mut self, id: u32, hand: &str) {
        if let Some(f) = self.friends.all.get_mut(&id) {
            f.equip(hand);
        }
    }

    fn provoke(&mut self, id: u32, by: u32) {
        let down = self.friends.all.get(&by).is_some_and(Body::is_down);
        if let Some((foe, friend)) = self.being(id).zip(self.being(by))
            && !down
        {
            self.game.point_out(&foe, &friend);
        }
    }

    fn fell(&mut self, id: u32) {
        if let Some(f) = self.friends.all.get_mut(&id) {
            f.fall();
        }
    }

    fn hold(&mut self, on: bool) {
        self.friends.fallen.hold(on);
    }

    fn release(&mut self, place: &str) {
        self.friends.fallen.release(place);
    }

    fn home(&self) -> Option<String> {
        self.friends.fallen.home()
    }

    fn resting(&self) -> Option<String> {
        self.friends.fallen.resting()
    }

    fn watch(&mut self, view: Option<View>) {
        fallen::watch(view);
    }

    fn gaze(&mut self) -> Gaze {
        fallen::gaze()
    }

    fn calling(&mut self) -> bool {
        const BOTH: u16 = button::L3 | button::R3;
        crate::pad::now().buttons & BOTH == BOTH || mb_loader::keys::pressed(CALL_KEY)
    }

    fn call_button(&self) -> &'static str {
        "segure os dois analógicos, ou a tecla H"
    }

    fn act(&mut self, id: u32) -> Option<(Act, String)> {
        match story::is_story(id) {
            true => story::act(id),
            false => self.friends.things.act(id),
        }
    }

    fn ground(&self) -> Option<&dyn Ground> {
        Some(&self.ground)
    }

    fn toughen(&mut self, id: u32, life: [i32; 2], own: i32) -> bool {
        let Ok(calls) = &self.tools.terms else {
            return false;
        };
        let Some(b) = self.being(id).filter(|b| b.is == Is::Foe) else {
            return false;
        };
        if !(self.friends.terms).grow(calls, id, own, life[1]) || !self.game.resize(&b, life) {
            return false;
        }
        self.friends.foes.told(id, life[0]);
        true
    }

    fn difficulty(&self) -> Option<String> {
        self.friends.terms.own(self.game.context())
    }

    fn play_at(&mut self, difficulty: Option<&str>) {
        if let Ok(calls) = &self.tools.terms {
            (self.friends.terms).play_at(self.game.context(), calls, difficulty);
        }
    }

    fn set_health(&mut self, id: u32, health: i32) {
        self.put_health(id, health, true);
    }

    fn uncounted(&mut self, id: u32) {
        if let Some(b) = self.being(id) {
            self.game.uncounted(&b);
        }
    }

    fn add_health(&mut self, id: u32, by: i32) {
        let now = self.being(id).and_then(|b| self.game.life(&b));
        let Some([now, _]) = now.filter(|n| n[0] > 0) else {
            return;
        };
        self.put_health(id, now + by, false);
        // Só o golpe de um amigo tira vida por aqui, e só no jogo de quem manda no inimigo.
        let hurt = by < 0 && now + by > 0 && !self.friends.foes.knows(id);
        if hurt {
            let foe = self.being(id).filter(|b| b.is == Is::Foe);
            if let Some(b) = foe {
                self.wince(&b);
            }
        }
    }

    fn marks(&mut self) -> Option<Vec<Mark>> {
        let (c, game) = (self.game.context(), &mut *self.game);
        let (friends, tools) = (&mut *self.friends, self.tools);
        // Outra partida, ou um ponto anterior desta: o que se sabia era da de antes.
        if !game.is_playing() {
            friends.things.forget();
            friends.scenes.forget();
            return None;
        }
        // Contado agora, o que o pedido da cena mudou apagaria o gatilho dela no jogo dos amigos.
        if friends.scenes.waits() {
            return Some(Vec::new());
        }
        let is_ready = !friends.things.is_new() || !game.region().is_empty();
        // As duas andam juntas, um pedaço por quadro; até lá, a sala pergunta de novo.
        let is_ready = is_ready
            && friends.things.begin(c, &tools.things) & friends.story.begin(c, &tools.story);
        is_ready.then(|| {
            let mut all = (friends.things).marks(c, &tools.things, |item| game.name_of(item));
            laps::lap("marcas: peças");
            all.extend(friends.story.marks(c, &tools.story));
            laps::lap("marcas: história");
            all
        })
    }

    fn lines(&mut self) -> Vec<Line> {
        let c = self.game.context();
        match &self.tools.scenes {
            Ok(calls) if self.game.is_playing() => self.friends.scenes.lines(c, calls),
            _ => Vec::new(),
        }
    }

    fn write(&mut self, writes: &[Write]) -> Result<Vec<bool>, String> {
        Ok(self.friends.scenes.write(writes))
    }

    fn apart(&mut self) -> Option<String> {
        self.friends.story.apart()
    }

    fn waits(&self, id: u32) -> bool {
        match story::is_story(id) {
            true => self.friends.story.waits(id),
            false => self.friends.things.waits(id),
        }
    }

    fn switches(&mut self) -> Vec<(u32, bool)> {
        let (c, calls) = (self.game.context(), &self.tools.things);
        let Ok(lifts) = &calls.lifts else {
            return Vec::new();
        };
        let all = self.friends.things.lifts(c, calls).into_iter();
        all.filter_map(|(id, part)| Some((id, lifts.side(c, part)?)))
            .collect()
    }

    fn switch(&mut self, id: u32, on: bool) -> Result<bool, String> {
        let (c, calls) = (self.game.context(), &self.tools.things);
        let Ok(lifts) = &calls.lifts else {
            return Ok(false);
        };
        let all = self.friends.things.lifts(c, calls);
        let Some((_, part)) = all.into_iter().find(|(n, _)| *n == id) else {
            return Ok(false);
        };
        lifts.turn(c, part, on);
        tell(&format!("elevador ou tampa {id}: um amigo o levou a {on}"));
        Ok(true)
    }

    fn raise(&mut self, ids: &[u32]) -> Result<Vec<(u32, bool)>, String> {
        let (c, all) = (self.game.context(), self.game.everyone());
        let me = all.iter().find(|b| b.is == Is::Player);
        let me = me.ok_or("não há partida aberta")?.who;
        let (things, calls) = (&mut self.friends.things, &self.tools.things);
        let done = ids
            .iter()
            .map(|id| {
                let ok = match story::is_story(*id) {
                    true => self.friends.story.raise(c, &self.tools.story, *id),
                    false => things.raise(c, calls, me, *id),
                };
                (*id, ok)
            })
            .collect();
        things.settle(c, calls);
        Ok(done)
    }

    fn saves(&self) -> Option<String> {
        crate::saves::in_use().map(|dir| dir.display().to_string())
    }

    fn say(&mut self, text: &str) {
        tell(text);
        notice::say(text);
    }

    fn note(&mut self, text: &str) {
        tell(text);
    }
}

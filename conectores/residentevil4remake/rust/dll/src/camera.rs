//! A câmera do jogo vira a cabeça de quem joga, em primeira pessoa. Ela é movida logo antes do desenho e devolvida logo depois: a
//! mira, as colisões e tudo o que o jogo calcula continuam com a câmera dele.
//!
//! Com 3D, o mesmo instante é desenhado duas vezes, uma para cada olho: depois do primeiro, as etapas de desenho do quadro rodam
//! de novo, sem as que fariam o tempo andar.

use std::collections::VecDeque;
use std::f32::consts::PI;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::filelog::FileLog;
use mb_re_types::camera::{Camera, Cameras, Lens, Shot as At};
use mb_re_types::db::Db;
use mb_re_types::engine::{Engine, Object};
use mb_re_types::stages::{self, Around, Chain};
use mb_vr::camera::{Blend, Source, with_head};
use mb_vr::coords::EngineAxes;
use mb_vr::hands::{HANDS, WORLD, WorldView};
use mb_vr::head::{EYES, FOLLOWING, SLOT};
use mb_vr::math::{Fov, Pose, Quat, Vec3};
use mb_vr::{Eye, View};
use mb_vr_d3d12::config::StereoMode;
use mb_vr_d3d12::stereo::Shot;
use mb_vr_hands::seat::{self, Seat};
use mb_vr_hands::seized::Seized;
use mb_vr_hands::shown::Shown;
use mb_vr_hands::stroll::Stroll;
use mb_vr_hands::torso::{Height, Level};

use crate::acts;
use crate::bars::Bars;
use crate::coop;
use crate::dummies::{Dummies, Hidden};
use crate::effects::{Before, Effects};
use crate::gaze::{Facing, Gaze};
use crate::hands::Hands;
use crate::hud::Hud;
use crate::hurry::Hurry;
use crate::menus::Menus;
use crate::others::{Near, Others};
use crate::player::{Player, Players};
use crate::signs::{Seen, Signs};
use crate::{pace, pad, scenes};
use crate::{size, vr};

/// Os eixos do motor são os do OpenXR.
pub const AXES: EngineAxes = EngineAxes::OPENXR;
/// Quanto esperar o jogo montar as etapas do quadro. Num computador lento a abertura demora.
const PATIENCE: Duration = Duration::from_secs(180);
/// Quanto desenhar além da visão, em radianos por lado: a imagem chega um pouco atrasada.
const MARGIN: f32 = 0.05;
const WIDEST: f32 = 1.4;

/// O que rodar para o segundo olho. Antes do trecho principal, o desenho anterior tem de acabar, e os efeitos precisam ser
/// abertos e fechados, ou os de água derrubam o jogo.
const FIRST: [&str; 5] = [
    "WaitRendering",
    "BeginUpdatePrimitive",
    "BeginUpdateEffect",
    "EndUpdateEffect",
    "PrerenderGUI",
];
/// O que não pode rodar duas vezes no mesmo quadro: física, tecidos, vídeos.
const ONCE: &[&str] = &[
    "WaitRendering",
    "UpdatePhysicsCharacterController",
    "UpdateTelemetry",
    "UpdateMovie",
    "UpdateSpeedTree",
    "UpdateHansoft",
    "UpdatePuppet",
    "BeginRenderingDynamics",
    "BeginDynamics",
    "EndRenderingDynamics",
    "EndDynamics",
    "EndPhysics",
    "RenderDynamics",
    "RenderLandscape",
    "DevelopRenderer",
    "DrawWidget",
];

struct Game {
    #[cfg(debug_assertions)]
    asker: mb_re_types::ask::Asker,
    engine: Engine,
    cameras: Cameras,
    players: Players,
    effects: Effects,
    /// Sem isto, sobra a caixa lilás.
    dummies: Option<Dummies>,
    others: Option<Others>,
    #[cfg(debug_assertions)]
    near: Option<crate::near::Near>,
    menus: Menus,
    bars: Bars,
    gaze: Gaze,
    hands: Hands,
    hud: Hud,
    signs: Signs,
    /// Sem ela, o tiro com a arma baixa espera a animação.
    hurry: Option<Hurry>,
    /// Sem ela, quem assiste vê o cenário como se estivesse onde caiu.
    stand: Option<coop::stand::Calls>,
    rate: mb_re_types::rate::Rate,
    types: Db,
    again: Chain,
}

static GAME: OnceLock<Game> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(false);
static WALKING: AtomicBool = AtomicBool::new(false);
static HELD: AtomicBool = AtomicBool::new(false);
static UNARMED: AtomicBool = AtomicBool::new(false);
/// Uma câmera precisa durar isto para o mundo voltar para a volta da cabeça: entre telas o jogo passa por ela num piscar.
const SURE: Duration = Duration::from_millis(150);
/// Desenhar os dois olhos.
static BOTH: AtomicBool = AtomicBool::new(false);
static LOOKING: Mutex<Quat> = Mutex::new(Quat::IDENTITY);
static STATE: Mutex<State> = Mutex::new(State::new());
/// As imagens a caminho da tela, da mais velha para a mais nova.
static COMING: Mutex<VecDeque<Made>> = Mutex::new(VecDeque::new());
/// A que está na tela.
static SHOWING: Mutex<Made> = Mutex::new(Made::PLAIN);

static FRAMES: AtomicU64 = AtomicU64::new(0);
static FOLLOWED: AtomicU64 = AtomicU64::new(0);
static SECOND: AtomicU64 = AtomicU64::new(0);

/// A mira do jogo, que num veículo sai de longe dos olhos, cruza com a da pessoa a esta distância.
const CROSSES: f32 = 15.0;

/// O gatilho de mirar, apertado.
const AIMS: u8 = 100;

/// Como uma imagem foi feita.
#[derive(Debug, Clone, Copy)]
struct Made {
    head: Option<Pose>,
    shot: Option<Shot>,
}

impl Made {
    /// Com a câmera do jogo.
    const PLAIN: Self = Self {
        head: None,
        shot: None,
    };
}

/// O corpo acompanha a vista até esta altura, em metros; mais que isto, os pés sairiam do chão.
const BOB: f32 = 0.12;

/// Só a thread do motor usa.
struct State {
    blend: Blend,
    /// O segundo olho está sendo desenhado: a cabeça e a parte dela que entrou no primeiro.
    second: Option<(Pose, Pose)>,
    /// O que devolver depois do desenho.
    moved: Option<Moved>,
    pair: u64,
    /// Os efeitos que a pessoa tinha, enquanto estão desligados.
    effects: Option<Before>,
    hidden: Hidden,
    headless: bool,
    /// As faixas pretas das cenas estão escondidas.
    bare: bool,
    /// Quanto a cabeça estava virada quando a cena começou: ela começa diante da pessoa.
    aside: Option<f32>,
    /// Desde quando há um mundo para mostrar em volta da cabeça.
    world: Option<Instant>,
    /// A pessoa já entrou no mundo com o VR ligado.
    entered: bool,
    facing: Facing,
    /// A frente da pessoa neste quadro.
    front: Quat,
    /// Para onde a arma empunhada aponta.
    gun: Option<Quat>,
    /// Os olhos a partir da junta da cabeça, aprendidos aos poucos.
    in_head: Option<Vec3>,
    /// Onde os olhos do personagem estariam neste quadro sem o recuo do corpo.
    eyes: Option<Vec3>,
    /// Dos pés do personagem aos olhos da pessoa, na última vez em que ela o comandou.
    own_eyes: Option<Vec3>,
    height: Height,
    /// E ela sem os solavancos do chão; e quanto o corpo sobe junto, para a gola não chegar aos olhos.
    level: Level,
    lift: f32,
    /// O limite de quadros da pessoa, enquanto vale o nosso.
    limit: Option<f32>,
    /// O olho que vai ser desenhado, para os avisos.
    seen: Option<Seen>,
    stroll: Stroll,
    /// Alguém agarrou a pessoa.
    grip: Option<Seized>,
    /// Um veículo leva a pessoa.
    seat: Option<Seat>,
    /// O jogo levou a câmera para uma peça; e se os olhos do personagem servem para ela.
    piece: Option<(Shown, bool)>,
    /// O meio dos olhos da pessoa na última imagem em que ela via pelos olhos do personagem.
    last_eyes: Option<Vec3>,
    /// Quem está em cima deles.
    near: Option<Near>,
}

/// Quanto do que se mede vale a cada quadro: a cabeça e o rosto são objetos separados, e um pode estar um quadro atrás do outro.
const LEARN: f32 = 0.02;

struct Moved {
    camera: usize,
    was: At,
    /// Falta o outro olho.
    more: Option<(Pose, Pose)>,
}

impl State {
    const fn new() -> Self {
        Self {
            blend: Blend::new(),
            second: None,
            moved: None,
            pair: 0,
            effects: None,
            hidden: Hidden::new(),
            headless: false,
            bare: false,
            aside: None,
            world: None,
            entered: false,
            facing: Facing::new(),
            front: Quat::IDENTITY,
            gun: None,
            in_head: None,
            eyes: None,
            own_eyes: None,
            height: Height::new(),
            level: Level::new(),
            lift: 0.0,
            limit: None,
            seen: None,
            stroll: Stroll::new(),
            grip: None,
            seat: None,
            piece: None,
            last_eyes: None,
            near: None,
        }
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Acha o motor e entra no quadro. Leva alguns segundos; roda numa thread própria.
pub fn start(log: &FileLog) -> Result<(), String> {
    crate::arms::log(log);
    let log = log.clone();
    let work = move || match find() {
        Ok(line) => {
            log.line(format!("câmera: {line}"));
            if let Ok(file) = std::env::var("MODBRIDGE_ETAPAS") {
                std::thread::spawn(move || cost(&file));
            }
            #[cfg(debug_assertions)]
            {
                std::thread::spawn(listen);
                watch(&log);
            }
        }
        Err(e) => log.line(format!("câmera: desligada: {e}")),
    };
    let thread = std::thread::Builder::new().name("modbridge-camera".into());
    thread.spawn(work).map(drop).map_err(|e| e.to_string())
}

fn find() -> Result<String, String> {
    let begun = Instant::now();
    let mut engine = Engine::find();
    // O jogo desembrulha partes de si ao abrir: no começo pode faltar algo.
    while engine.is_err() && begun.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_secs(1));
        engine = Engine::find();
    }
    let engine = engine?;
    while !stages::names(&engine).iter().any(|n| n == "EndRendering") {
        if begun.elapsed() > PATIENCE {
            return Err("o jogo não montou as etapas do quadro".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let types = engine.types()?;
    if engine.places().morphs.is_none() {
        crate::arms::tell(
            "em VR, o rosto pode ficar parado no olho direito: não achei onde o motor guarda as cópias dele",
        );
    }
    let game = Game {
        #[cfg(debug_assertions)]
        asker: mb_re_types::ask::Asker::new(engine.types()?),
        engine,
        cameras: Cameras::find(engine, &types)?,
        players: Players::find(&types)?,
        effects: Effects::find(&types)?,
        dummies: Dummies::find(&types)
            .map_err(|e| crate::arms::tell(&format!("sem esconder os cubos do jogo: {e}")))
            .ok(),
        others: Others::find(&types)
            .map_err(|e| crate::arms::tell(&format!("sem esconder quem encosta nos olhos: {e}")))
            .ok(),
        #[cfg(debug_assertions)]
        near: crate::near::Near::find(&types)
            .map_err(|e| crate::arms::tell(&format!("sem a lista do que está perto: {e}")))
            .ok(),
        menus: Menus::find(&types)?,
        bars: Bars::find(&types)?,
        gaze: Gaze::find(&types)?,
        hands: Hands::find(&types)?,
        hud: Hud::find(&types)?,
        signs: Signs::find(&types)?,
        hurry: Hurry::find(&types)
            .map_err(|e| crate::arms::tell(&format!("sem a pressa do tiro: {e}")))
            .ok(),
        stand: coop::stand::Calls::find(&types)
            .map_err(|e| crate::arms::tell(&format!("sem a câmera ao lado do amigo: {e}")))
            .ok(),
        rate: mb_re_types::rate::Rate::find(&types)?,
        again: Chain::new(&engine, &FIRST, ["WaitRendering", "EndRendering"], ONCE)?,
        types,
    };
    let lacking = game.hands.lacking.join("; ");
    _ = GAME.set(game);
    // SAFETY: as funções só leem e movem a câmera, o que o motor aceita nestas etapas; a DLL nunca é descarregada.
    unsafe {
        let nothing = || ();
        let end = Around {
            before: nothing,
            after: give_back,
        };
        stages::surround(&engine, "EndRendering", end)?;
        let wait = Around {
            before: nothing,
            after: waited,
        };
        stages::surround(&engine, "WaitRendering", wait)?;
        let begin = Around {
            before: take,
            after: nothing,
        };
        stages::surround(&engine, "BeginRendering", begin)?;
        let pose = Around {
            before: arms,
            after: nothing,
        };
        // Depois da animação e antes de o motor fechar a pose para o desenho.
        stages::surround(&engine, "UpdateJointExpression", pose)?;
        let carried = Around {
            before: carried,
            after: nothing,
        };
        stages::surround(&engine, "LockScene", carried)?;
    }
    let count = stages::names(&engine).len();
    #[cfg(debug_assertions)]
    if let Ok(file) = std::env::var("MODBRIDGE_PERGUNTA") {
        let to = std::path::Path::new(&file).with_file_name("etapas.txt");
        _ = std::fs::write(to, stages::names(&engine).join("\n"));
    }
    let took = begun.elapsed().as_secs_f32();
    let lacking = match lacking.as_str() {
        "" => String::new(),
        what => format!("; {what}"),
    };
    Ok(format!(
        "{count} etapas do quadro, achadas em {took:.1} s{lacking}"
    ))
}

/// A pessoa está no comando do personagem, em primeira pessoa?
pub fn in_world() -> bool {
    WALKING.load(Relaxed)
}

/// Uma peça do cenário prende o corpo dela: os botões são os da peça, sem passar pelas mãos.
pub fn held() -> bool {
    HELD.load(Relaxed)
}

/// A pessoa joga com quem não tem armas: a Ashley.
pub fn unarmed() -> bool {
    UNARMED.load(Relaxed)
}

/// Quantos quadros o jogo já fez, desde que o ModBridge ligou.
pub fn frames() -> u64 {
    FRAMES.load(Relaxed)
}

/// Para onde a câmera do jogo olha: é dela que ele anda.
pub fn looking() -> Quat {
    *lock(&LOOKING)
}

/// Liga e desliga.
pub fn follow(on: bool) {
    ON.store(on, Release);
    if !on {
        FOLLOWING.stop("VR desligado");
    }
}

/// Só para medir: o tempo de cada etapa do quadro, no arquivo, a cada 10 s.
fn cost(file: &str) {
    let Some(game) = GAME.get() else { return };
    // SAFETY: a DLL nunca é descarregada.
    let begun = unsafe { mb_re_types::cost::start(&game.engine) };
    mb_loader::cost::watch(true, mb_vr_d3d12::hooks::COSTS);
    let mut said = format!("{begun:?} etapas medidas\n");
    let mut before = FRAMES.load(Relaxed);
    loop {
        _ = std::fs::write(file, &said);
        for _ in 0..10 {
            let how = std::fs::read_to_string(Path::new(file).with_file_name("mostrar.txt"));
            let how = how.ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
            mb_vr_d3d12::hooks::WINDOW.store(how, Relaxed);
            std::thread::sleep(Duration::from_secs(1));
        }
        let now = FRAMES.load(Relaxed);
        said = mb_re_types::cost::report(now - before);
        mb_loader::cost::frame(mb_vr_d3d12::hooks::COSTS);
        said += &format!(
            "\nna hora de mostrar (somado, das duas imagens):\n{}",
            mb_loader::cost::report(mb_vr_d3d12::hooks::COSTS, now - before)
        );
        said += &format!(
            "\njanela (opções, imagens, troca): {:?}, modo {:?}",
            mb_vr_d3d12::hooks::WINDOW_IS,
            mb_vr_d3d12::hooks::WINDOW
        );
        mb_loader::cost::watch(true, mb_vr_d3d12::hooks::COSTS);
        before = now;
    }
}

/// O modo de 3D pedido. `false` = este jogo não o tem.
pub fn stereo(mode: StereoMode) -> bool {
    BOTH.store(mode == StereoMode::Full, Release);
    mode != StereoMode::Depth
}

/// Os dois olhos são desenhados, um depois do outro?
pub fn both() -> bool {
    BOTH.load(Acquire)
}

/// De que olho é a imagem que o jogo está mostrando. Chamada uma vez por imagem.
pub fn image_shot() -> Option<Shot> {
    #[cfg(debug_assertions)]
    PRESENTED.fetch_add(1, Relaxed);
    let made = lock(&COMING).pop_front().unwrap_or(Made::PLAIN);
    *lock(&SHOWING) = made;
    made.shot
}

/// A cabeça da mesma imagem.
pub fn image_head() -> Option<Pose> {
    lock(&SHOWING).head
}

#[cfg(debug_assertions)]
static PRESENTED: AtomicU64 = AtomicU64::new(0);
/// Quantas imagens ainda não tinham ido à tela depois da espera do motor.
#[cfg(debug_assertions)]
static LATE: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// O motor acabou de esperar o desenho anterior: só podem faltar ir à tela as últimas [`PENDING`]. O que passar disso é de imagens
/// que não foram copiadas para o headset.
fn waited() {
    let mut coming = lock(&COMING);
    #[cfg(debug_assertions)]
    LATE[coming.len().min(4)].fetch_add(1, Relaxed);
    let extra = coming.len().saturating_sub(PENDING);
    coming.drain(..extra);
}

/// Entre um olho e outro, a imagem do primeiro ainda pode não ter ido à tela quando o motor volta da espera.
const PENDING: usize = 1;

/// Para onde o personagem anda atrás de quem deu um passo na sala.
static STROLL: Mutex<Option<Quat>> = Mutex::new(None);

pub fn strolling() -> Option<Quat> {
    *lock(&STROLL)
}

/// Os corpos dos amigos do co-op, com VR ou sem ele.
fn friends(what: fn(Object)) {
    if !coop::limbs::waiting() {
        return;
    }
    let Some(game) = GAME.get() else { return };
    // SAFETY: estamos dentro de uma etapa do motor.
    if let Some(context) = unsafe { game.engine.context() } {
        // SAFETY: o ambiente é o desta thread, e sai no fim da etapa.
        let _inside = unsafe { game.engine.inside(context) };
        what(context);
    }
}

/// Os braços vão até as mãos da pessoa.
fn arms() {
    let _time = pace::ARMS.start();
    friends(coop::limbs::paint);
    if !ON.load(Acquire) || !WALKING.load(Relaxed) {
        return;
    }
    let Some(game) = GAME.get() else { return };
    // SAFETY: estamos dentro de uma etapa do motor.
    let Some(camera) = (unsafe { game.cameras.now() }) else {
        return;
    };
    // SAFETY: o ambiente é o desta thread, e sai no fim da etapa.
    let _inside = unsafe { game.engine.inside(camera.context) };
    let player = game.players.now(camera.context);
    let Some(player) = player.filter(|p| game.players.has_camera(p)) else {
        return;
    };
    let mut state = lock(&STATE);
    let front = state.facing.is_known();
    let front = front.then(|| game.gaze.front(&player, &state.facing, 0.0));
    let Some(front) = front.flatten() else { return };
    let (mut taken, mut under) = (Vec3::ZERO, Vec3::ZERO);
    if let Some((head, feet)) = SLOT.read().zip(game.hands.feet(&player)) {
        let free = !pad::walking() && !game.players.acting(&player);
        // Só para as provas: com o corpo parado, a câmera o vê de fora.
        #[cfg(debug_assertions)]
        let free = free && !crate::carry::asked("fixo.txt");
        let (to, now) = (feet.position, Instant::now());
        let way = (state.stroll).step(head.position, front, to, free, now);
        #[cfg(debug_assertions)]
        if way.is_some() != strolling().is_some() {
            let taken = state.stroll.taken();
            crate::carry::note(format!(
                "atrás da pessoa: {}, já andou {taken:?}",
                way.is_some()
            ));
        }
        *lock(&STROLL) = way.map(|w| Quat::from_yaw((-w.x).atan2(-w.z)));
        taken = front.rotate(state.stroll.taken());
        under = front.rotate(state.stroll.under(head.position));
    }
    under.y = state.lift;
    let known = SLOT.read().zip(state.in_head);
    let seen = known.and_then(|(head, eyes)| game.hands.face(&player, front, (head, eyes), under));
    state.eyes = seen.map(|(eyes, floor)| {
        let now = Instant::now();
        let height = (state.height).step(eyes.y - floor, acts::lowered(), now);
        let y = (state.level).step(floor + height, now);
        // Quem se abaixou de verdade desce sozinho: o corpo fica onde o jogo o pôs.
        state.lift = if acts::lowered() {
            0.0
        } else {
            (y - eyes.y).clamp(-BOB, BOB)
        };
        if !game.players.acting(&player)
            && let Some(to) = known.and_then(|(head, _)| with_head(front, head, &AXES))
        {
            let below = eyes.y + under.y - (y + to.offset.y);
            game.hands.lower_body(&player, below, front);
        }
        Vec3::new(eyes.x, y, eyes.z) - taken
    });
    acts::aimed(game.players.holding(&player));
    if let Some(hurry) = &game.hurry {
        hurry.step(&player, acts::is_waiting() || crate::grenade::is_waiting());
    }
    if let Some(ms) = acts::take_late() {
        let why = game.players.shoots(&player);
        crate::arms::tell(&format!("tiro descartado depois de {ms} ms: {why}"));
    }
    #[cfg(debug_assertions)]
    if let Some(at) = *lock(&pad::PULLED) {
        static LAST: Mutex<String> = Mutex::new(String::new());
        let now = game.players.shoots(&player);
        let mut last = lock(&LAST);
        if at.elapsed() < std::time::Duration::from_millis(700) && *last != now {
            crate::carry::note(format!("há {} ms: {now}", at.elapsed().as_millis()));
            *last = now;
        }
    }
    let start = state.eyes.unwrap_or_else(|| {
        let eyes = game.players.face(&player).and_then(|f| f.eyes);
        start_at(game, &camera, &player, eyes, &game.cameras.read(&camera))
    });
    // O lugar da mão não depende da cabeça: é contado a partir de onde ela partiu.
    let view = WorldView {
        camera: Pose::new(start, front),
        aim: front,
        head: Pose::IDENTITY,
    };
    let acting = game.players.acting(&player);
    state.gun = game.hands.step(&player, &view, acting);
    let head = SLOT.read().filter(|_| !acting && coop::limbs::wanted());
    let shown = head.and_then(|head| game.hands.shown(&player, view.place(head, &AXES)));
    coop::limbs::show(shown);
}

/// As armas guardadas vão para o lugar delas no corpo.
fn carried() {
    let _time = pace::GEAR.start();
    #[cfg(debug_assertions)]
    friends(coop::mirror::measure);
    let walking = WALKING.load(Relaxed);
    let Some(game) = GAME.get().filter(|g| walking || g.hands.has_light()) else {
        return;
    };
    // SAFETY: estamos dentro de uma etapa do motor.
    if let Some(camera) = unsafe { game.cameras.now() } {
        // SAFETY: o ambiente é o desta thread, e sai no fim da etapa.
        let _inside = unsafe { game.engine.inside(camera.context) };
        let player = game.players.now(camera.context);
        if !walking {
            if let Some(player) = &player {
                game.hands.give_light_back(player);
            }
            return;
        }
        game.hands.place_carried(camera.context);
        if let Some((player, view)) = player.zip(WORLD.read()) {
            let aimed = lock(&STATE).gun.filter(|_| acts::is_aimed());
            let way = aimed.unwrap_or(view.camera.rotation);
            game.hands.light(&player, way);
            _ = game.hands.grasped(&player, &view);
        }
    }
}

/// O rosto do segundo olho é o que o primeiro calculou ([`mb_re_types::morphs`]). Aqui o motor já esperou o desenho anterior acabar.
fn share_faces(game: &Game) {
    #[cfg(debug_assertions)]
    if coop::without("rosto") {
        return;
    }
    #[cfg(debug_assertions)]
    let begun = Instant::now();
    let Some(morphs) = &game.engine.places().morphs else {
        return;
    };
    // SAFETY: estamos entre os dois desenhos, na thread do motor, e o executável é o deste processo.
    let _shared = unsafe { morphs.share(mb_loader::memory::module_base()) };
    #[cfg(debug_assertions)]
    {
        let [times, faces, micros, worst] = &FACES;
        let took = begun.elapsed().as_micros() as u64;
        times.fetch_add(1, Relaxed);
        faces.fetch_add(_shared as u64, Relaxed);
        micros.fetch_add(took, Relaxed);
        worst.fetch_max(took, Relaxed);
    }
}

/// Só para os testes: quantas vezes, quantos rostos, quantos microssegundos ao todo e a vez mais demorada, desde a última linha do log.
#[cfg(debug_assertions)]
static FACES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Antes do desenho.
fn take() {
    FRAMES.fetch_add(1, Relaxed);
    if lock(&STATE).second.is_none() {
        pace::begun();
    }
    let _time = pace::CAMERA.start();
    let Some(game) = GAME.get() else { return };
    // SAFETY: estamos dentro de uma etapa do motor.
    let camera = unsafe { game.cameras.now() };
    let nowhere = camera.is_none();
    let made = camera.and_then(|camera| {
        // SAFETY: o ambiente é o desta thread, e sai no fim da etapa.
        let _inside = unsafe { game.engine.inside(camera.context) };
        let mut state = lock(&STATE);
        if state.second.is_some() {
            share_faces(game);
        }
        state.seen = None;
        let made = turn(game, &camera, &mut state);
        let world = made.is_some_and(|m| m.shot.is_some());
        game.rate.step(camera.context, &mut state.limit, world);
        (game.signs).step(&game.hud, &game.types, camera.context, state.seen.as_ref());
        made
    });
    size::world(made.is_some_and(|m| m.shot.is_some()));
    pace::aside(nowhere || lock(&STATE).world.is_none());
    let mut coming = lock(&COMING);
    // Sem ninguém a mostrar no headset, a fila não anda.
    if coming.len() >= 4 {
        coming.pop_front();
    }
    coming.push_back(made.unwrap_or(Made::PLAIN));
}

/// Onde ficam os olhos num corpo que o jogo está movendo. `own` = do pescoço aos olhos, com a pessoa olhando para a frente.
fn over(trunk: Pose, own: Vec3) -> Option<Vec3> {
    let front = Quat::from_yaw(trunk.rotation.heading() + PI);
    let at = trunk.position + front.rotate(own);
    at.x.is_finite().then_some(at)
}

/// Move a câmera para a cabeça, ou para um dos olhos. `None` = a imagem é a do jogo.
fn turn(game: &Game, camera: &Camera, state: &mut State) -> Option<Made> {
    let was = game.cameras.read(camera);
    let player = game.players.now(camera.context);
    #[cfg(debug_assertions)]
    answer(game, camera, player.as_ref());
    #[cfg(debug_assertions)]
    note(game, camera, &was, player.as_ref());
    let on = ON.load(Acquire);
    // Agarrada, ou dando um golpe, ela continua no mundo pelos próprios olhos, mesmo com a câmera do jogo do lado de fora. O jogo leva a
    // câmera embora um segundo antes de dizer que a pessoa foi agarrada.
    let now = Instant::now();
    if state.second.is_none() {
        let at = player.filter(|p| on && state.entered && game.players.at_piece(p));
        state.piece = at.map(|p| {
            let (mut shown, _) = state.piece.take().unwrap_or_default();
            let trunk = game.hands.trunk(&p);
            let eyes = trunk.zip(state.own_eyes).and_then(|(t, own)| over(t, own));
            let serve = trunk.zip(eyes).is_some_and(|(trunk, eyes)| {
                let [x, y, z, w] = was.rotation;
                let [a, b, c] = was.position;
                let camera = Pose::new(Vec3::new(a, b, c), Quat::new(x, y, z, w).normalized());
                // O corpo do jogo olha para +Z; a vista, para −Z.
                shown.step(camera, eyes, trunk.rotation.heading() + PI, now)
            });
            (shown, serve && !game.players.magnified(&p))
        });
    }
    let at_piece = state.piece.is_some_and(|(_, serve)| serve);
    let caught = |p: &Player| at_piece || game.players.gripped(p) || game.players.in_blow(p);
    let outside = player.filter(|p| {
        on && state.entered && !game.players.has_camera(p) && game.players.in_scene(p) && caught(p)
    });
    if state.second.is_none() {
        if let Some(eyes) = state.eyes
            && outside.is_none()
            && let Some(trunk) = player.and_then(|p| game.hands.trunk(&p))
        {
            // Aqui o corpo olha para onde a pessoa olha.
            let turned = Quat::from_yaw(state.front.heading()).conjugate();
            state.own_eyes = Some(turned.rotate(eyes - trunk.position));
        }
        let trunk = outside.and_then(|p| game.hands.trunk(&p));
        let eyes = state.eyes.or_else(|| over(trunk?, state.own_eyes?));
        #[cfg(debug_assertions)]
        if state.grip.is_some() != trunk.is_some() {
            let kind = player.map(|p| game.players.camera_kind(&p));
            crate::carry::note(format!(
                "agarrado, pelos próprios olhos: {} (câmera {kind:?}, olhos {eyes:?})",
                trunk.is_some()
            ));
        }
        state.grip = match (state.grip.take(), trunk, eyes) {
            (Some(grip), Some(_), _) => Some(grip),
            (None, Some(_), Some(eyes)) => Some(Seized::new(eyes, now)),
            _ => None,
        };
    }
    let gripped = state.grip.is_some();
    let mounted = player.is_some_and(|p| game.players.mounted(&p));
    let carried = player.filter(|p| on && !gripped && (mounted || game.players.carried(p)));
    let world = player
        .map(|p| {
            let own = gripped || carried.is_some() || game.players.has_camera(&p);
            (p, own)
        })
        .filter(|(p, own)| match own {
            // Diante de uma peça o jogo para o resto do mundo, e a própria peça ouve os botões.
            true if at_piece => !game.menus.scene_paused(camera.context),
            true => !game.menus.paused(camera.context) && !game.menus.listening(camera.context),
            false => {
                scenes::around()
                    && !game.players.magnified(p)
                    && game.players.in_scene(p)
                    && !game.menus.scene_paused(camera.context)
            }
        });
    #[cfg(debug_assertions)]
    if let Some(p) = player.filter(|_| state.second.is_none()) {
        static LAST: Mutex<String> = Mutex::new(String::new());
        let said = format!(
            "vista: mundo {}, câmera dela {}, tipo {}, parado {}, tela ouvindo {}, cena parada {}, cena perto {}, peça {:?}, arma fixa {mounted}",
            world.is_some(),
            game.players.has_camera(&p),
            game.players.camera_kind(&p),
            game.menus.paused(camera.context),
            game.menus.listening(camera.context),
            game.menus.scene_paused(camera.context),
            scenes::around(),
            state
                .piece
                .map(|(_, eyes)| if eyes { "nos olhos" } else { "outro lugar" }),
        );
        let mut last = lock(&LAST);
        if *last != said {
            crate::carry::note(said.clone());
            *last = said;
        }
    }
    state.world = world.map(|_| state.world.unwrap_or(now));
    let world = world.filter(|_| state.world.is_some_and(|since| now - since >= SURE));
    let playing = world.filter(|(_, own)| *own).map(|(p, _)| p);
    // Num veículo, numa arma fixa ou numa peça os botões são os dela, e os braços, os da animação: a mão no leme e na arma.
    let carried = carried.filter(|_| playing.is_some());
    let theirs = carried.is_some() || at_piece;
    WALKING.store(on && playing.is_some() && !theirs, Relaxed);
    HELD.store(
        on && playing.is_some_and(|p| game.players.jacked(&p)),
        Relaxed,
    );
    UNARMED.store(
        on && playing.is_some_and(|p| game.players.unarmed(&p)),
        Relaxed,
    );
    if !on {
        state.entered = false;
    }
    if carried.is_none() {
        state.seat = None;
    }
    if !on || playing.is_none() || carried.is_some() {
        state.facing.forget();
        (state.in_head, state.eyes, state.height) = (None, None, Height::new());
        (state.level, state.lift) = (Level::new(), 0.0);
        game.hands.rest();
        if let Some(player) = &player {
            game.hands.straighten(player);
            if !on {
                game.hands.let_go(player);
            } else if state.second.is_none() {
                game.hands.caught(player, false);
            }
        }
    }
    if let (true, None, Some(player)) = (gripped, state.second, &player) {
        game.hands.rest();
        game.hands.straighten(player);
        game.hands.caught(player, !at_piece);
    }
    if on && state.effects.is_none() {
        state.effects = game.effects.turn_off(camera.context);
    } else if !on && let Some(before) = state.effects.take() {
        game.effects.give_back(camera.context, &before);
    }
    if let Some(dummies) = &game.dummies {
        dummies.step(camera.context, on, &mut state.hidden);
    }
    #[cfg(debug_assertions)]
    if let Some(near) = &game.near {
        near.step(
            &game.types,
            camera.context,
            WORLD.read().map_or(was.position, |v| {
                let at = v.camera.position;
                [at.x, at.y, at.z]
            }),
            state.hidden.all(),
            state.second.is_some(),
        );
    }
    // Nas cenas e fora do VR, a cabeça volta a aparecer.
    let watching = coop::watching().filter(|_| playing.is_some());
    let mut was = was;
    if let Some(stand) = game.stand.as_ref().filter(|_| state.second.is_none())
        && stand.step(camera.context, watching)
    {
        // É nela que o jogo passa a ter a câmera: é para lá que ela volta depois do desenho.
        was = game.cameras.read(camera);
    }
    let hide = on && playing.is_some() && watching.is_none();
    let mut eyes_at = None;
    if let Some(player) = player.filter(|_| hide || state.headless)
        && let Some(face) = game.players.face(&player)
    {
        game.players.show(&player, &face, !hide);
        state.headless = hide;
        eyes_at = face.eyes;
    }
    if let Some(others) = game.others.as_ref().filter(|_| state.second.is_none()) {
        let eyes = state.last_eyes.take().filter(|_| hide);
        others.step(camera.context, eyes, state.near.get_or_insert_default());
    }
    let scene = on && world.is_some() && playing.is_none();
    if state.second.is_none() {
        let playing = on && playing.is_some();
        game.hud
            .step(&game.types, camera.context, player.as_ref(), playing);
    }
    if scene != state.bare {
        game.bars.show(&game.types, camera.context, !scene);
        state.bare = scene;
    } else if scene {
        // O jogo as mostra de novo a cada cena.
        game.bars.show(&game.types, camera.context, false);
    }
    if !on {
        // Quem caiu no co-op assiste ao amigo, sem VR também.
        let Pose { position, rotation } = watching?;
        let (at, q) = (position, rotation);
        let moved = At {
            position: [at.x, at.y, at.z],
            rotation: [q.x, q.y, q.z, q.w],
            lens: was.lens,
        };
        state.moved = Some(Moved {
            camera: camera.camera.addr(),
            was,
            more: None,
        });
        game.cameras.place(camera, &moved);
        return None;
    }
    // Nos menus a imagem vai para a tela parada, com a câmera do jogo.
    let (head, part) = match state.second {
        Some(same) => same,
        None => {
            let source = world.map_or(Source::Special, |_| Source::Player);
            let head = SLOT.read();
            let part = state.blend.step(Instant::now(), head, source);
            let Some((head, part)) = head.zip(part) else {
                FOLLOWING.stop("outra câmera no comando");
                return None;
            };
            (head, part)
        }
    };
    world?;
    let eyes = EYES.read();
    // Sem 3D, uma imagem só, do meio dos olhos, com a mesma lente e o mesmo tamanho da de um olho.
    let eye = eyes.filter(|_| both()).map(|e| match state.second {
        None => (Eye::Left, e.views[0]),
        Some(_) => (Eye::Right, e.views[1]),
    });
    let mut from = part;
    if let Some((_, view)) = eye {
        // Os olhos são do instante de `EYES`; a distância deles até a cabeça não muda.
        let middle = middle(eyes?.views);
        let aside = middle.inverse() * view.pose;
        from = part * aside;
    }
    // Só o giro da câmera do jogo: a inclinação dela entortaria o horizonte.
    let [x, y, z, w] = was.rotation;
    let mut aim = Quat::from_yaw(Quat::new(x, y, z, w).normalized().heading());
    if let Some(player) = &playing {
        if state.second.is_none() {
            // Na primeira vez a vista se centraliza, e a cabeça passa a estar de frente.
            let first = !std::mem::replace(&mut state.entered, true);
            if first {
                vr::settle();
                state.stroll = Stroll::new();
            }
            let turned = if first { 0.0 } else { part.rotation.heading() };
            let look = state.front.heading() + part.rotation.heading();
            if carried.is_some()
                && let Some(body) = game.hands.feet(player)
            {
                // O corpo do jogo olha para +Z; a vista, para −Z.
                let mut heading = body.rotation.heading() + PI;
                if let Some(seat) = state.seat.as_mut().filter(|_| !mounted) {
                    heading = seat.steady(heading, game.players.aims_aboard(player), now);
                }
                let eyes = start_at(game, camera, player, eyes_at, &was);
                let turn = match state.seat.as_mut() {
                    Some(seat) => {
                        let turned = seat.step(body.position, heading, eyes, now);
                        // O corpo vai atrás da arma fixa, e ela, da mira: seguindo-o, a vista rodaria sem parar.
                        if mounted { 0.0 } else { turned }
                    }
                    None => {
                        let seat = Seat::new(body.position, heading, eyes, now);
                        let look = if first { aim.heading() } else { look };
                        if first {
                            state.front = aim;
                        }
                        state.seat.insert(seat).faces(look)
                    }
                };
                state.front = Quat::from_yaw(turn) * state.front;
            }
            state.front = match state.grip.as_mut() {
                _ if state.seat.is_some() => state.front,
                Some(grip) => {
                    let trunk = game.hands.trunk(player);
                    let turn = trunk.map_or(0.0, |t| {
                        let eyes = state.own_eyes.and_then(|own| over(t, own));
                        let eyes = eyes.unwrap_or_else(|| grip.eyes());
                        // O corpo do jogo olha para +Z; a vista, para −Z.
                        grip.step(eyes, t.rotation.heading() + PI, look, now)
                    });
                    #[cfg(debug_assertions)]
                    if turn != 0.0 {
                        crate::carry::note(format!("agarrado fora da vista: girou {turn:.2}"));
                    }
                    Quat::from_yaw(turn) * state.front
                }
                None => (game.gaze)
                    .front(player, &state.facing, turned)
                    .unwrap_or(aim),
            };
            state.front = Quat::from_yaw(pad::snapped()) * state.front;
        }
        aim = state.front;
        state.aside = None;
    } else if world.is_some() {
        let aside = *state.aside.get_or_insert_with(|| part.rotation.heading());
        aim = Quat::from_yaw(aim.heading() - aside);
    }
    // Em VR, só a direção: a inclinação é a da cabeça da pessoa.
    if let Some(view) = &watching {
        aim = Quat::from_yaw(view.rotation.heading());
    }
    let to = with_head(aim, from, &AXES)?;
    // Numa cena, a pessoa fica no lugar da câmera do jogo.
    let start = match playing {
        Some(_) if let Some(view) = &watching => view.position,
        Some(_) if let Some(grip) = &state.grip => grip.eyes(),
        Some(_) if let Some(seat) = &state.seat => seat.viewpoint(),
        Some(player) => {
            let seen = start_at(game, camera, &player, eyes_at, &was);
            if state.second.is_none()
                && let Some(skull) = game.hands.skull(&player)
            {
                let now = skull.inverse().transform_point(seen);
                let before = state.in_head.unwrap_or(now);
                state.in_head = Some(before.lerp(now, LEARN));
            }
            state.eyes.unwrap_or(seen)
        }
        None => Vec3::new(was.position[0], was.position[1], was.position[2]),
    };
    let place = start + to.offset;
    let q = to.rotation;
    let middle_at = with_head(aim, part, &AXES)?;
    if state.second.is_none() {
        let whole = with_head(aim, part, &AXES)?;
        let view = WorldView {
            camera: Pose::new(start + whole.offset, whole.rotation),
            aim,
            head: part,
        };
        state.last_eyes = Some(view.camera.position);
        WORLD.publish(Some(view));
        if let Some(player) = playing.as_ref().filter(|_| !gripped) {
            // Com a arma erguida, o corpo e a mira do jogo vão para onde ela aponta.
            let look = state.gun.take().filter(|_| game.players.holding(player));
            let mut look = look.unwrap_or(whole.rotation);
            if state.seat.is_some() {
                let [x, y, z] = was.position;
                let eyes = view.camera.position;
                look = pointed(&view, mounted).unwrap_or(look);
                look = seat::converge(Vec3::new(x, y, z), eyes, look, CROSSES);
            }
            game.gaze.look(player, &mut state.facing, aim, look);
            *lock(&LOOKING) = look;
        }
    }
    let lens = eyes.map_or(was.lens, |e| both_lens(Some(e.views)));
    state.seen = playing.filter(|_| watching.is_none()).map(|_| Seen {
        eye: Pose::new(place, q),
        middle: Pose::new(start + middle_at.offset, middle_at.rotation),
        half: lens.half(),
    });
    let moved = At {
        position: [place.x, place.y, place.z],
        rotation: [q.x, q.y, q.z, q.w],
        lens,
    };
    state.moved = Some(Moved {
        camera: camera.camera.addr(),
        was,
        more: (eye.is_some() && state.second.is_none()).then_some((head, part)),
    });
    game.cameras.place(camera, &moved);
    let [side, up] = lens.half();
    FOLLOWING.publish(Some(up * 2.0));
    FOLLOWED.fetch_add(1, Relaxed);
    if state.second.is_none() {
        state.pair += 1;
    }
    let fov = Fov {
        left: -side,
        right: side,
        up,
        down: -up,
    };
    let shot = eyes.map(|e| shot_of(head, fov, e.views, eye.map(|(eye, _)| (state.pair, eye))));
    Some(Made {
        head: Some(head),
        shot,
    })
}

/// Com o gatilho de mirar apertado, ou `always`, para onde a mão da arma aponta.
fn pointed(view: &WorldView, always: bool) -> Option<Quat> {
    let hand = &HANDS.read()?.hands[usize::from(!acts::left_handed())];
    let aims = always || pad::now().left_trigger > AIMS;
    let way = view.place(hand.aim.filter(|_| aims)?, &AXES);
    way.position.is_finite().then_some(way.rotation)
}

/// De onde a cabeça de verdade parte: do meio dos olhos do personagem.
fn start_at(
    game: &Game,
    camera: &Camera,
    player: &Player,
    eyes: Option<[Object; 2]>,
    was: &At,
) -> Vec3 {
    let place = |joint| {
        let [x, y, z] = game.cameras.place_of(camera, joint);
        Vec3::new(x, y, z)
    };
    if let Some([left, right]) = eyes {
        return (place(left) + place(right)) * 0.5;
    }
    let [x, y, z] = was.position;
    let head = game.players.head_joint(player);
    head.map_or(Vec3::new(x, y, z), place)
}

/// Como a imagem foi feita. `half`: o par e o olho; `None` = uma só, para os dois.
fn shot_of(head: Pose, fov: Fov, views: [View; 2], half: Option<(u64, Eye)>) -> Shot {
    let Some((pair, eye)) = half else {
        return Shot::Same {
            views: [View { pose: head, fov }; 2],
        };
    };
    let aside = middle(views).inverse() * views[eye.index()].pose;
    let view = View {
        pose: head * aside,
        fov,
    };
    Shot::Half { pair, eye, view }
}

/// O meio dos olhos.
fn middle([left, right]: [View; 2]) -> Pose {
    Pose::new(
        (left.pose.position + right.pose.position) * 0.5,
        left.pose.rotation,
    )
}

/// Uma lente igual dos lados, que cobre a dos dois olhos: a do motor não pode ser torta.
fn both_lens(views: Option<[View; 2]>) -> Lens {
    let fovs = views.map(|v| v.map(|v| v.fov)).into_iter().flatten();
    let [mut side, mut up] = [0.0f32; 2];
    for fov in fovs {
        side = side.max(-fov.left).max(fov.right);
        up = up.max(-fov.down).max(fov.up);
    }
    Lens::from_half([side, up].map(|half| (half + MARGIN).min(WIDEST)))
}

/// Depois do desenho.
fn give_back() {
    let Some(game) = GAME.get() else { return };
    let moved = lock(&STATE).moved.take();
    let Some(moved) = moved else { return };
    // SAFETY: estamos dentro de uma etapa do motor.
    let camera = unsafe { game.cameras.now() };
    if let Some(camera) = (camera.as_ref()).filter(|c| c.camera.addr() == moved.camera) {
        game.cameras.place(camera, &moved.was);
    }
    if let Some(same) = moved.more {
        lock(&STATE).second = Some(same);
        SECOND.fetch_add(1, Relaxed);
        #[cfg(debug_assertions)]
        let other = try_stages(game);
        #[cfg(debug_assertions)]
        let again = other.as_deref().unwrap_or(&game.again);
        #[cfg(not(debug_assertions))]
        let again = &game.again;
        // SAFETY: acabou de rodar a última etapa da lista, nesta mesma thread.
        unsafe { again.run() };
        lock(&STATE).second = None;
    }
}

/// Só para os testes: outras etapas no segundo olho, sem reabrir o jogo. `segundo-olho.txt`, ao lado do arquivo de `MODBRIDGE_PERGUNTA`:
/// `+Nome` roda antes do trecho principal, `-Nome` deixa de ficar de fora dele. Vazio = as de sempre.
#[cfg(debug_assertions)]
fn try_stages(game: &Game) -> Option<std::sync::Arc<Chain>> {
    static OTHER: Mutex<Option<std::sync::Arc<Chain>>> = Mutex::new(None);
    let file = std::env::var_os("MODBRIDGE_PERGUNTA")?;
    let file = std::path::Path::new(&file).with_file_name("segundo-olho.txt");
    if let Ok(text) = std::fs::read_to_string(&file) {
        _ = std::fs::remove_file(&file);
        let words = |sign| {
            text.split_whitespace()
                .filter_map(move |w| w.strip_prefix(sign))
        };
        let mut first = FIRST.to_vec();
        first.extend(words('+'));
        let runs: Vec<_> = words('-').collect();
        let once = ONCE.iter().copied().filter(|name| !runs.contains(name));
        let once: Vec<_> = once.collect();
        let made = Chain::new(
            &game.engine,
            &first,
            ["WaitRendering", "EndRendering"],
            &once,
        );
        crate::arms::tell(&format!(
            "segundo olho com {text}: {:?}",
            made.as_ref().err()
        ));
        *lock(&OTHER) = made
            .ok()
            .filter(|_| !text.trim().is_empty())
            .map(Into::into);
    }
    lock(&OTHER).clone()
}

#[cfg(debug_assertions)]
static LAST: Mutex<String> = Mutex::new(String::new());

/// Só para os testes: o que se sabe do jogo, uma vez a cada 100 quadros.
#[cfg(debug_assertions)]
fn note(game: &Game, camera: &Camera, was: &At, player: Option<&Player>) {
    let frame = FRAMES.load(Relaxed);
    if frame.is_multiple_of(6)
        && let Ok(file) = std::env::var("MODBRIDGE_PERGUNTA")
    {
        let to = std::path::Path::new(&file).with_file_name("lugares.txt");
        let body = lock(&crate::carry::SEEN).clone();
        let view = WORLD.read().filter(|_| in_world());
        let spot = lock(&crate::laser::SHOWN).map(|p| [p.x, p.y, p.z]);
        crate::carry::answer(
            to,
            format!(
                "{view:?}\n{body}\nponto {spot:?}\n{}\n",
                lock(&crate::laser::MUZZLE)
            ),
        );
    }
    if !frame.is_multiple_of(100) {
        return;
    }
    let player = player.map(|p| {
        let joint = game.players.head_joint(p);
        (
            game.players.has_camera(p),
            game.players.camera_kind(p),
            joint.map(|j| game.cameras.place_of(camera, j)),
            game.players.health(p),
        )
    });
    let effects = game.effects.read(camera.context);
    let fired = lock(&crate::hands::FIRED).clone();
    let hands = lock(&crate::hands::WHERE).clone();
    *lock(&LAST) = format!(
        "{was:?}; efeitos {effects:?}; dele, tipo, cabeça e vida: {player:?}; tiro: {fired}; mãos: {hands}"
    );
}

/// Só para os testes: as perguntas por responder.
#[cfg(debug_assertions)]
static QUESTIONS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Só para os testes: responde no `resposta.txt`, ao lado do arquivo de `MODBRIDGE_PERGUNTA`.
#[cfg(debug_assertions)]
fn answer(game: &Game, camera: &Camera, player: Option<&Player>) {
    let all = std::mem::take(&mut *lock(&QUESTIONS));
    if all.is_empty() {
        return;
    }
    let mut known = std::collections::HashMap::new();
    if let Some(p) = player {
        known.extend(p.objects());
    }
    known.insert("camera".to_string(), camera.camera);
    for (kind, class) in [
        (44, "Float"),
        (63, "Item"),
        (39, "EnemyFatal"),
        (87, "StealthKill"),
    ] {
        let made = game.hud.of_kind(&game.types, camera.context, kind);
        for (i, object) in made.into_iter().enumerate() {
            let class = format!("chainsaw.{class}IconGuiBehavior");
            if let Some(found) = game
                .players
                .part_of(&game.types, camera.context, object, &class)
            {
                known.insert(format!("icone{kind}_{i}"), found);
            }
        }
    }
    let text: String = (all.iter())
        .map(|q| {
            // SAFETY: estamos dentro de uma etapa do motor, e quem pergunta é quem testa.
            let said = unsafe { game.asker.ask_and_keep(camera.context, q, &mut known) };
            format!("{q} = {}\n", said.unwrap_or_else(|e| format!("ERRO {e}")))
        })
        .collect();
    if let Ok(file) = std::env::var("MODBRIDGE_PERGUNTA") {
        crate::carry::answer(
            std::path::Path::new(&file).with_file_name("resposta.txt"),
            text,
        );
    }
}

/// Só para os testes: lê as perguntas.
#[cfg(debug_assertions)]
fn listen() {
    let Ok(file) = std::env::var("MODBRIDGE_PERGUNTA") else {
        return;
    };
    loop {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(text) = std::fs::read_to_string(&file) {
            _ = std::fs::remove_file(&file);
            let all = text.lines().map(str::trim).filter(|l| !l.is_empty());
            lock(&QUESTIONS).extend(all.map(str::to_string));
        }
    }
}

/// Só para os testes: no log, de tempo em tempo.
#[cfg(debug_assertions)]
fn watch(log: &FileLog) {
    loop {
        std::thread::sleep(Duration::from_secs(5));
        let last = lock(&LAST).clone();
        let [frames, followed, second, shown] =
            [&FRAMES, &FOLLOWED, &SECOND, &PRESENTED].map(|c| c.load(Relaxed));
        let late = LATE.each_ref().map(|c| c.load(Relaxed));
        let faces = FACES.each_ref().map(|c| c.swap(0, Relaxed));
        log.line(format!(
            "câmera: {frames} quadros, {followed} com a cabeça, {second} segundos olhos, {shown} na tela, atraso {late:?}, rostos {faces:?}; {last}"
        ));
    }
}

#[cfg(test)]
mod tests {
    use mb_loader::classes::Image;
    use mb_loader::memory::Memory;
    use mb_re_types::db::Db;
    use mb_re_types::find::places;

    use super::*;

    #[test]
    fn without_3d_one_image_serves_both_eyes_with_the_lens_of_an_eye() {
        let fov = Fov {
            left: -0.9,
            right: 0.7,
            up: 0.8,
            down: -0.85,
        };
        let at = |x: f32| View {
            pose: Pose::new(Vec3::new(x, 1.6, 0.0), Quat::IDENTITY),
            fov,
        };
        let views = [at(-0.032), at(0.032)];
        let head = Pose::new(Vec3::new(0.1, 0.2, 0.3), Quat::from_yaw(0.5));
        let one = shot_of(head, fov, views, None);
        assert_eq!(
            one,
            Shot::Same {
                views: [View { pose: head, fov }; 2]
            }
        );
        let places = Eye::BOTH.map(|eye| match shot_of(head, fov, views, Some((7, eye))) {
            Shot::Half {
                pair: 7,
                eye: e,
                view,
            } if e == eye => view.pose.position,
            other => panic!("{other:?}"),
        });
        assert!((places[0].distance(places[1]) - 0.064).abs() < 1e-5);
        assert!(places[0].lerp(places[1], 0.5).distance(head.position) < 1e-5);
        // A lente cobre o lado mais aberto dos dois.
        let [side, up] = both_lens(Some(views)).half();
        assert!((side - 0.95).abs() < 1e-4 && (up - 0.9).abs() < 1e-4);
    }

    struct File(Image);

    impl Memory for File {
        fn read(&self, at: u64, buf: &mut [u8]) -> bool {
            let from = at.wrapping_sub(self.0.base) as usize;
            let to = from.checked_add(buf.len());
            let bytes = to.and_then(|to| self.0.bytes.get(from..to));
            bytes.map(|b| buf.copy_from_slice(b)).is_some()
        }
    }

    /// Tudo o que chamamos existe neste jogo, com estes parâmetros? Lê o arquivo, sem abrir o jogo:
    /// `RE4_EXE=…/re4.exe cargo test -p mb-re4-dll -- --ignored`
    #[test]
    #[ignore = "precisa do executável do jogo"]
    fn every_function_we_call_is_in_the_game() {
        let bytes = std::fs::read(std::env::var("RE4_EXE").unwrap()).unwrap();
        let mut image = Image::from_file(&bytes).unwrap();
        // Só vêm as seções; o cabeçalho diz qual delas é o código.
        image.bytes[..0x400].copy_from_slice(&bytes[..0x400]);
        let file = File(image);
        let found = places(&file.0.bytes).unwrap();
        assert!(found.morphs.is_some(), "as cópias dos rostos");
        let base = file.0.base;
        let types = Db::load(&file, base + found.types, base + found.code).unwrap();
        let whole = |lacks: Vec<String>| lacks.into_iter().next().map_or(Ok(()), Err);
        let all = |types: &Db| {
            [
                Players::find(types).map(drop),
                coop::stand::Calls::find(types).map(drop),
                coop::shells::Calls::find(types).and_then(|s| whole(s.lacks)),
                coop::arms::Calls::find(types).and_then(|a| whole(a.lacks())),
                coop::lairs::Calls::find(types).map(drop),
                coop::lifts::Calls::find(types).map(drop),
                coop::nests::Nests::find(types).map(drop),
                Effects::find(types).map(drop),
                Dummies::find(types).map(drop),
                #[cfg(debug_assertions)]
                crate::near::Near::find(types).map(drop),
                Menus::find(types).map(drop),
                Bars::find(types).map(drop),
                Gaze::find(types).map(drop),
                Hands::find(types).map(drop),
                crate::bag::Bag::find(types).map(drop),
                crate::carry::Carry::find(types).map(drop),
                crate::magazine::Magazine::find(types).map(drop),
                crate::scope::Scoped::find(types).map(drop),
                crate::laser::Laser::find(types).map(drop),
                #[cfg(debug_assertions)]
                crate::shot::find(types),
                crate::offers::Offers::find(types).map(drop),
                crate::blade::check(types),
                Signs::find(types).map(drop),
                Hurry::find(types).map(drop),
                mb_re_types::rate::Rate::find(types).map(drop),
                Hud::find(types).map(drop),
                coop::Club::find(types).map(drop),
                crate::coop::ally::Calls::find(types).map(drop),
                crate::coop::foes::Clock::find(types).map(drop),
                crate::coop::veil::Calls::find(types).map(drop),
                crate::coop::nests::Nests::find(types).map(drop),
            ]
        };
        // A primeira sem endereço esconderia as outras: estas, uma a uma, com quantos parâmetros têm.
        const PARTNER: &str = "chainsaw.PartnerBaseContext";
        const LAYER: &str = "via.motion.TreeLayer";
        let each = [
            (LAYER, "set_Frame", 1),
            (LAYER, "get_Speed", 0),
            (LAYER, "set_Speed", 1),
            (PARTNER, "get_IsKidnapped", 0),
            (PARTNER, "get_IsUseHidingGimmick", 0),
            (PARTNER, "get_IsFollow", 0),
            (PARTNER, "checkPartnerState", 1),
            (PARTNER, "get_IsPermitKidnapped", 0),
            (PARTNER, "set_IsPermitKidnapped", 1),
            (PARTNER, "get_CurrentPositioningType", 0),
            ("chainsaw.PartnerHeadUpdater", "setPositioningType", 1),
        ];
        for (of, name, params) in each {
            let all = types.methods(types.find(of).unwrap());
            let found = all.iter().find(|m| m.name == name);
            assert_eq!(found.map(|m| m.params.len()), Some(params), "{of}.{name}");
        }
        let value = |of: &str, name: &str| {
            let all = types.constants(of).into_iter();
            all.into_iter().find(|(n, _)| n == name).map(|(_, v)| v)
        };
        let places = ["Open", "Close"].map(|n| value("chainsaw.Npc.PositioningType", n));
        assert_eq!(places, [Some(0), Some(1)]);
        assert_eq!(value("chainsaw.Npc.State", "Down"), Some(1));
        // As do motor só ganham endereço com o jogo aberto: ali basta o nome existir.
        let late = |e: &String| e.ends_with("sem código");
        let lacking = Hands::find(&types).map_or(Vec::new(), |h| h.lacking);
        let boats = coop::boats::check(&types);
        let wrong: Vec<_> = (all(&types).into_iter().chain(boats).filter_map(Result::err))
            .chain(lacking)
            .filter(|e| !late(e))
            .collect();
        assert!(wrong.is_empty(), "{wrong:?}");
        // Cada um para no primeiro erro, e uma função do motor sem endereço esconderia todos os seguintes. Com um endereço de mentira, eles vão
        // até o fim, e qualquer erro é de verdade.
        let types = types.assuming_code();
        let lost = coop::lacks(&types);
        assert!(lost.is_empty(), "peças que não sei refazer: {lost:?}");
        let boats = coop::boats::check(&types);
        let lacking = Hands::find(&types).map_or(Vec::new(), |h| h.lacking);
        let wrong = all(&types).into_iter().chain(boats).filter_map(Result::err);
        // Estas duas leem a memória do jogo aberto, e não só o banco.
        let live = ["não sei onde começa", "não é código executável"];
        let from_file = |e: &String| !live.iter().any(|end| e.ends_with(end));
        let wrong: Vec<_> = wrong.chain(lacking).filter(from_file).collect();
        assert!(wrong.is_empty(), "sem esconder nada: {wrong:?}");
    }
}

//! A câmera livre e o andar em relação a ela.
//!
//! O jogo sabe andar para a frente e girar no lugar. Aqui o analógico vira "para a frente" mais um rumo, e o corpo é virado para esse
//! rumo: a animação, a colisão e o chão seguem sendo os do jogo. A câmera da partida roda como sempre, e depois dela pomos a nossa no
//! lugar; nas cenas, menus e câmeras fixas, a da partida não roda, e nada muda.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::filelog::FileLog;
use mb_loader::hooks::InlineHook;
use mb_loader::memory::{Memory, ProcessMemory, module_base};
use mb_loader::pad::Gamepad;
use mb_third_person::camera::{Camera, Setup, Spot};
use mb_third_person::dodge::{Dash, Dodge};
use mb_third_person::look::{Limits, Look, Stick, Taste};
use mb_third_person::parry::{Guard, Parry};
use mb_third_person::quick::{Press, Quick, Stance, Toggle};
use mb_third_person::{Vec3, direction, toward, walk, wrap};

use crate::foes;
use crate::game::{self, Body};
use crate::input::{Before, Buttons};
use crate::legs;
use crate::places::{self, body, camera, function, held, items};
use crate::weapons;

/// As medidas do jogo são milímetros.
const SETUP: Setup = Setup {
    walking: Spot {
        side: 380.0,
        left: 380.0,
        height: 1560.0,
        back: 1550.0,
        fov: 50.0,
    },
    aiming: Spot {
        side: 400.0,
        left: 500.0,
        height: 1550.0,
        back: 750.0,
        fov: 45.0,
    },
    raise: 0.25,
    skin: 150.0,
    floor: 250.0,
};
/// Radianos por segundo que o corpo vira.
const TURN: f32 = 9.0;
/// A folga do analógico de andar.
const DEAD: f32 = 0.25;
/// Sem a câmera da partida por mais que isto, algo aconteceu: um menu, uma porta, uma cena.
const PAUSE: Duration = Duration::from_millis(500);

/// O desvio: pouco mais de um passo, e um intervalo que não deixa emendar um no outro.
const DASH: Dash = Dash {
    distance: 1300.0,
    time: 0.28,
    rest: 0.9,
};

/// O golpe rápido da faca, em relação à animação do jogo, que é a de quem para e saca. A 60 quadros nenhuma parte dela é pulada.
const KNIFE_PACE: f32 = 1.7;

/// Aparar: do aperto da faca até a lâmina passar, e o bastante depois para que apertar sem parar não proteja.
const GUARD: Guard = Guard {
    open: 0.35,
    rest: 0.65,
};

/// Radianos por contagem do mouse.
const MOUSE: f32 = 0.0011;
/// O analógico olhando, e mais fino mirando.
const LOOKING: Stick = Stick {
    speed: [3.2, 1.9],
    dead: 0.15,
    curve: 1.6,
};
const AIMING: Stick = Stick {
    speed: [1.9, 1.2],
    ..LOOKING
};
/// Quanto o braço sobe, em radianos, quando a mira do jogo vai de 0 a 1.
const ARM: f32 = 1.047;
/// Até onde se procura o que está no centro da tela.
const REACH: f32 = 50_000.0;
/// Quanto se anda por segundo com a mira erguida, e a que distância e altura de uma parede.
const AIM_WALK: f32 = 1300.0;
/// O mesmo, recarregando sem mirar.
const RELOAD_WALK: f32 = 1700.0;
const BODY: f32 = 300.0;
const KNEE: f32 = 500.0;
/// O analógico empurrado além disto corre.
const RUN: f32 = 0.9;

fn setup() -> Setup {
    // Nas provas, de longe e de lado, para ver o corpo inteiro.
    #[cfg(debug_assertions)]
    if std::env::var_os("MODBRIDGE_LONGE").is_some() {
        let far = Spot {
            side: 900.0,
            left: 900.0,
            height: 1100.0,
            back: 3000.0,
            fov: 50.0,
        };
        return Setup {
            aiming: far,
            ..SETUP
        };
    }
    SETUP
}

static CAMERA: AtomicUsize = AtomicUsize::new(0);
static LINE: AtomicUsize = AtomicUsize::new(0);
static HIT: AtomicUsize = AtomicUsize::new(0);
static KEYS: AtomicUsize = AtomicUsize::new(0);
static SWAY: AtomicUsize = AtomicUsize::new(0);
static SHOT: AtomicUsize = AtomicUsize::new(0);
static LASER: AtomicUsize = AtomicUsize::new(0);
static RELOAD: AtomicUsize = AtomicUsize::new(0);
/// A recarga foi pedida, e o jogo ainda não perguntou.
static RELOADING: AtomicBool = AtomicBool::new(false);
static HOOKS: Mutex<Vec<InlineHook>> = Mutex::new(Vec::new());
/// O que a pessoa escolheu na tela Jogar.
pub struct Wants {
    pub taste: Taste,
    /// Mira com um toque, em vez de segurar.
    pub tap_to_aim: bool,
}

static WANTS: OnceLock<Wants> = OnceLock::new();

fn taste() -> Taste {
    WANTS.get().map_or(Taste::NORMAL, |w| w.taste)
}

static NOW: Mutex<Now> = Mutex::new(Now {
    camera: None,
    seen: None,
    last: None,
    stick: [0.0; 2],
    pad: None,
    going: None,
    aiming: false,
    buttons: Buttons::new(),
    before: Before::new(),
    quick: Quick::new(),
    aim: Toggle::new(),
    dodge: Dodge::new(),
    parry: Parry::new(),
    hurried: false,
    press: None,
    held: 0,
    left: false,
    target: None,
    gun: None,
});

struct Now {
    camera: Option<Camera>,
    /// A última vez que a câmera da partida rodou.
    seen: Option<Instant>,
    /// Quem a pessoa controla, nessa vez.
    last: Option<Body>,
    /// O analógico de olhar.
    stick: [f32; 2],
    /// Para onde o controle manda andar, e para onde se vai (o teclado também manda).
    pad: Option<walk::Heading>,
    going: Option<walk::Heading>,
    aiming: bool,
    buttons: Buttons,
    before: Before,
    quick: Quick,
    aim: Toggle,
    dodge: Dodge,
    parry: Parry,
    /// A animação está acelerada por nós.
    hurried: bool,
    /// O que as ações rápidas apertam neste quadro.
    press: Option<Press>,
    /// O que deixamos apertado no quadro anterior.
    held: u32,
    /// A câmera está no ombro esquerdo.
    left: bool,
    /// O que está no centro da tela, mirando.
    target: Option<Vec3>,
    /// Para onde a arma aponta por si.
    gun: Option<Vec3>,
}

impl Now {
    /// A arma subiu sem a pessoa mirar: a câmera fica onde está.
    fn quick(&self) -> bool {
        self.press.is_some_and(|p| p.quick)
    }

    /// Recarregando sem mirar: o corpo segue para onde anda.
    fn walking_reload(&self) -> bool {
        self.quick() && self.last.is_some_and(|b| b.stance() == Stance::Reloading)
    }

    /// A partida está andando, com a nossa câmera?
    fn playing(&self) -> bool {
        self.seen
            .is_some_and(|t| t.elapsed() < Duration::from_millis(150))
    }
}

fn now() -> std::sync::MutexGuard<'static, Now> {
    NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn start(log: &FileLog, wants: Wants) -> Result<(), String> {
    let _ = WANTS.set(wants);
    LINE.store(known(function::LINE, "a linha até a parede")?, Release);
    HIT.store(known(function::HIT, "a linha do tiro")?, Release);
    // Tudo é conferido antes de mudar qualquer coisa: ou o conjunto liga, ou nada muda.
    for (place, what) in [
        (items::EQUIP, "pôr a arma na mão"),
        (items::SHOW, "mostrar a arma"),
        (items::MAY_OPEN, "a maleta"),
        (function::RELOAD_REST, "a recarga"),
    ] {
        known(place, what)?;
    }
    let (posed, legs) = legs::hook();
    let (frame, begin) = weapons::hook();
    let all = [
        (function::POSE, posed, legs, "as pernas"),
        (function::FRAME, frame, begin, "o começo do quadro"),
        (
            function::RELOAD,
            reload as *const () as usize,
            &RELOAD,
            "a recarga",
        ),
        (
            function::KEYS,
            keys as *const () as usize,
            &KEYS,
            "os botões",
        ),
        (
            function::SWAY,
            sway as *const () as usize,
            &SWAY,
            "o balanço da mira",
        ),
        (function::SHOT, shot as *const () as usize, &SHOT, "o tiro"),
        (
            function::LASER,
            laser as *const () as usize,
            &LASER,
            "o laser",
        ),
        (
            function::CAMERA,
            camera as *const () as usize,
            &CAMERA,
            "a câmera da partida",
        ),
    ];
    let mut hooks = Vec::new();
    for (place, detour, original, what) in all {
        let at = known(place, what)?;
        // SAFETY: a função conferida acima, com a assinatura do desvio; o original é guardado antes da troca.
        let hook = unsafe { InlineHook::new(at, detour) }.map_err(|e| format!("{what}: {e}"))?;
        original.store(hook.trampoline(), Release);
        hooks.push((hook, what));
    }
    for (hook, what) in &mut hooks {
        // SAFETY: como acima.
        unsafe { hook.install() }.map_err(|e| format!("{what}: {e}"))?;
    }
    HOOKS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .extend(hooks.into_iter().map(|(hook, _)| hook));
    weapons::allow();
    if let Err(reason) = mb_dinput::start() {
        log.line(format!("o mouse segue como no jogo: {reason}"));
    }
    log.line("câmera livre ligada");
    Ok(())
}

/// O endereço da função, se o começo dela for o que conhecemos.
fn known((at, begin): (u64, &[u8]), what: &str) -> Result<usize, String> {
    let at = module_base() + at;
    let same = begin
        .iter()
        .enumerate()
        .all(|(i, b)| ProcessMemory.array::<1>(at + i as u64) == Some([*b]));
    same.then_some(at as usize)
        .ok_or_else(|| format!("{what}: o código do jogo não é o esperado"))
}

/// O controle, antes de o jogo o ver; sem valor, não há controle.
pub fn pad(pad: Option<&mut Gamepad>) {
    let mut now = now();
    now.pad = None;
    now.stick = [0.0; 2];
    let Some(pad) = pad else {
        now.buttons = Buttons::new();
        return;
    };
    // Pela luneta, os botões são os nossos, e quem mira é o jogo.
    let scope = game::scope().is_some();
    let playing = now.playing() && !scope;
    let hands =
        scope || playing && (now.aiming || now.last.is_some_and(|b| b.free() || b.riding()));
    now.buttons.take(pad, hands);
    crate::prompt::step(hands);
    if !playing {
        return;
    }
    let share = |v: [i16; 2]| v.map(|v| f32::from(v) / 32767.0);
    now.stick = share(pad.right);
    let left = share(pad.left);
    let free = now.last.is_some_and(|b| b.free());
    if free || now.aiming {
        // O olhar do jogo volta sozinho para as costas, e a mira dele é a do analógico: os dois brigariam com os nossos.
        pad.right = [0; 2];
        pad.left = [0; 2];
    }
    if free || now.aiming {
        let view = now.camera.map_or(0.0, |c| c.look.yaw);
        now.pad = walk::heading(view, left, DEAD);
        if now.pad.is_some() && !now.aiming {
            pad.left = [0, i16::MAX];
        }
    }
}

/// Nas provas, o que o mouse andou e o que está apertado no teclado.
#[cfg(debug_assertions)]
static PRETEND: Mutex<[i32; 4]> = Mutex::new([0; 4]);

#[cfg(debug_assertions)]
pub fn pretend(done: [i32; 4]) {
    *PRETEND.lock().unwrap_or_else(PoisonError::into_inner) = done;
}

/// Depois que o jogo juntou controle, teclado e mouse em ações.
unsafe extern "C" fn keys() {
    // SAFETY: o original tem esta assinatura.
    unsafe { std::mem::transmute::<usize, unsafe extern "C" fn()>(KEYS.load(Acquire))() };
    #[cfg(debug_assertions)]
    let [x, y, pretended, key] = *PRETEND.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(not(debug_assertions))]
    let [x, y, pretended, key] = [0; 4];
    let [mouse_x, mouse_y] = mb_dinput::take();
    let wheel = mb_dinput::take_wheel();
    let raw = game::held() | pretended as u32;
    #[cfg(debug_assertions)]
    crate::pad::keys(raw);
    let mut now = now();
    now.going = None;
    now.press = None;
    let buttons = now.buttons;
    let mut asked = now.before.read(&buttons, raw, wheel, key as u16);
    let scope = game::scope();
    if now.playing() && now.last.is_some_and(|b| b.riding()) {
        // Os nossos botões, e o resto como no jogo: a mira dele, a do mouse também.
        let mut held = raw | asked.keys;
        for (wanted, bit) in [
            (asked.wish.aim, held::AIM),
            (asked.wish.fire, held::FIRE),
            (asked.run, held::RUN),
        ] {
            if wanted {
                held |= bit;
            }
        }
        foes::guard(false);
        now.aim = Toggle::new();
        now.quick = Quick::new();
        game::hold(held, now.held);
        now.held = held;
        return;
    }
    if scope.is_none() && !now.playing() {
        foes::guard(false);
        crate::pickup::step(false);
        now.aim = Toggle::new();
        now.quick = Quick::new();
        now.held = game::held();
        crate::menus::keys([mouse_x + x, mouse_y + y], taste().mouse);
        return;
    }
    crate::pickup::step(true);
    if let Some((eye, target)) = scope {
        // A nossa câmera espera olhando para o mesmo lugar: ao fechar a luneta, a vista não salta.
        if let (Some(camera), Some((yaw, pitch))) = (&mut now.camera, toward(eye, target)) {
            camera.look = Look { yaw, pitch };
        }
        now.last = game::body();
    } else {
        if let Some(camera) = &mut now.camera {
            let moved = [mouse_x + x, mouse_y + y];
            taste().mouse(&mut camera.look, moved, MOUSE, Limits::default());
        }
        // A mira pelo ponteiro é outro caminho dentro do jogo: aqui só há um, o do nosso olhar.
        game::number(module_base() + places::POINTER_AIM, 0);
        now.left ^= asked.side;
    }
    if let Some(pick) = asked.pick {
        weapons::ask(pick);
    }
    let stance = now.last.map_or(Stance::Busy, |b| b.stance());
    if WANTS.get().is_some_and(|w| w.tap_to_aim) {
        asked.wish.aim = now.aim.step(asked.wish.aim, stance != Stance::Busy);
    }
    let able = stance != Stance::Busy && scope.is_none();
    let guard = (now.parry).step(&GUARD, asked.wish.knife, able, game::frame_time());
    foes::guard(guard);
    // Sem o que recarregar, a arma nem sobe.
    asked.wish.reload &= stance != Stance::Down || game::player().is_some_and(weapons::can_reload);
    let press = now.quick.step(asked.wish, stance, game::frame_time());
    now.press = Some(press);
    if press.reload {
        RELOADING.store(true, Release);
    }
    if stance == Stance::Busy {
        now.held = game::held();
        return;
    }

    if scope.is_some() {
        let ours = held::AIM | held::FIRE | held::RELOAD | held::RUN | held::KNIFE;
        let held = (raw | asked.keys) & !ours
            | if press.aim { held::AIM } else { 0 }
            | if press.fire { held::FIRE } else { 0 };
        game::hold(held, now.held);
        now.held = held;
        return;
    }

    let on = |bit| raw & bit != 0;
    let mut held = raw | asked.keys;
    if let Some(going) = now.pad {
        now.going = Some(going);
        if going.push >= RUN || asked.run {
            held |= held::RUN;
        }
    } else {
        let at = walk::keys(
            on(held::FORWARD),
            on(held::BACK),
            on(held::LEFT),
            on(held::RIGHT),
        );
        let view = now.camera.map_or(0.0, |c| c.look.yaw);
        now.going = walk::heading(view, at, DEAD);
    }
    let aiming = now.aiming;
    let tapped = now.dodge.tapped(asked.run, aiming, game::frame_time());
    if asked.dodge || tapped {
        // Sem direção, para trás.
        let back = now.camera.map_or(0.0, |c| wrap(c.look.yaw + PI));
        let to = now.going.map_or(back, |g| g.yaw);
        now.dodge.ask(to);
    }
    if asked.space {
        // Era a tecla da faca do jogo; a nossa é outra.
        held &= !held::KNIFE;
    }
    held &= !(held::FORWARD
        | held::BACK
        | held::LEFT
        | held::RIGHT
        | held::AIM
        | held::FIRE
        | held::RELOAD
        | held::AROUND);
    let raised = now.aiming || press.aim || press.knife;
    if raised || now.dodge.active() {
        // Mirando, correr era recarregar; e quem dá o passo somos nós: o jogo só sabe ficar parado.
        held &= !held::RUN;
    } else if now.going.is_some() {
        held |= held::FORWARD;
    }
    for (pressed, bit) in [
        (press.aim, held::AIM),
        (press.fire, held::FIRE),
        (press.knife, held::KNIFE),
    ] {
        if pressed {
            held |= bit;
        }
    }
    game::hold(held, now.held);
    now.held = held;
}

/// Se a pessoa pediu a recarga; o jogo só pergunta com a arma erguida.
unsafe extern "C" fn reload() -> bool {
    // SAFETY: o original tem esta assinatura.
    let theirs = unsafe {
        std::mem::transmute::<usize, unsafe extern "C" fn() -> bool>(RELOAD.load(Acquire))()
    };
    RELOADING.swap(false, AcqRel) || theirs
}

unsafe extern "thiscall" fn camera(this: u32) {
    // SAFETY: o original tem esta assinatura, e `this` é a câmera da partida.
    unsafe {
        std::mem::transmute::<usize, unsafe extern "thiscall" fn(u32)>(CAMERA.load(Acquire))(this);
    }
    if let (Some(at), Some(body)) = (game::player(), game::body()) {
        follow(u64::from(this) + camera::OWN_POINT, at, body);
    }
}

/// Põe a nossa câmera no lugar da que o jogo acabou de fazer, em `point`.
fn follow(point: u64, player: u64, body: Body) {
    let mut now = now();
    let dt = game::frame_time();
    let Some(theirs) = game::point(point) else {
        return;
    };
    let eye = [theirs[0], theirs[1], theirs[2]];
    let Some((yaw, _)) = toward(eye, [theirs[3], theirs[4], theirs[5]]) else {
        return;
    };
    let resting = Look { yaw, pitch: -0.12 };
    if body.riding() {
        // De volta em terra, a nossa começa de onde a dele parou.
        let mut camera = now.camera.unwrap_or_else(|| Camera::new(resting));
        camera.cut(resting);
        now.camera = Some(camera);
        now.seen = Some(Instant::now());
        now.last = Some(body);
        now.aiming = false;
        now.target = None;
        now.dodge.stop();
        return;
    }
    let paused = now.seen.is_none_or(|t| t.elapsed() > PAUSE);
    let jumped = now.last.is_none_or(|last| {
        let moved = |i: usize| last.position[i] - body.position[i];
        moved(0).hypot(moved(2)) > 3000.0
    });
    let turned = now
        .last
        .is_some_and(|last| wrap(last.yaw - body.yaw).abs() > 1.5);
    now.seen = Some(Instant::now());
    let mut camera = now.camera.unwrap_or_else(|| Camera::new(resting));
    if jumped || (paused && turned) {
        camera.cut(resting);
    }

    #[cfg(debug_assertions)]
    if let Some(foe) = foes::nearest(body.position) {
        let up = |p: [f32; 3], h| [p[0], p[1] + h, p[2]];
        if let Some((yaw, pitch)) = toward(up(body.position, 1550.0), up(foe, 1350.0)) {
            camera.look = Look { yaw, pitch };
        }
    }
    let aiming = body.aiming() || (body.free() && game::held() & (held::AIM | held::KNIFE) != 0);
    let how = if aiming { AIMING } else { LOOKING };
    taste().stick(&mut camera.look, now.stick, how, dt, Limits::default());
    let walking = now.walking_reload();
    let hurry = now.quick() && body.doing[..2] == [0, 0xB];
    if hurry || now.hurried {
        game::write(player + body::PACE, &[if hurry { KNIFE_PACE } else { 1.0 }]);
    }
    now.hurried = hurry;
    let dash = if body.free() || body.aiming() {
        now.dodge.step(&DASH, dt)
    } else {
        now.dodge.stop();
        None
    };
    let facing = if aiming && !walking {
        camera.look.yaw
    } else if dash.is_some() {
        body.yaw
    } else {
        now.going
            .map_or(body.yaw, |to| walk::turn(body.yaw, to.yaw, TURN * dt))
    };
    if facing != body.yaw {
        game::write(player + body::YAW, &[facing]);
    }
    let speed = if walking { RELOAD_WALK } else { AIM_WALK };
    let position = if let Some(dash) = dash {
        step(player, body.position, dash, facing, dt)
    } else if body.aiming() {
        let going = now.going.map_or([0.0; 2], |to| {
            let far = speed * to.push * dt;
            [to.yaw.sin() * far, to.yaw.cos() * far]
        });
        step(player, body.position, going, facing, dt)
    } else {
        legs::plan([0.0; 2], 0.0, dt);
        body.position
    };
    now.aiming = aiming;
    now.last = Some(Body {
        yaw: facing,
        position,
        ..body
    });
    let setup = setup();
    let (close, left) = (aiming && !now.quick(), now.left);
    let view = camera.place(position, &setup, close, left, dt, wall);
    now.target = aiming.then(|| {
        // O que está entre a câmera e a pessoa não conta: a linha começa ao lado dela.
        let look = direction(camera.look.yaw, camera.look.pitch);
        let ahead = |d: f32| std::array::from_fn(|i| view.eye[i] + look[i] * d);
        let back = SETUP.walking.back + (SETUP.aiming.back - SETUP.walking.back) * camera.aimed();
        hit(ahead(back * view.room), ahead(REACH))
    });
    let [a, b, c] = view.eye;
    let [d, e, f] = view.target;
    game::write(point, &[a, b, c, d, e, f, 0.0, view.fov]);
    // A suavização do jogo atrasaria o olhar.
    let cut = module_base() + places::SMOOTHING_CUT;
    if let Some(bits) = ProcessMemory.u32(cut) {
        ProcessMemory.write(cut, &(bits | 1).to_ne_bytes());
    }
    now.camera = Some(camera);
    drop(now);
    foes::step(position, dt);
}

/// Um passo com a mira erguida, sem atravessar parede; e as pernas dele.
fn step(player: u64, at: Vec3, going: [f32; 2], facing: f32, dt: f32) -> Vec3 {
    let [x, z] = walk::slide(going, |[x, z]| {
        let far = x.hypot(z);
        let reach = (far + BODY) / far;
        let from = [at[0], at[1] + KNEE, at[2]];
        let to = [from[0] + x * reach, from[1], from[2] + z * reach];
        line(from, to, [0, 0x800]).is_none()
    });
    // A direita de quem olha é (-cos, sen).
    let (sin, cos) = facing.sin_cos();
    legs::plan([z * sin - x * cos, x * sin + z * cos], AIM_WALK * dt, dt);
    let position = [at[0] + x, at[1], at[2] + z];
    if position != at {
        game::write(player + body::POSITION, &position);
    }
    position
}

/// Se há a marca de mira neste quadro, e a que distância do centro ficam os traços dela.
pub fn mark() -> Option<f32> {
    // O quadro nunca espera por nós.
    let now = NOW.try_lock().ok()?;
    let gun = now.last.is_some_and(|b| b.doing[1] == 6);
    let raised = now.quick() || now.camera.is_some_and(|c| c.aimed() > 0.6);
    (now.playing() && now.aiming && gun && raised && !now.walking_reload()).then_some(0.009)
}

/// A mira do braço: a do nosso olhar, no lugar do balanço e do analógico do jogo.
unsafe extern "C" fn sway(player: u32, mode: u32, arm: *mut f32, side: *mut f32) {
    // SAFETY: o original tem esta assinatura, e os argumentos são os do jogo.
    unsafe {
        type Sway = unsafe extern "C" fn(u32, u32, *mut f32, *mut f32);
        std::mem::transmute::<usize, Sway>(SWAY.load(Acquire))(player, mode, arm, side);
    }
    let now = now();
    let Some(camera) = now.camera.filter(|_| now.playing() && now.aiming) else {
        return;
    };
    if game::player() != Some(u64::from(player)) {
        return;
    }
    let up = (camera.look.pitch / ARM).clamp(-1.0, 1.0);
    // SAFETY: os dois lugares que o jogo acabou de usar.
    unsafe {
        arm.write(up);
        side.write(0.0);
    }
    for place in places::ARM {
        game::write(module_base() + place, &[up]);
    }
}

unsafe extern "thiscall" fn laser(this: u32, from: *mut f32, to: *mut f32) {
    // SAFETY: o original tem esta assinatura, e os dois pontos são os que ele preenche.
    unsafe {
        type Laser = unsafe extern "thiscall" fn(u32, *mut f32, *mut f32);
        std::mem::transmute::<usize, Laser>(LASER.load(Acquire))(this, from, to);
        let (from, to) = (from.cast::<Vec3>().read(), to.cast::<Vec3>());
        let mut now = now();
        now.gun = unit(from, to.read()).map(|(d, _)| d);
        if let Some(end) = aimed(&now, from, to.read()) {
            to.write(end);
        }
    }
}

unsafe extern "C" fn shot(owner: u32, from: *mut f32, to: *mut f32, a: u32, b: u32, c: u32) {
    // SAFETY: o original tem esta assinatura; os pontos são do jogo, e o fim passado adiante é uma cópia.
    unsafe {
        type Shot = unsafe extern "C" fn(u32, *mut f32, *mut f32, u32, u32, u32);
        let original = std::mem::transmute::<usize, Shot>(SHOT.load(Acquire));
        let mut end = to.cast::<Vec3>().read();
        if game::player() == Some(u64::from(owner)) {
            let now = now();
            if let Some(there) = aimed(&now, from.cast::<Vec3>().read(), end) {
                end = there;
            }
        }
        original(owner, from, end.as_mut_ptr(), a, b, c);
    }
}

/// O fim da linha da arma, levado ao centro da tela. O que ela já se espalhava em volta da arma continua: os chumbos da escopeta.
fn aimed(now: &Now, from: Vec3, to: Vec3) -> Option<Vec3> {
    let target = now.target.filter(|_| now.playing())?;
    let (gun, length) = unit(from, to)?;
    let (want, _) = unit(from, target)?;
    let look = now.camera?.look;
    let ahead = direction(look.yaw, look.pitch);
    // Um alvo ao lado ou atrás da arma: ela não se dobra.
    if (0..3).map(|i| want[i] * ahead[i]).sum::<f32>() < 0.5 {
        return None;
    }
    let own = now.gun.unwrap_or(gun);
    let spread: Vec3 = std::array::from_fn(|i| (gun[i] - own[i]).clamp(-0.2, 0.2));
    Some(std::array::from_fn(|i| {
        from[i] + (want[i] + spread[i]) * length
    }))
}

/// A direção e o tamanho.
fn unit(from: Vec3, to: Vec3) -> Option<(Vec3, f32)> {
    let d: Vec3 = std::array::from_fn(|i| to[i] - from[i]);
    let length = d.iter().map(|v| v * v).sum::<f32>().sqrt();
    (length > 1.0).then(|| (d.map(|v| v / length), length))
}

/// Onde um tiro reto acertaria.
fn hit(from: Vec3, to: Vec3) -> Vec3 {
    type Hit = unsafe extern "C" fn(*mut f32, *mut f32, i32, i32, *mut i32, *mut i32) -> i32;
    let (mut start, mut end, mut who, mut what) = (from, to, 0, 0);
    // SAFETY: função conferida em `start`, chamada na thread do jogo, só com cópias nossas.
    unsafe {
        let hit = std::mem::transmute::<usize, Hit>(HIT.load(Acquire));
        hit(
            start.as_mut_ptr(),
            end.as_mut_ptr(),
            0,
            0,
            &mut who,
            &mut what,
        );
    }
    if end.iter().all(|v| v.is_finite()) {
        end
    } else {
        to
    }
}

/// Onde a linha bate no cenário, como a câmera do jogo o vê.
fn wall(from: Vec3, to: Vec3) -> Option<Vec3> {
    line(from, to, [0x8000, 0])
}

/// Onde a linha bate no cenário. `kinds` diz para quem: a câmera ou um corpo.
fn line(from: Vec3, to: Vec3, kinds: [u32; 2]) -> Option<Vec3> {
    type Line =
        unsafe extern "thiscall" fn(u32, *const f32, *mut f32, *mut f32, i32, u32, u32) -> i32;
    let world = (module_base() + places::WORLD) as u32;
    let (mut end, mut hit) = (to, [0.0f32; 3]);
    // SAFETY: função conferida em `start`, chamada na thread do jogo; ela pode mexer no fim da linha, que é uma cópia nossa.
    let found = unsafe {
        let line = std::mem::transmute::<usize, Line>(LINE.load(Acquire));
        line(
            world,
            from.as_ptr(),
            end.as_mut_ptr(),
            hit.as_mut_ptr(),
            0,
            kinds[0],
            kinds[1],
        )
    };
    (found & 0xFF != 0 && hit.iter().all(|v| v.is_finite())).then_some(hit)
}

/// A partida está nas mãos da pessoa.
#[cfg(debug_assertions)]
pub fn playing() -> bool {
    now().playing()
}

/// Para o registro das provas.
#[cfg(debug_assertions)]
pub fn told() -> String {
    let now = now();
    let look = now.camera.map(|c| c.look);
    format!(
        "nossa {look:.2?} indo {:.2?} mirando {} {:?}",
        now.going, now.aiming, now.dodge
    )
}

//! Os controles do headset como o controle do jogo. O jogo lê um controle de Xbox pelo Windows (XInput): a resposta é a do controle
//! de verdade, se houver, junto com a do headset. A vibração do jogo vai para as mãos.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::filelog::FileLog;
use mb_loader::mouse;
use mb_loader::pad::{Game, hook};

use mb_vr::hands::{HANDS, RUMBLE, WORLD};
use mb_vr::head::SLOT;

use crate::acts;
use crate::camera;
use crate::carry::{self, Holding};
use crate::offers::ESCAPE;
use crate::scope;
use crate::torch;
use mb_vr::math::Vec3;
use mb_vr_d3d12::beam::BEAM;
use mb_vr_hands::pad::{Gamepad, Keys, Mapper, Mash, Raise, Requests, Snap, button, merge};
use mb_vr_hands::pointer::Pointer;
use mb_vr_hands::ready::Lift;
use mb_vr_hands::walk::Walk;

/// Os dois analógicos juntos não fazem nada neste jogo: com amigos, segurar é o pedido de voltar para o lado de quem hospeda.
const KEYS: Keys = Keys {
    both_sticks: button::L3 | button::R3,
    menu_and_stick: 0,
    uses: [0; 2],
    stick_picks: 0,
};

/// O gatilho esquerdo apertado de verdade.
const KNIFE: u8 = 100;

/// O analógico direito fora do meio.
const TURN: u16 = 5000;
const COAST: Duration = Duration::from_millis(250);
static TURNED: Mutex<Option<Instant>> = Mutex::new(None);

static REQUESTS: Requests = Requests::new();
static MINE: Mutex<Mine> = Mutex::new(Mine {
    mapper: Mapper::new(KEYS),
    walk: Walk::new(),
    snap: Snap::new(KEYS),
    raise: Raise::new(),
    lift: Lift::new(),
    pointer: Pointer::new(),
    last: Gamepad {
        buttons: 0,
        left_trigger: 0,
        right_trigger: 0,
        left: [0; 2],
        right: [0; 2],
    },
});
struct Mine {
    mapper: Mapper,
    walk: Walk,
    snap: Snap,
    raise: Raise,
    lift: Lift,
    pointer: Pointer,
    last: Gamepad,
}

pub fn start(log: &FileLog) {
    log.line(match hook::whole("xinput1_4.dll", &Headset) {
        Ok(()) => "controles do headset: prontos".to_string(),
        Err(e) => format!("controles do headset: {e}"),
    });
    match mouse::install() {
        Ok(()) => BEAM.want(true),
        Err(e) => log.line(format!("sem o laser nos menus: {e}")),
    }
}

/// Graus por toque do analógico; 0 = giro suave. E os toques que ainda não viraram giro.
static TURN_STEP: AtomicU32 = AtomicU32::new(0);
static STEPS: AtomicI32 = AtomicI32::new(0);

pub fn set_turn_step(degrees: f32) {
    TURN_STEP.store(degrees.to_bits(), Relaxed);
}

/// Quanto girar agora, em radianos: positivo = para a esquerda, como os rumos.
pub fn snapped() -> f32 {
    let steps = STEPS.swap(0, Relaxed) as f32;
    -steps * f32::from_bits(TURN_STEP.load(Relaxed)).to_radians()
}

/// Menos que isto no analógico não é andar. E o quanto empurrar para o personagem ir atrás de quem deu um passo na sala.
const WALKS: u16 = 6000;
const STROLLS: i16 = 20000;
static WALKED: AtomicBool = AtomicBool::new(false);

/// A pessoa anda pelo analógico?
pub fn walking() -> bool {
    WALKED.load(Relaxed)
}

/// Um toque que o jogo não perde.
const TAP: Duration = Duration::from_millis(120);
static TAPS: Mutex<Vec<(u16, Instant)>> = Mutex::new(Vec::new());

/// Aperta estes botões por um instante, a partir da próxima leitura do jogo.
pub fn press(buttons: u16) {
    let mut taps = TAPS.lock().unwrap_or_else(PoisonError::into_inner);
    taps.push((buttons, Instant::now() + TAP));
}

static STAB: Mutex<Option<(Instant, Instant)>> = Mutex::new(None);

/// Agarrada, a pessoa crava a faca: toques no botão do golpe, enquanto isto for chamado.
pub fn stab() {
    let mut stab = STAB.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    let since = stab.map_or(now, |(since, _)| since);
    *stab = Some((since, now + TAP));
}

/// O botão da cravada: `None` = ninguém crava.
fn stabs() -> Option<bool> {
    let mut stab = STAB.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    *stab = stab.filter(|(_, until)| now < *until);
    stab.map(|(since, _)| ((now - since).as_millis() / TAP.as_millis()).is_multiple_of(2))
}

static ESCAPES: Mutex<Mash> = Mutex::new(Mash::new());

/// Uma sacudida de quem está agarrado.
pub fn mash() {
    let mut mash = ESCAPES.lock().unwrap_or_else(PoisonError::into_inner);
    mash.shake(Instant::now());
}

/// Os que ainda estão apertados.
fn pressed() -> u16 {
    let mut taps = TAPS.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    taps.retain(|(_, until)| now < *until);
    let mash = ESCAPES.lock().unwrap_or_else(PoisonError::into_inner);
    let escape = if mash.pressed(now) { ESCAPE } else { 0 };
    taps.iter().fold(escape, |all, (b, _)| all | b)
}

/// O que o jogo leu do controle por último, o de verdade junto com o do headset.
pub fn now() -> Gamepad {
    MINE.lock().unwrap_or_else(PoisonError::into_inner).last
}

/// A pessoa está girando pelo analógico? A câmera do jogo ainda anda um pouco depois que ele volta ao meio.
pub fn turning() -> bool {
    let last = TURNED.lock().unwrap_or_else(PoisonError::into_inner);
    last.is_some_and(|at| at.elapsed() < COAST)
}

/// O headset está na cabeça, com os controles? Nas provas, o arquivo vale como um.
fn present() -> bool {
    #[cfg(debug_assertions)]
    if mb_loader::pad::script::on() {
        return true;
    }
    HANDS.read().is_some()
}

struct Headset;

impl Game for Headset {
    fn pad(&self, real: Option<Gamepad>) -> Option<Gamepad> {
        if !present() {
            return None;
        }
        let real = real.unwrap_or_default();
        #[cfg(debug_assertions)]
        let real = merge(real, mb_loader::pad::script::pad());
        Some(joined(real))
    }

    fn worn(&self) -> bool {
        present()
    }

    fn shake(&self, [low, high]: [f32; 2]) {
        // O motor grave é o tranco: nas duas mãos. O agudo é o da arma.
        RUMBLE.set([low, low.max(high)]);
    }
}

/// O controle de verdade, ou zerado, com o do headset.
fn joined(real: Gamepad) -> Gamepad {
    let mut mine = MINE.lock().unwrap_or_else(PoisonError::into_inner);
    let vr = match HANDS.read() {
        Some(input) => {
            let head = SLOT.read();
            mine.mapper.left_handed = acts::left_handed();
            // No mundo os laterais são das mãos. Nos menus, nos veículos e nas peças que prendem o corpo, são os botões de cima, e tudo chega
            // ao jogo como no controle.
            let free = camera::in_world() && !camera::held();
            mine.mapper.playing = free;
            let mut pad = mine.mapper.step(Instant::now(), head, &input, &REQUESTS);
            if let Some(view) = WORLD.read().filter(|_| free) {
                // Em frente é para onde a pessoa olha, e quem olha para cima e para baixo é a cabeça.
                let look = view.camera.rotation;
                pad.left = (mine.walk).step(&camera::AXES, camera::looking(), look, pad.left);
                let moves = pad.left.iter().any(|v| v.unsigned_abs() > WALKS);
                WALKED.store(moves, Relaxed);
                if let Some(way) = camera::strolling().filter(|_| !moves) {
                    let mut walk = Walk::new();
                    pad.left = walk.step(&camera::AXES, camera::looking(), way, [0, STROLLS]);
                }
                scope::stick(pad.right[1]);
                pad.right[1] = 0;
                if f32::from_bits(TURN_STEP.load(Relaxed)) > 0.0 {
                    STEPS.fetch_add(mine.snap.step(&mut pad), Relaxed);
                }
                // Fechar a mão da granada a prepara; o gatilho da outra é a faca.
                let gun = &input.hands[usize::from(!acts::left_handed())];
                let mut squeeze = gun.squeeze.clamp(0.0, 1.0);
                // Quem ergue a arma é o braço. Sempre em mira, o jogo anda devagar e esconde os avisos de pegar.
                if carry::holding() == Holding::Gun {
                    let run = pad.buttons & button::L3 != 0;
                    let up = gun.aim.zip(head).is_some_and(|(gun, head)| {
                        let below = head.position.y - gun.position.y;
                        let down = -gun.rotation.rotate(Vec3::FORWARD).y;
                        mine.lift.step(below, down, run, moves)
                    });
                    #[cfg(debug_assertions)]
                    let up = up || carry::written("mira.txt").contains("sempre");
                    squeeze = f32::from(u8::from(up));
                }
                // De mãos vazias, o jogo sacaria a arma sozinho.
                let armed =
                    matches!(carry::holding(), Holding::Gun | Holding::Grenade) && !carry::busy();
                // A Ashley não tem arma: fechar qualquer das mãos ergue a lanterna dela, e o gatilho a usa.
                let unarmed = camera::unarmed();
                let squeeze = if unarmed {
                    let [left, right] = input.hands.each_ref().map(|h| h.squeeze);
                    left.max(right).clamp(0.0, 1.0)
                } else if armed {
                    squeeze
                } else {
                    0.0
                };
                // O gatilho da mão que segura a lanterna só a liga e desliga.
                let gun_side = usize::from(!acts::left_handed());
                if torch::mutes(gun_side) {
                    pad.right_trigger = 0;
                }
                if torch::mutes(1 - gun_side) {
                    pad.left_trigger = 0;
                }
                if pad.left_trigger > KNIFE {
                    pad.buttons |= button::LB;
                }
                pad.left_trigger = (squeeze * 255.0) as u8;
                if carry::drawing() {
                    pad.left_trigger = u8::MAX;
                }
                #[cfg(debug_assertions)]
                pulled(pad.right_trigger > KNIFE, squeeze);
                if carry::holding() == Holding::Gun {
                    let up = acts::is_aimed();
                    if let Some(waited) = mine.raise.step(Instant::now(), &mut pad, up) {
                        acts::late(waited);
                    }
                }
                let waits = carry::holding() == Holding::Gun && mine.raise.waits();
                acts::wait(waits);
                // De mão vazia, o gatilho faria o jogo sacar a faca e golpear; com ela na mão, ele vira a lâmina, e quem golpeia é o
                // movimento. E não atrapalha a arma que está voltando.
                let bare = matches!(carry::holding(), Holding::Nothing | Holding::Knife);
                if !unarmed && (bare || carry::returning()) {
                    pad.right_trigger = 0;
                }
                acts::apply(&mut pad);
            }
            point(&mut mine.pointer, &mut pad);
            pad
        }
        None => {
            mine.mapper = Mapper::new(KEYS);
            Gamepad::default()
        }
    };
    let mut pad = merge(real, vr);
    pad.buttons |= pressed();
    if let Some(down) = stabs() {
        (pad.left_trigger, pad.right_trigger) = (0, if down { u8::MAX } else { 0 });
    }
    if pad.right[0].unsigned_abs() > TURN {
        *TURNED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
    }
    mine.last = pad;
    pad
}

/// Nos menus, a mão aponta para a tela e o gatilho escolhe: para o jogo, é o mouse.
fn point(pointer: &mut Pointer, pad: &mut Gamepad) {
    let window = hook::window();
    let seen = BEAM.read().filter(|_| !camera::in_world() && window != 0);
    let sticks = [pad.left, pad.right].concat();
    let busy = pad.buttons != 0 || sticks.iter().any(|v| v.unsigned_abs() > WALKS);
    let shows = pointer.step(Instant::now(), seen.map(|p| (p.at, p.pulled)), busy);
    if shows.rules {
        (pad.left_trigger, pad.right_trigger) = (0, 0);
        mouse::show(window, shows.at, shows.down);
    } else {
        mouse::hide(window);
    }
    #[cfg(debug_assertions)]
    {
        static WAS: Mutex<(bool, bool)> = Mutex::new((false, false));
        let mut was = WAS.lock().unwrap_or_else(PoisonError::into_inner);
        let now = (shows.rules, shows.down);
        if std::mem::replace(&mut *was, now) != now {
            carry::note(format!("laser [vale, aperta]: {now:?} em {seen:?}"));
        }
    }
}

/// Só para as provas: quando a pessoa puxou o gatilho.
#[cfg(debug_assertions)]
pub static PULLED: Mutex<Option<Instant>> = Mutex::new(None);

#[cfg(debug_assertions)]
fn pulled(now: bool, squeeze: f32) {
    static WAS: AtomicBool = AtomicBool::new(false);
    if now && !WAS.swap(now, Relaxed) {
        *PULLED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        carry::note(format!(
            "gatilho: pedido para erguer {squeeze:.0}, erguida {}, na mão {:?}",
            acts::is_aimed(),
            carry::holding()
        ));
    }
    WAS.store(now, Relaxed);
}

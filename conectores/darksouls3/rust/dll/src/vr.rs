//! O VR: a câmera livre do próprio jogo (`fallen.rs`) fica nos olhos do personagem e segue a cabeça da pessoa. O jogo desenha uma imagem
//! por quadro, com uma lente que cobre os dois olhos; o outro olho sai da profundidade (`mb_vr_d3d12::one_eye`).
//!
//! A câmera de sempre continua andando por baixo: o analógico direito vira a pessoa, e andar segue para onde ela aponta.
//! Numa cena do jogo e no carregamento, a câmera é a dele, e a imagem aparece numa tela.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory, f32_at};
use mb_vr::camera::MAX_OFFSET;
use mb_vr::head::{FOLLOWING, SLOT};
use mb_vr::math::{Fov, Pose, Quat, Vec3};
use mb_vr_d3d12::config::{HoldWeapon, Hud, Palm, StereoMode};
use mb_vr_d3d12::one_eye::{Images, Made, OneEye, Switch};
use mb_vr_d3d12::stereo::Shot;
use mb_vr_d3d12::{Log, Options};

use crate::scene::{self, flipped};
use crate::{arms, asks, carry, fallen, head, hud, objects, screen, steady, world};

/// Da junta da cabeça, na base do crânio, aos olhos.
const EYES: Vec3 = Vec3::new(0.0, 0.13, -0.15);
/// A cabeça em pé, para quando não achamos a junta.
const STANDING: Vec3 = Vec3::new(0.0, 1.5, 0.0);
/// Em quantos segundos a vista alcança a cabeça do personagem: o balanço dos passos cansa, e rolar ou cair ainda se sentem.
const SOFT: f32 = 0.15;
/// Quantos quadros do jogo podem estar a caminho da tela.
const ON_THE_WAY: usize = 4;

static EYE: OneEye = OneEye::centred();
static ON: AtomicBool = AtomicBool::new(false);
/// Neste quadro, a vista está nos olhos do personagem.
static IN_EYES: AtomicBool = AtomicBool::new(false);

pub fn in_the_eyes() -> bool {
    IN_EYES.load(Acquire)
}

/// O giro do corpo, do jogo para os nossos eixos: a frente do jogo é +Z e a nossa é -Z.
pub fn heading(yaw: f32) -> Quat {
    Quat::from_yaw(std::f32::consts::PI - yaw)
}

/// Os olhos da pessoa no corpo do personagem, no último quadro.
#[derive(Clone, Copy, Debug)]
pub struct Eyes {
    /// O meio do espaço do headset, a partir dos pés, e o giro dele no mundo.
    from: Vec3,
    turn: Quat,
    /// A cabeça como o headset a vê, e onde ela ficou no jogo.
    head: Vec3,
    shown: Vec3,
}

impl Eyes {
    /// Uma direção do headset, a partir de um corpo virado para `body`.
    pub fn way(&self, way: Vec3, body: Quat) -> Vec3 {
        (body.conjugate() * self.turn).rotate(way)
    }

    /// Uma pose do headset, a partir dos pés de um corpo virado para `body`: fica diante da vista como está diante dos olhos.
    pub fn place(&self, pose: Pose, body: Quat) -> Pose {
        let back = body.conjugate();
        let at = self.from + self.turn.rotate(pose.position - self.head + self.shown);
        Pose::new(
            back.rotate(at),
            (back * self.turn * pose.rotation).normalized(),
        )
    }
}

static EYES_AT: Mutex<Option<Eyes>> = Mutex::new(None);

/// `None` = a vista não está nos olhos do personagem.
pub fn eyes() -> Option<Eyes> {
    (*lock(&EYES_AT)).filter(|_| in_the_eyes())
}

/// A cabeça não sai de perto do corpo.
fn kept_near(moved: Vec3) -> Vec3 {
    let far_away = moved.length();
    if far_away > MAX_OFFSET {
        moved * (MAX_OFFSET / far_away)
    } else {
        moved
    }
}

/// O giro, só para os lados, de quem olha para `to`.
fn level(to: Vec3) -> Quat {
    Quat::from_yaw((-to.x).atan2(-to.z))
}

/// Onde a cabeça está em relação ao corpo, sem o balanço dos passos.
static NECK: Mutex<Option<(Vec3, Instant)>> = Mutex::new(None);

/// Por quanto tempo, desde que um golpe começa, o corpo é virado para a vista: depois o golpe já tem direção.
const AIMED: Duration = Duration::from_millis(200);
/// Mais devagar que isto, em metros por segundo, a pessoa está parada.
const STILL: f32 = 0.3;

/// Para onde o corpo deve ficar. O jogo o deixa virado para onde andou por último, e em VR a pessoa luta com o que está vendo: o golpe sai
/// para lá, e quem defende parado defende daquele lado. Andando, quem vira o corpo é o jogo.
struct Aim {
    strike: i32,
    since: Option<Instant>,
    last: Option<([f32; 3], Instant)>,
}

static AIM: Mutex<Aim> = Mutex::new(Aim {
    strike: -1,
    since: None,
    last: None,
});

impl Aim {
    /// O corpo deve olhar para a vista neste quadro?
    fn turns(&mut self, doing: i32, guards: bool, at: [f32; 3], now: Instant) -> bool {
        if doing != self.strike {
            self.strike = doing;
            self.since = world::is_strike(doing).then_some(now);
        }
        let last = self.last.replace((at, now));
        let still = last.is_some_and(|(from, then)| {
            let passed = now.saturating_duration_since(then).as_secs_f32();
            (from[0] - at[0]).hypot(from[2] - at[2]) <= STILL * passed
        });
        let begins = (self.since).is_some_and(|s| now.saturating_duration_since(s) < AIMED);
        begins || guards && still && !world::is_strike(doing)
    }
}

/// O giro do corpo, em radianos do jogo, para a frente de uma câmera dele; olhando quase reto para cima ou para baixo, nenhum.
fn toward(ahead: [f32; 4]) -> Option<f32> {
    let [x, _, z, _] = ahead;
    (x.hypot(z) > 0.2).then(|| world::facing([0.0; 3], [x, 0.0, z]))
}

/// O que a câmera deve ter: a lente, e quanto ao lado do meio da cabeça.
static WISH: Mutex<Option<(Fov, f32)>> = Mutex::new(None);
/// As últimas câmeras que pusemos no jogo, e de que cabeça cada uma é.
static MADE: Mutex<VecDeque<([u8; 64], Made)>> = Mutex::new(VecDeque::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Uma câmera como o jogo a guarda: direita, cima, frente e lugar; e a lente.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub axes: [u8; 64],
    pub lens: [u8; 16],
}

/// A cabeça `to`, alcançada aos poucos. Depois de uma pausa, vai direto.
fn softened(last: Option<(Vec3, Instant)>, to: Vec3, now: Instant) -> Vec3 {
    let Some((from, at)) = last else { return to };
    let passed = now.saturating_duration_since(at).as_secs_f32();
    if passed > 0.5 {
        return to;
    }
    from + (to - from) * (1.0 - (-passed / SOFT).exp())
}

/// Para que lado do chão uma câmera do jogo aponta, pelo lado direito dela. A frente não serve: em lugar apertado o jogo a põe olhando reto
/// para baixo, e aí ela não aponta para lado nenhum.
fn ahead_of([x, _, z]: [f32; 3]) -> [f32; 3] {
    [-z, 0.0, x]
}

/// A câmera nos olhos de quem está em `feet`, com a cabeça em `neck` (nos nossos eixos, a partir dos pés) e a vista do jogo virada para `ahead`. `near` e `far` são os do jogo.
fn placed(
    feet: [f32; 3],
    neck: Vec3,
    ahead: [f32; 3],
    made: Made,
    [near, far]: [f32; 2],
) -> Option<([[f32; 4]; 4], [f32; 4])> {
    let to = flipped(ahead);
    if !to.is_finite() || to.x.hypot(to.z) < 1e-3 {
        return None;
    }
    let turn = level(to);
    let moved = kept_near(made.head.position);
    let looks = turn * made.head.rotation;
    let base = flipped(feet) + neck + turn.rotate(EYES);
    let at = base + turn.rotate(moved) + looks.rotate(Vec3::RIGHT) * made.aside;
    let row = |v: Vec3, w: f32| [v.x, v.y, -v.z, w];
    let axes = [
        row(looks.rotate(Vec3::RIGHT), 0.0),
        row(looks.rotate(Vec3::UP), 0.0),
        row(looks.rotate(Vec3::FORWARD), 0.0),
        row(at, 1.0),
    ];
    let lens = made.lens;
    let wide = lens.right.tan() / lens.up.tan();
    let sane = at.is_finite() && wide.is_finite() && wide > 0.0;
    sane.then_some((axes, [lens.up * 2.0, wide, near, far]))
}

/// Para quem testa: a vista de fora do corpo, a tantos metros, tantos graus em volta dele e a esta altura. Zero metros = nos olhos.
#[cfg(debug_assertions)]
pub static OUTSIDE: Mutex<[f32; 3]> = Mutex::new([0.0; 3]);

#[cfg(debug_assertions)]
fn from_outside(body: &world::Being) -> Option<[[f32; 4]; 4]> {
    let [far, around, tall] = *lock(&OUTSIDE);
    if far <= 0.0 {
        return None;
    }
    let looks = heading(body.yaw) * Quat::from_yaw(around.to_radians());
    let at =
        flipped(body.position) + Vec3::new(0.0, tall, 0.0) + looks.rotate(Vec3::FORWARD) * -far;
    let row = |v: Vec3, w: f32| [v.x, v.y, -v.z, w];
    let way = |v: Vec3| row(looks.rotate(v), 0.0);
    Some([
        way(Vec3::RIGHT),
        way(Vec3::UP),
        way(Vec3::FORWARD),
        row(at, 1.0),
    ])
}

fn bytes<const N: usize>(numbers: &[f32]) -> [u8; N] {
    let mut all = [0; N];
    for (to, v) in all.as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
        *to = v.to_le_bytes();
    }
    all
}

/// A câmera deste quadro, na linha de execução do jogo. `usual` = a câmera de sempre dele. `None` = vale a dele.
pub fn camera(m: &ProcessMemory, usual: u64) -> Option<Camera> {
    if !ON.load(Acquire) {
        head::hide(m, None);
        steady::hold(m, None);
        IN_EYES.store(false, Release);
        return None;
    }
    let found = (|| {
        let (lens, aside) = (*lock(&WISH))?;
        let head = SLOT.read()?;
        let me = m.ptr(objects::get(objects::WORLD)? + world::WORLD_PLAYER)?;
        if screen::is_shown_by_the_game() {
            return None;
        }
        let body = world::being(m, me)?;
        let neck = head::place(m, me).unwrap_or(STANDING);
        let neck = heading(body.yaw).rotate(neck);
        head::hide(m, Some(me));
        let now = Instant::now();
        let neck = {
            let mut last = lock(&NECK);
            let neck = softened(*last, neck, now);
            *last = Some((neck, now));
            neck
        };
        let block = m.block(usual, scene::CAMERA_SIZE)?;
        let at = |i: usize| f32_at(&block, i);
        let side = scene::CAMERA_AXES;
        let ahead = ahead_of([at(side)?, at(side + 4)?, at(side + 8)?]);
        let planes = [at(scene::CAMERA_LENS + 8)?, at(scene::CAMERA_LENS + 12)?];
        let made = Made { head, aside, lens };
        let (axes, lens) = placed(body.position, neck, ahead, made, planes)?;
        #[cfg(debug_assertions)]
        let axes = from_outside(&body).unwrap_or(axes);
        let turn = level(flipped(ahead));
        *lock(&EYES_AT) = Some(Eyes {
            from: neck + turn.rotate(EYES),
            turn,
            head: head.position,
            shown: kept_near(head.position),
        });
        let guards = body.asks.is_some_and(asks::guards);
        if lock(&AIM).turns(body.doing, guards, body.position, now)
            && body.held.is_none()
            && body.health[0] > 0
            && let Some(yaw) = toward(axes[2])
        {
            let (at, what) = world::face(&body, yaw);
            m.write(at, &what);
        }
        let camera = Camera {
            axes: bytes(axes.as_flattened()),
            lens: bytes(&lens),
        };
        let mut all = lock(&MADE);
        all.truncate(ON_THE_WAY - 1);
        all.push_front((camera.axes, made));
        Some((camera, made.lens.up * 2.0))
    })();
    FOLLOWING.publish(found.map(|(_, tall)| tall));
    IN_EYES.store(found.is_some(), Release);
    steady::hold(m, found.map(|_| usual));
    // Fora da vista dele, o personagem tem cabeça.
    if found.is_none() {
        head::hide(m, None);
    }
    found.map(|(camera, _)| camera)
}

/// De que olhos é o quadro que o jogo está desenhando com a câmera `block`. Na linha de desenho: sem espera.
pub fn shot(block: &[u8], lens: Fov) -> Option<Shot> {
    let axes = block.get(scene::CAMERA_AXES..scene::CAMERA_LENS)?;
    let made = MADE.try_lock().ok().and_then(|all| {
        let (_, made) = all.iter().find(|(a, _)| a[..] == *axes)?;
        Some(Made { lens, ..*made })
    });
    EYE.shot(&Frame(made))
}

/// O quadro que está sendo desenhado.
struct Frame(Option<Made>);

impl Images for Frame {
    fn set_lens(&self, lens: Fov) {
        if let Ok(mut wish) = WISH.try_lock()
            && let Some(wish) = &mut *wish
        {
            wish.0 = lens;
        }
    }

    fn set_aside(&self, metres: f32) {
        if let Ok(mut wish) = WISH.try_lock()
            && let Some(wish) = &mut *wish
        {
            wish.1 = metres;
        }
    }

    fn placed(&self, _: Fov, _: f32, _: bool) {}

    fn made(&self) -> Option<Made> {
        self.0
    }

    /// O `mb-d3d11` só entrega a câmera de um quadro junto com a profundidade dele.
    fn has_depth(&self) -> bool {
        true
    }
}

struct Game;

impl Switch for Game {
    fn keep_depth(&self) -> bool {
        true
    }

    fn drop_depth(&self) {}

    fn turn_on(&self, lens: Fov) -> Result<(), String> {
        *lock(&WISH) = Some((lens, 0.0));
        fallen::each_frame()?;
        arms::start();
        crate::shots::start();
        ON.store(true, Release);
        Ok(())
    }

    /// O modo saiu: a câmera volta a ser a do jogo no próximo quadro.
    fn centre(&self) {
        ON.store(false, Release);
        FOLLOWING.publish(None);
    }
}

fn stereo(mode: StereoMode, log: &Log) -> bool {
    if mode == StereoMode::Depth {
        return match EYE.turn_on(&Game) {
            Ok(()) => true,
            Err(e) => {
                log.line(format!("o VR fica numa tela: {e}"));
                false
            }
        };
    }
    if EYE.turn_off(&Game) {
        log.line(EYE.summary());
    }
    mode == StereoMode::Mono
}

/// A pessoa já está no mundo?
fn in_world() -> bool {
    let world = objects::get(objects::WORLD);
    let me = world.and_then(|w| ProcessMemory.ptr(w + world::WORLD_PLAYER));
    me.is_some() && objects::creator().is_some()
}

/// O jogo já abriu, nem que seja na tela do título: dali em diante ela também aparece no headset.
fn has_opened() -> bool {
    screen::has_menus() && objects::creator().is_some()
}

pub fn options(dir: &Path, log: Log) -> Options {
    let to = log.clone();
    let mut o = Options::new("Dark Souls III", dir.join("vr.toml"), log);
    o.ready = Arc::new(has_opened);
    o.in_world = Arc::new(in_world);
    o.on_stereo = Arc::new(move |mode| stereo(mode, &to));
    o.default_stereo = StereoMode::Depth;
    o.full_mode = false;
    o.mods = |known| mb_menu::settings::of_manifest(crate::MANIFEST, known);
    o.room = true;
    // Neste jogo o botão de cima já segura a arma com as duas mãos.
    o.palm = Palm::Look;
    o.under = Some(&hud::UNDER);
    o.body_items = Some(true);
    o.on_comfort = Arc::new(|c| {
        hud::stay_on_screen(c.hud == Hud::Screen);
        carry::choose(
            c.hold_weapon == HoldWeapon::Grip,
            c.body_items == Some(false),
        );
    });
    o.dlss = true;
    o.latency = true;
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_vr::math::Pose;

    const LENS: Fov = Fov {
        left: -1.0,
        right: 1.0,
        up: 0.9,
        down: -0.9,
    };

    fn seen(ahead: [f32; 3], head: Pose, aside: f32) -> mb_d3d11::feed::Scene {
        let made = Made {
            head,
            aside,
            lens: LENS,
        };
        let (axes, lens) = placed([10.0, 2.0, 5.0], STANDING, ahead, made, [0.08, 1000.0]).unwrap();
        let mut block = vec![0; scene::CAMERA_SIZE];
        block[scene::CAMERA_AXES..scene::CAMERA_LENS]
            .copy_from_slice(&bytes::<64>(axes.as_flattened()));
        block[scene::CAMERA_LENS..].copy_from_slice(&bytes::<16>(&lens));
        scene::camera(&block).unwrap()
    }

    /// O que escrevemos no jogo é lido de volta como a cabeça da pessoa, no lugar dos olhos do personagem.
    #[test]
    fn the_game_camera_is_the_head_of_the_person() {
        // O jogo aponta para +X: a frente da pessoa é +X, e a direita, -Z do jogo.
        let s = seen([1.0, -0.4, 0.0], Pose::IDENTITY, 0.032);
        let right_eye = Vec3::new(10.15, 3.63, -5.0 + 0.032);
        assert!(
            s.camera.position.distance(right_eye) < 1e-4,
            "{:?}",
            s.camera
        );
        let looks = s.camera.rotation.rotate(Vec3::FORWARD);
        assert!(looks.distance(Vec3::RIGHT) < 1e-4, "{looks:?}");
        assert!((s.fov.right - LENS.right).abs() < 1e-4 && (s.fov.up - LENS.up).abs() < 1e-4);

        // A cabeça vira um quarto para a esquerda e sobe 10 cm: agora olha para +Z do jogo.
        let head = Pose::new(
            Vec3::new(0.0, 0.1, 0.0),
            Quat::from_yaw(std::f32::consts::FRAC_PI_2),
        );
        let s = seen([1.0, 0.0, 0.0], head, 0.0);
        let looks = s.camera.rotation.rotate(Vec3::FORWARD);
        assert!(looks.distance(Vec3::FORWARD) < 1e-4, "{looks:?}");
        assert!((s.camera.position.y - 3.73).abs() < 1e-4);
    }

    #[test]
    fn a_body_leaning_forward_takes_the_head_to_where_it_walks() {
        // Visto no jogo: andando de (5,357; 557,582) para (5,864; 556,802), com o corpo em -0,577.
        let (from, to) = ([5.357, 0.0, 557.582], [5.864, 0.0, 556.802]);
        let way = (scene::flipped(to) - scene::flipped(from))
            .normalized()
            .unwrap();
        let lean = heading(world::facing(from, to)).rotate(Vec3::FORWARD);
        assert!((lean - way).length() < 0.01, "{lean:?} {way:?}");
    }

    #[test]
    fn the_view_follows_the_head_without_the_bounce_of_the_steps() {
        let start = Instant::now();
        let later = |s: f32| start + std::time::Duration::from_secs_f32(s);
        let to = Vec3::new(0.0, 1.0, 0.0);
        assert_eq!(softened(None, STANDING, start), STANDING);
        let one = softened(Some((STANDING, start)), to, later(1.0 / 60.0));
        assert!(one.y < 1.5 && one.y > 1.4, "{one:?}");
        assert!(softened(Some((STANDING, start)), to, later(0.45)).y < 1.05);
        // Depois de um carregamento, direto.
        assert_eq!(softened(Some((STANDING, start)), to, later(2.0)), to);
    }

    #[test]
    fn the_body_turns_to_the_view_when_a_strike_begins_or_it_guards_still() {
        const STRIKE: i32 = 23_030_000;
        let start = Instant::now();
        let mut aim = Aim {
            strike: -1,
            since: None,
            last: None,
        };
        let mut at = |ms: u64, doing, guards, x: f32| {
            let now = start + Duration::from_millis(ms);
            aim.turns(doing, guards, [x, 0.0, 0.0], now)
        };
        assert!(!at(0, -1, false, 0.0), "parado, sem nada");
        assert!(at(16, STRIKE, false, 0.0), "o golpe começa");
        assert!(at(150, STRIKE, false, 0.1));
        assert!(!at(300, STRIKE, true, 0.1), "o golpe já tem direção");
        assert!(at(316, STRIKE + 10, false, 0.1), "o segundo da sequência");
        assert!(at(1_000, -1, true, 0.1), "defende parado");
        assert!(!at(1_016, -1, true, 0.2), "defende andando");
    }

    #[test]
    fn the_view_and_the_body_agree_on_where_ahead_is() {
        let s = heading(toward([1.0, 0.3, 0.0, 0.0]).unwrap()).rotate(Vec3::FORWARD);
        assert!(s.distance(Vec3::RIGHT) < 1e-4, "{s:?}");
        assert!(toward([0.1, -0.99, 0.0, 0.0]).is_none());
    }

    /// Visto numa torre da Muralha Alta: a câmera do jogo olhava reto para baixo, e a pessoa caía na tela plana.
    #[test]
    fn a_game_camera_looking_straight_down_still_has_a_side() {
        for yaw in [0.0f32, 1.8, -2.5] {
            let ahead = ahead_of([yaw.cos(), 0.0, -yaw.sin()]);
            let want = [yaw.sin(), 0.0, yaw.cos()];
            assert!(ahead.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6));
        }
    }

    #[test]
    fn a_camera_without_a_side_is_refused() {
        let made = Made {
            head: Pose::IDENTITY,
            aside: 0.0,
            lens: LENS,
        };
        assert!(placed([0.0; 3], STANDING, [0.0, -1.0, 0.0], made, [0.1, 10.0]).is_none());
    }
}

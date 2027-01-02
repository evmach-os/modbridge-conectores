//! A arma e o escudo pelo movimento dos braços: o Kit (`mb_vr_hands::melee`) diz que golpe a pessoa deu, e aqui ele vira o do jogo.
//!
//! O dano, a energia e a sequência são os do jogo. Muda o que só serve a quem olha de fora: o preparo do golpe, que a pessoa já fez com o
//! braço, passa depressa, e o corpo não avança sozinho. O acerto é contado na lâmina que está na mão (`arms.rs`).

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::memory::{Memory, ProcessMemory};
use mb_loader::pad::{Gamepad, button};
use mb_vr::HandInput;
use mb_vr::hands::HANDS;
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr::runtime::InputState;
use mb_vr_hands::aim;
use mb_vr_hands::bow::Bow;
use mb_vr_hands::deflect::Blade;
use mb_vr_hands::melee::{Set, Shield, Stroke, Strokes, Way};

use crate::kinds::Kinds;
use crate::world::Being;
use crate::{arms, carry, objects, params, screen, vr, world};

/// Por quanto tempo o botão fica apertado: o jogo lê o controle uma vez por quadro.
const PRESS: Duration = Duration::from_millis(90);
/// O ritmo é o do jogo: um golpe não sai mais perto que isto do anterior, conforme a força dele.
const LIGHT_EVERY: Duration = Duration::from_millis(520);
const HEAVY_EVERY: Duration = Duration::from_millis(900);

/// No `SprjChrBehaviorModule`: quantas vezes mais depressa o corpo se move.
const SPEED: u64 = 0xA58;
/// O gatilho do controle, a partir daqui, está apertado.
const TRIGGER: u8 = 60;
/// O preparo do golpe.
const FAST: f32 = 5.0;
/// O jogo tem de começar o golpe até aqui depois do gesto, e o preparo nunca passa disto.
const STARTS: Duration = Duration::from_millis(700);
/// Quanta energia some de uma vez quando o golpe passa a valer: andar e defender não gastam assim.
const SPENT: i32 = 4;
/// Mais longe que isto num quadro, não foi o golpe que moveu o corpo. Com o preparo depressa, um golpe pesado anda quase meio metro.
const PUSHED: f32 = 1.2;

/// O chute do jogo, que empurra quem está à frente: o analógico solta um instante e vai à frente junto com o golpe.
const KICK_AFTER: Duration = Duration::from_millis(60);

/// O que cada família de arma do jogo é para o Kit. `None` = não golpeia: o arco tem o gesto dele, e a besta aponta e atira.
fn set_of(family: u8) -> Option<Set> {
    Some(match family {
        20 => Set::DAGGER,
        // Espada reta e espada grande.
        23 => Set::STRAIGHT,
        25 => Set {
            length: 1.15,
            ..Set::STRAIGHT
        },
        28 | 29 => Set::CURVED,
        // Rapieira e lança.
        27 | 36 => Set::POINT,
        // Machado, martelo, chicote e tocha.
        30 | 33 | 43 | 49 => Set::BLUNT,
        // Espada enorme, machado e martelo grandes, alabarda e foice.
        26 | 32 | 35 | 38 => Set::HUGE,
        // O escudo com que se golpeia: na mão direita, ou nas duas.
        FIST | 47 | 48 => Set::FIST,
        _ => return None,
    })
}

const FIST: u8 = 42;
/// Cajado, talismã, sino e chama: a estocada lança o feitiço.
const STAFF: u8 = 41;
const CASTS: Set = Set {
    length: 0.5,
    thrust: Some((0.5, 1.2)),
    wound: None,
    ..Set::STRAIGHT
};

fn is_bow(family: u8) -> bool {
    matches!(family, 44 | 45)
}

/// As bestas.
pub const CROSSBOW: u8 = 46;
/// Mais longe que isto da direita, a mão esquerda não está na besta.
const ON_IT: f32 = 0.65;

/// Escudo grande e escudo.
const SHIELDS: [u8; 2] = [47, 48];

/// O que está em cada mão. Com as duas numa arma só, é a direita que a leva, e a outra arma fica nas costas.
fn in_hands([left, right]: [u8; 2], grasp: u32) -> [u8; 2] {
    match grasp {
        world::BOTH_ON_LEFT => [0, left],
        world::BOTH_ON_RIGHT => [0, right],
        _ => [left, right],
    }
}

/// As armas de agora, lidas quando mudam: achar a linha de uma lê a tabela inteira.
#[derive(Default)]
struct Held {
    codes: [u32; 2],
    families: [u8; 2],
    grasp: u32,
    strikes: u32,
    /// O escudo da esquerda tem golpe próprio.
    bashes: bool,
}

impl Held {
    fn is_two_handed(&self) -> bool {
        matches!(self.grasp, world::BOTH_ON_LEFT | world::BOTH_ON_RIGHT)
    }

    /// Um arco pronto para atirar: o jogo o põe na mão esquerda.
    fn shoots(&self) -> bool {
        is_bow(in_hands(self.families, self.grasp)[1]) && self.is_two_handed()
    }

    fn read(&mut self, me: u64) -> Option<()> {
        let m = &ProcessMemory;
        let (hands, grasp) = world::hands_of(m, me)?;
        self.grasp = grasp;
        let codes = hands.held();
        if codes != self.codes {
            let params = objects::get(objects::PARAMS)?;
            self.families = codes.map(|c| params::family(m, params, c).unwrap_or(0));
            self.bashes = params::is_basher(m, params, codes[0]);
            self.codes = codes;
        }
        // A arma que golpeia: a da direita, ou a da esquerda com as duas mãos nela.
        let strikes = codes[usize::from(grasp != world::BOTH_ON_LEFT)];
        if strikes != self.strikes {
            let params = objects::get(objects::PARAMS)?;
            lock(&PACE).holds(m, Kinds::read(m, params, strikes));
            self.strikes = strikes;
        }
        Some(())
    }
}

/// A pessoa escolheu golpear só pelos botões.
static BUTTONS: AtomicBool = AtomicBool::new(false);

pub fn only_buttons(yes: bool) {
    BUTTONS.store(yes, Relaxed);
}

struct State {
    held: Held,
    strokes: Strokes,
    shield: Shield,
    bow: Bow,
    /// Os botões que os gestos apertam, e até quando.
    strike: Option<(Stroke, Instant)>,
    parry: Option<Instant>,
    /// Quando o chute foi pedido.
    kick: Option<Instant>,
    next: Option<Instant>,
    given: [u32; 4],
}

impl State {
    const fn empty() -> Option<Self> {
        None
    }

    fn new() -> Self {
        Self {
            held: Held::default(),
            strokes: Strokes::default(),
            shield: Shield::default(),
            bow: Bow::default(),
            strike: None,
            parry: None,
            kick: None,
            next: None,
            given: [0; 4],
        }
    }

    /// Com o arco nas duas mãos. O dedo de golpear e o de golpe forte fecham a mão na corda, cada um com a flecha dele; quem mira são as
    /// mãos, e não a câmera do jogo.
    fn draw(&mut self, now: Instant, input: &InputState, pad: &mut Gamepad) {
        let closed = pad.buttons & button::RB != 0 || pad.right_trigger > TRIGGER;
        let [left, right] = [0, 1].map(|i| input.hands[i].grip.map(|g| g.pose));
        self.bow.step(now, left, right.map(|r| (r, closed)));
        if !self.bow.draws() {
            pad.buttons &= !button::RB;
            pad.right_trigger = 0;
        }
        pad.buttons &= !button::LB;
    }

    /// O que os braços fizeram, por cima do controle.
    fn step(&mut self, now: Instant, head: Pose, input: &InputState, pad: &mut Gamepad) -> bool {
        let front = head.rotation.rotate(Vec3::FORWARD);
        // A arma guardada no corpo não golpeia nem defende.
        let [away_left, away_right] = carry::idle();
        let [mut left, mut right] = in_hands(self.held.families, self.held.grasp);
        left = if away_left { 0 } else { left };
        right = if away_right { 0 } else { right };
        if self.held.shoots() {
            self.draw(now, input, pad);
            return false;
        }
        self.bow = Bow::default();
        // Na mira das duas mãos o jogo prende a câmera: aqui quem mira são elas.
        if right == CROSSBOW && self.held.is_two_handed() {
            pad.buttons &= !button::LB;
        }
        let casts = right == STAFF;
        // Um escudo só golpeia para a frente.
        let shoves = SHIELDS.contains(&right);
        let set = if casts { Some(CASTS) } else { set_of(right) };
        let blade =
            set.and_then(|s| blade(&input.hands[1], head, s.length, right == FIST || shoves));
        let set = set.unwrap_or(Set::STRAIGHT);
        let stroke = self.strokes.step(now, blade, front, &set);
        // Com as duas mãos no escudo, é a direita que o leva, e empurrar já é o golpe dele.
        let on_both = shoves && self.held.is_two_handed();
        let shield = if on_both {
            Some(&input.hands[1])
        } else {
            SHIELDS.contains(&left).then_some(&input.hands[0])
        };
        self.shield.step(now, shield, head, front, on_both);
        let mut began = false;
        // Com o cajado e com o escudo, só a estocada.
        let stroke = stroke.filter(|s| !(casts || shoves) || s.way == Way::Thrust);
        if let Some(stroke) = stroke.filter(|_| self.next.is_none_or(|n| now >= n)) {
            let every = if stroke.heavy {
                HEAVY_EVERY
            } else {
                LIGHT_EVERY
            };
            self.next = Some(now + every);
            self.strike = Some((stroke, now + PRESS));
            self.given[usize::from(stroke.heavy)] += 1;
            began = !casts;
        }
        if self.shield.parries() {
            self.parry = Some(now + PRESS);
            self.given[2] += 1;
        }
        if self.shield.bashes() && !on_both && self.next.is_none_or(|n| now >= n) {
            self.next = Some(now + HEAVY_EVERY);
            if self.held.bashes {
                self.parry = Some(now + PRESS);
            } else {
                self.kick = Some(now);
            }
            self.given[3] += 1;
            began = true;
        }
        let parries = self.parry.is_some_and(|u| now < u);
        let strikes = self.strike.filter(|(_, u)| now < *u);
        if let Some((stroke, _)) = strikes {
            if stroke.heavy {
                pad.right_trigger = u8::MAX;
            } else {
                pad.buttons |= button::RB;
            }
        }
        if parries {
            pad.left_trigger = u8::MAX;
        } else if self.shield.guards() && strikes.is_none() {
            pad.buttons |= button::LB;
        }
        if let Some(since) = self.kick.map(|k| now - k) {
            pad.buttons &= !(button::LB | button::RB);
            pad.left = [0, 0];
            if since > KICK_AFTER + PRESS {
                self.kick = None;
            } else if since > KICK_AFTER {
                pad.left = [0, i16::MAX];
                pad.buttons |= button::RB;
            }
        }
        began
    }
}

/// A lâmina sai pelo cabo do controle: a frente do punho é o lado do polegar. Num soco, ela são os nós dos dedos.
fn blade(hand: &HandInput, head: Pose, length: f32, fist: bool) -> Option<Blade> {
    let grip = hand.grip?.pose;
    let hilt = grip.position - head.position;
    let way = (grip.rotation).rotate(if fist { -Vec3::UP } else { Vec3::FORWARD });
    Some(Blade {
        hilt,
        tip: hilt + way * length,
    })
}

static STATE: Mutex<Option<State>> = Mutex::new(State::empty());
/// O golpe pedido por um gesto que o jogo ainda prepara.
static PACE: Mutex<Pace> = Mutex::new(Pace::new());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// O arco que a pessoa tem nas duas mãos agora, no espaço do headset.
pub fn bow() -> Option<Bow> {
    let state = lock(&STATE);
    (state.as_ref()).filter(|s| s.held.shoots()).map(|s| s.bow)
}

/// Para onde aponta a besta da mão `which`. Com as duas mãos nela, a mira é a linha entre as
/// duas; com uma, a da mão. `None` = não há besta nesta mão.
pub fn crossbow(input: &InputState, which: usize) -> Option<Quat> {
    let two = {
        let state = lock(&STATE);
        let held = &state.as_ref()?.held;
        let families = in_hands(held.families, held.grasp);
        (families[which] == CROSSBOW).then_some(())?;
        held.is_two_handed()
    };
    sighted(input, which, two)
}

fn sighted(input: &InputState, which: usize, two: bool) -> Option<Quat> {
    let hand = &input.hands[which];
    let (grip, aim) = (hand.grip?.pose, hand.aim?);
    let free = input.hands[1 - which].grip.map(|g| g.pose.position);
    let on_it = free.filter(|f| two && f.distance(grip.position) < ON_IT);
    let aim = on_it.map_or(aim, |free| aim::steady(aim, grip.position, free));
    Some(aim.rotation)
}

/// A cada leitura do controle, com o que ele já tem.
pub fn add(now: Instant, head: Option<Pose>, input: &InputState, pad: &mut Gamepad) {
    let mut state = lock(&STATE);
    let free = || {
        let m = &ProcessMemory;
        let me = m.ptr(objects::get(objects::WORLD)? + world::WORLD_PLAYER)?;
        let body = world::being(m, me)?;
        (!screen::has_menu() && !arms::is_busy(&body)).then_some(me)
    };
    let me = vr::in_the_eyes().then(free).flatten();
    // O que está nas mãos serve também a quem golpeia pelos botões.
    let held = me.and_then(|me| {
        let held = &mut state.get_or_insert_with(State::new).held;
        held.read(me)
    });
    let on = held.is_some() && !BUTTONS.load(Relaxed);
    let Some(head) = head.filter(|_| on) else {
        if let Some(s) = &mut *state {
            (s.strokes, s.shield, s.bow) = Default::default();
            (s.strike, s.parry, s.kick) = (None, None, None);
        }
        return;
    };
    let state = state.get_or_insert_with(State::new);
    if state.step(now, head, input, pad) {
        // O empurrão não é golpe da arma.
        let way = state.strike.filter(|(_, until)| now < *until);
        lock(&PACE).wants(now, way.map(|(s, _)| s.way == Way::Thrust));
    }
}

/// Golpes leves, pesados e aparadas até agora, para quem testa, e se o escudo está erguido.
#[cfg_attr(not(debug_assertions), allow(dead_code))]
pub fn told() -> String {
    let (pace, kinds) = {
        let pace = lock(&PACE);
        (pace.told, pace.kinds.as_ref().map(Kinds::told))
    };
    lock(&STATE).as_ref().map_or("nada ainda".into(), |s| {
        let [light, heavy, parried, bashed] = s.given;
        let up = s.shield.guards();
        let families = s.held.families;
        let grasp = s.held.grasp;
        format!("famílias {families:?} pegada {grasp} leves {light} pesados {heavy} aparadas {parried} empurrões {bashed} escudo {up}; preparo {pace:?}; {kinds:?}")
    })
}

struct Pace {
    asked: Option<Instant>,
    /// Quando o golpe do jogo começou, e a energia na última leitura.
    begun: Option<Instant>,
    doing: i32,
    stamina: i32,
    /// Onde o corpo estava quando golpeou.
    stays: Option<[f32; 3]>,
    fast: bool,
    /// O último gesto foi uma estocada? `None` = nenhum golpe por gesto agora.
    thrust: Option<bool>,
    kinds: Option<Kinds>,
    /// Do gesto ao golpe valer, em ms, no último.
    told: Option<u128>,
}

impl Pace {
    const fn new() -> Self {
        Self {
            asked: None,
            begun: None,
            doing: -1,
            stamina: 0,
            stays: None,
            fast: false,
            thrust: None,
            kinds: None,
            told: None,
        }
    }

    fn wants(&mut self, now: Instant, thrust: Option<bool>) {
        (self.asked, self.begun) = (Some(now), None);
        self.thrust = thrust;
    }

    /// Outra arma na mão: os golpes da de antes voltam a ser os do jogo.
    fn holds(&mut self, m: &ProcessMemory, kinds: Option<Kinds>) {
        self.thrust = None;
        self.choose(m);
        self.kinds = kinds;
    }

    fn choose(&mut self, m: &ProcessMemory) {
        for (at, what) in (self.kinds.iter_mut()).flat_map(|k| k.choose(self.thrust)) {
            m.write(at, &what);
        }
    }

    /// Quantas vezes mais depressa o corpo anda no próximo quadro.
    fn speed(&mut self, now: Instant, doing: i32, stamina: i32) -> f32 {
        let spent = self.stamina - stamina >= SPENT;
        let new = doing != self.doing;
        (self.stamina, self.doing) = (stamina, doing);
        let Some(asked) = self.asked else {
            return 1.0;
        };
        if now - asked > STARTS {
            self.asked = None;
            return 1.0;
        }
        if !world::is_strike(doing) {
            return 1.0;
        }
        if new {
            self.begun = Some(now);
        }
        if spent && self.begun.is_some() {
            self.told = Some((now - asked).as_millis());
            self.asked = None;
            return 1.0;
        }
        // Um golpe no fim do outro: o resto do anterior também passa depressa.
        FAST
    }
}

/// Depois de o jogo mover o corpo da pessoa, a cada quadro.
pub fn each_frame(m: &ProcessMemory, module: u64, body: &Being) {
    let now = Instant::now();
    let mut pace = lock(&PACE);
    let ours = vr::in_the_eyes() && HANDS.read().is_some() && !arms::is_busy(body);
    let speed = if ours {
        pace.speed(now, body.doing, body.stamina[0])
    } else {
        pace.asked = None;
        1.0
    };
    if !ours || pace.asked.is_none() && !world::is_strike(body.doing) {
        pace.thrust = None;
    }
    pace.choose(m);
    let fast = speed > 1.0;
    if fast || pace.fast {
        m.write(module + SPEED, &speed.to_le_bytes());
        pace.fast = fast;
    }
    // O golpe leva o corpo para a frente, e quem está no headset não deu o passo.
    // Com arco ou feitiço, quem anda é a pessoa.
    let arm = (body.doing / 1_000_000) as u8;
    if !ours || !world::is_strike(body.doing) || set_of(arm).is_none() {
        pace.stays = None;
        return;
    }
    let [x, y, z] = body.position;
    let from = *pace.stays.get_or_insert(body.position);
    if (x - from[0]).hypot(z - from[2]) > PUSHED {
        pace.stays = Some(body.position);
    } else if let Some((at, what)) = world::shifted(m, body, [from[0] - x, 0.0, from[2] - z]) {
        m.write(at, &what);
        pace.stays = Some([from[0], y, from[2]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_hands_on_one_weapon_leave_the_other_on_the_back() {
        let sword_and_shield = [48, 23];
        assert_eq!(in_hands(sword_and_shield, 1), [48, 23]);
        assert_eq!(in_hands(sword_and_shield, world::BOTH_ON_RIGHT), [0, 23]);
        // O escudo nas duas mãos empurra como um soco.
        let [left, right] = in_hands(sword_and_shield, world::BOTH_ON_LEFT);
        assert!(!SHIELDS.contains(&left) && set_of(right) == Some(Set::FIST));
    }

    fn hand(at: [f32; 3], aim: Quat) -> HandInput {
        let at = Vec3::new(at[0], at[1], at[2]);
        // O punho do controle aponta para cima do que a mão mira.
        let up = Quat::from_axis_angle(Vec3::RIGHT, 0.8);
        HandInput {
            grip: Some(mb_vr::runtime::Grip {
                pose: Pose::new(at, aim * up),
                ..Default::default()
            }),
            aim: Some(Pose::new(at, aim)),
            ..HandInput::default()
        }
    }

    #[test]
    fn a_crossbow_aims_with_one_hand_or_along_the_line_of_two() {
        let mut input = InputState::default();
        input.hands[1] = hand([0.1, 1.4, -0.2], Quat::from_yaw(0.3));
        let way = |input: &InputState, two| sighted(input, 1, two).unwrap().rotate(Vec3::FORWARD);
        let near = |a: Vec3, b: Vec3| a.distance(b) < 1e-4;
        let alone = Quat::from_yaw(0.3).rotate(Vec3::FORWARD);
        assert!(near(way(&input, true), alone), "sem a esquerda à vista");
        input.hands[0] = hand([0.1, 1.5, -0.5], Quat::IDENTITY);
        assert!(near(way(&input, false), alone));
        let line = Vec3::new(0.0, 0.1, -0.3).normalized().unwrap();
        assert!(near(way(&input, true), line));
        input.hands[0] = hand([0.1, 1.5, -1.0], Quat::IDENTITY);
        assert!(near(way(&input, true), alone), "a mão longe não está nela");
    }

    #[test]
    fn a_shove_kicks_unless_the_shield_has_its_own_blow() {
        for own in [false, true] {
            let (mut state, start) = (State::new(), Instant::now());
            state.held.families = [48, 23];
            state.held.grasp = 1;
            state.held.bashes = own;
            let (mut kicked, mut skill, mut guarded) = (false, false, false);
            for i in 0..80u64 {
                let ahead = match i {
                    0..40 => 0.3,
                    _ => 0.3 + 0.3 * ((i - 40) as f32 / 9.0).min(1.0),
                };
                let mut input = InputState::default();
                let across = Quat::from_yaw(-1.0);
                input.hands[0] = hand([-0.05, -0.25, -ahead], across);
                // Andando, para conferir que o analógico solta antes.
                let mut pad = Gamepad {
                    left: [20_000, 0],
                    ..Gamepad::default()
                };
                let now = start + Duration::from_millis(i * 14);
                state.step(now, Pose::IDENTITY, &input, &mut pad);
                guarded |= pad.buttons & button::LB != 0;
                skill |= pad.left_trigger > 0;
                if pad.buttons & button::RB != 0 {
                    assert_eq!(pad.left, [0, i16::MAX]);
                    kicked = true;
                }
            }
            assert!(guarded);
            assert_eq!((kicked, skill), (!own, own));
        }
    }

    #[test]
    fn bows_and_staves_answer_only_to_the_buttons() {
        for family in [0, 41, 44, 45, 46] {
            assert_eq!(set_of(family), None);
        }
    }

    #[test]
    fn only_the_windup_of_a_gesture_is_fast() {
        let (mut pace, start) = (Pace::new(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        // Um golpe pelo botão anda como sempre.
        assert_eq!(pace.speed(at(0), 23_030_000, 95), 1.0);
        assert_eq!(pace.speed(at(16), 0, 95), 1.0);
        pace.wants(at(20), Some(false));
        assert_eq!(pace.speed(at(32), 0, 95), 1.0, "ainda não começou");
        assert_eq!(pace.speed(at(48), 23_030_000, 95), FAST);
        assert_eq!(pace.speed(at(64), 23_030_000, 95), FAST);
        assert_eq!(pace.speed(at(80), 23_030_000, 75), 1.0, "passou a valer");
        assert_eq!(pace.speed(at(96), 23_030_000, 75), 1.0);
    }

    #[test]
    fn a_strike_that_never_comes_lets_the_body_go() {
        let (mut pace, start) = (Pace::new(), Instant::now());
        pace.wants(start, Some(false));
        let late = start + STARTS + Duration::from_millis(1);
        assert_eq!(pace.speed(late, 23_030_000, 95), 1.0);
        assert_eq!(pace.asked, None);
    }
}

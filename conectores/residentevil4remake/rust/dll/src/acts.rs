//! Os gestos das mãos viram ações deste jogo. Quem reconhece os gestos é o [`mb_vr_hands::moves`]; sacar e guardar é com o
//! [`crate::carry`], porque a mão pega a arma onde ela é vista.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_vr::Eye;
use mb_vr::InputState;
use mb_vr::hands::{RUMBLE, WorldView};
use mb_vr::head::SLOT;
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr::runtime::Hand;
use mb_vr_d3d12::Reload;
use mb_vr_d3d12::config::{ComfortConfig, HoldWeapon};
use mb_vr_hands::body::Fit;
use mb_vr_hands::deflect::Meets;
use mb_vr_hands::flip::{Flip, Flipped};
use mb_vr_hands::moves::{Around, Moves, Off};
use mb_vr_hands::pad::{Gamepad, SQUEEZE_OFF, button};
use mb_vr_hands::reload::{Gun, Kind, Layout, Load, Shown};
use mb_vr_hands::seized::{Free, Freed};
use mb_vr_hands::signs::Signs;
use mb_vr_hands::throw::{Let, Throw};
use mb_vr_hands::{Gesture, Item, Spot};

use crate::arms;
use crate::bag::Bag;
use crate::blade;
use crate::camera::AXES;
use crate::carry::{self, Holding};
use crate::offers::{Before, Offers};
use crate::pad;
use crate::player::Player;

const PULSE: Duration = Duration::from_millis(60);
/// A granada sai com a mira já erguida: erguer, apertar, e baixar depois.
const THROW: [Duration; 3] = [
    Duration::from_millis(60),
    Duration::from_millis(200),
    Duration::from_millis(500),
];
const STRIKE: Duration = Duration::from_millis(150);
/// A cravada de quem está agarrado vale por este tempo.
const STAB: Duration = Duration::from_millis(1500);
/// Mais velho que isto, o que os gestos pediram não vale: a pessoa saiu do mundo.
const FRESH: Duration = Duration::from_millis(300);

/// As escolhas da pessoa (`[comfort]` do `vr.toml`).
#[derive(Debug, Clone, Copy)]
struct Comfort {
    fit: Fit,
    by_parts: bool,
}

static COMFORT: Mutex<Option<Comfort>> = Mutex::new(None);

/// O personagem se abaixou com a pessoa: quem desce a vista é a cabeça dela.
static LOWERED: AtomicBool = AtomicBool::new(false);

pub fn lowered() -> bool {
    LOWERED.load(Relaxed)
}

/// A arma fica na mão esquerda.
static LEFT: AtomicBool = AtomicBool::new(false);

/// A arma já está erguida?
static AIMED: AtomicBool = AtomicBool::new(false);

pub fn aimed(up: bool) {
    AIMED.store(up, Relaxed);
}

pub fn is_aimed() -> bool {
    AIMED.load(Relaxed)
}

pub fn left_handed() -> bool {
    LEFT.load(Relaxed)
}

/// O que a mão da arma sente ao chegar a um lugar do corpo.
pub fn feel(strength: f32) {
    let hand = if left_handed() {
        Hand::Left
    } else {
        Hand::Right
    };
    RUMBLE.pulse(hand, strength, PULSE);
}

/// Um tiro que o jogo não deixou sair a tempo: `take_late` o leva para o registro.
static LATE: AtomicU32 = AtomicU32::new(0);

pub fn late(waited: Duration) {
    LATE.store(waited.as_millis().max(1) as u32, Relaxed);
}

/// Há um tiro esperando a arma subir.
static WAITS: AtomicBool = AtomicBool::new(false);

pub fn wait(waits: bool) {
    WAITS.store(waits, Relaxed);
}

pub fn is_waiting() -> bool {
    WAITS.load(Relaxed)
}

pub fn take_late() -> Option<u32> {
    Some(LATE.swap(0, Relaxed)).filter(|ms| *ms > 0)
}

/// Na mão esquerda (0) ou na direita.
pub fn feel_in(side: usize, strength: f32) {
    RUMBLE.pulse([Hand::Left, Hand::Right][side], strength, PULSE);
}

pub fn comfort(c: ComfortConfig) {
    LEFT.store(c.weapon_hand == Eye::Left, Relaxed);
    pad::set_turn_step(c.turn_step);
    crate::laser::wanted(c.laser);
    carry::visible(c.body_items.unwrap_or(true));
    carry::keep(c.hold_weapon == HoldWeapon::Keep);
    let fit = Fit {
        height: c.body_height * if c.seated { 0.85 } else { 1.0 },
        width: c.body_width,
        left_handed: left_handed(),
        ..Fit::default()
    };
    *COMFORT.lock().unwrap_or_else(PoisonError::into_inner) = Some(Comfort {
        fit,
        by_parts: c.reload == Reload::Manual,
    });
}

/// O que os gestos pedem ao controle do jogo.
#[derive(Debug, Default)]
struct Asks {
    seen: Option<Instant>,
    /// O gatilho da arma não vale.
    mute: bool,
    guard: bool,
    throw: Option<Instant>,
    /// Um golpe da faca: o botão de atacar, sem mirar.
    strike: Option<Instant>,
}

static ASKS: Mutex<Option<Asks>> = Mutex::new(None);

/// O que muda no desenho das mãos.
#[derive(Debug, Clone, Copy, Default)]
pub struct Did {
    /// A outra mão firma a arma: a mira passa pelas duas.
    pub support: bool,
    /// A outra mão carrega algo: não gruda na arma.
    pub busy: bool,
    /// Como a mão deixou as peças da arma. `None` = quem as mexe é o jogo.
    pub shown: Option<Shown>,
    /// Quanto a mão que firma a arma andou com a telha, nos eixos da mira.
    pub pulled: Vec3,
    /// Para onde a granada vai.
    pub thrown: Option<Quat>,
    /// A faca golpeou agora.
    pub swung: bool,
    /// Quanto a pegada da faca já virou, de 0 a 1.
    pub flipped: f32,
}

#[derive(Default)]
struct State {
    moves: Moves,
    throw: Throw,
    signs: Signs,
    before: Before,
    knife: blade::State,
    /// Um golpe que parecia defesa: se a lâmina chegar ao corpo de quem ataca, ele vale.
    held_back: Option<Instant>,
    /// Enquanto o jogo a lança.
    going: Option<(Instant, Quat)>,
}

/// Quem está agarrado.
#[derive(Default)]
struct Caught {
    signs: Signs,
    free: Free,
    /// Quando a pessoa cravou a faca.
    stab: Option<Instant>,
    /// Com a faca na mão: quanto a pegada já virou.
    knife: Option<f32>,
}

pub struct Acts {
    bag: Bag,
    offers: Offers,
    state: Mutex<Option<State>>,
    /// Os movimentos de quem está agarrado: o jogo mostra a cena de fora, e os outros gestos não valem.
    caught: Mutex<Option<Caught>>,
    /// A pegada da faca vale também no agarrão.
    flip: Mutex<Flip>,
}

impl Acts {
    pub fn new(bag: Bag, offers: Offers) -> Self {
        Self {
            bag,
            offers,
            state: Mutex::new(None),
            caught: Mutex::new(None),
            flip: Mutex::default(),
        }
    }

    fn flip(&self, now: Instant, holds: bool, side: usize, input: &InputState) -> Flipped {
        let mut flip = self.flip.lock().unwrap_or_else(PoisonError::into_inner);
        let did = flip.step(now, holds, input.hands[side].trigger);
        if did.now {
            feel_in(side, 0.3);
        }
        did
    }

    /// Agarrada, a pessoa está com a faca na mão: qual mão, e quanto a pegada virou.
    pub fn grasp(&self) -> Option<(usize, f32)> {
        let caught = self.caught.lock().unwrap_or_else(PoisonError::into_inner);
        let part = caught.as_ref()?.knife?;
        Some((usize::from(!left_handed()), part))
    }

    pub fn let_go(&self) {
        *self.caught.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Fora do mundo, uma vez por quadro: agarrada, a pessoa se solta sacudindo as mãos ou com a faca. `held` = a vista já é a de quem
    /// está agarrado. O jogo só o diz até um segundo depois: a cravada feita antes espera por ele. `has_knife` = há uma faca no corpo.
    pub fn caught(&self, player: &Player, held: bool, has_knife: bool) {
        let mut caught = self.caught.lock().unwrap_or_else(PoisonError::into_inner);
        let known = SLOT.read().zip(mb_vr::hands::HANDS.read());
        let offered = self.offers.now(player);
        let Some((head, input)) = known.filter(|_| held || offered.grappled) else {
            *caught = None;
            return;
        };
        let caught = caught.get_or_insert_default();
        let now = Instant::now();
        let armed = usize::from(!left_handed());
        let holds = carry::holding() == Holding::Knife;
        let flipped = self.flip(now, holds || caught.free.has_it(), armed, &input);
        // Nem no agarrão o jogo vê o gatilho que vira a lâmina.
        *ASKS.lock().unwrap_or_else(PoisonError::into_inner) = Some(Asks {
            seen: Some(now),
            mute: flipped.mutes,
            ..Asks::default()
        });
        let hand = (holds || has_knife).then_some(&input.hands[armed]);
        let did = hand.and_then(|h| (caught.free).step(now, head, h, holds, flipped.reversed));
        caught.knife = (holds || caught.free.has_it()).then_some(flipped.part);
        if let Some(did) = did {
            let stabbed = did == Freed::Stabbed;
            feel_in(armed, if stabbed { 1.0 } else { 0.5 });
            if stabbed {
                caught.stab = Some(now);
            }
            #[cfg(debug_assertions)]
            carry::note(format!("agarrado, a faca: {did:?}"));
        }
        let seen = (caught.signs).step(now, head, 0.0, &input, 0);
        if !offered.grappled {
            return;
        }
        // O jogo aceita a faca só numa parte do agarrão: ela insiste um pouco.
        caught.stab = caught.stab.filter(|t| now - *t < STAB);
        if caught.stab.is_some() {
            pad::stab();
        }
        (self.offers).apply(offered, &seen, [false; 2], &mut Before::default());
    }

    pub fn bag(&self) -> &Bag {
        &self.bag
    }

    /// Fora do mundo: na volta, nenhum gesto está pela metade.
    pub fn rest(&self) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = None;
        *ASKS.lock().unwrap_or_else(PoisonError::into_inner) = None;
        LOWERED.store(false, Relaxed);
    }

    /// Uma vez por quadro. `at_place` = a mão da arma está onde uma arma do corpo se pega. `lamp` = as mãos que a lanterna ocupa.
    /// `body` = para onde o corpo da pessoa está virado.
    pub fn step(
        &self,
        player: &Player,
        view: &WorldView,
        input: &InputState,
        at_place: bool,
        lamp: [bool; 2],
        body: f32,
    ) -> Did {
        let now = Instant::now();
        let Some(head) = SLOT.read() else {
            return Did::default();
        };
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let state = state.get_or_insert_with(|| {
            let mut state = State::default();
            state.moves.off = off();
            state
        });
        let comfort = *COMFORT.lock().unwrap_or_else(PoisonError::into_inner);
        let by_parts = comfort.is_none_or(|c| c.by_parts);
        let armed = usize::from(!left_handed());
        let holding = carry::holding();
        let loaded = self.bag.loaded(player).filter(|_| holding == Holding::Gun);
        // Sem saber o tipo ou as juntas dela, a arma fica com o gesto simples, e a animação do jogo.
        let arm = loaded.filter(|_| by_parts);
        let arm = arm.and_then(|l| arms::usable(l.id, l.room.is_some()));
        let count = |n: i32| n.max(0) as u32;
        let gun = loaded.map_or(Gun::default(), |l| Gun {
            id: l.id as u64,
            kind: arm.map_or(Kind::Simple, |a| a.kind),
            rounds: Some(count(l.rounds)),
            spare: l.spare > 0,
        });
        let room = loaded.and_then(|l| l.room).map(count);
        state.moves.layout = arm.map_or(Layout::default(), |arm| Layout {
            mechanism: arm.how,
            points: arms::points(arm.id),
            room,
            spares: loaded.map(|l| count(l.spare)),
            each: if arm.each == 0 {
                room.unwrap_or(1)
            } else {
                arm.each
            },
        });
        let around = Around {
            item: match holding {
                // De mãos vazias o jogo só golpeia com a faca, e a sacaria sozinho a cada movimento rápido.
                Holding::Nothing => Item::Empty,
                Holding::Gun => Item::Gun,
                Holding::Knife => Item::Blade,
                Holding::Grenade => Item::Unknown,
            },
            spot: Spot::OnFoot,
            claimed: [0, 1].map(|side| at_place && armed == side || lamp[side]),
            gun,
            fit: comfort.map_or(Fit::default(), |c| c.fit),
        };
        let out = state.moves.step(now, head, input, &around);
        for (hand, strength) in [Hand::Left, Hand::Right].into_iter().zip(out.pulse) {
            if strength > 0.0 {
                RUMBLE.pulse(hand, strength, PULSE);
            }
        }
        let mut asks = ASKS.lock().unwrap_or_else(PoisonError::into_inner);
        let asks = asks.get_or_insert_default();
        asks.seen = Some(now);
        let flipped = self.flip(now, holding == Holding::Knife, armed, input);
        asks.mute = out.mute[1] && holding == Holding::Gun || flipped.mutes;
        asks.guard = out.guard;
        #[cfg(debug_assertions)]
        {
            static LAST: Mutex<String> = Mutex::new(String::new());
            let half = (out.shown.magazine > 0.5, out.shown.action > 0.5);
            let now = format!(
                "arma {} trava {} peças {half:?} balas {loaded:?}",
                gun.id, asks.mute
            );
            let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
            if *last != now {
                carry::note(now.clone());
                *last = now;
            }
        }
        for fired in out.fired() {
            #[cfg(debug_assertions)]
            carry::note(format!("gesto {:?}", fired.gesture));
            match fired.gesture {
                Gesture::Reload if gun.kind == Kind::Simple => {
                    pad::press(button::X);
                }
                Gesture::Reload => {
                    _ = match out.load {
                        Some(Load::Rounds(n)) => self.bag.reload_some(player, n as i32),
                        _ => self.bag.reload(player),
                    }
                }
                Gesture::Heal => _ = self.bag.heal(player),
                // Sem mirar, o jogo golpearia com a faca e guardaria a arma: a coronhada só vale em quem cambaleia, como o empurrão.
                Gesture::Bash => {}
                Gesture::Swing if carry::returning() => {}
                Gesture::Swing => asks.strike = Some(now),
                _ => {}
            }
        }

        let blade = (holding == Holding::Knife).then_some((&input.hands[armed], flipped.reversed));
        let did = (self.offers.knife).step(now, player, view, head, blade, &mut state.knife);
        // O golpe da faca, no meio do movimento que apara, interromperia o do inimigo antes da hora certa.
        if state.knife.defending {
            let swung = asks.strike.take().filter(|t| *t == now);
            state.held_back = swung.or(state.held_back).filter(|_| !state.knife.warned);
        } else if let Some(swung) = state.held_back.take()
            && state.knife.moving()
            && now - swung < STRIKE
        {
            asks.strike = Some(now);
        }
        // Com a defesa já apertada o jogo não abre a hora certa: o botão espera por ela, e só por ela.
        asks.guard &= !state.knife.waiting;
        #[cfg(debug_assertions)]
        {
            static LAST: Mutex<(bool, bool)> = Mutex::new((false, false));
            let now = (asks.guard, asks.strike.is_some());
            let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
            if *last != now {
                carry::note(format!("botões da faca [defesa, golpe]: {now:?}"));
                *last = now;
            }
        }
        if let Some(did) = did {
            // A mão que apara ou crava não golpeia também.
            (asks.strike, state.held_back) = (None, None);
            let hand = [Hand::Left, Hand::Right][armed];
            let strong = did != blade::Did::Met(Meets::Guard);
            RUMBLE.pulse(hand, if strong { 1.0 } else { 0.4 }, PULSE);
            #[cfg(debug_assertions)]
            carry::note(format!("faca: {did:?}"));
        }

        let other = 1 - armed;
        let seen = state.signs.step(now, head, body, input, other);
        // A mão que segura a arma, um carregador ou algo do corpo não pega nada do mundo.
        let mut free = [false; 2];
        free[other] = !out.support && !out.carrying[other];
        free[armed] =
            holding == Holding::Nothing && !at_place && !carry::pending() && !carry::returning();
        free = [0, 1].map(|side| free[side] && !lamp[side]);
        let offered = self.offers.now(player);
        (self.offers).apply(offered, &seen, free, &mut state.before);
        LOWERED.store(state.before.lowered(), Relaxed);

        let hand = input.hands[armed].grip.map(|g| g.pose.position);
        let open = (hand.filter(|_| holding == Holding::Grenade))
            .and_then(|at| (state.throw).step(now, at, input.hands[armed].squeeze > SQUEEZE_OFF));
        match open {
            Some(Let::Thrown(speed)) => {
                asks.throw = Some(now);
                carry::thrown();
                let turn = way(speed, view, head);
                let from = Pose::new(hand.unwrap_or(head.position), Quat::IDENTITY);
                let from = view.place(from, &AXES).position;
                crate::grenade::thrown(from, turn.rotate(Vec3::FORWARD) * speed.length());
                state.going = Some((now, turn));
            }
            Some(Let::Dropped) => carry::put_back(),
            None if holding != Holding::Grenade => state.throw = Throw::default(),
            None => {}
        }
        state.going = state.going.filter(|(t, _)| now - *t < THROW[2]);
        Did {
            support: out.support,
            busy: out.carrying[1 - armed],
            shown: arm.map(|_| out.shown),
            pulled: arm.map_or(Vec3::ZERO, |a| arms::pulled(a, out.shown)),
            thrown: state.going.map(|(_, way)| way),
            swung: asks.strike == Some(now),
            flipped: flipped.part,
        }
    }
}

/// Sacar e guardar é com o corpo; o resto não existe neste jogo.
fn off() -> Off {
    let mut off = Off {
        scan: true,
        ..Off::default()
    };
    for gesture in [
        Gesture::Draw,
        Gesture::Holster,
        Gesture::Throw,
        Gesture::FistMain,
        Gesture::FistOther,
        Gesture::Drop,
    ] {
        off.gestures[gesture as usize] = true;
    }
    off
}

/// A velocidade da mão, no espaço do headset, como uma mira no mundo do jogo.
fn way(speed: Vec3, view: &WorldView, head: Pose) -> Quat {
    let flat = speed.x.hypot(speed.z);
    let yaw = (-speed.x).atan2(-speed.z);
    let up = speed.y.atan2(flat).clamp(-PI / 3.0, PI / 3.0);
    let turn = Quat::from_yaw(yaw) * Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), up);
    view.place(Pose::new(head.position, turn), &AXES).rotation
}

/// Os pedidos, no controle que o jogo vai ler.
pub fn apply(pad: &mut Gamepad) {
    let mut asks = ASKS.lock().unwrap_or_else(PoisonError::into_inner);
    asked(pad, &mut asks, Instant::now());
}

fn asked(pad: &mut Gamepad, asks: &mut Option<Asks>, now: Instant) {
    let Some(asks) = asks.as_mut() else { return };
    if asks.seen.is_none_or(|t| now - t > FRESH) {
        *asks = Asks::default();
        return;
    }
    if asks.mute {
        pad.right_trigger = 0;
    }
    if asks.guard {
        pad.buttons |= button::LB;
    }
    asks.strike = asks.strike.filter(|t| now - *t < STRIKE);
    if asks.strike.is_some() {
        (pad.left_trigger, pad.right_trigger) = (0, u8::MAX);
    }
    asks.throw = asks.throw.filter(|t| now - *t < THROW[2]);
    if let Some(t) = asks.throw {
        pad.left_trigger = u8::MAX;
        let pressed = (THROW[0]..THROW[1]).contains(&(now - t));
        pad.right_trigger = if pressed { u8::MAX } else { 0 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_throw_goes_where_the_hand_went() {
        let view = WorldView {
            camera: Pose::IDENTITY,
            aim: Quat::IDENTITY,
            head: Pose::IDENTITY,
        };
        for speed in [
            Vec3::new(0.0, 0.0, -3.0),
            Vec3::new(2.0, 1.0, -2.0),
            Vec3::new(-1.0, 0.5, 2.0),
        ] {
            let front = way(speed, &view, Pose::IDENTITY).rotate(Vec3::FORWARD);
            let wanted = speed * (1.0 / speed.length());
            assert!(front.distance(wanted) < 1e-3, "{speed:?} {front:?}");
        }
    }

    /// O gatilho que vira a faca não chega ao jogo; o golpe do gesto, sim.
    #[test]
    fn the_trigger_that_turns_the_knife_is_not_a_blow() {
        for (strike, pressed) in [(None, 0), (Some(Instant::now()), 255)] {
            let mut pad = Gamepad {
                right_trigger: 255,
                ..Gamepad::default()
            };
            let asks = Asks {
                seen: Some(Instant::now()),
                mute: true,
                strike,
                ..Asks::default()
            };
            asked(&mut pad, &mut Some(asks), Instant::now());
            assert_eq!(pad.right_trigger, pressed);
        }
    }

    #[test]
    fn the_throw_aims_presses_and_lets_go() {
        let begun = Instant::now() - Duration::from_millis(100);
        let asks = Asks {
            seen: Some(Instant::now()),
            throw: Some(begun),
            ..Asks::default()
        };
        let mut pad = Gamepad::default();
        asked(&mut pad, &mut Some(asks), Instant::now());
        assert_eq!((pad.left_trigger, pad.right_trigger), (255, 255));
    }
}

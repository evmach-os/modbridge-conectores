//! As armas no corpo da pessoa: a mão as pega e guarda ali. Quem decide é o Kit (`mb_vr_hands::belt`).
//!
//! Guardar não mexe no equipamento, nem no save: para o jogo a arma continua empunhada. Só o osso que a leva (`R_Weapon`, `L_Weapon`) sai da
//! mão e vai para o quadril ou as costas. Empunhar outra é o botão do próprio jogo.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_loader::memory::ProcessMemory;
use mb_vr::hands::RUMBLE;
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr::runtime::{Hand, InputState};
use mb_vr_hands::belt::{Belt, EACH, Gear, Seen, Spot, lay};
use mb_vr_hands::body::Place;
use mb_vr_hands::mount::{Bones, Carrier, Mount};

use crate::world::{self, Hands};
use crate::{objects, orders, pad, params};

/// Até onde a mão alcança cada lugar. As costas não se veem: ali o alcance é maior.
const NEAR: f32 = 0.13;
const BEHIND: f32 = 0.2;
const FLASK: Mount = Mount {
    on: Carrier::Hip,
    at: Vec3::new(0.0, 0.02, -0.17),
    turn: Quat::IDENTITY,
    reach: 0.1,
};
/// Da vista à boca.
const MOUTH: Vec3 = Vec3::new(0.0, -0.08, -0.06);
const PULSE: Duration = Duration::from_millis(60);
/// De um item rápido ao próximo, e quantos há.
const TURNS: Duration = Duration::from_millis(220);
const MOST_TURNS: usize = 11;
/// O dedo que golpeia ou defende com a arma guardada a empunha.
const PULLS: f32 = 0.5;

/// Este aperto do lateral é daqui, e o dedo do gatilho também: o jogo não os vê. Um bit por mão.
static MUTE: AtomicU8 = AtomicU8::new(0);
static STOWED: AtomicU8 = AtomicU8::new(0);
/// A mão que tem o frasco.
static FLASKS: AtomicU8 = AtomicU8::new(0);
/// A arma desta mão tem lugar no corpo agora.
static WORN: AtomicU8 = AtomicU8::new(0);
/// A mão tem um escudo, e não está com as duas numa arma só.
static SHIELDS: AtomicU8 = AtomicU8::new(0);
/// Os dedos dos gatilhos, da última leitura dos controles.
static PULLED: AtomicU8 = AtomicU8::new(0);
/// Abrir a mão guarda a arma: o lateral a segura, e não é mais o golpe forte nem a habilidade, que continuam nos gestos.
static LOOSE: AtomicBool = AtomicBool::new(true);
static HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn choose(loose: bool, hidden: bool) {
    LOOSE.store(loose, Relaxed);
    HIDDEN.store(hidden, Relaxed);
}

fn bit(all: &AtomicU8, hand: usize) -> bool {
    all.load(Acquire) & 1 << hand != 0
}

fn bits(all: [bool; 2]) -> u8 {
    u8::from(all[0]) | u8::from(all[1]) << 1
}

/// A arma de cada mão está guardada?
#[cfg(debug_assertions)]
pub fn stowed() -> [bool; 2] {
    [0, 1].map(|hand| bit(&STOWED, hand))
}

/// Que mãos seguram um escudo agora.
pub fn shields() -> [bool; 2] {
    [0, 1].map(|hand| bit(&SHIELDS, hand) && !bit(&STOWED, hand))
}

/// Que mãos não golpeiam nem defendem agora: a arma está guardada, ou elas têm o frasco. O aperto que pegou a arma não conta: em "Enquanto
/// aperto" ele dura o tempo todo.
pub fn idle() -> [bool; 2] {
    [0, 1].map(|hand| bit(&STOWED, hand) || bit(&FLASKS, hand))
}

/// Os controles como o jogo os vê: sem o aperto que pegou ou guardou algo, e sem o golpe de uma mão vazia.
pub fn quieted(mut input: InputState) -> InputState {
    PULLED.store(
        bits([0, 1].map(|i| input.hands[i].trigger > PULLS)),
        Release,
    );
    for (i, hand) in input.hands.iter_mut().enumerate() {
        if bit(&MUTE, i) || bit(&WORN, i) && LOOSE.load(Relaxed) {
            hand.squeeze = 0.0;
        }
        if bit(&STOWED, i) {
            (hand.squeeze, hand.trigger) = (0.0, 0.0);
        }
    }
    input
}

/// O que cada família de arma é no corpo. `None` = a mão nua.
fn gear_of(family: u8, staff: bool) -> Gear {
    match family {
        20 => Gear::Dagger,
        // Espada enorme, machado e martelo grandes, lança, alabarda e foice.
        26 | 32 | 35 | 36 | 38 => Gear::Long,
        41 if staff => Gear::Long,
        41 | 42 => Gear::Charm,
        44..=46 => Gear::Bow,
        47 | 48 => Gear::Shield,
        _ => Gear::Blade,
    }
}

/// Um giro que leva a frente para `to`, com `up` o mais para cima que der.
fn toward(to: Vec3, up: Vec3) -> Quat {
    let back = (to * -1.0).normalized().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
    let right = up.cross(back).normalized().unwrap_or(Vec3::RIGHT);
    Quat::from_axes(right, back.cross(right), back)
}

/// Onde uma arma fica, e como: é o punho de quem a segurasse ali, com a lâmina saindo para a frente dele.
fn mount(place: Place, gear: Gear, hand: usize) -> Mount {
    let side = match place {
        Place::OtherShoulder | Place::OtherHip | Place::OtherChest => -1.0,
        _ => 1.0,
    };
    let v = |x: f32, y, z| Vec3::new(x * side, y, z);
    let (on, at, to, up, reach) = match place {
        // Em pé nas costas, com a face para fora: a face fica do lado de fora da mão que o segura.
        Place::Shoulder | Place::OtherShoulder | Place::Back if gear == Gear::Shield => (
            Carrier::Chest,
            v(0.05, -0.08, 0.2),
            Vec3::new(if hand == 0 { 1.0 } else { -1.0 }, 0.0, 0.0),
            // Na mão o topo dele fica para o lado dos dedos, e nas costas para cima.
            -Vec3::UP,
            BEHIND,
        ),
        // O cabo por cima do ombro, e a lâmina atravessa as costas para o outro lado.
        Place::Shoulder | Place::OtherShoulder => (
            Carrier::Chest,
            v(0.17, 0.2, 0.16),
            v(-0.35, -1.0, 0.0),
            v(0.0, 0.0, 1.0),
            BEHIND,
        ),
        Place::Back => (
            Carrier::Hip,
            v(0.12, 0.1, 0.17),
            v(-1.0, -0.15, 0.0),
            v(0.0, 0.0, 1.0),
            BEHIND,
        ),
        // Na bainha: o cabo à frente, a lâmina para trás e para baixo.
        Place::Hip | Place::OtherHip => (
            Carrier::Hip,
            v(0.2, 0.04, -0.1),
            v(0.05, -0.6, 0.8),
            v(1.0, 0.0, 0.0),
            NEAR,
        ),
        _ => (
            Carrier::Chest,
            v(0.1, -0.05, -0.17),
            v(-0.3, -1.0, 0.0),
            v(0.0, 0.0, -1.0),
            NEAR,
        ),
    };
    Mount {
        on,
        at,
        turn: toward(to, up),
        reach,
    }
}

/// Onde a mão pega: no cabo. Num escudo nas costas ele fica fora do alcance, e a mão o pega por cima do ombro, pela beira.
fn grabbed(place: Place, gear: Gear, mount: Mount) -> Mount {
    let side = if place == Place::Shoulder { 1.0 } else { -1.0 };
    match gear {
        Gear::Shield if matches!(place, Place::Shoulder | Place::OtherShoulder) => Mount {
            at: Vec3::new(0.15 * side, 0.22, 0.08),
            ..mount
        },
        _ => mount,
    }
}

/// O que se sabe do corpo neste quadro, a partir dos pés dele.
pub struct Now {
    pub bones: Bones,
    pub head: Option<Pose>,
    /// Cada mão da pessoa, e quanto o lateral está apertado.
    pub hands: [Option<(Vec3, f32)>; 2],
    pub acting: bool,
}

/// Um gole pedido: quando apertar de novo, e quantas vezes ainda.
#[derive(Clone, Copy)]
struct Sip {
    next: Instant,
    left: usize,
}

/// Uma troca pedida: até qual arma, quando apertar de novo, e quantas vezes ainda.
#[derive(Clone, Copy)]
struct Swap {
    to: usize,
    next: Instant,
    left: usize,
}

#[derive(Default)]
struct State {
    belt: Belt,
    codes: [[u32; EACH]; 2],
    gear: [[Option<Gear>; EACH]; 2],
    swaps: [Option<Swap>; 2],
    sip: Option<Sip>,
    /// Onde está cada lugar, e cada mão.
    #[cfg(debug_assertions)]
    last: ([[Option<Vec3>; EACH]; 2], [Option<Vec3>; 2]),
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

impl State {
    /// As armas de agora, lidas quando mudam: achar a linha de uma lê a tabela inteira.
    fn learn(&mut self, hands: &Hands) {
        let codes = hands.all();
        if codes == self.codes {
            return;
        }
        let Some(table) = objects::get(objects::PARAMS) else {
            return;
        };
        let m = &ProcessMemory;
        self.gear = codes.map(|hand| {
            hand.map(|code| {
                let family = params::family(m, table, code).filter(|_| !world::is_bare(code))?;
                Some(gear_of(family, params::is_staff(m, table, code)))
            })
        });
        self.codes = codes;
        // Com as armas trocadas no menu, nenhuma estava guardada.
        self.belt = Belt::default();
        tracing::info!("VR: as armas no corpo: {:?}", lay(self.gear));
    }

    /// Escolhe o frasco entre os itens rápidos, pelo botão do jogo, e bebe.
    fn sip(&mut self, now: Instant, flask: Option<(usize, usize)>) {
        let Some(s) = &mut self.sip else { return };
        let Some((at, chosen)) = flask.filter(|_| s.left > 0) else {
            self.sip = None;
            return;
        };
        if now < s.next {
            return;
        }
        if at == chosen {
            pad::press(pad::USE, None, pad::TAP);
            self.sip = None;
        } else {
            (s.next, s.left) = (now + TURNS, s.left - 1);
            pad::press(pad::NEXT_ITEM, None, pad::TAP);
        }
    }

    fn swap(&mut self, now: Instant, hands: &Hands) {
        for (hand, swap) in self.swaps.iter_mut().enumerate() {
            let Some(s) = swap else { continue };
            if hands.now[hand] == s.to || s.left == 0 {
                *swap = None;
            } else if now >= s.next {
                (s.next, s.left) = (now + orders::SWAP, s.left - 1);
                pad::press(pad::NEXT[hand], None, pad::TAP);
            }
        }
    }
}

/// Onde fica cada arma que não está na mão: o punho de quem a segurasse ali.
#[derive(Default)]
pub struct Put {
    /// A empunhada de cada mão, quando está guardada.
    pub stowed: [Option<Pose>; 2],
    /// As outras duas de cada mão, e o código de todas.
    pub others: [[Option<Pose>; EACH]; 2],
    pub codes: [[u32; EACH]; 2],
}

/// Uma vez por quadro.
pub fn step(me: u64, seen: &Now) -> Put {
    let m = &ProcessMemory;
    let Some((hands, grasp)) = world::hands_of(m, me) else {
        return Put::default();
    };
    let now = Instant::now();
    let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let state = state.get_or_insert_default();
    state.learn(&hands);
    let places = lay(state.gear);
    let spot = |hand: usize, n: usize| -> Option<Spot> {
        let (place, gear) = (places[hand][n]?, state.gear[hand][n]?);
        let mount = grabbed(place, gear, mount(place, gear, hand));
        Some((mount.place(&seen.bones, false), mount.reach))
    };
    let two = matches!(grasp, world::BOTH_ON_LEFT | world::BOTH_ON_RIGHT);
    // Com as duas mãos numa arma, as duas estão ocupadas: só o frasco se pega.
    let spots = [0, 1].map(|hand| [0, 1, 2].map(|n| spot(hand, n).filter(|_| !two)));
    let flask = world::flask(m, me);
    #[cfg(debug_assertions)]
    {
        let at = |s: Spot| s.0.position;
        state.last = (
            spots.map(|h| h.map(|s| s.map(at))),
            seen.hands.map(|h| h.map(|h| h.0)),
        );
    }
    // Um dedo no gatilho empunha a arma guardada.
    for hand in 0..2 {
        if bit(&PULLED, hand) && state.belt.is_stowed(hand) {
            state.belt.draw(hand);
        }
    }
    let did = state.belt.step(
        now,
        &Seen {
            places: spots,
            now: hands.now,
            hands: seen.hands,
            flask: flask.map(|_| (FLASK.place(&seen.bones, false), FLASK.reach)),
            mouth: seen.head.map_or(Vec3::ZERO, |h| h.transform_point(MOUTH)),
            acting: seen.acting,
            keep: !LOOSE.load(Relaxed),
        },
    );
    for (hand, side) in [Hand::Left, Hand::Right].into_iter().enumerate() {
        if let Some(to) = did.take[hand] {
            state.swaps[hand] = Some(Swap {
                to,
                next: now,
                left: EACH,
            });
        }
        if did.pulse[hand] > 0.0 {
            RUMBLE.pulse(side, did.pulse[hand], PULSE);
        }
    }
    if did.drink {
        state.sip = Some(Sip {
            next: now,
            left: MOST_TURNS,
        });
    }
    state.swap(now, &hands);
    state.sip(now, flask);
    let stowed = did.stowed.map(|s| s && !two);
    MUTE.store(bits(did.mute), Release);
    FLASKS.store(bits([0, 1].map(|hand| did.flask == Some(hand))), Release);
    STOWED.store(bits(stowed), Release);
    let worn = |hand: usize| spots[hand][hands.now[hand]].is_some();
    WORN.store(bits([0, 1].map(worn)), Release);
    let shield = |hand: usize| state.gear[hand][hands.now[hand]] == Some(Gear::Shield);
    SHIELDS.store(bits([0, 1].map(|hand| shield(hand) && !two)), Release);
    let lies = |hand: usize, n: usize| {
        let mount = mount(places[hand][n]?, state.gear[hand][n]?, hand);
        Some(mount.place(&seen.bones, false))
    };
    // Numa troca pedida pela mão, a arma que vem já saiu do corpo.
    let comes = |hand: usize, n: usize| state.swaps[hand].is_some_and(|s| s.to == n);
    let other = |hand: usize, n: usize| {
        let on_the_body = n != hands.now[hand] && !comes(hand, n) && !is_hidden();
        on_the_body.then(|| lies(hand, n)).flatten()
    };
    Put {
        stowed: [0, 1].map(|hand| stowed[hand].then(|| lies(hand, hands.now[hand])).flatten()),
        others: [0, 1].map(|hand| [0, 1, 2].map(|n| other(hand, n))),
        codes: hands.all(),
    }
}

/// A vista saiu dos olhos: os controles voltam a ser só do jogo.
pub fn rest() {
    MUTE.store(0, Release);
    FLASKS.store(0, Release);
    STOWED.store(0, Release);
    SHIELDS.store(0, Release);
    WORN.store(0, Release);
}

/// A arma guardada não deve aparecer?
pub fn is_hidden() -> bool {
    HIDDEN.load(Relaxed)
}

/// Para quem testa.
#[cfg(debug_assertions)]
pub fn told() -> String {
    let state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    state.as_ref().map_or("nada ainda".into(), |s| {
        let places = lay(s.gear);
        format!(
            "{:?} em {places:?}, guardadas {:?}\n{:?}",
            s.gear,
            stowed(),
            s.last
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_family_goes_where_people_wear_it() {
        let hands = |left, right| lay([[left, None, None], [right, None, None]]);
        let at = |family, staff| hands(None, Some(gear_of(family, staff)))[1][0];
        assert_eq!(at(23, false), Some(Place::OtherHip));
        assert_eq!(at(26, false), Some(Place::Shoulder));
        assert_eq!(at(41, true), Some(Place::Shoulder), "cajado");
        assert_eq!(at(41, false), Some(Place::Hip), "talismã");
        let shield = hands(Some(gear_of(48, false)), None)[0][0];
        assert_eq!(shield, Some(Place::OtherShoulder));
    }

    #[test]
    fn the_front_goes_where_it_is_told() {
        for to in [Vec3::new(-0.3, -1.0, 0.0), Vec3::new(0.0, -0.6, 0.8)] {
            let to = to.normalized().unwrap();
            let got = toward(to, Vec3::RIGHT).rotate(Vec3::FORWARD);
            assert!(got.distance(to) < 1e-5, "{got:?}");
        }
    }
}

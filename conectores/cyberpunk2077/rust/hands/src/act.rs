//! A arma na mão do jogador, e os pedidos que não existem como botão. Tudo acontece na thread do jogo.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use mb_vr::math::Quat;

use crate::body::{Fit, PLACE_COUNT, Place, Seen};
use crate::fingers::Body;
use crate::moves::{Action, Item};
use crate::pad::Scheme;
use mb_vr_hands::reload::{Gun, Kind, Layout};

static ITEM: AtomicU8 = AtomicU8::new(0);
static SUPPORTED: AtomicBool = AtomicBool::new(false);
static FIT: [AtomicU32; 2] = [const { AtomicU32::new(1f32.to_bits()) }; 2];
static LEFT_HANDED: AtomicBool = AtomicBool::new(false);
static CAN_DROP: AtomicBool = AtomicBool::new(false);
static ASKED: Mutex<Option<Action>> = Mutex::new(None);

/// O esquema de controle, pela ordem de [`Scheme::ALL`].
static SCHEME: AtomicU8 = AtomicU8::new(Scheme::Alternative as u8);

/// Um esquema que não conhecemos vale como o de fábrica.
pub(crate) fn set_scheme(index: i64) {
    let known = usize::try_from(index).ok().and_then(|i| Scheme::ALL.get(i));
    SCHEME.store(known.copied().unwrap_or_default() as u8, Relaxed);
}

pub(crate) fn scheme() -> Scheme {
    Scheme::ALL
        .get(usize::from(SCHEME.load(Relaxed)))
        .copied()
        .unwrap_or_default()
}

/// Graus por passo de giro. 0 = giro suave.
static TURN_STEP: AtomicU32 = AtomicU32::new(0);
/// Passos que esperam a thread do jogo. Positivo = para a direita.
static TURNS: AtomicI32 = AtomicI32::new(0);

/// Graus que cada toque do analógico gira; 0 = giro suave. Vale na hora.
pub fn set_turn_step(degrees: f32) {
    let sane = if degrees.is_finite() {
        degrees.clamp(0.0, 90.0)
    } else {
        0.0
    };
    TURN_STEP.store(sane.to_bits(), Relaxed);
}

pub(crate) fn turn_step() -> f32 {
    f32::from_bits(TURN_STEP.load(Relaxed))
}

/// Andar para onde a mão do analógico aponta; senão, para onde a pessoa olha. Vale na hora.
static WALK_BY_HAND: AtomicBool = AtomicBool::new(false);

pub fn set_walk_by_hand(on: bool) {
    WALK_BY_HAND.store(on, Relaxed);
}

pub(crate) fn walk_by_hand() -> bool {
    WALK_BY_HAND.load(Relaxed)
}

/// "Até eu guardar", em vez de "enquanto aperto": ver [`mb_vr_hands::hold`]. Vale na hora.
static KEEP: AtomicBool = AtomicBool::new(false);

pub fn set_keep_weapon(on: bool) {
    KEEP.store(on, Relaxed);
}

pub(crate) fn keep_weapon() -> bool {
    KEEP.load(Relaxed)
}

/// As armas de fogo se recarregam com as mãos, por partes; senão, com o gesto simples. Vale na hora.
static MANUAL_RELOAD: AtomicBool = AtomicBool::new(true);

pub fn set_manual_reload(on: bool) {
    MANUAL_RELOAD.store(on, Relaxed);
}

/// A arma de fogo na mão, e o mecanismo dela.
static GUN: Mutex<Option<(Gun, Layout)>> = Mutex::new(None);

pub(crate) fn gun() -> (Gun, Layout) {
    let gun = GUN.lock().unwrap_or_else(PoisonError::into_inner);
    let (mut gun, layout) = gun.unwrap_or_default();
    if !MANUAL_RELOAD.load(Relaxed) {
        gun.kind = Kind::Simple;
    }
    (gun, layout)
}

pub(crate) fn set_gun(gun: Option<(Gun, Layout)>) {
    *GUN.lock().unwrap_or_else(PoisonError::into_inner) = gun;
}

/// As mãos cuidam da recarga agora: o jogo não recarrega sozinho.
static BY_PARTS: AtomicBool = AtomicBool::new(false);
/// Até quando ele pode, porque o botão dele foi apertado, em ms do [`clock`].
static ALLOWED: AtomicU64 = AtomicU64::new(0);
const ALLOWED_MS: u64 = 1000;

pub(crate) fn set_by_parts(on: bool) {
    BY_PARTS.store(on, Relaxed);
}

pub(crate) fn allow_reload() {
    ALLOWED.store(clock() + ALLOWED_MS, Relaxed);
}

/// O jogo não pode recarregar sozinho agora.
pub(crate) fn holds_reload() -> bool {
    BY_PARTS.load(Relaxed) && ALLOWED.load(Relaxed) <= clock()
}

pub(crate) fn turn(steps: i32) {
    TURNS.fetch_add(steps, Relaxed);
}

pub(crate) fn take_turns() -> i32 {
    TURNS.swap(0, Relaxed)
}

/// Ajustes do usuário. Valem na hora.
pub fn set_fit(fit: Fit) {
    let sane = |v: f32| {
        if v.is_finite() {
            v.clamp(0.5, 1.5)
        } else {
            1.0
        }
    };
    for (to, v) in FIT.iter().zip([fit.height, fit.width]) {
        to.store(sane(v).to_bits(), Relaxed);
    }
    LEFT_HANDED.store(fit.left_handed, Relaxed);
    CAN_DROP.store(fit.can_drop, Relaxed);
}

/// Os ajustes de agora.
pub fn fit() -> Fit {
    let [height, width] = [0, 1].map(|i| f32::from_bits(FIT[i].load(Relaxed)));
    Fit {
        height,
        width,
        left_handed: LEFT_HANDED.load(Relaxed),
        can_drop: CAN_DROP.load(Relaxed),
    }
}

/// A outra mão está firmando a arma.
pub(crate) fn supported() -> bool {
    SUPPORTED.load(Relaxed)
}

pub(crate) fn support(on: bool) {
    SUPPORTED.store(on, Relaxed);
}

pub(crate) fn item() -> Item {
    match ITEM.load(Relaxed) {
        1 => Item::Empty,
        2 => Item::Gun,
        3 => Item::Blade,
        4 => Item::Arms,
        _ => Item::Unknown,
    }
}

pub(crate) fn set_item(item: Item) {
    let n = match item {
        Item::Unknown => 0,
        Item::Empty => 1,
        Item::Gun => 2,
        Item::Blade => 3,
        Item::Arms => 4,
    };
    ITEM.store(n, Relaxed);
}

pub(crate) fn holding(item: Item, spot: Spot, supported: bool, left_handed: bool) -> [bool; 2] {
    if spot == Spot::Carrying {
        return [true; 2];
    }
    let weapon = matches!(item, Item::Gun | Item::Blade);
    let other = weapon && supported;
    if left_handed {
        [weapon, other]
    } else {
        [other, weapon]
    }
}

pub use mb_vr_hands::Spot;

static SPOT: AtomicU8 = AtomicU8::new(0);

pub(crate) fn spot() -> Spot {
    Spot::ALL[usize::from(SPOT.load(Relaxed))]
}

/// V está a pé, com as mãos livres e sem menu.
pub fn on_foot() -> bool {
    spot() == Spot::OnFoot
}

pub(crate) fn set_spot(spot: Spot) {
    SPOT.store(spot as u8, Relaxed);
}

/// Num veículo e fora de cena: o jogo prende o olhar ao carro, mas quem olha em volta é o usuário.
static LOOKING: AtomicBool = AtomicBool::new(false);

pub(crate) fn looking() -> bool {
    LOOKING.load(Relaxed)
}

pub(crate) fn set_looking(on: bool) {
    LOOKING.store(on, Relaxed);
}

/// O jogo comanda as mãos: recarga, item em uso, escalada, alguém nos braços.
static BUSY: AtomicBool = AtomicBool::new(false);
/// Um bit por mão que segura o volante ou o guidão.
static STEERING: AtomicU8 = AtomicU8::new(0);

/// O Y que o jogo está recebendo de nós, que segurado abre a roda de armas, e se o analógico direito aponta para algo nela.
static WHEEL: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];
/// Um botão que nós apertamos e até quando, em ms do [`clock`].
static TAP: AtomicU64 = AtomicU64::new(0);
const TAP_MS: u64 = 100;

pub(crate) fn wheel() -> [bool; 2] {
    WHEEL.each_ref().map(|w| w.load(Relaxed))
}

pub(crate) fn set_wheel(held: bool, pointing: bool) {
    WHEEL[0].store(held, Relaxed);
    WHEEL[1].store(pointing, Relaxed);
}

pub(crate) fn tap(button: u16) {
    TAP.store((clock() + TAP_MS) << 16 | u64::from(button), Relaxed);
}

pub(crate) fn tapped() -> u16 {
    let tap = TAP.load(Relaxed);
    if tap >> 16 > clock() { tap as u16 } else { 0 }
}

/// Quando o gatilho foi apertado pela última vez, em ms desde o primeiro uso. 0 = nunca.
static PULLED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn clock() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

pub(crate) fn set_pulled() {
    PULLED.store(clock(), Relaxed);
}

/// Há quantos ms o gatilho foi apertado. Só para o log.
pub(crate) fn pulled_ago() -> Option<u64> {
    let at = PULLED.load(Relaxed);
    (at != 0).then(|| clock().saturating_sub(at))
}

pub(crate) fn busy() -> bool {
    BUSY.load(Relaxed)
}

pub(crate) fn set_busy(on: bool) {
    BUSY.store(on, Relaxed);
}

/// Num veículo: o corpo do jogador a partir da câmera do jogo, sem a cabeça.
static SEAT: Mutex<Option<Quat>> = Mutex::new(None);

/// Veja [`crate::body::Body::yaw`].
static YAW: AtomicU32 = AtomicU32::new(0);

pub(crate) fn yaw() -> f32 {
    f32::from_bits(YAW.load(Relaxed))
}

pub(crate) fn set_yaw(yaw: f32) {
    YAW.store(yaw.to_bits(), Relaxed);
}

static GROUNDED: AtomicBool = AtomicBool::new(false);

/// Com os pés no chão, andando ou parado.
pub(crate) fn grounded() -> bool {
    GROUNDED.load(Relaxed)
}

pub(crate) fn set_grounded(on: bool) {
    GROUNDED.store(on, Relaxed);
}

/// V está de pé no mundo, com o corpo livre: as armas guardadas podem ficar à vista.
static DRESSED: AtomicBool = AtomicBool::new(false);
/// Onde está cada coisa à vista no corpo, no espaço do headset.
static SEEN: Mutex<Seen> = Mutex::new([None; PLACE_COUNT]);

pub(crate) fn dressed() -> bool {
    DRESSED.load(Relaxed)
}

pub(crate) fn set_dressed(on: bool) {
    DRESSED.store(on, Relaxed);
}

pub fn seen() -> Seen {
    *SEEN.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn set_seen(seen: Seen) {
    *SEEN.lock().unwrap_or_else(PoisonError::into_inner) = seen;
}

/// Um bit por lugar do corpo que tem algo, na ordem de [`Place::index`]. 0 = ainda não se sabe.
static STOCK: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_stock(places: impl Iterator<Item = Place>) {
    // A têmpora é do scanner, que está sempre lá: também separa "nada" de "não sei".
    let all = places.chain([Place::Temple]).filter_map(Place::index);
    STOCK.store(all.fold(0, |bits, i| bits | 1 << i), Relaxed);
}

pub(crate) fn stock() -> Option<[bool; PLACE_COUNT]> {
    let bits = STOCK.load(Relaxed);
    (bits != 0).then(|| std::array::from_fn(|i| bits & (1 << i) != 0))
}

pub(crate) fn seat() -> Option<Quat> {
    *SEAT.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn set_seat(seat: Option<Quat>) {
    *SEAT.lock().unwrap_or_else(PoisonError::into_inner) = seat;
}

pub(crate) fn steering() -> [bool; 2] {
    let n = STEERING.load(Relaxed);
    [n & 1 != 0, n & 2 != 0]
}

pub(crate) fn set_steering([left, right]: [bool; 2]) {
    STEERING.store(u8::from(left) | u8::from(right) << 1, Relaxed);
}

/// O que os gestos dizem de cada mão, para os dedos: 4 bits por mão (1 = agarrar, 2 = têmpora, 4 = carrega algo).
static HINTS: AtomicU8 = AtomicU8::new(0);

pub(crate) fn set_hints(body: [Option<Body>; 2], carrying: [bool; 2]) {
    let one = |h: usize| {
        let place = match body[h] {
            None => 0,
            Some(Body::Grip) => 1,
            Some(Body::Temple) => 2,
        };
        place | u8::from(carrying[h]) << 2
    };
    HINTS.store(one(0) | one(1) << 4, Relaxed);
}

/// O que o corpo tem para esta mão, e se ela carrega algo dele.
pub(crate) fn hints(hand: usize) -> (Option<Body>, bool) {
    let n = HINTS.load(Relaxed) >> (4 * hand);
    let body = match n & 3 {
        1 => Some(Body::Grip),
        2 => Some(Body::Temple),
        _ => None,
    };
    (body, n & 4 != 0)
}

/// O pedido que espera, se houver.
pub(crate) fn take() -> Option<Action> {
    ASKED.lock().unwrap_or_else(PoisonError::into_inner).take()
}

pub(crate) fn ask(action: Action) {
    *ASKED.lock().unwrap_or_else(PoisonError::into_inner) = Some(action);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vehicle_is_played_even_with_the_game_camera() {
        for spot in [Spot::Riding, Spot::Driving, Spot::DriverCombat] {
            assert!(spot.playing(false, true) && spot.playing(true, true));
            assert!(!spot.playing(false, false), "modo foto");
        }
        // A pé, a câmera do jogo é uma cena.
        assert!(Spot::OnFoot.playing(true, true) && !Spot::OnFoot.playing(false, true));
        assert!(!Spot::Menu.playing(true, true));
    }

    #[test]
    fn the_reload_button_lets_the_game_reload() {
        assert!(!holds_reload());
        set_by_parts(true);
        assert!(holds_reload());
        allow_reload();
        assert!(!holds_reload());
        ALLOWED.store(0, Relaxed);
        assert!(holds_reload());
        set_by_parts(false);
    }

    #[test]
    fn the_simple_choice_keeps_the_gun_whole() {
        let pistol = Gun {
            id: 1,
            kind: Kind::Pistol,
            ..Gun::default()
        };
        set_gun(Some((pistol, Layout::default())));
        assert_eq!(gun().0.kind, Kind::Pistol);
        set_manual_reload(false);
        let (now, _) = gun();
        assert_eq!((now.id, now.kind), (1, Kind::Simple));
        set_manual_reload(true);
        set_gun(None);
        assert_eq!(gun().0, Gun::default());
    }

    #[test]
    fn every_spot_has_its_number() {
        for (n, spot) in Spot::ALL.into_iter().enumerate() {
            assert_eq!(spot as usize, n);
        }
    }

    #[test]
    fn the_hand_with_the_weapon_is_the_busy_one() {
        let on_foot = |item, supported, left| holding(item, Spot::OnFoot, supported, left);
        assert_eq!(on_foot(Item::Gun, false, false), [false, true]);
        assert_eq!(on_foot(Item::Blade, false, true), [true, false]);
        assert_eq!(on_foot(Item::Gun, true, true), [true, true]);
        assert_eq!(on_foot(Item::Empty, true, false), [false, false]);
        assert_eq!(on_foot(Item::Arms, false, false), [false, false]);
        assert_eq!(
            holding(Item::Empty, Spot::Carrying, false, false),
            [true, true]
        );
    }

    #[test]
    fn without_settings_it_is_right_handed_standing_and_smooth() {
        assert_eq!((fit(), turn_step()), (Fit::default(), 0.0));
        assert!(!fit().left_handed && !fit().can_drop && fit().height == 1.0);
    }
}

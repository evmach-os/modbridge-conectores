//! Morrer com a sala do co-op aberta: o jogo mostra a morte, deixa a mancha de sangue e as almas no chão como sempre, mas o pedido de
//! recarregar, que faz a pessoa nascer na fogueira, espera a sala (`mb-coop`). Enquanto isso, a câmera livre do próprio jogo acompanha
//! um amigo. Sem a sala, nada muda. Os endereços são da 1.15.2 (`docs/MARCAS.md`).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard, Once, PoisonError};

use mb_darksouls3_coop::{Gaze, View};
use mb_loader::hooks::InlineHook;
use mb_loader::keys;
use mb_loader::memory::{Memory, ProcessMemory, module_base};

use crate::world::{self, WORLD_FOLLOWED, WORLD_PLAYER};
use crate::{frame, objects, params};

/// O jogo pede para recarregar o mapa e nascer de novo: liga a marca 8 do `GameMan`. Sem argumentos. Na morte, os eventos do jogo chamam
/// isto uma vez só, uns segundos depois de a vida acabar.
const RELOAD: u64 = 0x4D_1BB0;
const RELOAD_CODE: [u8; 16] = [
    0x48, 0x89, 0x5C, 0x24, 0x10, 0x57, 0x48, 0x83, 0xEC, 0x20, 0xB1, 0x01, 0xE8, 0x3F, 0x70, 0x15,
];
/// Guarda a última fogueira usada, e o mapa dela. (o número do lugar de sentar).
const SET_FIRE: u64 = 0x62_8960;
const SET_FIRE_CODE: [u8; 16] = [
    0x40, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x05, 0x93, 0x22, 0x13, 0x04, 0x8B, 0xD9, 0x89,
];
/// Escolhe o mapa em que a pessoa vai nascer, pela última fogueira. (não usa, -1).
const PICK_MAP: u64 = 0x48_59B0;
const PICK_MAP_CODE: [u8; 15] = [
    0x40, 0x57, 0x48, 0x83, 0xEC, 0x30, 0x48, 0xC7, 0x44, 0x24, 0x20, 0xFE, 0xFF, 0xFF, 0xFF,
];
// No `GameMan`: a última fogueira, o lugar que vale no lugar dela (-1 = nenhum), e a volta que não é a de uma fogueira.
const FIRE: u64 = 0xACC;
const INSTEAD: u64 = 0xAD0;
const ELSEWHERE: u64 = 0xAC4;
/// A versão do mapa que a pessoa vai encontrar ao carregar (-1 = a que está valendo). A viagem do próprio jogo (`0x486A20`) também a grava.
const VERSION: u64 = 0x10;
/// O número do lugar de sentar é o da fogueira mais mil.
const SEAT: u32 = 1000;

/// Quem desenha a cena (`GameRend`), na área, e a classe dele.
const REND: u64 = 0x18;
const REND_TABLE: u64 = 0x27D_9ED0;
/// Qual câmera vale (0 = a do jogo), os controles dela desligados, e a câmera livre.
const REND_MODE: u64 = 0xE0;
const REND_STILL: u64 = 0xE4;
const REND_FREE: u64 = 0xE8;
/// A câmera de agora, na área.
const FIELD_CAMERA: u64 = 0x28;
/// Numa câmera: direita, cima, frente e lugar, de quatro números cada; depois a lente.
const AXES: u64 = 0x10;
const LENS: u64 = 0x50;

/// Ver outro amigo: o botão A, ou a tecla Tab.
const NEXT: u16 = 0x1000;
/// A câmera olha para o amigo, com folga de um corpo.
const SEEN_M: f32 = 4.0;

type Reload = unsafe extern "system" fn(usize) -> usize;
type SetFire = unsafe extern "system" fn(u32);
type PickMap = unsafe extern "system" fn(usize, i32) -> u8;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// A espera de quem morreu.
#[derive(Debug, Default, PartialEq)]
struct Wait {
    hold: bool,
    /// O jogo já pediu para recarregar.
    asked: bool,
    /// A sala já soltou, e o lugar de sentar (`None` = o do jogo).
    free: Option<Option<u32>>,
}

/// O que fazer com um pedido do jogo.
#[derive(Debug, PartialEq)]
enum Then {
    Wait,
    Go(Option<u32>),
}

impl Wait {
    /// O jogo pediu. Só a morte espera: há outros motivos para recarregar.
    fn asked(&mut self, dead: bool) -> Then {
        if let Some(place) = self.free.take() {
            return Then::Go(place.filter(|_| dead));
        }
        if self.hold && dead {
            self.asked = true;
            return Then::Wait;
        }
        Then::Go(None)
    }

    /// A sala soltou. `Some` = o jogo já esperava.
    fn free(&mut self, place: Option<u32>) -> Option<Option<u32>> {
        if std::mem::take(&mut self.asked) {
            return Some(place);
        }
        self.free = Some(place);
        None
    }
}

static WAIT: Mutex<Wait> = Mutex::new(Wait {
    hold: false,
    asked: false,
    free: None,
});
/// A sala soltou quem o jogo já esperava: falta pedir, no quadro dele.
static DUE: Mutex<Option<Option<u32>>> = Mutex::new(None);
static VIEW: Mutex<Option<View>> = Mutex::new(None);
/// A câmera livre está ligada por nós.
static ENGAGED: AtomicBool = AtomicBool::new(false);
/// Nela está a lente do headset.
static IN_VR: AtomicBool = AtomicBool::new(false);
/// Quem o mapa segue por nossa causa; 0 = ninguém.
static FOLLOWED: AtomicU64 = AtomicU64::new(0);
/// O controle da pessoa: os botões e o analógico direito.
static BUTTONS: AtomicU32 = AtomicU32::new(0);
static STICK: AtomicU32 = AtomicU32::new(0);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn dead() -> bool {
    let m = &ProcessMemory;
    let me = objects::get(objects::WORLD).and_then(|w| m.ptr(w + WORLD_PLAYER));
    me.and_then(|chr| world::being(m, chr))
        .is_some_and(|b| b.health[0] <= 0)
}

/// O cemitério tem duas versões no mesmo mapa: a do começo, com o Santuário de Firelink, e a escura, do Campeão Gundyr. Os eventos do jogo
/// deixam a escura valendo assim que a pessoa sai de lá: quem morre em outro mapa e volta numa fogueira dele precisa pedir a versão dela.
fn version(seat: u32) -> Option<i32> {
    match seat.checked_sub(SEAT)? {
        4_001_950..=4_001_952 => Some(40_000_000),
        4_001_953..=4_001_954 => Some(40_000_010),
        _ => None,
    }
}

/// Na linha de execução do jogo.
fn reload(place: Option<u32>) -> usize {
    crate::beaten::forget();
    let away = || {
        let game = objects::get(objects::GAME)?;
        ProcessMemory.array::<1>(game + ELSEWHERE)
    };
    // SAFETY: as três funções foram conferidas em `start`, e isto roda na linha de execução do jogo, onde ele mesmo as chama.
    unsafe {
        // Só muda a fogueira de quem ia nascer numa: a volta do mundo de outro tem lugar próprio.
        if let Some(seat) = place.filter(|_| away() == Some([0])) {
            let at = |f: u64| (module_base() + f) as usize;
            std::mem::transmute::<usize, SetFire>(at(SET_FIRE))(seat);
            std::mem::transmute::<usize, PickMap>(at(PICK_MAP))(0, -1);
            if let Some((game, version)) = objects::get(objects::GAME).zip(version(seat)) {
                ProcessMemory.write(game + VERSION, &version.to_le_bytes());
            }
        }
        std::mem::transmute::<usize, Reload>(ORIGINAL.load(Acquire))(0)
    }
}

/// Para quem testa: vai para esta fogueira, como na volta de uma morte. Na linha de execução do jogo.
#[cfg(debug_assertions)]
pub fn travel(fire: u32) -> String {
    if !ready() {
        return "esta versão do jogo é outra".into();
    }
    format!("{}", reload(Some(fire + SEAT)))
}

unsafe extern "system" fn asked(_: usize) -> usize {
    let dead = dead();
    let then = lock(&WAIT).asked(dead);
    tracing::info!("o jogo pediu para recarregar: morto = {dead}, {then:?}");
    match then {
        Then::Wait => 0,
        Then::Go(place) => reload(place),
    }
}

fn start() -> Result<(), String> {
    let at = |f: u64| module_base() + f;
    if ProcessMemory.array(at(RELOAD)) != Some(RELOAD_CODE)
        || ProcessMemory.array(at(SET_FIRE)) != Some(SET_FIRE_CODE)
        || ProcessMemory.array(at(PICK_MAP)) != Some(PICK_MAP_CODE)
    {
        return Err("esta versão do jogo é outra".into());
    }
    // SAFETY: função conferida pelo começo; ela não usa argumentos, e quem a chama não usa a resposta.
    unsafe {
        InlineHook::new(at(RELOAD) as usize, asked as Reload as usize).and_then(|mut hook| {
            ORIGINAL.store(hook.trampoline(), Release);
            hook.install().inspect_err(|_| ORIGINAL.store(0, Release))?;
            std::mem::forget(hook);
            Ok(())
        })
    }
    .map_err(|e| e.to_string())
}

/// Dá para segurar a volta de quem morre? Liga o gancho na primeira vez.
pub fn ready() -> bool {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if let Err(e) = start() {
            tracing::warn!("quem morrer no co-op volta sozinho, como no jogo: {e}");
        }
    });
    ORIGINAL.load(Acquire) != 0
}

/// Também limpa o que sobrou da morte anterior.
pub fn hold(on: bool) {
    let on = on && ready();
    let left = {
        let mut wait = lock(&WAIT);
        let left = std::mem::take(&mut wait.asked);
        *wait = Wait {
            hold: on,
            ..Wait::default()
        };
        left
    };
    // Ninguém fica preso na morte.
    if left {
        go(None);
    }
}

/// No próximo quadro do jogo, que só para enquanto carrega.
fn go(place: Option<u32>) {
    *lock(&DUE) = Some(place);
    let _ = each_frame();
}

pub fn each_frame() -> Result<(), String> {
    let table = objects::creator().ok_or("o jogo ainda não abriu")?;
    frame::each(table, film).inspect_err(|e| tracing::warn!("não entrei no quadro do jogo: {e}"))
}

/// O lugar que veio da sala: só uma fogueira que este jogo tem.
fn seat(place: &str, fires: impl FnOnce() -> Vec<u32>) -> Option<u32> {
    let seat: u32 = place.parse().ok()?;
    let fire = seat.checked_sub(SEAT)?;
    fires().contains(&fire).then_some(seat)
}

pub fn release(place: &str) {
    let fires = || {
        let all = objects::get(objects::PARAMS).and_then(|p| params::bonfires(&ProcessMemory, p));
        all.unwrap_or_default().iter().map(|f| f.entity).collect()
    };
    let to = seat(place, fires);
    if to.is_none() && !place.is_empty() {
        tracing::warn!("o jogo não tem a fogueira {place:?}: a pessoa volta na dela");
    }
    let now = lock(&WAIT).free(to);
    if let Some(to) = now {
        go(to);
    }
}

fn home_in<M: Memory>(m: &M, game: u64) -> Option<String> {
    let instead = m.u32(game + INSTEAD)?;
    let seat = if instead as i32 >= 0 {
        instead
    } else {
        m.u32(game + FIRE)?
    };
    (seat as i32 > 0).then(|| seat.to_string())
}

/// Onde a pessoa nasceria agora.
pub fn home() -> Option<String> {
    home_in(&ProcessMemory, objects::get(objects::GAME)?)
}

/// A fogueira em que ela está sentada.
pub fn resting() -> Option<String> {
    let seat = ProcessMemory.u32(objects::get(objects::GAME)? + FIRE)?;
    (seat as i32 > 0).then(|| seat.to_string())
}

// ---- a câmera

pub fn watch(view: Option<View>) {
    *lock(&VIEW) = view;
    if view.is_some() {
        let _ = each_frame();
    }
}

/// Direita, cima, frente e lugar, como o jogo guarda: `cima x frente = direita`.
fn axes(view: View) -> Option<[u8; 64]> {
    let [right, up, ahead] = view.axes()?;
    let rows = [(right, 0.0), (up, 0.0), (ahead, 0.0), (view.eye, 1.0f32)];
    let mut all = [0; 64];
    let numbers = rows.iter().flat_map(|(v, w)| [v[0], v[1], v[2], *w]);
    for (to, v) in all.as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
        *to = v.to_le_bytes();
    }
    Some(all)
}

/// O jogo mostra os pedaços do mapa perto da pessoa, e o corpo dela ficou onde caiu. Ele tem um lugar para dizer que outro personagem é o
/// seguido: enquanto ela assiste, é o amigo.
fn follow<M: Memory>(m: &M, world: u64, friend: Option<u64>) -> Option<(u64, [u8; 8])> {
    let now = m.u64(world + WORLD_FOLLOWED)?;
    let ours = FOLLOWED.load(Acquire);
    // Não é nosso: o próprio jogo está seguindo alguém.
    if now != 0 && now != ours {
        return None;
    }
    let to = friend.unwrap_or(0);
    FOLLOWED.store(to, Release);
    (now != to).then(|| (world + WORLD_FOLLOWED, to.to_le_bytes()))
}

/// O amigo que a câmera mostra.
fn seen(m: &ProcessMemory, world: u64, view: View) -> Option<u64> {
    let near = |chr: &u64| {
        world::where_is(m, *chr).is_some_and(|at| world::distance(at, view.look) < SEEN_M)
    };
    let all = world::friends(m, world);
    // Um pulo dele, à frente da câmera, não devolve o mapa a quem caiu.
    let still = |chr: &&u64| **chr == FOLLOWED.load(Acquire);
    let near = all.iter().find(|chr| near(chr));
    near.or_else(|| all.iter().find(still)).copied()
}

/// A cada quadro do jogo: solta quem pode voltar, e a câmera livre fica onde a sala diz.
fn film() {
    let due = lock(&DUE).take();
    if let Some(place) = due
        && dead()
    {
        reload(place);
    }
    let view = *lock(&VIEW);
    let m = &ProcessMemory;
    // Quem caiu e assiste ao amigo vê pela câmera da sala.
    let eyes = (view.is_none())
        .then(|| crate::vr::camera(m, m.ptr(objects::get(objects::FIELD)? + FIELD_CAMERA)?))
        .flatten();
    if view.is_none() && eyes.is_none() && !ENGAGED.load(Acquire) {
        return;
    }
    if let Some(world) = objects::get(objects::WORLD)
        && let Some((at, who)) = follow(m, world, view.and_then(|v| seen(m, world, v)))
    {
        m.write(at, &who);
    }
    let done = (|| {
        let field = objects::get(objects::FIELD)?;
        let rend = m.ptr(field + REND)?;
        (m.ptr(rend) == Some(module_base() + REND_TABLE)).then_some(())?;
        let Some(axes) = view.and_then(axes).or(eyes.map(|e| e.axes)) else {
            m.write(rend + REND_MODE, &[0; 8]);
            ENGAGED.store(false, Release);
            IN_VR.store(false, Release);
            return Some(());
        };
        let free = m.ptr(rend + REND_FREE)?;
        let was_vr = IN_VR.swap(eyes.is_some(), AcqRel);
        if let Some(eyes) = eyes {
            m.write(free + LENS, &eyes.lens);
        } else if was_vr || !ENGAGED.load(Acquire) || m.u32(rend + REND_MODE) == Some(0) {
            let lens = m.array::<16>(m.ptr(field + FIELD_CAMERA)? + LENS)?;
            m.write(free + LENS, &lens);
        }
        m.write(free + AXES, &axes);
        m.write(rend + REND_STILL, &1i32.to_le_bytes());
        m.write(rend + REND_MODE, &1i32.to_le_bytes());
        ENGAGED.store(true, Release);
        Some(())
    })();
    // Carregando: o jogo refaz a cena, já com a câmera dele.
    if done.is_none() && view.is_none() {
        ENGAGED.store(false, Release);
    }
}

/// A câmera que está na tela: a do jogo, ou a de quem assiste.
pub fn camera(m: &ProcessMemory, field: u64) -> Option<u64> {
    if ENGAGED.load(Acquire) {
        return m.ptr(m.ptr(field + REND)? + REND_FREE);
    }
    m.ptr(field + FIELD_CAMERA)
}

// ---- os controles

/// O que o controle de verdade diz agora.
pub fn pad(buttons: u16, right: [i16; 2]) {
    BUTTONS.store(buttons.into(), Release);
    let [x, y] = right.map(|v| u32::from(v as u16));
    STICK.store(x | y << 16, Release);
}

pub fn gaze() -> Gaze {
    let next = BUTTONS.load(Acquire) & u32::from(NEXT) != 0 || keys::pressed(keys::TAB);
    let stick = STICK.load(Acquire);
    Gaze::read([stick as u16, (stick >> 16) as u16].map(|v| v as i16), next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_loader::fake::{BASE, Fake};

    #[test]
    fn only_a_death_in_the_room_waits() {
        let mut w = Wait::default();
        assert_eq!(w.asked(true), Then::Go(None), "sem sala, o jogo de sempre");
        w.hold = true;
        assert_eq!(w.asked(false), Then::Go(None), "não é a morte");
        assert_eq!(w.asked(true), Then::Wait);
        assert_eq!(w.free(Some(7)), Some(Some(7)));
        // A sala soltou antes de o jogo pedir.
        assert_eq!(w.free(Some(8)), None);
        assert_eq!(w.asked(true), Then::Go(Some(8)));
        assert_eq!(w.asked(true), Then::Wait, "vale uma vez");
    }

    #[test]
    fn a_fogueira_do_cemiterio_pede_a_versao_dela() {
        for clear in [4_002_950, 4_002_951, 4_002_952] {
            assert_eq!(version(clear), Some(40_000_000));
        }
        for dark in [4_002_953, 4_002_954] {
            assert_eq!(version(dark), Some(40_000_010));
        }
        for other in [0, 999, 3_202_951, 4_001_951, 4_002_955] {
            assert_eq!(version(other), None);
        }
    }

    #[test]
    fn only_a_bonfire_of_this_game_is_a_place() {
        let fires = || vec![4_001_951];
        assert_eq!(seat("4002951", fires), Some(4_002_951));
        for bad in ["", "4001951", "x", "-1", "5", "99999999999"] {
            assert_eq!(seat(bad, fires), None, "{bad}");
        }
    }

    #[test]
    fn home_is_the_last_fire_or_what_the_game_put_instead() {
        let m = Fake::new(0x1000);
        m.number(BASE + INSTEAD, -1);
        assert_eq!(home_in(&m, BASE), None);
        m.number(BASE + FIRE, 4_002_951);
        assert_eq!(home_in(&m, BASE).as_deref(), Some("4002951"));
        m.number(BASE + INSTEAD, 3_002_950);
        assert_eq!(home_in(&m, BASE).as_deref(), Some("3002950"));
    }

    #[test]
    fn the_map_follows_the_friend_and_comes_back() {
        let m = Fake::new(0x1000);
        let at = BASE + WORLD_FOLLOWED;
        let who = |chr: u64| Some((at, chr.to_le_bytes()));
        assert_eq!(follow(&m, BASE, None), None);
        assert_eq!(follow(&m, BASE, Some(0x70)), who(0x70));
        m.pointer(at, 0x70);
        assert_eq!(follow(&m, BASE, Some(0x70)), None);
        assert_eq!(follow(&m, BASE, None), who(0));
        m.pointer(at, 0x99);
        assert_eq!(follow(&m, BASE, Some(0x70)), None, "é do jogo");
        assert_eq!(follow(&m, BASE, None), None);
    }

    #[test]
    fn the_camera_looks_at_the_friend() {
        let view = View {
            eye: [1.0, 2.0, -4.0],
            look: [1.0, 2.0, 0.0],
        };
        let all = axes(view).unwrap();
        let row = |i: usize| {
            [0, 1, 2, 3].map(|j| {
                let at = (i * 4 + j) * 4;
                f32::from_le_bytes(all[at..at + 4].try_into().unwrap())
            })
        };
        assert_eq!(row(0), [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(row(1), [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(row(2), [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(row(3), [1.0, 2.0, -4.0, 1.0]);
        let same = View {
            eye: [0.0; 3],
            look: [0.0; 3],
        };
        assert_eq!(axes(same), None);
    }
}

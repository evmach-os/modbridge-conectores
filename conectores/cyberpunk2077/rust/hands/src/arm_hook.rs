//! O gancho na pose: antes de o jogo copiar a pose animada para o esqueleto do jogador, os braços vão até as mãos.
//!
//! A função roda para todos os esqueletos, em várias threads, milhares de vezes por segundo. Os que não são do jogador saem
//! na primeira comparação.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_rtti::memory::{ProcessMemory, module_base};
use mb_loader::hooks::{HookError, InlineHook};
use mb_vr::body::{BODY, Part};
use mb_vr::hands::{HANDS, WORLD, WorldView};
use mb_vr::head::FOLLOWING;
use mb_vr::math::{Pose, Quat, Vec3};
use mb_vr::{HandInput, InputState};
use mb_vr_hands::arm::{Body, How, both_hold, follow, follow_free, on_foot};
use mb_vr_hands::gait::{Gait, Ground, Under, step_to};
use mb_vr_hands::limb::{Bone, Limb, mix, model, put};
use mb_vr_hands::person::{Person, swivel};
use mb_vr_hands::skeleton::{Skeleton, TOUCHED, name};
use mb_vr_hands::stance::Kept;

use crate::fingers::{Context, Live, Thing};
use crate::hand::Hand;
use crate::layout::{self, Layout};
use crate::moves::Item;
use crate::torso::{self, Torso};
use crate::worn::{BONES as CARRIERS, Bone as Carrier};
use crate::{act, aim_hook, person};

type Apply = extern "system-unwind" fn(*mut u8, *mut u8, *mut u8, u32) -> usize;

/// Esqueleto do jogo: ossos pai em `+0x40`, nomes em `+0x50` e quantidade em `+0x5C`. Ele fica em `+0x40` do grafo.
const RIG: usize = 0x40;
const PARENTS: usize = 0x40;
const NAMES: usize = 0x50;
const COUNT: usize = 0x5C;
/// Pose de repouso, contada a partir do corpo, e a quantidade de ossos dela.
const REST: usize = 0x60;
const REST_COUNT: usize = 0x6C;
/// Pose animada: os ossos ficam em `+0x30`.
const BONES: usize = 0x30;
const RETRY: Duration = Duration::from_secs(2);

static ENABLED: AtomicBool = AtomicBool::new(false);
/// Só para comparar no console de desenvolvimento.
pub static TORSO: AtomicBool = AtomicBool::new(true);
/// Com arma, o tronco e os braços ficam na postura de mãos vazias. Falso só para comparar.
pub static STANCE: AtomicBool = AtomicBool::new(true);
/// As pernas são nossas, e o quadril segue a cabeça. Falso só para comparar.
pub static GAIT: AtomicBool = AtomicBool::new(true);
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static INSTALLED: Mutex<Option<(u64, InlineHook)>> = Mutex::new(None);

/// Esqueletos que já vimos e não são o do jogador, pela marca de cada um.
static OTHERS: [AtomicU64; 256] = [const { AtomicU64::new(0) }; 256];
/// O do jogador. Nunca é liberado; há poucos, e cada um só é guardado uma vez.
static PLAYER: AtomicPtr<Known> = AtomicPtr::new(std::ptr::null_mut());
static FOUND: AtomicU32 = AtomicU32::new(0);

static MOVED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU32 = AtomicU32::new(0);
static PANICS: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
struct Known {
    mark: u64,
    skeleton: Skeleton,
    /// `None` = coluna que não conhecemos: o tronco é o da animação.
    torso: Option<Torso>,
    /// Esquerda e direita. `None` = sem dedos ou sem pose de repouso: de mãos vazias, os braços são os da animação.
    hands: Option<[Hand; 2]>,
    /// Os ossos das armas à vista, para destros e canhotos.
    carriers: Option<[[usize; CARRIERS]; 2]>,
}

/// Até onde um braço livre chegou, no mundo do jogo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reach {
    /// Onde o pulso devia estar, e onde foi desenhado.
    pub wanted: Vec3,
    pub drawn: Vec3,
    /// A ponta do indicador, como em [`crate::index_tips`].
    pub tip: Vec3,
}

/// Veja [`crate::reaches`].
pub fn reaches() -> [Option<Reach>; 2] {
    let free = FREE.lock().unwrap_or_else(PoisonError::into_inner);
    let fresh = free.at.is_some_and(|t| t.elapsed() < FRESH) && ENABLED.load(Relaxed);
    if fresh { free.reach } else { [None; 2] }
}

/// As mãos livres ao longo do tempo.
struct Free {
    hands: [Live; 2],
    /// Onde cada controle foi visto por último: some devagar dali.
    seen: [Option<Pose>; 2],
    /// A outra mão está junto da arma.
    near: bool,
    /// O corpo a partir da câmera do jogo, num veículo.
    seat: Option<Quat>,
    /// Quanto o cano segue a mão, e não a animação.
    level: f32,
    /// Quanto do recuo do tronco já vale.
    settled: f32,
    /// A postura de mãos vazias, e quanto dela vale agora. `None` = ainda não foi vista.
    kept: Kept<11>,
    /// O quadril embaixo da cabeça, e os pés.
    under: Under,
    gait: Gait,
    /// Quanto de cada cotovelo visto vale: nada enquanto o jogo tem as mãos.
    elbows: [f32; 2],
    /// A última câmera e as últimas mãos, e há quantas poses elas não mudam.
    last: Option<(WorldView, InputState)>,
    missed: u32,
    tips: [Option<(Vec3, bool)>; 2],
    reach: [Option<Reach>; 2],
    at: Option<Instant>,
}

static FREE: Mutex<Free> = Mutex::new(Free::new());
/// Quais toques o headset já informou, um bit por lugar de [`touches`].
static TOUCHES: AtomicU32 = AtomicU32::new(0);
static LOOSE: AtomicU64 = AtomicU64::new(0);
/// Poses em que o braço não chegou ao controle, e a maior falta, em milímetros.
static SHORT: AtomicU64 = AtomicU64::new(0);
/// O peso de cada parte da pessoa na última pose, em centésimos: tronco, quadril, cotovelos e pés.
static SEEN: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
static LACKING: AtomicU32 = AtomicU32::new(0);
/// O maior recuo do tronco, em milímetros.
static BACK: AtomicU32 = AtomicU32::new(0);
/// O corpo num veículo é lido 10 vezes por segundo: em quanto tempo ele alcança a leitura, em segundos.
const SEAT: f32 = 0.15;
/// Da animação à mão, e de volta, quando o jogo a pega para uma recarga.
const LEVEL: f32 = 0.15;
/// Do tronco da animação ao recuado, quando o VR liga ou uma cena acaba.
const SETTLE: f32 = 0.2;
/// Poses seguidas sem notícia da câmera ou das mãos antes de desistir.
const HELD_OVER: u32 = 30;
/// Uma ponta mais velha que isto já não vale.
const FRESH: Duration = Duration::from_millis(100);
/// Distância entre as mãos para a outra ir para a arma, e para sair dela.
const JOIN: f32 = 0.2;
const LEAVE: f32 = 0.28;

impl Free {
    const fn new() -> Self {
        Self {
            hands: [Live::new(); 2],
            seen: [None; 2],
            near: false,
            seat: None,
            level: 0.0,
            settled: 0.0,
            kept: Kept::new(),
            under: Under::new(),
            gait: Gait::new(),
            elbows: [0.0; 2],
            last: None,
            missed: 0,
            tips: [None; 2],
            reach: [None; 2],
            at: None,
        }
    }

    /// A câmera e as mãos de agora. Uma travada do jogo as deixa velhas por um instante: sem repetir as últimas, o tronco
    /// voltaria ao lugar dele por um quadro, por dentro do rosto.
    fn latest(&mut self, news: Option<(WorldView, InputState)>) -> Option<(WorldView, InputState)> {
        match news {
            Some(_) => (self.last, self.missed) = (news, 0),
            None => self.missed = self.missed.saturating_add(1),
        }
        self.last.filter(|_| self.missed <= HELD_OVER)
    }
}

const PLACES: [&str; 5] = ["gatilho", "A/X", "B/Y", "analógico", "apoio"];

fn touches(input: &InputState) -> u32 {
    let of = |h: &HandInput| {
        let t = h.touch;
        [t.trigger, t.primary, t.secondary, t.stick, t.thumbrest]
    };
    let seen = |i: usize| input.hands.iter().any(|h| of(h)[i]);
    (0..PLACES.len()).fold(0, |n, i| n | u32::from(seen(i)) << i)
}

/// Veja [`crate::index_tips`].
pub fn index_tips() -> [Option<(Vec3, bool)>; 2] {
    let free = FREE.lock().unwrap_or_else(PoisonError::into_inner);
    let fresh = free.at.is_some_and(|t| t.elapsed() < FRESH) && ENABLED.load(Relaxed);
    if fresh { free.tips } else { [None; 2] }
}

/// Liga os braços. Em erro nada muda no jogo. Repetir não faz mal.
pub fn turn_on() -> Result<(), String> {
    if ENABLED.load(SeqCst) {
        return Ok(());
    }
    let base = module_base();
    let layout = layout::verify_arm(&ProcessMemory, base)?;
    // SAFETY: `verify_arm` conferiu cada byte da função.
    unsafe { install(base, layout) }
}

/// Desliga e devolve o código original. Mesmo com erro, os braços já são os do jogo.
pub fn turn_off() -> Result<(), String> {
    ENABLED.store(false, SeqCst);
    let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    let Some((_, hook)) = installed.as_mut() else {
        return Ok(());
    };
    // SAFETY: o executável do jogo nunca é descarregado.
    retry(|| unsafe { hook.uninstall() })
        .map_err(|e| format!("os braços voltaram ao normal, mas o gancho ficou no lugar: {e}"))
}

/// O corpo da pessoa na última pose, para o diagnóstico.
fn body_seen() -> String {
    let [torso, hips, elbows, feet] = [0, 1, 2, 3].map(|i| SEEN[i].load(Relaxed));
    if torso + hips + elbows + feet == 0 {
        return "pelas contas do ModBridge".into();
    }
    format!("visto (tronco {torso}%, quadril {hips}%, cotovelos {elbows}%, pés {feet}%)")
}

pub fn summary() -> String {
    // SAFETY: nunca liberado.
    let (bones, mirror) = unsafe { PLAYER.load(Acquire).as_ref() }
        .map_or((0, false), |k| (k.skeleton.count, k.skeleton.can_mirror()));
    let seen = TOUCHES.load(Relaxed);
    let places: Vec<_> = (0..PLACES.len())
        .filter(|i| seen & 1 << i != 0)
        .map(|i| PLACES[i])
        .collect();
    format!(
        "braços: {} poses levadas às mãos ({} de mão livre, {} com o braço curto, faltando até {} cm), tronco recuado até {} cm, {} recusadas, toques já vistos: {}, {} esqueletos do jogador ({bones} ossos), arma na mão {}, corpo da pessoa {}, {} falhas",
        MOVED.load(Relaxed),
        LOOSE.load(Relaxed),
        SHORT.load(Relaxed),
        LACKING.load(Relaxed) / 10,
        BACK.load(Relaxed) / 10,
        REFUSED.load(Relaxed),
        if places.is_empty() {
            "nenhum".into()
        } else {
            places.join(", ")
        },
        FOUND.load(Relaxed),
        match (act::fit().left_handed, mirror) {
            (false, _) => "direita",
            (true, true) => "esquerda",
            (true, false) => "esquerda (sem espelhar: faltam ossos)",
        },
        body_seen(),
        PANICS.load(Relaxed)
    )
}

/// # Safety
/// `layout.pose` é, em `base`, uma função com a assinatura de [`Layout::pose`] até o processo acabar.
#[doc(hidden)]
pub unsafe fn install(base: u64, layout: &'static Layout) -> Result<(), String> {
    let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    let failed = |e| format!("não liguei os braços: {e}");
    if installed.as_ref().is_none_or(|(b, _)| *b != base) {
        let target = (base + u64::from(layout.pose.rva)) as usize;
        // SAFETY: contrato desta função.
        let hook = unsafe { InlineHook::new(target, apply as *const () as usize) };
        *installed = Some((base, hook.map_err(failed)?));
    }
    let (_, hook) = installed.as_mut().expect("preparado acima");
    ORIGINAL.store(hook.trampoline(), SeqCst);
    MOVED.store(0, Relaxed);
    LOOSE.store(0, Relaxed);
    SHORT.store(0, Relaxed);
    LACKING.store(0, Relaxed);
    BACK.store(0, Relaxed);
    REFUSED.store(0, Relaxed);
    PANICS.store(0, Relaxed);
    // SAFETY: o trampolim já está guardado, e esta biblioteca nunca é descarregada.
    retry(|| unsafe { hook.install() }).map_err(failed)?;
    ENABLED.store(true, SeqCst);
    Ok(())
}

fn retry(mut f: impl FnMut() -> Result<(), HookError>) -> Result<(), HookError> {
    let start = Instant::now();
    loop {
        match f() {
            Err(HookError::Busy(_)) if start.elapsed() < RETRY => {
                std::thread::sleep(Duration::from_millis(2));
            }
            r => return r,
        }
    }
}

extern "system-unwind" fn apply(
    graph: *mut u8,
    context: *mut u8,
    pose: *mut u8,
    lod: u32,
) -> usize {
    let mut undo = None;
    if ENABLED.load(Acquire) {
        match catch_unwind(AssertUnwindSafe(|| arms(graph, pose))) {
            Ok(done) => undo = done,
            Err(_) => {
                PANICS.fetch_add(1, Relaxed);
                ENABLED.store(false, SeqCst);
            }
        }
    }
    #[cfg(debug_assertions)]
    // SAFETY: o mesmo campo que `arms` leu; a pose vive até o fim desta chamada.
    unsafe {
        crate::record::after(pose.add(BONES).cast::<*const Bone>().read());
    }
    // SAFETY: o trampolim da função original, com a mesma assinatura.
    let original: Apply = unsafe { std::mem::transmute(ORIGINAL.load(Relaxed)) };
    let result = original(graph, context, pose, lod);
    if let Some(undo) = undo {
        undo.restore();
    }
    result
}

/// A pose animada volta a ser a do jogo depois da cópia: se ele a reaproveitar, não vê os nossos braços.
struct Undo {
    bones: *mut Bone,
    saved: [Option<(usize, Bone)>; TOUCHED + torso::MOVED],
}

impl Undo {
    fn restore(self) {
        for (i, bone) in self.saved.into_iter().flatten() {
            // SAFETY: a mesma pose, na mesma chamada; os índices foram conferidos em `Skeleton::find`.
            unsafe { *self.bones.add(i) = bone };
        }
    }
}

fn arms(graph: *mut u8, pose: *mut u8) -> Option<Undo> {
    // SAFETY: a função original, conferida byte a byte, lê estes mesmos campos.
    let (rig, bones) = unsafe {
        (
            graph.add(RIG).cast::<*mut u8>().read(),
            pose.add(BONES).cast::<*mut Bone>().read(),
        )
    };
    if rig.is_null() || bones.is_null() || !bones.is_aligned() {
        return None;
    }
    // SAFETY: um esqueleto vivo do jogo: `animRig`, com os campos na posição que o sistema de tipos dele informa.
    let (parents, names, count) = unsafe {
        (
            rig.add(PARENTS).cast::<*const i16>().read(),
            rig.add(NAMES).cast::<*const u64>().read(),
            rig.add(COUNT).cast::<u32>().read() as usize,
        )
    };
    if parents.is_null() || names.is_null() || !(8..=2048).contains(&count) {
        return None;
    }
    // SAFETY: as duas listas têm um item por osso.
    let (names, parents) = unsafe {
        (
            std::slice::from_raw_parts(names, count),
            std::slice::from_raw_parts(parents, count),
        )
    };
    let Known {
        skeleton,
        torso,
        hands,
        carriers,
        ..
    } = player(rig, names, parents)?;
    let torso = torso.filter(|_| TORSO.load(Relaxed));
    let mut free = FREE.lock().unwrap_or_else(PoisonError::into_inner);
    let news = FOLLOWING.read().and(WORLD.read().zip(HANDS.read()));
    let Some((mut view, input)) = free.latest(news) else {
        *free = Free::new();
        return None;
    };
    TOUCHES.fetch_or(touches(&input), Relaxed);
    let now = Instant::now();
    let dt = free.at.map_or(0.0, |t| (now - t).as_secs_f32()).min(0.1);
    // Num banco o corpo olha para a frente do veículo, e a câmera gira à parte. Sem saber dele, os braços são os da animação.
    let mut yaw = 0.0;
    let turn = if act::spot().in_vehicle() {
        let Some(new) = act::seat() else {
            *free = Free::new();
            return None;
        };
        let seat = free
            .seat
            .map_or(new, |old| mix(old, new, (dt / SEAT).min(1.0)));
        free.seat = Some(seat);
        view.aim * seat
    } else {
        free.seat = None;
        // O corpo segue a pessoa que se vira na sala. As contas são feitas como se V já estivesse virado; o quadril gira no fim.
        if torso.is_some() {
            yaw = act::yaw();
            view.aim = Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), yaw) * view.aim;
        }
        on_foot(&view)
    };
    // O tronco não entra aqui: o corpo dos gestos já gira com ele, e `yaw` vem dali.
    let seen = BODY.read();
    let to_body = match free.seat {
        Some(seat) => seat.conjugate(),
        None => Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), -yaw),
    };
    let person = seen.map(|b| Person::new(&b, &crate::axes(), to_body));
    let (item, fit) = (free.kept.holds(act::item(), dt), act::fit());
    let armed = usize::from(!fit.left_handed);
    // O implante é o próprio braço: cada mão segue o seu controle, como de mãos vazias.
    let weapon = matches!(item, Item::Gun | Item::Blade);
    // SAFETY: a pose tem um osso por item do esqueleto, e só esta thread mexe nela durante a chamada.
    let pose = unsafe { std::slice::from_raw_parts_mut(bones, count) };

    #[cfg(debug_assertions)]
    crate::record::before(pose, names, parents, rest(rig, count), &view, turn);

    // De quem é cada mão.
    let [left, right] = [0, 1].map(|h| input.hands[h].grip.map(|g| g.pose.position));
    let apart = left.zip(right).map(|(l, r)| l.distance(r));
    let limit = if free.near { LEAVE } else { JOIN };
    free.near = apart.is_some_and(|d| d < limit);
    let helping = weapon && (free.near || act::supported()) && both_hold(pose, parents, &skeleton);
    let steering = act::steering();
    let things = near();
    let level = f32::from(u8::from(item == Item::Gun && !act::busy()));
    free.level += (level - free.level).clamp(-dt / LEVEL, dt / LEVEL);
    let how = How {
        left_handed: fit.left_handed,
        mirror: skeleton.can_mirror(),
        body: turn,
        level: free.level,
        axes: crate::axes(),
    };
    let drawn = [0, 1].map(|h| {
        let (body, carrying) = act::hints(h);
        let context = Context {
            // Sem saber da mão, ela fica com o jogo.
            animated: act::busy() || hands.is_none(),
            // Algo que não é arma, como um objeto de missão, ocupa as duas.
            holding: steering[h]
                || item == Item::Unknown
                || if h == armed { weapon } else { helping },
            carrying,
            body,
            thing: things[h],
        };
        let hand = &input.hands[h];
        if let (Some(grip), Some(aim)) = (hand.grip, hand.aim) {
            free.seen[h] = Some(Pose::new(grip.pose.position, aim.rotation));
        }
        free.hands[h].step(now, hand, &context)
    });
    free.tips = [None; 2];
    free.reach = [None; 2];
    free.at = Some(now);
    if torso.is_none() && !weapon && drawn.iter().all(|d| d.follow <= 0.0) {
        return None;
    }

    free.settled = (free.settled + dt / SETTLE).min(1.0);
    let spine = torso.iter().flat_map(|t| t.touched());
    let mut touched = skeleton.touched().chain(spine);
    let undo = Undo {
        bones,
        saved: std::array::from_fn(|_| touched.next().map(|i| (i, pose[i]))),
    };
    let on_foot_now = act::spot() == act::Spot::OnFoot;
    let mut move_all = || {
        let lens = model(pose, parents, skeleton.camera)?;
        let camera = lens.position;
        let mut limbs = match &torso {
            Some(torso) => torso.limbs(pose, &skeleton.arms),
            None => skeleton.arms.map(|a| Limb::new(pose, a, None)),
        };
        if let Some(torso) = &torso {
            let arms = &skeleton.arms;
            // A animação com arma inclina o tronco para trás: o peito vem para o rosto, e o braço nasce de outro lugar.
            let ours = on_foot_now && STANCE.load(Relaxed);
            let empty = ours && item == Item::Empty && !act::busy();
            let now = torso.stance(pose, arms);
            let kept = free
                .kept
                .step(&now, empty, ours && (weapon || item == Item::Arms), dt);
            if let Some((stance, weight)) = kept.filter(|_| on_foot_now) {
                limbs = torso.stand(pose, parents, arms, &stance, weight)?;
            }
        }
        if let Some(torso) = &torso {
            let body = Body::new(pose, parents, &skeleton, &view, &crate::axes(), turn)?;
            let eye = body.eye(&view);
            let arms = &skeleton.arms;
            let room = match act::spot().in_vehicle() {
                true => person::SEATED,
                false => person::ROOM,
            };
            // Num banco, só os braços da pessoa valem.
            let person = person.filter(|_| on_foot_now && GAIT.load(Relaxed));
            let spine = person.map_or(Part::default(), |p| p.spine);
            let legs = torso.stand_on(pose, parents);
            let animated = legs.and_then(|(hip, legs)| {
                let feet = legs.map(|l| model(pose, parents, l[2]));
                Some(([feet[0]?, feet[1]?], hip))
            });
            let ground = Ground {
                origin: body.outside(Vec3::new(0.0, 0.0, 0.0)),
                turn,
            };
            let ours = on_foot_now && GAIT.load(Relaxed);
            if on_foot_now {
                let by = match ours {
                    true => {
                        let need = torso.need(pose, parents, eye, room)?;
                        let by = free.under.step(need, camera.z - eye.z, &ground, dt);
                        let (neck, hip) = torso.ends(pose, parents)?;
                        person.map_or(by, |p| p.hip(by, need, hip, neck))
                    }
                    false => free.under.rest(dt, &ground),
                };
                torso.carry(pose, parents, by * free.settled)?;
                // Os olhos não vão com o quadril: é deles que se conta o lugar das mãos.
                if torso.touched().any(|b| b == skeleton.camera) {
                    put(pose, parents, skeleton.camera, lens)?;
                }
            }
            let moved = torso.settle_as(pose, parents, arms, (eye, room), spine, free.settled)?;
            if let (Some(animated), Some((hip, legs))) = (animated, torso.stand_on(pose, parents)) {
                let walks = ours && act::grounded();
                let steps = person.and_then(|p| p.steps(animated.1.z));
                let feet = (free.gait).step_as(&ground, hip, animated, steps, walks, dt);
                if let Some((feet, weight)) = feet {
                    let weight = weight * free.settled;
                    for (i, (leg, foot)) in legs.into_iter().zip(feet).enumerate() {
                        step_to(pose, parents, leg, foot, weight)?;
                        if let Some(p) = &person {
                            let sure = p.knees[i].weight * free.gait.seen() * weight;
                            swivel(pose, parents, leg, p.knees[i].value, sure)?;
                        }
                    }
                }
            }
            BACK.fetch_max((moved * 1000.0) as u32, Relaxed);
        }
        if weapon {
            let hand = view.place(aim_hook::aim_of(&input)?, &crate::axes());
            follow(pose, parents, &skeleton, &limbs, &view, hand, &how)?;
        }
        let turn_all = |pose: &mut [Bone]| match &torso {
            Some(torso) if yaw != 0.0 => torso.turn(pose, parents, camera, yaw),
            _ => Some(()),
        };
        let Some(hands) = &hands else {
            return turn_all(pose);
        };
        let body = Body::new(pose, parents, &skeleton, &view, &crate::axes(), turn)?;
        for (h, (hand, drawn)) in hands.iter().zip(drawn).enumerate() {
            if item == Item::Gun && h == armed && !act::busy() {
                hand.trigger(pose, &drawn.shape, 1.0);
            }
            let (Some(place), true) = (free.seen[h], drawn.follow > 0.0) else {
                continue;
            };
            let place = view.place(place, &crate::axes());
            let arm = skeleton.arms[h];
            let missing = follow_free(pose, parents, &limbs[h], hand, &body, place, drawn.follow)?;
            if drawn.follow >= 1.0 && missing.length() > 0.005 {
                SHORT.fetch_add(1, Relaxed);
                LACKING.fetch_max((missing.length() * 1000.0) as u32, Relaxed);
            }
            hand.close(pose, &drawn.shape, drawn.follow);
            LOOSE.fetch_add(1, Relaxed);
            if drawn.follow > 0.5 {
                let (bone, tip) = hand.index_tip();
                let tip = model(pose, parents, bone)?.transform_point(tip);
                let wrist = model(pose, parents, arm[2])?.position;
                // A ponta segue o controle mesmo onde o braço desenhado não chega.
                let tip = body.outside(tip + missing);
                free.tips[h] = Some((tip, drawn.straight));
                free.reach[h] = Some(Reach {
                    wanted: body.outside(wrist + missing),
                    drawn: body.outside(wrist),
                    tip,
                });
            }
        }
        for h in [0, 1] {
            // Na recarga e ao volante a pose do braço é do jogo.
            let ours = !act::busy() && !steering[h];
            let to = if ours { 1.0 } else { 0.0 };
            free.elbows[h] += (to - free.elbows[h]).clamp(-dt / LEVEL, dt / LEVEL);
            let held = weapon && (h == armed || helping);
            let follow = if held { 1.0 } else { drawn[h].follow };
            if let Some(elbow) = person.map(|p| p.elbows[h]) {
                let sure = elbow.weight * follow * free.elbows[h];
                swivel(pose, parents, skeleton.arms[h], elbow.value, sure)?;
            }
        }
        let of = carriers.map(|c| c[usize::from(fit.left_handed)]);
        let chest = of.and_then(|of| model(pose, parents, of[0]));
        let chest = chest.map(|c| body.outside(c.position));
        turn_all(pose)?;
        if let (Some(of), Some(chest)) = (of, chest) {
            let [a, b, c] = of.map(|bone| model(pose, parents, bone));
            crate::stowed::see([a?, b?, c?], chest);
        }
        Some(())
    };
    if move_all().is_none() {
        REFUSED.fetch_add(1, Relaxed);
        undo.restore();
        return None;
    }
    let weights = seen.map_or([0.0; 4], |b| {
        let elbows = b.elbows[0].weight.max(b.elbows[1].weight);
        [b.torso.weight, b.spine.weight, elbows, free.gait.seen()]
    });
    for (to, weight) in SEEN.iter().zip(weights) {
        to.store((weight * 100.0) as u32, Relaxed);
    }
    MOVED.fetch_add(1, Relaxed);
    Some(undo)
}

/// Quem sabe o que há perto de cada mão.
type Near = fn() -> [Option<(Thing, f32)>; 2];
static NEAR: Mutex<Option<Near>> = Mutex::new(None);

/// Veja [`crate::set_near`].
pub fn set_near(source: Near) {
    *NEAR.lock().unwrap_or_else(PoisonError::into_inner) = Some(source);
}

fn near() -> [Option<(Thing, f32)>; 2] {
    let source = *NEAR.lock().unwrap_or_else(PoisonError::into_inner);
    source.map_or([None; 2], |f| f())
}

/// A pose de repouso do esqueleto. Vazia se ele não a tiver.
fn rest<'a>(rig: *const u8, count: usize) -> &'a [Bone] {
    // SAFETY: um esqueleto vivo do jogo, com os campos na posição que o sistema de tipos dele informa.
    let (rest, n) = unsafe {
        (
            rig.add(REST).cast::<*const Bone>().read(),
            rig.add(REST_COUNT).cast::<u32>().read() as usize,
        )
    };
    if rest.is_null() || !rest.is_aligned() || n != count {
        return &[];
    }
    // SAFETY: a lista tem `n` itens, e é usada só durante esta chamada.
    unsafe { std::slice::from_raw_parts(rest, n) }
}

/// O esqueleto, se for o do jogador.
fn player(rig: *const u8, names: &[u64], parents: &[i16]) -> Option<Known> {
    let address = |p: *const u8| p.expose_provenance() as u64;
    // Com os endereços e a quantidade, um esqueleto novo no lugar de um antigo não se confunde com ele.
    let mark = address(rig).rotate_left(24)
        ^ address(names.as_ptr().cast()).rotate_left(3)
        ^ address(parents.as_ptr().cast())
        ^ names.len() as u64;
    // SAFETY: nunca liberado.
    if let Some(known) = unsafe { PLAYER.load(Acquire).as_ref() }
        && known.mark == mark
    {
        return Some(*known);
    }
    let slot = &OTHERS[(mark.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as usize];
    if slot.load(Relaxed) == mark {
        return None;
    }
    let Some(skeleton) = Skeleton::find(names, parents, &person::OWN) else {
        slot.store(mark, Relaxed);
        return None;
    };
    let rest = rest(rig, names.len());
    let hand = |h: usize| {
        let digits = &skeleton.digits()?[h];
        Hand::find(rest, parents, skeleton.arms[h][2], digits, h == 1)
    };
    let find = |bone: &str| names.iter().position(|n| *n == name(bone));
    let carriers = |left: bool| {
        let [a, b, c] = [Carrier::Chest, Carrier::Hips, Carrier::Arm].map(|b| find(b.name(left)));
        Some([a?, b?, c?])
    };
    let known = Known {
        mark,
        skeleton,
        torso: Torso::find(names, parents, &skeleton.arms),
        hands: hand(0).zip(hand(1)).map(|(l, r)| [l, r]),
        carriers: carriers(false).zip(carriers(true)).map(|(r, l)| [r, l]),
    };
    // A única alocação, uma vez por esqueleto do jogador; o limite evita encher a memória se algo der errado.
    if FOUND.fetch_add(1, Relaxed) < 64 {
        PLAYER.store(Box::leak(Box::new(known)), Release);
    }
    Some(known)
}

#[cfg(test)]
mod tests {
    use mb_vr::body;
    use mb_vr::head::SLOT;
    use mb_vr::runtime::Grip;

    use super::*;

    /// Um corpo inteiro em pé, com dedos, na pose animada do jogo.
    struct Model {
        names: Vec<u64>,
        parents: Vec<i16>,
        bones: Vec<Bone>,
        rest: Vec<Bone>,
    }

    impl Model {
        fn add(&mut self, bone: &str, parent: i16, at: [f32; 3]) -> i16 {
            self.names.push(name(bone));
            self.parents.push(parent);
            let there = Pose::new(Vec3::new(at[0], at[1], at[2]), Quat::IDENTITY);
            let zero = Bone {
                position: [0.0, 0.0, 0.0, 1.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 4],
            };
            self.bones.push(zero);
            let new = self.bones.len() - 1;
            put(&mut self.bones, &self.parents, new, there).unwrap();
            self.rest.push(Bone {
                position: [at[0], at[1], at[2], 1.0],
                ..zero
            });
            new as i16
        }

        fn new() -> Self {
            let mut m = Self {
                names: Vec::new(),
                parents: Vec::new(),
                bones: Vec::new(),
                rest: Vec::new(),
            };
            let hips = m.add("Hips", -1, [0.0, -0.1, 1.0]);
            let mut last = hips;
            for (i, bone) in ["Spine", "Spine1", "Spine2", "Spine3", "Neck"]
                .into_iter()
                .enumerate()
            {
                last = m.add(bone, last, [0.0, -0.1, 1.1 + 0.1 * i as f32]);
            }
            let chest = last - 1;
            m.add("Torso_fppCamera_Aim_JNT", chest, [0.0, 0.05, 1.65]);
            for (side, x) in [("Left", -1.0f32), ("Right", 1.0)] {
                let bone = |b: &str| format!("{side}{b}");
                let leg = m.add(&bone("UpLeg"), hips, [0.1 * x, -0.1, 0.95]);
                let leg = m.add(&bone("Leg"), leg, [0.1 * x, -0.07, 0.52]);
                m.add(&bone("Foot"), leg, [0.1 * x, -0.1, 0.1]);
                let arm = m.add(&bone("Shoulder"), chest, [0.05 * x, -0.1, 1.45]);
                let arm = m.add(&bone("Arm"), arm, [0.18 * x, -0.1, 1.45]);
                let arm = m.add(&bone("ForeArm"), arm, [0.2 * x, -0.1, 1.17]);
                let hand = m.add(&bone("Hand"), arm, [0.2 * x, 0.16, 1.2]);
                m.add(&format!("Weapon{side}"), hand, [0.2 * x, 0.2, 1.2]);
                // As palmas para dentro: o indicador em cima.
                let mut thumb = hand;
                for (i, b) in ["InHandThumb", "HandThumb1", "HandThumb2"]
                    .iter()
                    .enumerate()
                {
                    let ahead = 0.19 + 0.03 * i as f32;
                    thumb = m.add(&bone(b), thumb, [0.17 * x, ahead, 1.24]);
                }
                for (f, finger) in ["Index", "Middle", "Ring", "Pinky"].iter().enumerate() {
                    let up = 1.23 - 0.02 * f as f32;
                    let mut last =
                        m.add(&bone(&format!("InHand{finger}")), hand, [0.2 * x, 0.2, up]);
                    for joint in 1..=3 {
                        let ahead = 0.22 + 0.03 * joint as f32;
                        last = m.add(
                            &bone(&format!("Hand{finger}{joint}")),
                            last,
                            [0.2 * x, ahead, up],
                        );
                    }
                }
            }
            m
        }

        fn at(&self, bones: &[Bone], bone: &str) -> Vec3 {
            let i = self.names.iter().position(|n| *n == name(bone)).unwrap();
            model(bones, &self.parents, i).unwrap().position
        }

        /// Tantos quadros do jogo, cada um com a mesma animação. Devolve a pose que o jogo copiaria.
        fn play(&self, seen: Option<body::Body>, frames: u32) -> Vec<Bone> {
            let mut out = Vec::new();
            for _ in 0..frames {
                std::thread::sleep(Duration::from_millis(5));
                let hand = |x: f32| {
                    let pose = Pose::new(Vec3::new(x, -0.4, -0.35), Quat::IDENTITY);
                    HandInput {
                        grip: Some(Grip {
                            pose,
                            ..Default::default()
                        }),
                        aim: Some(pose),
                        ..Default::default()
                    }
                };
                HANDS.publish(Some(InputState {
                    hands: [hand(-0.25), hand(0.25)],
                }));
                let eyes = Vec3::new(100.0, 50.0, 11.65);
                WORLD.publish(Some(WorldView {
                    camera: Pose::new(eyes, Quat::IDENTITY),
                    aim: Quat::IDENTITY,
                    head: Pose::IDENTITY,
                }));
                SLOT.publish(Some(Pose::IDENTITY));
                FOLLOWING.publish(Some(1.5));
                BODY.publish(seen);
                let mut bones = self.bones.clone();
                let (mut rig, mut graph, mut pose) = ([0u64; 32], [0u64; 32], [0u64; 32]);
                let address = |p: *const u8| p.expose_provenance() as u64;
                rig[PARENTS / 8] = address(self.parents.as_ptr().cast());
                rig[NAMES / 8] = address(self.names.as_ptr().cast());
                rig[COUNT / 8] = (self.names.len() as u64) << 32;
                rig[REST / 8] = address(self.rest.as_ptr().cast());
                rig[REST_COUNT / 8] = (self.rest.len() as u64) << 32;
                graph[RIG / 8] = address(rig.as_ptr().cast());
                pose[BONES / 8] = address(bones.as_mut_ptr().cast());
                let undo = arms(graph.as_mut_ptr().cast(), pose.as_mut_ptr().cast());
                let undo = undo.expect("a pose foi recusada");
                out = bones.clone();
                undo.restore();
                assert_eq!(bones, self.bones, "a animação não voltou");
            }
            out
        }
    }

    /// O corpo da pessoa chega ao personagem, sem tirar as mãos do lugar, e sai quando ninguém mais o vê.
    #[test]
    fn the_persons_body_reaches_the_character() {
        act::set_spot(act::Spot::OnFoot);
        act::set_item(Item::Empty);
        act::set_grounded(true);
        let m = Model::new();
        let ours = m.play(None, 120);
        let sure = |x, y, z| Part {
            value: Vec3::new(x, y, z),
            weight: 1.0,
        };
        let side = 0.8f32.sqrt();
        let seen = body::Body {
            torso: sure(0.0, 0.0, -1.0),
            // Curvada: o quadril para trás do pescoço.
            spine: sure(0.0, -0.45, 0.25),
            elbows: [sure(-side, 0.45, 0.0), Part::default()],
            feet: [sure(-0.1, 0.0, 0.0), sure(0.12, 0.25, -0.3)],
            knees: [Part::default(); 2],
            toes: [Part::default(); 2],
            leg: 0.9,
        };
        let theirs = m.play(Some(seen), 120);
        let went = |bones: &[Bone], bone: &str| m.at(bones, bone) - m.at(&ours, bone);
        assert!(
            went(&theirs, "Hips").y < -0.1,
            "{:?}",
            went(&theirs, "Hips")
        );
        assert!(went(&theirs, "RightFoot").z > 0.15);
        assert!(went(&theirs, "LeftFoot").z.abs() < 0.02);
        assert!(
            went(&theirs, "LeftForeArm").x < -0.05,
            "{:?}",
            went(&theirs, "LeftForeArm")
        );
        for hand in ["LeftHand", "RightHand"] {
            assert!(
                went(&theirs, hand).length() < 0.02,
                "{hand}: {:?}",
                went(&theirs, hand)
            );
        }
        assert!(summary().contains("pés 100%"), "{}", summary());

        // Andando pelo analógico o jogo não está mais no chão dos pés da pessoa: ver `gait`. Aqui, ninguém mais a vê.
        let back = m.play(None, 160);
        for bone in [
            "Hips",
            "Neck",
            "LeftForeArm",
            "LeftHand",
            "LeftFoot",
            "RightFoot",
        ] {
            assert!(
                went(&back, bone).length() < 0.1,
                "{bone}: {:?}",
                went(&back, bone)
            );
        }
        assert!(summary().contains("pelas contas do ModBridge"));
    }

    #[test]
    fn a_hitch_keeps_the_last_view_and_a_real_stop_does_not() {
        let view = WorldView {
            camera: Pose::IDENTITY,
            aim: Quat::IDENTITY,
            head: Pose::IDENTITY,
        };
        let mut free = Free::new();
        assert!(free.latest(None).is_none(), "nada foi visto ainda");
        assert!(free.latest(Some((view, InputState::default()))).is_some());
        assert!((0..HELD_OVER).all(|_| free.latest(None).is_some()));
        assert!(free.latest(None).is_none());
    }
}

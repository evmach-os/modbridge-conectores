//! A ligação com o jogo: a cada quadro, vê os dedos e as telas por perto e aperta o que foi tocado.

use std::cell::RefCell;
use std::fmt::Write;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::time::{Duration, Instant};

use mb_cyberpunk_call::{Arg, Held, Inside, every_frame};
use mb_cyberpunk_rtti::memory::{Memory, ProcessMemory};
use mb_cyberpunk_rtti::names::tweak_id;
use mb_cyberpunk_rtti::rtti::Array;
use mb_vr::coords::EngineAxes;
use mb_vr::hands::{HANDS, RUMBLE, WORLD, WorldView};
use mb_vr::math::Vec3;
use mb_vr::{Hand, HandInput};

use crate::ink::{Classes, Places, Tree, Walk, object, weak};
use crate::pick::Picker;
use crate::press::{animate, press};
use mb_vr_hands::touch::finger::{Act, Finger};
use mb_vr_hands::touch::glass::{Sample, sample};
use mb_vr_hands::touch::meter::Meter;
use mb_vr_hands::touch::tip::{jumped, tip};

/// De quanto em quanto tempo procurar telas em volta, e quando os botões de uma tela são relidos.
const LIST_EVERY: Duration = Duration::from_millis(500);
const READ_EVERY: Duration = Duration::from_millis(1000);
/// Enquanto a tela não muda, a espera dobra até aqui.
const READ_AT_MOST: Duration = Duration::from_millis(2000);
/// Depois de um aperto, a tela muda: relê logo.
const READ_AFTER_PRESS: Duration = Duration::from_millis(150);
/// Quanto de um quadro cada trabalho repartido pode usar: a procura, a primeira leitura de uma tela e as seguintes.
const LOOK_BUDGET: Duration = Duration::from_micros(150);
const FIRST_BUDGET: Duration = Duration::from_micros(250);
const AGAIN_BUDGET: Duration = Duration::from_micros(100);
/// Até onde procurar telas, contado do jogador, em metros.
const AROUND: f64 = 4.0;
/// Do meio da tela até o dedo: mais longe, nem os botões são lidos.
const WITHIN: f32 = 1.2;
/// Do plano da tela até o dedo, para lançar os raios. A tela pode ficar um pouco fora do meio do componente.
const PLANE: f32 = 0.5;
/// O mesmo, depois de já se saber onde ela fica.
const PLANE_KNOWN: f32 = 0.2;
/// Sem o esqueleto: da empunhadura do controle até a ponta do indicador esticado, para a frente.
const TIP_AHEAD: f32 = 0.1;
/// A esta distância da tela a mão já é da tela, e a esta o botão acende.
const TOUCHING: f32 = 0.06;
const HOVER: f32 = 0.03;
const MAX_PARTS: u32 = 512;
const ORDER: [Hand; 2] = [Hand::Left, Hand::Right];

static ENABLED: AtomicBool = AtomicBool::new(false);
static SCREENS: AtomicU32 = AtomicU32::new(0);
static PRESSES: AtomicU32 = AtomicU32::new(0);
static REFUSED: AtomicU32 = AtomicU32::new(0);
static DRAGS: AtomicU32 = AtomicU32::new(0);
/// Vezes em que o dedo estava numa tela que o jogo já tinha desmontado.
static GONE: AtomicU32 = AtomicU32::new(0);
/// O tempo por quadro desde que ligou: sem tela ao alcance das mãos, com tela, e nos quadros em que o jogo fez a ação de um botão.
static COST: [Meter; 3] = [const { Meter::new() }; 3];
static ERROR: Mutex<String> = Mutex::new(String::new());

thread_local! {
    /// Nunca é destruído: isso rodaria código do jogo com ele já fechando.
    static STATE: RefCell<Option<ManuallyDrop<State>>> = const { RefCell::new(None) };
}

fn error() -> MutexGuard<'static, String> {
    ERROR.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Os dedos passam a tocar as telas. Em erro nada muda no jogo; repetir não faz mal.
pub fn turn_on() -> Result<(), String> {
    static ONCE: Once = Once::new();
    Picker::open()?;
    mb_cyberpunk_call::turn_on()?;
    ONCE.call_once(|| every_frame(frame));
    COST.iter().for_each(Meter::clear);
    ENABLED.store(true, SeqCst);
    Ok(())
}

pub fn turn_off() {
    ENABLED.store(false, SeqCst);
    crate::set_touching([false; 2]);
}

pub fn summary() -> String {
    let error = error();
    let error = if error.is_empty() {
        String::new()
    } else {
        format!("; último problema: {error}")
    };
    format!(
        "dedo nas telas: {} telas, {} apertos, {} recusados, {} arrastos, {} já desmontadas; por quadro, longe: {}; perto: {}; ao apertar: {}{error}",
        SCREENS.load(Relaxed),
        PRESSES.load(Relaxed),
        REFUSED.load(Relaxed),
        DRAGS.load(Relaxed),
        GONE.load(Relaxed),
        COST[0],
        COST[1],
        COST[2],
    )
}

/// As telas, os botões e os dedos de agora, para o console de desenvolvimento. Só na thread do jogo.
pub fn describe(inside: &Inside) -> String {
    STATE.with_borrow(|s| match s {
        Some(s) => s.describe(inside),
        None => "desligado".into(),
    })
}

fn position(inside: &Inside, object: u64) -> Result<Vec3, String> {
    let p = inside.call(object, "GetWorldPosition", &[])?.value()?;
    match p.floats()[..] {
        [x, y, z, ..] => Ok(Vec3::new(x, y, z)),
        _ => Err("sem posição".into()),
    }
}

/// Os elevadores que o painel de um andar chama.
fn lifts(inside: &Inside, floor: u64) -> Result<Vec<Held>, String> {
    let state = inside.call(floor, "GetDevicePS", &[])?.value()?;
    let parents = inside.call(object(&state)?, "GetImmediateParents", &[])?;
    let parents = parents.value.or(parents.outs.into_iter().next());
    let parents = parents.map(|p| p.items()).unwrap_or_default();
    parents
        .iter()
        .filter_map(Held::object)
        .map(|p| inside.call(p, "GetOwnerEntityWeak", &[])?.value())
        .collect()
}

/// Os aparelhos carregados cuja classe contém `part`, do mais perto ao mais longe, para o console de desenvolvimento.
pub fn devices(inside: &Inside, part: &str) -> Result<String, String> {
    let me = position(inside, inside.player().ok_or("sem jogador")?)?;
    let classes = Classes::default();
    let all = inside.call_static("ScriptGameInstance", "GetEntityList", &[])?;
    let mut found = Vec::new();
    for e in all.value()?.items().iter().filter_map(Held::object) {
        let name = inside.class_name(e).unwrap_or_default();
        if name.contains(part) && classes.of(inside, e).is_some_and(|c| c.device) {
            let at = position(inside, e)?;
            // Com teclado de senha, e quantos aparelhos um terminal mostra.
            let mut more = String::new();
            let state = inside
                .call(e, "GetDevicePS", &[])
                .and_then(|r| r.value())
                .ok()
                .and_then(|p| p.object());
            if let Some(ps) = state {
                let ask = |name| inside.call(ps, name, &[]).and_then(|r| r.value());
                if ask("IsDeviceSecuredWithPassword").is_ok_and(|v| v.is_true()) {
                    more += " SENHA";
                }
                if let Ok(v) = ask("GetThumbnailWidgets") {
                    let _ = write!(more, " miniaturas {}", v.items().len());
                }
            }
            found.push((at.distance(me), name, at, more));
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lines = found.iter().take(60);
    let lines = lines.map(|(far, name, at, more)| format!("{far:.1} m {name} {at:?}{more}"));
    Ok(lines.collect::<Vec<_>>().join("\n"))
}

fn frame(inside: &Inside) {
    STATE.with_borrow_mut(|slot| {
        if !ENABLED.load(Acquire) {
            // Solta tudo o que era do jogo.
            if let Some(s) = slot.take() {
                drop(ManuallyDrop::into_inner(s));
            }
            return;
        }
        if slot.is_none() {
            match State::new() {
                Ok(s) => *slot = Some(ManuallyDrop::new(s)),
                Err(e) => {
                    *error() = e;
                    return;
                }
            }
        }
        let Some(s) = slot else { return };
        let start = Instant::now();
        (s.acted, s.near) = (false, false);
        let touching = s.frame(inside, start).unwrap_or_else(|e| {
            *error() = e;
            [false; 2]
        });
        // Desligar no meio do quadro vale na hora.
        crate::set_touching(touching.map(|t| t && ENABLED.load(Acquire)));
        let kind = if s.acted { 2 } else { usize::from(s.near) };
        COST[kind].add(start.elapsed());
    });
}

struct Screen {
    /// O endereço do componente.
    id: u64,
    component: Held,
    controller: Held,
    name: String,
    vending: bool,
    /// Para onde a tela olha, nos eixos dela.
    face: Vec3,
    tree: Tree,
    /// Medidas da tela por metro quando os botões foram lidos.
    per_metre: Option<f32>,
    /// Quando reler os botões, e quanto esperar depois disso.
    read_at: Instant,
    wait: Duration,
    /// A que distância do meio do componente a tela fica, para a frente.
    plane: Option<f32>,
    reading: Option<Walk>,
    /// Ao alcance de um dedo.
    near: bool,
    /// O meio e a frente dela no mundo.
    centre: Vec3,
    normal: Vec3,
}

/// Em que ponto está a procura por telas.
#[derive(Default)]
enum Look {
    #[default]
    Wait,
    /// Ver se as mãos estão livres.
    Hands,
    Around,
    /// As partes que faltam ver, os donos já vistos e as telas deles.
    Parts {
        parts: Vec<Held>,
        owners: Vec<u64>,
        screens: Vec<u64>,
    },
}

struct State {
    picker: Picker,
    /// Onde ficam os componentes de uma entidade.
    components: u32,
    classes: Classes,
    player: u64,
    listed: Option<Instant>,
    look: Look,
    /// A próxima tela longe das mãos a dizer onde está.
    turn: usize,
    /// Neste quadro: uma tela ao alcance de um dedo, e uma ação do jogo.
    near: bool,
    acted: bool,
    stepped: Option<Instant>,
    /// Num menu ou num veículo, nada se toca.
    away: bool,
    /// Com algo na mão, ela não toca.
    busy: [bool; 2],
    screens: Vec<Screen>,
    fingers: [Finger; 2],
    /// De onde veio a ponta de cada dedo no quadro anterior: do esqueleto (`true`) ou da estimativa.
    seen: [Option<bool>; 2],
    /// O botão aceso por cada dedo: a peça, e quem tem as animações.
    lit: [Option<(u64, Option<Held>)>; 2],
    /// A lista que cada dedo arrasta: quem rola, a posição no começo e o quanto ela anda.
    dragging: [Option<(Held, f64, f32)>; 2],
    /// Só para o console.
    tips: [Option<(Vec3, Option<Sample>)>; 2],
}

impl State {
    fn new() -> Result<Self, String> {
        let (picker, layout) = Picker::open()?;
        Ok(Self {
            picker,
            components: layout.components,
            classes: Classes::default(),
            player: 0,
            listed: None,
            look: Look::Wait,
            turn: 0,
            near: false,
            acted: false,
            stepped: None,
            away: false,
            busy: [false; 2],
            screens: Vec::new(),
            fingers: Default::default(),
            seen: [None; 2],
            lit: Default::default(),
            dragging: Default::default(),
            tips: [None; 2],
        })
    }

    fn clear(&mut self) {
        self.screens.clear();
        self.look = Look::Wait;
        self.fingers = Default::default();
        self.seen = [None; 2];
        self.lit = Default::default();
        self.dragging = Default::default();
        self.tips = [None; 2];
    }

    fn frame(&mut self, inside: &Inside, now: Instant) -> Result<[bool; 2], String> {
        let dt = self
            .stepped
            .replace(now)
            .map_or(0.0, |t| (now - t).as_secs_f32());
        let (Some(view), Some(input), Some(player)) = (WORLD.read(), HANDS.read(), inside.player())
        else {
            self.clear();
            return Ok([false; 2]);
        };
        if player != self.player {
            self.clear();
            self.player = player;
            self.listed = None;
        }
        let looking = !matches!(self.look, Look::Wait);
        if let Err(e) = self.look(inside, now, now + LOOK_BUDGET) {
            // Quase sempre algo que sumiu no meio: começa outra volta. As telas já achadas continuam.
            *error() = e;
        }
        // Também no quadro em que a procura acaba.
        let looking = looking || self.listed == Some(now) || !matches!(self.look, Look::Wait);
        if self.away {
            self.clear();
            return Ok([false; 2]);
        }
        let index = crate::index();
        let tips = [0, 1].map(|i| {
            let aim = aim(&view, &input.hands[i]).filter(|_| !self.busy[i]);
            let found = tip(aim, index[i], TIP_AHEAD, crate::finger_ahead());
            if jumped(self.seen[i], found) {
                self.fingers[i] = Finger::default();
            }
            self.seen[i] = found.map(|t| t.seen);
            found.map(|t| t.at)
        });
        self.screens.retain(|s| s.component.object().is_some());
        self.turn = (self.turn + 1) % self.screens.len().max(1);
        for (i, s) in self.screens.iter_mut().enumerate() {
            s.near = tips.iter().flatten().any(|t| t.distance(s.centre) < WITHIN);
            // A de um elevador anda. As de longe dizem onde estão uma por quadro.
            if s.near || i == self.turn {
                s.place(inside)?;
            }
            self.near |= s.near;
        }
        // Um trabalho repartido por quadro: procurar ou ler.
        if self.near && !looking {
            self.read(inside, now);
        }
        let mut touching = [false; 2];
        for (i, tip) in tips.into_iter().enumerate() {
            let at = tip.and_then(|tip| self.nearest(tip));
            if let Some((i, found)) = at {
                self.screens[i].follow(found.per_metre, now);
            }
            self.tips[i] = tip.map(|t| (t, at.map(|(_, s)| s)));
            touching[i] = self.hand(inside, i, at, dt)?;
        }
        Ok(touching)
    }

    /// A tela mais perto do dedo e o lugar dele nela.
    fn nearest(&mut self, tip: Vec3) -> Option<(usize, Sample)> {
        let mut best: Option<(usize, Sample)> = None;
        for (i, s) in self.screens.iter_mut().enumerate() {
            let away = tip - s.centre;
            let out = away.dot(s.normal);
            // Longe do plano dela, nem vale a pena lançar os raios.
            let far = match s.plane {
                Some(plane) => (out - plane).abs() > PLANE_KNOWN,
                None => out.abs() > PLANE,
            };
            if !s.near || s.tree.is_empty() || far || away.length() > WITHIN {
                continue;
            }
            let Some(mut face) = self.picker.face(&s.component) else {
                GONE.fetch_add(1, Relaxed);
                continue;
            };
            let found = sample(tip, s.normal, |ray| face.pick(ray));
            if let Some(found) = found {
                s.plane = Some(out - found.depth);
            }
            if let Some(found) = found
                && best.is_none_or(|(_, b)| found.depth.abs() < b.depth.abs())
            {
                best = Some((i, found));
            }
        }
        best
    }

    fn hand(
        &mut self,
        inside: &Inside,
        hand: usize,
        at: Option<(usize, Sample)>,
        dt: f32,
    ) -> Result<bool, String> {
        let screen = at.map(|(i, _)| &self.screens[i]);
        let on = at.zip(screen).filter(|((_, s), _)| s.depth <= HOVER);
        let button = on.and_then(|((_, s), screen)| screen.tree.button(s.at));
        let button = button.zip(screen).map(|(b, s)| (&s.tree.buttons[b], s));
        let now = button.and_then(|(b, _)| b.widget.object());
        if now != self.lit[hand].as_ref().map(|(w, _)| *w) {
            if let Some((_, control)) = self.lit[hand].take() {
                animate(inside, control.as_ref(), "TriggerOnHoverOutAnimations");
            }
            if let (Some((b, screen)), Some(widget)) = (button, now) {
                RUMBLE.pulse(ORDER[hand], 0.2, Duration::from_millis(15));
                animate(inside, b.control.as_ref(), "TriggerOnHoverOverAnimations");
                if b.product && screen.vending {
                    show_price(inside, b.control.as_ref(), &screen.controller)?;
                }
                let control = b.control.as_ref();
                let control = control.map(|c| weak(inside, c, "inkWidgetLogicController"));
                self.lit[hand] = Some((widget, control.transpose()?));
            }
        }

        let seen = at.zip(screen).map(|((_, s), screen)| (screen.id, s));
        let list = |p| screen.is_some_and(|s| s.tree.list(p).is_some());
        let act = self.fingers[hand].step(dt, seen, list);
        if !matches!(act, Some(Act::Drag { .. }))
            && self.dragging[hand].take().is_some()
            && let Some((i, _)) = at
        {
            // A lista andou: os botões mudaram de lugar.
            self.screens[i].read_at = Instant::now();
        }
        if let (Some(act), Some((i, _))) = (act, at) {
            match act {
                Act::Down => RUMBLE.pulse(ORDER[hand], 0.3, Duration::from_millis(20)),
                Act::Press(p) => self.press(inside, hand, i, p)?,
                Act::Drag { on, moved } => self.drag(inside, hand, i, on, moved)?,
            }
        }
        Ok(at.is_some_and(|(_, s)| s.depth <= TOUCHING))
    }

    fn press(
        &mut self,
        inside: &Inside,
        hand: usize,
        screen: usize,
        at: [f32; 2],
    ) -> Result<(), String> {
        let s = &mut self.screens[screen];
        let Some(b) = s.tree.button(at) else {
            RUMBLE.pulse(ORDER[hand], 0.3, Duration::from_millis(20));
            return Ok(());
        };
        let b = &s.tree.buttons[b];
        // A leitura pode ter quase um segundo: o botão ainda está debaixo do dedo?
        self.acted = true;
        let there = b.widget.object().map_or(Ok(None), |w| {
            Places::default().area(inside, &self.classes, w)
        })?;
        let controller = object(&s.controller)?;
        let done = there.is_some_and(|a| a.contains(at))
            && press(inside, &self.classes, self.player, controller, b)?;
        s.read_at = Instant::now()
            + if done {
                READ_AFTER_PRESS
            } else {
                Duration::ZERO
            };
        s.wait = READ_EVERY;
        s.reading = None;
        let (count, force, time) = if done {
            (&PRESSES, 0.7, 40)
        } else {
            (&REFUSED, 0.3, 20)
        };
        count.fetch_add(1, Relaxed);
        RUMBLE.pulse(ORDER[hand], force, Duration::from_millis(time));
        Ok(())
    }

    fn drag(
        &mut self,
        inside: &Inside,
        hand: usize,
        screen: usize,
        on: [f32; 2],
        moved: f32,
    ) -> Result<(), String> {
        if self.dragging[hand].is_none() {
            let Some(list) = self.screens[screen].tree.list(on) else {
                return Ok(());
            };
            let c = object(&list.control)?;
            let start = inside.call(c, "GetScrollPosition", &[])?.value()?.float();
            let control = weak(inside, &list.control, "inkWidgetLogicController")?;
            self.dragging[hand] = Some((control, start, list.travel));
            DRAGS.fetch_add(1, Relaxed);
        }
        if let Some((control, start, travel)) = &self.dragging[hand] {
            // O dedo desce, a lista desce com ele: aparece o que estava acima.
            let to = (start - f64::from(moved / travel)).clamp(0.0, 1.0);
            inside.call(object(control)?, "SetScrollPosition", &[Arg::Float(to)])?;
        }
        Ok(())
    }

    /// Relê aos poucos os botões das telas perto de um dedo.
    fn read(&mut self, inside: &Inside, now: Instant) {
        let start = Instant::now();
        for s in self.screens.iter_mut().filter(|s| s.near) {
            if s.reading.is_none() && now < s.read_at {
                continue;
            }
            let budget = if s.tree.is_empty() {
                FIRST_BUDGET
            } else {
                AGAIN_BUDGET
            };
            let deadline = start + budget;
            match s.read(inside, &self.classes, deadline) {
                Ok(Some(mut tree)) => {
                    if let Some(e) = tree.problem.take() {
                        *error() = e;
                    }
                    s.wait = if s.tree.same(&tree) {
                        (s.wait * 2).min(READ_AT_MOST)
                    } else {
                        READ_EVERY
                    };
                    s.tree = tree;
                    s.per_metre = None;
                    s.reading = None;
                    s.read_at = now + s.wait;
                }
                Ok(None) => {}
                Err(e) => {
                    // Quase sempre uma peça que sumiu no meio da leitura.
                    *error() = e;
                    s.tree = Tree::default();
                    s.reading = None;
                    s.read_at = now + LIST_EVERY;
                }
            }
            if Instant::now() >= deadline {
                return;
            }
        }
    }

    /// Um passo da procura por telas em volta, até `deadline`. A volta inteira leva alguns quadros.
    fn look(&mut self, inside: &Inside, now: Instant, deadline: Instant) -> Result<(), String> {
        loop {
            self.look = match std::mem::take(&mut self.look) {
                Look::Wait => {
                    if self.listed.is_some_and(|t| now - t < LIST_EVERY) {
                        return Ok(());
                    }
                    self.listed = Some(now);
                    let me = [Arg::Object(self.player)];
                    let vehicle = inside.call_global("GetMountedVehicle;GameObject", &me)?;
                    self.away = vehicle.value()?.object().is_some() || in_menu(inside)?;
                    if self.away { Look::Wait } else { Look::Hands }
                }
                Look::Hands => {
                    let items = inside.system("gameTransactionSystem")?;
                    let slots = ["AttachmentSlots.WeaponLeft", "AttachmentSlots.WeaponRight"];
                    for (busy, slot) in self.busy.iter_mut().zip(slots) {
                        let slot = [Arg::Object(self.player), Arg::Id(tweak_id(slot))];
                        let item = inside.call(items, "GetItemInSlot", &slot)?.value()?;
                        *busy = item.object().is_some();
                    }
                    Look::Around
                }
                Look::Around => Look::Parts {
                    parts: self.around(inside)?,
                    owners: Vec::new(),
                    screens: Vec::new(),
                },
                Look::Parts {
                    mut parts,
                    mut owners,
                    mut screens,
                } => {
                    if let Some(part) = parts.pop() {
                        if let Err(e) = self.part(inside, &part, &mut owners, &mut screens) {
                            *error() = e;
                        }
                        Look::Parts {
                            parts,
                            owners,
                            screens,
                        }
                    } else {
                        // O jogo conta a distância de um elevador de onde ele nasceu, não de onde está.
                        let me = position(inside, self.player)?;
                        let by = |s: &Screen| f64::from(s.centre.distance(me)) < AROUND;
                        self.screens.retain(|s| screens.contains(&s.id) || by(s));
                        Look::Wait
                    }
                }
            };
            if matches!(self.look, Look::Wait) || Instant::now() >= deadline {
                return Ok(());
            }
        }
    }

    /// Tudo o que o jogo deixaria usar por perto.
    fn around(&self, inside: &Inside) -> Result<Vec<Held>, String> {
        let query = inside.structure(
            "TargetSearchQuery",
            &[
                ("testedSet", Arg::Text("Complete")),
                ("maxDistance", Arg::Float(AROUND)),
                ("ignoreInstigator", Arg::Bool(true)),
            ],
        )?;
        let targeting = inside.system("gametargetingTargetingSystem")?;
        let args = [Arg::Object(self.player), Arg::Held(&query)];
        let found = inside.call(targeting, "GetTargetParts", &args)?;
        Ok(found.outs.first().ok_or("sem a lista de alvos")?.items())
    }

    /// Abre as telas novas do aparelho dono desta parte. Na hora: em outro quadro, o endereço pode não valer mais.
    fn part(
        &mut self,
        inside: &Inside,
        part: &Held,
        owners: &mut Vec<u64>,
        screens: &mut Vec<u64>,
    ) -> Result<(), String> {
        let part = inside.call_static("TS_TargetPartInfo", "GetComponent", &[Arg::Held(part)])?;
        let Some(part) = part.value()?.object() else {
            return Ok(());
        };
        let owner = inside.call(part, "GetEntity", &[])?.value()?;
        let Some(owner) = owner.object() else {
            return Ok(());
        };
        if !owners.contains(&owner) && self.classes.of(inside, owner).is_some_and(|c| c.floor) {
            for lift in lifts(inside, owner)?.iter().filter_map(Held::object) {
                self.device(inside, lift, owners, screens)?;
            }
        }
        self.device(inside, owner, owners, screens)
    }

    fn device(
        &mut self,
        inside: &Inside,
        owner: u64,
        owners: &mut Vec<u64>,
        screens: &mut Vec<u64>,
    ) -> Result<(), String> {
        if owners.contains(&owner) {
            return Ok(());
        }
        owners.push(owner);
        if !self.classes.of(inside, owner).is_some_and(|c| c.device) {
            return Ok(());
        }
        let first = screens.len();
        self.screens_of(inside, owner, screens);
        for &id in &screens[first..] {
            if !self.screens.iter().any(|s| s.id == id)
                && let Some(new) = Screen::open(inside, &self.classes, id)?
            {
                SCREENS.fetch_add(1, Relaxed);
                self.screens.push(new);
            }
        }
        Ok(())
    }

    /// Os componentes de um aparelho que mostram uma tela.
    fn screens_of(&self, inside: &Inside, owner: u64, out: &mut Vec<u64>) {
        let at = owner + u64::from(self.components);
        let parts = Array::read(&ProcessMemory, at, MAX_PARTS);
        for part in parts.into_iter().flat_map(|a| a.items(16)) {
            if let Some(part) = ProcessMemory.ptr(part)
                && self.classes.of(inside, part).is_some_and(|c| c.screen)
            {
                out.push(part);
            }
        }
    }

    fn describe(&self, inside: &Inside) -> String {
        let mut out = format!(
            "{}\nna tela {:?}, ponta do esqueleto {:?}, ocupadas {:?}, longe {}",
            summary(),
            crate::touching(),
            self.seen,
            self.busy,
            self.away
        );
        for (tip, hand) in self.tips.iter().zip(["esquerda", "direita"]) {
            let _ = write!(out, "\n{hand}: {tip:?}");
        }
        for s in &self.screens {
            let _ = write!(
                out,
                "\ntela {} em {:?}, frente {:?}, {} peças",
                s.name, s.centre, s.normal, s.tree.pieces
            );
            for b in &s.tree.buttons {
                let name = b.widget.object().and_then(|w| {
                    let id = inside.call(w, "GetName", &[]).ok()?.value().ok()?.id();
                    inside.game().rtti.name(id)
                });
                let _ = write!(
                    out,
                    "\n  {} {:?}",
                    name.unwrap_or_default(),
                    (b.area.min, b.area.max)
                );
            }
            for l in &s.tree.lists {
                let _ = write!(out, "\n  lista {:?} {}", (l.area.min, l.area.max), l.travel);
            }
        }
        out
    }
}

impl Screen {
    /// `None` = não é uma tela de tocar.
    fn open(inside: &Inside, classes: &Classes, id: u64) -> Result<Option<Self>, String> {
        let look = inside.get(id, "sceneWidgetProperties")?;
        if !inside.field(&look, "isInteractable")?.is_true() {
            return Ok(None);
        }
        let controller = inside.call(id, "GetGameController", &[])?.value()?;
        let Some(c) = controller.object() else {
            return Ok(None);
        };
        let Some(class) = classes.of(inside, c).filter(|c| c.panel) else {
            return Ok(None);
        };
        // Sem outra indicação, a tela olha para trás do componente.
        let mut face = Vec3::new(0.0, -1.0, 0.0);
        if inside.field(&look, "useCustomFaceVector")?.is_true()
            && let [x, y, z, ..] = inside.field(&look, "faceVector")?.floats()[..]
        {
            face = Vec3::new(x, y, z);
        }
        let now = Instant::now();
        let mut screen = Self {
            id,
            component: weak(inside, &inside.hold(id)?, "entIComponent")?,
            controller,
            name: inside.class_name(c).unwrap_or_default(),
            vending: class.vending,
            face,
            tree: Tree::default(),
            per_metre: None,
            read_at: now,
            wait: READ_EVERY,
            plane: None,
            reading: None,
            near: false,
            centre: Vec3::ZERO,
            normal: Vec3::ZERO,
        };
        screen.place(inside)?;
        Ok(Some(screen))
    }

    /// Acompanha a resolução da tela, que o jogo troca com o jogador chegando perto.
    fn follow(&mut self, per_metre: f32, now: Instant) {
        let by = per_metre / *self.per_metre.get_or_insert(per_metre);
        if (by - 1.0).abs() > 0.05 {
            self.per_metre = Some(per_metre);
            self.tree.resize(by);
            self.reading = None;
            self.read_at = now;
        }
    }

    /// Onde ela está agora: a de um elevador anda.
    fn place(&mut self, inside: &Inside) -> Result<(), String> {
        let world = inside.call(object(&self.component)?, "GetLocalToWorld", &[])?;
        let world = world.value()?.floats();
        let row = |i: usize| {
            world
                .get(i * 4..i * 4 + 3)
                .map(|v| Vec3::new(v[0], v[1], v[2]))
        };
        let (Some(x), Some(y), Some(z), Some(centre)) = (row(0), row(1), row(2), row(3)) else {
            return Err("a tela não diz onde está".into());
        };
        let f = self.face;
        self.centre = centre;
        self.normal = (x * f.x + y * f.y + z * f.z)
            .normalized()
            .ok_or("a tela não tem frente")?;
        Ok(())
    }

    fn read(
        &mut self,
        inside: &Inside,
        classes: &Classes,
        deadline: Instant,
    ) -> Result<Option<Tree>, String> {
        let component = object(&self.component)?;
        if self.reading.is_none() {
            if !inside.call(component, "IsEnabled", &[])?.value()?.is_true() {
                return Ok(Some(Tree::default()));
            }
            let root = inside.call(component, "GetWidget", &[])?.value()?;
            if root.object().is_none() {
                return Ok(Some(Tree::default()));
            }
            let root = weak(inside, &root, "inkWidget")?;
            let controller = object(&self.controller)?;
            // Começar já custa um quadro: a tela pode ter classes nunca vistas.
            self.reading = Some(Walk::start(inside, classes, root, controller)?);
            return Ok(None);
        }
        match &mut self.reading {
            Some(walk) => walk.go(inside, classes, deadline),
            None => Ok(None),
        }
    }
}

/// O preço do produto apontado, no lugar em que a máquina o mostra.
fn show_price(inside: &Inside, product: Option<&Held>, machine: &Held) -> Result<(), String> {
    let Some(product) = product.and_then(Held::object) else {
        return Ok(());
    };
    let price = inside.call(product, "GetPrice", &[])?.value()?.int();
    inside.call(object(machine)?, "UpdatePrice", &[Arg::Int(price)])?;
    Ok(())
}

/// Há um menu do jogo na frente?
pub fn in_menu(inside: &Inside) -> Result<bool, String> {
    const MISSING: &str = "sem os quadros do jogo";
    let all = inside.call_global("GetAllBlackboardDefs", &[])?.value()?;
    let fields = inside.get(all.object().ok_or(MISSING)?, "UI_System")?;
    let id = inside.get(fields.object().ok_or(MISSING)?, "IsInMenu")?;
    let system = inside.call_static("ScriptGameInstance", "GetBlackboardSystem", &[])?;
    let system = system.value()?.object().ok_or(MISSING)?;
    let values = inside.call(system, "Get", &[Arg::Held(&fields)])?.value()?;
    // Ainda não criado = nenhum menu foi aberto.
    let Some(values) = values.object() else {
        return Ok(false);
    };
    Ok(inside
        .call(values, "GetBool", &[Arg::Held(&id)])?
        .value()?
        .is_true())
}

/// A empunhadura e para onde o controle aponta, no mundo do jogo. `None` = o headset não vê a mão.
fn aim(view: &WorldView, hand: &HandInput) -> Option<(Vec3, Vec3)> {
    // Eixos do jogo: +X direita, +Z cima, +Y frente, em metros.
    let axes = EngineAxes::new(
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(0.0, 1.0, 0.0),
        1.0,
    )?;
    let grip = view.place(hand.grip?.pose, &axes).position;
    let ahead = Vec3::new(0.0, 1.0, 0.0);
    Some((grip, view.place(hand.aim?, &axes).rotation.rotate(ahead)))
}
